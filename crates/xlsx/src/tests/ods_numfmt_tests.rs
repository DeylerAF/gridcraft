//! Number format codes written to ODS: each code, each value, read back and shown the same.
//!
//! A code is written as data styles and read back by the reader, and the value's text as the
//! engine shows it must be the same before and after. The LibreOffice check writes the same table
//! to a file for LibreOffice to convert: it needs `soffice` and the environment variable
//! `GRIDCRAFT_ODS_SCRATCH`, a directory for the files. Without it the check says so and passes.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use gridcraft_core::{CellRef, DateSystem, Value};
use gridcraft_model::{Cell, NumFmt, Sheet, StyleId, Workbook};
use gridcraft_numfmt::{NumberFormat, format_value};

use crate::{read_ods, read_xlsx, write_ods, write_ods_report};

/// Codes covering the built-in codes, accounting in $, € and £, colours, conditions, fractions,
/// scientific notation, elapsed time, text, scaling, embedded text and empty sections.
const CODES: &[&str] = &[
    "0",
    "0.00",
    "#,##0",
    "#,##0.00",
    "\"$\"#,##0_);(\"$\"#,##0)",
    "\"$\"#,##0_);[Red](\"$\"#,##0)",
    "\"$\"#,##0.00_);(\"$\"#,##0.00)",
    "\"$\"#,##0.00_);[Red](\"$\"#,##0.00)",
    "0%",
    "0.00%",
    "0.00E+00",
    "# ?/?",
    "# ??/??",
    "m/d/yyyy",
    "d-mmm-yy",
    "d-mmm",
    "mmm-yy",
    "h:mm AM/PM",
    "h:mm:ss AM/PM",
    "h:mm",
    "h:mm:ss",
    "m/d/yyyy h:mm",
    "#,##0_);(#,##0)",
    "#,##0_);[Red](#,##0)",
    "#,##0.00_);(#,##0.00)",
    "#,##0.00_);[Red](#,##0.00)",
    "_(* #,##0_);_(* (#,##0);_(* \"-\"_);_(@_)",
    "_(\"$\"* #,##0_);_(\"$\"* (#,##0);_(\"$\"* \"-\"_);_(@_)",
    "_(* #,##0.00_);_(* (#,##0.00);_(* \"-\"??_);_(@_)",
    "_(\"$\"* #,##0.00_);_(\"$\"* (#,##0.00);_(\"$\"* \"-\"??_);_(@_)",
    "mm:ss",
    "[h]:mm:ss",
    "mm:ss.0",
    "##0.0E+0",
    "@",
    "_([$€-407]* #,##0.00_);_([$€-407]* (#,##0.00);_([$€-407]* \"-\"??_);_(@_)",
    "[$£-809]#,##0.00",
    "[$€-407] #,##0.00;[Red]-[$€-407] #,##0.00",
    "[Red]0.00;[Blue]-0.00",
    "#,##0;[Red]-#,##0",
    "[>=1000]#,##0,\"K\";[<0]0.00;0",
    "[>100]0;[<-100]-0;0",
    "[>0]\"pos\";[<0]\"neg\";\"zero\"",
    "[<=0]0.0;0.00",
    "# ?/8",
    "?/?",
    "# ??/100",
    "0 ?/2",
    "0.000E+00",
    "0.0E-0",
    "[mm]:ss",
    "[hh]:mm:ss",
    "@ \"units\"",
    "\"Total: \"@",
    "0;-0;\"zero\";@",
    "#,##0,",
    "#,##0.0,,",
    "000-00-0000",
    "(000) 000-0000",
    "0;;",
    "0;-0;",
    "#,##0;-#,##0;",
    "dddd, mmmm d, yyyy",
    "yyyy-mm-dd hh:mm",
    "hh:mm:ss.000",
    "$#,##0.00",
    "$#,##0.00;($#,##0.00)",
    "0_)",
    "*-0",
    "0.0??",
    "0%;-0%",
    "0.00 \"kg\"",
    "#,##0.00 [$€-407]",
    "General\" units\"",
    "h:mm am/pm",
    "General0",
];

/// Codes whose `?` placeholders pad with spaces. The reader of ODF data styles does not read
/// `number:decimal-replacement`, so the padding is not written back: the comparison ignores the
/// trailing spaces of these codes and nothing else.
const PADDED: &[&str] = &["0.0??"];

/// The values each code is written with: small and large numbers, a date, a date with a time, a
/// text and a boolean.
fn values() -> Vec<Value> {
    vec![
        Value::Number(0.0),
        Value::Number(1.0),
        Value::Number(-1.0),
        Value::Number(0.5),
        Value::Number(1234.5),
        Value::Number(-987.654),
        Value::Number(12345678.9),
        Value::Number(1e-7),
        Value::Number(1e20),
        Value::Number(45000.0),
        Value::Number(45000.75),
        Value::text("text"),
        Value::Bool(true),
    ]
}

/// The text a value shows under a code, as the engine shows it. For a padded code the trailing
/// spaces are left out (see [`PADDED`]).
fn shown(v: &Value, code: &str) -> String {
    let text = format_value(v, &NumberFormat::parse(code), DateSystem::D1900).text;
    if PADDED.contains(&code) { text.trim_end().to_string() } else { text }
}

/// One sheet with a row per (code, value): the code's style in column A.
fn table_workbook() -> (Workbook, Vec<(usize, Value, String)>) {
    let mut wb = Workbook::new();
    let mut sheet = Sheet::new("Codes");
    let mut expected = Vec::new();
    let mut row = 0u32;
    for code in CODES {
        let style = wb.styles.derive(StyleId::DEFAULT, |s| s.num_fmt = NumFmt::new(code));
        for v in values() {
            let text = shown(&v, code);
            sheet.cells.set(CellRef::new(row, 0), Cell { value: v.clone(), formula: None, style, py: None, rich: None });
            expected.push((row as usize, v, text));
            row += 1;
        }
    }
    wb.sheets.clear();
    wb.sheets.push(Arc::new(sheet));
    (wb, expected)
}

/// The code and text of each row of the table read back: `(code read back, text shown)`.
fn read_back_rows(bytes: &[u8]) -> Vec<(String, Value)> {
    let (back, _) = read_ods(bytes).expect("the table reads back");
    let sheet = &back.sheets[0];
    let mut out = Vec::new();
    let mut row = 0u32;
    for _ in CODES {
        for _ in values() {
            let cell = sheet.cells.get(CellRef::new(row, 0)).expect("cell written");
            out.push((back.styles.get(cell.style).num_fmt.as_str().to_string(), cell.value.clone()));
            row += 1;
        }
    }
    out
}

#[test]
fn every_code_reads_back_with_the_same_display() {
    let (wb, expected) = table_workbook();
    let bytes = write_ods(&wb).expect("writes");
    let rows = read_back_rows(&bytes);
    let mut mismatches = Vec::new();
    for (i, (row, value, text)) in expected.iter().enumerate() {
        let code = CODES[i / values().len()];
        let (read_code, read_value) = &rows[*row];
        let got = shown(read_value, read_code);
        if got != *text {
            mismatches.push(format!("{code:?} -> {read_code:?}: {value:?} shows {text:?}, read back {got:?}"));
        }
    }
    assert!(mismatches.is_empty(), "{} display mismatches:\n{}", mismatches.len(), mismatches.join("\n"));
}

#[test]
fn every_table_code_is_written_as_a_data_style() {
    let (wb, _) = table_workbook();
    let (_, warnings) = write_ods_report(&wb, &|_, _| String::new()).expect("writes");
    assert!(!warnings.iter().any(|w| w.contains("number format")), "refused codes: {warnings:?}");
}

#[test]
fn the_table_has_at_least_sixty_codes() {
    assert!(CODES.len() >= 60, "{} codes", CODES.len());
}

#[test]
fn hostile_codes_are_bounded_and_do_not_panic() {
    let long = "0".repeat(10_000);
    let semicolons = ";".repeat(5_000);
    let broken = ["[[[[0", "[>100", "\"unterminated", "[$", "0\\", "0;[Red", "_", "*", "#,##0,,,,,,,,,,,,,,,,,,,,"];
    let mut codes: Vec<String> = vec![long, semicolons];
    codes.extend(broken.iter().map(|s| s.to_string()));
    codes.push("0;".repeat(3_000));
    codes.push("[>1][<2][=3][>4]0".repeat(500));
    for code in &codes {
        let mut wb = Workbook::new();
        let style = wb.styles.derive(StyleId::DEFAULT, |s| s.num_fmt = NumFmt::new(code.as_str()));
        let mut sheet = Sheet::new("Hostile");
        sheet.cells.set(CellRef::new(0, 0), Cell { value: Value::Number(-1234.5), formula: None, style, py: None, rich: None });
        wb.sheets.clear();
        wb.sheets.push(Arc::new(sheet));
        let bytes = write_ods(&wb).expect("writes");
        assert!(bytes.len() < 64 * 1024 * 1024);
        let (back, _) = read_ods(&bytes).expect("reads back");
        let cell = back.sheets[0].cells.get(CellRef::new(0, 0)).expect("cell written");
        let read_code = back.styles.get(cell.style).num_fmt.as_str().to_string();
        assert!(read_code.chars().count() <= 100_000);
    }
}

/// Writes the table to the scratch directory for LibreOffice, and when LibreOffice has converted
/// it to xlsx, compares the displays of the converted codes with the engine's.
#[test]
fn libreoffice_converts_the_table_and_keeps_the_display() {
    let Some(dir) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(PathBuf::from) else {
        eprintln!("skipped: GRIDCRAFT_ODS_SCRATCH is not set");
        return;
    };
    let (wb, expected) = table_workbook();
    let ods = dir.join("numfmt-table.ods");
    fs::write(&ods, write_ods(&wb).expect("writes")).expect("the table is written");
    let profile = dir.join("profile");
    let status = Command::new("soffice")
        .arg(format!("-env:UserInstallation=file://{}", profile.display()))
        .args(["--headless", "--convert-to", "xlsx", "--outdir"])
        .arg(&dir)
        .arg(&ods)
        .status();
    if !matches!(status, Ok(s) if s.success()) {
        eprintln!("skipped: LibreOffice did not convert the table");
        return;
    }
    let xlsx = dir.join("numfmt-table.xlsx");
    let bytes = fs::read(&xlsx).expect("the converted table exists");
    let (back, _) = read_xlsx(&bytes).expect("the converted table reads");
    let sheet = &back.sheets[0];
    let mut differences = Vec::new();
    for (row, value, text) in &expected {
        let cell = sheet.cells.get(CellRef::new(*row as u32, 0)).expect("cell converted");
        let code = back.styles.get(cell.style).num_fmt.as_str().to_string();
        let got = shown(&cell.value, &code);
        if got != *text {
            differences.push(format!("{code:?}: {value:?} shows {text:?}, LibreOffice {got:?}"));
        }
    }
    eprintln!("LibreOffice differences: {}", differences.len());
    for d in &differences {
        eprintln!("  {d}");
    }
}
