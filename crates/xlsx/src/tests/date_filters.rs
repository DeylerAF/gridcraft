//! Date and colour AutoFilters as Excel writes them: a `dateGroupItem` tree, a `dynamicFilter` with
//! its bounds, a `calendarType`, colour filters. Read, saved and read again, the criteria and the
//! `<autoFilter>` XML stay the same.

use gridcraft_core::RangeRef;
use gridcraft_model::*;

use crate::package::Package;
use crate::{read_xlsx, write_xlsx};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// A date tree that checks 15 March 2024 and the whole of 2023, and a dynamic filter for this
/// month, as Excel writes them.
const DATE_FILTER: &str = r#"<autoFilter ref="A1:B4"><filterColumn colId="0"><filters><dateGroupItem year="2024" month="3" day="15" dateTimeGrouping="day"/><dateGroupItem year="2023" dateTimeGrouping="year"/></filters></filterColumn><filterColumn colId="1"><dynamicFilter type="thisMonth" val="45292" maxVal="45322"/></filterColumn></autoFilter>"#;

fn year(year: u16) -> DateGroup {
    DateGroup { year, month: None, day: None, hour: None, minute: None, second: None }
}

fn day(year: u16, month: u8, day: u8) -> DateGroup {
    DateGroup { month: Some(month), day: Some(day), ..self::year(year) }
}

/// The `<autoFilter>` element of a saved part, as text.
fn auto_filter_xml(xml: &str) -> &str {
    let start = xml.find("<autoFilter").expect("an autoFilter element");
    let end = start + xml[start..].find("</autoFilter>").expect("a closed autoFilter element") + "</autoFilter>".len();
    &xml[start..end]
}

/// A one-sheet package with `sheet_body` after the (empty) sheet data, plus extra parts.
fn package(sheet_body: &str, extra_parts: &[(&str, &str)], wb_extra_rels: &str) -> Vec<u8> {
    super::minimal(&format!("<sheetData/>{sheet_body}"), extra_parts, wb_extra_rels, "")
}

fn sheet_criteria(bytes: &[u8]) -> Vec<(u32, FilterCriterion)> {
    let (wb, _) = read_xlsx(bytes).unwrap();
    wb.sheet(0).unwrap().autofilter.as_ref().unwrap().criteria.clone()
}

fn saved_sheet_xml(wb_bytes: &[u8]) -> String {
    let (wb, _) = read_xlsx(wb_bytes).unwrap();
    let saved = write_xlsx(&wb).unwrap();
    let part = Package::open(&saved).unwrap().read("xl/worksheets/sheet1.xml").unwrap().unwrap();
    String::from_utf8(part).unwrap()
}

#[test]
fn date_group_items_and_a_dynamic_period_read_and_save_as_excel_writes_them() {
    let bytes = package(DATE_FILTER, &[], "");
    let criteria = sheet_criteria(&bytes);
    assert_eq!(
        criteria,
        vec![
            (
                0,
                FilterCriterion::Values {
                    values: vec![],
                    blanks: false,
                    identities: vec![],
                    dates: vec![day(2024, 3, 15), year(2023)],
                    calendar_type: None,
                },
            ),
            (
                1,
                FilterCriterion::Dynamic {
                    kind: DynamicKind::ThisMonth,
                    val: Some(45292.0),
                    max_val: Some(45322.0),
                    val_iso: None,
                    max_val_iso: None,
                },
            ),
        ]
    );
    // Saved as read: the element is the same text, and reading the saved file gives the same criteria.
    let saved = saved_sheet_xml(&bytes);
    assert_eq!(auto_filter_xml(&saved), DATE_FILTER);
    let (wb, _) = read_xlsx(&bytes).unwrap();
    assert_eq!(sheet_criteria(&write_xlsx(&wb).unwrap()), criteria);
}

#[test]
fn calendar_type_and_the_iso_texts_of_the_bounds_survive_a_save() {
    let xml = r#"<autoFilter ref="A1:B3"><filterColumn colId="0"><filters calendarType="gregorianUs"><dateGroupItem year="2024" month="1" dateTimeGrouping="month"/></filters></filterColumn><filterColumn colId="1"><dynamicFilter type="today" val="45292" valIso="2024-01-01T00:00:00" maxVal="45292" maxValIso="2024-01-01T00:00:00"/></filterColumn></autoFilter>"#;
    let bytes = package(xml, &[], "");
    let criteria = sheet_criteria(&bytes);
    assert!(matches!(
        &criteria[0].1,
        FilterCriterion::Values { dates, calendar_type: Some(cal), .. } if cal == "gregorianUs" && dates.len() == 1
    ));
    assert!(matches!(
        &criteria[1].1,
        FilterCriterion::Dynamic { kind: DynamicKind::Today, val_iso: Some(v), .. } if v == "2024-01-01T00:00:00"
    ));
    assert_eq!(auto_filter_xml(&saved_sheet_xml(&bytes)), xml);
}

#[test]
fn a_table_keeps_its_date_tree_and_dynamic_filter_the_same_way() {
    let table = format!(
        r#"<table xmlns="{MAIN}" id="1" name="T" displayName="T" ref="A1:B4" totalsRowShown="0">{DATE_FILTER}<tableColumns count="2"><tableColumn id="1" name="Date"/><tableColumn id="2" name="Qty"/></tableColumns></table>"#
    );
    let rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/table" Target="../tables/table1.xml"/></Relationships>"#
    );
    let bytes = package(
        r#"<tableParts count="1"><tablePart r:id="rId1"/></tableParts>"#,
        &[("xl/worksheets/_rels/sheet1.xml.rels", &rels), ("xl/tables/table1.xml", &table)],
        "",
    );
    let (wb, _) = read_xlsx(&bytes).unwrap();
    let t = &wb.sheet(0).unwrap().tables[0];
    assert_eq!(t.filter.len(), 2);
    assert!(matches!(&t.filter[1].1, FilterCriterion::Dynamic { kind: DynamicKind::ThisMonth, .. }));
    let saved = write_xlsx(&wb).unwrap();
    let part = Package::open(&saved).unwrap().read("xl/tables/table1.xml").unwrap().unwrap();
    assert_eq!(auto_filter_xml(std::str::from_utf8(&part).unwrap()), DATE_FILTER);
}

#[test]
fn every_dynamic_kind_round_trips_under_its_schema_name() {
    let mut kinds: Vec<DynamicKind> = [
        "today",
        "yesterday",
        "tomorrow",
        "thisWeek",
        "lastWeek",
        "nextWeek",
        "thisMonth",
        "lastMonth",
        "nextMonth",
        "thisQuarter",
        "lastQuarter",
        "nextQuarter",
        "thisYear",
        "lastYear",
        "nextYear",
        "yearToDate",
    ]
    .iter()
    .map(|n| DynamicKind::from_schema(n).unwrap())
    .collect();
    kinds.extend((1..=4).map(DynamicKind::Quarter));
    kinds.extend((1..=12).map(DynamicKind::Month));
    assert_eq!(kinds.len(), 32);
    for kind in kinds {
        let name = kind.schema_name();
        assert_eq!(DynamicKind::from_schema(&name), Some(kind), "{name}");
        let xml = format!(r#"<autoFilter ref="A1:A2"><filterColumn colId="0"><dynamicFilter type="{name}"/></filterColumn></autoFilter>"#);
        let criteria = sheet_criteria(&package(&xml, &[], ""));
        assert_eq!(criteria, vec![(0, FilterCriterion::Dynamic { kind, val: None, max_val: None, val_iso: None, max_val_iso: None })], "{name}");
    }
    for unknown in ["Q5", "M0", "M13", "Q", "null", "count", "percent", "thisDecade"] {
        assert_eq!(DynamicKind::from_schema(unknown), None, "{unknown}");
    }
}

#[test]
fn a_date_group_item_out_of_its_range_is_skipped_and_one_without_a_year_is_too() {
    let xml = r#"<autoFilter ref="A1:A2"><filterColumn colId="0"><filters><dateGroupItem year="2024" month="13" dateTimeGrouping="month"/><dateGroupItem month="3" dateTimeGrouping="month"/><dateGroupItem year="2024" month="2" day="29" dateTimeGrouping="day"/></filters></filterColumn></autoFilter>"#;
    let criteria = sheet_criteria(&package(xml, &[], ""));
    assert_eq!(
        criteria,
        vec![(0, FilterCriterion::Values { values: vec![], blanks: false, identities: vec![], dates: vec![day(2024, 2, 29)], calendar_type: None })]
    );
}

#[test]
fn colour_filters_keep_their_colours_through_a_save() {
    let criteria = vec![
        (0, FilterCriterion::FillColor(Color::Rgb(0xFF0000))),
        (1, FilterCriterion::FillColor(Color::Auto)),
        (2, FilterCriterion::FontColor(Color::Auto)),
        (3, FilterCriterion::FontColor(Color::Theme(4, 0))),
    ];
    let mut wb = Workbook::new();
    wb.sheet_mut(0).unwrap().autofilter =
        Some(AutoFilter { range: RangeRef::parse("A1:D3").unwrap(), criteria: criteria.clone(), no_button: vec![] });
    let saved = write_xlsx(&wb).unwrap();
    assert_eq!(sheet_criteria(&saved), criteria);
}

#[test]
fn a_date_filter_is_not_reported_as_unsupported() {
    let (_, report) = read_xlsx(&package(DATE_FILTER, &[], "")).unwrap();
    assert!(!report.warnings.iter().any(|w| w.contains("date filters")), "{:?}", report.warnings);
}
