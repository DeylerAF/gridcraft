//! Columns and rows of ODS files: widths and heights, hidden and filtered lines, outline levels
//! from row groups, and the limit on stored line sizes.

use super::make_zip;
use crate::read_ods;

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
    let automatic = r##"<style:style style:name="ro4" style:family="table-row"><style:table-row-properties style:row-height="0.5cm"/></style:style>
        <style:style style:name="co3" style:family="table-column"><style:table-column-properties style:column-width="1cm"/></style:style>"##;
    let table = r##"<table:table table:name="S"><table:table-column table:style-name="co3" table:number-columns-repeated="4294967295"/><table:table-row table:style-name="ro4" table:number-rows-repeated="1048576"/></table:table>"##;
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
