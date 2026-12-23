//! Sheet properties, view settings, named expressions, notes and hyperlinks of ODS files, and
//! the bound on a repeated cell's text.

use gridcraft_core::CellRef;
use gridcraft_model::{Color, Visibility};

use super::make_zip;
use crate::{IoError, read_ods, write_ods};

const MIME: &[u8] = b"application/vnd.oasis.opendocument.spreadsheet";
const MANIFEST: &[u8] = br#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/></manifest:manifest>"#;
const NS: &str = r##"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:config="urn:oasis:names:tc:opendocument:xmlns:config:1.0" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:xlink="http://www.w3.org/1999/xlink""##;

/// A package with automatic styles, the spreadsheet `body` and an optional `settings.xml`.
fn package(automatic: &str, body: &str, settings: Option<&str>) -> Vec<u8> {
    let content = format!(
        r##"<?xml version="1.0"?><office:document-content {NS}><office:automatic-styles>{automatic}</office:automatic-styles><office:body><office:spreadsheet>{body}</office:spreadsheet></office:body></office:document-content>"##
    );
    let mut parts: Vec<(&str, &[u8])> = vec![("mimetype", MIME), ("META-INF/manifest.xml", MANIFEST), ("content.xml", content.as_bytes())];
    let settings = settings.map(|s| format!(r##"<?xml version="1.0"?><office:document-settings {NS}>{s}</office:document-settings>"##));
    if let Some(s) = settings.as_ref() {
        parts.push(("settings.xml", s.as_bytes()));
    }
    make_zip(&parts)
}

fn value(v: &str) -> String {
    format!(r#"<table:table-cell office:value-type="float" office:value="{v}"/>"#)
}

#[test]
fn tab_colour_direction_visibility_and_protection_of_sheets_are_read() {
    let automatic = r##"<style:style style:name="ta1" style:family="table"><style:table-properties table:tab-color="#ff8800" style:writing-mode="rl-tb"/></style:style>
        <style:style style:name="ta2" style:family="table"><style:table-properties table:display="false"/></style:style>"##;
    let body = format!(
        r##"<table:table table:name="A" table:style-name="ta1" table:protected="true"><table:table-row>{}</table:table-row></table:table><table:table table:name="B" table:style-name="ta2"><table:table-row>{}</table:table-row></table:table>"##,
        value("1"),
        value("2")
    );
    let (wb, _) = read_ods(&package(automatic, &body, None)).unwrap();
    let (a, b) = (&wb.sheets[0], &wb.sheets[1]);
    assert_eq!(a.tab_color, Some(Color::Rgb(0xff8800)));
    assert!(a.right_to_left, "rl-tb is a right-to-left sheet");
    assert!(a.protection.as_ref().is_some_and(|p| p.select_locked && p.select_unlocked && !p.format_cells), "protected with the defaults");
    assert_eq!(b.visibility, Visibility::Hidden);
    assert_eq!(b.tab_color, None);
    assert!(b.protection.is_none());
}

#[test]
fn view_settings_set_the_active_sheet_freezes_splits_zoom_and_gridlines() {
    let settings = r##"<office:settings><config:config-item-set config:name="ooo:view-settings"><config:config-item-map-indexed config:name="Views"><config:config-item-map-entry>
        <config:config-item config:name="ActiveTable" config:type="string">B</config:config-item>
        <config:config-item-map-named config:name="Tables">
          <config:config-item-map-entry config:name="A">
            <config:config-item config:name="HorizontalSplitMode" config:type="short">0</config:config-item>
            <config:config-item config:name="VerticalSplitMode" config:type="short">2</config:config-item>
            <config:config-item config:name="HorizontalSplitPosition" config:type="int">0</config:config-item>
            <config:config-item config:name="VerticalSplitPosition" config:type="int">3</config:config-item>
            <config:config-item config:name="ZoomValue" config:type="int">150</config:config-item>
            <config:config-item config:name="ShowGrid" config:type="boolean">false</config:config-item>
          </config:config-item-map-entry>
          <config:config-item-map-entry config:name="B">
            <config:config-item config:name="HorizontalSplitMode" config:type="short">1</config:config-item>
            <config:config-item config:name="VerticalSplitMode" config:type="short">0</config:config-item>
            <config:config-item config:name="HorizontalSplitPosition" config:type="int">1440</config:config-item>
            <config:config-item config:name="ZoomValue" config:type="int">5000</config:config-item>
          </config:config-item-map-entry>
        </config:config-item-map-named>
      </config:config-item-map-entry></config:config-item-map-indexed></config:config-item-set></office:settings>"##;
    let body = format!(
        r##"<table:table table:name="A"><table:table-row>{}</table:table-row></table:table><table:table table:name="B"><table:table-row>{}</table:table-row></table:table>"##,
        value("1"),
        value("2")
    );
    let (wb, report) = read_ods(&package("", &body, Some(settings))).unwrap();
    assert_eq!(wb.active_sheet(), 1, "the sheet the file was saved on");
    let (a, b) = (&wb.sheets[0], &wb.sheets[1]);
    assert_eq!(a.freeze, Some((3, 0)), "rows above 3 are frozen");
    assert_eq!(a.zoom, 150);
    assert!(!a.show_gridlines);
    assert!(b.freeze.is_none());
    let split = b.split_pane.as_ref().expect("a split");
    assert_eq!((split.x, split.y), (Some(1440.0), None));
    assert_eq!(b.zoom, 100, "a zoom outside 10 to 400 is left out");
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

#[test]
fn a_damaged_settings_part_is_reported_and_the_sheets_still_read() {
    let body = format!(r##"<table:table table:name="A"><table:table-row>{}</table:table-row></table:table>"##, value("7"));
    let (wb, report) = read_ods(&package("", &body, Some("<config:config-item-set"))).unwrap();
    assert_eq!(wb.sheets.len(), 1);
    assert!(report.warnings.iter().any(|w| w.contains("settings.xml")), "{:?}", report.warnings);
}

#[test]
fn named_ranges_and_expressions_become_workbook_and_sheet_names() {
    let body = r##"<table:named-expressions>
          <table:named-range table:name="Rate" table:cell-range-address="$A.$A$1:.$A$2" table:base-cell-address="$A.$A$1"/>
          <table:named-expression table:name="Double" table:expression="of:=[$A.$A$1]*2"/>
          <table:named-expression table:name="Broken" table:expression="no prefix here"/>
        </table:named-expressions>
        <table:table table:name="A"><table:named-expressions><table:named-expression table:name="Local" table:expression="of:=[$A.$A$1]+1"/></table:named-expressions><table:table-row>{}</table:table-row></table:table>"##;
    let body = body.replace("{}", &value("1"));
    let (wb, report) = read_ods(&package("", &body, None)).unwrap();
    let rate = wb.names.iter().find(|n| n.name == "Rate").expect("Rate");
    assert_eq!(rate.scope, None);
    assert_eq!(rate.formula, "A!$A$1:$A$2", "absolute references are kept as written");
    let double = wb.names.iter().find(|n| n.name == "Double").expect("Double");
    assert_eq!(double.formula, "A!$A$1*2");
    let local = wb.names.iter().find(|n| n.name == "Local").expect("Local");
    assert_eq!((local.scope, local.formula.as_str()), (Some(0), "A!$A$1+1"), "a name in a sheet belongs to that sheet");
    assert!(wb.names.iter().all(|n| n.name != "Broken"));
    assert!(report.warnings.iter().any(|w| w.contains("not read")), "{:?}", report.warnings);
}

#[test]
fn notes_keep_author_text_and_visibility_and_copy_with_repeated_cells() {
    let body = r##"<table:table table:name="A"><table:table-row>
        <table:table-cell office:value-type="string"><text:p>x</text:p><office:annotation office:display="true"><dc:creator>Ana</dc:creator><text:p>first</text:p><text:p>second</text:p></office:annotation></table:table-cell>
        <table:table-cell table:number-columns-repeated="2"><office:annotation><text:p>again</text:p></office:annotation></table:table-cell>
        </table:table-row></table:table>"##;
    let (wb, _) = read_ods(&package("", body, None)).unwrap();
    let s = &wb.sheets[0];
    let first = &s.comments[&CellRef::new(0, 0)];
    assert_eq!((first.author.as_str(), first.text.as_str(), first.visible), ("Ana", "first\nsecond", true));
    for col in [1, 2] {
        let copy = &s.comments[&CellRef::new(0, col)];
        assert_eq!((copy.text.as_str(), copy.visible), ("again", false), "column {col}");
    }
    assert_eq!(s.comments.len(), 3);
    assert_ne!(s.comments[&CellRef::new(0, 1)].uid.get(), s.comments[&CellRef::new(0, 2)].uid.get(), "each copy has its own identity");
}

#[test]
fn hyperlinks_keep_external_targets_and_in_document_locations() {
    let body = r##"<table:table table:name="Sheet1"><table:table-row>
        <table:table-cell office:value-type="string"><text:p><text:a xlink:href="https://example.com/page">site</text:a></text:p></table:table-cell>
        <table:table-cell office:value-type="string"><text:p><text:a xlink:href="#Sheet2.B3">go</text:a></text:p></table:table-cell>
        <table:table-cell office:value-type="string"><text:p><text:a xlink:href="https://one.example">one</text:a> and <text:a xlink:href="https://two.example">two</text:a></text:p></table:table-cell>
        <table:table-cell office:value-type="string"><text:p><text:a xlink:href="#Nowhere.A1">lost</text:a></text:p></table:table-cell>
        </table:table-row></table:table><table:table table:name="Sheet2"><table:table-row>{}</table:table-row></table:table>"##;
    let body = body.replace("{}", &value("1"));
    let (wb, report) = read_ods(&package("", &body, None)).unwrap();
    let s = &wb.sheets[0];
    let site = &s.hyperlinks[&CellRef::new(0, 0)];
    assert_eq!((site.target.as_str(), site.external), ("https://example.com/page", true));
    let go = &s.hyperlinks[&CellRef::new(0, 1)];
    assert_eq!((go.target.as_str(), go.external), ("Sheet2!B3", false));
    let one = &s.hyperlinks[&CellRef::new(0, 2)];
    assert_eq!(one.target, "https://one.example", "the first link of a cell is kept");
    assert!(!s.hyperlinks.contains_key(&CellRef::new(0, 3)), "a location to a sheet that does not exist is not kept");
    assert!(report.warnings.iter().any(|w| w.contains("hyperlinks were not read")), "{:?}", report.warnings);
}

#[test]
fn a_repeated_cell_whose_copies_would_exceed_the_text_limit_is_refused_before_it_is_copied() {
    let long = "x".repeat(512 << 10);
    let body = format!(
        r##"<table:table table:name="A"><table:table-row><table:table-cell table:number-columns-repeated="16000" office:value-type="string"><text:p>{long}</text:p></table:table-cell></table:table-row></table:table>"##
    );
    assert!(matches!(read_ods(&package("", &body, None)), Err(IoError::TooLarge(_))));
}

/// Needs `soffice` and the environment variables GRIDCRAFT_ODS_SCRATCH and GRIDCRAFT_ODS_PROFILE.
/// Without them the test says so and passes.
#[test]
fn libreoffice_keeps_the_tab_colour_direction_and_visibility_of_written_sheets() {
    use std::sync::Arc;

    use gridcraft_model::{Sheet, Workbook};

    let Some(scratch) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(std::path::PathBuf::from) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH to run the LibreOffice sheet test");
        return;
    };
    let Some(profile) = std::env::var_os("GRIDCRAFT_ODS_PROFILE").map(std::path::PathBuf::from) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_PROFILE to run the LibreOffice sheet test");
        return;
    };
    let _lock = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let mut plain = Sheet::new("Plain");
    plain.tab_color = Some(Color::Rgb(0x3366cc));
    let mut rtl = Sheet::new("Right");
    rtl.right_to_left = true;
    rtl.tab_color = Some(Color::Theme(5, 0));
    let mut hidden = Sheet::new("Hidden");
    hidden.visibility = Visibility::Hidden;
    for sheet in [plain, rtl, hidden] {
        wb.sheets.push(Arc::new(sheet));
    }
    std::fs::create_dir_all(&scratch).expect("a scratch folder");
    let ods = scratch.join("sheets.ods");
    std::fs::write(&ods, write_ods(&wb).expect("a writable workbook")).expect("the ODS file");
    let out = scratch.join("sheets-resaved");
    std::fs::create_dir_all(&out).expect("a folder for LibreOffice's copies");
    for (format, name) in [("ods", "sheets.ods"), ("xlsx", "sheets.xlsx")] {
        let status = std::process::Command::new("soffice")
            .arg(format!("-env:UserInstallation=file://{}", profile.display()))
            .args(["--headless", "--convert-to", format, "--outdir"])
            .arg(&out)
            .arg(&ods)
            .status();
        if !status.is_ok_and(|s| s.success()) {
            eprintln!("skipped: soffice could not convert the file to {format}");
            return;
        }
        let bytes = std::fs::read(out.join(name)).expect("LibreOffice's copy");
        let back = if format == "ods" { read_ods(&bytes).expect("a readable ODS").0 } else { crate::read_xlsx(&bytes).expect("a readable XLSX").0 };
        let shape: Vec<_> = back.sheets.iter().map(|s| (s.name.clone(), s.right_to_left, s.visibility, s.tab_color)).collect();
        assert_eq!(shape[0], ("Plain".into(), false, Visibility::Visible, Some(Color::Rgb(0x3366cc))), "{format}: {shape:?}");
        assert_eq!(shape[1].1, true, "{format}: the right-to-left sheet stays right to left: {shape:?}");
        assert_eq!(shape[1].2, Visibility::Visible, "{format}: {shape:?}");
        assert_eq!(shape[2].2, Visibility::Hidden, "{format}: the hidden sheet stays hidden: {shape:?}");
    }
}
