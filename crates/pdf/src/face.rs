//! Registered font faces: the font programs a host hands the writer, so that text can be set in the
//! workbook's own fonts and embedded. The registry is process-wide and bounded; a face is read and
//! checked once, when it is registered, and its advances are measured as they are first needed.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use skrifa::instance::{LocationRef, Size};
use skrifa::raw::TableProvider;
use skrifa::raw::types::{GlyphId, Tag};
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider};

use crate::{Error, Family, Font};

/// Most faces the registry holds: registered faces and their emphasised variants together.
pub const MAX_FACES: usize = 512;
/// Most fallback faces [`set_fallback_faces`] keeps; later ones are ignored.
const MAX_FALLBACKS: usize = 32;
/// Largest glyph count of one font program a document can draw: CIDs are two bytes, and CID 0 is
/// the notdef glyph.
pub(crate) const MAX_GLYPHS_PER_PROGRAM: usize = 65_534;

/// A face registered with [`register_face`], or one of its emphasised variants (see [`emphasized`]).
/// Only the registry hands these out, through [`Font::Face`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FaceId(pub(crate) u32);

/// Metrics of a font program, in 1/1000 em (positive descent).
#[derive(Clone, Debug)]
pub(crate) struct Metrics {
    pub ascent: f32,
    pub descent: f32,
    pub cap_height: f32,
    pub bbox: [f32; 4],
    pub italic_angle: f32,
    pub fixed_pitch: bool,
}

/// One font program: a shared buffer and the index of the face in it, with what the writer needs.
pub(crate) struct Program {
    pub data: Arc<[u8]>,
    pub index: u32,
    /// Name in the font, reduced to the characters a PDF name may carry.
    pub name: String,
    pub metrics: Metrics,
    /// The standard face this program stands in for where a character has no glyph in it.
    family: Family,
    bold: bool,
    italic: bool,
    /// Memo of the characters measured so far: glyph id (0 when the font lacks the character) and advance.
    glyphs: HashMap<char, (u32, u16)>,
}

/// A face as the document draws it: a program, and whether it is emphasised.
struct Entry {
    program: usize,
    bold: bool,
    italic: bool,
    /// Where this face (as the primary face of a run) draws each character; `None` when no face draws it.
    drawn: HashMap<char, Option<Glyph>>,
}

/// The glyph that draws one character, for drawing: the entry that names its resource, its font
/// program, its glyph id and its advance in 1/1000 em.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Glyph {
    pub entry: FaceId,
    pub program: usize,
    pub gid: u32,
    pub width: u16,
}

#[derive(Default)]
struct Registry {
    programs: Vec<Program>,
    entries: Vec<Entry>,
    fallbacks: Vec<FaceId>,
    /// The most entries (faces and emphasised variants) the registry keeps.
    limit: usize,
}

fn registry() -> MutexGuard<'static, Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry { limit: MAX_FACES, ..Registry::default() })).lock().unwrap_or_else(PoisonError::into_inner)
}

/// Registers the face `index` of the font data `data` and returns the font that sets text in it.
/// The same buffer (or identical bytes) and index give the same font. A face is refused, with the
/// reason, when it cannot be read, has no Unicode character map or no outlines, forbids embedding
/// in its OS/2 `fsType` (restricted licence, bitmap-only, or no subsetting), or the subsetter
/// cannot take it. A single glyph the subsetter cannot take is not drawn from the face: its
/// characters fall back to the fallback faces or the standard font, and the export still succeeds.
/// At most [`MAX_FACES`] faces are kept.
pub fn register_face(data: Arc<[u8]>, index: u32) -> Result<Font, Error> {
    register_into(&mut registry(), data, index)
}

/// [`register_face`] into one registry (the process's, or a test's own).
fn register_into(reg: &mut Registry, data: Arc<[u8]>, index: u32) -> Result<Font, Error> {
    let limit = reg.limit;
    let full = move || Error(format!("cannot register the font face: at most {limit} faces"));
    let program = match reg.programs.iter().position(|p| p.index == index && p.data[..] == data[..]) {
        Some(program) => program,
        None => {
            if reg.entries.len() >= reg.limit {
                return Err(full());
            }
            reg.programs.push(read_program(data, index)?);
            reg.programs.len() - 1
        }
    };
    let id = entry_for(reg, program, false, false).ok_or_else(full)?;
    Ok(Font::Face(id))
}

/// A registry of its own, with a limit, for tests (the process's one is shared by every test).
#[cfg(test)]
pub(crate) struct TestRegistry(Registry);

#[cfg(test)]
impl TestRegistry {
    pub(crate) fn new(limit: usize) -> TestRegistry {
        TestRegistry(Registry { limit, ..Registry::default() })
    }

    pub(crate) fn register(&mut self, data: Arc<[u8]>, index: u32) -> Result<Font, Error> {
        register_into(&mut self.0, data, index)
    }
}

/// Reads and checks one font face, measuring what the writer will need.
fn read_program(data: Arc<[u8]>, index: u32) -> Result<Program, Error> {
    let refuse = |why: String| Error(format!("cannot register the font face: {why}"));
    let font = FontRef::from_index(&data[..], index).map_err(|e| refuse(format!("it is not a readable font ({e})")))?;
    if font.charmap().mappings().next().is_none() {
        return Err(refuse("it has no Unicode character map".into()));
    }
    let outlines = [b"glyf", b"CFF ", b"CFF2"].iter().any(|t| font.table_data(Tag::new(t)).is_some());
    if !outlines {
        return Err(refuse("it has no outlines".into()));
    }
    let upem = font.head().map(|h| h.units_per_em()).unwrap_or(0);
    if upem == 0 {
        return Err(refuse("its units per em is zero".into()));
    }
    if let Ok(os2) = font.os2() {
        let fs_type = os2.fs_type();
        // Restricted licence, bitmap embedding only, and no subsetting: each forbids what the writer does.
        if fs_type & 0x0002 != 0 {
            return Err(refuse("its licence restricts embedding (OS/2 fsType)".into()));
        }
        if fs_type & 0x0200 != 0 {
            return Err(refuse("its licence allows bitmap embedding only (OS/2 fsType)".into()));
        }
        if fs_type & 0x0100 != 0 {
            return Err(refuse("its licence forbids subsetting (OS/2 fsType)".into()));
        }
    }
    let scale = 1000.0 / f32::from(upem);
    let m = font.metrics(Size::unscaled(), LocationRef::default());
    let head = font.head().map_err(|e| refuse(format!("its head table is unreadable ({e})")))?;
    let bbox = [head.x_min(), head.y_min(), head.x_max(), head.y_max()].map(|v| f32::from(v) * scale);
    let post = font.post().ok();
    let italic_angle = post.as_ref().map_or(m.italic_angle, |p| p.italic_angle().to_f32());
    let fixed_pitch = post.as_ref().is_some_and(|p| p.is_fixed_pitch() != 0) || m.is_monospace;
    let family = font.localized_strings(StringId::FAMILY_NAME).english_or_first().map(|s| s.to_string()).unwrap_or_default();
    let ps_name = font.localized_strings(StringId::POSTSCRIPT_NAME).english_or_first().map(|s| s.to_string()).unwrap_or_default();
    let attributes = font.attributes();
    let bold = attributes.weight.value() >= 600.0;
    let italic = attributes.style != skrifa::attribute::Style::Normal;
    // The subsetter must take the face before anything is drawn from it. A panic inside it is a
    // refusal too, not a crash of the caller.
    let trial = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        subsetter::subset_with_variations(&data[..], index, &[], &subsetter::GlyphRemapper::new())
    }));
    match trial {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => return Err(refuse(format!("the subsetter cannot read it ({e})"))),
        Err(_) => return Err(refuse("the subsetter cannot read it".into())),
    }
    let metrics = Metrics {
        ascent: m.ascent * scale,
        descent: m.descent.abs() * scale,
        cap_height: m.cap_height.unwrap_or(m.ascent) * scale,
        bbox,
        italic_angle,
        fixed_pitch,
    };
    Ok(Program {
        data,
        index,
        name: ps_name_for_pdf(&ps_name, &family),
        metrics,
        family: Font::family_for(&family),
        bold,
        italic,
        glyphs: HashMap::new(),
    })
}

/// A PDF name made from the PostScript name (or the family name): letters, digits and `-` only.
fn ps_name_for_pdf(ps: &str, family: &str) -> String {
    let source = if ps.is_empty() { family } else { ps };
    let name: String = source.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).take(63).collect();
    if name.is_empty() { "Face".to_string() } else { name }
}

/// The entry for `program` with these emphases, made when it is not there yet. `None` when the
/// registry is full.
fn entry_for(reg: &mut Registry, program: usize, bold: bool, italic: bool) -> Option<FaceId> {
    if let Some(i) = reg.entries.iter().position(|e| e.program == program && e.bold == bold && e.italic == italic) {
        return u32::try_from(i).ok().map(FaceId);
    }
    if reg.entries.len() >= reg.limit {
        return None;
    }
    reg.entries.push(Entry { program, bold, italic, drawn: HashMap::new() });
    u32::try_from(reg.entries.len() - 1).ok().map(FaceId)
}

/// The emphasised variant of a font. For a registered face, the same font with synthetic bold and/or
/// italic (a stroke and a skew), for a face that is not bold or italic itself. For a standard font,
/// the standard face of its family with the bold and oblique asked for, since the standard fonts
/// have those of their own; Symbol has neither and is returned unchanged. Returns `font` unchanged
/// when neither is asked for, or when the registry is full.
pub fn emphasized(font: Font, bold: bool, italic: bool) -> Font {
    if !bold && !italic {
        return font;
    }
    let Font::Face(id) = font else {
        return match family_and_style(font) {
            Some((family, b, i)) => Font::styled(family, b || bold, i || italic),
            None => font,
        };
    };
    let mut reg = registry();
    let Some((program, b, i)) = reg.entries.get(id.0 as usize).map(|e| (e.program, e.bold || bold, e.italic || italic)) else {
        return font;
    };
    entry_for(&mut reg, program, b, i).map_or(font, Font::Face)
}

/// The family and style `(bold, italic)` of a standard text font. `None` for Symbol, which has no
/// bold or oblique, and for a registered face.
fn family_and_style(font: Font) -> Option<(Family, bool, bool)> {
    Some(match font {
        Font::Helvetica => (Family::Sans, false, false),
        Font::HelveticaBold => (Family::Sans, true, false),
        Font::HelveticaOblique => (Family::Sans, false, true),
        Font::HelveticaBoldOblique => (Family::Sans, true, true),
        Font::TimesRoman => (Family::Serif, false, false),
        Font::TimesBold => (Family::Serif, true, false),
        Font::TimesItalic => (Family::Serif, false, true),
        Font::TimesBoldItalic => (Family::Serif, true, true),
        Font::Courier => (Family::Mono, false, false),
        Font::CourierBold => (Family::Mono, true, false),
        Font::CourierOblique => (Family::Mono, false, true),
        Font::CourierBoldOblique => (Family::Mono, true, true),
        Font::Symbol | Font::Face(_) => return None,
    })
}

/// Sets the fonts that draw a character the primary face lacks, in order. Replaces the earlier
/// list; faces past [`MAX_FALLBACKS`] and standard fonts are ignored.
pub fn set_fallback_faces(faces: &[Font]) {
    let mut reg = registry();
    let count = reg.entries.len();
    reg.fallbacks = faces
        .iter()
        .filter_map(|f| match f {
            Font::Face(id) if (id.0 as usize) < count => Some(*id),
            _ => None,
        })
        .take(MAX_FALLBACKS)
        .collect();
    for entry in &mut reg.entries {
        entry.drawn.clear();
    }
}

/// The glyph that draws `c` when `primary` is asked for it: the primary face's own glyph, else the
/// first fallback that has one. The glyph's entry carries the primary's emphasis. `None` when no
/// registered face has `c`.
pub(crate) fn glyph_for(primary: FaceId, c: char) -> Option<Glyph> {
    let mut reg = registry();
    let entry = reg.entries.get(primary.0 as usize)?;
    if let Some(known) = entry.drawn.get(&c) {
        return *known;
    }
    let (bold, italic) = (entry.bold, entry.italic);
    let mut found = None;
    for candidate in std::iter::once(primary).chain(reg.fallbacks.clone()) {
        let Some(program) = reg.entries.get(candidate.0 as usize).map(|e| e.program) else { continue };
        let Some(measured) = reg.programs.get_mut(program).and_then(|p| measure(p, c)) else { continue };
        let (gid, width) = measured;
        let emphasis = reg.entries[candidate.0 as usize].bold == bold && reg.entries[candidate.0 as usize].italic == italic;
        let entry = if emphasis { Some(candidate) } else { entry_for(&mut reg, program, bold, italic) };
        found = entry.map(|entry| Glyph { entry, program, gid, width });
        break;
    }
    if let Some(entry) = reg.entries.get_mut(primary.0 as usize) {
        entry.drawn.insert(c, found);
    }
    found
}

/// The glyph id and advance of `c` in a program, memoised; `None` when the program lacks `c`.
fn measure(program: &mut Program, c: char) -> Option<(u32, u16)> {
    let hit = match program.glyphs.get(&c) {
        Some(hit) => *hit,
        None => {
            let hit = measure_uncached(program, c);
            program.glyphs.insert(c, hit);
            hit
        }
    };
    (hit.0 != 0).then_some(hit)
}

fn measure_uncached(program: &Program, c: char) -> (u32, u16) {
    let Ok(font) = FontRef::from_index(&program.data[..], program.index) else { return (0, 0) };
    let gid = match font.charmap().map(c) {
        Some(gid) if gid.to_u32() != 0 => gid,
        _ => return (0, 0),
    };
    let upem = font.head().map(|h| f32::from(h.units_per_em())).unwrap_or(1000.0);
    // A glyph id past the font's glyphs has no advance: the character is not drawn from it.
    let Some(advance) = font.glyph_metrics(Size::unscaled(), LocationRef::default()).advance_width(GlyphId::new(gid.to_u32())) else {
        return (0, 0);
    };
    if !takes_glyph(program, gid.to_u32()) {
        return (0, 0);
    }
    let width = (advance * 1000.0 / upem).round().clamp(0.0, f32::from(u16::MAX)) as u16;
    (gid.to_u32(), width)
}

/// Whether the subsetter takes glyph `gid` of the program on its own, as the writer will take it.
/// A glyph it cannot read (a damaged outline, say) is not drawn from the face: its characters fall
/// back to the fallback faces or the standard font, instead of failing the export at write time.
fn takes_glyph(program: &Program, gid: u32) -> bool {
    let Ok(gid) = u16::try_from(gid) else { return false };
    let mut remapper = subsetter::GlyphRemapper::new();
    remapper.remap(gid);
    // A panic inside the subsetter refuses the glyph, as it refuses the face at registration.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| subsetter::subset_with_variations(&program.data[..], program.index, &[], &remapper)))
        .is_ok_and(|subset| subset.is_ok())
}

/// The standard face a registered face stands in for where a character has no glyph in any face.
pub(crate) fn standard_of(id: FaceId) -> Font {
    let reg = registry();
    match reg.entries.get(id.0 as usize).and_then(|e| reg.programs.get(e.program).map(|p| (p, e))) {
        Some((p, e)) => Font::styled(p.family, p.bold || e.bold, p.italic || e.italic),
        None => Font::Helvetica,
    }
}

/// Synthetic emphasis of a face: `(bold, italic)`. Standard fonts have none.
pub(crate) fn emphasis(id: FaceId) -> (bool, bool) {
    let reg = registry();
    reg.entries.get(id.0 as usize).map_or((false, false), |e| (e.bold, e.italic))
}

/// Metrics of the program a face draws from, in 1/1000 em.
pub(crate) fn metrics_of(id: FaceId) -> Option<Metrics> {
    let reg = registry();
    let entry = reg.entries.get(id.0 as usize)?;
    reg.programs.get(entry.program).map(|p| p.metrics.clone())
}

/// Copies what the writer needs of one font program and of the faces that use it.
pub(crate) struct ProgramSnapshot {
    pub data: Arc<[u8]>,
    pub index: u32,
    pub name: String,
    pub metrics: Metrics,
}

/// The program at `program`, as the writer needs it.
pub(crate) fn program_snapshot(program: usize) -> Option<ProgramSnapshot> {
    let reg = registry();
    reg.programs.get(program).map(|p| ProgramSnapshot { data: Arc::clone(&p.data), index: p.index, name: p.name.clone(), metrics: p.metrics.clone() })
}

/// The program and emphasis of a face: `(program, bold, italic)`.
pub(crate) fn face_program(id: FaceId) -> Option<(usize, bool, bool)> {
    let reg = registry();
    reg.entries.get(id.0 as usize).map(|e| (e.program, e.bold, e.italic))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_names_keep_letters_digits_and_dashes() {
        assert_eq!(ps_name_for_pdf("Noto Sans-Bold", "Noto Sans"), "Noto-Sans-Bold");
        assert_eq!(ps_name_for_pdf("", "Fam/ily"), "Fam-ily");
        assert_eq!(ps_name_for_pdf("", ""), "Face");
        assert_eq!(ps_name_for_pdf(&"x".repeat(100), "").len(), 63);
    }
}
