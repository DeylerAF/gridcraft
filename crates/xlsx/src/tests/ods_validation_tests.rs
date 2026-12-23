//! Data validations of ODS files, read: the conditions and messages of
//! `table:content-validations`, the cells each one is set on, and the hostile cases (a very large
//! block, a validation over the whole sheet, base cells outside the grid, undefined names).

use gridcraft_core::CellRef;
use gridcraft_model::{CfOperator, ErrorStyle, Validation, ValidationKind};

use super::make_zip;
use crate::read_ods;

const MIME: &[u8] = b"application/vnd.oasis.opendocument.spreadsheet";
const MANIFEST: &[u8] = br##"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/></manifest:manifest>"##;
const NS: &str = r##"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0""##;

/// A package whose spreadsheet is `body`: the validation block and the sheets.
fn package(body: &str) -> Vec<u8> {
    let content = format!(
        r##"<?xml version="1.0"?><office:document-content {NS}><office:body><office:spreadsheet>{body}</office:spreadsheet></office:body></office:document-content>"##
    );
    make_zip(&[("mimetype", MIME), ("META-INF/manifest.xml", MANIFEST), ("content.xml", content.as_bytes())])
}

/// A validation definition: name, condition (already XML-escaped) and base cell.
fn definition(name: &str, condition: &str, base: &str) -> String {
    format!(
        r#"<table:content-validation table:name="{name}" table:condition="{condition}" table:allow-empty-cell="true" table:base-cell-address="S.{base}"/>"#
    )
}

/// A cell with validation `name` and a number.
fn set(name: &str, value: u32) -> String {
    format!(r#"<table:table-cell table:content-validation-name="{name}" office:value-type="float" office:value="{value}"/>"#)
}

/// A one-sheet body: the validation block and rows of cells.
fn sheet(block: &str, rows: &str) -> String {
    format!(r#"{block}<table:table table:name="S">{rows}</table:table>"#)
}

/// The validations of the one sheet.
fn validations(body: &str) -> (Vec<Validation>, Vec<String>) {
    let (wb, report) = read_ods(&package(body)).expect("the file reads");
    (wb.sheets[0].validations.clone(), report.warnings)
}

fn block(definitions: &[String]) -> String {
    format!("<table:content-validations>{}</table:content-validations>", definitions.concat())
}

#[test]
fn a_list_validation_joins_its_cells_and_keeps_its_messages() {
    let def = r#"<table:content-validation table:name="v1" table:condition="of:cell-content-is-in-list(&quot;yes&quot;;&quot;no&quot;)" table:allow-empty-cell="true" table:base-cell-address="S.A1" table:display-list="unsorted"><table:help-message table:title="Pick" table:display="true"><text:p>Choose one</text:p></table:help-message><table:error-message table:message-type="warning" table:title="Oops" table:display="true"><text:p>Only yes or no</text:p></table:error-message></table:content-validation>"#.to_string();
    let rows = format!(
        "<table:table-row>{}{}</table:table-row><table:table-row>{}{}</table:table-row>",
        set("v1", 1),
        set("v1", 2),
        set("v1", 3),
        set("v1", 4)
    );
    let (found, _) = validations(&sheet(&block(&[def]), &rows));
    assert_eq!(found.len(), 1);
    let v = &found[0];
    assert_eq!(v.kind, ValidationKind::List);
    assert_eq!(v.f1, "\"yes,no\"", "the literal list keeps the model's form");
    assert_eq!(v.ranges.len(), 1, "four adjacent cells join into one range");
    assert_eq!((v.ranges[0].start, v.ranges[0].end), (CellRef::new(0, 0), CellRef::new(1, 1)));
    assert!(v.in_cell_dropdown && v.allow_blank);
    assert_eq!((v.input_title.as_str(), v.input_message.as_str(), v.show_input), ("Pick", "Choose one", true));
    assert_eq!((v.error_title.as_str(), v.error_message.as_str(), v.error_style), ("Oops", "Only yes or no", ErrorStyle::Warning));
}

#[test]
fn a_relative_formula_moves_by_the_distance_from_its_base_cell_to_the_first_range() {
    // The base is B1; the formula names A1, one column to its left. The validation sits on D3:D4,
    // two rows and two columns from the base, so the formula moves to C3.
    let def = definition("v1", "of:cell-content-is-whole-number() and cell-content()&gt;[.A1]", "B1");
    let rows = format!(
        "<table:table-row/><table:table-row/><table:table-row><table:table-cell/><table:table-cell/><table:table-cell/>{}</table:table-row><table:table-row><table:table-cell/><table:table-cell/><table:table-cell/>{}</table:table-row>",
        set("v1", 1),
        set("v1", 2)
    );
    let (found, _) = validations(&sheet(&block(&[def]), &rows));
    let v = &found[0];
    assert_eq!(v.kind, ValidationKind::Whole);
    assert_eq!(v.op, CfOperator::Greater);
    assert_eq!(v.f1, "C3");
    assert_eq!(v.ranges[0].start, CellRef::new(2, 3));
}

#[test]
fn each_condition_family_is_read_with_its_kind_and_operator() {
    // Each definition's base cell is the cell it sits on, so the formulas do not move.
    let conditions = [
        ("n", "of:cell-content-is-whole-number() and cell-content-is-between(1,100)"),
        ("d", "of:cell-content-is-decimal-number() and cell-content-is-not-between(1.5,2.5)"),
        ("t", "of:cell-content-is-date() and cell-content()&lt;40000"),
        ("h", "of:cell-content-is-time() and cell-content()&gt;=0.5"),
        ("l", "of:cell-content-text-length()=3"),
        ("b", "of:cell-content-text-length-is-between(2,4)"),
        ("c", "of:is-true-formula(ISNUMBER([.A1]))"),
        ("r", "of:cell-content-is-in-list([.$A$1:.$A$3])"),
        ("a", "of:true()"),
    ];
    let names: Vec<&str> = conditions.iter().map(|(name, _)| *name).collect();
    let defs: Vec<String> = conditions.iter().enumerate().map(|(i, (name, cond))| definition(name, cond, &format!("A{}", i + 1))).collect();
    let rows: String = names.iter().enumerate().map(|(i, name)| format!("<table:table-row>{}</table:table-row>", set(name, i as u32 + 1))).collect();
    let (found, _) = validations(&sheet(&block(&defs), &rows));
    let by_row = |row: u32| found.iter().find(|v| v.ranges[0].start.row == row).expect("one validation per row");
    let kinds = |row| by_row(row).kind;
    assert_eq!(kinds(0), ValidationKind::Whole);
    assert_eq!((by_row(0).op, by_row(0).f2.clone()), (CfOperator::Between, Some("100".into())));
    assert_eq!(kinds(1), ValidationKind::Decimal);
    assert_eq!(by_row(1).op, CfOperator::NotBetween);
    assert_eq!(kinds(2), ValidationKind::Date);
    assert_eq!((by_row(2).op, by_row(2).f1.clone()), (CfOperator::Less, "40000".into()));
    assert_eq!(kinds(3), ValidationKind::Time);
    assert_eq!(by_row(3).op, CfOperator::GreaterOrEqual);
    assert_eq!((kinds(4), by_row(4).op, by_row(4).f1.clone()), (ValidationKind::TextLength, CfOperator::Equal, "3".into()));
    assert_eq!((kinds(5), by_row(5).op, by_row(5).f2.clone()), (ValidationKind::TextLength, CfOperator::Between, Some("4".into())));
    assert_eq!((kinds(6), by_row(6).f1.clone()), (ValidationKind::Custom, "ISNUMBER(A1)".into()));
    assert_eq!(kinds(7), ValidationKind::List);
    assert_eq!(by_row(7).f1.replace('$', ""), "=A1:A3", "a list range is the model's = source");
    assert_eq!(kinds(8), ValidationKind::Any);
}

#[test]
fn a_rule_over_a_repeated_row_is_one_rectangle() {
    let def = definition("v1", "of:cell-content-is-whole-number() and cell-content()&gt;0", "A1");
    let row = format!(r#"<table:table-row table:number-rows-repeated="5000">{}</table:table-row>"#, set("v1", 1));
    let (found, _) = validations(&sheet(&block(&[def]), &row));
    assert_eq!(found[0].ranges.len(), 1);
    assert_eq!((found[0].ranges[0].start, found[0].ranges[0].end), (CellRef::new(0, 0), CellRef::new(4999, 0)));
}

#[test]
fn a_base_cell_outside_the_grid_or_an_unknown_condition_is_left_out_and_counted() {
    let defs = [
        definition("far", "of:cell-content-is-whole-number() and cell-content()&gt;0", "ZZZ1048577"),
        definition("odd", "of:cell-content-is-whole-number() and cell-content-is-foo(1)", "A1"),
    ];
    let rows = format!("<table:table-row>{}{}</table:table-row>", set("far", 1), set("odd", 2));
    let (found, warnings) = validations(&sheet(&block(&defs), &rows));
    assert!(found.is_empty(), "neither validation is read");
    assert!(warnings.iter().any(|w| w.contains("were not read")), "got: {warnings:?}");
}

#[test]
fn cells_naming_an_undefined_validation_and_repeated_names_are_harmless() {
    let defs = [
        definition("v1", "of:cell-content-is-whole-number() and cell-content()&gt;0", "A1"),
        definition("v1", "of:cell-content-is-whole-number() and cell-content()&gt;9", "A1"),
    ];
    let rows = format!("<table:table-row>{}{}</table:table-row>", set("v1", 1), set("nowhere", 2));
    let (found, warnings) = validations(&sheet(&block(&defs), &rows));
    assert_eq!(found.len(), 1, "the first definition of the name is kept");
    assert_eq!(found[0].f1, "0");
    assert!(warnings.iter().any(|w| w.contains("were not read")), "the undefined name is counted");
}

#[test]
fn a_block_past_the_definition_limit_is_counted_and_the_rest_is_read() {
    // Only the count matters here: the definitions beyond the limit are not kept.
    // The reader's MAX_DEFINITIONS, which this test sizes the block by.
    let limit = 100_000;
    let defs: Vec<String> = (0..limit + 40).map(|i| definition(&format!("d{i}"), "of:true()", "A1")).collect();
    let rows = format!("<table:table-row>{}</table:table-row>", set("d0", 1));
    let (found, warnings) = validations(&sheet(&block(&defs), &rows));
    assert_eq!(found.len(), 1, "the first definition is read");
    assert!(warnings.iter().any(|w| w.contains("were not read")), "the rest is counted");
}
