//! What the person reads and types in a region, for values that come from the file: rules, lists of values,
//! searches, charts and the paper of a new sheet.

use gridcraft_core::date::{DateSystem, serial_from_ymd};
use gridcraft_core::parse::parse_input_in;
use gridcraft_core::{CellRef, Region, Value, region};
use gridcraft_engine::Session;
use gridcraft_engine::cmd::data::{ListChoice, check_validation, check_validation_in, list_choices};
use gridcraft_engine::display::{typed_date_in, typed_text_in, typed_value_in};
use serde_json::{Value as Json, json};

const SYS: DateSystem = DateSystem::D1900;

fn region_of(tag: &str) -> &'static Region {
    region::find(tag).unwrap()
}

fn session(tag: &str, cells: &[(&str, &str)]) -> Session {
    let mut s = Session::new();
    s.new_workbook();
    for (cell, input) in cells {
        s.execute("cell.set", json!({"cell": cell, "input": input})).unwrap();
    }
    s.set_region(tag).unwrap();
    s
}

fn run(s: &mut Session, id: &str, p: Json) -> Json {
    s.execute(id, p).unwrap()
}

fn day(year: i64, month: i64, day: i64) -> f64 {
    serial_from_ymd(SYS, year, month, day).unwrap()
}

#[test]
fn a_text_of_the_file_is_shown_as_the_region_types_it() {
    let es = region_of("es-ES");
    for (file, typed) in [
        ("=MAX(B1,2.5)", "=MAX(B1;2,5)"),
        ("1.50", "1,50"),
        ("-0.5", "-0,5"),
        ("1.5E+20", "1,5E+20"),
        ("2026-12-25", "25/12/2026"),
        ("08:30:00", "8:30"),
        // nothing of these is a number or a day of the file
        ("007", "007"),
        ("1-2", "1-2"),
        ("12/25/2026", "12/25/2026"),
        ("1.2.3", "1.2.3"),
        ("Sales 1.5", "Sales 1.5"),
        ("a*", "a*"),
        ("inf", "inf"),
        ("", ""),
    ] {
        assert_eq!(typed_text_in(file, SYS, es), typed, "{file}");
    }
    let us = region_of("en-US");
    for text in ["=MAX(B1,2.5)", "1.50", "007", "1-2", "a*"] {
        assert_eq!(typed_text_in(text, SYS, us), text);
    }
    assert_eq!(typed_text_in("2026-12-25", SYS, us), "12/25/2026");
}

#[test]
fn what_is_typed_for_a_value_gives_that_value_in_every_region() {
    let values = [
        Value::Number(1.5),
        Value::Number(0.1 + 0.2),
        Value::Number(-1234567.891),
        Value::Number(1e21),
        Value::Number(4.9e-9),
        Value::Number(123456789012345680.0),
        Value::text("1,5"),
        Value::text("1.5"),
        Value::text("25/12/2026"),
        Value::text("=A1"),
        Value::text("'quoted"),
        Value::text("Sam"),
        Value::Bool(true),
    ];
    let days = [day(1900, 3, 1), day(1930, 1, 31), day(2026, 12, 25), day(2035, 6, 1), day(2099, 12, 31)];
    let moments = [0.25, 0.5 + 1.0 / 86400.0, day(2026, 12, 25) + 0.75, day(2026, 2, 3) + 1.0 / 86400.0];
    for region in region::all() {
        for value in &values {
            let typed = typed_value_in(value, SYS, region);
            let read = parse_input_in(&typed, SYS, region).value;
            assert_eq!(read, *value, "{}: typed as {typed}", region.tag);
        }
        for serial in days.into_iter().chain(moments) {
            let typed = typed_date_in(serial, SYS, region);
            match parse_input_in(&typed, SYS, region).value {
                Value::Number(read) => assert!((read - serial).abs() < 1e-9, "{}: {serial} typed as {typed} reads {read}", region.tag),
                other => panic!("{}: {serial} typed as {typed} reads {other:?}", region.tag),
            }
        }
    }
    assert_eq!(typed_date_in(day(2026, 12, 25), SYS, region_of("es-ES")), "25/12/2026");
    assert_eq!(typed_date_in(day(2026, 12, 25) + 0.75, SYS, region_of("es-ES")), "25/12/2026 18:00");
    assert_eq!(typed_date_in(0.5, SYS, region_of("en-US")), "12:00");
}

fn choices(s: &Session, at: &str) -> Vec<ListChoice> {
    let d = s.doc().unwrap();
    let at = CellRef::parse(at).unwrap();
    let rule = d.wb.sheet(0).unwrap().validations.iter().find(|v| v.ranges.iter().any(|r| r.contains(at))).unwrap();
    list_choices(&d.wb, 0, at, rule, s.region())
}

#[test]
fn a_list_of_values_shows_its_cells_and_takes_what_it_shows() {
    let mut s = session("en-US", &[("A1", "12/25/2026"), ("A2", "7.5%"), ("A3", "2.5"), ("A4", "'1,5"), ("A5", "Sam"), ("A6", "TRUE")]);
    run(&mut s, "data.validation", json!({"range": "C1", "type": "list", "formula1": "=$A$1:$A$8"}));
    run(&mut s, "data.validation", json!({"range": "C2", "type": "list", "formula1": "1.5,2026-12-25,Sam,1-2"}));
    run(&mut s, "data.validation", json!({"range": "C3", "type": "list", "formula1": "=$A$3:$A$3*{1,2}"}));
    let shown = |s: &Session, at: &str| choices(s, at).into_iter().map(|c| (c.shown, c.input)).collect::<Vec<_>>();
    let pairs = |texts: &[(&str, &str)]| texts.iter().map(|(a, b)| ((*a).to_string(), (*b).to_string())).collect::<Vec<_>>();
    let same = |texts: &[&str]| texts.iter().map(|a| ((*a).to_string(), (*a).to_string())).collect::<Vec<_>>();
    assert_eq!(shown(&s, "C1"), same(&["12/25/2026", "7.50%", "2.5", "1,5", "Sam", "TRUE"]));
    s.set_region("es-ES").unwrap();
    assert_eq!(
        shown(&s, "C1"),
        pairs(&[("25/12/2026", "25/12/2026"), ("7,50%", "7,50%"), ("2,5", "2,5"), ("1,5", "'1,5"), ("Sam", "Sam"), ("TRUE", "TRUE")])
    );
    assert_eq!(shown(&s, "C2"), same(&["1,5", "25/12/2026", "Sam", "1-2"]));
    assert_eq!(shown(&s, "C3"), same(&["2,5", "5"]));
    // each of them may be typed, and nothing else
    let d = s.doc().unwrap();
    let es = s.region();
    for at in ["C1", "C2", "C3"] {
        let cell = CellRef::parse(at).unwrap();
        for choice in choices(&s, at) {
            assert!(check_validation_in(&d.wb, 0, cell, &choice.input, es).is_none(), "{at}: {choice:?}");
        }
        assert!(check_validation_in(&d.wb, 0, cell, "26/12/2026", es).is_some(), "{at}");
        assert!(check_validation_in(&d.wb, 0, cell, "9,5", es).is_some(), "{at}");
    }
    // a day of the list is taken however it is typed
    assert!(check_validation(&d.wb, 0, CellRef::parse("C1").unwrap(), "12/25/2026").is_none());
    assert!(check_validation(&d.wb, 0, CellRef::parse("C1").unwrap(), "2026-12-25").is_none());
    assert!(check_validation(&d.wb, 0, CellRef::parse("C1").unwrap(), "12/26/2026").is_some());
}

#[test]
fn a_number_typed_in_the_region_is_held_against_its_rule() {
    let mut s = session("es-ES", &[]);
    run(
        &mut s,
        "data.validation",
        json!({"range": "A1", "type": "decimal", "operator": "between", "formula1": "1,5", "formula2": "2,5", "regional": true}),
    );
    let d = s.doc().unwrap();
    let at = CellRef::parse("A1").unwrap();
    assert!(check_validation_in(&d.wb, 0, at, "2,25", s.region()).is_none());
    assert!(check_validation_in(&d.wb, 0, at, "2,75", s.region()).is_some());
}

#[test]
fn a_search_finds_what_is_seen_and_what_is_typed() {
    let mut s = session("es-ES", &[("A1", "=MAX(B1,2.5)"), ("A2", "1234.5"), ("A3", "12/25/2026"), ("A4", "Sam")]);
    run(&mut s, "home.numberFormat", json!({"range": "A2", "code": "#,##0.00"}));
    let mut found = |what: &str| {
        s.execute("edit.find", json!({"what": what, "all": true, "regional": true})).map(|r| r["results"].as_array().map_or(0, Vec::len))
    };
    for what in ["B1;2,5", "1.234,50", "1234,5", "25/12/2026", "sam"] {
        assert_eq!(found(what).unwrap_or(0), 1, "{what}");
    }
    for what in ["B1,2.5", "1234.5", "12/25/2026"] {
        assert_eq!(found(what).unwrap_or(0), 0, "{what}");
    }
}

#[test]
fn a_new_sheet_is_on_the_paper_of_the_one_in_front() {
    let mut s = session("es-ES", &[("A1", "Name"), ("B1", "Sold"), ("A2", "Sam"), ("B2", "3")]);
    run(&mut s, "pageLayout.size", json!({"paper": "A4"}));
    run(&mut s, "home.insertSheet", json!({}));
    run(&mut s, "home.insertSheet", json!({"before": 0}));
    let d = s.doc().unwrap();
    let papers: Vec<_> = d.wb.sheets.iter().map(|sheet| sheet.print.paper.as_str()).collect();
    assert_eq!(papers, ["A4", "A4", "A4"]);
}

#[test]
fn a_chart_writes_its_numbers_as_the_cells_do() {
    let mut s =
        session("en-US", &[("A1", "Day"), ("B1", "'x"), ("A2", "'one"), ("B2", "0.25"), ("A3", "1.5"), ("B3", "0.75"), ("A4", "2.5"), ("B4", "1.3")]);
    run(&mut s, "insert.chart", json!({"range": "A1:B4", "type": "line"}));
    run(&mut s, "cell.set", json!({"cell": "B1", "input": "12/25/2026"}));
    s.set_region("es-ES").unwrap();
    let d = s.doc().unwrap();
    let chart = &d.wb.sheet(0).unwrap().charts[0];
    let data = gridcraft_chart::resolve(&d.wb, 0, chart);
    let labels = gridcraft_chart::ChartLabels::of(d.wb.region);
    let words = |prims: &[gridcraft_chart::Prim]| {
        let text = |p: &gridcraft_chart::Prim| if let gridcraft_chart::Prim::Text { text, .. } = p { Some(text.clone()) } else { None };
        prims.iter().filter_map(text).collect::<Vec<_>>()
    };
    let drawn = words(&gridcraft_chart::render_with_labels(chart, &data, 480.0, 300.0, &gridcraft_chart::ApproxMeasure, &labels));
    assert!(drawn.iter().any(|t| t.contains(',')) && !drawn.iter().any(|t| t.contains('.')), "{drawn:?}");
    assert!(drawn.iter().any(|t| t.contains("25/12/2026")), "the name of a series is what its cell shows: {drawn:?}");
}
