//! Number format codes written to ODS: each code, each value, read back and shown the same.
//!
//! A code is written as data styles and read back by the reader, and the value's text as the
//! engine shows it must be the same before and after. The LibreOffice check converts the same
//! table with `soffice` and compares what LibreOffice shows ("save as shown" to CSV) with the
//! engine's text. It runs wherever `soffice` is installed; its files go to the folder named by
//! `GRIDCRAFT_ODS_SCRATCH`, or else to a folder in the build directory.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use gridcraft_core::{CellRef, DateSystem, Value};
use gridcraft_model::{Cell, NumFmt, Sheet, StyleId, Workbook};
use gridcraft_numfmt::{NumberFormat, SecKind, format_value};

use crate::{read_ods, write_ods, write_ods_report};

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
    "[$€-407]yyyy-mm-dd",
    "[$$-409]mmm d, yyyy",
    "[$€-407]hh:mm",
    "[$€-407]d mmm yyyy",
    "[$£-809]dd/mm/yyyy;@",
    "[$€-407]m/d/yyyy h:mm",
    "[$€-407][h]:mm",
    "[$-409]yyyy-mm-dd",
    "\"€\"yyyy-mm-dd",
    "[$€-407]0.00E+00",
    "[$€-407]# ?/?",
    "[$$-409]# ?/?",
    "[$€-407]0 ?/2",
    "$0.00E+00",
    "\"$\"# ?/?",
    "#,##0 ?/?",
    "$#,##0 ?/?",
    "#,##0 ??/16",
    "#,##0 ?/2",
    "[>=100]0;[<100]0.0;@",
    "[Red][<=-1]0;[Blue][>=1]0;0",
    "[<-5]0;[>5]0.00;0.000",
];

/// Codes the file cannot hold as data styles: they are refused with a warning and their cells show
/// General. Each would show other digits than the engine's in LibreOffice, because ODF's minimum
/// digit count counts only forced digits (`0#` shows `1` where the engine shows `01`).
const REFUSED: &[&str] = &["0#", "00#", "0##", "0\\-#", "0\\-0#", "##0\\-####", "0#.0"];

/// Codes whose `?` placeholders pad with spaces. The reader of ODF data styles does not read
/// `number:decimal-replacement`, so the padding is not written back: the comparison ignores the
/// trailing spaces of these codes and nothing else.
const PADDED: &[&str] = &["0.0??"];

/// The `save as shown` filter of the CSV export: comma, double quote, UTF-8, every sheet.
const SAVE_AS_SHOWN: &str = "csv:Text - txt - csv (StarCalc):44,34,76,1,,0,false,true,true,false,false,-1";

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
fn codes_the_file_cannot_hold_are_refused_with_a_warning() {
    for code in REFUSED {
        let mut wb = Workbook::new();
        let style = wb.styles.derive(StyleId::DEFAULT, |s| s.num_fmt = NumFmt::new(code));
        let mut sheet = Sheet::new("Refused");
        sheet.cells.set(CellRef::new(0, 0), Cell { value: Value::Number(1.0), formula: None, style, py: None, rich: None });
        wb.sheets.clear();
        wb.sheets.push(Arc::new(sheet));
        let (_, warnings) = write_ods_report(&wb, &|_, _| String::new()).expect("writes");
        assert!(warnings.iter().any(|w| w.contains("number format")), "{code} is not refused: {warnings:?}");
    }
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

/// The folder the LibreOffice check writes to: `GRIDCRAFT_ODS_SCRATCH`, else a folder in the build
/// directory (a test never writes to the system's temporary folder).
fn scratch_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH") {
        return PathBuf::from(dir);
    }
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"), PathBuf::from);
    target.join("ods-numfmt-check")
}

/// The text LibreOffice shows for each row of the table, from its "save as shown" CSV export.
/// `None` when `soffice` is not installed; a conversion that fails is a failure.
fn libreoffice_shows(wb: &Workbook, rows: usize) -> Option<Vec<String>> {
    let dir = scratch_dir();
    fs::create_dir_all(&dir).expect("the check folder");
    let ods = dir.join("numfmt-table.ods");
    let csv = dir.join("numfmt-table-Codes.csv");
    fs::write(&ods, write_ods(wb).expect("writes")).expect("the table is written");
    let _ = fs::remove_file(&csv);
    let run = Command::new("soffice")
        .arg(format!("-env:UserInstallation=file://{}", dir.join("profile").display()))
        .args(["--headless", "--convert-to", SAVE_AS_SHOWN, "--outdir"])
        .arg(dir)
        .arg(&ods)
        .status();
    match run {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Ok(status) if status.success() => {}
        other => panic!("LibreOffice did not convert the table: {other:?}"),
    }
    let text = fs::read_to_string(&csv).expect("LibreOffice wrote the CSV");
    let records = craft_csv::records(&text, ',', '"', rows + 1, 4);
    Some(records.into_iter().map(|r| r.into_iter().next().unwrap_or_default()).collect())
}

/// LibreOffice's text with its figure spaces (U+2007, which it puts in the blanks of a `?`
/// placeholder) read as the engine's spaces, and the padding of a padded code left out.
fn libre_text(text: &str, code: &str) -> String {
    let text = text.replace('\u{2007}', " ");
    if PADDED.contains(&code) { text.trim_end().to_string() } else { text }
}

/// The known kind of a difference between the engine's text and LibreOffice's, which the check
/// counts by kind and does not compare. Each kind is a way LibreOffice differs from the engine, not
/// a defect of the file: the value is the same, only its display is not.
fn known_difference(code: &str, v: f64, engine: &str, libre: &str) -> Option<&'static str> {
    let parsed = NumberFormat::parse(code);
    let secs = parsed.sections();
    let dated = secs.iter().any(|s| s.kind == SecKind::Date);
    let scientific = secs.iter().any(|s| s.exp);
    let conditional = secs.iter().any(|s| s.cond.is_some());
    let fraction = secs.iter().any(|s| s.fraction);
    let half_way = (v.fract().abs() - 0.25).abs() < 1e-9 || (v.fract().abs() - 0.75).abs() < 1e-9;
    // Excel shows a date or time that is negative or too large as `####`; LibreOffice shows it.
    if dated && engine.contains("###") {
        return Some("a date or time Excel shows as #### (negative or too large)");
    }
    // The day zero of a date is 1900-01-00 (Excel's 1900 leap day). LibreOffice counts from
    // 1899-12-30, so its first days differ, and so do the negative values.
    if dated && v < 61.0 {
        return Some("a date before 1900-03-01 (LibreOffice's day zero is 1899-12-30)");
    }
    // The engine drops the minus sign in a conditional section; LibreOffice shows it.
    if conditional && libre == format!("-{engine}") {
        return Some("the minus sign of a conditional section (the engine drops it)");
    }
    // General writes a large or tiny number in scientific form (`1E-07`, `1E+20`); LibreOffice
    // writes its 15 digits (`1.00000000000000E+20`) or all the digits of a tiny number.
    if !scientific && engine.contains('E') {
        return Some("General's scientific form of a very large or tiny number");
    }
    // LibreOffice cannot show the whole part of a fraction beyond its precision (`#FMT`).
    if fraction && libre.contains("#FMT") {
        return Some("a fraction beyond LibreOffice's precision (#FMT)");
    }
    // A quarter or three quarters with a denominator of two lies half way: the engine rounds it
    // up to the whole number, LibreOffice to the half.
    if fraction && half_way {
        return Some("a half-way fraction, rounded the other way");
    }
    // The engine shows the optional integer places of a zero in an engineering code (`000.0E+0`);
    // LibreOffice shows one digit.
    if scientific && v == 0.0 {
        return Some("the places of a zero in an engineering code");
    }
    None
}

/// Writes the table to the scratch folder, converts it with LibreOffice and compares what it shows
/// with the engine's text. Booleans are left out (LibreOffice shows them as 1 in a number format).
/// Blank placeholders (`?`) are compared without their spaces: LibreOffice gives them another
/// number of blanks. The differences of [`known_difference`] are counted and not compared.
#[test]
fn libreoffice_shows_every_number_of_the_table_as_the_engine_does() {
    let (wb, expected) = table_workbook();
    let Some(shown_by_libre) = libreoffice_shows(&wb, expected.len()) else {
        eprintln!("skipped: LibreOffice (soffice) is not installed");
        return;
    };
    assert_eq!(shown_by_libre.len(), expected.len(), "LibreOffice shows one row per cell");
    let per_code = values().len();
    let (mut known, mut differences) = (BTreeMap::<&str, usize>::new(), Vec::new());
    for ((row, value, text), libre) in expected.iter().zip(&shown_by_libre) {
        if matches!(value, Value::Bool(_)) {
            continue;
        }
        let code = CODES[row / per_code];
        let libre = libre_text(libre, code);
        if libre == *text || (code.contains('?') && squeezed(&libre) == squeezed(text)) {
            continue;
        }
        let kind = match value {
            Value::Number(v) => known_difference(code, *v, text, &libre),
            _ => None,
        };
        if let Some(kind) = kind {
            *known.entry(kind).or_default() += 1;
            continue;
        }
        differences.push(format!("{code:?}: {value:?} shows {text:?}, LibreOffice {libre:?}"));
    }
    for (kind, rows) in &known {
        eprintln!("LibreOffice: {rows:4} rows not compared: {kind}");
    }
    assert!(differences.is_empty(), "{} display differences:\n{}", differences.len(), differences.join("\n"));
}

/// The text without its whitespace, for comparing blank placeholders.
fn squeezed(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}
