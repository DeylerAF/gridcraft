//! Integration-style tests: round trips, hand-written fixtures, hostile input and CSV.

/// LibreOffice keeps one profile per run, so the tests that start it take this lock in turn.
pub(crate) static LIBREOFFICE: std::sync::Mutex<()> = std::sync::Mutex::new(());

mod array_export;
mod as_opened;
mod cellmetadata;
mod chart_axes;
mod chart_bars;
mod chart_book_names;
mod chart_bool_default;
mod chart_combo_kinds;
mod chart_data_table;
mod chart_line_percent_stacked;
mod chart_look;
mod chart_points;
mod chart_read_tests;
mod chart_ref_offsets;
mod chart_style_roundtrip;
mod chart_text_sizes;
mod controls_tests;
mod csv_tests;
mod date_filters;
mod drawing_keep;
mod encrypted_tests;
mod equation_tests;
mod extlist;
mod fixtures;
mod google_sheets_dummy;
mod gradient_fill;
mod ink_roundtrip;
mod kept_objects;
mod limits;
mod literal_category_roundtrip;
mod locale_numfmt;
mod malformed;
mod multilevel_category_roundtrip;
mod note_box;
mod ods_audit_tests;
mod ods_chart_axes_tests;
mod ods_chart_tests;
mod ods_cond_tests;
mod ods_encrypted_tests;
mod ods_everything_tests;
mod ods_filter_tests;
mod ods_format_tests;
mod ods_formula_tests;
mod ods_indent_cursor_tests;
mod ods_line_tests;
mod ods_named_style_tests;
mod ods_numfmt_tests;
mod ods_objects_tests;
mod ods_pivot_tests;
mod ods_print_tests;
mod ods_protection_tests;
mod ods_roundtrip_tests;
mod ods_settings_tests;
mod ods_sheet_tests;
mod ods_sparkline_tests;
mod ods_style_tests;
mod ods_tests;
mod ods_validation_tests;
mod ods_write_tests;
mod package_check;
mod page_order;
mod passthrough_tests;
mod phonetic_tests;
mod pivot_model_tests;
mod pivot_slicer_tests;
mod pivot_tests;
mod rich_text_tests;
mod richdata_tests;
mod roundtrip;
mod shape_outline;
mod shape_text_rtl;
mod shared_media;
mod sheet_data_pin;
mod sheet_names;
mod smooth_roundtrip;
mod sparkline_looks;
mod table_styles;
mod tablefilter;
mod trendline_roundtrip;
mod xls_drawing_tests;
mod xls_dv_tests;
mod xls_look_tests;
mod xls_sheet_tests;
mod xls_style_tests;
mod xls_tests;
mod xlsb_tests;
mod zip_order;

use std::io::Write;

/// Builds a zip package from (name, content) pairs.
pub fn make_zip(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in parts {
        z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// Panics unless `text` is well-formed XML to a strict reader: the elements close in order and none
/// is left open, and no attribute value holds a bare `<` or an `&` that starts no reference. The
/// crate's own reader takes such values, so a file that holds one passes its own round trip and
/// still fails to open in another program; this check is what catches it.
pub fn assert_strict_xml(name: &str, text: &str) {
    use quick_xml::Reader;
    use quick_xml::events::Event;
    // An attribute value is read raw, as written: `&` must start `&amp;`, `&lt;`, `&#…;` and the like.
    let bare = |raw: &str| {
        let known = |n: &str| matches!(n, "amp" | "lt" | "gt" | "quot" | "apos") || n.starts_with('#');
        raw.contains('<') || raw.split('&').skip(1).any(|part| !part.split_once(';').is_some_and(|(n, _)| known(n)))
    };
    let mut reader = Reader::from_str(text);
    let mut open = 0usize;
    loop {
        match reader.read_event().unwrap_or_else(|e| panic!("{name}: not well-formed: {e}")) {
            Event::Start(e) => {
                open += 1;
                check_attributes(name, &e, bare);
            }
            Event::Empty(e) => check_attributes(name, &e, bare),
            Event::End(_) => open = open.checked_sub(1).unwrap_or_else(|| panic!("{name}: a closing tag with nothing open")),
            Event::Eof => break,
            _ => {}
        }
    }
    assert_eq!(open, 0, "{name}: an element is left open");
}

fn check_attributes(name: &str, e: &quick_xml::events::BytesStart<'_>, bare: impl Fn(&str) -> bool) {
    let tag = e.name();
    let tag = tag.as_ref();
    for attr in e.attributes() {
        let attr = attr.unwrap_or_else(|err| panic!("{name}: a malformed attribute in <{tag}>: {err}"));
        let key = attr.key.as_ref();
        assert!(!bare(&attr.value), "{name}: attribute {key} of <{tag}> holds a bare < or &: {}", attr.value);
    }
}

pub const CT: &str = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/></Types>"#;
pub const ROOT_RELS: &str = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;

/// A minimal one-sheet package with the given sheet XML body (inside `<worksheet>`), plus
/// optional extra parts and workbook relationships.
pub fn minimal(sheet_body: &str, extra_parts: &[(&str, &str)], wb_extra_rels: &str, wb_extra: &str) -> Vec<u8> {
    let wb = format!(
        r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{wb_extra}<sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    );
    let rels = format!(
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>{wb_extra_rels}</Relationships>"#
    );
    let sheet = format!(
        r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{sheet_body}</worksheet>"#
    );
    let mut parts: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", CT.as_bytes()),
        ("_rels/.rels", ROOT_RELS.as_bytes()),
        ("xl/workbook.xml", wb.as_bytes()),
        ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
    ];
    for (n, c) in extra_parts {
        parts.push((n, c.as_bytes()));
    }
    make_zip(&parts)
}
