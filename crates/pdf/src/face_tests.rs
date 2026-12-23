//! Registered faces: reading and refusing, measuring, fallbacks, embedding and emphasis. The test
//! fonts are built here, glyph by glyph (rectangles), so no font file is kept in the repository.

use std::sync::Arc;

use crate::{Font, PdfDoc, Rgb, emphasized, register_face, set_fallback_faces};

/// One table of a test font.
struct Table {
    tag: [u8; 4],
    data: Vec<u8>,
}

/// What a test font has: characters with their advances (in font units), the units per em, the
/// OS/2 `fsType`, and whether it has outlines.
struct Spec<'a> {
    chars: &'a [(char, u16)],
    upem: u16,
    fs_type: u16,
    outlines: bool,
    /// The first character's glyph is a compound glyph made of itself.
    self_composite: bool,
}

fn be16(v: u16) -> [u8; 2] {
    v.to_be_bytes()
}

fn pad4(v: &mut Vec<u8>) {
    while !v.len().is_multiple_of(4) {
        v.push(0);
    }
}

/// A TrueType (sfnt) file with the given tables, sorted by tag as the format asks.
fn sfnt(mut tables: Vec<Table>) -> Vec<u8> {
    tables.sort_by_key(|t| t.tag);
    let count = tables.len() as u16;
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    let entry_selector = 15 - count.leading_zeros() as u16;
    let search = (1u16 << entry_selector) * 16;
    out.extend_from_slice(&be16(count));
    out.extend_from_slice(&be16(search));
    out.extend_from_slice(&be16(entry_selector));
    out.extend_from_slice(&be16(count * 16 - search));
    let mut offset = 12 + 16 * tables.len();
    for t in &tables {
        out.extend_from_slice(&t.tag);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(t.data.len() as u32).to_be_bytes());
        offset += t.data.len().div_ceil(4) * 4;
    }
    for t in &tables {
        out.extend_from_slice(&t.data);
        pad4(&mut out);
    }
    out
}

/// The glyph of one character: a rectangle `advance` wide, with an empty notdef at glyph 0.
fn glyph(advance: u16) -> Vec<u8> {
    let w = i16::try_from(advance).unwrap_or(i16::MAX);
    let (x0, x1) = (50i16, w - 50);
    let mut g = Vec::new();
    for v in [1i16, x0, 0, x1, 700] {
        g.extend_from_slice(&v.to_be_bytes());
    }
    g.extend_from_slice(&be16(3));
    g.extend_from_slice(&be16(0));
    g.extend_from_slice(&[1, 1, 1, 1]);
    // Points (x0,0), (x1,0), (x1,700), (x0,700) as deltas.
    for d in [x0, x1 - x0, 0, x0 - x1] {
        g.extend_from_slice(&d.to_be_bytes());
    }
    for d in [0i16, 0, 700, -700] {
        g.extend_from_slice(&d.to_be_bytes());
    }
    g
}

fn build_font(spec: &Spec) -> Vec<u8> {
    build_font_sharing(spec, &[])
}

/// [`build_font`], with each `(c, of)` pair mapping `c` to the glyph of `of` as well: two characters
/// that share a glyph, as many fonts draw a no-break space with the space's glyph.
fn build_font_sharing(spec: &Spec, shared: &[(char, char)]) -> Vec<u8> {
    let mut mapped: Vec<(u32, u16)> = Vec::new();
    let mut glyphs: Vec<Vec<u8>> = vec![Vec::new()];
    let mut advances: Vec<u16> = vec![spec.upem / 2];
    for (i, (c, adv)) in spec.chars.iter().enumerate() {
        if spec.self_composite && i == 0 {
            // numberOfContours -1, a zero bounding box, then one component: glyph 1 at offset (0, 0).
            let mut g = Vec::new();
            for v in [-1i16, 0, 0, 0, 0] {
                g.extend_from_slice(&v.to_be_bytes());
            }
            g.extend_from_slice(&be16(0x0003));
            g.extend_from_slice(&be16(1));
            g.extend_from_slice(&0i16.to_be_bytes());
            g.extend_from_slice(&0i16.to_be_bytes());
            glyphs.push(g);
        } else {
            glyphs.push(glyph(*adv));
        }
        advances.push(*adv);
        mapped.push((*c as u32, (i + 1) as u16));
    }
    for (c, of) in shared {
        if let Some(&(_, gid)) = mapped.iter().find(|(m, _)| *m == *of as u32) {
            mapped.push((*c as u32, gid));
        }
    }
    let n = glyphs.len() as u16;
    let mut tables = Vec::new();
    // head
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&be16(spec.upem));
    head[36..38].copy_from_slice(&be16(0));
    head[38..40].copy_from_slice(&be16(0));
    head[40..42].copy_from_slice(&be16(spec.upem));
    head[42..44].copy_from_slice(&be16(800));
    head[50..52].copy_from_slice(&be16(1));
    tables.push(Table { tag: *b"head", data: head });
    // hhea
    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[4..6].copy_from_slice(&be16(800));
    hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
    hhea[34..36].copy_from_slice(&be16(n));
    tables.push(Table { tag: *b"hhea", data: hhea });
    // maxp
    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&be16(n));
    tables.push(Table { tag: *b"maxp", data: maxp });
    // hmtx
    let mut hmtx = Vec::new();
    for a in &advances {
        hmtx.extend_from_slice(&be16(*a));
        hmtx.extend_from_slice(&50i16.to_be_bytes());
    }
    tables.push(Table { tag: *b"hmtx", data: hmtx });
    if spec.outlines {
        let mut glyf = Vec::new();
        let mut loca = Vec::new();
        for g in &glyphs {
            loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
            glyf.extend_from_slice(g);
            if glyf.len() % 2 == 1 {
                glyf.push(0);
            }
        }
        loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
        tables.push(Table { tag: *b"glyf", data: glyf });
        tables.push(Table { tag: *b"loca", data: loca });
    }
    // cmap, format 4 with one segment per character
    let mut segments = mapped.clone();
    segments.sort_by_key(|(c, _)| *c);
    let mut end = Vec::new();
    let mut start = Vec::new();
    let mut delta = Vec::new();
    for (c, gid) in &segments {
        end.extend_from_slice(&be16(*c as u16));
        start.extend_from_slice(&be16(*c as u16));
        delta.extend_from_slice(&be16(gid.wrapping_sub(*c as u16)));
    }
    end.extend_from_slice(&be16(0xFFFF));
    start.extend_from_slice(&be16(0xFFFF));
    delta.extend_from_slice(&be16(1));
    let seg_count = (segments.len() + 1) as u16;
    let mut sub = Vec::new();
    sub.extend_from_slice(&be16(4));
    sub.extend_from_slice(&be16(16 + 8 * seg_count));
    sub.extend_from_slice(&be16(0));
    sub.extend_from_slice(&be16(seg_count * 2));
    sub.extend_from_slice(&[0; 6]);
    sub.extend_from_slice(&end);
    sub.extend_from_slice(&be16(0));
    sub.extend_from_slice(&start);
    sub.extend_from_slice(&delta);
    sub.extend_from_slice(&vec![0u8; 2 * seg_count as usize]);
    let mut cmap = Vec::new();
    cmap.extend_from_slice(&be16(0));
    cmap.extend_from_slice(&be16(1));
    cmap.extend_from_slice(&be16(3));
    cmap.extend_from_slice(&be16(1));
    cmap.extend_from_slice(&12u32.to_be_bytes());
    cmap.extend_from_slice(&sub);
    tables.push(Table { tag: *b"cmap", data: cmap });
    // name: family (1) and PostScript (6)
    let family: Vec<u8> = "Test Sans".encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
    let ps: Vec<u8> = "TestSans-Regular".encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
    let mut name = Vec::new();
    name.extend_from_slice(&be16(0));
    name.extend_from_slice(&be16(2));
    name.extend_from_slice(&be16(6 + 12 * 2));
    for (id, len, off) in [(1u16, family.len(), 0usize), (6, ps.len(), family.len())] {
        name.extend_from_slice(&be16(3));
        name.extend_from_slice(&be16(1));
        name.extend_from_slice(&be16(0x0409));
        name.extend_from_slice(&be16(id));
        name.extend_from_slice(&be16(len as u16));
        name.extend_from_slice(&be16(off as u16));
    }
    name.extend_from_slice(&family);
    name.extend_from_slice(&ps);
    tables.push(Table { tag: *b"name", data: name });
    // OS/2 (version 0), with weight class and fsType
    let mut os2 = vec![0u8; 78];
    os2[4..6].copy_from_slice(&be16(400));
    os2[8..10].copy_from_slice(&be16(spec.fs_type));
    tables.push(Table { tag: *b"OS/2", data: os2 });
    // post (version 3: no glyph names)
    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
    tables.push(Table { tag: *b"post", data: post });
    sfnt(tables)
}

fn font_bytes(chars: &[(char, u16)]) -> Vec<u8> {
    build_font(&Spec { chars, upem: 1000, fs_type: 0, outlines: true, self_composite: false })
}

fn register(bytes: Vec<u8>) -> Font {
    register_face(Arc::from(bytes), 0).expect("the test font registers")
}

const BLACK: Rgb = [0, 0, 0];

fn text_of(doc: PdfDoc) -> String {
    String::from_utf8_lossy(&doc.finish().expect("the document writes")).into_owned()
}

#[test]
fn a_registry_keeps_at_most_its_limit_of_faces() {
    let mut reg = crate::face::TestRegistry::new(2);
    assert!(reg.register(Arc::from(font_bytes(&[('A', 600)])), 0).is_ok());
    assert!(reg.register(Arc::from(font_bytes(&[('A', 700)])), 0).is_ok());
    let err = reg.register(Arc::from(font_bytes(&[('A', 800)])), 0).expect_err("the third face is refused");
    assert!(err.to_string().contains("at most 2 faces"), "{err}");
    // Identical bytes are the face already kept, so they need no room.
    assert!(reg.register(Arc::from(font_bytes(&[('A', 600)])), 0).is_ok());
}

#[test]
fn a_face_without_a_character_map_is_refused() {
    let mut bytes = font_bytes(&[('A', 600)]);
    // Renamed to a tag that sorts in the same place, so the directory stays valid and only the map is gone.
    let at = table_record(&bytes, b"cmap").expect("the test font has a cmap");
    bytes[at..at + 4].copy_from_slice(b"cmaq");
    let err = register_face(Arc::from(bytes), 0).expect_err("no character map");
    assert!(err.to_string().contains("character map"), "{err}");
}

#[test]
fn the_same_bytes_give_the_same_face() {
    let bytes = font_bytes(&[('A', 600), ('B', 620)]);
    let a = register(bytes.clone());
    let b = register(bytes);
    assert_eq!(a, b);
    assert!(matches!(a, Font::Face(_)));
}

#[test]
fn faces_the_licence_or_the_subsetter_forbids_are_refused() {
    for fs_type in [0x0002u16, 0x0100, 0x0200] {
        let bytes = build_font(&Spec { chars: &[('A', 600)], upem: 1000, fs_type, outlines: true, self_composite: false });
        let err = register_face(Arc::from(bytes), 0).expect_err("a forbidden embedding is refused");
        assert!(err.to_string().contains("fsType"), "{err}");
    }
    // Preview and print: embedding for reading is allowed.
    let bytes = build_font(&Spec { chars: &[('A', 600)], upem: 1000, fs_type: 0x0004, outlines: true, self_composite: false });
    assert!(register_face(Arc::from(bytes), 0).is_ok());
}

#[test]
fn unreadable_fonts_and_fonts_without_outlines_are_refused() {
    assert!(register_face(Arc::from(b"not a font".to_vec()), 0).is_err());
    assert!(register_face(Arc::from(Vec::new()), 0).is_err());
    let bytes = build_font(&Spec { chars: &[('A', 600)], upem: 1000, fs_type: 0, outlines: false, self_composite: false });
    let err = register_face(Arc::from(bytes), 0).expect_err("no outlines");
    assert!(err.to_string().contains("outlines"), "{err}");
    assert!(register_face(Arc::from(font_bytes(&[('A', 600)])), 7).is_err(), "no face at index 7");
}

#[test]
fn advances_are_the_face_s_in_thousandths_of_an_em() {
    let bytes = build_font(&Spec { chars: &[('A', 1366), ('B', 500)], upem: 2048, fs_type: 0, outlines: true, self_composite: false });
    let face = register(bytes);
    assert_eq!(face.char_width('A'), 667);
    assert_eq!(face.char_width('B'), 244);
    assert!(face.can_encode('A'));
    let width = crate::text_width(face, 10.0, "AB");
    assert!((width - 9.11).abs() < 0.01, "{width}");
}

#[test]
fn a_missing_character_comes_from_a_fallback_face_or_the_standard_font() {
    let primary = register(font_bytes(&[('a', 500)]));
    let fallback = register(build_font(&Spec { chars: &[('Ж', 800)], upem: 1000, fs_type: 0, outlines: true, self_composite: false }));
    set_fallback_faces(&[fallback]);
    assert_eq!(primary.char_width('Ж'), 800);
    assert!(primary.can_encode('Ж'));
    set_fallback_faces(&[]);
    // Without a fallback, the character is measured as the standard font of the face draws it.
    assert_eq!(primary.char_width('Ж'), Font::Helvetica.char_width('Ж'));
    assert!(!primary.can_encode('Ж'));
    // A WinAnsi character the face lacks is measured by the standard font, as before.
    assert_eq!(primary.char_width('Z'), Font::Helvetica.char_width('Z'));
}

#[test]
fn a_page_of_text_embeds_its_subset_once_for_every_page() {
    let face = register(font_bytes(&[('H', 700), ('e', 500), ('l', 250), ('o', 560)]));
    let mut doc = PdfDoc::new();
    for _ in 0..200 {
        doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, face, BLACK, "Hello");
    }
    let bytes = doc.finish().expect("writes");
    let text = String::from_utf8_lossy(&bytes);
    assert_eq!(text.matches("/FontFile2 ").count(), 1, "one font program");
    assert_eq!(text.matches("/Subtype /Type0").count(), 1, "one Type0 font");
    assert!(text.contains("/Encoding /Identity-H"));
    assert!(text.contains("/Subtype /CIDFontType2"));
    assert!(text.contains("/ToUnicode"));
    assert!(bytes.len() < 200 * 1024, "{} bytes", bytes.len());
}

#[test]
fn a_page_of_text_stays_small_and_its_glyphs_are_numbered_in_first_use_order() {
    let face = register(font_bytes(&[('a', 500), ('b', 520), ('c', 540)]));
    let mut doc = PdfDoc::new();
    let long: String = "abc".repeat(100);
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, face, BLACK, &long);
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, face, BLACK, "cba");
    let text = text_of(doc);
    // 'a' is CID 1, 'b' CID 2 and 'c' CID 3, in the order they were first drawn.
    assert!(text.contains("<000100020003000100020003"), "the first page's codes");
    assert!(text.contains("<000300020001>"), "the second page reuses the same CIDs");
    assert!(text.contains("<0001> <0061>"), "ToUnicode maps CID 1 to a");
    assert!(text.contains("<0003> <0063>"), "ToUnicode maps CID 3 to c");
    assert!(text.len() < 100 * 1024, "{} bytes", text.len());
}

#[test]
fn emphasis_strokes_bold_and_skews_italic_without_a_second_program() {
    let plain = register(font_bytes(&[('x', 500)]));
    let bold = emphasized(plain, true, false);
    let both = emphasized(plain, true, true);
    assert_ne!(plain, bold);
    assert_ne!(bold, both);
    assert_eq!(emphasized(Font::Helvetica, true, true), Font::HelveticaBoldOblique, "a standard font takes its family's bold and oblique");
    let mut doc = PdfDoc::new();
    let pg = doc.add_page(612.0, 792.0);
    pg.text(72.0, 72.0, 12.0, both, BLACK, "xx");
    let text = text_of(doc);
    assert!(text.contains("2 Tr"), "render mode 2 for synthetic bold");
    assert!(text.contains(" RG"), "the stroke colour is set");
    assert_eq!(text.matches("/FontFile2 ").count(), 1, "the emphasised variant shares the program");
}

/// The position of a table's record in an sfnt file's directory.
fn table_record(font: &[u8], tag: &[u8; 4]) -> Option<usize> {
    let count = usize::from(u16::from_be_bytes([*font.get(4)?, *font.get(5)?]));
    (0..count).map(|i| 12 + 16 * i).find(|rec| font.get(*rec..*rec + 4) == Some(tag))
}

/// The byte offset of a table in an sfnt file, from its directory.
fn table_offset(font: &[u8], tag: &[u8; 4]) -> Option<usize> {
    let rec = table_record(font, tag)?;
    let off = font.get(rec + 8..rec + 12)?;
    Some(u32::from_be_bytes([off[0], off[1], off[2], off[3]]) as usize)
}

/// Draws one character of a face into a new document and writes it: a face that is refused is not
/// drawn, and a registered one must write as a PDF (nothing may panic or hang).
fn draw_and_write(bytes: Vec<u8>, c: char) {
    let Ok(face) = register_face(Arc::from(bytes), 0) else { return };
    let mut doc = PdfDoc::new();
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, face, BLACK, &c.to_string());
    let pdf = doc.finish().expect("a registered face writes, or its glyph falls back to the standard font");
    assert!(pdf.starts_with(b"%PDF-"), "a PDF");
}

/// Points the outline of glyph `gid` past the end of the glyf table. The font still reads and its
/// trial subset passes (that reads no glyph), but the subsetter cannot take this glyph.
fn damage_glyph(font: &mut [u8], gid: usize) {
    let loca = table_offset(font, b"loca").expect("the test font has loca");
    // The test fonts use long loca entries: glyph `gid` ends at entry `gid + 1`.
    let at = loca + 4 * (gid + 1);
    font[at..at + 4].copy_from_slice(&0x0FFF_FFFFu32.to_be_bytes());
}

#[test]
fn a_glyph_the_subsetter_cannot_take_falls_back_instead_of_failing_the_export() {
    let mut bytes = font_bytes(&[('A', 600), ('B', 600)]);
    damage_glyph(&mut bytes, 2);
    let face = register(bytes);
    assert_eq!(face.char_width('A'), 600, "the intact glyph keeps its advance");
    assert_eq!(face.char_width('B'), Font::Helvetica.char_width('B'), "the damaged glyph is measured as the standard font draws it");
    let mut doc = PdfDoc::new();
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, face, BLACK, "AB A");
    let text = text_of(doc);
    assert!(text.contains("/FontFile2 "), "the intact glyphs are embedded");
}

#[test]
fn hostile_font_bytes_are_refused_or_bounded_and_never_panic() {
    let good = font_bytes(&[('A', 600), ('B', 600)]);
    // Every truncation point: refused or accepted, never a panic.
    for cut in (0..good.len()).step_by(7) {
        let _ = register_face(Arc::from(good[..cut].to_vec()), 0);
    }
    // Zero units per em is refused.
    let zero = build_font(&Spec { chars: &[('A', 600)], upem: 0, fs_type: 0, outlines: true, self_composite: false });
    assert!(register_face(Arc::from(zero), 0).is_err());
    // A glyph that is a compound of itself: the closure stops at the glyph it already has.
    let looped = build_font(&Spec { chars: &[('A', 600)], upem: 1000, fs_type: 0, outlines: true, self_composite: true });
    draw_and_write(looped, 'A');
    // A cmap that maps past the glyphs the maxp table declares.
    let mut short = font_bytes(&[('A', 600), ('B', 600)]);
    let at = table_offset(&short, b"maxp").expect("the test font has maxp");
    short[at + 4..at + 6].copy_from_slice(&be16(1));
    draw_and_write(short, 'B');
}

/// The `Tm` line of a text written to a PDF, and its skew (the third entry of its matrix).
fn text_skew(text: &str) -> f32 {
    let tm = text.lines().find(|line| line.ends_with(" Tm")).expect("the text is positioned with Tm");
    tm.split_whitespace().nth(2).and_then(|v| v.parse().ok()).expect("the matrix has a skew entry")
}

#[test]
fn characters_that_share_a_glyph_each_copy_as_themselves() {
    // A no-break space drawn with the glyph of 'A', as many fonts draw it with the space's glyph.
    let spec = Spec { chars: &[('A', 600), ('B', 600)], upem: 1000, fs_type: 0, outlines: true, self_composite: false };
    let face = register(build_font_sharing(&spec, &[('\u{a0}', 'A')]));
    let mut doc = PdfDoc::new();
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, face, BLACK, "A\u{a0}B");
    let text = text_of(doc);
    assert!(text.contains("<0001> <0041>"), "CID 1 copies as A");
    assert!(text.contains("<0001> <00A0>"), "the no-break space has a font of its own, whose CID 1 copies as it");
}

#[test]
fn a_large_face_maps_every_character_to_unicode_in_chunks() {
    // 150 characters from U+0100: the ToUnicode map is written in chunks of 100 entries.
    let chars: Vec<(char, u16)> = (0..150u32).map(|i| (char::from_u32(0x100 + i).expect("a letter"), 500)).collect();
    let face = register(font_bytes(&chars));
    let text: String = chars.iter().map(|(c, _)| *c).collect();
    let mut doc = PdfDoc::new();
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, face, BLACK, &text);
    let pdf = text_of(doc);
    assert!(pdf.contains("100 beginbfchar\n") && pdf.contains("50 beginbfchar\n"), "two chunks of 100 and 50 entries");
    assert!(pdf.contains("<0065> <0164>"), "CID 101 copies as U+0164");
    assert!(pdf.contains("<0096> <0195>"), "the last CID copies as U+0195");
}

#[test]
fn cids_past_255_are_two_bytes_each() {
    let chars: Vec<(char, u16)> = (0..300u32).map(|i| (char::from_u32(0x100 + i).expect("a letter"), 500)).collect();
    let face = register(font_bytes(&chars));
    let text: String = chars.iter().map(|(c, _)| *c).collect();
    let mut doc = PdfDoc::new();
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, face, BLACK, &text);
    let pdf = text_of(doc);
    assert!(pdf.contains("<0100> <01FF>"), "CID 256 copies as U+01FF");
    assert!(pdf.contains("012B012C>"), "the last two CIDs, 299 and 300, are drawn as four hex digits each");
}

#[test]
fn synthetic_italic_skews_the_text_matrix_and_plain_text_is_not_skewed() {
    let plain = register(font_bytes(&[('x', 500)]));
    let slanted = emphasized(plain, false, true);
    let mut doc = PdfDoc::new();
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, slanted, BLACK, "xx");
    let skew = text_skew(&text_of(doc));
    assert!((skew - 0.2126).abs() < 0.001, "the skew of 12 degrees: {skew}");
    let mut doc = PdfDoc::new();
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, plain, BLACK, "xx");
    assert_eq!(text_skew(&text_of(doc)), 0.0);
}

#[test]
fn synthetic_bold_strokes_shaped_arabic_text_too() {
    let face = register(font_bytes(&[('x', 500)]));
    let bold = emphasized(face, true, false);
    let mut doc = PdfDoc::new();
    // Arabic: "marhaba", shaped with the Arabic faces rather than the registered face.
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, bold, BLACK, "\u{645}\u{631}\u{62d}\u{628}\u{627}");
    let text = text_of(doc);
    assert!(text.contains("2 Tr"), "the shaped Arabic is stroked as bold text is");
}

#[test]
fn a_standard_font_takes_the_bold_or_oblique_of_its_family() {
    assert_eq!(emphasized(Font::Helvetica, true, false), Font::HelveticaBold, "a bold answer is not dropped");
    assert_eq!(emphasized(Font::Helvetica, true, true), Font::HelveticaBoldOblique);
    assert_eq!(emphasized(Font::TimesRoman, false, true), Font::TimesItalic);
    assert_eq!(emphasized(Font::CourierOblique, true, false), Font::CourierBoldOblique);
    assert_eq!(emphasized(Font::Symbol, true, true), Font::Symbol, "Symbol has no bold or oblique");
    assert_eq!(emphasized(Font::TimesBold, false, false), Font::TimesBold, "no emphasis asked: unchanged");
}

/// The text runs of a content stream in order: each run's render mode (`Tr`), its text matrix
/// (`Tm`, the last one before it) and its string.
fn runs_of(text: &str) -> Vec<(f32, [f32; 6], String)> {
    let mut mode = 0.0;
    let mut matrix = [0.0; 6];
    let mut runs = Vec::new();
    for line in text.lines() {
        if let Some(v) = line.strip_suffix(" Tr") {
            mode = v.parse().unwrap_or(f32::NAN);
        } else if let Some(v) = line.strip_suffix(" Tm") {
            let values: Vec<f32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            matrix = values.try_into().unwrap_or([f32::NAN; 6]);
        } else if let Some(body) = line.strip_suffix(" Tj") {
            runs.push((mode, matrix, body.to_string()));
        }
    }
    runs
}

#[test]
fn a_fallback_character_under_synthetic_italic_is_slanted_once() {
    // The face has only 'a', so 'Z' comes from the standard oblique, which is already slanted.
    let italic = emphasized(register(font_bytes(&[('a', 500)])), false, true);
    let mut doc = PdfDoc::new();
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, italic, BLACK, "aZa");
    let runs = runs_of(&text_of(doc));
    assert_eq!(runs.len(), 3, "one run per face or fallback piece: {runs:?}");
    let [face_a, fallback_z, face_a_again] = [&runs[0], &runs[1], &runs[2]];
    assert_eq!(face_a.2, "<0001>");
    assert!(face_a.1[2] > 0.2, "the face's own 'a' is skewed by the synthetic italic: {:?}", face_a.1);
    assert_eq!(fallback_z.2, "(Z)");
    assert_eq!(fallback_z.1[2], 0.0, "'Z' is not skewed a second time: {:?}", fallback_z.1);
    // 'Z' starts after the 'a' (500 units at 12 points), on the baseline of the line.
    assert!((fallback_z.1[4] - 78.0).abs() < 0.01 && (fallback_z.1[5] - 720.0).abs() < 0.01, "{:?}", fallback_z.1);
    assert!(face_a_again.1[2] > 0.2, "the face's 'a' after 'Z' is skewed again: {:?}", face_a_again.1);
    // 'Z' is 611 units wide in the standard face, so the last 'a' starts 611 units further on.
    let expected = 72.0 + (500.0 + 611.0) * 12.0 / 1000.0;
    assert!((face_a_again.1[4] - expected).abs() < 0.01, "{:?}", face_a_again.1);
}

#[test]
fn a_fallback_character_under_synthetic_bold_is_not_stroked_on_top_of_bold() {
    let bold = emphasized(register(font_bytes(&[('a', 500)])), true, false);
    let mut doc = PdfDoc::new();
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, bold, BLACK, "aZa");
    let runs = runs_of(&text_of(doc));
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert_eq!(runs[0].0, 2.0, "the face's own 'a' is stroked as synthetic bold");
    assert_eq!(runs[1].2, "(Z)");
    assert_eq!(runs[1].0, 0.0, "'Z' is drawn by the standard bold, not stroked a second time");
    assert_eq!(runs[2].0, 2.0, "the face's 'a' after 'Z' is stroked again");
}

#[test]
fn a_plain_face_text_keeps_one_matrix_and_no_render_mode_change() {
    // Without emphasis there is no run to skew or stroke differently: one matrix, render mode 0.
    let plain = register(font_bytes(&[('a', 500)]));
    let mut doc = PdfDoc::new();
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, plain, BLACK, "aa");
    let runs = runs_of(&text_of(doc));
    assert!(runs.iter().all(|r| r.0 == 0.0 && r.1[2] == 0.0), "{runs:?}");
}

#[test]
fn a_cjk_fallback_keeps_the_synthetic_italic_because_its_font_has_no_oblique() {
    // The CID font is upright, so the face's synthetic skew is the only slant a CJK character gets.
    let italic = emphasized(register(font_bytes(&[('a', 500)])), false, true);
    let mut doc = PdfDoc::new();
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, italic, BLACK, "a\u{4e2d}");
    let runs = runs_of(&text_of(doc));
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert!(runs[1].1[2] > 0.2, "the CJK character is skewed by the synthetic italic: {:?}", runs[1].1);
}

/// The skew (third entry) of the last `cm` line of a content stream, the transform of shaped text.
fn cm_skew(text: &str) -> f32 {
    let cm = text.lines().rfind(|line| line.ends_with(" cm")).expect("shaped text is placed with cm");
    cm.split_whitespace().nth(2).and_then(|v| v.parse().ok()).expect("the matrix has a skew entry")
}

/// The text matrix of a line that sets its font, position and string at once, as shaped text does:
/// the six numbers before `Tm`.
fn inline_matrix(line: &str) -> Option<[f32; 6]> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let at = tokens.iter().position(|t| *t == "Tm")?;
    let values: Vec<f32> = tokens.get(at.checked_sub(6)?..at)?.iter().filter_map(|v| v.parse().ok()).collect();
    values.try_into().ok()
}

#[test]
fn latin_letters_in_shaped_arabic_under_synthetic_italic_are_slanted_once() {
    let italic = emphasized(register(font_bytes(&[('x', 500)])), false, true);
    let mut doc = PdfDoc::new();
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, italic, BLACK, "\u{645}ab");
    let text = text_of(doc);
    // The shaped text sits in a space skewed by the synthetic italic. The letters are drawn in their
    // own oblique, so their text matrix must take that skew back out.
    let letters = text.lines().find(|l| l.ends_with("(ab) Tj")).expect("the Latin letters are drawn");
    let matrix = inline_matrix(letters).expect("the letters have a text matrix");
    let shear = matrix[2] + cm_skew(&text);
    assert!(shear.abs() < 0.001, "the letters are not skewed a second time: {shear} ({letters})");
}

#[test]
fn latin_letters_in_shaped_arabic_under_synthetic_bold_are_not_stroked() {
    let bold = emphasized(register(font_bytes(&[('x', 500)])), true, false);
    let mut doc = PdfDoc::new();
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, bold, BLACK, "\u{645}ab");
    let text = text_of(doc);
    // The render mode in effect at each drawn line: the last `Tr` before it.
    let mut mode = 0.0;
    let mut drawn = Vec::new();
    for line in text.lines() {
        if let Some(v) = line.strip_suffix(" Tr") {
            mode = v.parse().unwrap_or(f32::NAN);
        } else if line.ends_with(" Tj") {
            drawn.push((mode, line.to_string()));
        }
    }
    let letters = drawn.iter().find(|(_, l)| l.ends_with("(ab) Tj")).expect("the Latin letters are drawn");
    assert_eq!(letters.0, 0.0, "the letters are drawn in the standard bold, not stroked on top of it: {drawn:?}");
    assert!(drawn.iter().any(|(m, _)| *m == 2.0), "the Arabic glyphs keep the synthetic bold: {drawn:?}");
}

#[test]
fn the_widths_of_a_program_are_written_once_however_many_aliases_it_has() {
    // 200 glyphs are drawn, and 200 more characters draw one of them as an alias each.
    let base: Vec<(char, u16)> = (0..200u32).map(|i| (char::from_u32(0x100 + i).expect("a letter"), 500 + i as u16)).collect();
    let shared: Vec<(char, char)> = (0..200u32).map(|i| (char::from_u32(0x400 + i).expect("a letter"), '\u{100}')).collect();
    let spec = Spec { chars: &base, upem: 1000, fs_type: 0, outlines: true, self_composite: false };
    let face = register(build_font_sharing(&spec, &shared));
    let drawn: String = base.iter().map(|(c, _)| *c).chain(shared.iter().map(|(c, _)| *c)).collect();
    let mut doc = PdfDoc::new();
    doc.add_page(612.0, 792.0).text(72.0, 72.0, 12.0, face, BLACK, &drawn);
    let text = text_of(doc);
    // Each alias is a font of its own; the 200 glyph widths belong to the program and are written once.
    assert_eq!(text.matches("1 [500 501 502").count(), 1, "the widths are written once, not once per font");
    assert!(text.len() < 200 * 1024, "{} bytes", text.len());
}
