//! A text file (CSV, TSV) read as it is written, and written back the same way.

use gridcraft_core::{CellRef, Value, region};
use gridcraft_engine::io::{CsvRead, base64_encode, open_bytes_csv, save_bytes};
use gridcraft_engine::{Session, display};
use gridcraft_model::Workbook;
use serde_json::json;

fn open(name: &str, text: &str, own: &str) -> Workbook {
    let as_written = region::find(own);
    assert!(as_written.is_some(), "{own}");
    open_bytes_csv(name, text.as_bytes(), None, CsvRead { as_written, ..CsvRead::default() }).unwrap().0
}

fn value(wb: &Workbook, cell: &str) -> Value {
    wb.sheets[0].value(CellRef::parse(cell).unwrap())
}

fn shown(wb: &Workbook, cell: &str) -> String {
    display::cell_text(wb, &wb.sheets[0], CellRef::parse(cell).unwrap())
}

fn saved(wb: &Workbook, name: &str) -> String {
    String::from_utf8(save_bytes(wb, name).unwrap()).unwrap().replace("\r\n", "\n")
}

/// Every one of these comes back letter by letter, whatever the region of the person.
#[test]
fn what_nobody_touched_is_written_as_it_was() {
    let files = [
        ("a.csv", "id,price,day,stamp,code\n1,1234.50,2026-05-31,2026-05-31 10:30:15,007\n2,0.50,2026-06-01,2026-06-01 08:00:00,010\n"),
        ("a.csv", "phone,long,plus,card\n+34600111222,12345678901234567,+5,4111111111111111\n34600111333,00012,-3,0\n"),
        ("a.csv", "a,b,c\n0.30000000000000004,1.5E-7,6.02214076E+23\n-0.1,2.50E-3,1E+05\n"),
        ("a.csv", "a,b\n11.394058227539062,0.1234567890123456\n-1234567.8901234567,1.0000000000000002\n"),
        ("a.csv", "day,when\n31/05/2026 10:30:15,8:05\n01/06/2026 23:59:59,17:45:10\n"),
        ("a.csv", "a,b,c,d\n5/3/26,12/31/26,1/2/2026,2026/01/05\n6/3/26,1/1/27,10/12/2026,2026/12/25\n"),
        ("a.csv", "a,b,c\n31-May-2026,\"May 31, 2026\",31 May 2026\n1-Jan-1926,\"January 5, 2026\",5 January 1950\n"),
        ("a.csv", "a,b,c\n12.5%,3%,0.125%\n100%,12.345%,-5.0%\n"),
        ("a.csv", "a,b\n\"$1,234.50\",$5.00\n-$0.0035,$12\n"),
        ("a.csv", "a,b,c\ntrue,x,1\nfalse,y,2\n"),
        ("a.csv", "a,b\nTrue,1\nFalse,0\n"),
        ("a.csv", "score,size,name,gene,seat,version\n3-4,1/2,MAR1,SEPT2,12A,1.2.3\n0-1,3/4,Mar 5,2E10,1p,10.0.0.1\n"),
        ("a.csv", "a,b\n'90s,=1+1\n-,+\n"),
        ("a.csv", "day\n31.05.2026\n05.06.2026\n01.12.2026 08:05\n"),
        ("a.csv", "a,b\n10:30:15.250,25:30:00\n0:05,8:05 AM\n"),
        ("b.csv", "id;price;day;pct;big\n1;1.234,50;31/05/2026;12,5%;1.234.567\n2;0,5;01/06/2026;3%;12\n"),
        ("b.csv", "a;b\n1 234,56;2\n7 654 321,00;3\n"),
        ("b.csv", "a;b\n1.5;2\n2.25;3\n"),
        ("c.tsv", "a\tb\tc\n1,5\t2,25\tx\n0,125\t007\ty\n"),
        ("c.tsv", "a\tb\n1.5\t1,234.50\n2.0\t-7\n"),
    ];
    for (name, text) in files {
        for own in ["en-US", "es-ES", "de-DE", "fr-FR", "en-GB"] {
            let wb = open(name, text, own);
            assert_eq!(saved(&wb, name), text, "{own}");
        }
    }
}

#[test]
fn the_numbers_and_the_days_of_a_file_are_numbers_and_days() {
    let wb = open("a.csv", "a,b,c,d,e\n1234.50,31/05/2026,8:05,12.5%,-0.0\n1,01/06/2026,9:00,1%,2\n", "en-US");
    assert_eq!(value(&wb, "A2"), Value::Number(1234.5));
    assert_eq!(shown(&wb, "A2"), "1234.50");
    assert_eq!(value(&wb, "B3"), Value::Number(value(&wb, "B2").to_number().unwrap() + 1.0), "the first of June, not the sixth of January");
    assert_eq!(value(&wb, "D2"), Value::Number(0.125));
    assert_eq!(value(&wb, "E2"), Value::Number(0.0));
    // points in a date have the day before the month everywhere
    let wb = open("a.csv", "a\n31.05.2026\n05.06.2026\n", "en-US");
    assert_eq!(value(&wb, "A3").to_number().unwrap() - value(&wb, "A2").to_number().unwrap(), 5.0);
    // a decimal comma, for a person with a decimal point
    let wb = open("b.csv", "a;b\n1.234,5;0,25\n", "en-US");
    assert_eq!((value(&wb, "A2"), value(&wb, "B2")), (Value::Number(1234.5), Value::Number(0.25)));
    // and the other way round
    let wb = open("a.csv", "a,b\n1234.5,0.25\n", "es-ES");
    assert_eq!((value(&wb, "A2"), value(&wb, "B2")), (Value::Number(1234.5), Value::Number(0.25)));
}

#[test]
fn the_names_made_of_digits_stay_names() {
    let text = "a\n007\n12345678901234567\n+34600111222\n3-4\n1.2.3\n12-11-10\n12A\n2E10\nMar 5\n192.168.1.1\n";
    let wb = open("a.csv", text, "en-US");
    for row in 2..=11 {
        assert!(value(&wb, &format!("A{row}")).is_text(), "A{row}: {:?}", value(&wb, &format!("A{row}")));
    }
}

#[test]
fn what_is_changed_is_written_the_way_of_the_file() {
    let mut s = Session::new();
    let text = "price;done;day\n1,5;true;31/05/2026\n2;false;01/06/2026\n";
    s.execute("file.open", json!({"name": "b.csv", "base64": base64_encode(text.as_bytes()), "csvAsWritten": true})).unwrap();
    for (cell, input) in [("A2", "2.75"), ("A4", "=A2+0.25"), ("B4", "TRUE"), ("C4", "=C3+1")] {
        s.execute("cell.set", json!({"cell": cell, "input": input})).unwrap();
    }
    s.execute("home.numberFormat", json!({"range": "C4", "code": "dd/mm/yyyy"})).unwrap();
    let wb = &s.doc().unwrap().wb;
    assert_eq!(saved(wb, "b.csv"), "price;done;day\n2,75;true;31/05/2026\n2;false;01/06/2026\n3;true;02/06/2026\n");
    // a row more, and the rest goes with its way of being written
    s.execute("home.insertRows", json!({"rows": "2:2"})).unwrap();
    let wb = &s.doc().unwrap().wb;
    assert_eq!(saved(wb, "b.csv").lines().nth(2), Some("2,75;true;31/05/2026"));
}

#[test]
fn a_file_that_does_not_fit_in_a_sheet_says_it() {
    let fits = open("a.csv", "a,b\n1,2\n", "en-US");
    assert_eq!(fits.text_form.map(|form| form.cut), Some(false));
    let long = open("a.csv", &format!("a,b\n1,{}\n", "x".repeat(40_000)), "en-US");
    assert_eq!(long.text_form.map(|form| form.cut), Some(true));
    let rows = open("a.csv", &"1\n".repeat(1_048_577), "en-US");
    assert_eq!(rows.text_form.map(|form| form.cut), Some(true));
}

/// Nothing that can be typed in a file makes the reading fail, and what is written reads back the same.
#[test]
fn strange_fields_are_read_and_written() {
    let fields = [
        "-",
        "+",
        ".",
        ",",
        "%",
        "E",
        "e5",
        "1e",
        "1e+",
        "1e999",
        "--5",
        "+-5",
        "(",
        ")",
        "()",
        "(5)",
        "(-5)",
        "$",
        "$$5",
        "5$",
        "5 %",
        "% 5",
        "00",
        "-0",
        "0.",
        ".5",
        "-.5",
        "1..2",
        "1.2.3.4.5",
        "12:",
        ":12",
        "25:61",
        "24:00",
        "99:59:59",
        "12:30 XM",
        "31/02/2026",
        "00/00/0000",
        "2026-13-01",
        "2026-02-30",
        "1900-02-29",
        "1899-12-31",
        "9999-12-31",
        "10000-01-01",
        "31/12/9999 23:59:59",
        "١٢٣",
        "½",
        "１２",
        "\u{a0}5\u{a0}",
        " 5",
        "5 ",
        " ",
        "  ",
        "\u{200b}",
        "'",
        "''",
        "\"",
        "TRUE ",
        "tRuE",
        "#N/A",
        "#REF!",
        "#nope",
        "=",
        "@",
        "1/2/3",
        "1-1",
        "1 1/2",
        "0 3/4",
        "1 1/0",
        "Jan",
        "January",
        "Sunday, May 31, 2026",
        "31 de mayo de 2026",
        "2026-05-31T10:30:15",
        "2026-05-31T10:30:15Z",
        "10:30:15.123456",
        "1,2,3",
        "1.234.567,89",
        "1,234,567.89",
        "12,34,567",
        "0x1F",
        "1_000",
        "∞",
        "NaN",
        "inf",
        "-inf",
        "\u{1F600}",
    ];
    let big = "9".repeat(5000);
    for own in ["en-US", "es-ES", "de-CH", "ja-JP"] {
        for field in fields.iter().copied().chain([big.as_str()]) {
            for name in ["a.csv", "b.tsv"] {
                let quoted = format!("\"{}\"", field.replace('"', "\"\""));
                let wb = open(name, &format!("a\tb\n{quoted}\tx\n").replace('\t', if name == "a.csv" { "," } else { "\t" }), own);
                let again = open(name, &saved(&wb, name), own);
                assert_eq!(value(&wb, "A2"), value(&again, "A2"), "{own} {name}: {field:?}");
            }
        }
    }
}
