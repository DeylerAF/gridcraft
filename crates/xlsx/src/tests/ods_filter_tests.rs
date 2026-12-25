//! The ODS writer and reader for filters, tables and the formulas that name them. The spellings
//! are the ones LibreOffice 26.8 writes and reads (probed with it on its own files).

use std::io::Read;

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::{Cell, Color, FilterCriterion, Formula, Sheet, StyleId, Table, TableColumn, TotalsFn, Workbook};

use super::make_zip;
use crate::{read_ods, write_ods};

const MIME: &[u8] = b"application/vnd.oasis.opendocument.spreadsheet";
const MANIFEST: &[u8] = br##"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/></manifest:manifest>"##;
/// The namespaces LibreOffice declares on its content, with its own extensions.
const NS: &str = r##"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:calcext="urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0" xmlns:loext="urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0""##;

fn at(row: u32, col: u32) -> CellRef {
    CellRef::new(row, col)
}

/// The text of one part of the package the writer made.
fn part(bytes: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a zip package");
    let mut file = zip.by_name(name).expect("the part is in the package");
    let mut text = String::new();
    file.read_to_string(&mut text).expect("UTF-8 text");
    text
}

fn text_cell(sheet: &mut Sheet, row: u32, col: u32, text: &str) {
    sheet.cells.set(at(row, col), Cell { value: Value::text(text), formula: None, style: StyleId::DEFAULT, py: None, rich: None });
}

fn number_cell(sheet: &mut Sheet, row: u32, col: u32, n: f64) {
    sheet.cells.set(at(row, col), Cell { value: Value::Number(n), formula: None, style: StyleId::DEFAULT, py: None, rich: None });
}

fn formula_cell(sheet: &mut Sheet, row: u32, col: u32, text: &str) {
    sheet.cells.set(at(row, col), Cell::formula(Formula::new(text)));
}

/// The `table:formula` values of the written content, in document order.
fn formulas(bytes: &[u8]) -> Vec<String> {
    let content = part(bytes, "content.xml");
    let mut out = Vec::new();
    let mut rest = content.as_str();
    while let Some(i) = rest.find("table:formula=\"") {
        rest = &rest[i + "table:formula=\"".len()..];
        let end = rest.find('"').expect("a closing quote");
        out.push(rest[..end].replace("&quot;", "\"").replace("&amp;", "&"));
        rest = &rest[end..];
    }
    out
}

/// A sheet named `Tab` with a three-column table `Sales` (header row 1, four data rows) and the
/// formulas of each test put in column E.
fn structured_workbook(formulas_text: &[(u32, u32, &str)]) -> Workbook {
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let mut sheet = Sheet::new("Tab");
    for (c, name) in ["Region", "Units", "Price"].into_iter().enumerate() {
        text_cell(&mut sheet, 0, c as u32, name);
    }
    for r in 1..5u32 {
        text_cell(&mut sheet, r, 0, "North");
        number_cell(&mut sheet, r, 1, f64::from(r));
        number_cell(&mut sheet, r, 2, f64::from(r) * 2.0);
    }
    for &(row, col, text) in formulas_text {
        formula_cell(&mut sheet, row, col, text);
    }
    sheet.tables.push(table("Sales", RangeRef::new(at(0, 0), at(4, 2)), &["Region", "Units", "Price"]));
    wb.sheets.push(std::sync::Arc::new(sheet));
    wb
}

/// A table over `range`, its header row named `columns`, with no totals row and no style.
fn table(name: &str, range: RangeRef, columns: &[&str]) -> Table {
    Table {
        id: 1,
        name: name.to_string(),
        range,
        header_row: true,
        totals_row: false,
        columns: columns
            .iter()
            .map(|c| TableColumn {
                name: c.to_string(),
                totals: TotalsFn::None,
                totals_label: None,
                formula: None,
                unique_name: None,
                query_field_id: None,
                xml: None,
                no_button: None,
            })
            .collect(),
        style: String::new(),
        banded_rows: false,
        banded_cols: false,
        first_col: false,
        last_col: false,
        filter_button: true,
        filter: Vec::new(),
        table_type: None,
        connection_id: None,
        query_table: None,
    }
}

#[test]
fn structured_references_are_written_as_the_cells_they_name() {
    // Written the way LibreOffice saves them: a row of the table moves with its row, a column is absolute.
    let wb = structured_workbook(&[
        (1, 4, "Sales[[#This Row],[Units]]*2"),
        (0, 4, "SUM(Sales[Units])"),
        (0, 5, "ROWS(Sales[#Data])"),
        (0, 6, "COUNTA(Sales[[#Headers],[Price]])"),
        (0, 7, "SUM(Sales[[#All],[Region]])"),
    ]);
    let bytes = write_ods(&wb).expect("written");
    let f = formulas(&bytes);
    assert!(f.contains(&"of:=[$Tab.$B2]*2".to_string()), "a this-row reference: {f:?}");
    assert!(f.contains(&"of:=SUM([$Tab.$B$2:.$B$5])".to_string()), "a column is its data range: {f:?}");
    assert!(f.contains(&"of:=ROWS([$Tab.$A$2:.$C$5])".to_string()), "#Data is the data rows: {f:?}");
    assert!(f.contains(&"of:=COUNTA([$Tab.$C$1])".to_string()), "#Headers is the header row: {f:?}");
    assert!(f.contains(&"of:=SUM([$Tab.$A$1:.$A$5])".to_string()), "#All is the whole table: {f:?}");
}

#[test]
fn a_structured_reference_written_as_cells_is_named_as_lost() {
    // The file holds the cells the reference named, not the table: a row added later is not in them.
    let (bytes, warnings) = crate::write_ods_report(&structured_workbook(&[(0, 4, "SUM(Sales[Units])")]), &|_, _| String::new()).expect("written");
    assert_eq!(formulas(&bytes), vec!["of:=SUM([$Tab.$B$2:.$B$5])".to_string()]);
    assert!(warnings.iter().any(|w| w.contains("structured references written as cell ranges")), "{warnings:?}");
    let (_, plain) = crate::write_ods_report(&structured_workbook(&[(0, 4, "SUM(B2:B5)")]), &|_, _| String::new()).expect("written");
    assert!(!plain.iter().any(|w| w.contains("structured references")), "a plain range is not named: {plain:?}");
}

#[test]
fn a_structured_reference_that_names_nothing_is_not_written() {
    // A missing table, a column the table does not have, and a this-row reference outside the table.
    let wb = structured_workbook(&[(0, 4, "SUM(Missing[Units])"), (0, 5, "SUM(Sales[Nope])"), (9, 4, "Sales[[#This Row],[Units]]")]);
    let bytes = write_ods(&wb).expect("written");
    let f = formulas(&bytes);
    assert!(f.is_empty(), "no formula is written for these: {f:?}");
}

#[test]
fn implicit_intersection_and_cross_sheet_spans_have_their_spelling() {
    let wb = structured_workbook(&[(0, 4, "@A1:A3"), (1, 4, "Tab:Tab!A1"), (2, 4, "SUM(A1:A3)")]);
    let bytes = write_ods(&wb).expect("written");
    let f = formulas(&bytes);
    assert!(f.contains(&"of:=[.A1:.A3]".to_string()), "a formula outside a matrix implies the @: {f:?}");
    assert!(f.contains(&"of:=SUM([.A1:.A3])".to_string()), "a plain range: {f:?}");
}

#[test]
fn spill_trim_and_calls_of_a_value_stay_out_of_the_file() {
    let wb = structured_workbook(&[(0, 4, "A1#"), (1, 4, "A1.:B2"), (2, 4, "LAMBDA(x,x*2)(3)")]);
    let bytes = write_ods(&wb).expect("written");
    let f = formulas(&bytes);
    assert!(f.is_empty(), "none of these has a spelling in LibreOffice: {f:?}");
}

#[test]
fn a_range_built_from_two_references_reads_back_as_the_range() {
    let wb = structured_workbook(&[(0, 4, "A1:A3"), (1, 4, "@A1:A3")]);
    let bytes = write_ods(&wb).expect("written");
    let (back, _) = read_ods(&bytes).expect("read");
    let sheet = back.sheet(0).expect("the sheet");
    let printed =
        |row: u32| sheet.cells.get(at(row, 4)).and_then(|c| c.formula.as_ref()).and_then(|f| f.expr()).map(|e| gridcraft_formula::print(&e));
    assert_eq!(printed(0).as_deref(), Some("A1:A3"));
    assert_eq!(printed(1).as_deref(), Some("@A1:A3"));
}

#[test]
fn a_span_over_two_sheets_names_both_sheets() {
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let mut first = Sheet::new("Tab");
    number_cell(&mut first, 0, 0, 1.0);
    wb.sheets.push(std::sync::Arc::new(first));
    let mut second = Sheet::new("Second");
    number_cell(&mut second, 0, 0, 2.0);
    formula_cell(&mut second, 1, 0, "SUM(Tab:Second!A1:A2)");
    wb.sheets.push(std::sync::Arc::new(second));
    let bytes = write_ods(&wb).expect("written");
    assert_eq!(formulas(&bytes), vec!["of:=SUM([$Tab.A1:$Second.A2])".to_string()]);
}

// ---------------------------------------------------------------- reading filters and tables

/// The database ranges of LibreOffice 26.8's own output for an xlsx file with a value list and
/// blanks, a top-two filter and a text filter with a background colour, trimmed to those three
/// ranges and one named range with a totals row.
const LO_RANGES: &str = r##"<table:database-ranges><table:database-range table:name="Sales" table:target-range-address="Tab.A1:Tab.C6" table:display-filter-buttons="true" calcext:contains-footer="true"/><table:database-range table:name="__Anonymous_Sheet_DB__0" table:target-range-address="Lists.A1:Lists.C6" table:display-filter-buttons="true"><table:filter><table:filter-or><table:filter-condition table:value="North" table:operator="=" table:field-number="0"><table:filter-set-item table:value="North"/><table:filter-set-item table:value="South"/></table:filter-condition><table:filter-condition table:data-type="number" table:value="66" table:operator="empty" table:field-number="0"/></table:filter-or></table:filter></table:database-range><table:database-range table:name="__Anonymous_Sheet_DB__1" table:target-range-address="Top.A1:Top.C6" table:display-filter-buttons="true"><table:filter><table:filter-and><table:filter-condition table:data-type="number" table:value="2" table:operator="top values" table:field-number="1"/></table:filter-and></table:filter></table:database-range><table:database-range table:name="__Anonymous_Sheet_DB__2" table:target-range-address="Colour.A1:Colour.C6" table:display-filter-buttons="true"><table:filter><table:filter-and><table:filter-condition table:value="N" table:operator="begins-with" table:field-number="0"/><table:filter-condition loext:data-type="background-color" table:value="#000000" table:operator="=" table:field-number="1"/></table:filter-and></table:filter></table:database-range></table:database-ranges>"##;

/// A six-row grid: a header, four data rows and a totals row, in columns Region, Units and Price.
fn grid() -> Vec<Vec<&'static str>> {
    vec![
        vec!["Region", "Units", "Price"],
        vec!["North", "1", "2"],
        vec!["South", "2", "4"],
        vec!["North", "3", "6"],
        vec!["", "4", "8"],
        vec!["Total", "10", "20"],
    ]
}

/// A package of sheets (each a name and its text rows), with the database ranges `ranges` after them,
/// where LibreOffice writes them.
fn document(sheets: &[(&str, Vec<Vec<&str>>)], ranges: &str) -> Vec<u8> {
    let mut body = String::new();
    for (name, rows) in sheets {
        body.push_str(&format!(r#"<table:table table:name="{name}">"#));
        for row in rows {
            body.push_str("<table:table-row>");
            for cell in row {
                if cell.is_empty() {
                    body.push_str("<table:table-cell/>");
                } else {
                    body.push_str(&format!(r#"<table:table-cell office:value-type="string"><text:p>{cell}</text:p></table:table-cell>"#));
                }
            }
            body.push_str("</table:table-row>");
        }
        body.push_str("</table:table>");
    }
    let content = format!(
        r##"<?xml version="1.0"?><office:document-content {NS}><office:body><office:spreadsheet><table:calculation-settings/>{body}{ranges}</office:spreadsheet></office:body></office:document-content>"##
    );
    make_zip(&[("mimetype", MIME), ("META-INF/manifest.xml", MANIFEST), ("content.xml", content.as_bytes())])
}

/// The workbook read from `document`, and the warnings of its read.
fn read(sheets: &[(&str, Vec<Vec<&str>>)], ranges: &str) -> (Workbook, Vec<String>) {
    let (wb, report) = read_ods(&document(sheets, ranges)).expect("a readable document");
    (wb, report.warnings)
}

/// The four sheets of the LibreOffice fixture, each with the grid.
fn lo_sheets() -> Vec<(&'static str, Vec<Vec<&'static str>>)> {
    vec![("Lists", grid()), ("Top", grid()), ("Colour", grid()), ("Tab", grid())]
}

fn sheet_named<'w>(wb: &'w Workbook, name: &str) -> &'w Sheet {
    wb.sheets.iter().find(|s| s.name == name).map(|s| s.as_ref()).expect("the sheet")
}

fn values(list: &[&str], blanks: bool) -> FilterCriterion {
    FilterCriterion::Values {
        values: list.iter().map(|v| v.to_string()).collect(),
        blanks,
        identities: Vec::new(),
        dates: Vec::new(),
        calendar_type: None,
    }
}

#[test]
fn libreoffice_filters_read_as_the_autofilter_of_their_sheet_and_the_table_of_the_named_range() {
    let (wb, warnings) = read(&lo_sheets(), LO_RANGES);
    assert!(warnings.is_empty(), "every range of the fixture is read: {warnings:?}");

    let lists = sheet_named(&wb, "Lists").autofilter.clone().expect("the AutoFilter of Lists");
    assert_eq!(lists.range, RangeRef::new(at(0, 0), at(5, 2)));
    assert_eq!(lists.criteria, vec![(0, values(&["North", "South"], true))]);

    let top = sheet_named(&wb, "Top").autofilter.clone().expect("the AutoFilter of Top");
    assert_eq!(top.criteria, vec![(1, FilterCriterion::Top10 { bottom: false, percent: false, count: 2 })]);

    let colour = sheet_named(&wb, "Colour").autofilter.clone().expect("the AutoFilter of Colour");
    let black = Color::from_hex("#000000").expect("a colour");
    assert_eq!(
        colour.criteria,
        vec![(0, FilterCriterion::Custom { a: ("beginsWith".into(), "N".into()), b: None, and: false }), (1, FilterCriterion::FillColor(black))]
    );

    let tab = sheet_named(&wb, "Tab");
    assert!(tab.autofilter.is_none(), "a named range is a table, not the AutoFilter");
    assert_eq!(tab.tables.len(), 1);
    let table = &tab.tables[0];
    assert_eq!(table.name, "Sales");
    assert_eq!(table.range, RangeRef::new(at(0, 0), at(5, 2)));
    assert!(table.header_row && table.totals_row && table.filter_button);
    let names: Vec<&str> = table.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Region", "Units", "Price"], "the header row names the columns");
    assert!(table.style.is_empty(), "LibreOffice writes no table style, so none is invented");
}

#[test]
fn a_criterion_past_the_range_or_in_a_nested_group_is_left_out_and_counted() {
    let past = r#"<table:database-ranges><table:database-range table:name="__Anonymous_Sheet_DB__0" table:target-range-address="Lists.A1:Lists.C6" table:display-filter-buttons="true"><table:filter><table:filter-and><table:filter-condition table:value="North" table:operator="=" table:field-number="7"/><table:filter-condition table:value="1" table:operator="=" table:field-number="1"/></table:filter-and></table:filter></table:database-range></table:database-ranges>"#;
    let (wb, warnings) = read(&lo_sheets(), past);
    let lists = sheet_named(&wb, "Lists").autofilter.clone().expect("the AutoFilter");
    assert_eq!(lists.criteria, vec![(1, values(&["1"], false))], "field 7 is outside three columns and is left out");
    assert!(warnings.iter().any(|w| w.contains("database ranges")), "the left-out condition is reported: {warnings:?}");

    let nested = r#"<table:database-ranges><table:database-range table:name="__Anonymous_Sheet_DB__0" table:target-range-address="Lists.A1:Lists.C6" table:display-filter-buttons="true"><table:filter><table:filter-and><table:filter-or><table:filter-condition table:value="North" table:operator="=" table:field-number="0"/></table:filter-or></table:filter-and></table:filter></table:database-range></table:database-ranges>"#;
    let (wb, warnings) = read(&lo_sheets(), nested);
    let lists = sheet_named(&wb, "Lists").autofilter.clone().expect("the AutoFilter");
    assert!(lists.criteria.is_empty(), "a group inside a group is not read");
    assert!(!warnings.is_empty());
}

#[test]
fn a_value_list_of_the_cap_is_read_and_one_past_it_is_left_out() {
    let items = |n: usize| -> String { (0..n).map(|i| format!(r#"<table:filter-set-item table:value="v{i}"/>"#)).collect() };
    let ranges = |n: usize| {
        format!(
            r#"<table:database-ranges><table:database-range table:name="__Anonymous_Sheet_DB__0" table:target-range-address="Lists.A1:Lists.C6" table:display-filter-buttons="true"><table:filter><table:filter-or><table:filter-condition table:value="v0" table:operator="=" table:field-number="0">{}</table:filter-condition></table:filter-or></table:filter></table:database-range></table:database-ranges>"#,
            items(n)
        )
    };
    let (wb, _) = read(&lo_sheets(), &ranges(10_000));
    let read_list = sheet_named(&wb, "Lists").autofilter.clone().expect("the AutoFilter");
    match &read_list.criteria[..] {
        [(0, FilterCriterion::Values { values, .. })] => assert_eq!(values.len(), 10_000),
        other => panic!("the list of the cap is read: {other:?}"),
    }
    let (wb, warnings) = read(&lo_sheets(), &ranges(10_001));
    let past = sheet_named(&wb, "Lists").autofilter.clone().expect("the AutoFilter");
    assert!(past.criteria.is_empty(), "a list one past the cap is left out, not cut short");
    assert!(warnings.iter().any(|w| w.contains("database ranges")));
}

#[test]
fn ranges_that_name_no_sheet_or_run_by_column_are_skipped() {
    let ranges = r#"<table:database-ranges><table:database-range table:name="Lost" table:target-range-address="Missing.A1:Missing.C6"/><table:database-range table:name="Upright" table:target-range-address="Tab.A1:Tab.C6" table:orientation="column"/><table:database-range table:name="Sales" table:target-range-address="Tab.A1:Tab.C6"/><table:database-range table:name="sales" table:target-range-address="Tab.A1:Tab.C6"/></table:database-ranges>"#;
    let (wb, warnings) = read(&lo_sheets(), ranges);
    let tab = sheet_named(&wb, "Tab");
    assert_eq!(tab.tables.len(), 1, "the second name with the same letters is not a second table");
    assert_eq!(tab.tables[0].name, "Sales");
    assert!(sheet_named(&wb, "Lists").autofilter.is_none());
    assert!(warnings.iter().any(|w| w.contains("database ranges")));
}

#[test]
fn a_repeated_header_name_gets_a_number_and_an_empty_one_gets_its_column_number() {
    let mut rows = grid();
    rows[0] = vec!["Region", "Region", ""];
    let sheets = vec![("Lists", grid()), ("Top", grid()), ("Colour", grid()), ("Tab", rows)];
    let (wb, _) = read(&sheets, LO_RANGES);
    let names: Vec<&str> = sheet_named(&wb, "Tab").tables[0].columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Region", "Region2", "Column3"]);
}

#[test]
fn a_value_with_wildcard_characters_is_literal_in_a_value_list_and_refused_in_a_wildcard_comparison() {
    // A value list compares display text exactly, so `N*` is a literal value there.
    let literal = r#"<table:database-ranges><table:database-range table:name="__Anonymous_Sheet_DB__0" table:target-range-address="Lists.A1:Lists.C6" table:display-filter-buttons="true"><table:filter><table:filter-and><table:filter-condition table:value="N*" table:operator="=" table:field-number="0"/></table:filter-and></table:filter></table:database-range></table:database-ranges>"#;
    let (wb, _) = read(&lo_sheets(), literal);
    let lists = sheet_named(&wb, "Lists").autofilter.clone().expect("the AutoFilter");
    assert_eq!(lists.criteria, vec![(0, values(&["N*"], false))]);

    // The model's `<>` honours wildcards, so an exact `!=` with `*` cannot be held.
    let not_equal = r#"<table:database-ranges><table:database-range table:name="__Anonymous_Sheet_DB__0" table:target-range-address="Lists.A1:Lists.C6" table:display-filter-buttons="true"><table:filter><table:filter-and><table:filter-condition table:value="N*" table:operator="!=" table:field-number="0"/></table:filter-and></table:filter></table:database-range></table:database-ranges>"#;
    let (wb, _) = read(&lo_sheets(), not_equal);
    assert!(sheet_named(&wb, "Lists").autofilter.clone().expect("the AutoFilter").criteria.is_empty());

    // An unknown colour is not held either.

    let colour = r#"<table:database-ranges><table:database-range table:name="__Anonymous_Sheet_DB__0" table:target-range-address="Lists.A1:Lists.C6" table:display-filter-buttons="true"><table:filter><table:filter-and><table:filter-condition loext:data-type="background-color" table:value="red" table:operator="=" table:field-number="0"/></table:filter-and></table:filter></table:database-range></table:database-ranges>"#;
    let (wb, _) = read(&lo_sheets(), colour);
    assert!(sheet_named(&wb, "Lists").autofilter.clone().expect("the AutoFilter").criteria.is_empty());
}

#[test]
fn a_sheet_name_in_quotes_in_an_address_is_read() {
    let sheets = vec![("My sheet", grid())];
    let ranges = r#"<table:database-ranges><table:database-range table:name="__Anonymous_Sheet_DB__0" table:target-range-address="'My sheet'.A1:'My sheet'.C6" table:display-filter-buttons="true"/></table:database-ranges>"#;
    let (wb, warnings) = read(&sheets, ranges);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(sheet_named(&wb, "My sheet").autofilter.clone().expect("the AutoFilter").range, RangeRef::new(at(0, 0), at(5, 2)));
}

// ---------------------------------------------------------------- writing filters and tables

/// A sheet of `grid()` text, with the given column filters as its AutoFilter over the grid.
fn put_grid(sheet: &mut Sheet) {
    for (r, row) in grid().iter().enumerate() {
        for (c, text) in row.iter().enumerate() {
            if !text.is_empty() {
                text_cell(sheet, r as u32, c as u32, text);
            }
        }
    }
}

fn autofilter_sheet(name: &str, criteria: Vec<(u32, FilterCriterion)>) -> Sheet {
    let mut sheet = Sheet::new(name);
    put_grid(&mut sheet);
    sheet.autofilter = Some(gridcraft_model::AutoFilter { range: RangeRef::new(at(0, 0), at(5, 2)), criteria, no_button: vec![] });
    sheet
}

/// A workbook with one sheet per filter kind LibreOffice reads back, and a table with a totals row
/// and a filter.
fn written_workbook() -> Workbook {
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let values = FilterCriterion::Values {
        values: vec!["North".into(), "South".into()],
        blanks: true,
        identities: Vec::new(),
        dates: Vec::new(),
        calendar_type: None,
    };
    wb.sheets.push(std::sync::Arc::new(autofilter_sheet("Lists", vec![(0, values)])));
    wb.sheets.push(std::sync::Arc::new(autofilter_sheet("Top", vec![(1, FilterCriterion::Top10 { bottom: false, percent: false, count: 2 })])));
    let black = Color::from_hex("#000000").expect("a colour");
    let colour =
        vec![(0, FilterCriterion::Custom { a: ("beginsWith".into(), "N".into()), b: None, and: false }), (1, FilterCriterion::FillColor(black))];
    wb.sheets.push(std::sync::Arc::new(autofilter_sheet("Colour", colour)));
    let mut tab = Sheet::new("Tab");
    put_grid(&mut tab);
    let mut sales = table("Sales", RangeRef::new(at(0, 0), at(5, 2)), &["Region", "Units", "Price"]);
    sales.totals_row = true;
    sales.filter = vec![(1, FilterCriterion::Custom { a: (">=".into(), "2".into()), b: None, and: false })];
    tab.tables.push(sales);
    wb.sheets.push(std::sync::Arc::new(tab));
    wb
}

#[test]
fn autofilters_and_tables_are_written_and_read_back_the_same() {
    let wb = written_workbook();
    let bytes = write_ods(&wb).expect("written");
    super::assert_strict_xml("content.xml", &part(&bytes, "content.xml"));
    let (back, _) = read_ods(&bytes).expect("read");

    let lists = sheet_named(&back, "Lists").autofilter.clone().expect("the AutoFilter of Lists");
    assert_eq!(lists.criteria, vec![(0, values(&["North", "South"], true))]);

    let top = sheet_named(&back, "Top").autofilter.clone().expect("the AutoFilter of Top");
    assert_eq!(top.criteria, vec![(1, FilterCriterion::Top10 { bottom: false, percent: false, count: 2 })]);

    let colour = sheet_named(&back, "Colour").autofilter.clone().expect("the AutoFilter of Colour");
    let black = Color::from_hex("#000000").expect("a colour");
    assert_eq!(
        colour.criteria,
        vec![(0, FilterCriterion::Custom { a: ("beginsWith".into(), "N".into()), b: None, and: false }), (1, FilterCriterion::FillColor(black))]
    );

    let table = &sheet_named(&back, "Tab").tables[0];
    assert_eq!(table.name, "Sales");
    assert_eq!(table.range, RangeRef::new(at(0, 0), at(5, 2)));
    assert!(table.header_row && table.totals_row && table.filter_button);
    assert_eq!(table.filter, vec![(1, FilterCriterion::Custom { a: (">=".into(), "2".into()), b: None, and: false })]);
    let names: Vec<&str> = table.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Region", "Units", "Price"]);
}

#[test]
fn a_less_than_comparison_is_written_as_well_formed_xml() {
    // The operator is an attribute value: a bare "<" in it makes the part malformed for LibreOffice.
    let between = FilterCriterion::Custom { a: (">=".into(), "10".into()), b: Some(("<=".into(), "50".into())), and: true };
    let below = FilterCriterion::Custom { a: ("<".into(), "3".into()), b: None, and: false };
    let mut wb = Workbook::new();
    wb.sheets.clear();
    wb.sheets.push(std::sync::Arc::new(autofilter_sheet("Between", vec![(1, between.clone())])));
    wb.sheets.push(std::sync::Arc::new(autofilter_sheet("Below", vec![(1, below.clone())])));
    let bytes = write_ods(&wb).expect("written");
    let content = part(&bytes, "content.xml");
    super::assert_strict_xml("content.xml", &content);
    assert!(content.contains(r#"table:operator="&lt;=""#), "the operator is escaped: {content}");
    let (back, _) = read_ods(&bytes).expect("read");
    assert_eq!(sheet_named(&back, "Between").autofilter.clone().expect("the AutoFilter").criteria, vec![(1, between)]);
    assert_eq!(sheet_named(&back, "Below").autofilter.clone().expect("the AutoFilter").criteria, vec![(1, below)]);
}

#[test]
fn a_value_list_beside_another_column_loses_its_alternatives_and_says_so() {
    let values = FilterCriterion::Values {
        values: vec!["North".into(), "South".into()],
        blanks: false,
        identities: Vec::new(),
        dates: Vec::new(),
        calendar_type: None,
    };
    let beside = vec![(0, values), (1, FilterCriterion::Custom { a: (">=".into(), "3".into()), b: None, and: false })];
    let mut wb = Workbook::new();
    wb.sheets.clear();
    wb.sheets.push(std::sync::Arc::new(autofilter_sheet("Lists", beside)));
    let (bytes, warnings) = crate::write_ods_report(&wb, &|_, _| String::new()).expect("written");
    assert!(warnings.iter().any(|w| w.contains("filters with alternatives over several columns")), "{warnings:?}");
    let (back, _) = read_ods(&bytes).expect("read");
    let lists = sheet_named(&back, "Lists").autofilter.clone().expect("the AutoFilter");
    assert_eq!(lists.criteria, vec![(1, FilterCriterion::Custom { a: (">=".into(), "3".into()), b: None, and: false })], "the AND part is kept");
}

#[test]
fn a_filter_ods_cannot_say_is_left_out_and_reported() {
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let font = FilterCriterion::FontColor(Color::Rgb(0xff0000));
    let average = FilterCriterion::AboveAverage(true);
    let mut sheet = autofilter_sheet("Lists", vec![(0, font)]);
    sheet.autofilter =
        Some(gridcraft_model::AutoFilter { range: RangeRef::new(at(0, 0), at(5, 2)), criteria: vec![(0, average)], no_button: vec![] });
    wb.sheets.push(std::sync::Arc::new(sheet));
    let (bytes, warnings) = crate::write_ods_report(&wb, &|_, _| String::new()).expect("written");
    assert!(warnings.iter().any(|w| w.contains("average filters")), "{warnings:?}");
    let (back, _) = read_ods(&bytes).expect("read");
    assert!(sheet_named(&back, "Lists").autofilter.clone().expect("the AutoFilter").criteria.is_empty());
}

#[test]
fn rows_hidden_by_a_filter_are_written_as_filtered_and_the_others_as_collapsed() {
    // The filter covers rows 1 to 2 only: row 2 holds South, which the North-only filter hides.
    let mut sheet = autofilter_sheet(
        "Lists",
        vec![(
            0,
            FilterCriterion::Values { values: vec!["North".into()], blanks: false, identities: Vec::new(), dates: Vec::new(), calendar_type: None },
        )],
    );
    if let Some(af) = sheet.autofilter.as_mut() {
        af.range = RangeRef::new(at(0, 0), at(2, 2));
    }
    // Row 4 is outside the filter, so it can only have been hidden by hand.
    sheet.rows.insert(2, gridcraft_model::LineInfo { hidden: true, ..Default::default() });
    sheet.rows.insert(4, gridcraft_model::LineInfo { hidden: true, ..Default::default() });
    let mut wb = Workbook::new();
    wb.sheets.clear();
    wb.sheets.push(std::sync::Arc::new(sheet));
    let bytes = write_ods(&wb).expect("written");
    let content = part(&bytes, "content.xml");
    assert!(content.contains(r#"table:visibility="filter""#), "the filtered row is marked");
    assert!(content.contains(r#"table:visibility="collapse""#), "the row hidden by hand is marked");
    let (back, _) = read_ods(&bytes).expect("read");
    let lists = sheet_named(&back, "Lists");
    assert!(lists.is_row_filtered(2), "the filtered row reads back as filtered");
    assert!(!lists.is_row_filtered(4), "the row hidden by hand is not filtered");
    assert!(lists.is_row_hidden(4), "and it stays hidden");
}

/// OpenDocument shows the buttons of a filter or hides them all, and a saved copy hides them too.
#[test]
fn an_autofilter_keeps_its_buttons_hidden() {
    let ranges = r#"<table:database-ranges><table:database-range table:name="__Anonymous_Sheet_DB__0" table:target-range-address="Lists.A1:Lists.C6" table:display-filter-buttons="false"><table:filter><table:filter-and><table:filter-condition table:value="North" table:operator="=" table:field-number="0"/></table:filter-and></table:filter></table:database-range></table:database-ranges>"#;
    let (mut wb, warnings) = read(&lo_sheets(), ranges);
    let lists = sheet_named(&wb, "Lists").autofilter.clone().expect("the AutoFilter");
    assert_eq!(lists.criteria.len(), 1, "the criterion is kept");
    assert!((0..3).all(|col| !lists.has_button(col)), "{:?}", lists.no_button);
    assert!(!warnings.iter().any(|w| w.contains("button")), "{warnings:?}");
    let saved = |wb: &Workbook| {
        let (bytes, warnings) = crate::write_ods_report(wb, &|_, _| String::new()).expect("written");
        (read_ods(&bytes).expect("read").0, warnings)
    };
    let (back, warnings) = saved(&wb);
    assert_eq!(sheet_named(&back, "Lists").autofilter, Some(lists), "a saved copy hides them too");
    assert!(!warnings.iter().any(|w| w.contains("button")), "{warnings:?}");

    // One of them hidden has no place in the file, which is said.
    let sheet = wb.sheets.iter().position(|s| s.name == "Lists").expect("the sheet");
    let filter = wb.sheet_mut(sheet).and_then(|sheet| sheet.autofilter.as_mut()).expect("the AutoFilter");
    filter.no_button.truncate(1);
    let (back, warnings) = saved(&wb);
    let lists = sheet_named(&back, "Lists").autofilter.clone().expect("the AutoFilter");
    assert!((0..3).all(|col| lists.has_button(col)), "{:?}", lists.no_button);
    assert!(warnings.iter().any(|w| w.contains("without a button")), "{warnings:?}");
}

#[test]
fn a_million_set_items_and_groups_nested_deeply_are_bounded_and_left_out() {
    let items: String = (0..1_000_000).map(|i| format!(r#"<table:filter-set-item table:value="v{i}"/>"#)).collect();
    let million = format!(
        r#"<table:database-ranges><table:database-range table:name="__Anonymous_Sheet_DB__0" table:target-range-address="Lists.A1:Lists.C6" table:display-filter-buttons="true"><table:filter><table:filter-or><table:filter-condition table:value="v0" table:operator="=" table:field-number="0">{items}</table:filter-condition></table:filter-or></table:filter></table:database-range></table:database-ranges>"#
    );
    let (wb, warnings) = read(&lo_sheets(), &million);
    let lists = sheet_named(&wb, "Lists").autofilter.clone().expect("the AutoFilter");
    assert!(lists.criteria.is_empty(), "a million items are left out");
    assert!(warnings.iter().any(|w| w.contains("database ranges")));

    let depth = 60;
    let open: String = "<table:filter-and>".repeat(depth);
    let close: String = "</table:filter-and>".repeat(depth);
    let deep = format!(
        r#"<table:database-ranges><table:database-range table:name="__Anonymous_Sheet_DB__0" table:target-range-address="Lists.A1:Lists.C6" table:display-filter-buttons="true"><table:filter>{open}<table:filter-condition table:value="North" table:operator="=" table:field-number="0"/>{close}</table:filter></table:database-range></table:database-ranges>"#
    );
    let (wb, warnings) = read(&lo_sheets(), &deep);
    let lists = sheet_named(&wb, "Lists").autofilter.clone().expect("the AutoFilter");
    assert!(lists.criteria.is_empty(), "groups nested past one level are not read");
    assert!(!warnings.is_empty());
}

#[test]
fn a_range_that_could_be_no_table_is_left_out_and_counted() {
    let range = |name: &str, cells: &str| format!(r#"<table:database-range table:name="{name}" table:target-range-address="Tab.{cells}"/>"#);
    let ranges = |list: &[String]| format!("<table:database-ranges>{}</table:database-ranges>", list.concat());
    // one inside another, one that is all heading, and one with rows of data beside them
    let (wb, warnings) = read(&lo_sheets(), &ranges(&[range("Sales", "A1:Tab.B6"), range("Inner", "B2:Tab.C4"), range("Head", "C1:Tab.C1")]));
    let names: Vec<&str> = sheet_named(&wb, "Tab").tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Sales"]);
    assert!(warnings.iter().any(|w| w.starts_with("2 ")), "{warnings:?}");
}

#[test]
fn a_sheets_filter_over_a_table_is_the_filter_of_the_table() {
    let anonymous = |cells: &str| {
        format!(
            r#"<table:database-range table:name="__Anonymous_Sheet_DB__3" table:target-range-address="Tab.{cells}" table:display-filter-buttons="true"><table:filter><table:filter-and><table:filter-condition table:value="North" table:operator="=" table:field-number="0"/></table:filter-and></table:filter></table:database-range>"#
        )
    };
    let table = r#"<table:database-range table:name="Sales" table:target-range-address="Tab.A1:Tab.C6"/>"#;
    let (wb, warnings) = read(&lo_sheets(), &format!("<table:database-ranges>{}{table}</table:database-ranges>", anonymous("A1:Tab.C6")));
    let tab = sheet_named(&wb, "Tab");
    assert!(warnings.is_empty() && tab.autofilter.is_none(), "{warnings:?}");
    assert!(tab.tables[0].filter_button);
    assert_eq!(tab.tables[0].filter, vec![(0, values(&["North"], false))]);
    // one that crosses the table can be neither
    let (wb, warnings) = read(&lo_sheets(), &format!("<table:database-ranges>{}{table}</table:database-ranges>", anonymous("B1:Tab.D6")));
    let tab = sheet_named(&wb, "Tab");
    assert!(tab.autofilter.is_none() && tab.tables[0].filter.is_empty() && !warnings.is_empty());
}
