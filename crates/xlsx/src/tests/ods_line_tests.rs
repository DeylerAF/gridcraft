//! Columns and rows of ODS files: widths and heights, hidden and filtered lines, outline levels
//! from row groups, and the limit on stored line sizes.

use std::sync::Arc;

use gridcraft_core::{CellRef, Value};
use gridcraft_model::{Cell, Color, Fill, LineInfo, PatternType, Sheet, StyleId, Workbook};

use super::make_zip;
use crate::{read_ods, write_ods};

const MIME: &[u8] = b"application/vnd.oasis.opendocument.spreadsheet";
const MANIFEST: &[u8] = br#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/></manifest:manifest>"#;
const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0""#;

/// A package with automatic styles and one sheet holding `table`.
fn package(automatic: &str, table: &str) -> Vec<u8> {
    let content = format!(
        r##"<?xml version="1.0"?><office:document-content {NS}><office:automatic-styles>{automatic}</office:automatic-styles><office:body><office:spreadsheet>{table}</office:spreadsheet></office:body></office:document-content>"##
    );
    make_zip(&[("mimetype", MIME), ("META-INF/manifest.xml", MANIFEST), ("content.xml", content.as_bytes())])
}

fn value(v: &str) -> String {
    format!(r#"<table:table-cell office:value-type="float" office:value="{v}"/>"#)
}

#[test]
fn column_widths_and_hidden_columns_are_kept_in_pixels() {
    let automatic =
        r##"<style:style style:name="co1" style:family="table-column"><style:table-column-properties style:column-width="2cm"/></style:style>"##;
    let table = format!(
        r##"<table:table table:name="S"><table:table-column table:style-name="co1" table:number-columns-repeated="2"/><table:table-column table:visibility="collapse"/><table:table-column/><table:table-row>{}</table:table-row></table:table>"##,
        value("1")
    );
    let (wb, _) = read_ods(&package(automatic, &table)).unwrap();
    let cols = &wb.sheets[0].cols;
    let two_cm = 2.0 / 2.54 * 96.0;
    for c in [0, 1] {
        let size = cols[&c].size.expect("a column width");
        assert!((size as f64 - two_cm).abs() < 0.01, "column {c}: {size}");
        assert!(cols[&c].custom && !cols[&c].hidden);
    }
    assert!(cols[&2].hidden && cols[&2].size.is_none(), "a collapsed column with no width");
    assert!(!cols.contains_key(&3), "the default column is not stored");
}

#[test]
fn row_heights_hidden_and_filtered_rows_and_outline_levels() {
    let automatic = r##"<style:style style:name="ro1" style:family="table-row"><style:table-row-properties style:row-height="1in"/></style:style>
        <style:style style:name="ro2" style:family="table-row"><style:table-row-properties style:row-height="1in" style:use-optimal-row-height="true"/></style:style>"##;
    let table = format!(
        r##"<table:table table:name="S">
          <table:table-row table:style-name="ro1">{}</table:table-row>
          <table:table-row table:visibility="filter" table:number-rows-repeated="2">{}</table:table-row>
          <table:table-row table:style-name="ro2">{}</table:table-row>
          <table:table-row-group><table:table-row>{}</table:table-row><table:table-row-group><table:table-row>{}</table:table-row></table:table-row-group></table:table-row-group>
          <table:table-row-group table:display="false"><table:table-row>{}</table:table-row></table:table-row-group>
        </table:table>"##,
        value("1"),
        value("2"),
        value("3"),
        value("4"),
        value("5"),
        value("6")
    );
    let (wb, _) = read_ods(&package(automatic, &table)).unwrap();
    let rows = &wb.sheets[0].rows;
    assert_eq!(rows[&0].size, Some(96.0), "one inch is 96 pixels");
    assert!(rows[&0].custom && !rows[&0].hidden);
    assert!(rows[&1].hidden && rows[&2].hidden, "filtered rows are hidden, repeats included");
    assert_eq!(rows[&3].size, Some(96.0));
    assert!(!rows[&3].custom, "an optimal height is not a custom one");
    assert_eq!((rows[&4].outline, rows[&4].hidden), (1, false), "a row of the first group");
    assert_eq!((rows[&5].outline, rows[&5].hidden), (2, false), "a row in a group in a group");
    assert_eq!((rows[&6].outline, rows[&6].hidden), (1, true), "a row of a group that is not shown");
    assert!(rows.get(&7).is_none(), "nothing after the last row");
}

#[test]
fn bad_sizes_are_not_read_as_lines() {
    let automatic = r##"<style:style style:name="co2" style:family="table-column"><style:table-column-properties style:column-width="-1cm"/></style:style>
        <style:style style:name="ro3" style:family="table-row"><style:table-row-properties style:row-height="tall"/></style:style>"##;
    let table = format!(
        r##"<table:table table:name="S"><table:table-column table:style-name="co2"/><table:table-row table:style-name="ro3">{}</table:table-row></table:table>"##,
        value("1")
    );
    let (wb, _) = read_ods(&package(automatic, &table)).unwrap();
    assert!(wb.sheets[0].cols.is_empty(), "a negative width is no width");
    assert!(wb.sheets[0].rows.is_empty(), "a height that is not a length is no height");
}

#[test]
fn repeats_past_the_grid_are_clipped_and_the_line_limit_is_reported() {
    let table = r##"<table:table table:name="S"><table:table-column table:visibility="collapse" table:number-columns-repeated="4294967295"/><table:table-row-group><table:table-row table:visibility="collapse" table:number-rows-repeated="1048576"/></table:table-row-group></table:table>"##;
    let automatic = "";
    let (wb, report) = read_ods(&package(automatic, table)).unwrap();
    assert_eq!(wb.sheets[0].cols.len(), 16_384, "columns stop at the grid's edge");
    // Columns and rows share one limit: the 16,384 columns leave the rest of it to the rows.
    assert_eq!(wb.sheets[0].rows.len(), 1_000_000 - 16_384, "rows are stored up to the line limit");
    assert!(report.warnings.iter().any(|w| w.contains("left out")), "{:?}", report.warnings);
}

#[test]
fn a_cell_without_a_style_takes_its_column_default_and_blank_cells_stay_out() {
    let automatic = r##"<style:style style:name="ce12" style:family="table-cell"><style:text-properties fo:font-weight="bold"/></style:style>
        <style:style style:name="ce13" style:family="table-cell"><style:text-properties fo:font-style="italic"/></style:style>"##;
    let table = r##"<table:table table:name="S"><table:table-column table:default-cell-style-name="ce12" table:number-columns-repeated="2"/><table:table-column table:default-cell-style-name="ce13"/><table:table-column/>
        <table:table-row><table:table-cell office:value-type="float" office:value="1"/><table:table-cell office:value-type="float" office:value="2"/><table:table-cell table:style-name="ce12" office:value-type="float" office:value="3"/><table:table-cell office:value-type="float" office:value="4"/><table:table-cell/></table:table-row></table:table>"##;
    let (wb, _) = read_ods(&package(automatic, table)).unwrap();
    let s = &wb.sheets[0];
    let font = |c: u32| wb.styles.get(s.cell(gridcraft_core::CellRef::new(0, c)).unwrap().style).font.clone();
    assert!(font(0).bold && font(1).bold, "columns A and B take their default style");
    assert!(font(2).bold && !font(2).italic, "a cell's own style beats its column's default (C is italic by default)");
    assert!(!font(3).bold && !font(3).italic, "column D has no default");
    assert_eq!(s.cells.len(), 4, "the blank cell in column E is not stored");
}

/// The colour behind the cell at `row` and `col` of the first sheet, whoever gives it: the cell, its row or its column.
fn behind(wb: &Workbook, row: u32, col: u32) -> Option<u32> {
    let at = CellRef::new(row, col);
    let style = wb.sheets[0].cell(at).map_or_else(|| wb.sheets[0].inherited_style_id(at), |cell| cell.style);
    match wb.styles.get(style).fill {
        Fill { pattern: PatternType::Solid, fg: Color::Rgb(rgb), .. } => Some(rgb),
        _ => None,
    }
}

const YELLOW: Option<u32> = Some(0xffff00);
const GREEN: Option<u32> = Some(0x00ff00);
const YELLOW_AND_GREEN: &str = r##"<style:style style:name="yellow" style:family="table-cell"><style:table-cell-properties fo:background-color="#ffff00"/></style:style>
    <style:style style:name="green" style:family="table-cell"><style:table-cell-properties fo:background-color="#00ff00"/></style:style>"##;

#[test]
fn lines_without_a_size_are_as_large_as_the_ones_of_libreoffice() {
    let table = format!(r##"<table:table table:name="S"><table:table-row>{}</table:table-row></table:table>"##, value("1"));
    let (wb, _) = read_ods(&package("", &table)).unwrap();
    let sheet = &wb.sheets[0];
    assert!((sheet.default_col_width - 85.333).abs() < 0.01 && (sheet.default_row_height - 17.067).abs() < 0.01, "0.889 and 0.178 inches");

    // LibreOffice states the size of every line it has, and the usual one is not worth storing.
    let automatic = r##"<style:style style:name="co1" style:family="table-column"><style:table-column-properties style:column-width="0.889in"/></style:style>
        <style:style style:name="ro1" style:family="table-row"><style:table-row-properties style:row-height="0.178in" style:use-optimal-row-height="true"/></style:style>
        <style:style style:name="ro2" style:family="table-row"><style:table-row-properties style:row-height="0.178in" style:use-optimal-row-height="false"/></style:style>"##;
    let table = format!(
        r##"<table:table table:name="S"><table:table-column table:style-name="co1" table:number-columns-repeated="16384"/><table:table-row table:style-name="ro1" table:number-rows-repeated="9">{0}</table:table-row><table:table-row table:style-name="ro2">{0}</table:table-row></table:table>"##,
        value("1")
    );
    let (wb, _) = read_ods(&package(automatic, &table)).unwrap();
    assert!(wb.sheets[0].cols.is_empty());
    assert_eq!(wb.sheets[0].rows.keys().copied().collect::<Vec<_>>(), [9], "only the row the person sized");
}

#[test]
fn the_size_of_the_lines_up_to_the_last_one_is_the_one_of_the_sheet() {
    let automatic = r##"<style:style style:name="narrow" style:family="table-column"><style:table-column-properties style:column-width="0.5in"/></style:style>
        <style:style style:name="wide" style:family="table-column"><style:table-column-properties style:column-width="2in"/></style:style>
        <style:style style:name="high" style:family="table-row"><style:table-row-properties style:row-height="0.5in" style:use-optimal-row-height="true"/></style:style>"##;
    let table = format!(
        r##"<table:table table:name="S"><table:table-column/><table:table-column table:style-name="wide"/><table:table-column table:style-name="narrow" table:number-columns-repeated="3"/><table:table-column table:style-name="narrow" table:number-columns-repeated="16379"/>
        <table:table-row>{}</table:table-row><table:table-row table:style-name="high" table:number-rows-repeated="1048574"><table:table-cell table:number-columns-repeated="16384"/></table:table-row><table:table-row table:style-name="high"><table:table-cell table:number-columns-repeated="16384"/></table:table-row></table:table>"##,
        value("1")
    );
    let (mut wb, _) = read_ods(&package(automatic, &table)).unwrap();
    // The same again from the file it is saved as, twice.
    for _ in 0..3 {
        let sheet = &wb.sheets[0];
        assert!((sheet.default_col_width - 48.0).abs() < 0.01 && (sheet.default_row_height - 48.0).abs() < 0.01);
        let widths: Vec<(u32, f32)> = sheet.cols.iter().map(|(col, line)| (*col, line.size.unwrap())).collect();
        assert_eq!(widths.len(), 2, "{widths:?}");
        assert!((widths[0].1 - 85.333).abs() < 0.01 && widths[1] == (1, 192.0), "the first one keeps the usual width: {widths:?}");
        assert_eq!(sheet.rows.len(), 1, "and so does the first row");
        assert!((sheet.rows[&0].size.unwrap() - 17.067).abs() < 0.01);
        wb = read_ods(&write_ods(&wb).unwrap()).unwrap().0;
    }
}

#[test]
fn a_workbook_keeps_the_size_of_the_lines_it_says_nothing_about() {
    let mut wb = Workbook::new();
    wb.sheet_mut(0).unwrap().set_value(CellRef::new(0, 0), Value::Number(1.0));
    let sheet = &read_ods(&write_ods(&wb).unwrap()).unwrap().0.sheets[0];
    assert_eq!((sheet.default_col_width, sheet.default_row_height), (wb.sheets[0].default_col_width, wb.sheets[0].default_row_height));
    assert!(sheet.cols.is_empty() && sheet.rows.is_empty(), "nothing is stored for a line like all the others");
}

#[test]
fn the_empty_cells_of_a_table_keep_the_style_of_their_column() {
    // LibreOffice gives a column the style its table has, the empty cells of the table none, and the cells of the rows
    // below the table the default one.
    let row = |cells: &str| format!("<table:table-row>{cells}</table:table-row>");
    let table = format!(
        r##"<table:table table:name="S"><table:table-column table:number-columns-repeated="3" table:default-cell-style-name="yellow"/><table:table-column/>{}{}{}<table:table-row table:number-rows-repeated="1048573"><table:table-cell table:style-name="Default" table:number-columns-repeated="3"/><table:table-cell/></table:table-row></table:table>"##,
        row(&format!(r##"{}<table:table-cell table:number-columns-repeated="3"/>"##, value("1"))),
        row(&format!(r##"<table:table-cell/>{}<table:table-cell table:number-columns-repeated="2"/>"##, number_in("green", "2"))),
        row(r##"<table:table-cell table:style-name="green"/><table:table-cell table:number-columns-repeated="3"/>"##),
    );
    let (mut wb, _) = read_ods(&package(YELLOW_AND_GREEN, &table)).unwrap();
    for _ in 0..2 {
        let colors = |row: u32| (0..4).map(|col| behind(&wb, row, col)).collect::<Vec<_>>();
        assert_eq!(colors(0), [YELLOW, YELLOW, YELLOW, None]);
        assert_eq!(colors(1), [YELLOW, GREEN, YELLOW, None]);
        assert_eq!(colors(2), [GREEN, YELLOW, YELLOW, None]);
        assert_eq!(colors(3), [None; 4], "nothing below the table");
        assert!(wb.sheets[0].cols.is_empty(), "the columns have no style of their own");
        assert_eq!(wb.sheets[0].cells.len(), 9);
        wb = read_ods(&write_ods(&wb).unwrap()).unwrap().0;
    }
}

#[test]
fn a_column_and_a_row_with_a_style_to_the_end_keep_it() {
    let table = format!(
        r##"<table:table table:name="S"><table:table-column/><table:table-column table:default-cell-style-name="yellow"/><table:table-column table:number-columns-repeated="16382"/>
        <table:table-row><table:table-cell/>{}<table:table-cell table:number-columns-repeated="16382"/></table:table-row>
        <table:table-row><table:table-cell/><table:table-cell table:style-name="Default"/><table:table-cell table:number-columns-repeated="16382"/></table:table-row>
        <table:table-row><table:table-cell table:style-name="green" table:number-columns-repeated="2"/><table:table-cell table:style-name="Default"/><table:table-cell table:style-name="green" table:number-columns-repeated="16381"/></table:table-row>
        <table:table-row table:number-rows-repeated="1048573"><table:table-cell table:number-columns-repeated="16384"/></table:table-row></table:table>"##,
        value("1")
    );
    let (mut wb, _) = read_ods(&package(YELLOW_AND_GREEN, &table)).unwrap();
    for _ in 0..2 {
        let colors = |row: u32| [0, 1, 2, 3, 9_000].map(|col| behind(&wb, row, col));
        assert_eq!(colors(0), [None, YELLOW, None, None, None]);
        assert_eq!(colors(1), [None; 5], "a cell of the column that says it is plain");
        assert_eq!(colors(2), [GREEN, GREEN, None, GREEN, GREEN], "the row is before the column");
        assert_eq!(colors(1_000_000), [None, YELLOW, None, None, None], "down to the last row");
        assert!(wb.sheets[0].cells.len() < 10, "{} cells", wb.sheets[0].cells.len());
        wb = read_ods(&write_ods(&wb).unwrap()).unwrap().0;
    }
}

/// A cell of the style `style` that shows the number `v`.
fn number_in(style: &str, v: &str) -> String {
    format!(r#"<table:table-cell table:style-name="{style}" office:value-type="float" office:value="{v}"/>"#)
}

#[test]
fn libreoffice_reads_the_sizes_and_the_styles_of_whole_lines() {
    let Some(scratch) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(|d| std::path::PathBuf::from(d).join("whole-lines")) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH to a directory to run the LibreOffice conversions");
        return;
    };
    if std::process::Command::new("soffice").arg("--version").output().is_err() {
        eprintln!("skipped: soffice is not on the PATH");
        return;
    }
    let _profile = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(&scratch).expect("the scratch directory");
    let mut wb = Workbook::new();
    let solid = |rgb: u32| Fill { pattern: PatternType::Solid, fg: Color::Rgb(rgb), ..Fill::default() };
    let yellow = wb.styles.derive(StyleId::DEFAULT, |s| s.fill = solid(0xffff00));
    let green = wb.styles.derive(StyleId::DEFAULT, |s| s.fill = solid(0x00ff00));
    let plain = wb.styles.plain();
    let mut sheet = Sheet::new("S");
    sheet.cols.insert(2, LineInfo { size: Some(120.0), custom: true, style: Some(yellow), ..LineInfo::default() });
    sheet.rows.insert(3, LineInfo { style: Some(green), ..LineInfo::default() });
    sheet.cells.set(CellRef::new(1, 2), Cell { style: plain, ..Cell::default() });
    sheet.cells.set(CellRef::new(3, 0), Cell { style: plain, ..Cell::default() });
    sheet.set_value(CellRef::new(6, 0), Value::Number(1.0));
    wb.sheets = vec![Arc::new(sheet)];
    let back = super::ods_write_tests::through_libreoffice(&scratch, "whole_lines", &wb);
    let sheet = &back.sheets[0];
    let width = |col: u32| sheet.cols.get(&col).and_then(|line| line.size).unwrap_or(sheet.default_col_width);
    for (col, want) in [(0, 64.0), (1, 64.0), (2, 120.0), (3, 64.0), (500, 64.0)] {
        // What comes back is an XLSX file, whose widths are counted in characters of another font.
        assert!((width(col) - want).abs() < want * 0.06, "column {col} is {} wide, not {want}", width(col));
    }
    let height = |row: u32| sheet.rows.get(&row).and_then(|line| line.size).unwrap_or(sheet.default_row_height);
    for row in [0, 3, 6, 50] {
        assert!((height(row) - 20.0).abs() < 2.0, "row {row} is {} high", height(row));
    }
    assert_eq!([0, 1, 2, 6, 70].map(|row| behind(&back, row, 2)), [YELLOW, None, YELLOW, YELLOW, YELLOW], "the column, less its plain cell");
    assert_eq!([0, 1, 2, 60].map(|col| behind(&back, 3, col)), [None, GREEN, GREEN, GREEN], "the row, less its plain cell");
}
