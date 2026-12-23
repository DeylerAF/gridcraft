//! A workbook the engine writes as XLSX is converted to ODS by LibreOffice, read back, and
//! compared with the original, cell by cell and structure by structure.
//!
//! Needs `soffice` on the PATH and the environment variable `GRIDCRAFT_ODS_SCRATCH`, a directory
//! for the files and LibreOffice's profile. Without either the test says so and passes.
//! Differences that GridCraft does not read yet are printed, not asserted.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::{
    CfOperator, CfRule, Color, CondFormat, DefinedName, ErrorStyle, Fill, Font, Formula, Hyperlink, LineInfo, NumFmt, Sheet, Style, StyleId,
    Validation, ValidationKind, Workbook,
};

use crate::{read_ods, write_xlsx};

fn at(row: u32, col: u32) -> CellRef {
    CellRef::new(row, col)
}

fn fixture() -> Workbook {
    let mut wb = Workbook::new();
    let bold = wb.styles.derive(StyleId::DEFAULT, |s| {
        s.font.bold = true;
        s.fill = Fill::solid(Color::Rgb(0xFFEE00));
    });
    let money = wb.styles.derive(StyleId::DEFAULT, |s| s.num_fmt = NumFmt::new("#,##0.00"));
    let unlocked = wb.styles.derive(StyleId::DEFAULT, |s| s.protection.locked = false);

    let mut s1 = Sheet::new("Sheet1");
    let put = |sheet: &mut Sheet, row: u32, col: u32, value: Value, style: StyleId| {
        sheet.cells.set(at(row, col), gridcraft_model::Cell { value, formula: None, style, py: None, rich: None });
    };
    for (col, title) in ["Item", "Price", "Qty", "Total"].into_iter().enumerate() {
        put(&mut s1, 0, col as u32, Value::text(title), bold);
    }
    for (i, (item, price, qty, total)) in [("North", 10.5, 2.0, 21.0), ("South", 4.25, 4.0, 17.0), ("East", 1.5, 10.0, 15.0)].into_iter().enumerate()
    {
        let row = i as u32 + 1;
        put(&mut s1, row, 0, Value::text(item), StyleId::DEFAULT);
        put(&mut s1, row, 1, Value::Number(price), money);
        put(&mut s1, row, 2, Value::Number(qty), StyleId::DEFAULT);
        let mut f = gridcraft_model::Cell::formula(Formula::new(&format!("=B{0}*C{0}", row + 1)));
        f.value = Value::Number(total);
        s1.cells.set(at(row, 3), f);
    }
    let mut cross = gridcraft_model::Cell::formula(Formula::new("='My Sheet'!A1&\"!\""));
    cross.value = Value::text("hello!");
    s1.cells.set(at(3, 4), cross);
    put(&mut s1, 4, 0, Value::text("hidden row"), StyleId::DEFAULT);
    put(&mut s1, 5, 0, Value::text("merged"), StyleId::DEFAULT);
    put(&mut s1, 6, 0, Value::text("free"), unlocked);
    s1.merges.push(RangeRef::new(at(5, 0), at(5, 1)));
    s1.cols.insert(0, LineInfo { size: Some(120.0), custom: true, ..Default::default() });
    s1.rows.insert(4, LineInfo { hidden: true, ..Default::default() });
    s1.freeze = Some((1, 1));
    s1.tab_color = Some(Color::Rgb(0x00AA00));
    s1.comments.insert(
        at(1, 0),
        gridcraft_model::Comment {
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
    s1.hyperlinks.insert(at(2, 0), Hyperlink { target: "https://example.com/x".into(), tooltip: None, external: true, auto_pasted: false });
    s1.cond_formats.push(CondFormat {
        ranges: vec![RangeRef::new(at(1, 3), at(3, 3))],
        rule: CfRule::CellIs {
            op: CfOperator::Equal,
            a: "17".into(),
            b: None,
            style: Box::new(Style { font: Font { bold: true, ..Font::default() }, ..Style::default() }),
        },
        priority: 1,
        stop_if_true: false,
    });
    s1.validations.push(Validation {
        ranges: vec![RangeRef::new(at(1, 2), at(3, 2))],
        kind: ValidationKind::Whole,
        op: CfOperator::Between,
        f1: "1".into(),
        f2: Some("100".into()),
        allow_blank: true,
        in_cell_dropdown: true,
        input_title: String::new(),
        input_message: String::new(),
        show_input: false,
        error_title: String::new(),
        error_message: String::new(),
        error_style: ErrorStyle::default(),
        show_error: true,
    });

    let mut s2 = Sheet::new("My Sheet");
    put(&mut s2, 0, 0, Value::text("hello"), StyleId::DEFAULT);
    put(&mut s2, 1, 0, Value::Number(5.0), StyleId::DEFAULT);

    wb.sheets.clear();
    wb.sheets.push(Arc::new(s1));
    wb.sheets.push(Arc::new(s2));
    wb.names.push(DefinedName { name: "Rate".into(), scope: None, formula: "Sheet1!$B$2".into(), comment: String::new(), hidden: false });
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

/// Whether LibreOffice gives back the conditional formats as they were written, up to the style it
/// adds: the ranges, the order, the stop flags and the rules must match exactly, and the style must
/// match once `libreoffice_style` has given it what LibreOffice writes.
fn same_conditional_formats(written: &[CondFormat], read: &[CondFormat]) -> bool {
    written.len() == read.len()
        && written.iter().zip(read).all(|(w, r)| {
            w.ranges == r.ranges && w.priority == r.priority && w.stop_if_true == r.stop_if_true && with_libreoffice_style(&w.rule) == r.rule
        })
}

/// The rule with the style LibreOffice would keep for it (`libreoffice_style`); a colour scale, data
/// bar or icon set has none.
fn with_libreoffice_style(rule: &CfRule) -> CfRule {
    let mut rule = rule.clone();
    match &mut rule {
        CfRule::CellIs { style, .. }
        | CfRule::Expression { style, .. }
        | CfRule::ContainsText { style, .. }
        | CfRule::NotContainsText { style, .. }
        | CfRule::BeginsWith { style, .. }
        | CfRule::EndsWith { style, .. }
        | CfRule::Blanks { style }
        | CfRule::NoBlanks { style }
        | CfRule::Errors { style }
        | CfRule::NoErrors { style }
        | CfRule::Duplicate { style }
        | CfRule::Unique { style }
        | CfRule::Top10 { style, .. }
        | CfRule::AboveAverage { style, .. }
        | CfRule::TimePeriod { style, .. } => **style = libreoffice_style(style),
        CfRule::ColorScale { .. } | CfRule::DataBar { .. } | CfRule::IconSet { .. } => {}
    }
    rule
}

/// The style of a conditional format as LibreOffice keeps it. Its conditional styles inherit the
/// document's `Default` cell style, which states black text and the font's name and size, so an
/// automatic text colour comes back as black, and a name or size that is the default counts as stated.
fn libreoffice_style(style: &Style) -> Style {
    let mut kept = style.clone();
    if kept.font.color == Color::Auto {
        kept.font.color = Color::Rgb(0);
    }
    if kept.font.name == Font::default().name {
        kept.dxf_stated.name = true;
    }
    if kept.font.size == Font::default().size {
        kept.dxf_stated.size = true;
    }
    kept
}

/// Converts `xlsx` to ODS with LibreOffice and returns the ODS bytes, or `None` when it fails.
fn convert(scratch: &Path, xlsx: &[u8]) -> Option<Vec<u8>> {
    let out = scratch.join("out");
    fs::create_dir_all(&out).ok()?;
    let input = scratch.join("roundtrip.xlsx");
    fs::write(&input, xlsx).ok()?;
    let status = Command::new("soffice")
        .arg(format!("-env:UserInstallation=file://{}", scratch.join("profile").display()))
        .args(["--headless", "--convert-to", "ods", "--outdir"])
        .arg(&out)
        .arg(&input)
        .status()
        .ok()?;
    if !status.success() {
        return None;
    }
    fs::read(out.join("roundtrip.ods")).ok()
}

#[allow(clippy::cognitive_complexity)]
#[test]
fn libreoffice_round_trip_keeps_the_workbook_it_was_written_from() {
    let Some(scratch) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(PathBuf::from) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH to a directory to run the LibreOffice round trip");
        return;
    };
    if Command::new("soffice").arg("--version").output().is_err() {
        eprintln!("skipped: soffice is not on the PATH");
        return;
    }
    let _profile = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    let orig = fixture();
    let xlsx = write_xlsx(&orig).expect("the fixture is written as XLSX");
    let ods = convert(&scratch, &xlsx).expect("LibreOffice converts the XLSX to ODS");
    let (back, report) = read_ods(&ods).expect("the ODS reads");

    let mut core: Vec<String> = Vec::new();
    let mut known: Vec<String> = Vec::new();
    for (i, sheet) in orig.sheets.iter().enumerate() {
        let got = &back.sheets[i];
        if sheet.name != got.name {
            core.push(format!("sheet {i}: name {:?} became {:?}", sheet.name, got.name));
        }
        for (addr, cell) in sheet.cells.iter() {
            let want = orig.sheets[i].value(addr);
            let have = got.value(addr);
            if !same_value(&want, &have) {
                core.push(format!("{} {:?}: value {want:?} became {have:?}", sheet.name, addr));
            }
            if let Some(f) = &cell.formula {
                match got.cell(addr).and_then(|c| c.formula.as_deref()) {
                    Some(g) if formula_text(&g.text) == formula_text(&f.text) => {}
                    Some(g) => core.push(format!("{} {:?}: formula {} became {}", sheet.name, addr, f.text, g.text)),
                    None => core.push(format!("{} {:?}: formula {} was lost", sheet.name, addr, f.text)),
                }
            }
            let (ws, gs) = (orig.styles.get(cell.style), got.cell(addr).map(|c| back.styles.get(c.style)));
            if let Some(gs) = gs {
                if ws.num_fmt.as_str() != gs.num_fmt.as_str() {
                    core.push(format!("{} {:?}: number format {:?} became {:?}", sheet.name, addr, ws.num_fmt.as_str(), gs.num_fmt.as_str()));
                }
                if ws.font.bold != gs.font.bold {
                    core.push(format!("{} {:?}: bold changed", sheet.name, addr));
                }
                if ws.fill != gs.fill {
                    core.push(format!("{} {:?}: fill {:?} became {:?}", sheet.name, addr, ws.fill, gs.fill));
                }
                if ws.protection.locked != gs.protection.locked {
                    core.push(format!("{} {:?}: locked {} became {}", sheet.name, addr, ws.protection.locked, gs.protection.locked));
                }
            }
        }
        let mut merges = sheet.merges.clone();
        let mut got_merges = got.merges.clone();
        merges.sort_by_key(|r| (r.start, r.end));
        got_merges.sort_by_key(|r| (r.start, r.end));
        if merges != got_merges {
            core.push(format!("sheet {i}: merges {merges:?} became {got_merges:?}"));
        }
        // LibreOffice works a column width out again from the character width the XLSX gives, and
        // writes a width for every column: both are its doing, not the ODS reader's.
        let (w, gw) = (sheet.cols.get(&0).and_then(|l| l.size), got.cols.get(&0).and_then(|l| l.size));
        if let Some(w) = w {
            if gw.is_none_or(|g| (g - w).abs() > 1.0) {
                known.push(format!("sheet {i}: column A width {w} px became {gw:?} px (LibreOffice recomputes widths from the XLSX)"));
            }
        } else if let Some(g) = gw {
            known.push(format!("sheet {i}: column A has no width in the XLSX; LibreOffice wrote {g} px for it"));
        }
        for (row, line) in &sheet.rows {
            if line.hidden && got.rows.get(row).is_none_or(|g| !g.hidden) {
                core.push(format!("sheet {i}: row {} is no longer hidden", row + 1));
            }
        }
        // A headless conversion writes no view settings, so the freeze cannot come back from it.
        if sheet.freeze != got.freeze {
            known.push(format!("sheet {i}: freeze {:?} became {:?} (headless LibreOffice writes no view settings)", sheet.freeze, got.freeze));
        }
        if sheet.tab_color != got.tab_color {
            core.push(format!("sheet {i}: tab colour {:?} became {:?}", sheet.tab_color, got.tab_color));
        }
        for (addr, comment) in &sheet.comments {
            match got.comments.get(addr) {
                Some(g) if g.text == comment.text && g.author == comment.author => {}
                Some(g) => {
                    core.push(format!("sheet {i} {addr:?}: note {:?} by {:?} became {:?} by {:?}", comment.text, comment.author, g.text, g.author))
                }
                None => core.push(format!("sheet {i} {addr:?}: note was lost")),
            }
        }
        for (addr, link) in &sheet.hyperlinks {
            match got.hyperlinks.get(addr) {
                Some(g) if g.target == link.target => {}
                Some(g) => core.push(format!("sheet {i} {addr:?}: link {} became {}", link.target, g.target)),
                None => core.push(format!("sheet {i} {addr:?}: link was lost")),
            }
        }
        if !same_conditional_formats(&sheet.cond_formats, &got.cond_formats) {
            core.push(format!(
                "sheet {i}: {} conditional formats written, {} read back, and they differ",
                sheet.cond_formats.len(),
                got.cond_formats.len()
            ));
        }
        if sheet.validations.len() != got.validations.len() {
            known.push(format!("sheet {i}: {} validations, {} read back (not read yet)", sheet.validations.len(), got.validations.len()));
        }
    }
    match back.names.iter().find(|n| n.name == "Rate") {
        Some(n) if n.formula.contains("$B$2") => {}
        Some(n) => core.push(format!("name Rate: formula Sheet1!$B$2 became {}", n.formula)),
        None => core.push("name Rate was lost".into()),
    }
    for line in &known {
        eprintln!("KNOWN DIFFERENCE: {line}");
    }
    for line in &core {
        eprintln!("DIFFERENCE: {line}");
    }
    eprintln!("reader warnings: {:?}", report.warnings);
    assert!(core.is_empty(), "{} differences: {core:#?}", core.len());
}
