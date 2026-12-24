//! The ODS writer and reader for PivotTables: a definition written and read back is the same, the
//! page filters and hidden items keep their output rows, and a hostile file leaves tables out with
//! a warning rather than failing or growing without bound.

use std::io::Read;
use std::sync::Arc;

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::{
    Cell, PivotCalcField, PivotField, PivotFilter, PivotFunc, PivotLayout, PivotShowAs, PivotSort, PivotTable, PivotValue, Sheet, StyleId, Workbook,
};

use super::make_zip;
use crate::{read_ods, write_ods};

fn at(a1: &str) -> CellRef {
    CellRef::parse(a1).unwrap()
}

fn text_cell(sheet: &mut Sheet, a1: &str, text: &str) {
    sheet.cells.set(at(a1), Cell { value: Value::text(text), formula: None, style: StyleId::DEFAULT, py: None, rich: None });
}

fn number_cell(sheet: &mut Sheet, a1: &str, n: f64) {
    sheet.cells.set(at(a1), Cell { value: Value::Number(n), formula: None, style: StyleId::DEFAULT, py: None, rich: None });
}

/// "Data" with Region, Product and Sales in A1:C7 (six records), and an empty "Report".
fn sales() -> Workbook {
    let mut data = Sheet::new("Data");
    for (a1, t) in [("A1", "Region"), ("B1", "Product"), ("C1", "Sales")] {
        text_cell(&mut data, a1, t);
    }
    let records = [("East", "A", 10.0), ("West", "A", 20.0), ("East", "B", 30.0), ("North", "B", 40.0), ("West", "B", 50.0), ("East", "A", 60.0)];
    for (i, (region, product, sales)) in records.iter().enumerate() {
        let row = i + 2;
        text_cell(&mut data, &format!("A{row}"), region);
        text_cell(&mut data, &format!("B{row}"), product);
        number_cell(&mut data, &format!("C{row}"), *sales);
    }
    let mut wb = Workbook::new();
    wb.sheets = vec![Arc::new(data), Arc::new(Sheet::new("Report"))];
    wb
}

/// A PivotTable on "Data" whose output starts at `anchor` on "Report" (sheet 1).
fn pivot(name: &str, anchor: &str) -> PivotTable {
    PivotTable { id: 1, name: name.into(), source: "Data!A1:C7".into(), anchor: at(anchor), ..PivotTable::default() }
}

fn field(name: &str) -> PivotField {
    PivotField { source_col: name.into(), ..PivotField::default() }
}

fn value(source: &str, func: PivotFunc, name: &str) -> PivotValue {
    PivotValue { source_col: source.into(), func, name: name.into(), ..PivotValue::default() }
}

/// Puts the PivotTable on the report sheet of `wb`.
fn add(wb: &mut Workbook, pt: PivotTable) {
    Arc::make_mut(&mut wb.sheets[1]).pivots.push(pt);
}

/// The PivotTables the reader finds on the report sheet, and its warnings.
fn read_back(wb: &Workbook) -> (Vec<PivotTable>, Vec<String>) {
    let bytes = write_ods(wb).unwrap();
    let (back, report) = read_ods(&bytes).unwrap();
    let pivots = back.sheets.get(1).map(|s| s.pivots.clone()).unwrap_or_default();
    (pivots, report.warnings)
}

/// The text of the package's `content.xml`.
fn content_of(bytes: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    zip.by_name("content.xml").unwrap().read_to_string(&mut text).unwrap();
    text
}

/// The package with the part `content.xml` rewritten by `edit`.
fn with_content(bytes: &[u8], edit: impl Fn(&str) -> String) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).unwrap();
        let name = file.name().unwrap().to_string();
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        if name == "content.xml" {
            data = edit(&String::from_utf8(data).unwrap()).into_bytes();
        }
        parts.push((name, data));
    }
    let refs: Vec<(&str, &[u8])> = parts.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    make_zip(&refs)
}

#[test]
fn a_definition_survives_a_round_trip() {
    let mut wb = sales();
    let mut pt = pivot("Sales by Region", "A4");
    pt.rows = vec![PivotField { sort: PivotSort::Desc, collapsed_items: vec!["North".into()], ..field("Region") }];
    pt.columns = vec![field("Product")];
    pt.values = vec![
        PivotValue { show_as: PivotShowAs::PercentOfGrandTotal, ..value("Sales", PivotFunc::Sum, "Share of Sales") },
        value("Sales", PivotFunc::Average, "Average of Sales"),
    ];
    pt.layout = PivotLayout::Outline;
    pt.last_range = Some(RangeRef::new(at("A4"), at("C9")));
    add(&mut wb, pt);
    super::assert_strict_xml("content.xml", &content_of(&write_ods(&wb).unwrap()));
    let (pivots, warnings) = read_back(&wb);
    assert_eq!(pivots.len(), 1, "{warnings:?}");
    let back = &pivots[0];
    assert_eq!(back.name, "Sales by Region");
    assert_eq!(back.source, "Data!A1:C7");
    assert_eq!(back.anchor, at("A4"));
    assert_eq!(back.rows[0].source_col, "Region");
    assert_eq!(back.rows[0].sort, PivotSort::Desc);
    assert_eq!(back.rows[0].collapsed_items, vec!["North".to_string()]);
    assert_eq!(back.columns[0].source_col, "Product");
    assert_eq!(back.values.len(), 2);
    assert_eq!(back.values[0].name, "Share of Sales");
    assert_eq!(back.values[0].show_as, PivotShowAs::PercentOfGrandTotal);
    assert_eq!(back.values[1].func, PivotFunc::Average);
    assert_eq!(back.layout, PivotLayout::Outline);
    assert!(back.subtotals_top);
    assert!(back.grand_totals_rows && back.grand_totals_cols);
    assert!(back.enable_show_details);
    assert!(!warnings.iter().any(|w| w.contains("PivotTable")), "{warnings:?}");
}

#[test]
fn page_filters_and_hidden_items_keep_the_output_rows() {
    let mut wb = sales();
    let mut pt = pivot("Filtered", "A6");
    pt.rows = vec![field("Region")];
    pt.values = vec![value("Sales", PivotFunc::Sum, "Total")];
    // Product is not on an axis, so it is a report filter; Region's hidden item is a filter on it.
    pt.filters = vec![
        PivotFilter { source_col: "Product".into(), selected: Some(vec!["A".into()]), slicer: false },
        PivotFilter { source_col: "Region".into(), selected: Some(vec!["East".into(), "West".into()]), slicer: false },
    ];
    add(&mut wb, pt);
    let (pivots, warnings) = read_back(&wb);
    assert_eq!(pivots.len(), 1, "{warnings:?}");
    let back = &pivots[0];
    // One report filter row, then the blank row: the body is two rows below the first filter row.
    assert_eq!(back.anchor, at("A6"));
    assert!(back.filters.contains(&PivotFilter { source_col: "Product".into(), selected: Some(vec!["A".into()]), slicer: false }));
    assert!(back.filters.contains(&PivotFilter { source_col: "Region".into(), selected: Some(vec!["East".into(), "West".into()]), slicer: false }));
}

#[test]
fn a_value_layout_on_rows_keeps_its_place() {
    let mut wb = sales();
    let mut pt = pivot("Two values", "A4");
    pt.rows = vec![field("Region")];
    pt.values = vec![value("Sales", PivotFunc::Sum, "Total"), value("Sales", PivotFunc::Count, "Count")];
    pt.values_on_rows = true;
    pt.values_position = Some(0);
    add(&mut wb, pt);
    let (pivots, _) = read_back(&wb);
    assert_eq!(pivots.len(), 1);
    assert!(pivots[0].values_on_rows);
    assert_eq!(pivots[0].values_position, Some(0));
}

#[test]
fn a_missing_source_sheet_leaves_the_table_out_with_a_warning() {
    let mut wb = sales();
    add(&mut wb, PivotTable { rows: vec![field("Region")], values: vec![value("Sales", PivotFunc::Sum, "Total")], ..pivot("Lost", "A4") });
    let bytes = write_ods(&wb).unwrap();
    let broken = with_content(&bytes, |c| c.replace("Data.A1:Data.C7", "Gone.A1:Gone.C7"));
    let (back, report) = read_ods(&broken).unwrap();
    assert!(back.sheets[1].pivots.is_empty());
    assert!(report.warnings.iter().any(|w| w.contains("PivotTables")), "{:?}", report.warnings);
}

#[test]
fn a_field_the_source_lacks_is_read_as_named() {
    // The reader keeps the name; the engine's refresh is what reports that the source has no such field.
    let mut wb = sales();
    let mut pt = pivot("Unknown", "A4");
    pt.rows = vec![field("Nope")];
    pt.values = vec![value("Sales", PivotFunc::Sum, "Total")];
    add(&mut wb, pt);
    let (pivots, _) = read_back(&wb);
    assert_eq!(pivots.len(), 1);
    assert_eq!(pivots[0].rows[0].source_col, "Nope");
}

#[test]
fn two_tables_over_the_same_cells_keep_the_first() {
    let mut wb = sales();
    for name in ["First", "Second"] {
        let mut pt = pivot(name, "A4");
        pt.rows = vec![field("Region")];
        pt.values = vec![value("Sales", PivotFunc::Sum, "Total")];
        pt.last_range = Some(RangeRef::new(at("A4"), at("B8")));
        add(&mut wb, pt);
    }
    let (pivots, warnings) = read_back(&wb);
    assert_eq!(pivots.len(), 1);
    assert_eq!(pivots[0].name, "First");
    assert!(warnings.iter().any(|w| w.contains("PivotTables")), "{warnings:?}");
}

#[test]
fn a_million_row_source_is_read_as_its_range_only() {
    let mut wb = sales();
    let mut pt = pivot("Big", "A4");
    pt.source = "Data!A1:C1000001".into();
    pt.rows = vec![field("Region")];
    pt.values = vec![value("Sales", PivotFunc::Sum, "Total")];
    add(&mut wb, pt);
    let (pivots, warnings) = read_back(&wb);
    assert_eq!(pivots.len(), 1, "{warnings:?}");
    assert_eq!(pivots[0].source, "Data!A1:C1000001");
}

#[test]
fn a_calculated_field_is_named_as_lost() {
    let mut wb = sales();
    let mut pt = pivot("Calc", "A4");
    pt.rows = vec![field("Region")];
    pt.values = vec![value("Sales", PivotFunc::Sum, "Total")];
    pt.calculated_fields = vec![PivotCalcField { name: "Double".into(), formula: "=Sales*2".into() }];
    add(&mut wb, pt);
    // The writer's warnings name what the file cannot hold; the reader has nothing to say of it.
    let (_, warnings) = crate::write_ods_report(&wb, &|_, _| String::new()).unwrap();
    assert!(warnings.iter().any(|w| w.contains("calculated fields")), "{warnings:?}");
}

#[test]
fn every_member_of_a_field_is_read_past_the_sixteen_thousandth() {
    // 20,000 distinct ids; the filter hides only the first, and the last one is collapsed. Both
    // items sit past the sixteen-thousandth member, and both must read back as they were.
    let ids: Vec<String> = (1..=20_000).map(|i| format!("ID{i:05}")).collect();
    let mut data = Sheet::new("Data");
    text_cell(&mut data, "A1", "Id");
    text_cell(&mut data, "B1", "Sales");
    for (i, id) in ids.iter().enumerate() {
        text_cell(&mut data, &format!("A{}", i + 2), id);
        number_cell(&mut data, &format!("B{}", i + 2), i as f64);
    }
    let mut wb = Workbook::new();
    wb.sheets = vec![Arc::new(data), Arc::new(Sheet::new("Report"))];
    let mut pt = PivotTable { id: 1, name: "Ids".into(), source: "Data!A1:B20001".into(), anchor: at("A4"), ..PivotTable::default() };
    pt.rows = vec![PivotField { collapsed_items: vec!["ID20000".into()], ..field("Id") }];
    pt.values = vec![value("Sales", PivotFunc::Sum, "Total")];
    pt.filters = vec![PivotFilter { source_col: "Id".into(), selected: Some(ids[1..].to_vec()), slicer: false }];
    add(&mut wb, pt);
    let (pivots, warnings) = read_back(&wb);
    assert_eq!(pivots.len(), 1, "{warnings:?}");
    let back = &pivots[0];
    assert_eq!(back.rows[0].collapsed_items, vec!["ID20000".to_string()], "the collapsed item past the cap stays collapsed");
    let filter = back.filters.iter().find(|f| f.source_col == "Id").expect("the hidden item of Id is a filter");
    let selected = filter.selected.as_ref().expect("a selection");
    assert_eq!(selected.len(), 19_999, "every shown item is read");
    assert!(selected.contains(&"ID20000".to_string()), "the item past the cap is shown");
    assert!(!selected.contains(&"ID00001".to_string()), "the hidden item stays hidden");
}

#[test]
fn a_sort_by_a_value_the_table_lacks_is_named_as_not_read() {
    let mut wb = sales();
    let mut pt = pivot("Sorted", "A4");
    pt.rows = vec![PivotField { sort: PivotSort::Desc, sort_by: Some("Total".into()), ..field("Region") }];
    pt.values = vec![value("Sales", PivotFunc::Sum, "Total")];
    add(&mut wb, pt);
    let bytes = write_ods(&wb).unwrap();
    let (intact, _) = read_ods(&bytes).unwrap();
    assert_eq!(intact.sheets[1].pivots[0].rows[0].sort_by.as_deref(), Some("Total"), "the sort by the value reads back");
    let edited = with_content(&bytes, |c| {
        assert!(c.contains(r#"table:data-field="Total""#), "the sort names the value");
        c.replace(r#"table:data-field="Total""#, r#"table:data-field="Gone""#)
    });
    let (back, report) = read_ods(&edited).unwrap();
    assert_eq!(back.sheets[1].pivots[0].rows[0].sort_by, None);
    assert!(report.warnings.iter().any(|w| w.contains("PivotTables")), "{:?}", report.warnings);
}

#[test]
fn a_sort_by_data_that_names_no_value_is_named_as_not_read() {
    let mut wb = sales();
    let mut pt = pivot("Sorted", "A4");
    pt.rows = vec![PivotField { sort: PivotSort::Desc, sort_by: Some("Total".into()), ..field("Region") }];
    pt.values = vec![value("Sales", PivotFunc::Sum, "Total")];
    add(&mut wb, pt);
    let bytes = write_ods(&wb).unwrap();
    // The mode stays "data" but the attribute that names the value is gone: the sort cannot say by
    // what it sorts, so it must not pass as a sort by labels without a warning.
    let edited = with_content(&bytes, |c| {
        assert!(c.contains(r#" table:data-field="Total""#), "the sort names the value");
        c.replace(r#" table:data-field="Total""#, "")
    });
    let (back, report) = read_ods(&edited).unwrap();
    let row = &back.sheets[1].pivots[0].rows[0];
    assert_eq!(row.sort, PivotSort::Desc, "the direction is kept");
    assert_eq!(row.sort_by, None);
    assert!(report.warnings.iter().any(|w| w.contains("PivotTables")), "{:?}", report.warnings);
}

#[test]
fn a_sort_by_an_empty_name_does_not_match_a_value_without_a_caption() {
    let mut wb = sales();
    let mut pt = pivot("Sorted", "A4");
    pt.rows = vec![PivotField { sort: PivotSort::Desc, sort_by: Some("Total".into()), ..field("Region") }];
    pt.values = vec![value("Sales", PivotFunc::Sum, "Total")];
    add(&mut wb, pt);
    let bytes = write_ods(&wb).unwrap();
    // The value loses its caption and the sort names it by "". A value without a caption has an
    // empty caption in the reader's list, so the empty name must not find it.
    let edited = with_content(&bytes, |c| {
        assert!(c.contains(r#"tableooo:display-name="Total" table:orientation="data""#), "the value has a caption");
        assert!(c.contains(r#" table:data-field="Total""#), "the sort names the value");
        c.replace(r#"tableooo:display-name="Total" table:orientation="data""#, r#"tableooo:display-name="" table:orientation="data""#)
            .replace(r#" table:data-field="Total""#, r#" table:data-field="""#)
    });
    let (back, report) = read_ods(&edited).unwrap();
    assert_eq!(back.sheets[1].pivots[0].rows[0].sort_by, None, "the empty name sorts by no value");
    assert!(report.warnings.iter().any(|w| w.contains("PivotTables")), "{:?}", report.warnings);
}

#[test]
fn a_value_without_a_name_is_written_with_the_one_a_report_gives_it() {
    let mut wb = sales();
    let mut pt = pivot("Sorted", "A4");
    pt.rows = vec![PivotField { sort: PivotSort::Desc, sort_by: Some(String::new()), ..field("Region") }];
    pt.values = vec![value("Sales", PivotFunc::Sum, "")];
    add(&mut wb, pt);
    let (back, warnings) = read_back(&wb);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!((back[0].values[0].name.as_str(), back[0].rows[0].sort_by.as_deref()), ("Sum of Sales", Some("Sum of Sales")));
}

#[test]
fn a_value_libreoffice_named_goes_back_without_a_name() {
    let mut wb = sales();
    let mut pt = pivot("Sorted", "A4");
    pt.last_range = Some(RangeRef::parse("A4:B8").unwrap());
    pt.rows = vec![PivotField { sort: PivotSort::Desc, sort_by: Some("Sum of Sales".into()), ..field("Region") }];
    pt.values = vec![value("Sales", PivotFunc::Sum, "Sum of Sales")];
    add(&mut wb, pt);
    // A report of ours, or of Excel, says «Sum of Sales», and so does the file.
    text_cell(Arc::make_mut(&mut wb.sheets[1]), "B4", "Sum of Sales");
    let named = content_of(&write_ods(&wb).unwrap());
    assert!(named.contains(r#"tableooo:display-name="Sum of Sales""#) && named.contains(r#"table:data-field="Sum of Sales""#), "{named}");
    // The one of LibreOffice says «Sum - Sales», which is what it calls a value without a name.
    text_cell(Arc::make_mut(&mut wb.sheets[1]), "B4", "Sum - Sales");
    let bytes = write_ods(&wb).unwrap();
    let unnamed = content_of(&bytes);
    assert!(!unnamed.contains("tableooo:display-name") && unnamed.contains(r#"table:data-field="Sum - Sales""#), "{unnamed}");
    let (back, _) = read_ods(&bytes).unwrap();
    let pt = &back.sheets[1].pivots[0];
    assert_eq!((pt.values[0].name.as_str(), pt.rows[0].sort_by.as_deref()), ("Sum of Sales", Some("Sum of Sales")));
}

#[test]
fn two_values_of_one_column_keep_their_own_names() {
    let mut wb = sales();
    let mut pt = pivot("Sorted", "A4");
    pt.last_range = Some(RangeRef::parse("A4:C8").unwrap());
    pt.rows = vec![PivotField { sort: PivotSort::Desc, sort_by: Some("Average of Sales".into()), ..field("Region") }];
    pt.values = vec![value("Sales", PivotFunc::Sum, "Sum of Sales"), value("Sales", PivotFunc::Average, "Average of Sales")];
    add(&mut wb, pt);
    // (in the language of the person who made it)
    text_cell(Arc::make_mut(&mut wb.sheets[1]), "B4", "Summe - Sales");
    text_cell(Arc::make_mut(&mut wb.sheets[1]), "C4", "Mittelwert - Sales");
    let written = content_of(&write_ods(&wb).unwrap());
    assert!(!written.contains("tableooo:display-name") && written.contains(r#"table:data-field="Mittelwert - Sales""#), "{written}");
    // A report that names only one of them does not say which one that is.
    text_cell(Arc::make_mut(&mut wb.sheets[1]), "C4", "");
    let written = content_of(&write_ods(&wb).unwrap());
    assert!(
        written.contains(r#"tableooo:display-name="Average of Sales""#) && written.contains(r#"table:data-field="Average of Sales""#),
        "{written}"
    );
}
