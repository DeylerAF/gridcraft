//! The whole of an OpenDocument spreadsheet in one workbook: formulas on two sheets, formats,
//! merges, a conditional format, a validation, a filter, names, a comment, a picture, two charts,
//! a shape and print settings. It is written and read back; LibreOffice converts the file to XLSX
//! (read back and compared) and to PDF.
//!
//! What the writer leaves out (the conditional format, the filter and the print settings) is named
//! in its warnings, and the test checks that list exactly. The LibreOffice part needs `soffice` and
//! the variables of the other LibreOffice tests: `GRIDCRAFT_ODS_SCRATCH` (a folder for the files)
//! and `GRIDCRAFT_ODS_PROFILE` when it is set. Without them the test says so and passes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::{
    AutoFilter, Cell, CfOperator, CfRule, Color, Comment, CondFormat, DefinedName, Fill, Font, Formula, NumFmt, Orientation, Sheet, Style, StyleId,
    Validation, ValidationKind, Workbook,
};

use super::ods_objects_tests::objects_fixture;
use crate::{read_ods, read_xlsx, write_ods_report};

fn at(cell: &str) -> CellRef {
    CellRef::parse(cell).expect("a cell address")
}

fn put(sheet: &mut Sheet, cell: &str, value: Value, style: StyleId) {
    sheet.cells.set(at(cell), Cell { value, formula: None, style, py: None, rich: None });
}

/// A formula with its value and its style.
fn put_formula(sheet: &mut Sheet, cell: &str, text: &str, value: f64, style: StyleId) {
    let mut c = Cell::formula(Formula::new(text));
    c.value = Value::Number(value);
    c.style = style;
    sheet.cells.set(at(cell), c);
}

/// Gives a cell that already holds a value the style `style`, and keeps the value.
fn restyle(sheet: &mut Sheet, cell: &str, style: StyleId) {
    let value = sheet.value(at(cell));
    put(sheet, cell, value, style);
}

/// The text a cell shows, as the program would display it: its plain value.
fn cell_text(sheet: &Sheet, cell: CellRef) -> String {
    match sheet.value(cell) {
        Value::Number(n) => format!("{n}"),
        Value::Text(t) => t.to_string(),
        _ => String::new(),
    }
}

/// The workbook: "Sales" is the objects fixture's table with its picture, charts and shapes, and on
/// it formats, a formula column, a merge, a conditional format, a validation, a filter, a comment
/// and landscape printing. "Summary" has formulas that refer to "Sales". Names sit in both scopes.
fn everything() -> Workbook {
    let mut wb = objects_fixture();
    let bold = wb.styles.derive(StyleId::DEFAULT, |s| {
        s.font.bold = true;
        s.fill = Fill::solid(Color::Rgb(0xFFEE00));
    });
    let money = wb.styles.derive(StyleId::DEFAULT, |s| s.num_fmt = NumFmt::new("#,##0.00"));
    let percent = wb.styles.derive(StyleId::DEFAULT, |s| s.num_fmt = NumFmt::new("0.0%"));
    let sales = wb.sheet_mut(0).expect("the Sales sheet");
    for cell in ["A1", "B1", "C1", "D1"] {
        restyle(sales, cell, bold);
    }
    for cell in ["B2", "B3", "B4", "C2", "C3", "C4"] {
        restyle(sales, cell, money);
    }
    put(sales, "E1", Value::text("Share"), bold);
    for (row, actual) in [(2, 7.0), (3, 3.0), (4, 5.0)] {
        put_formula(sales, &format!("E{row}"), &format!("=C{row}/SUM($C$2:$C$4)"), actual / 15.0, percent);
    }
    put(sales, "A40", Value::text("Totals below"), bold);
    sales.merges.push(RangeRef::new(at("A40"), at("C40")));
    sales.cond_formats.push(CondFormat {
        ranges: vec![RangeRef::new(at("C2"), at("C4"))],
        rule: CfRule::CellIs {
            op: CfOperator::Greater,
            a: "5".into(),
            b: None,
            style: Box::new(Style { font: Font { bold: true, ..Font::default() }, ..Style::default() }),
        },
        priority: 1,
        stop_if_true: false,
    });
    sales.validations.push(Validation {
        ranges: vec![RangeRef::new(at("B2"), at("B4"))],
        kind: ValidationKind::Whole,
        f1: "0".into(),
        f2: Some("100".into()),
        ..Default::default()
    });
    sales.autofilter = Some(AutoFilter { range: RangeRef::new(at("A1"), at("D4")), criteria: vec![] });
    sales.comments.insert(
        at("A2"),
        Comment {
            uid: Default::default(),
            author: "Reviewer".into(),
            text: "Check the region".into(),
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
    sales.print.orientation = Orientation::Landscape;

    wb.names.push(DefinedName { name: "Plan_Total".into(), scope: None, formula: "Sales!$B$2:$B$4".into(), comment: String::new(), hidden: false });
    wb.names.push(DefinedName { name: "Local".into(), scope: Some(0), formula: "Sales!$C$2".into(), comment: String::new(), hidden: false });

    let mut summary = Sheet::new("Summary");
    put(&mut summary, "A1", Value::text("Total actual"), bold);
    put_formula(&mut summary, "B1", "=SUM(Sales!C2:C4)", 15.0, money);
    put(&mut summary, "A2", Value::text("Twice the first plan"), StyleId::DEFAULT);
    put_formula(&mut summary, "B2", "=Sales!B2*2", 8.0, StyleId::DEFAULT);
    put_formula(&mut summary, "B3", "=B1/SUM(Sales!B2:B4)", 1.0, percent);
    wb.sheets.push(Arc::new(summary));
    wb
}

fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => (x - y).abs() <= 1e-9 * x.abs().max(1.0),
        _ => a == b,
    }
}

fn formula_text(text: &str) -> String {
    text.trim_start_matches('=').to_string()
}

/// The differences the core of the workbook must keep: the sheets, each cell's value, formula,
/// number format, bold and fill, the merges, the validations, the notes, the counts of pictures,
/// charts and shapes, and the names. Each line names one difference; none means the same workbook.
fn differences(want: &Workbook, got: &Workbook) -> Vec<String> {
    let names = |wb: &Workbook| wb.sheets.iter().map(|s| s.name.clone()).collect::<Vec<String>>();
    if names(want) != names(got) {
        return vec![format!("sheets {:?} became {:?}", names(want), names(got))];
    }
    let mut out = Vec::new();
    for (i, sheet) in want.sheets.iter().enumerate() {
        let other = &got.sheets[i];
        // A cell that gains content the workbook does not have, such as text read from a drawing.
        for (addr, _) in other.cells.iter() {
            if sheet.value(addr) == Value::Empty && other.value(addr) != Value::Empty {
                out.push(format!("{} {addr:?}: an empty cell became {:?}", sheet.name, other.value(addr)));
            }
        }
        for (addr, cell) in sheet.cells.iter() {
            let (a, b) = (sheet.value(addr), other.value(addr));
            if !same_value(&a, &b) {
                out.push(format!("{} {addr:?}: value {a:?} became {b:?}", sheet.name));
            }
            let got_cell = other.cell(addr);
            if let Some(g) = got_cell {
                let (ws, gs) = (want.styles.get(cell.style), got.styles.get(g.style));
                if ws.num_fmt.as_str() != gs.num_fmt.as_str() {
                    out.push(format!("{} {addr:?}: number format {:?} became {:?}", sheet.name, ws.num_fmt.as_str(), gs.num_fmt.as_str()));
                }
                if ws.font.bold != gs.font.bold {
                    out.push(format!("{} {addr:?}: bold changed", sheet.name));
                }
                // A solid fill is its pattern and foreground colour; LibreOffice gives a solid XLSX
                // fill its own background colour, which is not part of the fill.
                if (&ws.fill.pattern, &ws.fill.fg) != (&gs.fill.pattern, &gs.fill.fg) {
                    out.push(format!("{} {addr:?}: fill {:?} became {:?}", sheet.name, ws.fill, gs.fill));
                }
            }
            if let Some(f) = &cell.formula {
                match got_cell.and_then(|g| g.formula.as_deref()) {
                    Some(g) if formula_text(&g.text) == formula_text(&f.text) => {}
                    Some(g) => out.push(format!("{} {addr:?}: formula {} became {}", sheet.name, f.text, g.text)),
                    None => out.push(format!("{} {addr:?}: formula {} was lost", sheet.name, f.text)),
                }
            }
        }
        let (mut merges, mut got_merges) = (sheet.merges.clone(), other.merges.clone());
        merges.sort_by_key(|r| (r.start, r.end));
        got_merges.sort_by_key(|r| (r.start, r.end));
        if merges != got_merges {
            out.push(format!("{}: merges {merges:?} became {got_merges:?}", sheet.name));
        }
        if sheet.validations.len() != other.validations.len() {
            out.push(format!("{}: {} validations became {}", sheet.name, sheet.validations.len(), other.validations.len()));
        }
        for (v, g) in sheet.validations.iter().zip(&other.validations) {
            if v.kind != g.kind || v.f1 != g.f1 || v.f2 != g.f2 {
                out.push(format!("{}: validation {:?} {} {:?} became {:?} {} {:?}", sheet.name, v.kind, v.f1, v.f2, g.kind, g.f1, g.f2));
            }
        }
        for (addr, note) in &sheet.comments {
            match other.comments.get(addr) {
                Some(g) if g.author == note.author && g.text == note.text => {}
                _ => out.push(format!("{} {addr:?}: note {:?} by {:?} was not kept", sheet.name, note.text, note.author)),
            }
        }
        for (what, a, b) in [
            ("pictures", sheet.images.len(), other.images.len()),
            ("charts", sheet.charts.len(), other.charts.len()),
            ("shapes", sheet.shapes.len(), other.shapes.len()),
        ] {
            if a != b {
                out.push(format!("{}: {a} {what} became {b}", sheet.name));
            }
        }
    }
    for want_name in &want.names {
        match got.names.iter().find(|n| n.name == want_name.name && n.scope == want_name.scope) {
            Some(g) if g.formula == want_name.formula => {}
            Some(g) => out.push(format!("name {}: {} became {}", want_name.name, want_name.formula, g.formula)),
            None => out.push(format!("name {} was lost", want_name.name)),
        }
    }
    out
}

#[test]
fn the_everything_workbook_reads_back_and_names_what_the_file_leaves_out() {
    let wb = everything();
    let (bytes, warnings) = write_ods_report(&wb, &cell_text).expect("the workbook is written");
    assert_eq!(warnings, vec!["not written to the file: conditional formats, print settings, tables and filters".to_string()], "{warnings:#?}");

    let (back, report) = read_ods(&bytes).expect("the file reads back");
    assert!(report.warnings.is_empty(), "the reader warns about its own file: {:?}", report.warnings);
    let diffs = differences(&wb, &back);
    assert!(diffs.is_empty(), "{diffs:#?}");

    let (want, got): (&Sheet, &Sheet) = (&wb.sheets[0], &back.sheets[0]);
    let picture = |s: &Sheet| s.images.iter().map(|i| (i.alt.clone(), i.data.as_slice().to_vec())).collect::<Vec<_>>();
    assert_eq!(picture(got), picture(want), "the picture reads back with its description and its bytes");
    let kinds = |s: &Sheet| s.charts.iter().map(|c| format!("{:?} {:?}", c.kind, c.title)).collect::<Vec<_>>();
    assert_eq!(kinds(got), kinds(want), "the charts read back with their kinds and titles");
    let shapes = |s: &Sheet| s.shapes.iter().map(|s| format!("{:?} {:?}", s.kind, s.text)).collect::<Vec<_>>();
    assert_eq!(shapes(got), shapes(want), "the shapes read back with their kinds and text");
}

/// Converts `input` with LibreOffice into `ext` in the scratch folder, and returns the new file.
fn convert(scratch: &Path, ext: &str, input: &Path) -> Option<PathBuf> {
    let out = scratch.join("out");
    fs::create_dir_all(&out).ok()?;
    let profile = std::env::var_os("GRIDCRAFT_ODS_PROFILE").map(PathBuf::from).unwrap_or_else(|| scratch.join("profile"));
    let result = out.join(input.file_stem()?).with_extension(ext);
    let _ = fs::remove_file(&result);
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
    result.exists().then_some(result)
}

#[test]
fn libreoffice_converts_the_everything_workbook_to_xlsx_and_pdf() {
    let Some(scratch) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(PathBuf::from) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH to a directory to run the LibreOffice conversions");
        return;
    };
    if Command::new("soffice").arg("--version").output().is_err() {
        eprintln!("skipped: soffice is not on the PATH");
        return;
    }
    let _profile = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(&scratch).expect("the scratch folder is made");
    let wb = everything();
    let (bytes, _) = write_ods_report(&wb, &cell_text).expect("the workbook is written");
    let written = scratch.join("everything.ods");
    fs::write(&written, &bytes).expect("the ODS file is written");

    let xlsx = convert(&scratch, "xlsx", &written).expect("LibreOffice converts the ODS file to XLSX");
    let (back, report) = read_xlsx(&fs::read(&xlsx).expect("the XLSX file")).expect("the XLSX reads");
    eprintln!("XLSX reader warnings: {:?}", report.warnings);
    let diffs = differences(&wb, &back);
    assert!(diffs.is_empty(), "{diffs:#?}");
    eprintln!("conditional formats in the XLSX: {}; the ODS file holds none", back.sheets[0].cond_formats.len());

    let pdf = convert(&scratch, "pdf", &written).expect("LibreOffice converts the ODS file to PDF");
    let head = fs::read(&pdf).expect("the PDF file");
    assert!(head.starts_with(b"%PDF-"), "the PDF starts with {:?}", &head[..head.len().min(8)]);
    assert!(head.len() > 2000, "the PDF is {} bytes", head.len());
}
