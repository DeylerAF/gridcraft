//! PivotTable slicers: the parts Excel writes for them, read back, and read from Excel-like parts.

use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;

use gridcraft_core::{CellRef, Value};
use gridcraft_model::*;

use super::make_zip;
use crate::{read_xlsx, write_xlsx};

// The ids Excel writes; the tests check the constants against them.
const EXT_PIVOT_CACHE: &str = "{725AE2AE-9491-48be-B2B4-4EB974FC3084}";
const EXT_WORKBOOK_PIVOT: &str = "{BBE1A952-AA13-448e-AADC-164F8A28A991}";
const EXT_SHEET_PIVOT: &str = "{A8765BA9-456A-4dab-B4F3-ACF838C121DE}";

fn field(name: &str) -> PivotField {
    PivotField { source_col: name.into(), ..PivotField::default() }
}

/// "Data" with Region, Kind and Sales, and the PivotTable "PT" on "Report": Region is its row
/// field and Sales is summed. `slicers` and `filters` go on the report.
fn book(slicers: Vec<Slicer>, filters: Vec<PivotFilter>) -> Workbook {
    let mut data = Sheet::new("Data");
    for (c, h) in ["Region", "Kind", "Sales"].iter().enumerate() {
        data.cells.set(CellRef::new(0, c as u32), Cell::value(Value::text(*h)));
    }
    let rows = [("East", "a", 100.0), ("West", "b", 50.0), ("East", "b", 30.0), ("North", "a", 20.0)];
    for (r, (region, kind, sales)) in rows.iter().enumerate() {
        let r = r as u32 + 1;
        data.cells.set(CellRef::new(r, 0), Cell::value(Value::text(*region)));
        data.cells.set(CellRef::new(r, 1), Cell::value(Value::text(*kind)));
        data.cells.set(CellRef::new(r, 2), Cell::value(Value::Number(*sales)));
    }
    let mut report = Sheet::new("Report");
    report.pivots = vec![PivotTable {
        id: 1,
        name: "PT".into(),
        source: "Data!$A$1:$C$5".into(),
        anchor: CellRef::new(2, 0),
        rows: vec![field("Region")],
        values: vec![PivotValue { source_col: "Sales".into(), func: PivotFunc::Sum, name: "Sum of Sales".into(), ..PivotValue::default() }],
        filters,
        ..PivotTable::default()
    }];
    report.slicers = slicers;
    let mut wb = Workbook::new();
    wb.sheets = vec![Arc::new(data), Arc::new(report)];
    wb
}

fn slicer(id: u32, pivot: Option<u32>, column: &str, selected: Option<Vec<String>>, col: u32) -> Slicer {
    Slicer {
        id,
        table: String::new(),
        pivot,
        column: column.into(),
        caption: column.into(),
        anchor: Anchor { cell: CellRef::new(1, col), dx: 4.0, dy: 4.0, width: 168.0, height: 200.0, ..Default::default() },
        selected,
        columns: 1,
    }
}

fn region_east() -> Vec<PivotFilter> {
    vec![PivotFilter { source_col: "Region".into(), selected: Some(vec!["East".into()]), slicer: true }]
}

fn only(v: &[&str]) -> Option<Vec<String>> {
    Some(v.iter().map(|s| s.to_string()).collect())
}

/// Every part of a package, by its name as written (`unzip` keeps the case of the names).
fn unzip(bytes: &[u8]) -> HashMap<String, Vec<u8>> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut m = HashMap::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let mut b = Vec::new();
        f.read_to_end(&mut b).unwrap();
        m.insert(f.name().unwrap().to_string(), b);
    }
    m
}

fn text(parts: &HashMap<String, Vec<u8>>, name: &str) -> String {
    let bytes = parts.get(name).unwrap_or_else(|| panic!("{name}: {:?}", parts.keys().collect::<Vec<_>>()));
    String::from_utf8_lossy(bytes).into_owned()
}

fn part_starting(parts: &HashMap<String, Vec<u8>>, start: &str) -> String {
    let start = start.to_lowercase();
    let name = parts.keys().find(|k| k.to_lowercase().starts_with(&start)).unwrap_or_else(|| panic!("no {start}: {:?}", parts.keys()));
    text(parts, name)
}

#[test]
fn pivot_slicer_is_written_as_excel_writes_it() {
    let wb = book(vec![slicer(2, Some(1), "Region", only(&["East"]), 4)], region_east());
    let parts = unzip(&write_xlsx(&wb).unwrap());

    let slicers = text(&parts, "xl/slicers/slicer1.xml");
    assert!(slicers.contains(r#"<slicer name="Region" cache="Slicer_Region" caption="Region" rowHeight="241300"/>"#), "{slicers}");

    // The cache names the PivotTable by its sheet's id (Report is the second sheet) and lists every
    // item of the field: one selected, and the items of East, West and North.
    let cache = text(&parts, "xl/slicerCaches/slicerCache1.xml");
    assert!(cache.contains(r#"name="Slicer_Region" sourceName="Region""#), "{cache}");
    assert!(cache.contains(r#"<pivotTables><pivotTable tabId="2" name="PT"/></pivotTables>"#), "{cache}");
    assert!(cache.contains(r#"<tabular pivotCacheId="1"><items count="3">"#), "{cache}");
    assert_eq!(cache.matches(" s=\"1\"").count(), 1, "{cache}");
    assert!(!cache.contains(" nd=\"1\""), "{cache}");

    // Each name is a defined name of Excel's: `#N/A`, and the workbook lists the cache.
    let workbook = text(&parts, "xl/workbook.xml");
    assert!(workbook.contains("<definedName name=\"Slicer_Region\">#N/A</definedName>"), "{workbook}");
    assert!(workbook.contains(EXT_WORKBOOK_PIVOT), "{workbook}");
    assert!(workbook.contains("<x14:slicerCaches><x14:slicerCache r:id="), "{workbook}");

    // The sheet lists its slicers in its own extension, and the frame is chosen by Excel 2010 (a14).
    let sheet = text(&parts, "xl/worksheets/sheet2.xml");
    assert!(sheet.contains(EXT_SHEET_PIVOT), "{sheet}");
    assert!(sheet.contains("<x14:slicerList"), "{sheet}");
    let drawing = text(&parts, "xl/drawings/drawing1.xml");
    assert!(drawing.contains(r#"Requires="a14""#), "{drawing}");
    assert!(drawing.contains(r#"<sle:slicer xmlns:sle="http://schemas.microsoft.com/office/drawing/2010/slicer" name="Region"/>"#), "{drawing}");

    // The pivot cache says which slicers use it, and the PivotTable hides the items not selected.
    let pivot_cache = part_starting(&parts, "xl/pivotcache/pivotcachedefinition");
    assert!(pivot_cache.contains(EXT_PIVOT_CACHE), "{pivot_cache}");
    assert!(pivot_cache.contains(r#"<x14:pivotCacheDefinition pivotCacheId="1"/>"#), "{pivot_cache}");
    let table = part_starting(&parts, "xl/pivottables/pivottable");
    assert!(table.contains(r#"h="1""#), "{table}");
}

#[test]
fn pivot_slicer_comes_back_with_its_pivot_and_selection() {
    let wb = book(vec![slicer(2, Some(1), "Region", only(&["East"]), 4)], region_east());
    let bytes = write_xlsx(&wb).unwrap();
    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert!(back.names.is_empty(), "{:?}", back.names);

    let report = &back.sheets[1];
    let pivot = report.pivots[0].id;
    let s = &report.slicers[0];
    assert_eq!((s.pivot, s.column.as_str(), s.caption.as_str()), (Some(pivot), "Region", "Region"));
    assert_eq!(s.selected, only(&["East"]));
    assert_eq!(report.pivots[0].filters, region_east());

    // What was read is written and read again the same way.
    let again = write_xlsx(&back).unwrap();
    let (back2, report2) = read_xlsx(&again).unwrap();
    assert!(report2.warnings.is_empty(), "{:?}", report2.warnings);
    assert_eq!(back2.sheets[1].slicers, back.sheets[1].slicers);
    assert_eq!(back2.sheets[1].pivots[0].filters, back.sheets[1].pivots[0].filters);
    assert!(back2.names.is_empty(), "{:?}", back2.names);
}

#[test]
fn slicer_on_a_field_in_no_area_hides_its_items_in_the_pivot_table() {
    // Kind is in no area of the PivotTable; the slicer keeps the item a only.
    let wb = book(
        vec![slicer(2, Some(1), "Kind", only(&["a"]), 4)],
        vec![PivotFilter { source_col: "Kind".into(), selected: only(&["a"]), slicer: true }],
    );
    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let table = part_starting(&parts, "xl/pivottables/pivottable");
    // The field fields are Region, Kind, Sales in that order; Kind is the second pivotField.
    let kind = table.split("<pivotField ").nth(2).unwrap_or_else(|| panic!("{table}"));
    assert!(kind.contains(r#"h="1""#), "{table}");
    assert!(!kind.contains("axis=\""), "{table}");
    // No page field: a slicer is not a report filter.
    assert!(!table.contains("<pageFields"), "{table}");

    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let r = &back.sheets[1];
    assert_eq!(r.slicers[0].selected, only(&["a"]));
    assert_eq!(r.pivots[0].filters, vec![PivotFilter { source_col: "Kind".into(), selected: only(&["a"]), slicer: true }]);
}

/// [`book`] with Units (5, 10, 8, 5) in place of Kind: numbers a slicer can select.
fn units_book(slicers: Vec<Slicer>, filters: Vec<PivotFilter>) -> Workbook {
    let mut wb = book(slicers, filters);
    let data = Arc::make_mut(&mut wb.sheets[0]);
    data.cells.set(CellRef::new(0, 1), Cell::value(Value::text("Units")));
    for (r, units) in [5.0, 10.0, 8.0, 5.0].into_iter().enumerate() {
        data.cells.set(CellRef::new(r as u32 + 1, 1), Cell::value(Value::Number(units)));
    }
    wb
}

#[test]
fn a_number_selected_under_a_number_format_is_written_as_the_item_it_names() {
    // The selection is what a number format shows for 5: `5.00`, `$5.00` or `500%` name the same item.
    for stored in ["5.00", "$5.00", "500%"] {
        let filter = PivotFilter { source_col: "Units".into(), selected: only(&[stored]), slicer: true };
        let wb = units_book(vec![slicer(2, Some(1), "Units", only(&[stored]), 4)], vec![filter]);
        let bytes = write_xlsx(&wb).unwrap();
        let parts = unzip(&bytes);

        // The cache marks the item 5 (the first one the source holds, index 0) as selected, and no other.
        let cache = text(&parts, "xl/slicerCaches/slicerCache1.xml");
        assert!(cache.contains(r#"<i x="0" s="1"/>"#) && cache.matches(" s=\"1\"").count() == 1, "{stored}: {cache}");

        // The PivotTable shows only 5: the items 10 and 8 of Units (the second field) are hidden.
        let table = part_starting(&parts, "xl/pivottables/pivottable");
        let units = table.split("<pivotField ").nth(2).unwrap_or_else(|| panic!("{table}"));
        assert!(units.contains(r#"<item x="1" h="1"/>"#) && units.contains(r#"<item x="2" h="1"/>"#), "{stored}: {table}");
        assert!(!units.contains(r#"<item x="0" h="1"/>"#), "{stored}: {table}");

        let (back, report) = read_xlsx(&bytes).unwrap();
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert_eq!(back.sheets[1].slicers[0].selected, only(&["5"]), "{stored}");
    }
}

#[test]
fn a_number_selection_under_a_format_decides_which_items_of_another_slicer_have_data() {
    // Units 5 is selected as `5.00`: the Regions with a record of 5 are East and North; West has none.
    let units = PivotFilter { source_col: "Units".into(), selected: only(&["5.00"]), slicer: true };
    let wb = units_book(vec![slicer(2, Some(1), "Region", None, 4), slicer(3, Some(1), "Units", only(&["5.00"]), 6)], vec![units]);
    let parts = unzip(&write_xlsx(&wb).unwrap());
    let region = parts
        .iter()
        .filter(|(name, _)| name.starts_with("xl/slicerCaches/"))
        .map(|(_, bytes)| String::from_utf8_lossy(bytes).into_owned())
        .find(|cache| cache.contains(r#"sourceName="Region""#))
        .unwrap_or_else(|| panic!("no cache for Region"));
    assert!(region.contains(r#"<i x="1" s="1" nd="1"/>"#), "{region}");
    assert!(region.contains(r#"<i x="0" s="1"/>"#) && region.contains(r#"<i x="2" s="1"/>"#), "{region}");
}

#[test]
fn a_number_report_filter_under_a_currency_format_names_its_item_in_the_file() {
    // A report filter on Units, selected as `$5.00`: the page field names the item 5, which the file holds at 0.
    let filter = PivotFilter { source_col: "Units".into(), selected: only(&["$5.00"]), slicer: false };
    let bytes = write_xlsx(&units_book(vec![], vec![filter])).unwrap();
    let table = part_starting(&unzip(&bytes), "xl/pivottables/pivottable");
    assert!(table.contains(r#"<pageField fld="1" item="0" hier="-1"/>"#), "{table}");
    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(back.sheets[1].pivots[0].filters, vec![PivotFilter { source_col: "Units".into(), selected: only(&["5"]), slicer: false }]);
}

#[test]
fn pivot_slicer_without_its_pivot_is_left_out() {
    let wb = book(vec![slicer(2, Some(9), "Region", only(&["East"]), 4)], region_east());
    let parts = unzip(&write_xlsx(&wb).unwrap());
    assert!(!parts.keys().any(|k| k.contains("slicer")), "{:?}", parts.keys().collect::<Vec<_>>());
    let sheet = text(&parts, "xl/worksheets/sheet2.xml");
    assert!(!sheet.contains(EXT_SHEET_PIVOT), "{sheet}");
}

/// The parts of a package written with a slicer, with the slicer cache replaced by `cache`.
fn with_cache(cache: &str) -> Vec<u8> {
    let wb = book(vec![slicer(2, Some(1), "Region", only(&["East"]), 4)], region_east());
    let mut parts = unzip(&write_xlsx(&wb).unwrap());
    parts.insert("xl/slicerCaches/slicerCache1.xml".into(), cache.as_bytes().to_vec());
    let pairs: Vec<(String, Vec<u8>)> = parts.into_iter().collect();
    let refs: Vec<(&str, &[u8])> = pairs.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    make_zip(&refs)
}

/// The pivot cache id the writer gave the slicer's cache.
fn pivot_cache_id(bytes: &[u8]) -> String {
    let parts = unzip(bytes);
    let cache = text(&parts, "xl/slicerCaches/slicerCache1.xml");
    cache.split("pivotCacheId=\"").nth(1).and_then(|s| s.split('"').next()).unwrap().to_string()
}

#[test]
fn slicer_cache_written_the_way_excel_writes_it_is_read() {
    let id = pivot_cache_id(&write_xlsx(&book(vec![slicer(2, Some(1), "Region", only(&["East"]), 4)], region_east())).unwrap());
    // Excel's own text: its namespaces on the root, mc:Ignorable, and the items it selects by index.
    let cache = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<slicerCacheDefinition xmlns="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="x" xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="Slicer_Region" sourceName="Region"><pivotTables><pivotTable tabId="2" name="PT"/></pivotTables><data><tabular pivotCacheId="{id}"><items count="3"><i x="0" s="1"/><i x="1"/><i x="2"/></items></tabular></data></slicerCacheDefinition>"#
    );
    let bytes = with_cache(&cache);
    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let s = &back.sheets[1].slicers[0];
    assert_eq!((s.pivot, s.column.as_str()), (Some(back.sheets[1].pivots[0].id), "Region"));
    assert_eq!(s.selected, only(&["East"]));
}

/// Excel numbers a cache for its slicers apart from the workbook's `cacheId`: the slicer names it by
/// the id in the cache's own extension.
#[test]
fn slicer_finds_its_cache_by_the_caches_own_id() {
    let bytes = write_xlsx(&book(vec![slicer(2, Some(1), "Region", only(&["East"]), 4)], region_east())).unwrap();
    let id = pivot_cache_id(&bytes);
    let mut parts = unzip(&bytes);
    let mut renamed = 0;
    for (name, data) in parts.iter_mut() {
        if name.starts_with("xl/slicerCaches/") || name.starts_with("xl/pivotCache/pivotCacheDefinition") {
            let xml = String::from_utf8(data.clone()).unwrap();
            let other = xml.replace(&format!("pivotCacheId=\"{id}\""), "pivotCacheId=\"1438274654\"");
            renamed += usize::from(other != xml);
            *data = other.into_bytes();
        }
    }
    assert_eq!(renamed, 2, "the slicer's cache and the pivot cache");
    let pairs: Vec<(String, Vec<u8>)> = parts.into_iter().collect();
    let refs: Vec<(&str, &[u8])> = pairs.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    let (back, report) = read_xlsx(&make_zip(&refs)).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let s = &back.sheets[1].slicers[0];
    assert_eq!((s.pivot, s.column.as_str()), (Some(back.sheets[1].pivots[0].id), "Region"));
    assert_eq!(s.selected, only(&["East"]));
}

#[test]
fn slicer_joined_to_two_pivot_tables_keeps_the_first_and_warns() {
    let id = pivot_cache_id(&write_xlsx(&book(vec![slicer(2, Some(1), "Region", only(&["East"]), 4)], region_east())).unwrap());
    let cache = format!(
        r#"<slicerCacheDefinition xmlns="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" name="Slicer_Region" sourceName="Region"><pivotTables><pivotTable tabId="2" name="PT"/><pivotTable tabId="2" name="Other"/></pivotTables><data><tabular pivotCacheId="{id}"><items count="3"><i x="0" s="1"/><i x="1"/><i x="2"/></items></tabular></data></slicerCacheDefinition>"#
    );
    let (back, report) = read_xlsx(&with_cache(&cache)).unwrap();
    assert!(report.warnings.iter().any(|w| w.contains("2 PivotTables")), "{:?}", report.warnings);
    assert_eq!(back.sheets[1].slicers.len(), 1);
    assert_eq!(back.sheets[1].slicers[0].pivot, Some(back.sheets[1].pivots[0].id));
}

#[test]
fn page_field_with_a_slicer_stays_a_page_field_across_saves() {
    // Kind is in no area and is a report filter; the slicer on it shows the filter's item a.
    let filter = vec![PivotFilter { source_col: "Kind".into(), selected: only(&["a"]), slicer: false }];
    let wb = book(vec![slicer(2, Some(1), "Kind", only(&["a"]), 4)], filter.clone());
    let first = write_xlsx(&wb).unwrap();
    assert!(part_starting(&unzip(&first), "xl/pivottables/pivottable").contains("<pageFields"));

    let (back, report) = read_xlsx(&first).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(back.sheets[1].pivots[0].filters, filter, "a report filter is not made a slicer's filter");
    assert_eq!(back.sheets[1].slicers[0].selected, only(&["a"]));

    // Saved again after the read, it is still a page field, and it reads back the same.
    let second = write_xlsx(&back).unwrap();
    let table = part_starting(&unzip(&second), "xl/pivottables/pivottable");
    assert!(table.contains("<pageFields"), "{table}");
    let (back2, report2) = read_xlsx(&second).unwrap();
    assert!(report2.warnings.is_empty(), "{:?}", report2.warnings);
    assert_eq!(back2.sheets[1].pivots[0].filters, filter);
    assert_eq!(back2.sheets[1].slicers[0].selected, only(&["a"]));
}
