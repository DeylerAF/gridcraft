//! The ODS writer and reader for filters, tables and the formulas that name them. The spellings
//! are the ones LibreOffice 26.8 writes and reads (probed with it on its own files).

use std::io::Read;

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::{Cell, Formula, Sheet, StyleId, Table, TableColumn, TotalsFn, Workbook};

use crate::{read_ods, write_ods};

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
    assert!(f.contains(&"of:=@[.A1:.A3]".to_string()), "@ keeps its operator: {f:?}");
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
