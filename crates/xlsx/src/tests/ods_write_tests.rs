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

use gridcraft_core::{CellError, CellRef, RangeRef, Value};
use gridcraft_model::style::{GradientFill, GradientKind, GradientStop};
use gridcraft_model::{
    Cell, Color, Comment, DefinedName, Fill, Font, Formula, Hyperlink, LineInfo, NumFmt, RichRun, RichText, Sheet, StyleId, VertAlign, Workbook,
};

use crate::{read_ods, read_xlsx, write_ods, write_ods_report, write_xlsx};

fn at(row: u32, col: u32) -> CellRef {
    CellRef::new(row, col)
}

fn put(sheet: &mut Sheet, row: u32, col: u32, value: Value, style: StyleId) {
    sheet.cells.set(at(row, col), Cell { value, formula: None, style, py: None, rich: None });
}

fn formula(sheet: &mut Sheet, row: u32, col: u32, text: &str, value: Value) {
    let mut cell = Cell::formula(Formula::new(text));
    cell.value = value;
    sheet.cells.set(at(row, col), cell);
}

/// What a merge covers is not shown, and it is still what the formulas read and what comes out when the cells are split.
#[test]
fn what_a_merge_covers_is_written_too() {
    let mut wb = Workbook::new();
    let bold = wb.styles.derive(StyleId::DEFAULT, |s| s.font.bold = true);
    let sheet = Arc::make_mut(&mut wb.sheets[0]);
    sheet.merges.push(RangeRef::new(at(0, 0), at(2, 2)));
    put(sheet, 0, 0, Value::text("shown"), bold);
    put(sheet, 0, 1, Value::Number(4.0), bold);
    put(sheet, 1, 2, Value::text("under"), StyleId::DEFAULT);
    formula(sheet, 2, 0, "=B1*2", Value::Number(8.0));
    formula(sheet, 4, 0, "=SUM(A1:C3)", Value::Number(12.0));
    sheet.shapes.push(gridcraft_model::Shape {
        id: 1,
        kind: gridcraft_model::ShapeKind::Rectangle,
        anchor: gridcraft_model::Anchor { cell: at(1, 1), dx: 2.0, dy: 3.0, width: 40.0, height: 20.0, ..Default::default() },
        fill: Color::rgb(0xF2, 0xC1, 0x2E),
        line: Color::Auto,
        text: String::new(),
        format: Default::default(),
        rotation: 0.0,
        geometry: None,
        math: Default::default(),
    });
    let (bytes, warnings) = write_ods_report(&wb, &|sheet: &Sheet, at| sheet.value(at).display().to_string()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let (back, report) = read_ods(&bytes).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let (was, now) = (&wb.sheets[0], &back.sheets[0]);
    assert_eq!(now.merges, was.merges);
    for (row, col) in [(0, 0), (0, 1), (1, 2), (2, 0), (4, 0), (1, 1)] {
        assert_eq!(now.value(at(row, col)), was.value(at(row, col)), "{row} {col}");
    }
    let formula_of = |sheet: &Sheet, row| sheet.cell(at(row, 0)).and_then(|c| c.formula.as_ref()).map(|f| f.text.to_string());
    assert_eq!(formula_of(now, 2), formula_of(was, 2));
    assert!(back.styles.get(now.style_id(at(0, 1))).font.bold);
    assert_eq!(now.shapes.iter().map(|s| (s.anchor.cell, s.anchor.dx.round(), s.anchor.dy.round())).collect::<Vec<_>>(), [(at(1, 1), 2.0, 3.0)]);
    // A note there is shown nowhere, and the file has no place for it.
    let mut noted = wb.clone();
    let note = Comment {
        uid: Default::default(),
        author: "Ana".into(),
        text: "a".into(),
        replies: vec![],
        other_threads: vec![],
        threaded: false,
        resolved: false,
        visible: false,
        dates: vec![],
        note_box: None,
        preserved_note_text: None,
    };
    Arc::make_mut(&mut noted.sheets[0]).comments.insert(at(1, 1), note);
    let (_, warnings) = write_ods_report(&noted, &|sheet: &Sheet, at| sheet.value(at).display().to_string()).unwrap();
    assert!(warnings.join(" ").contains("notes and links under merged cells"), "{warnings:?}");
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
pub(super) fn soffice(scratch: &Path, ext: &str, input: &Path) -> Option<PathBuf> {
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
    let _profile = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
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
            let got = converted.sheets[i].cells.get(addr);
            let value = got.map_or(Value::Empty, |c| c.value.clone());
            assert!(same_value(&cell.value, &value), "LibreOffice read sheet {i} {addr:?} as {value:?}, wrote {:?}", cell.value);
            // LibreOffice spells some functions with the `_xlfn.` prefix of the XLSX file.
            let spelled = formula_text(got).map(|f| f.replace("_xlfn.", ""));
            assert_eq!(formula_text(Some(cell)), spelled, "sheet {i} {addr:?}: the formula after LibreOffice");
            // LibreOffice escapes the separators of a date code and may write it in capitals: the
            // same format, so both sides lose their escapes and case before the comparison.
            let plain = |code: &str| code.replace('\\', "").to_ascii_lowercase();
            let format = plain(wb.styles.get(cell.style).num_fmt.as_str());
            // A General cell is not compared: LibreOffice gives a boolean its own format.
            let after = got.map(|c| plain(converted.styles.get(c.style).num_fmt.as_str()));
            if format != "general" {
                assert_eq!(after.as_deref(), Some(format.as_str()), "sheet {i} {addr:?}: the number format after LibreOffice");
            }
        }
    }
    let dialect = dialect_fixture();
    let back = through_libreoffice(&scratch, "dialect", &dialect);
    for (addr, cell) in dialect.sheets[0].cells.iter() {
        // The value of a matrix member (D2) is in LibreOffice's XLSX, but read_xlsx keeps none for it;
        // the writer spells it as LibreOffice does in ODS (a plain cell with its value).
        if addr == at(1, 3) {
            continue;
        }
        let got = back.sheets[0].cells.get(addr).map_or(Value::Empty, |c| c.value.clone());
        assert!(same_value(&cell.value, &got), "dialect {addr:?}: LibreOffice gives {got:?}, wrote {:?}", cell.value);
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

#[test]
fn the_package_has_mimetype_first_and_stored() {
    let bytes = write_ods(&fixture()).expect("written");
    // A local file header: the name `mimetype` (eight bytes) at 30, and method 0, which is stored.
    assert!(bytes.starts_with(b"PK\x03\x04"), "a zip file");
    assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 0, "the mimetype entry is stored");
    assert_eq!(&bytes[30..38], b"mimetype", "the mimetype entry is the first");
}

#[test]
fn a_million_equal_rows_are_one_element() {
    let mut wb = Workbook::new();
    let mut s = Sheet::new("Tall");
    for row in 0..1_000_000u32 {
        s.rows.insert(row, LineInfo { size: Some(20.0), custom: true, ..Default::default() });
    }
    wb.sheets.clear();
    wb.sheets.push(Arc::new(s));
    let bytes = write_ods(&wb).expect("written");
    let mut package = craft_odf::Package::open(&bytes, &craft_odf::Limits::DEFAULT).expect("a package");
    let content = package.read("content.xml").expect("read").expect("content.xml");
    let text = String::from_utf8_lossy(&content);
    assert_eq!(text.matches("<table:table-row").count(), 2, "one row element, and one for the rows below, which are not as tall");
    assert!(text.contains("table:number-rows-repeated=\"1000000\""), "the run is counted");
    assert!(content.len() < 4_096, "{} bytes for a million rows", content.len());
}

#[test]
fn a_run_of_equal_rows_reads_back_row_by_row() {
    let mut wb = Workbook::new();
    let mut s = Sheet::new("Runs");
    for row in 2..6u32 {
        s.rows.insert(row, LineInfo { size: Some(30.0), custom: true, ..Default::default() });
    }
    put(&mut s, 6, 0, Value::Number(1.0), StyleId::DEFAULT);
    wb.sheets.clear();
    wb.sheets.push(Arc::new(s));
    let (back, _) = read_ods(&write_ods(&wb).expect("written")).expect("reads back");
    for row in 2..6u32 {
        let size = back.sheets[0].rows.get(&row).and_then(|l| l.size).expect("the row has its height");
        assert!((size - 30.0).abs() < 0.01, "row {row} is {size} px");
    }
    assert_eq!(back.sheets[0].cells.get(at(6, 0)).map(|c| c.value.clone()), Some(Value::Number(1.0)));
}

/// Two rows with the same formula text are not one repeated row: the copies of a repeated row move its
/// relative references.
#[test]
fn equal_formulas_in_two_rows_keep_their_references() {
    let mut s = Sheet::new("Sheet1");
    for row in 0..3 {
        put(&mut s, row, 0, Value::Number(f64::from(row + 1)), StyleId::DEFAULT);
    }
    formula(&mut s, 4, 0, "=SUM(A1:A3)", Value::Number(6.0));
    formula(&mut s, 5, 0, "=SUM(A1:A3)", Value::Number(6.0));
    let mut wb = Workbook::new();
    wb.sheets.clear();
    wb.sheets.push(Arc::new(s));
    let (back, _) = read_ods(&write_ods(&wb).expect("written")).expect("reads back");
    for row in [4, 5] {
        assert_eq!(formula_text(back.sheets[0].cells.get(at(row, 0))).as_deref(), Some("SUM(A1:A3)"), "row {row}");
    }
}

/// Constructs whose spelling differs between programs: a function newer than the OpenFormula
/// list, a matrix formula, and a name that belongs to one sheet.
fn dialect_fixture() -> Workbook {
    let mut wb = Workbook::new();
    let mut s = Sheet::new("Calc");
    put(&mut s, 0, 0, Value::Number(2.0), StyleId::DEFAULT);
    put(&mut s, 1, 0, Value::Number(3.0), StyleId::DEFAULT);
    formula(&mut s, 0, 1, "=CONCAT(\"a\",\"b\")", Value::text("ab"));
    formula(&mut s, 0, 2, "=IFS(A1>1,\"big\",TRUE,\"small\")", Value::text("big"));
    formula(&mut s, 1, 1, "=Local*10", Value::Number(30.0));
    let mut matrix = Formula::new("=A1:A2*2");
    matrix.array = Some(RangeRef::new(at(0, 3), at(1, 3)));
    let mut cell = Cell::formula(matrix);
    cell.value = Value::Number(4.0);
    s.cells.set(at(0, 3), cell);
    put(&mut s, 1, 3, Value::Number(6.0), StyleId::DEFAULT);
    wb.sheets.clear();
    wb.sheets.push(Arc::new(s));
    wb.names.push(DefinedName { name: "Local".into(), scope: Some(0), formula: "Calc!$A$2".into(), comment: String::new(), hidden: false });
    wb
}

/// Writes `wb` into the scratch folder as `name.ods`, has LibreOffice convert it to XLSX and reads
/// the result back.
pub(super) fn through_libreoffice(scratch: &Path, name: &str, wb: &Workbook) -> Workbook {
    let written = scratch.join(format!("{name}.ods"));
    fs::write(&written, write_ods(wb).expect("written")).expect("the scratch file is written");
    let xlsx = soffice(scratch, "xlsx", &written).expect("soffice converts the written file to xlsx");
    read_xlsx(&fs::read(&xlsx).expect("the xlsx")).expect("the xlsx reads").0
}

#[test]
fn settings_the_file_cannot_hold_are_named_in_the_warnings() {
    use gridcraft_model::Orientation;
    let mut wb = Workbook::new();
    {
        let sheet = wb.sheet_mut(0).unwrap();
        sheet.print.orientation = Orientation::Landscape;
        sheet.print.draft = true;
        sheet.show_formulas = true;
    }
    let (_, warnings) = write_ods_report(&wb, &|_, _| String::new()).unwrap();
    let text = warnings.join("\n");
    // Landscape is written now; draft printing has no place in the file and is named.
    assert!(!text.contains("print settings"), "{text}");
    assert!(text.contains("draft printing"), "{text}");
    assert!(text.contains("show formulas"), "{text}");
    // A workbook with the default settings reports nothing.
    let (_, none) = write_ods_report(&Workbook::new(), &|_, _| String::new()).unwrap();
    assert!(none.is_empty(), "{none:?}");
}

/// An OpenDocument spreadsheet template (`.ots`) has the same parts with its own media type, and
/// reads like the spreadsheet it is based on.
#[test]
fn a_template_reads_like_the_spreadsheet_it_is_based_on() {
    let wb = fixture();
    let ods = write_ods(&wb).expect("written");
    let mut package = craft_odf::Package::open(&ods, &craft_odf::Limits::DEFAULT).expect("the written file opens");
    let mut template = craft_odf::PackageWriter::new("application/vnd.oasis.opendocument.spreadsheet-template");
    for name in ["content.xml", "styles.xml", "settings.xml", "meta.xml"] {
        let data = package.read(name).expect("the part reads").expect("the part is there");
        template.file(name, "text/xml", &data);
    }
    let bytes = template.finish().expect("the template is written");
    assert_eq!(crate::sniff(&bytes), crate::Format::Ods);
    let (back, _) = read_ods(&bytes).expect("the template reads");
    assert_eq!(back.sheets.len(), wb.sheets.len());
    let (a, b) = (wb.sheet(0).expect("a sheet").value(at(0, 0)), back.sheet(0).expect("a sheet").value(at(0, 0)));
    assert!(same_value(&a, &b), "{a:?} vs {b:?}");
}

/// A workbook with the formulas the Excel 2010+ names and their classic or core-ODF neighbours are written with.
fn microsoft_names_fixture() -> Workbook {
    let mut s = Sheet::new("Sheet1");
    put(&mut s, 0, 0, Value::Number(1.0), StyleId::DEFAULT);
    formula(&mut s, 0, 1, "=STDEV.S(A1:A1)", Value::Number(0.0));
    formula(&mut s, 1, 1, "=IFS(A1>0,\"big\",TRUE,\"small\")", Value::text("big"));
    formula(&mut s, 2, 1, "=IFNA(A1,2)", Value::Number(1.0));
    formula(&mut s, 3, 1, "=BITAND(6,3)", Value::Number(2.0));
    formula(&mut s, 4, 1, "=SUM(A1:A1)", Value::Number(1.0));
    formula(&mut s, 5, 1, "=ISO.CEILING(2.5)", Value::Number(3.0));
    formula(&mut s, 6, 1, "=WORKDAY.INTL(DATE(2024,1,1),5)", Value::Number(45299.0));
    formula(&mut s, 7, 1, "=NETWORKDAYS.INTL(DATE(2024,1,1),DATE(2024,1,10))", Value::Number(7.0));
    formula(&mut s, 8, 1, "=BAHTTEXT(1)", Value::text("x"));
    let mut wb = Workbook::new();
    wb.sheets.clear();
    wb.sheets.push(Arc::new(s));
    wb
}

/// The Excel 2010+ functions are written with LibreOffice's `COM.MICROSOFT.` prefix, the spelling it
/// reads them under. The functions it reads plain (`IFNA`, `BITAND`, `SUM`) keep their spelling, since the
/// prefix would break them, and the reader takes the prefix off again.
#[test]
fn excel_2010_functions_are_written_with_the_prefix_libreoffice_reads() {
    let wb = microsoft_names_fixture();
    let bytes = write_ods(&wb).expect("written");
    let mut package = craft_odf::Package::open(&bytes, &craft_odf::Limits::DEFAULT).expect("a package");
    let content = String::from_utf8(package.read("content.xml").expect("read").expect("content.xml")).expect("UTF-8");
    for want in [
        "of:=COM.MICROSOFT.STDEV.S(",
        "of:=COM.MICROSOFT.IFS(",
        "of:=IFNA(",
        "of:=BITAND(",
        "of:=SUM(",
        // The four names that were written plain before, which LibreOffice reads only with the prefix.
        "of:=COM.MICROSOFT.ISO.CEILING(",
        "of:=COM.MICROSOFT.WORKDAY.INTL(",
        "of:=COM.MICROSOFT.NETWORKDAYS.INTL(",
        "of:=COM.MICROSOFT.BAHTTEXT(",
    ] {
        assert!(content.contains(want), "{want} is in content.xml: {content}");
    }
    assert!(!content.contains("COM.MICROSOFT.IFNA(") && !content.contains("COM.MICROSOFT.BITAND("), "plain names stay plain");
    let (back, _) = read_ods(&bytes).expect("reads back");
    assert_eq!(formula_text(back.sheets[0].cells.get(at(0, 1))).as_deref(), Some("STDEV.S(A1:A1)"));
    // A TRUE constant is written as TRUE() and read back as the constant, so the text does not change.
    assert_eq!(formula_text(back.sheets[0].cells.get(at(1, 1))).as_deref(), Some("IFS(A1>0,\"big\",TRUE,\"small\")"));
    assert_eq!(formula_text(back.sheets[0].cells.get(at(5, 1))).as_deref(), Some("ISO.CEILING(2.5)"));
}

/// The functions LibreOffice does not know under any spelling are written as they are, and the save names them
/// once: at most ten names, then how many more there are. A function it knows is not named.
#[test]
fn a_function_libreoffice_does_not_know_is_named_once_by_the_save() {
    let names = [
        "CUBESET",
        "CUBEVALUE",
        "PERCENTOF",
        "REGEXTEST",
        "REGEXEXTRACT",
        "GROUPBY",
        "PIVOTBY",
        "USDOLLAR",
        "VALUETOTEXT",
        "ARRAYTOTEXT",
        "PHONETIC",
        "REGEXREPLACE",
    ];
    let mut s = Sheet::new("Sheet1");
    for (row, name) in names.iter().enumerate() {
        formula(&mut s, row as u32, 0, &format!("={name}(1)"), Value::Number(0.0));
    }
    formula(&mut s, names.len() as u32, 0, "=SUM(1,2)", Value::Number(3.0));
    let mut wb = Workbook::new();
    wb.sheets.clear();
    wb.sheets.push(Arc::new(s));
    let (bytes, warnings) = write_ods_report(&wb, &|_, _| String::new()).expect("the workbook is written");
    let named: Vec<&String> = warnings.iter().filter(|w| w.contains("does not know")).collect();
    assert_eq!(
        named,
        [&"formulas call functions that LibreOffice does not know, and it shows #NAME? for them: ARRAYTOTEXT, CUBESET, CUBEVALUE, GROUPBY, PERCENTOF, PHONETIC, PIVOTBY, REGEXEXTRACT, REGEXREPLACE, REGEXTEST and 2 more".to_string()],
        "{warnings:?}"
    );
    let content = String::from_utf8(
        craft_odf::Package::open(&bytes, &craft_odf::Limits::DEFAULT).expect("a package").read("content.xml").expect("read").expect("content.xml"),
    )
    .expect("UTF-8");
    assert!(content.contains("of:=PERCENTOF(1)"), "the formula is written as it is");
}

/// The text of `content.xml` of the workbook's file, and the workbook the file reads back as.
fn written_and_read(wb: &Workbook) -> (String, Workbook) {
    let bytes = write_ods(wb).expect("written");
    let mut package = craft_odf::Package::open(&bytes, &craft_odf::Limits::DEFAULT).expect("a package");
    let content = String::from_utf8(package.read("content.xml").expect("read").expect("content.xml")).expect("UTF-8");
    (content, read_ods(&bytes).expect("reads back").0)
}

/// Excel's functions that go by another name in an OpenDocument file, or whose name means another function
/// there, are written under the name LibreOffice gives them, and read back as they were.
#[test]
fn functions_with_another_name_in_an_opendocument_file_keep_their_meaning() {
    let names = [
        ("CEILING(A1,2)", "COM.MICROSOFT.CEILING([.A1];2)"),
        ("FLOOR(A1,2)", "COM.MICROSOFT.FLOOR([.A1];2)"),
        ("CHIDIST(A1,5)", "LEGACY.CHIDIST([.A1];5)"),
        ("CHIINV(A1,5)", "LEGACY.CHIINV([.A1];5)"),
        ("CHITEST(A1:A2,B1:B2)", "LEGACY.CHITEST([.A1:.A2];[.B1:.B2])"),
        ("FDIST(A1,5,7)", "LEGACY.FDIST([.A1];5;7)"),
        ("FINV(A1,5,7)", "LEGACY.FINV([.A1];5;7)"),
        ("F.DIST(A1,5,7,TRUE)", "COM.MICROSOFT.F.DIST([.A1];5;7;TRUE())"),
        ("NORMSDIST(A1)", "LEGACY.NORMSDIST([.A1])"),
        ("NORMSINV(A1)", "LEGACY.NORMSINV([.A1])"),
        ("TDIST(A1,5,2)", "LEGACY.TDIST([.A1];5;2)"),
        ("SKEW.P(A1:A2)", "SKEWP([.A1:.A2])"),
        ("FORMULATEXT(A1)", "FORMULA([.A1])"),
        ("ORG.LIBREOFFICE.REGEX(A1,\"b\")", "ORG.LIBREOFFICE.REGEX([.A1];&quot;b&quot;)"),
    ];
    let mut s = Sheet::new("Sheet1");
    for (row, (excel, _)) in names.iter().enumerate() {
        formula(&mut s, row as u32, 4, &format!("={excel}"), Value::Number(0.0));
    }
    let mut wb = Workbook::new();
    wb.sheets.clear();
    wb.sheets.push(Arc::new(s));
    let (content, back) = written_and_read(&wb);
    for (row, (excel, open)) in names.iter().enumerate() {
        assert!(content.contains(&format!("\"of:={open}\"")), "{open} is in {content}");
        assert_eq!(formula_text(back.sheets[0].cells.get(at(row as u32, 4))).as_deref(), Some(*excel));
    }
}

/// A formula that fills several cells stands in a matrix of its size, with the values of the other cells beside
/// it; one that takes an array and gives one value stands in a matrix of one cell; the `@` a formula outside a
/// matrix implies is left out, and comes back when the file is read.
#[test]
fn arrays_stand_in_matrices_and_single_values_outside() {
    let mut s = Sheet::new("Sheet1");
    for row in 0..3 {
        put(&mut s, row, 0, Value::Number(f64::from(row + 1)), StyleId::DEFAULT);
    }
    formula(&mut s, 0, 2, "=A1:A3*2", Value::Number(2.0));
    s.spill_ranges.insert(at(0, 2), RangeRef::new(at(0, 2), at(2, 2)));
    s.spill.insert(at(1, 2), Value::Number(4.0));
    s.spill.insert(at(2, 2), Value::Number(6.0));
    formula(&mut s, 0, 4, "=SUM(A1:A3*2)", Value::Number(12.0));
    formula(&mut s, 1, 4, "=@A1:A3*2", Value::Number(4.0));
    formula(&mut s, 2, 4, "=SUMPRODUCT(IF(A1:A3>1,1,0))", Value::Number(2.0));
    formula(&mut s, 0, 5, "=MATCH(1,(A1:A3=2)*1,0)", Value::Number(2.0));
    formula(&mut s, 1, 5, "=SUM(C1#)", Value::Number(12.0));
    formula(&mut s, 2, 5, "=SUM(@A1:A3*A1:A3)", Value::Number(18.0));
    let mut wb = Workbook::new();
    wb.sheets.clear();
    wb.sheets.push(Arc::new(s));
    let (content, back) = written_and_read(&wb);
    let matrix = |cols: u32, rows: u32| format!(" table:number-matrix-columns-spanned=\"{cols}\" table:number-matrix-rows-spanned=\"{rows}\"");
    for (text, size) in [
        ("[.A1:.A3]*2", matrix(1, 3)),
        ("SUM([.A1:.A3]*2)", matrix(1, 1)),
        // LibreOffice takes the arrays of these two outside a matrix as well.
        ("SUMPRODUCT(IF([.A1:.A3]&gt;1;1;0))", String::new()),
        ("MATCH(1;([.A1:.A3]=2)*1;0)", String::new()),
        ("SUM([.C1:.C3])", String::new()),
        ("SUM([.A3]*[.A1:.A3])", matrix(1, 1)),
    ] {
        assert!(content.contains(&format!("table:formula=\"of:={text}\"{size} office:value-type")), "{text}{size} is in {content}");
    }
    // The formula with an `@` is the first one's text outside a matrix.
    assert!(content.contains("table:formula=\"of:=[.A1:.A3]*2\" office:value-type=\"float\" office:value=\"4\""), "{content}");
    // The other cells of the first formula hold their values in the file, and give way to it when it is read.
    assert_eq!(content.matches("office:value-type=\"float\" office:value=\"6\"").count(), 1, "{content}");
    let read = &back.sheets[0].cells;
    let anchor = read.get(at(0, 2)).and_then(|c| c.formula.as_deref()).expect("the matrix");
    assert_eq!(anchor.array, Some(RangeRef::new(at(0, 2), at(2, 2))));
    assert!(read.get(at(1, 2)).is_none() && read.get(at(2, 2)).is_none(), "nothing stands in the matrix's way");
    assert_eq!(formula_text(read.get(at(1, 4))).as_deref(), Some("@A1:A3*2"));
    assert_eq!(formula_text(read.get(at(2, 4))).as_deref(), Some("SUMPRODUCT(IF(A1:A3>1,1,0))"));
    assert_eq!(formula_text(read.get(at(0, 5))).as_deref(), Some("MATCH(1,(A1:A3=2)*1,0)"));
}

/// A formula with no room for the cells it fills is still one when the file is read: no matrix of one cell, which
/// would show its first value.
#[test]
fn a_formula_without_room_for_its_cells_stays_one() {
    let mut s = Sheet::new("Sheet1");
    put(&mut s, 0, 0, Value::Number(1.0), StyleId::DEFAULT);
    formula(&mut s, 0, 2, "=SEQUENCE(3,2)", Value::Error(CellError::Spill));
    put(&mut s, 1, 2, Value::Number(7.0), StyleId::DEFAULT);
    let mut wb = Workbook::new();
    wb.sheets.clear();
    wb.sheets.push(Arc::new(s));
    let (content, back) = written_and_read(&wb);
    assert!(content.contains("SEQUENCE(3;2)"), "{content}");
    let cell = back.sheets[0].cells.get(at(0, 2)).expect("the formula");
    assert_eq!((cell.formula.as_deref().and_then(|f| f.array), &cell.value), (None, &Value::Error(CellError::Spill)));
    assert_eq!(formula_text(Some(cell)).as_deref(), Some("SEQUENCE(3,2)"));
    assert_eq!(back.sheets[0].cells.get(at(1, 2)).map(|c| &c.value), Some(&Value::Number(7.0)));
}

/// LibreOffice recalculates the Excel 2010+ functions the writer wrote: its XLSX export spells each with
/// the `_xlfn.` prefix, which it does for the names it knows. Without the prefix every one is `#NAME?`.
#[test]
fn libreoffice_reads_the_excel_2010_functions_the_writer_wrote() {
    let Some(scratch) = scratch() else {
        eprintln!("skipped: GRIDCRAFT_ODS_SCRATCH is not set");
        return;
    };
    let _profile = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    let written = scratch.join("microsoft-names.ods");
    fs::write(&written, write_ods(&microsoft_names_fixture()).expect("written")).expect("the scratch file is written");
    let Some(xlsx) = soffice(&scratch, "xlsx", &written) else {
        eprintln!("skipped: soffice could not convert the written file to xlsx");
        return;
    };
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(fs::read(&xlsx).expect("the xlsx"))).expect("a ZIP package");
    let mut sheet = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("xl/worksheets/sheet1.xml").expect("sheet1"), &mut sheet).expect("UTF-8");
    assert!(sheet.contains("_xlfn.STDEV.S("), "STDEV.S is known to LibreOffice: {sheet}");
    assert!(sheet.contains("_xlfn.IFS("), "IFS is known to LibreOffice: {sheet}");
    assert!(!sheet.contains("<f aca=\"false\">IFNA("), "IFNA is not prefixed");
}

/// A control character in a formula, or in a formula's string value, is left out of its attribute and
/// counted, as one in the cell's text is: the character is counted in each of the three places it is written.
#[test]
fn control_characters_in_formula_attributes_are_counted_too() {
    let mut wb = Workbook::new();
    let mut s = Sheet::new("Sheet1");
    formula(&mut s, 0, 0, "=\"a\u{1}b\"", Value::text("a\u{1}b"));
    wb.sheets.clear();
    wb.sheets.push(Arc::new(s));
    let (bytes, warnings) = write_ods_report(&wb, &|sheet, at| match sheet.cells.get(at).map(|c| &c.value) {
        Some(Value::Text(t)) => t.to_string(),
        _ => String::new(),
    })
    .expect("written");
    assert!(warnings.iter().any(|w| w.starts_with("3 character(s)")), "the formula, its value and its text: {warnings:?}");
    let (back, _) = read_ods(&bytes).expect("reads back");
    assert_eq!(back.sheets[0].cells.get(at(0, 0)).map(|c| c.value.clone()), Some(Value::text("ab")));
}

/// ODS keeps a cell's line breaks as paragraphs, and they read back as line feeds. The carriage return of a
/// CRLF, or a lone CR, is not kept: ODF paragraphs collapse whitespace and XML reads a literal one as a line
/// feed. `a\r\nb\rc` reads back as `a\nb\nc`, and the save says so.
#[test]
fn carriage_returns_read_back_as_line_feeds_and_are_reported() {
    let mut wb = Workbook::new();
    let mut s = Sheet::new("Sheet1");
    put(&mut s, 0, 0, Value::text("a\r\nb\rc"), StyleId::DEFAULT);
    wb.sheets.clear();
    wb.sheets.push(Arc::new(s));
    let (bytes, warnings) = write_ods_report(&wb, &|sheet, at| match sheet.cells.get(at).map(|c| &c.value) {
        Some(Value::Text(t)) => t.to_string(),
        _ => String::new(),
    })
    .expect("written");
    let (back, _) = read_ods(&bytes).expect("reads back");
    assert_eq!(back.sheets[0].cells.get(at(0, 0)).map(|c| c.value.clone()), Some(Value::text("a\nb\nc")));
    assert!(warnings.iter().any(|w| w.contains("2 carriage return(s)")), "{warnings:?}");
}

/// A space at either end of a cell's text, a lone space and a run inside a text read back as they were
/// written. ODF readers drop a literal space at the edge of a paragraph, so the writer must not rely on one.
#[test]
fn edge_spaces_read_back_as_written() {
    let texts: [&str; 6] = [" one", "one ", " ", "  two  ", "a  b", "a\n  b"];
    let mut wb = Workbook::new();
    let mut s = Sheet::new("Sheet1");
    for (row, text) in texts.iter().copied().enumerate() {
        put(&mut s, row as u32, 0, Value::text(text), StyleId::DEFAULT);
    }
    wb.sheets.clear();
    wb.sheets.push(Arc::new(s));
    let (back, _) = read_ods(&write_ods(&wb).expect("written")).expect("reads back");
    for (row, text) in texts.iter().enumerate() {
        assert_eq!(back.sheets[0].cells.get(at(row as u32, 0)).map(|c| c.value.clone()), Some(Value::text(*text)), "row {row}");
    }
}

/// LibreOffice reads the edge spaces the writer wrote as they were written. Needs the scratch directory
/// (see `scratch`); without it the test says so and passes.
#[test]
fn libreoffice_reads_the_edge_spaces_the_writer_wrote() {
    let Some(scratch) = scratch() else {
        eprintln!("skipped: GRIDCRAFT_ODS_SCRATCH is not set");
        return;
    };
    let _profile = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    let texts: [&str; 5] = [" one", "one ", " ", "  two  ", "a  b"];
    let mut wb = Workbook::new();
    let mut s = Sheet::new("Sheet1");
    for (row, text) in texts.iter().copied().enumerate() {
        put(&mut s, row as u32, 0, Value::text(text), StyleId::DEFAULT);
    }
    wb.sheets.clear();
    wb.sheets.push(Arc::new(s));
    let written = scratch.join("edge-spaces.ods");
    fs::write(&written, write_ods(&wb).expect("written")).expect("the scratch file is written");
    let Some(csv) = soffice(&scratch, "csv", &written) else {
        eprintln!("skipped: soffice could not convert the written file to csv");
        return;
    };
    let lines: Vec<String> = fs::read_to_string(&csv).expect("the csv").lines().map(str::to_string).collect();
    for (row, text) in texts.iter().enumerate() {
        assert_eq!(lines.get(row).map(String::as_str), Some(*text), "LibreOffice reads row {row}");
    }
}

/// The characters of `runs` with their fonts, without line breaks (a line break is a paragraph in ODS, not text of a font).
fn chars_with_fonts(runs: &[RichRun]) -> Vec<(char, Option<Font>)> {
    runs.iter().flat_map(|r| r.text.chars().map(move |c| (c, r.font.clone()))).filter(|(c, _)| *c != '\n').collect()
}

/// A text cell whose parts have fonts of their own is written with a span per styled part, and reads back with the
/// fonts of its parts, character by character.
#[test]
fn rich_text_is_written_with_spans_and_read_back_with_the_fonts_of_its_parts() {
    let runs = vec![
        RichRun { text: "Bold".into(), font: Some(Font { name: "Arial".into(), size: 14.0, bold: true, auto_color: true, ..Font::default() }) },
        RichRun { text: " and ".into(), font: None },
        RichRun {
            text: "red\nline".into(),
            font: Some(Font { color: Color::Rgb(0xff0000), italic: true, vert: VertAlign::Superscript, ..Font::default() }),
        },
    ];
    let text = "Bold and red\nline";
    let mut s = Sheet::new("Sheet1");
    let mut cell = Cell::value(Value::text(text));
    cell.rich = RichText::from_runs(runs.clone());
    s.cells.set(at(0, 0), cell);
    let mut wb = Workbook::new();
    wb.sheets.clear();
    wb.sheets.push(Arc::new(s));
    let bytes = write_ods(&wb).expect("written");
    let mut package = craft_odf::Package::open(&bytes, &craft_odf::Limits::DEFAULT).expect("a package");
    let content = String::from_utf8(package.read("content.xml").expect("read").expect("content.xml")).expect("UTF-8");
    // "Bold", "red" and "line" (the line break after "red" is a paragraph): three styled parts.
    assert_eq!(content.matches("<text:span text:style-name=").count(), 3, "one span per styled part: {content}");
    let (back, _) = read_ods(&bytes).expect("reads back");
    let read = back.sheets[0].cells.get(at(0, 0)).expect("the cell");
    assert!(matches!(&read.value, Value::Text(t) if &**t == text), "the text is the same: {:?}", read.value);
    let got = read.rich_runs().expect("the runs are read back");
    assert_eq!(chars_with_fonts(got), chars_with_fonts(&runs));
}

/// A gradient fill is written as the colour it mixes to, the background of the cell, and the save names the gradient once.
#[test]
fn a_gradient_fill_is_written_as_the_colour_it_mixes_to_and_named_once() {
    let gradient = GradientFill::new(
        GradientKind::linear(90.0),
        vec![GradientStop::new(1.0, Color::Rgb(0x00ff00)), GradientStop::new(0.0, Color::Rgb(0xabcdef))],
    );
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let style = wb.styles.derive(StyleId::DEFAULT, |s| s.fill = Fill::gradient(gradient));
    let mut s = Sheet::new("Sheet1");
    put(&mut s, 0, 0, Value::text("gradient"), style);
    wb.sheets.push(Arc::new(s));
    let (bytes, warnings) = write_ods_report(&wb, &|_, _| String::new()).expect("the workbook is written");
    let mut package = craft_odf::Package::open(&bytes, &craft_odf::Limits::DEFAULT).expect("a package");
    let content = String::from_utf8(package.read("content.xml").expect("read").expect("content.xml")).expect("UTF-8");
    assert!(content.contains("fo:background-color=\"#56e678\""), "the background is halfway between the two colours: {content}");
    assert_eq!(warnings.iter().filter(|w| w.contains("gradient fills")).count(), 1, "named once: {warnings:?}");
}
