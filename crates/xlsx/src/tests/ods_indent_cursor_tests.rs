//! Cell indent, a row's default cell style, blank styled cells, and the cursor and scroll place
//! of ODS files, read and written.

use std::sync::Arc;

use gridcraft_core::{CellRef, Value};
use gridcraft_model::{Cell, LineInfo, Sheet, StyleId, Workbook};

use super::make_zip;
use crate::{read_ods, write_ods};

const MIME: &[u8] = b"application/vnd.oasis.opendocument.spreadsheet";
const MANIFEST: &[u8] = br##"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/></manifest:manifest>"##;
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

fn number(style: &str, value: &str) -> String {
    format!(r#"<table:table-cell table:style-name="{style}" office:value-type="float" office:value="{value}"/>"#)
}

fn blank(style: &str) -> String {
    format!(r#"<table:table-cell table:style-name="{style}"/>"#)
}

/// The style id of cell `(row, col)` of the first sheet, when the cell is there.
fn style_at(wb: &Workbook, row: u32, col: u32) -> Option<StyleId> {
    wb.sheets[0].cell(CellRef::new(row, col)).map(|c| c.style)
}

fn indent_at(wb: &Workbook, row: u32, col: u32) -> Option<u8> {
    style_at(wb, row, col).map(|id| wb.styles.get(id).align.indent)
}

#[test]
fn an_indent_is_the_paragraph_margin_in_levels_and_stays_in_bounds() {
    let automatic = r##"<style:style style:name="ce1" style:family="table-cell"><style:paragraph-properties fo:margin-left="0.2083in"/></style:style>
        <style:style style:name="ce2" style:family="table-cell"><style:paragraph-properties fo:margin-left="1000in"/></style:style>
        <style:style style:name="ce3" style:family="table-cell"><style:paragraph-properties fo:margin-left="-1in"/></style:style>
        <style:style style:name="ce4" style:family="table-cell"><style:paragraph-properties fo:margin-left="abc"/></style:style>"##;
    let body = format!(
        r##"<table:table table:name="S"><table:table-row>{}{}{}{}</table:table-row></table:table>"##,
        number("ce1", "1"),
        number("ce2", "2"),
        number("ce3", "3"),
        number("ce4", "4")
    );
    let (wb, _) = read_ods(&package(automatic, &body, None)).unwrap();
    assert_eq!(indent_at(&wb, 0, 0), Some(2), "0.2083 inch is two levels");
    assert_eq!(indent_at(&wb, 0, 1), Some(15), "a huge margin is capped at the most levels a cell keeps");
    assert_eq!(indent_at(&wb, 0, 2), Some(0), "a negative margin is no indent");
    assert_eq!(indent_at(&wb, 0, 3), Some(0), "an unreadable margin is no indent");
}

#[test]
fn an_indent_round_trips_through_the_writer() {
    let mut wb = Workbook::new();
    let three = wb.styles.derive(StyleId::DEFAULT, |s| s.align.indent = 3);
    let deep = wb.styles.derive(StyleId::DEFAULT, |s| s.align.indent = 15);
    let mut sheet = Sheet::new("S");
    sheet.cells.set(CellRef::new(0, 0), Cell { value: Value::text("a"), formula: None, style: three, py: None, rich: None });
    sheet.cells.set(CellRef::new(0, 1), Cell { value: Value::text("b"), formula: None, style: deep, py: None, rich: None });
    wb.sheets.clear();
    wb.sheets.push(Arc::new(sheet));
    let (back, _) = read_ods(&write_ods(&wb).unwrap()).unwrap();
    assert_eq!(indent_at(&back, 0, 0), Some(3));
    assert_eq!(indent_at(&back, 0, 1), Some(15));
}

#[test]
fn a_row_default_style_covers_its_cells_and_a_blank_cell_that_states_another_masks_it() {
    let automatic = r##"<style:style style:name="ce1" style:family="table-cell"><style:table-cell-properties fo:background-color="#ffff00"/></style:style>
        <style:style style:name="ce2" style:family="table-cell"><style:table-cell-properties fo:background-color="#00ff00"/></style:style>"##;
    let row = format!(
        r##"<table:table-row table:default-cell-style-name="ce1"><table:table-cell office:value-type="float" office:value="1"/>{}{}{}{}</table:table-row>"##,
        number("ce2", "2"),
        blank("Default"),
        "<table:table-cell/>",
        blank("ce2"),
    );
    let body = format!(r##"<table:table table:name="S">{row}<table:table-row>{}</table:table-row></table:table>"##, number("ce1", "3"));
    let (wb, _) = read_ods(&package(automatic, &body, None)).unwrap();
    let s = &wb.sheets[0];
    let explicit = style_at(&wb, 1, 0);
    assert!(explicit.is_some_and(|id| id != StyleId::DEFAULT), "the explicit style has a colour");
    assert_eq!(style_at(&wb, 0, 0), explicit, "A1 takes the row default, the style the second row states for its own cell");
    assert_eq!(style_at(&wb, 0, 1), style_at(&wb, 0, 4), "B1 and E1 state the same style");
    let plain = style_at(&wb, 0, 2).expect("C1 states the default, so the row does not show there");
    assert_ne!(plain, StyleId::DEFAULT, "the store keeps no blank cell with the id of the default");
    assert_eq!(wb.styles.get(plain).fill, Default::default(), "C1 is plain");
    assert!(s.cell(CellRef::new(0, 3)).is_none(), "D1 is blank with no style of its own and is not kept");
}

#[test]
fn a_row_default_style_is_written_and_read_back_with_the_cells_that_mask_it() {
    let mut wb = Workbook::new();
    let indented = wb.styles.derive(StyleId::DEFAULT, |s| s.align.indent = 4);
    let mut sheet = Sheet::new("S");
    sheet.rows.insert(1, LineInfo { style: Some(indented), ..Default::default() });
    sheet.cells.set(CellRef::new(1, 0), Cell { value: Value::text("plain"), formula: None, style: StyleId::DEFAULT, py: None, rich: None });
    sheet.cells.set(CellRef::new(1, 1), Cell { value: Value::text("styled"), formula: None, style: indented, py: None, rich: None });
    sheet.cells.set(CellRef::new(1, 2), Cell { value: Value::Empty, formula: None, style: StyleId::DEFAULT, py: None, rich: None });
    wb.sheets.clear();
    wb.sheets.push(Arc::new(sheet));
    let (back, _) = read_ods(&write_ods(&wb).unwrap()).unwrap();
    let row_style = back.sheets[0].rows.get(&1).and_then(|l| l.style).expect("the row keeps its default style");
    assert_eq!(wb_indent(&back, row_style), 4);
    assert_eq!(indent_at(&back, 1, 1), Some(4), "a cell with the style of its own keeps it");
    assert_eq!(style_at(&back, 1, 0), Some(StyleId::DEFAULT), "a cell stated as the default keeps the default style");
    assert!(style_at(&back, 1, 2).is_none(), "a sheet holds no blank cell with the id of the default, so none was written");
}

fn wb_indent(wb: &Workbook, id: StyleId) -> u8 {
    wb.styles.get(id).align.indent
}

const VIEWS_NS_HEAD: &str =
    r##"<config:config-item-set config:name="ooo:view-settings"><config:config-item-map-indexed config:name="Views"><config:config-item-map-entry>"##;

/// Settings with `S` as the active sheet and the given items for its view.
fn view_settings(items: &str) -> String {
    format!(
        r##"{VIEWS_NS_HEAD}<config:config-item config:name="ActiveTable" config:type="string">S</config:config-item><config:config-item-map-named config:name="Tables"><config:config-item-map-entry config:name="S">{items}</config:config-item-map-entry></config:config-item-map-named></config:config-item-map-entry></config:config-item-map-indexed></config:config-item-set>"##
    )
}

fn item(name: &str, value: &str) -> String {
    format!(r#"<config:config-item config:name="{name}" config:type="int">{value}</config:config-item>"#)
}

#[test]
fn the_cursor_and_the_scroll_place_are_read_from_the_settings() {
    let body = r##"<table:table table:name="S"><table:table-row><table:table-cell office:value-type="float" office:value="1"/></table:table-row></table:table>"##;
    let items = format!("{}{}{}{}", item("CursorPositionX", "2"), item("CursorPositionY", "4"), item("PositionLeft", "1"), item("PositionTop", "3"));
    let (wb, _) = read_ods(&package("", body, Some(&view_settings(&items)))).unwrap();
    assert_eq!(wb.sheets[0].view_active, CellRef::new(4, 2), "the cursor is row 5, column C");
    assert_eq!(wb.sheets[0].view_top_left, CellRef::new(3, 1), "the first cell shown is row 4, column B");
}

#[test]
fn a_cursor_or_scroll_place_outside_the_grid_or_negative_is_ignored() {
    let body = r##"<table:table table:name="S"><table:table-row><table:table-cell office:value-type="float" office:value="1"/></table:table-row></table:table>"##;
    let items = format!(
        "{}{}{}{}",
        item("CursorPositionX", "99999999999"),
        item("CursorPositionY", "-1"),
        item("PositionLeft", "-5"),
        item("PositionTop", "2000000")
    );
    let (wb, _) = read_ods(&package("", body, Some(&view_settings(&items)))).unwrap();
    assert_eq!(wb.sheets[0].view_active, CellRef::new(0, 0), "neither position is kept");
    assert_eq!(wb.sheets[0].view_top_left, CellRef::new(0, 0), "neither position is kept");
}

#[test]
fn the_cursor_and_the_scroll_place_round_trip_through_the_writer() {
    let mut wb = Workbook::new();
    let mut sheet = Sheet::new("S");
    sheet.view_active = CellRef::new(4, 2);
    sheet.view_top_left = CellRef::new(3, 1);
    wb.sheets.clear();
    wb.sheets.push(Arc::new(sheet));
    let (back, _) = read_ods(&write_ods(&wb).unwrap()).unwrap();
    assert_eq!(back.sheets[0].view_active, CellRef::new(4, 2));
    assert_eq!(back.sheets[0].view_top_left, CellRef::new(3, 1));
}

#[test]
fn blank_styled_cells_past_their_limit_are_left_out_and_reported() {
    // A formatted range of 250000 rows, as LibreOffice writes one: the first 200000 blank cells
    // are kept, the rest are counted and left out. A cell with content after them is still read.
    let automatic =
        r##"<style:style style:name="ce1" style:family="table-cell"><style:table-cell-properties fo:background-color="#ffff00"/></style:style>"##;
    let body = format!(
        r##"<table:table table:name="S"><table:table-row table:number-rows-repeated="250000">{}</table:table-row><table:table-row>{}</table:table-row></table:table>"##,
        blank("ce1"),
        number("ce1", "7"),
    );
    let (wb, report) = read_ods(&package(automatic, &body, None)).unwrap();
    let s = &wb.sheets[0];
    assert!(s.cell(CellRef::new(199_999, 0)).is_some(), "the last kept blank cell is there");
    assert!(s.cell(CellRef::new(200_000, 0)).is_none(), "the first blank cell past the limit is left out");
    assert_eq!(s.value(CellRef::new(250_000, 0)), Value::Number(7.0), "the cell with content after them is read");
    assert!(report.warnings.iter().any(|w| w.contains("blank cells with their own formatting were not kept")), "got: {:?}", report.warnings);
}
