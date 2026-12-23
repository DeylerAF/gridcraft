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
}

#[derive(Default)]
struct ProgramUse {
    /// Glyph `i` has CID `i + 1`: (glyph id, advance in 1/1000 em, the text it was drawn for).
    glyphs: Vec<(u32, u16, String)>,
    cids: HashMap<u32, u16>,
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

    /// The CID of glyph `gid` of `program`, numbered on first use. `None` when the program already
    /// holds the most glyphs a font can have.
    pub(crate) fn cid(&mut self, program: usize, gid: u32, width: u16, text: &str) -> Option<u16> {
        let uses = self.programs.entry(program).or_default();
        if let Some(cid) = uses.cids.get(&gid) {
            return Some(*cid);
        }
        if uses.glyphs.len() >= MAX_GLYPHS_PER_PROGRAM {
            return None;
        }
        uses.glyphs.push((gid, width, text.to_string()));
        let cid = u16::try_from(uses.glyphs.len()).ok()?;
        uses.cids.insert(gid, cid);
        Some(cid)
    }

    /// Writes the faces of the document: per font program a subset font file, a font descriptor,
    /// and a ToUnicode map; per face drawn a Type0 font and its descendant CID font. Object ids are
    /// taken from `next`. Returns the Type0 font object of each face.
    pub(crate) fn write(&self, next: &mut u32, out: &mut craft_pdf::classic::Writer) -> Result<BTreeMap<FaceId, u32>, Error> {
        let mut objects: BTreeMap<usize, ProgramObjects> = BTreeMap::new();
        for (&program, uses) in &self.programs {
            if uses.glyphs.is_empty() {
                continue;
            }
            let object = write_program(program, uses, next, out)?;
            objects.insert(program, object);
        }
        let mut fonts = BTreeMap::new();
        for &face in &self.faces {
            let Some((program, _, _)) = face_program(face) else { return Err(Error("a drawn font face is no longer registered".into())) };
            let Some(po) = objects.get(&program) else { continue };
            let type0 = *next;
            let cid_font = *next + 1;
            *next += 2;
            // An emphasised variant names the same program: its stroke and skew are drawn by the page.
            let name = po.name.clone();
            out.object(
                type0,
                &format!(
                    "<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [{cid_font} 0 R] /ToUnicode {} 0 R >>",
                    po.to_unicode
                ),
            )?;
            let cid_dict = if po.truetype {
                format!(
                    "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {} 0 R /DW 1000 /W [{}] /CIDToGIDMap /Identity >>",
                    po.descriptor, po.widths
                )
            } else {
                format!(
                    "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {} 0 R /DW 1000 /W [{}] >>",
                    po.descriptor, po.widths
                )
            };
            out.object(cid_font, &cid_dict)?;
            fonts.insert(face, type0);
        }
        Ok(fonts)
    }
}

/// The objects one font program takes, and what its faces need from them.
struct ProgramObjects {
    name: String,
    truetype: bool,
    descriptor: u32,
    to_unicode: u32,
    widths: String,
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
    *next += 3;
    let tag = subset_tag(program);
    let name = format!("{tag}+{}", snap.name);
    let entries = if truetype { format!("/Length1 {}", subset.len()) } else { "/Subtype /OpenType".to_string() };
    let file_key = if truetype { "FontFile2" } else { "FontFile3" };
    out.stream(file, &entries, &subset)?;
    out.object(descriptor, &descriptor_dict(&name, &snap.metrics, file_key, file))?;
    out.stream(to_unicode, "", to_unicode_cmap(&uses.glyphs).as_bytes())?;
    let widths = format!("1 [{}]", uses.glyphs.iter().map(|(_, w, _)| w.to_string()).collect::<Vec<_>>().join(" "));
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

/// The ToUnicode CMap: each CID (the subset's glyph id) maps to the text it was drawn for.
fn to_unicode_cmap(glyphs: &[(u32, u16, String)]) -> String {
    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /GridCraftFace def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let mapped: Vec<(usize, &str)> = glyphs.iter().enumerate().map(|(i, (_, _, text))| (i + 1, text.as_str())).collect();
    for group in mapped.chunks(100) {
        let _ = writeln!(cmap, "{} beginbfchar", group.len());
        for (cid, text) in group {
            let _ = writeln!(cmap, "<{cid:04X}> {}", crate::arabic::unicode_string(text, false));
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
        assert_eq!(uses.cid(0, 7, 500, "a"), Some(1));
        assert_eq!(uses.cid(0, 9, 500, "b"), Some(2));
        assert_eq!(uses.cid(0, 7, 500, "a"), Some(1));
        assert_eq!(uses.cid(1, 7, 500, "a"), Some(1));
    }
}
