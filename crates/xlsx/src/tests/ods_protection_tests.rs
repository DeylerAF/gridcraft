//! The protection of sheets and of cells in an OpenDocument spreadsheet: the operations a protected
//! sheet allows (`loext:table-protection`), what the file has no place for (named in the warnings),
//! and the cell protection states. The LibreOffice part needs `GRIDCRAFT_ODS_SCRATCH` (see
//! `ods_write_tests`) and says so when it is unset.

use std::fs;
use std::path::PathBuf;

use gridcraft_core::{CellRef, Value};
use gridcraft_model::style::Protection;
use gridcraft_model::{Cell, Sheet, SheetProtection, StyleId, Workbook};

use super::ods_write_tests::soffice;
use crate::{read_ods, write_ods_report};

fn no_text(_: &Sheet, _: CellRef) -> String {
    String::new()
}

fn at(col: u32) -> CellRef {
    CellRef::new(0, col)
}

/// Writes `wb`, reads it back and returns the read workbook with the writer's warnings.
fn round_trip(wb: &Workbook) -> (Workbook, Vec<String>) {
    let (bytes, warnings) = write_ods_report(wb, &no_text).expect("the workbook is written");
    let (back, report) = read_ods(&bytes).expect("the file reads back");
    assert!(report.warnings.is_empty(), "the reader warns about its own file: {:?}", report.warnings);
    (back, warnings)
}

#[test]
fn the_operations_a_protected_sheet_allows_read_back() {
    let mut wb = Workbook::new();
    wb.sheet_mut(0).unwrap().protection = Some(SheetProtection {
        select_locked: false,
        select_unlocked: true,
        insert_rows: true,
        delete_columns: true,
        autofilter: true,
        ..Default::default()
    });
    let (back, warnings) = round_trip(&wb);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(back.sheets[0].protection, wb.sheets[0].protection);
}

#[test]
fn every_operation_the_file_holds_reads_back() {
    let mut wb = Workbook::new();
    wb.sheet_mut(0).unwrap().protection = Some(SheetProtection {
        select_locked: true,
        select_unlocked: true,
        insert_columns: true,
        insert_rows: true,
        delete_columns: true,
        delete_rows: true,
        autofilter: true,
        ..Default::default()
    });
    let (back, warnings) = round_trip(&wb);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(back.sheets[0].protection, wb.sheets[0].protection);
}

#[test]
fn a_protected_sheet_that_allows_nothing_reads_back_protected() {
    let mut wb = Workbook::new();
    wb.sheet_mut(0).unwrap().protection = Some(SheetProtection::default());
    let (back, warnings) = round_trip(&wb);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(back.sheets[0].protection, Some(SheetProtection::default()));
}

#[test]
fn the_password_and_the_operations_the_file_cannot_hold_are_named() {
    let mut wb = Workbook::new();
    wb.sheet_mut(0).unwrap().protection =
        Some(SheetProtection { legacy_password_hash: Some(7), format_cells: true, sort: true, ..Default::default() });
    let (_, warnings) = write_ods_report(&wb, &no_text).expect("the workbook is written");
    let text = warnings.join("\n");
    assert!(text.contains("the password of the sheet protection"), "{text}");
    assert!(text.contains("the sheet protection of formatting, sorting, hyperlinks, objects and scenarios"), "{text}");
}

#[test]
fn the_cell_protection_states_read_back() {
    let mut wb = Workbook::new();
    let locked = StyleId::DEFAULT;
    let unlocked = wb.styles.derive(StyleId::DEFAULT, |s| s.protection = Protection { locked: false, hidden: false });
    let formula_hidden = wb.styles.derive(StyleId::DEFAULT, |s| s.protection = Protection { locked: false, hidden: true });
    let hidden = wb.styles.derive(StyleId::DEFAULT, |s| s.protection = Protection { locked: true, hidden: true });
    let sheet = wb.sheet_mut(0).unwrap();
    for (col, style) in [locked, unlocked, formula_hidden, hidden].into_iter().enumerate() {
        let mut cell = Cell::value(Value::Number(col as f64));
        cell.style = style;
        sheet.cells.set(at(col as u32), cell);
    }
    let (back, warnings) = round_trip(&wb);
    assert!(warnings.is_empty(), "{warnings:?}");
    for col in 0..4u32 {
        let original = wb.styles.get(wb.sheets[0].cell(at(col)).unwrap().style).protection;
        let read = back.styles.get(back.sheets[0].cell(at(col)).unwrap().style).protection;
        assert_eq!(read, original, "the protection of cell {col}");
    }
}

/// LibreOffice reads the sheet's operations and the cell states that the writer gives it, and its own
/// ODS export keeps them.
#[test]
fn libreoffice_keeps_the_sheet_operations_and_the_cell_protection() {
    let Some(scratch) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(PathBuf::from) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH to a directory to run the LibreOffice conversion");
        return;
    };
    let _profile = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(&scratch).expect("the scratch folder is made");
    let mut wb = Workbook::new();
    let formula_hidden = wb.styles.derive(StyleId::DEFAULT, |s| s.protection = Protection { locked: false, hidden: true });
    let sheet = wb.sheet_mut(0).unwrap();
    sheet.protection = Some(SheetProtection {
        select_locked: false,
        select_unlocked: true,
        insert_rows: true,
        delete_columns: true,
        autofilter: true,
        ..Default::default()
    });
    let mut cell = Cell::value(Value::Number(1.0));
    cell.style = formula_hidden;
    sheet.cells.set(at(0), cell);
    let written = scratch.join("protection.ods");
    fs::write(&written, crate::write_ods(&wb).expect("the workbook is written")).expect("the ODS file is written");
    let converted = soffice(&scratch, "ods", &written).expect("LibreOffice converts the file to ODS");
    let (back, _) = read_ods(&fs::read(&converted).expect("the converted file")).expect("the converted file reads");
    assert_eq!(back.sheets[0].protection, wb.sheets[0].protection, "LibreOffice keeps the sheet operations");
    let read = back.styles.get(back.sheets[0].cell(at(0)).unwrap().style).protection;
    assert_eq!(read, Protection { locked: false, hidden: true }, "LibreOffice keeps the formula hidden on an unlocked cell");
}

#[test]
fn the_workbook_structure_protection_is_written_and_read_back() {
    let mut wb = Workbook::new();
    wb.protected_structure = true;
    let (back, warnings) = round_trip(&wb);
    assert!(back.protected_structure, "the structure protection reads back");
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn a_structure_password_is_named_as_lost_and_the_protection_is_still_written() {
    let mut wb = Workbook::new();
    wb.protected_structure = true;
    wb.structure_password = Some(gridcraft_model::PasswordHash::new_sha256_digest("secret"));
    let (back, warnings) = round_trip(&wb);
    assert!(back.protected_structure);
    assert!(back.structure_password.is_none(), "the file has no place for the password");
    assert!(warnings.iter().any(|w| w.contains("the password of the workbook's structure protection")), "{warnings:?}");
}

#[test]
fn libreoffice_reads_the_structure_protection_the_writer_gives_it() {
    let Some(scratch) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(|d| PathBuf::from(d).join("structure")) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH to a directory to run the LibreOffice conversion");
        return;
    };
    let _profile = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(&scratch).expect("the scratch folder is made");
    let mut wb = Workbook::new();
    wb.protected_structure = true;
    let written = scratch.join("structure.ods");
    fs::write(&written, crate::write_ods(&wb).expect("the workbook is written")).expect("the ODS file is written");
    let converted = soffice(&scratch, "ods", &written).expect("LibreOffice converts the file to ODS");
    let (back, _) = read_ods(&fs::read(&converted).expect("the converted file")).expect("the converted file reads");
    assert!(back.protected_structure, "LibreOffice keeps the structure protection");
}
