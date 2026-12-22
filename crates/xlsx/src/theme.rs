//! `theme1.xml`: colour scheme and font scheme.
//!
//! In the file the colour scheme is ordered dk1, lt1, dk2, lt2, accent1–6, hlink, folHlink,
//! while cell colour `theme` indices (and the model's `Theme.colors`) use lt1, dk1, lt2, dk2, ….

use std::fmt::Write as _;
use std::ops::Range;

use gridcraft_model::Theme;
use quick_xml::Reader;
use quick_xml::events::Event;

use crate::drawing::keep;
use crate::xml::{self, El, esc_attr};

const MAX_SCRIPT_FONTS: usize = 64;
const MAX_SCRIPT_FONT_CHARS: usize = 256;

const SLOTS: [(&str, usize); 12] = [
    ("dk1", 1),
    ("lt1", 0),
    ("dk2", 3),
    ("lt2", 2),
    ("accent1", 4),
    ("accent2", 5),
    ("accent3", 6),
    ("accent4", 7),
    ("accent5", 8),
    ("accent6", 9),
    ("hlink", 10),
    ("folHlink", 11),
];

fn scheme_rgb(e: &El) -> Option<u32> {
    if let Some(c) = e.child("srgbClr").and_then(|c| c.attr("val")) {
        return u32::from_str_radix(c.trim(), 16).ok().map(|v| v & 0xFFFFFF);
    }
    if let Some(c) = e.child("sysClr") {
        if let Some(v) = c.attr("lastClr").and_then(|v| u32::from_str_radix(v.trim(), 16).ok()) {
            return Some(v & 0xFFFFFF);
        }
        return match c.attr("val") {
            Some("windowText") => Some(0x000000),
            Some("window") => Some(0xFFFFFF),
            _ => None,
        };
    }
    None
}

/// The typeface of `<fontScheme>/<font>/<kind>` (`latin`, `ea` or `cs`), `None` when absent or
/// empty (an empty typeface means "not set" and must not overwrite the default).
fn typeface<'a>(fs: &'a El, font: &str, kind: &str) -> Option<&'a str> {
    fs.path(&[font, kind]).and_then(|e| e.attr("typeface")).filter(|f| !f.is_empty())
}

pub fn read_theme(root: &El) -> Theme {
    let mut t = Theme::default();
    if let Some(n) = root.attr("name") {
        t.name = n.to_string();
    }
    let Some(el) = root.child("themeElements") else { return t };
    if let Some(cs) = el.child("clrScheme") {
        for (name, idx) in SLOTS {
            if let Some(v) = cs.child(name).and_then(scheme_rgb)
                && let Some(slot) = t.colors.get_mut(idx)
            {
                *slot = v;
            }
        }
    }
    if let Some(fs) = el.child("fontScheme") {
        if let Some(f) = typeface(fs, "majorFont", "latin") {
            t.major_font = f.to_string();
        }
        if let Some(f) = typeface(fs, "minorFont", "latin") {
            t.minor_font = f.to_string();
        }
        if let Some(f) = typeface(fs, "majorFont", "ea") {
            t.major_font_ea = f.to_string();
        }
        if let Some(f) = typeface(fs, "minorFont", "ea") {
            t.minor_font_ea = f.to_string();
        }
        if let Some(f) = typeface(fs, "majorFont", "cs") {
            t.major_font_cs = f.to_string();
        }
        if let Some(f) = typeface(fs, "minorFont", "cs") {
            t.minor_font_cs = f.to_string();
        }
        t.major_font_scripts = fs.child("majorFont").map(script_fonts).unwrap_or_default();
        t.minor_font_scripts = fs.child("minorFont").map(script_fonts).unwrap_or_default();
    }
    t
}

/// Keep the original theme's line list while reading the workbook's worksheet drawings.
pub(crate) fn read_outline_theme(root: &El, theme: &Theme) -> Option<crate::drawing::OutlineTheme> {
    use craft_drawingml::color::{ColorScheme, Rgba};
    use craft_drawingml::{part::NoSource, read::line};

    let list = root.path(&["themeElements", "fmtScheme", "lnStyleLst"])?;
    let colors = SLOTS.map(|(_, index)| {
        let [_, r, g, b] = theme.colors.get(index).copied().unwrap_or_default().to_be_bytes();
        Rgba::rgb(r, g, b)
    });
    let lines = list.kids("ln").take(16).map(|entry| line(&mut NoSource, &crate::chart::to_craft_el(entry))).collect();
    Some(crate::drawing::OutlineTheme { colors: ColorScheme::new(&theme.name, colors), lines })
}

/// The `<a:font script typeface>` entries of a font collection, in file order. A hostile file is
/// held to [`MAX_SCRIPT_FONTS`] entries of at most [`MAX_SCRIPT_FONT_CHARS`] characters each.
fn script_fonts(collection: &El) -> Vec<(String, String)> {
    let capped = |v: Option<&str>| v.unwrap_or_default().chars().take(MAX_SCRIPT_FONT_CHARS).collect::<String>();
    collection.kids("font").take(MAX_SCRIPT_FONTS).map(|e| (capped(e.attr("script")), capped(e.attr("typeface")))).collect()
}

fn script_fonts_xml(fonts: &[(String, String)]) -> String {
    fonts.iter().map(|(script, face)| format!("<a:font script=\"{}\" typeface=\"{}\"/>", esc_attr(script), esc_attr(face))).collect()
}

/// A minimal, schema-complete theme part for `t`.
pub fn write_theme(t: &Theme) -> String {
    let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
    let name = if t.name.is_empty() { "Craft" } else { &t.name };
    let _ = write!(s, "<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"{}\"><a:themeElements>", esc_attr(name));
    let _ = write!(s, "<a:clrScheme name=\"{}\">", esc_attr(name));
    for (slot, idx) in SLOTS {
        let rgb = t.colors.get(idx).copied().unwrap_or(0) & 0xFFFFFF;
        let _ = write!(s, "<a:{slot}><a:srgbClr val=\"{rgb:06X}\"/></a:{slot}>");
    }
    s.push_str("</a:clrScheme>");
    let _ = write!(
        s,
        "<a:fontScheme name=\"{}\"><a:majorFont><a:latin typeface=\"{}\"/><a:ea typeface=\"{}\"/><a:cs typeface=\"{}\"/>{}</a:majorFont><a:minorFont><a:latin typeface=\"{}\"/><a:ea typeface=\"{}\"/><a:cs typeface=\"{}\"/>{}</a:minorFont></a:fontScheme>",
        esc_attr(name),
        esc_attr(&t.major_font),
        esc_attr(&t.major_font_ea),
        esc_attr(&t.major_font_cs),
        script_fonts_xml(&t.major_font_scripts),
        esc_attr(&t.minor_font),
        esc_attr(&t.minor_font_ea),
        esc_attr(&t.minor_font_cs),
        script_fonts_xml(&t.minor_font_scripts)
    );
    // The file's own format scheme when the model kept it: shapes refer to its styles by index, so
    // a save that rewrote it would change the untouched ones.
    if t.format_scheme.is_empty() {
        push_generic_format_scheme(&mut s);
    } else {
        s.push_str(&t.format_scheme);
    }
    s.push_str("</a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>");
    s
}

/// GridCraft's own format scheme, for a workbook whose file had none: three entries per list, as
/// the schema requires.
fn push_generic_format_scheme(s: &mut String) {
    s.push_str("<a:fmtScheme name=\"Craft\"><a:fillStyleLst>");
    for _ in 0..3 {
        s.push_str("<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>");
    }
    s.push_str("</a:fillStyleLst><a:lnStyleLst>");
    for w in [6350, 12700, 19050] {
        let _ = write!(
            s,
            "<a:ln w=\"{w}\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:prstDash val=\"solid\"/></a:ln>"
        );
    }
    s.push_str("</a:lnStyleLst><a:effectStyleLst>");
    for _ in 0..3 {
        s.push_str("<a:effectStyle><a:effectLst/></a:effectStyle>");
    }
    s.push_str("</a:effectStyleLst><a:bgFillStyleLst>");
    for _ in 0..3 {
        s.push_str("<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>");
    }
    s.push_str("</a:bgFillStyleLst></a:fmtScheme>");
}

/// The longest format scheme kept, in bytes of XML: a file's styles take a few kilobytes, so a
/// longer one (a hostile file) is not kept and the workbook gets GridCraft's own.
const MAX_FORMAT_SCHEME_BYTES: usize = 64 * 1024;

const DML: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

/// The fill that stands in for a picture fill of the file's format scheme: a colour fill of the
/// shape's own colour, in the same place, so the styles that refer to the scheme by index keep
/// their index.
const COLOUR_FILL: &str = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";

/// The theme's format scheme as the save writes it.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct FormatScheme {
    /// The scheme's XML, empty when the theme has none the save can keep.
    pub(crate) xml: String,
    /// The picture fills of the scheme that were saved as colour fills (see [`format_scheme`]).
    pub(crate) pictures: usize,
}

/// The theme's format scheme, read from the part's `bytes`, as the save writes it. Shapes refer to
/// its styles by index, so the scheme is kept as the file wrote it, with the namespace declarations
/// its prefixes need: a rebuilt one loses prefixes and namespaces. A picture fill is the one part
/// that cannot be kept, because its image is a relationship of the theme, which the save does not
/// carry: it is saved as a colour fill in its place, so the indices stay right. A scheme that still
/// refers to a relationship, or is too long to keep (a hostile file), is not kept, and the workbook
/// gets GridCraft's own.
pub(crate) fn format_scheme(bytes: &[u8]) -> FormatScheme {
    let data = xml::to_utf8(bytes);
    let Ok(text) = std::str::from_utf8(&data) else { return FormatScheme::default() };
    let Some(span) = fmt_scheme_span(text) else { return FormatScheme::default() };
    let raw = &text[span];
    if raw.len() > MAX_FORMAT_SCHEME_BYTES {
        return FormatScheme::default();
    }
    // The saved theme declares `a:` as DrawingML, so an input whose `a:` means anything else cannot
    // keep its scheme as it is. The declarations of the theme's root go to the scheme itself, except
    // that one, so its prefixes resolve in the saved theme.
    let root = keep::root_declarations(text);
    if root.iter().any(|(p, uri)| p == "a" && uri != DML) {
        return FormatScheme::default();
    }
    let scope: Vec<(String, String)> = root.into_iter().filter(|(p, uri)| !(p == "a" && uri == DML)).collect();
    let frag = keep::add_decls(raw, &scope, &keep::root_declarations(raw));
    let prefixes = keep::rel_prefixes(&frag);
    let mut out = String::with_capacity(frag.len());
    let mut last = 0;
    let mut pictures = 0;
    for entry in fill_entries(&frag) {
        if keep::refers_to_relationship(&frag[entry.clone()], &prefixes) {
            out.push_str(&frag[last..entry.start]);
            out.push_str(COLOUR_FILL);
            last = entry.end;
            pictures += 1;
        }
    }
    out.push_str(&frag[last..]);
    // GridCraft's own scheme is what the save writes for a theme that had none: read back, it is
    // not kept, so the theme reads back as it was saved.
    let mut own = String::new();
    push_generic_format_scheme(&mut own);
    if out.len() > MAX_FORMAT_SCHEME_BYTES || out == own || keep::refers_to_relationship(&out, &prefixes) {
        return FormatScheme::default();
    }
    FormatScheme { xml: out, pictures }
}

/// The byte range of the `fmtScheme` of the theme's `themeElements`, from its start tag to its end
/// tag. `None` when the theme has none, or it is empty (nothing to keep).
fn fmt_scheme_span(text: &str) -> Option<Range<usize>> {
    let mut reader = Reader::from_str(text);
    // The elements open at the current event, by local name.
    let mut open: Vec<String> = vec![];
    let mut start = 0;
    let mut scheme_start = None;
    loop {
        let event = reader.read_event().ok()?;
        let end = usize::try_from(reader.buffer_position()).ok()?;
        match event {
            Event::Eof => return None,
            Event::Start(e) => {
                let local = e.local_name().as_ref().to_string();
                if scheme_start.is_none() && in_theme_elements(&open) && local == "fmtScheme" {
                    scheme_start = Some(start);
                }
                open.push(local);
            }
            Event::Empty(e) => {
                if in_theme_elements(&open) && e.local_name().as_ref() == "fmtScheme" {
                    return None;
                }
            }
            Event::End(_) => {
                open.pop();
                if let Some(from) = scheme_start
                    && open.len() == 2
                {
                    return Some(from..end);
                }
            }
            _ => {}
        }
        start = end;
    }
}

/// Whether the element about to open stands directly in `themeElements` (`open` lists the elements
/// open now, the theme's root first).
fn in_theme_elements(open: &[String]) -> bool {
    open.len() == 2 && open[1] == "themeElements"
}

/// The byte ranges of the fills of a format scheme (`frag`, the element from its start tag to its
/// end tag): each child of its `fillStyleLst` and `bgFillStyleLst`.
fn fill_entries(frag: &str) -> Vec<Range<usize>> {
    let mut reader = Reader::from_str(frag);
    // The elements open at the current event, by local name: the scheme, then its list.
    let mut open: Vec<String> = vec![];
    let mut out = vec![];
    let mut start = 0;
    let mut entry_start = 0;
    while let Ok(event) = reader.read_event() {
        let Ok(end) = usize::try_from(reader.buffer_position()) else { break };
        match event {
            Event::Eof => break,
            Event::Start(e) => {
                if in_fill_list(&open) {
                    entry_start = start;
                }
                open.push(e.local_name().as_ref().to_string());
            }
            Event::Empty(_) => {
                if in_fill_list(&open) {
                    out.push(start..end);
                }
            }
            Event::End(_) => {
                open.pop();
                if in_fill_list(&open) {
                    out.push(entry_start..end);
                }
            }
            _ => {}
        }
        start = end;
    }
    out
}

/// Whether the element about to open, or the one just closed, is a child of a fill list.
fn in_fill_list(open: &[String]) -> bool {
    open.len() == 2 && matches!(open[1].as_str(), "fillStyleLst" | "bgFillStyleLst")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Japanese Office theme: the heading font sets latin, ea and cs; the body font only ea.
    const EA_THEME: &str = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office Theme"><a:themeElements><a:clrScheme name="Office"/><a:fontScheme name="Office"><a:majorFont><a:latin typeface="Calibri"/><a:ea typeface="游ゴシック"/><a:cs typeface="Arial"/></a:majorFont><a:minorFont><a:ea typeface="ＭＳ Ｐゴシック"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#;

    #[test]
    fn roundtrip() {
        let mut t = Theme::default();
        t.colors[0] = 0xFEFEFE;
        t.colors[1] = 0x101010;
        t.colors[9] = 0x123456;
        t.major_font = "Cambria".into();
        t.name = "Mine".into();
        let x = write_theme(&t);
        let back = read_theme(&crate::xml::parse(x.as_bytes()).unwrap());
        assert_eq!(back, t);
    }

    #[test]
    fn ea_and_cs_typefaces_roundtrip() {
        let t = read_theme(&crate::xml::parse(EA_THEME.as_bytes()).unwrap());
        assert_eq!(t.major_font, "Calibri");
        assert_eq!(t.major_font_ea, "游ゴシック");
        assert_eq!(t.major_font_cs, "Arial");
        // No `<a:latin>` under the minor font: the default stays.
        assert_eq!(t.minor_font, Theme::default().minor_font);
        assert_eq!(t.minor_font_ea, "ＭＳ Ｐゴシック");
        assert!(t.minor_font_cs.is_empty());

        let x = write_theme(&t);
        assert!(
            x.contains(r#"<a:majorFont><a:latin typeface="Calibri"/><a:ea typeface="游ゴシック"/><a:cs typeface="Arial"/></a:majorFont>"#),
            "{x}"
        );
        assert!(
            x.contains(r#"<a:minorFont><a:latin typeface="Calibri"/><a:ea typeface="ＭＳ Ｐゴシック"/><a:cs typeface=""/></a:minorFont>"#),
            "{x}"
        );
        assert_eq!(read_theme(&crate::xml::parse(x.as_bytes()).unwrap()), t);
    }

    #[test]
    fn theme_without_ea_or_cs_writes_empty_attributes() {
        let t = Theme::default();
        let x = write_theme(&t);
        assert!(x.contains(r#"<a:majorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont>"#), "{x}");
        assert!(x.contains(r#"<a:minorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont>"#), "{x}");
    }

    #[test]
    fn explicit_empty_ea_and_cs_read_as_unset() {
        let xml = EA_THEME
            .replace(r#"<a:ea typeface="游ゴシック"/>"#, r#"<a:ea typeface=""/>"#)
            .replace(r#"<a:ea typeface="ＭＳ Ｐゴシック"/>"#, r#"<a:ea typeface=""/>"#);
        let t = read_theme(&crate::xml::parse(xml.as_bytes()).unwrap());
        assert!(t.major_font_ea.is_empty() && t.minor_font_ea.is_empty());
        assert_eq!(t.major_font_cs, "Arial");
        let x = write_theme(&t);
        assert!(x.contains(r#"<a:majorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface="Arial"/></a:majorFont>"#), "{x}");
        assert_eq!(read_theme(&crate::xml::parse(x.as_bytes()).unwrap()), t);
    }

    #[test]
    fn ea_and_cs_typefaces_are_escaped() {
        let t = Theme { major_font_ea: "游&ゴシック".into(), minor_font_cs: "A<B>\"C\"".into(), ..Theme::default() };
        let x = write_theme(&t);
        assert!(x.contains(r#"<a:ea typeface="游&amp;ゴシック"/>"#), "{x}");
        assert!(x.contains(r#"<a:cs typeface="A&lt;B&gt;&quot;C&quot;"/>"#), "{x}");
        assert_eq!(read_theme(&crate::xml::parse(x.as_bytes()).unwrap()), t);
    }

    /// An Arabic Office theme: Arabic, Hebrew and Japanese faces in the per-script lists.
    const SCRIPT_THEME: &str = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office Theme"><a:themeElements><a:fontScheme name="Office"><a:majorFont><a:latin typeface="Calibri Light"/><a:ea typeface=""/><a:cs typeface="Times New Roman"/><a:font script="Arab" typeface="Times New Roman"/><a:font script="Hebr" typeface="Times New Roman"/><a:font script="Jpan" typeface="游ゴシック Light"/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface="Arial"/><a:font script="Arab" typeface="Arial"/><a:font script="Hebr" typeface="Arial"/><a:font script="Jpan" typeface="游ゴシック"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#;

    #[test]
    fn per_script_typefaces_roundtrip_in_file_order() {
        let t = read_theme(&crate::xml::parse(SCRIPT_THEME.as_bytes()).unwrap());
        let pairs = |v: &[(String, String)]| v.iter().map(|(s, f)| (s.clone(), f.clone())).collect::<Vec<_>>();
        let expect =
            |a: &str, j: &str| vec![("Arab".to_string(), a.to_string()), ("Hebr".to_string(), a.to_string()), ("Jpan".to_string(), j.to_string())];
        assert_eq!(pairs(&t.major_font_scripts), expect("Times New Roman", "游ゴシック Light"));
        assert_eq!(pairs(&t.minor_font_scripts), expect("Arial", "游ゴシック"));
        let x = write_theme(&t);
        assert!(
            x.contains(r#"<a:cs typeface="Times New Roman"/><a:font script="Arab" typeface="Times New Roman"/><a:font script="Hebr" typeface="Times New Roman"/><a:font script="Jpan" typeface="游ゴシック Light"/></a:majorFont>"#),
            "{x}"
        );
        assert_eq!(read_theme(&crate::xml::parse(x.as_bytes()).unwrap()), t);
    }

    #[test]
    fn hostile_per_script_lists_are_capped() {
        let entries: String = (0..100).map(|i| format!(r#"<a:font script="S{i}" typeface="{}"/>"#, "x".repeat(300))).collect();
        let xml = format!(
            r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:fontScheme><a:majorFont><a:latin typeface="Calibri"/>{entries}</a:majorFont></a:fontScheme></a:themeElements></a:theme>"#
        );
        let t = read_theme(&crate::xml::parse(xml.as_bytes()).unwrap());
        assert_eq!(t.major_font_scripts.len(), 64);
        assert!(t.major_font_scripts.iter().all(|(script, face)| script.chars().count() <= 256 && face.chars().count() <= 256));
    }
}

#[cfg(test)]
mod format_scheme_tests {
    use super::*;

    const NS: &str = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office">"#;
    const A14: &str = "http://schemas.microsoft.com/office/drawing/2010/main";

    /// Whether `xml` is well-formed: its elements close in order and nothing is left open.
    fn well_formed(xml: &str) -> bool {
        let mut reader = Reader::from_str(xml);
        let mut depth = 0i32;
        loop {
            match reader.read_event() {
                Ok(Event::Start(_)) => depth += 1,
                Ok(Event::End(_)) => depth -= 1,
                Ok(Event::Eof) => return depth == 0,
                Ok(_) => {}
                Err(_) => return false,
            }
        }
    }

    /// The file's own line styles are kept and written back, not replaced by GridCraft's.
    #[test]
    fn own_format_scheme_is_kept_and_written_back() {
        let x = format!(
            r#"{NS}<a:themeElements><a:fmtScheme name="Office"><a:lnStyleLst><a:ln w="31750"><a:solidFill><a:srgbClr val="226644"/></a:solidFill></a:ln></a:lnStyleLst></a:fmtScheme></a:themeElements></a:theme>"#
        );
        let kept = format_scheme(x.as_bytes()).xml;
        assert!(kept.starts_with(r#"<a:fmtScheme name="Office"><a:lnStyleLst><a:ln w="31750">"#), "{kept}");
        let written = write_theme(&Theme { format_scheme: kept.clone(), ..Theme::default() });
        assert!(written.contains(&kept), "{written}");
    }

    /// GridCraft's own scheme, as the save writes it for a theme that had none, is not kept when it
    /// is read back: the theme reads back as it was saved.
    #[test]
    fn gridcraft_own_scheme_is_not_kept_when_read_back() {
        let written = write_theme(&Theme::default());
        assert!(format_scheme(written.as_bytes()).xml.is_empty());
    }

    /// A scheme too long to keep is not kept, and a theme without one keeps none.
    #[test]
    fn hostile_format_scheme_is_not_kept() {
        let lines = r#"<a:ln w="1"/>"#.repeat(10_000);
        let x =
            format!(r#"{NS}<a:themeElements><a:fmtScheme name="Big"><a:lnStyleLst>{lines}</a:lnStyleLst></a:fmtScheme></a:themeElements></a:theme>"#);
        assert!(format_scheme(x.as_bytes()).xml.is_empty());
        let none = format!(r#"{NS}<a:themeElements/></a:theme>"#);
        assert!(format_scheme(none.as_bytes()).xml.is_empty());
    }

    /// A picture fill (`r:embed`, the theme's own relationship, with an `a14` option in its
    /// extension list) is saved as a colour fill in its place: no relationship dangles, the other
    /// fills keep their index, and the saved theme is well-formed.
    #[test]
    fn picture_fill_is_saved_as_a_colour_fill_in_its_place() {
        const SCHEME: &str = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" name="Picture"><a:themeElements><a:fmtScheme name="Picture"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="6350"/></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:srgbClr val="226644"/></a:solidFill><a:blipFill rotWithShape="1"><a:blip r:embed="rId1"><a:extLst><a:ext uri="{28A0092B-C50C-407E-A947-70E740481C1C}"><a14:useLocalDpi xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main" val="0"/></a:ext></a:extLst></a:blip><a:tile/></a:blipFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#;
        let kept = format_scheme(SCHEME.as_bytes());
        assert_eq!(kept.pictures, 1);
        assert!(!kept.xml.contains("blipFill") && !kept.xml.contains("embed"), "{}", kept.xml);
        assert!(
            kept.xml.contains(r#"<a:bgFillStyleLst><a:solidFill><a:srgbClr val="226644"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst>"#),
            "{}",
            kept.xml
        );
        let written = write_theme(&Theme { format_scheme: kept.xml.clone(), ..Theme::default() });
        assert!(well_formed(&written), "{written}");
        assert!(!written.contains("embed="), "{written}");
    }

    /// A namespace the scheme uses, declared on the theme's root only, is declared on the scheme in
    /// the saved theme, so its elements keep the namespace they had.
    #[test]
    fn namespace_used_by_the_scheme_is_declared_on_it() {
        const SCHEME: &str = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main" name="Office"><a:themeElements><a:fmtScheme name="Office"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="6350"><a:extLst><a:ext uri="{C807C97D-BFC1-408E-A445-0C87EB9F89A2}"><a14:useLocalDpi val="0"/></a:ext></a:extLst></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#;
        let kept = format_scheme(SCHEME.as_bytes());
        assert_eq!(kept.pictures, 0);
        assert!(kept.xml.starts_with(&format!(r#"<a:fmtScheme xmlns:a14="{A14}" name="Office">"#)), "{}", kept.xml);
        assert!(kept.xml.contains(r#"<a14:useLocalDpi val="0"/>"#), "{}", kept.xml);
        let written = write_theme(&Theme { format_scheme: kept.xml.clone(), ..Theme::default() });
        assert!(well_formed(&written), "{written}");
    }

    /// A theme whose `a:` prefix names another namespace cannot keep its scheme as written: the
    /// saved theme declares `a:` as DrawingML, so the scheme is not kept.
    #[test]
    fn scheme_under_a_prefix_bound_elsewhere_is_not_kept() {
        const SCHEME: &str = r#"<a:theme xmlns:a="urn:not-drawingml" name="Other"><a:themeElements><a:fmtScheme name="Other"><a:lnStyleLst><a:ln w="6350"/></a:lnStyleLst></a:fmtScheme></a:themeElements></a:theme>"#;
        assert!(format_scheme(SCHEME.as_bytes()).xml.is_empty());
    }
}
