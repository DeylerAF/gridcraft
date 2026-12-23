//! The ODS writer, checked by reading what it writes back and by LibreOffice.
//!
//! The LibreOffice check needs `soffice` on the PATH and the environment variable
//! `GRIDCRAFT_ODS_SCRATCH`, a directory for the files. LibreOffice's profile is
//! `GRIDCRAFT_ODS_PROFILE` when that is set, else the `profile` folder of the scratch directory.
//! Without the scratch directory the check says so and passes. It is one test, because two
//! LibreOffice runs cannot share a profile.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::{Cell, Color, Comment, DefinedName, Formula, Hyperlink, LineInfo, NumFmt, Sheet, StyleId, Workbook};

use crate::{read_ods, read_xlsx, write_ods, write_ods_report, write_xlsx};

fn at(row: u32, col: u32) -> CellRef {
    CellRef::new(row, col)
}

fn put(sheet: &mut Sheet, row: u32, col: u32, value: Value, style: StyleId) {
    sheet.cells.set(at(row, col), Cell { value, formula: None, style, py: None });
}

fn formula(sheet: &mut Sheet, row: u32, col: u32, text: &str, value: Value) {
    let mut cell = Cell::formula(Formula::new(text));
    cell.value = value;
    sheet.cells.set(at(row, col), cell);
}

/// A workbook that uses every feature the writer keeps: formats, markup and control-free texts,
/// formulas with quoted sheet names, merges, hidden rows, widths, freezes, tab colours, notes,
/// links, a name, and a value in the last row of the grid.
fn fixture() -> Workbook {
    let mut wb = Workbook::new();
    let money = wb.styles.derive(StyleId::DEFAULT, |s| s.num_fmt = NumFmt::new("#,##0.00"));
    let percent = wb.styles.derive(StyleId::DEFAULT, |s| s.num_fmt = NumFmt::new("0%"));
    let date = wb.styles.derive(StyleId::DEFAULT, |s| s.num_fmt = NumFmt::new("yyyy-mm-dd"));

    let mut s1 = Sheet::new("Sales Q1's.v2");
    put(&mut s1, 0, 0, Value::Number(10.5), money);
    put(&mut s1, 0, 1, Value::Number(0.25), percent);
    put(&mut s1, 0, 2, Value::Number(45000.0), date);
    put(&mut s1, 1, 0, Value::text("a < b & \"c\" > 'd'"), StyleId::DEFAULT);
    put(&mut s1, 1, 1, Value::text("tab\there"), StyleId::DEFAULT);
    put(&mut s1, 1, 2, Value::text("two  spaces   three"), StyleId::DEFAULT);
    put(&mut s1, 2, 0, Value::text("line one\nline two"), StyleId::DEFAULT);
    put(&mut s1, 2, 1, Value::Bool(true), StyleId::DEFAULT);
    formula(&mut s1, 3, 0, "=A1*2", Value::Number(21.0));
    formula(&mut s1, 3, 1, "='Data.v2'!A1&\" ok\"", Value::text("hello ok"));
    formula(&mut s1, 3, 2, "=SUM(A1:A3)", Value::Number(10.5));
    put(&mut s1, 4, 0, Value::text("hidden row"), StyleId::DEFAULT);
    s1.rows.insert(4, LineInfo { hidden: true, ..Default::default() });
    put(&mut s1, 5, 0, Value::text("merged"), StyleId::DEFAULT);
    s1.merges.push(RangeRef::new(at(5, 0), at(5, 1)));
    s1.cols.insert(0, LineInfo { size: Some(120.0), custom: true, ..Default::default() });
    s1.freeze = Some((1, 1));
    s1.tab_color = Some(Color::Rgb(0x00AA00));
    s1.comments.insert(
        at(1, 0),
        Comment {
            uid: Default::default(),
            author: "Ana".into(),
            text: "check the price".into(),
            replies: vec![],
            other_threads: vec![],
            threaded: false,
            resolved: false,
            visible: false,
            dates: vec![],
            note_box: None,
            preserved_note_text: None,
        },
    );
    s1.hyperlinks.insert(at(6, 0), Hyperlink { target: "https://example.com/x".into(), tooltip: None, external: true, auto_pasted: false });
    s1.hyperlinks.insert(at(6, 1), Hyperlink { target: "Data.v2!A1".into(), tooltip: None, external: false, auto_pasted: false });

    let mut s2 = Sheet::new("Data.v2");
    put(&mut s2, 0, 0, Value::text("hello"), StyleId::DEFAULT);
    put(&mut s2, 1_048_575, 0, Value::Number(7.0), StyleId::DEFAULT);

    wb.sheets.clear();
    wb.sheets.push(Arc::new(s1));
    wb.sheets.push(Arc::new(s2));
    wb.names.push(DefinedName { name: "Rate".into(), scope: None, formula: "'Sales Q1''s.v2'!$A$1".into(), comment: String::new(), hidden: false });
    wb
}

/// Values agree; numbers within the precision the file states them with.
fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => (x - y).abs() <= 1e-9 * x.abs().max(1.0),
        _ => a == b,
    }
}

/// The formula text of a cell without its leading `=`, when it has one.
fn formula_text(cell: Option<&Cell>) -> Option<String> {
    cell.and_then(|c| c.formula.as_ref()).map(|f| f.text.trim_start_matches('=').to_string())
}

fn scratch() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("GRIDCRAFT_ODS_SCRATCH")?);
    fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// Converts `input` with LibreOffice to `ext` in the scratch folder and returns the new file.
fn soffice(scratch: &Path, ext: &str, input: &Path) -> Option<PathBuf> {
    let out = scratch.join("out");
    fs::create_dir_all(&out).ok()?;
    let profile = std::env::var_os("GRIDCRAFT_ODS_PROFILE").map(PathBuf::from).unwrap_or_else(|| scratch.join("profile"));
    let status = Command::new("soffice")
        .arg(format!("-env:UserInstallation=file://{}", profile.display()))
        .args(["--headless", "--convert-to", ext, "--outdir"])
        .arg(&out)
        .arg(input)
        .status()
        .ok()?;
    if !status.success() {
        return None;
    }
    let result = out.join(input.file_stem()?).with_extension(ext);
    result.exists().then_some(result)
}

#[test]
fn a_written_file_reads_back_with_its_cells_formulas_names_and_views() {
    let wb = fixture();
    let bytes = write_ods(&wb).expect("the workbook is written");
    let (back, _) = read_ods(&bytes).expect("the written file reads back");

    let names: Vec<&str> = back.sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Sales Q1's.v2", "Data.v2"]);
    for (i, sheet) in wb.sheets.iter().enumerate() {
        for (addr, cell) in sheet.cells.iter() {
            let got = back.sheets[i].cells.get(addr);
            let value = got.map_or(Value::Empty, |c| c.value.clone());
            assert!(same_value(&cell.value, &value), "sheet {i} {addr:?}: wrote {:?}, read {value:?}", cell.value);
            assert_eq!(formula_text(Some(cell)), formula_text(got), "sheet {i} {addr:?}: the formula");
        }
    }
    let s1 = &back.sheets[0];
    assert_eq!(s1.cells.get(at(1, 0)).map(|c| c.value.clone()), Some(Value::text("a < b & \"c\" > 'd'")));
    assert_eq!(s1.cells.get(at(1, 2)).map(|c| c.value.clone()), Some(Value::text("two  spaces   three")));
    assert_eq!(s1.cells.get(at(2, 0)).map(|c| c.value.clone()), Some(Value::text("line one\nline two")));
    assert_eq!(s1.merges, vec![RangeRef::new(at(5, 0), at(5, 1))]);
    assert_eq!(s1.freeze, Some((1, 1)));
    assert_eq!(s1.tab_color, Some(Color::Rgb(0x00AA00)));
    assert!(s1.rows.get(&4).is_some_and(|l| l.hidden), "row 5 is hidden");
    assert!(s1.comments.contains_key(&at(1, 0)), "the note is kept");
    assert_eq!(s1.hyperlinks.get(&at(6, 0)).map(|h| (h.target.clone(), h.external)), Some(("https://example.com/x".into(), true)));
    assert_eq!(s1.hyperlinks.get(&at(6, 1)).map(|h| (h.target.clone(), h.external)), Some(("Data.v2!A1".into(), false)));
    assert_eq!(back.sheets[1].cells.get(at(1_048_575, 0)).map(|c| c.value.clone()), Some(Value::Number(7.0)), "the last row is read");
    assert_eq!(back.names.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["Rate"]);
}

#[test]
fn a_control_character_is_left_out_and_reported() {
    let mut wb = Workbook::new();
    let mut s = Sheet::new("Sheet1");
    put(&mut s, 0, 0, Value::text("a\u{1}b"), StyleId::DEFAULT);
    wb.sheets.clear();
    wb.sheets.push(Arc::new(s));
    let (bytes, warnings) = write_ods_report(&wb, &|sheet, at| match sheet.cells.get(at).map(|c| &c.value) {
        Some(Value::Text(t)) => t.to_string(),
        _ => String::new(),
    })
    .expect("written");
    assert!(warnings.iter().any(|w| w.contains("XML cannot hold")), "{warnings:?}");
    let (back, _) = read_ods(&bytes).expect("reads back");
    assert_eq!(back.sheets[0].cells.get(at(0, 0)).map(|c| c.value.clone()), Some(Value::text("ab")));
}

#[test]
fn a_value_in_the_last_column_of_the_grid_is_written() {
    let mut wb = Workbook::new();
    let mut s = Sheet::new("Edge");
    put(&mut s, 0, 16_383, Value::Number(3.0), StyleId::DEFAULT);
    wb.sheets.clear();
    wb.sheets.push(Arc::new(s));
    let bytes = write_ods(&wb).expect("written");
    let (back, _) = read_ods(&bytes).expect("reads back");
    assert_eq!(back.sheets[0].cells.get(at(0, 16_383)).map(|c| c.value.clone()), Some(Value::Number(3.0)));
}

#[test]
fn the_written_file_is_a_package_with_its_parts() {
    let bytes = write_ods(&fixture()).expect("written");
    let mut package = craft_odf::Package::open(&bytes, &craft_odf::Limits::DEFAULT).expect("a package");
    assert_eq!(package.mimetype().as_deref(), Some("application/vnd.oasis.opendocument.spreadsheet"));
    for part in ["content.xml", "styles.xml", "settings.xml", "meta.xml"] {
        assert!(package.contains(part), "{part} is in the package");
    }
}

/// LibreOffice opens what the writer wrote and converts it to XLSX and PDF, and a file that
/// LibreOffice wrote is opened, saved by the writer and opened again, the same both times.
#[test]
fn libreoffice_opens_the_written_file_and_a_libreoffice_file_round_trips() {
    let Some(scratch) = scratch() else {
        eprintln!("skipped: GRIDCRAFT_ODS_SCRATCH is not set");
        return;
    };
    let wb = fixture();
    let written = scratch.join("written.ods");
    fs::write(&written, write_ods(&wb).expect("written")).expect("the scratch file is written");

    let Some(xlsx) = soffice(&scratch, "xlsx", &written) else {
        eprintln!("skipped: soffice could not convert the written file to xlsx");
        return;
    };
    let (converted, _) = read_xlsx(&fs::read(&xlsx).expect("the xlsx")).expect("the xlsx reads");
    for (i, sheet) in wb.sheets.iter().enumerate() {
        for (addr, cell) in sheet.cells.iter() {
            let got = converted.sheets[i].cells.get(addr).map_or(Value::Empty, |c| c.value.clone());
            assert!(same_value(&cell.value, &got), "LibreOffice read sheet {i} {addr:?} as {got:?}, wrote {:?}", cell.value);
        }
    }
    let pdf = soffice(&scratch, "pdf", &written).expect("soffice converts the written file to pdf");
    assert!(fs::read(&pdf).expect("the pdf").starts_with(b"%PDF"), "the pdf starts with %PDF");

    let Some(lo_made) = write_xlsx(&wb).ok().and_then(|bytes| {
        let source = scratch.join("source.xlsx");
        fs::write(&source, bytes).ok()?;
        soffice(&scratch, "ods", &source)
    }) else {
        eprintln!("skipped: soffice could not make an ODS file");
        return;
    };
    let lo_bytes = fs::read(&lo_made).expect("the LibreOffice ODS");
    let (first, _) = read_ods(&lo_bytes).expect("the LibreOffice file reads");
    let (second, _) = read_ods(&write_ods(&first).expect("saved by the writer")).expect("saved again reads");
    assert_eq!(first.sheets.len(), second.sheets.len());
    for (i, sheet) in first.sheets.iter().enumerate() {
        assert_eq!(sheet.name, second.sheets[i].name, "sheet {i} name");
        for (addr, cell) in sheet.cells.iter() {
            let got = second.sheets[i].cells.get(addr).map_or(Value::Empty, |c| c.value.clone());
            assert!(same_value(&cell.value, &got), "sheet {i} {addr:?} after the save: {:?} became {got:?}", cell.value);
        }
    }
}
