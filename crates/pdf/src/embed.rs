//! Embedding of the glyphs a document draws from registered faces. Each font program is subset to
//! the glyphs the document used and embedded once (a FontFile2 for TrueType outlines, a FontFile3
//! OpenType for CFF); each face drawn gets a Type0 font with Identity-H codes, whose CIDs are the
//! subset's glyph ids. A ToUnicode map keeps copying and searching working.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use skrifa::FontRef;
use skrifa::raw::types::Tag;

use crate::face::{FaceId, MAX_GLYPHS_PER_PROGRAM, Metrics, face_program, program_snapshot};
use crate::{Error, n};

/// Most bytes of one embedded font program (the subset of a face), a guard against huge faces.
const MAX_PROGRAM_BYTES: usize = 16 * 1024 * 1024;

/// The glyphs a document drew, by font program. Shared by the document and its pages, so a glyph
/// keeps one CID however many pages draw it.
#[derive(Default)]
pub(crate) struct FaceUse {
    programs: BTreeMap<usize, ProgramUse>,
    /// Faces (and emphasised variants) drawn anywhere in the document.
    faces: BTreeSet<FaceId>,
    /// Characters that draw a glyph whose CID another character named first, by (program, character):
    /// the glyph's CID. Each gets a font of its own, whose ToUnicode maps that CID to the character.
    aliases: BTreeMap<(usize, char), u16>,
}

#[derive(Default)]
struct ProgramUse {
    /// Glyph `i` has CID `i + 1`: (glyph id, advance in 1/1000 em, the character it was first drawn for).
    glyphs: Vec<(u32, u16, char)>,
    cids: HashMap<u32, u16>,
}

/// How one character is drawn: the CID of its glyph, and whether it needs a font of its own (an alias),
/// because a ToUnicode map names one character per CID and another character named that CID first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Code {
    pub cid: u16,
    pub alias: bool,
}

/// The Type0 font objects the faces of a document take: one per face drawn, and one per alias.
#[derive(Default)]
pub(crate) struct Fonts {
    pub faces: BTreeMap<FaceId, u32>,
    pub aliases: BTreeMap<(usize, char), u32>,
}

/// Lock the document's face table; a poisoned lock still holds consistent data (it is only appended to).
pub(crate) fn lock(faces: &Mutex<FaceUse>) -> MutexGuard<'_, FaceUse> {
    faces.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FaceUse {
    /// Records that `face` drew something, so its Type0 font is written.
    pub(crate) fn note_face(&mut self, face: FaceId) {
        self.faces.insert(face);
    }

    /// How character `c`, drawn with glyph `gid` of `program`, is coded: the glyph's CID, numbered on
    /// first use. `None` when the program already holds the most glyphs a font can have, or the
    /// document the most aliases.
    pub(crate) fn cid(&mut self, program: usize, gid: u32, width: u16, c: char) -> Option<Code> {
        let uses = self.programs.entry(program).or_default();
        if let Some(&cid) = uses.cids.get(&gid) {
            let first = uses.glyphs.get(usize::from(cid).saturating_sub(1)).map(|glyph| glyph.2);
            if first == Some(c) {
                return Some(Code { cid, alias: false });
            }
            if !self.aliases.contains_key(&(program, c)) {
                if self.aliases.len() >= MAX_GLYPHS_PER_PROGRAM {
                    return None;
                }
                self.aliases.insert((program, c), cid);
            }
            return Some(Code { cid, alias: true });
        }
        if uses.glyphs.len() >= MAX_GLYPHS_PER_PROGRAM {
            return None;
        }
        uses.glyphs.push((gid, width, c));
        let cid = u16::try_from(uses.glyphs.len()).ok()?;
        uses.cids.insert(gid, cid);
        Some(Code { cid, alias: false })
    }

    /// Writes the faces of the document: per font program a subset font file, a font descriptor,
    /// and a ToUnicode map; per face drawn a Type0 font and its descendant CID font; per alias a Type0
    /// font of its own with a ToUnicode map of its character. Object ids are taken from `next`.
    /// Returns the Type0 font objects of the faces and of the aliases.
    pub(crate) fn write(&self, next: &mut u32, out: &mut craft_pdf::classic::Writer) -> Result<Fonts, Error> {
        let mut objects: BTreeMap<usize, ProgramObjects> = BTreeMap::new();
        for (&program, uses) in &self.programs {
            if uses.glyphs.is_empty() {
                continue;
            }
            let object = write_program(program, uses, next, out)?;
            objects.insert(program, object);
        }
        let mut fonts = Fonts::default();
        for &face in &self.faces {
            let Some((program, _, _)) = face_program(face) else { return Err(Error("a drawn font face is no longer registered".into())) };
            let Some(po) = objects.get(&program) else { continue };
            // An emphasised variant names the same program: its stroke and skew are drawn by the page.
            let (type0, cid_font) = (*next, *next + 1);
            *next += 2;
            write_type0(po, type0, cid_font, po.to_unicode, out)?;
            fonts.faces.insert(face, type0);
        }
        for (&(program, c), &cid) in &self.aliases {
            let Some(po) = objects.get(&program) else { continue };
            let (type0, cid_font, to_unicode) = (*next, *next + 1, *next + 2);
            *next += 3;
            out.stream(to_unicode, "", to_unicode_cmap(&[(usize::from(cid), c)]).as_bytes())?;
            write_type0(po, type0, cid_font, to_unicode, out)?;
            fonts.aliases.insert((program, c), type0);
        }
        Ok(fonts)
    }
}

/// Writes a Type0 font (Identity-H) and its descendant CID font over the program `po`: the same font
/// file and widths for each, and the ToUnicode map `to_unicode`.
fn write_type0(po: &ProgramObjects, type0: u32, cid_font: u32, to_unicode: u32, out: &mut craft_pdf::classic::Writer) -> Result<(), Error> {
    let name = &po.name;
    out.object(
        type0,
        &format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [{cid_font} 0 R] /ToUnicode {to_unicode} 0 R >>"
        ),
    )?;
    // The widths are the program's own object, shared by every font over it (one per alias, too).
    let cid_dict = if po.truetype {
        format!(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {} 0 R /DW 1000 /W {} 0 R /CIDToGIDMap /Identity >>",
            po.descriptor, po.widths
        )
    } else {
        format!(
            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {} 0 R /DW 1000 /W {} 0 R >>",
            po.descriptor, po.widths
        )
    };
    out.object(cid_font, &cid_dict)?;
    Ok(())
}

/// The objects one font program takes, and what its faces need from them.
struct ProgramObjects {
    name: String,
    truetype: bool,
    descriptor: u32,
    to_unicode: u32,
    /// The object of the program's `/W` array (the advance of each of its glyphs).
    widths: u32,
}

/// Subsets one font program to the glyphs drawn from it and writes its objects.
fn write_program(program: usize, uses: &ProgramUse, next: &mut u32, out: &mut craft_pdf::classic::Writer) -> Result<ProgramObjects, Error> {
    let snap = program_snapshot(program).ok_or_else(|| Error("a drawn font face is no longer registered".into()))?;
    // The subset numbers its glyphs in the order they are added, from 1 (0 is .notdef), so the
    // CIDs drawn into the page are the subset's glyph ids.
    let mut remapper = subsetter::GlyphRemapper::new();
    for (i, (gid, _, _)) in uses.glyphs.iter().enumerate() {
        let gid16 = u16::try_from(*gid).map_err(|_| Error("a font face has a glyph id past 65535".into()))?;
        let new = remapper.remap(gid16);
        if usize::from(new) != i + 1 {
            return Err(Error("the font subset numbered a glyph differently than the page draws it".into()));
        }
    }
    let data = Arc::clone(&snap.data);
    let index = snap.index;
    let subset = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| subsetter::subset_with_variations(&data[..], index, &[], &remapper)))
        .map_err(|_| Error("the font face could not be subset".into()))?
        .map_err(|e| Error(format!("the font face could not be subset ({e})")))?;
    if subset.len() > MAX_PROGRAM_BYTES {
        return Err(Error("an embedded font face is too large".into()));
    }
    let truetype = FontRef::from_index(&subset[..], 0).is_ok_and(|f| f.table_data(Tag::new(b"glyf")).is_some());
    let file = *next;
    let descriptor = *next + 1;
    let to_unicode = *next + 2;
    let widths = *next + 3;
    *next += 4;
    let tag = subset_tag(program);
    let name = format!("{tag}+{}", snap.name);
    let entries = if truetype { format!("/Length1 {}", subset.len()) } else { "/Subtype /OpenType".to_string() };
    let file_key = if truetype { "FontFile2" } else { "FontFile3" };
    out.stream(file, &entries, &subset)?;
    out.object(descriptor, &descriptor_dict(&name, &snap.metrics, file_key, file))?;
    let pairs: Vec<(usize, char)> = uses.glyphs.iter().enumerate().map(|(i, (_, _, c))| (i + 1, *c)).collect();
    out.stream(to_unicode, "", to_unicode_cmap(&pairs).as_bytes())?;
    let advances = uses.glyphs.iter().map(|(_, w, _)| w.to_string()).collect::<Vec<_>>().join(" ");
    out.object(widths, &format!("[1 [{advances}]]"))?;
    Ok(ProgramObjects { name, truetype, descriptor, to_unicode, widths })
}

/// Six capital letters that tag a subset (`ABCDEF+` in the PDF name), one per font program.
fn subset_tag(program: usize) -> String {
    let mut k = program as u64 + 1;
    let mut tag = String::with_capacity(6);
    for _ in 0..6 {
        tag.push(char::from(b'A' + (k % 26) as u8));
        k /= 26;
    }
    tag
}

/// A font descriptor with the face's real metrics.
fn descriptor_dict(name: &str, m: &Metrics, file_key: &str, file: u32) -> String {
    let mut flags = 32u32;
    if m.fixed_pitch {
        flags |= 1;
    }
    if m.italic_angle != 0.0 {
        flags |= 64;
    }
    let [x0, y0, x1, y1] = m.bbox;
    format!(
        "<< /Type /FontDescriptor /FontName /{name} /Flags {flags} /FontBBox [{} {} {} {}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} /StemV 80 /{file_key} {file} 0 R >>",
        n(x0),
        n(y0),
        n(x1),
        n(y1),
        n(m.italic_angle),
        n(m.ascent),
        n(-m.descent),
        n(m.cap_height)
    )
}

/// The ToUnicode CMap: each (CID, character) pair maps the CID to the character it was drawn for.
fn to_unicode_cmap(pairs: &[(usize, char)]) -> String {
    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /GridCraftFace def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    for group in pairs.chunks(100) {
        let _ = writeln!(cmap, "{} beginbfchar", group.len());
        for (cid, c) in group {
            let _ = writeln!(cmap, "<{cid:04X}> {}", crate::arabic::unicode_string(&c.to_string(), false));
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    cmap
}

/// The Type0 font resource key of a face on a page.
pub(crate) fn resource_key(face: FaceId) -> String {
    format!("X{}", face.0)
}

/// The Type0 font resource key of the alias of character `c` in a font program on a page.
pub(crate) fn alias_key(program: usize, c: char) -> String {
    format!("Y{program}U{:X}", c as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subset_tags_are_six_capitals_and_distinct() {
        assert_eq!(subset_tag(0), "BAAAAA");
        assert_ne!(subset_tag(0), subset_tag(1));
        assert!(subset_tag(12345).chars().all(|c| c.is_ascii_uppercase()));
    }

    #[test]
    fn cids_follow_first_use() {
        let mut uses = FaceUse::default();
        assert_eq!(uses.cid(0, 7, 500, 'a'), Some(Code { cid: 1, alias: false }));
        assert_eq!(uses.cid(0, 9, 500, 'b'), Some(Code { cid: 2, alias: false }));
        assert_eq!(uses.cid(0, 7, 500, 'a'), Some(Code { cid: 1, alias: false }));
        assert_eq!(uses.cid(1, 7, 500, 'a'), Some(Code { cid: 1, alias: false }));
    }

    #[test]
    fn a_character_that_shares_a_glyph_is_an_alias_of_its_cid() {
        let mut uses = FaceUse::default();
        assert_eq!(uses.cid(0, 7, 500, 'a'), Some(Code { cid: 1, alias: false }));
        assert_eq!(uses.cid(0, 7, 500, '\u{a0}'), Some(Code { cid: 1, alias: true }));
        assert_eq!(uses.aliases.get(&(0, '\u{a0}')), Some(&1));
        assert_eq!(uses.cid(0, 7, 500, 'a'), Some(Code { cid: 1, alias: false }), "the first character keeps the face's own font");
        assert_eq!(uses.aliases.len(), 1, "a character is an alias once");
    }
}
