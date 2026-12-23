//! The workbook's settings in an OpenDocument spreadsheet: the calculation settings and the null
//! date (`table:calculation-settings`), the document properties (`meta.xml`), the window options
//! and the active sheet's view (`settings.xml`), outline groups of columns, and the date of a note.
//! Each one is written, read back, and checked; what the file cannot hold is named in the warnings.
//! The LibreOffice part needs `GRIDCRAFT_ODS_SCRATCH` (see `ods_write_tests`) and says so when it is unset.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use gridcraft_core::{CellRef, DateSystem};
use gridcraft_model::{CalcMode, Comment, DocProps, LineInfo, Sheet, SheetViewMode, Workbook};

use super::ods_write_tests::soffice;
use crate::{read_ods, write_ods, write_ods_report};

fn at(cell: &str) -> CellRef {
    CellRef::parse(cell).expect("a cell address")
}

fn no_text(_: &Sheet, _: CellRef) -> String {
    String::new()
}

/// Writes `wb` and reads it back, checking that the read reports nothing.
fn round_trip(wb: &Workbook) -> (Workbook, Vec<String>) {
    let (bytes, warnings) = write_ods_report(wb, &no_text).expect("the workbook is written");
    let (back, report) = read_ods(&bytes).expect("the file reads back");
    assert!(report.warnings.is_empty(), "the reader warns about its own file: {:?}", report.warnings);
    (back, warnings)
}

#[test]
fn the_calculation_settings_and_the_null_date_read_back() {
    let mut wb = Workbook::new();
    wb.calc.mode = CalcMode::Manual;
    wb.calc.iterative = true;
    wb.calc.set_max_iterations(42);
    wb.calc.set_max_change(0.25);
    wb.calc.precision_as_displayed = true;
    wb.date_system = DateSystem::D1904;
    let (back, warnings) = round_trip(&wb);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(back.calc, wb.calc, "the calculation settings read back");
    assert_eq!(back.date_system, DateSystem::D1904, "the null date reads back");
}

#[test]
fn the_default_calculation_settings_are_written_as_they_are() {
    let (back, warnings) = round_trip(&Workbook::new());
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(back.calc, Workbook::new().calc);
    assert_eq!(back.date_system, DateSystem::D1900);
}

#[test]
fn the_document_properties_read_back_with_the_company() {
    let mut wb = Workbook::new();
    wb.props = DocProps {
        title: "Quarterly figures".into(),
        subject: "Sales".into(),
        author: "North Region".into(),
        company: "Widget Co".into(),
        keywords: "sales, widgets".into(),
        description: "Figures for the quarter".into(),
        custom_properties: None,
    };
    let (back, warnings) = round_trip(&wb);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(back.props, wb.props);
}

#[test]
fn the_author_and_company_are_left_out_when_personal_information_is_removed() {
    let mut wb = Workbook::new();
    wb.props.author = "North Region".into();
    wb.props.company = "Widget Co".into();
    wb.props.title = "Kept".into();
    wb.remove_personal_info = true;
    let (back, _) = round_trip(&wb);
    assert_eq!(back.props.author, "");
    assert_eq!(back.props.company, "");
    assert_eq!(back.props.title, "Kept");
}

#[test]
fn the_window_options_of_the_document_read_back() {
    let mut wb = Workbook::new();
    wb.view.show_sheet_tabs = false;
    wb.sheet_mut(0).unwrap().show_headings = false;
    wb.sheet_mut(0).unwrap().show_zeros = false;
    wb.sheet_mut(0).unwrap().show_outline_symbols = false;
    wb.sheet_mut(0).unwrap().show_page_breaks = true;
    wb.sheets.push(Arc::new(Sheet::new("Second")));
    {
        let second = wb.sheet_mut(1).unwrap();
        second.show_headings = false;
        second.show_zeros = false;
        second.show_outline_symbols = false;
        second.show_page_breaks = true;
    }
    let (back, warnings) = round_trip(&wb);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(!back.view.show_sheet_tabs, "the sheet tabs are hidden");
    for sheet in &back.sheets {
        assert!(!sheet.show_headings && !sheet.show_zeros && !sheet.show_outline_symbols && sheet.show_page_breaks, "{}", sheet.name);
    }
}

#[test]
fn a_view_option_that_differs_between_sheets_is_named() {
    let mut wb = Workbook::new();
    wb.sheet_mut(0).unwrap().show_headings = true;
    wb.sheets.push(Arc::new(Sheet::new("Second")));
    wb.sheet_mut(1).unwrap().show_headings = false;
    let (_, warnings) = round_trip(&wb);
    let text = warnings.join("\n");
    assert!(text.contains("headings, zero values, outline symbols and page breaks set differently on each sheet"), "{text}");
}

#[test]
fn what_the_file_cannot_hold_of_the_window_and_the_workbook_is_named() {
    let mut wb = Workbook::new();
    wb.view.show_horizontal_scroll = false;
    wb.view.tab_ratio = 300;
    wb.calc.r1c1 = true;
    wb.calc.mode = CalcMode::AutomaticExceptTables;
    wb.protected_structure = true;
    wb.props.custom_properties = Some(gridcraft_model::CustomProperties::XlsxOnly);
    wb.sheet_mut(0).unwrap().view = SheetViewMode::PageBreakPreview;
    let (_, warnings) = write_ods_report(&wb, &no_text).expect("the workbook is written");
    let text = warnings.join("\n");
    for phrase in [
        "the scroll bars of the window",
        "the width of the sheet tab bar",
        "the R1C1 reference style",
        "automatic calculation except data tables",
        "the protection of the workbook's structure",
        "custom document properties",
        "the page layout and page break preview views",
    ] {
        assert!(text.contains(phrase), "{phrase} is not named in {text}");
    }
}

#[test]
fn the_outline_levels_and_hidden_state_of_columns_read_back() {
    let mut wb = Workbook::new();
    let sheet = wb.sheet_mut(0).unwrap();
    sheet.cols.insert(1, LineInfo { outline: 1, hidden: true, ..Default::default() });
    sheet.cols.insert(2, LineInfo { outline: 1, ..Default::default() });
    sheet.cols.insert(4, LineInfo { outline: 2, hidden: true, ..Default::default() });
    sheet.cols.insert(7, LineInfo { size: Some(120.0), ..Default::default() });
    let (back, warnings) = round_trip(&wb);
    assert!(warnings.is_empty(), "{warnings:?}");
    let cols = &back.sheets[0].cols;
    let state = |c: u32| cols.get(&c).map(|l| (l.outline, l.hidden));
    assert_eq!(state(1), Some((1, true)), "a hidden column of an outline group");
    assert_eq!(state(2), Some((1, false)), "a shown column of an outline group");
    assert_eq!(state(4), Some((2, true)), "a column of a deeper group");
    assert_eq!(state(0), None, "a column outside every group");
    assert!(cols.get(&7).is_some_and(|l| l.size.is_some()), "a column width reads back");
}

#[test]
fn the_date_of_a_note_reads_back() {
    let mut wb = Workbook::new();
    let sheet = wb.sheet_mut(0).unwrap();
    sheet.comments.insert(
        at("A1"),
        Comment {
            uid: Default::default(),
            author: "North Region".into(),
            text: "Check the figure".into(),
            replies: vec![],
            other_threads: vec![],
            threaded: false,
            resolved: false,
            visible: true,
            dates: vec!["2026-01-02T03:04:05".into()],
            note_box: None,
            preserved_note_text: None,
        },
    );
    let (back, warnings) = round_trip(&wb);
    assert!(warnings.is_empty(), "{warnings:?}");
    let note = back.sheets[0].comments.get(&at("A1")).expect("the note reads back");
    assert_eq!(note.dates, vec!["2026-01-02T03:04:05".to_string()]);
    assert!(note.visible);
}

#[test]
fn a_hyperlink_tooltip_is_named_as_a_loss() {
    use gridcraft_model::Hyperlink;
    let mut wb = Workbook::new();
    wb.sheet_mut(0)
        .unwrap()
        .hyperlinks
        .insert(at("B1"), Hyperlink { target: "https://example.com/".into(), tooltip: Some("Tip text".into()), external: true, auto_pasted: false });
    let (_, warnings) = write_ods_report(&wb, &no_text).expect("the workbook is written");
    assert!(warnings.join("\n").contains("hyperlink tooltips"), "{warnings:?}");
}

/// LibreOffice reads the calculation settings, the null date and the document properties that the
/// writer gives it, and writes them back the same: the file goes through LibreOffice's own ODS
/// export, which is the reference (the XLSX export drops precision as shown).
#[test]
fn libreoffice_reads_the_calculation_settings_and_the_document_properties() {
    let Some(scratch) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(PathBuf::from) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH to a directory to run the LibreOffice conversion");
        return;
    };
    let _profile = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(&scratch).expect("the scratch folder is made");
    let mut wb = Workbook::new();
    wb.calc.iterative = true;
    wb.calc.set_max_iterations(42);
    wb.calc.precision_as_displayed = true;
    wb.date_system = DateSystem::D1904;
    wb.props.title = "Quarterly figures".into();
    wb.props.author = "North Region".into();
    let written = scratch.join("settings-calc.ods");
    fs::write(&written, write_ods(&wb).expect("the workbook is written")).expect("the ODS file is written");
    let converted = soffice(&scratch, "ods", &written).expect("LibreOffice converts the file to ODS");
    let (back, _) = read_ods(&fs::read(&converted).expect("the converted file")).expect("the converted file reads");
    assert!(back.calc.iterative, "LibreOffice keeps the iteration");
    assert_eq!(back.calc.max_iterations, 42, "LibreOffice keeps the iteration count");
    assert!(back.calc.precision_as_displayed, "LibreOffice keeps precision as shown");
    assert_eq!(back.date_system, DateSystem::D1904, "LibreOffice keeps the 1904 date system");
    assert_eq!(back.props.title, "Quarterly figures", "LibreOffice keeps the title");
    assert_eq!(back.props.author, "North Region", "LibreOffice keeps the author");
}
