//! Typing in a region: text entered as the person writes it (`regional: true`), the text the grid
//! shows for editing, and the regional clipboard and CSV. Every region the tests use is one the
//! person can set; the file keeps en-US for everything else.

use gridcraft_core::date::{DateSystem, serial_from_ymd};
use gridcraft_core::{CellRef, Region, Value, region};
use gridcraft_engine::Session;
use gridcraft_engine::io::{CsvRead, base64_encode, csv_regional_bytes, open_bytes_csv};
use gridcraft_model::features::CfRule;
use serde_json::json;

/// The regions a person types numbers in: point and comma decimal marks, a space group, and the
/// Americas' Spanish.
const REGIONS: [&str; 7] = ["en-US", "es-ES", "es-MX", "es-CR", "de-DE", "fr-FR", "pt-BR"];

fn session(tag: &str) -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.set_region(tag).unwrap();
    s
}

fn value(s: &Session, a: &str) -> Value {
    let d = s.doc().unwrap();
    d.wb.active().unwrap().value(CellRef::parse(a).unwrap())
}

fn number(s: &Session, a: &str) -> f64 {
    match value(s, a) {
        Value::Number(n) => n,
        other => panic!("{a} should hold a number, found {other:?}"),
    }
}

fn formula_text(s: &Session, a: &str) -> Option<String> {
    let d = s.doc().unwrap();
    let sh = d.wb.active().unwrap();
    sh.cell(CellRef::parse(a).unwrap()).and_then(|c| c.formula.as_ref()).map(|f| f.text.to_string())
}

fn region_of(tag: &str) -> &'static Region {
    region::find(tag).unwrap()
}

#[test]
fn typed_numbers_and_dates_are_read_in_the_region_when_asked() {
    let mut s = session("es-ES");
    s.execute("cell.set", json!({"cell": "A1", "input": "1,5", "regional": true})).unwrap();
    assert_eq!(number(&s, "A1"), 1.5);
    s.execute("cell.set", json!({"cell": "A2", "input": "1.234,5", "regional": true})).unwrap();
    assert_eq!(number(&s, "A2"), 1234.5);
    s.execute("cell.set", json!({"cell": "A3", "input": "-1.234,5", "regional": true})).unwrap();
    assert_eq!(number(&s, "A3"), -1234.5);

    // Without the flag the same text is read en-US: a point is the decimal mark.
    s.execute("cell.set", json!({"cell": "B1", "input": "1,5"})).unwrap();
    assert_ne!(value(&s, "B1"), Value::Number(1.5));
    s.execute("cell.set", json!({"cell": "B2", "input": "1.5"})).unwrap();
    assert_eq!(number(&s, "B2"), 1.5);

    let mut mx = session("es-MX");
    mx.execute("cell.set", json!({"cell": "A1", "input": "1,234.5", "regional": true})).unwrap();
    assert_eq!(number(&mx, "A1"), 1234.5);

    let mut cr = session("es-CR");
    cr.execute("cell.set", json!({"cell": "A1", "input": "1\u{a0}234,5", "regional": true})).unwrap();
    assert_eq!(number(&cr, "A1"), 1234.5);

    let serial = serial_from_ymd(DateSystem::D1900, 2026, 9, 25).unwrap();
    let mut de = session("de-DE");
    de.execute("cell.set", json!({"cell": "A1", "input": "25.09.2026", "regional": true})).unwrap();
    assert_eq!(number(&de, "A1"), serial);
    let mut fr = session("fr-FR");
    fr.execute("cell.set", json!({"cell": "A1", "input": "25/09/2026", "regional": true})).unwrap();
    assert_eq!(number(&fr, "A1"), serial);

    let mut pt = session("pt-BR");
    pt.execute("cell.set", json!({"cell": "A1", "input": "1.234,5", "regional": true})).unwrap();
    assert_eq!(number(&pt, "A1"), 1234.5);
}

#[test]
fn typed_formulas_are_read_in_the_region_syntax() {
    // Function names stay English in every region; the separators and the decimal mark are the region's.
    let cases = [("es-ES", "=SUM(1,5;A1)"), ("de-DE", "=SUM(1,5;A1)"), ("fr-FR", "=SUM(1,5;A1)"), ("en-US", "=SUM(1.5,A1)")];
    for (tag, input) in cases {
        let mut s = session(tag);
        s.execute("cell.set", json!({"cell": "A1", "input": "2"})).unwrap();
        s.execute("cell.set", json!({"cell": "B1", "input": input, "regional": true})).unwrap();
        assert_eq!(number(&s, "B1"), 3.5, "{tag}: {input}");
        let text = formula_text(&s, "B1").unwrap();
        assert_eq!(text, "SUM(1.5,A1)", "{tag}: the formula is stored in the file's en-US syntax");
    }
}

#[test]
fn a_formula_that_does_not_read_in_the_region_is_refused() {
    let mut s = session("es-ES");
    // A point is no decimal mark here (`1.500` is 1500), so the formula is refused, not guessed.
    assert!(s.execute("cell.set", json!({"cell": "A1", "input": "=1.5+2", "regional": true})).is_err());
}

#[test]
fn range_set_values_and_fill_read_regional_text() {
    let mut s = session("es-ES");
    s.execute("range.setValues", json!({"range": "A1", "values": [["1,5", "2,25"]], "regional": true})).unwrap();
    assert_eq!(number(&s, "A1"), 1.5);
    assert_eq!(number(&s, "B1"), 2.25);

    s.execute("range.fill", json!({"range": "C1:C3", "input": "1,5", "regional": true})).unwrap();
    for a in ["C1", "C2", "C3"] {
        assert_eq!(number(&s, a), 1.5, "{a}");
    }

    s.execute("range.setValues", json!({"range": "D1", "values": [["1,5"]]})).unwrap();
    assert_ne!(value(&s, "D1"), Value::Number(1.5), "without the flag the text is read en-US");
}

#[test]
fn replace_finds_and_writes_what_the_region_shows() {
    let mut s = session("es-ES");
    s.execute("cell.set", json!({"cell": "A1", "input": "1,5", "regional": true})).unwrap();
    s.execute("cell.set", json!({"cell": "A2", "input": "3"})).unwrap();
    s.execute("edit.replace", json!({"what": "1,5", "with": "2,5", "regional": true, "within": "sheet"})).unwrap();
    assert_eq!(number(&s, "A1"), 2.5);
    assert_eq!(number(&s, "A2"), 3.0);
}

#[test]
fn validation_and_conditional_formats_read_their_values_in_the_region() {
    let mut s = session("es-ES");
    s.execute("data.validation", json!({"range": "A1:A3", "type": "decimal", "operator": "greater", "formula1": "1,5", "regional": true})).unwrap();
    s.execute("data.validation", json!({"range": "B1:B3", "type": "custom", "formula1": "=B1>0,5", "regional": true})).unwrap();
    {
        let d = s.doc().unwrap();
        let sh = d.wb.active().unwrap();
        let dv = &sh.validations[0];
        assert_eq!(dv.f1, "1.5");
        assert_eq!(sh.validations[1].f1, "B1>0.5");
    }

    s.execute(
        "home.conditionalFormat",
        json!({"range": "A1:A3", "rule": {"type": "cellIs", "operator": "greater", "value": "1,5", "preset": "lightRedFill", "regional": true}}),
    )
    .unwrap();
    s.execute(
        "home.conditionalFormat",
        json!({"range": "B1:B3", "rule": {"type": "expression", "formula": "=B1>0,5", "preset": "lightRedFill", "regional": true}}),
    )
    .unwrap();
    let d = s.doc().unwrap();
    let sh = d.wb.active().unwrap();
    let rules: Vec<&CfRule> = sh.cond_formats.iter().map(|c| &c.rule).collect();
    assert!(rules.iter().any(|r| matches!(r, CfRule::CellIs { a, .. } if a == "1.5")), "the cell-is value is stored as 1.5: {rules:?}");
    assert!(
        rules.iter().any(|r| matches!(r, CfRule::Expression { formula, .. } if formula == "B1>0.5")),
        "the expression is stored in en-US: {rules:?}"
    );
}

#[test]
fn filter_custom_values_are_compared_as_the_region_reads_them() {
    let mut s = session("es-ES");
    s.execute("range.setValues", json!({"range": "A1", "values": [["n"], [1], [2], [3]]})).unwrap();
    s.execute("selection.set", json!({"range": "A1:A4"})).unwrap();
    s.execute("data.filter", json!({})).unwrap();
    s.execute("data.filterBy", json!({"column": 0, "custom": {"op": ">", "value": "1,5"}, "regional": true})).unwrap();
    let d = s.doc().unwrap();
    let sh = d.wb.active().unwrap();
    let hidden: Vec<u32> = (1..4u32).filter(|r| sh.rows.get(r).is_some_and(|i| i.hidden)).collect();
    assert_eq!(hidden, vec![1], "only the 1 is not greater than 1,5");
}

#[test]
fn committing_the_edit_text_gives_the_same_cell_in_every_region() {
    let samples = [
        ("number", "1.5"),
        ("negative", "-1234.5678"),
        ("long decimal", "0.333333333333333"),
        // The editor shows 15 significant digits, so the claim holds up to that many.
        ("fifteen digits", "123456789.012345"),
        ("fifteen digits, negative", "-99999999999999.9"),
        ("fifteen digits, small", "0.000123456789012"),
        ("big", "1234567.891"),
        ("small", "0.000123"),
        ("percent", "7%"),
        ("percent over 100", "150%"),
        ("date", "2026-09-25"),
        ("time", "14:30"),
        ("boolean", "TRUE"),
        ("number-like text", "'007"),
        ("decimal-like text", "'1,5"),
        ("formula", "=1.5*2"),
    ];
    for tag in REGIONS {
        for (kind, input) in samples {
            let mut s = session(tag);
            s.execute("cell.set", json!({"cell": "A1", "input": input})).unwrap();
            let before = snapshot(&s, "A1");
            let text = {
                let d = s.doc().unwrap();
                let sh = d.wb.active().unwrap();
                gridcraft_engine::display::edit_text_in(&d.wb, sh, CellRef::parse("A1").unwrap(), region_of(tag))
            };
            s.execute("cell.set", json!({"cell": "A1", "input": text, "regional": true})).unwrap();
            assert_eq!(snapshot(&s, "A1"), before, "{tag} {kind}: committed {text:?}");
        }
    }
}

/// A cell's value, formula text and number format code, for comparing before and after a commit.
fn snapshot(s: &Session, a: &str) -> (Value, Option<String>, String) {
    let d = s.doc().unwrap();
    let sh = d.wb.active().unwrap();
    let c = CellRef::parse(a).unwrap();
    let code = d.wb.styles.get(sh.style_id(c)).num_fmt.as_str().to_string();
    (sh.value(c), formula_text(s, a), code)
}

#[test]
fn a_mixed_region_takes_each_part_from_its_own_region() {
    let mixed: &'static Region = Box::leak(Box::new(Region::mixed(region_of("es-ES"), region_of("en-US"), region_of("en-US"))));
    let mut s = Session::new();
    s.new_workbook();
    s.set_region_override(mixed);
    s.execute("cell.set", json!({"cell": "A1", "input": "1,5", "regional": true})).unwrap();
    assert_eq!(number(&s, "A1"), 1.5, "the numbers follow the first region");
    s.execute("cell.set", json!({"cell": "A2", "input": "09/25/2026", "regional": true})).unwrap();
    assert_eq!(number(&s, "A2"), serial_from_ymd(DateSystem::D1900, 2026, 9, 25).unwrap(), "the dates follow the second");
}

#[test]
fn copy_text_in_the_region_and_paste_takes_its_own_copy_back() {
    let mut s = session("es-ES");
    s.execute("range.setValues", json!({"range": "A1", "values": [[2.5]]})).unwrap();
    s.execute("cell.set", json!({"cell": "A2", "input": "=A1*3"})).unwrap();
    let copied = s.execute("edit.copy", json!({"range": "A2", "regional": true})).unwrap();
    // The copy's text ends with a line break, as the default copy does.
    let text = copied["text"].as_str().unwrap().trim_end().to_string();
    assert_eq!(text, "7,5", "the text reads in the region");
    s.execute("edit.paste", json!({"at": "A5", "text": text})).unwrap();
    assert!(formula_text(&s, "A5").is_some(), "the internal copy is pasted, not its text");
}

#[test]
fn the_default_copy_text_stays_en_us() {
    let mut s = session("es-ES");
    s.execute("range.setValues", json!({"range": "A1", "values": [[2.5]]})).unwrap();
    let copied = s.execute("edit.copy", json!({"range": "A1"})).unwrap();
    assert_eq!(copied["text"].as_str().map(str::trim_end), Some("2.5"));
}

#[test]
fn csv_written_in_the_region_reads_back_with_its_numbers() {
    let mut s = session("es-ES");
    s.execute("range.setValues", json!({"range": "A1", "values": [["a", "b"], [1.5, 2.25]]})).unwrap();
    let d = s.doc().unwrap();
    let bytes = csv_regional_bytes(&d.wb, false, region_of("es-ES")).unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(text.contains("1,5;2,25"), "{text:?}");

    let (wb, _) = open_bytes_csv("regional.csv", &bytes, None, CsvRead { region: Some(region_of("es-ES")), ..CsvRead::default() }).unwrap();
    let sh = wb.active().unwrap();
    assert_eq!(sh.value(CellRef::parse("A2").unwrap()), Value::Number(1.5));
    assert_eq!(sh.value(CellRef::parse("B2").unwrap()), Value::Number(2.25));

    let (en, _) = open_bytes_csv("regional.csv", &bytes, None, CsvRead::default()).unwrap();
    assert_ne!(en.active().unwrap().value(CellRef::parse("A2").unwrap()), Value::Number(1.5), "the default reads en-US");
}

#[test]
fn a_regional_file_opens_with_its_numbers_through_file_open() {
    let bytes = b"a;b\n1,5;2,25\n".to_vec();
    let mut s = session("es-ES");
    s.execute("file.open", json!({"name": "regional.csv", "base64": base64_encode(&bytes), "csvRegional": true})).unwrap();
    assert_eq!(number(&s, "A2"), 1.5);
    assert_eq!(number(&s, "B2"), 2.25);
}

#[test]
fn the_currency_preset_follows_the_chosen_region() {
    let mut s = session("es-ES");
    s.execute("home.numberFormat", json!({"range": "A1", "format": "Currency"})).unwrap();
    assert_eq!(snapshot(&s, "A1").2, region_of("es-ES").currency_format);

    let mut plain = Session::new();
    plain.new_workbook();
    plain.execute("home.numberFormat", json!({"range": "A1", "format": "Currency"})).unwrap();
    assert_eq!(snapshot(&plain, "A1").2, "\"$\"#,##0.00", "no region chosen: the built-in $ format");
}

#[test]
fn the_accounting_preset_uses_the_chosen_regions_money_sign() {
    let mut s = session("es-ES");
    s.execute("home.accounting", json!({"range": "A1"})).unwrap();
    assert!(snapshot(&s, "A1").2.contains('€'), "{}", snapshot(&s, "A1").2);

    let mut plain = Session::new();
    plain.new_workbook();
    plain.execute("home.accounting", json!({"range": "A1"})).unwrap();
    assert!(snapshot(&plain, "A1").2.contains('$'), "{}", snapshot(&plain, "A1").2);
}

#[test]
fn a_json_number_is_a_number_in_every_region() {
    // A JSON number is already the en-US text the file keeps: the regional reader would take `1.5`
    // for a date in Spanish and German, so it is never read regionally.
    let numbers = [("A1", 1.5), ("A2", 1234.5), ("A3", -0.1), ("A4", 2.25), ("A5", 100.0)];
    for tag in ["es-ES", "de-DE", "es-MX"] {
        let mut s = session(tag);
        for (a, n) in numbers {
            s.execute("cell.set", json!({"cell": a, "input": n, "regional": true})).unwrap();
            assert_eq!(value(&s, a), Value::Number(n), "{tag} cell.set {a}");
        }
        for (a, n) in numbers {
            let cell = a.replace('A', "B");
            s.execute("range.setValues", json!({"range": cell, "values": [[n]], "regional": true})).unwrap();
            assert_eq!(value(&s, &cell), Value::Number(n), "{tag} range.setValues {cell}");
        }
    }
}

#[test]
fn a_json_number_filter_value_is_compared_as_a_number() {
    let mut s = session("es-ES");
    s.execute("range.setValues", json!({"range": "A1", "values": [["n"], [1], [2], [3]]})).unwrap();
    s.execute("selection.set", json!({"range": "A1:A4"})).unwrap();
    s.execute("data.filter", json!({})).unwrap();
    s.execute("data.filterBy", json!({"column": 0, "custom": {"op": ">", "value": 1.5}, "regional": true})).unwrap();
    let d = s.doc().unwrap();
    let sh = d.wb.active().unwrap();
    let hidden: Vec<u32> = (1..4u32).filter(|r| sh.rows.get(r).is_some_and(|i| i.hidden)).collect();
    assert_eq!(hidden, vec![1], "only the 1 is not greater than 1.5");
}

#[test]
fn a_regional_list_item_with_a_comma_is_refused_rather_than_split() {
    let mut s = session("es-ES");
    // In es-ES the items are split at `;`, so the comma is text. The file keeps a list's items
    // apart with commas, so this item can't be stored as one item: it is refused.
    let refused = s.execute("data.validation", json!({"range": "A1:A3", "type": "list", "formula1": "Sí, claro;No;Tal vez", "regional": true}));
    assert!(refused.is_err(), "an item with a comma is refused: {refused:?}");

    s.execute("data.validation", json!({"range": "A1:A3", "type": "list", "formula1": "Sí;No;Tal vez", "regional": true})).unwrap();
    assert_eq!(s.execute("data.validate", json!({"cell": "A1", "input": "Sí"})).unwrap()["ok"], json!(true));
    assert_eq!(s.execute("data.validate", json!({"cell": "A1", "input": "Tal vez"})).unwrap()["ok"], json!(true));
    assert_eq!(s.execute("data.validate", json!({"cell": "A1", "input": "Sí, claro"})).unwrap()["ok"], json!(false));
}

#[test]
fn a_regional_list_of_numbers_keeps_each_number_whole() {
    let mut s = session("es-ES");
    // A comma between digits is a decimal mark in this region, so each item is one number.
    s.execute("data.validation", json!({"range": "A1:A3", "type": "list", "formula1": "1,5;2,25", "regional": true})).unwrap();
    assert_eq!(s.execute("data.validate", json!({"cell": "A1", "input": "1.5"})).unwrap()["ok"], json!(true));
    assert_eq!(s.execute("data.validate", json!({"cell": "A1", "input": "2.25"})).unwrap()["ok"], json!(true));
    assert_eq!(s.execute("data.validate", json!({"cell": "A1", "input": "2"})).unwrap()["ok"], json!(false));
}

#[test]
fn a_regional_whole_number_bound_given_as_a_formula_reads_in_the_region() {
    let mut s = session("es-ES");
    s.execute("cell.set", json!({"cell": "B1", "input": 1})).unwrap();
    s.execute("cell.set", json!({"cell": "B2", "input": 10})).unwrap();
    s.execute(
        "data.validation",
        json!({"range": "A1:A3", "type": "whole", "operator": "between", "formula1": "=ROUND(B1;2)", "formula2": "=ROUND(B2;2)", "regional": true}),
    )
    .unwrap();
    {
        let d = s.doc().unwrap();
        let dv = &d.wb.active().unwrap().validations[0];
        assert_eq!(dv.f1, "ROUND(B1,2)", "the bound is stored in the file's en-US syntax");
        assert_eq!(dv.f2.as_deref(), Some("ROUND(B2,2)"));
    }
    assert_eq!(s.execute("data.validate", json!({"cell": "A1", "input": "5"})).unwrap()["ok"], json!(true));
    assert_eq!(s.execute("data.validate", json!({"cell": "A1", "input": "11"})).unwrap()["ok"], json!(false));
}

#[test]
fn a_regional_csv_reopens_each_date_as_the_same_day() {
    let mut s = session("es-ES");
    // 5 April and 3 February 2026 as es-ES writes them: day first, so every date in the column is
    // ambiguous to a reader that doesn't know the region.
    s.execute("cell.set", json!({"cell": "A1", "input": "05/04/2026", "regional": true})).unwrap();
    s.execute("cell.set", json!({"cell": "A2", "input": "03/02/2026", "regional": true})).unwrap();
    // A column with a day-first date only (25 September) keeps reading day first, as it always did.
    s.execute("cell.set", json!({"cell": "B1", "input": "05/04/2026", "regional": true})).unwrap();
    s.execute("cell.set", json!({"cell": "B2", "input": "25/09/2026", "regional": true})).unwrap();
    let bytes = {
        let d = s.doc().unwrap();
        csv_regional_bytes(&d.wb, false, region_of("es-ES")).unwrap()
    };
    let (wb, _) = open_bytes_csv("regional.csv", &bytes, None, CsvRead { region: Some(region_of("es-ES")), ..CsvRead::default() }).unwrap();
    let sh = wb.active().unwrap();
    assert_eq!(sh.value(CellRef::parse("A1").unwrap()), Value::Number(serial_from_ymd(DateSystem::D1900, 2026, 4, 5).unwrap()), "5 April, not 4 May");
    assert_eq!(sh.value(CellRef::parse("A2").unwrap()), Value::Number(serial_from_ymd(DateSystem::D1900, 2026, 2, 3).unwrap()), "3 February");
    assert_eq!(sh.value(CellRef::parse("B1").unwrap()), Value::Number(serial_from_ymd(DateSystem::D1900, 2026, 4, 5).unwrap()));
    assert_eq!(sh.value(CellRef::parse("B2").unwrap()), Value::Number(serial_from_ymd(DateSystem::D1900, 2026, 9, 25).unwrap()));

    // The default reader is en-US, so the same text reads month first, as the file has always been read.
    let (en, _) = open_bytes_csv("regional.csv", &bytes, None, CsvRead::default()).unwrap();
    assert_eq!(en.active().unwrap().value(CellRef::parse("A1").unwrap()), Value::Number(serial_from_ymd(DateSystem::D1900, 2026, 5, 4).unwrap()));
}

#[test]
fn the_currency_preset_keeps_the_default_currency_when_a_region_is_chosen() {
    // The region's money format is the Currency preset only while the default currency is USD, as
    // with no region: a changed default currency gives the same format either way.
    let mut regional = session("es-ES");
    regional.execute("options.defaultAccounting", json!({"currency": "GBP"})).unwrap();
    regional.execute("home.numberFormat", json!({"range": "A1", "format": "Currency"})).unwrap();

    let mut plain = Session::new();
    plain.new_workbook();
    plain.execute("options.defaultAccounting", json!({"currency": "GBP"})).unwrap();
    plain.execute("home.numberFormat", json!({"range": "A1", "format": "Currency"})).unwrap();

    assert_ne!(snapshot(&regional, "A1").2, region_of("es-ES").currency_format, "the euro format doesn't apply");
    assert_eq!(snapshot(&regional, "A1").2, snapshot(&plain, "A1").2);
}

#[test]
fn a_comma_after_a_reference_is_an_argument_separator_not_a_decimal_mark() {
    let mut s = session("es-ES");
    // A decimal comma needs a number before it: after a reference `A1,5` is not 1.5 beside A1. It is
    // refused, as en-US refuses it, rather than stored as the name `A1.5`.
    let refused = s.execute("cell.set", json!({"cell": "B1", "input": "=A1,5", "regional": true}));
    assert!(refused.is_err(), "=A1,5 is refused: {refused:?}");
    // The en-US argument separator still reads where it cannot be a decimal mark.
    s.execute("cell.set", json!({"cell": "B2", "input": "=SUM(A1,5)", "regional": true})).unwrap();
    assert_eq!(formula_text(&s, "B2").as_deref(), Some("SUM(A1,5)"));
}

#[test]
fn a_huge_number_under_a_percent_format_keeps_its_value_on_commit() {
    // 1e307 as a percentage is 1e309, past the largest number, so the editor shows it in scientific
    // notation: that reads back as the same number, and a committed scientific number is not taken
    // as a percentage (a bare number of 1 or more would be).
    let samples = [1e307, -1e307, 1.7976931348623157e308, 1.7976931348623157e306, 2.5e306];
    for tag in REGIONS {
        for n in samples {
            let mut s = session(tag);
            s.execute("cell.set", json!({"cell": "A1", "input": n})).unwrap();
            s.execute("home.numberFormat", json!({"range": "A1", "code": "0%"})).unwrap();
            let before = snapshot(&s, "A1");
            let text = {
                let d = s.doc().unwrap();
                let sh = d.wb.active().unwrap();
                gridcraft_engine::display::edit_text_in(&d.wb, sh, CellRef::parse("A1").unwrap(), region_of(tag))
            };
            s.execute("cell.set", json!({"cell": "A1", "input": text, "regional": true})).unwrap();
            assert_eq!(snapshot(&s, "A1"), before, "{tag} {n:e}: committed {text:?}");
        }
    }
}

#[test]
fn an_explicit_usd_default_currency_is_kept_when_a_region_is_chosen() {
    // The region's money format applies only until a currency is chosen. USD chosen on purpose is
    // the same as USD by default in the saved value, so the choice itself must keep it.
    let mut regional = session("es-ES");
    regional.execute("options.defaultAccounting", json!({"currency": "USD"})).unwrap();
    regional.execute("home.numberFormat", json!({"range": "A1", "format": "Currency"})).unwrap();
    regional.execute("home.accounting", json!({"range": "A2"})).unwrap();

    let mut plain = session("en-US");
    plain.execute("options.defaultAccounting", json!({"currency": "USD"})).unwrap();
    plain.execute("home.numberFormat", json!({"range": "A1", "format": "Currency"})).unwrap();
    plain.execute("home.accounting", json!({"range": "A2"})).unwrap();

    assert_ne!(snapshot(&regional, "A1").2, region_of("es-ES").currency_format, "the euro format doesn't apply");
    assert_eq!(snapshot(&regional, "A1").2, snapshot(&plain, "A1").2, "Currency keeps the chosen USD");
    assert_eq!(snapshot(&regional, "A2").2, snapshot(&plain, "A2").2, "Accounting keeps the chosen USD");
}

/// The value of the first cell-is rule on the active sheet, as the file keeps it.
fn cell_is_value(s: &Session) -> Option<String> {
    let d = s.doc().unwrap();
    let sh = d.wb.active().unwrap();
    sh.cond_formats.iter().find_map(|c| match &c.rule {
        CfRule::CellIs { a, .. } => Some(a.clone()),
        _ => None,
    })
}

#[test]
fn a_conditional_format_bound_given_as_a_formula_reads_in_the_region() {
    let mut regional = session("es-ES");
    regional
        .execute(
            "home.conditionalFormat",
            json!({"range": "A1:A3", "rule": {"type": "cellIs", "operator": "greater", "value": "=ROUND(C1;2)", "preset": "lightRedFill", "regional": true}}),
        )
        .unwrap();
    let mut en = session("en-US");
    en.execute(
        "home.conditionalFormat",
        json!({"range": "A1:A3", "rule": {"type": "cellIs", "operator": "greater", "value": "=ROUND(C1,2)", "preset": "lightRedFill"}}),
    )
    .unwrap();
    assert_eq!(cell_is_value(&regional).as_deref(), Some("ROUND(C1,2)"), "the bound is stored in the file's en-US syntax");
    assert_eq!(cell_is_value(&regional), cell_is_value(&en));
}

#[test]
fn a_regional_list_of_dates_is_stored_as_the_days_it_reads() {
    let mut s = session("es-ES");
    // In es-ES these are 5 and 6 April 2026, day first. The list is stored as dates the file reads
    // the same way in every region, not as the serial numbers they become.
    s.execute("data.validation", json!({"range": "A1:A3", "type": "list", "formula1": "5/4/2026;6/4/2026", "regional": true})).unwrap();
    // The file keeps the same list as en-US keeps the same days typed as ISO dates.
    let mut en = session("en-US");
    en.execute("data.validation", json!({"range": "A1:A3", "type": "list", "formula1": "2026-04-05,2026-04-06"})).unwrap();
    let stored = |s: &Session| {
        let d = s.doc().unwrap();
        d.wb.active().unwrap().validations[0].f1.clone()
    };
    assert_eq!(stored(&s), stored(&en));
    assert!(stored(&s).contains("2026-04-05,2026-04-06"), "{}", stored(&s));
}

/// Text copied in another program is read as it would be typed: in the session's region when the host says so.
#[test]
fn text_of_another_program_is_pasted_in_the_region() {
    let pasted = |regional: bool| {
        let mut s = Session::new();
        s.execute("file.new", json!({})).unwrap();
        s.execute("app.region", json!({"region": "es-ES"})).unwrap();
        s.execute("edit.paste", json!({"at": "A1", "text": "1.234,5\t31/05/2026\tuno\n0,25\t1/6/2026\t=SUMA", "regional": regional})).unwrap();
        let wb = s.doc().unwrap().wb.clone();
        ["A1", "A2", "B1", "B2", "C1"].map(|cell| wb.sheets[0].value(CellRef::parse(cell).unwrap()))
    };
    let [a1, a2, b1, b2, c1] = pasted(true);
    assert_eq!((a1, a2, c1), (Value::Number(1234.5), Value::Number(0.25), Value::text("uno")));
    assert_eq!(b2.to_number().unwrap() - b1.to_number().unwrap(), 1.0, "the first of June follows the last of May");
    let [a1, ..] = pasted(false);
    assert_ne!(a1, Value::Number(1234.5));
}
