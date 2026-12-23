//! Data validations of ODS files, read: the conditions and messages of
//! `table:content-validations`, the cells each one is set on, and the hostile cases (a very large
//! block, a validation over the whole sheet, base cells outside the grid, undefined names).

use gridcraft_core::{CellRef, RangeRef};
use gridcraft_model::{CfOperator, ErrorStyle, Validation, ValidationKind};

use super::make_zip;
use crate::{read_ods, write_ods, write_ods_report};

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

/// A workbook with one sheet `S` holding the validations and the cells `(row, col, value)`.
fn workbook(validations: Vec<Validation>, cells: &[(u32, u32, f64)]) -> gridcraft_model::Workbook {
    use gridcraft_model::{Cell, Sheet, StyleId, Workbook};
    use std::sync::Arc;
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let mut sheet = Sheet::new("S");
    for &(row, col, value) in cells {
        sheet.cells.set(
            CellRef::new(row, col),
            Cell { value: gridcraft_core::Value::Number(value), formula: None, style: StyleId::DEFAULT, py: None, rich: None },
        );
    }
    sheet.validations = validations;
    wb.sheets.push(Arc::new(sheet));
    wb
}

fn one_range(kind: ValidationKind, op: CfOperator, f1: &str, range: gridcraft_core::RangeRef) -> Validation {
    Validation { ranges: vec![range], kind, op, f1: f1.into(), ..Validation::default() }
}

#[test]
fn a_validation_survives_a_round_trip_through_the_writer() {
    let mut list = one_range(ValidationKind::List, CfOperator::Between, "\"yes,no\"", RangeRef::new(CellRef::new(0, 0), CellRef::new(1, 1)));
    list.error_message = "Only yes or no".into();
    list.error_style = ErrorStyle::Information;
    list.input_title = "Pick".into();
    list.input_message = "Choose one".into();
    list.show_input = true;
    let between = Validation {
        f2: Some("100".into()),
        allow_blank: true,
        ..one_range(ValidationKind::Whole, CfOperator::NotBetween, "1", RangeRef::new(CellRef::new(3, 2), CellRef::new(4, 2)))
    };
    // Kept apart from the list (A1:B2) so that its base cell is not covered by another validation.
    let custom = one_range(ValidationKind::Custom, CfOperator::Between, "ISNUMBER(A1)", RangeRef::new(CellRef::new(1, 3), CellRef::new(3, 3)));
    let wb = workbook(vec![list, between, custom], &[(0, 0, 1.0), (4, 2, 7.0)]);
    let bytes = write_ods(&wb).expect("the workbook is written");
    let (back, _) = read_ods(&bytes).expect("the written file reads back");
    let found = &back.sheets[0].validations;
    assert_eq!(found.len(), 3, "each validation is read back");

    let list = found.iter().find(|v| v.kind == ValidationKind::List).expect("the list");
    assert_eq!(list.f1, "\"yes,no\"");
    assert_eq!(list.ranges, vec![RangeRef::new(CellRef::new(0, 0), CellRef::new(1, 1))]);
    assert_eq!((list.input_title.as_str(), list.input_message.as_str(), list.show_input), ("Pick", "Choose one", true));
    assert_eq!((list.error_message.as_str(), list.error_style), ("Only yes or no", ErrorStyle::Information));

    let whole = found.iter().find(|v| v.kind == ValidationKind::Whole).expect("the whole number");
    assert_eq!((whole.op, whole.f1.as_str(), whole.f2.as_deref(), whole.allow_blank), (CfOperator::NotBetween, "1", Some("100"), true));
    assert_eq!(whole.ranges, vec![RangeRef::new(CellRef::new(3, 2), CellRef::new(4, 2))]);

    let custom = found.iter().find(|v| v.kind == ValidationKind::Custom).expect("the custom formula");
    assert_eq!(custom.f1, "ISNUMBER(A1)", "a formula relative to its range comes back relative to the same cell");
    assert_eq!(custom.ranges, vec![RangeRef::new(CellRef::new(1, 3), CellRef::new(3, 3))]);
}

/// The messages of a validation keep the spaces at their edges: they are written as text spaces.
#[test]
fn a_validation_message_keeps_the_spaces_at_its_edges() {
    let mut list = one_range(ValidationKind::List, CfOperator::Between, "\"yes,no\"", RangeRef::new(CellRef::new(0, 0), CellRef::new(1, 1)));
    list.show_input = true;
    list.input_title = "Pick".into();
    list.input_message = " Choose one ".into();
    list.show_error = true;
    list.error_title = "Oops".into();
    list.error_message = "Only yes or no ".into();
    let wb = workbook(vec![list], &[(0, 0, 1.0)]);
    let (back, _) = read_ods(&write_ods(&wb).expect("the workbook is written")).expect("the written file reads back");
    let found = back.sheets[0].validations.first().expect("the list is read back");
    assert_eq!((found.input_message.as_str(), found.error_message.as_str()), (" Choose one ", "Only yes or no "));
}

#[test]
fn a_list_range_survives_a_round_trip_as_its_source() {
    let range = one_range(ValidationKind::List, CfOperator::Between, "=$A$1:$A$3", RangeRef::new(CellRef::new(1, 2), CellRef::new(2, 2)));
    let wb = workbook(vec![range], &[]);
    let (back, _) = read_ods(&write_ods(&wb).unwrap()).unwrap();
    let v = &back.sheets[0].validations[0];
    assert_eq!(v.f1.replace('$', ""), "=A1:A3");
    assert_eq!(v.ranges, vec![RangeRef::new(CellRef::new(1, 2), CellRef::new(2, 2))]);
}

#[test]
fn a_validation_past_the_blank_cell_limit_keeps_its_content_cells_and_says_so() {
    // A rule over a whole column with one cell far below the blank limit: the blanks above it are
    // written up to the limit, and the content cell is named as well.
    let rule = one_range(ValidationKind::Whole, CfOperator::Greater, "0", RangeRef::new(CellRef::new(0, 0), CellRef::new(1_048_575, 0)));
    let mut wb = workbook(vec![rule], &[(500_000, 0, 5.0)]);
    let _ = &mut wb;
    let (bytes, warnings) = write_ods_report(&wb, &|_, _| String::new()).expect("the workbook is written");
    assert!(warnings.iter().any(|w| w.contains("validated blank cells past the save's limit")), "got: {warnings:?}");
    let (back, _) = read_ods(&bytes).unwrap();
    let covered = |at: CellRef| back.sheets[0].validations.iter().any(|v| v.ranges.iter().any(|r| r.contains(at)));
    assert!(covered(CellRef::new(500_000, 0)), "the content cell keeps its validation");
    assert!(covered(CellRef::new(0, 0)), "the blanks up to the limit are written");
    assert!(!covered(CellRef::new(200_000, 0)), "the blanks past the limit are not");
}

#[test]
fn a_validation_with_no_spelling_is_left_out_and_reported() {
    let bad = one_range(ValidationKind::Custom, CfOperator::Between, "SUM(", RangeRef::new(CellRef::new(0, 0), CellRef::new(0, 0)));
    let wb = workbook(vec![bad], &[(0, 0, 1.0)]);
    let (bytes, warnings) = write_ods_report(&wb, &|_, _| String::new()).expect("the workbook is written");
    assert!(warnings.iter().any(|w| w.contains("data validations")), "got: {warnings:?}");
    let (back, _) = read_ods(&bytes).unwrap();
    assert!(back.sheets[0].validations.is_empty());
}

#[test]
fn a_validation_whose_base_cell_another_one_covers_is_left_out_and_reported() {
    // The list covers A1:B2, so B2, the base of the custom rule, is not free for it.
    let list = one_range(ValidationKind::List, CfOperator::Between, "\"yes,no\"", RangeRef::new(CellRef::new(0, 0), CellRef::new(1, 1)));
    let custom = one_range(ValidationKind::Custom, CfOperator::Between, "ISNUMBER(A1)", RangeRef::new(CellRef::new(1, 1), CellRef::new(3, 1)));
    let wb = workbook(vec![list, custom], &[(0, 0, 1.0)]);
    let (bytes, warnings) = write_ods_report(&wb, &|_, _| String::new()).expect("the workbook is written");
    assert!(warnings.iter().any(|w| w.contains("top-left cell")), "got: {warnings:?}");
    let (back, _) = read_ods(&bytes).unwrap();
    assert_eq!(back.sheets[0].validations.len(), 1, "only the list is written");
    assert_eq!(back.sheets[0].validations[0].kind, ValidationKind::List);
}

/// Converts `input` with LibreOffice into the folder `out` as XLSX and returns the new file.
fn to_xlsx(input: &std::path::Path, out: &std::path::Path) -> Option<std::path::PathBuf> {
    let profile = std::env::var_os("GRIDCRAFT_ODS_PROFILE").map(std::path::PathBuf::from)?;
    std::fs::create_dir_all(out).ok()?;
    let status = std::process::Command::new("soffice")
        .arg(format!("-env:UserInstallation=file://{}", profile.display()))
        .args(["--headless", "--convert-to", "xlsx", "--outdir"])
        .arg(out)
        .arg(input)
        .status()
        .ok()?;
    if !status.success() {
        return None;
    }
    input.file_stem().map(|stem| out.join(stem).with_extension("xlsx"))
}

/// Needs `soffice` and the environment variables GRIDCRAFT_ODS_SCRATCH (a folder for the files) and
/// GRIDCRAFT_ODS_PROFILE (LibreOffice's profile). Without them the test says so and passes.
#[test]
fn libreoffice_reads_the_validations_of_a_written_ods_as_xlsx() {
    let Some(scratch) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(std::path::PathBuf::from) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH to run the LibreOffice validation test");
        return;
    };
    if std::env::var_os("GRIDCRAFT_ODS_PROFILE").is_none() || std::process::Command::new("soffice").arg("--version").output().is_err() {
        eprintln!("skipped: soffice or GRIDCRAFT_ODS_PROFILE is missing");
        return;
    }
    let _profile = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    let list = Validation {
        ranges: vec![RangeRef::new(CellRef::new(0, 0), CellRef::new(1, 1))],
        kind: ValidationKind::List,
        f1: "\"yes,no\"".into(),
        ..Validation::default()
    };
    let whole = Validation {
        ranges: vec![RangeRef::new(CellRef::new(1, 3), CellRef::new(3, 3))],
        kind: ValidationKind::Whole,
        op: CfOperator::Greater,
        f1: "0".into(),
        ..Validation::default()
    };
    let custom = Validation {
        ranges: vec![RangeRef::new(CellRef::new(1, 5), CellRef::new(3, 5))],
        kind: ValidationKind::Custom,
        f1: "ISNUMBER(A1)".into(),
        ..Validation::default()
    };
    let wb = workbook(vec![list, whole, custom], &[(0, 0, 1.0)]);
    let out = scratch.join("validations");
    std::fs::create_dir_all(&out).expect("the scratch folder is created");
    let ods = out.join("validations.ods");
    std::fs::write(&ods, write_ods(&wb).expect("the workbook is written")).expect("the file is written");
    let Some(xlsx) = to_xlsx(&ods, &out.join("converted")) else {
        panic!("LibreOffice could not convert the written file to xlsx");
    };
    let (back, _) = crate::read_xlsx(&std::fs::read(&xlsx).expect("the xlsx is read")).expect("the xlsx reads");
    let found = &back.sheets[0].validations;
    for want in &wb.sheets[0].validations {
        let got = found.iter().find(|v| v.kind == want.kind && v.ranges == want.ranges);
        let got = got.unwrap_or_else(|| panic!("LibreOffice lost the {:?} validation on {:?}; it read {found:?}", want.kind, want.ranges));
        assert_eq!(got.f1, want.f1, "the formula of the {:?} validation after LibreOffice", want.kind);
        // The operator means something for a number rule only; a list or a formula keeps the default.
        if want.kind == ValidationKind::Whole {
            assert_eq!(got.op, want.op, "the operator of the whole-number validation after LibreOffice");
        }
    }
}
