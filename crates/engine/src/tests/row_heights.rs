//! The heights the rows of a file open with, and what a save says of them.

use super::python_files::with_sheet_xml;
use super::*;

/// Opens `bytes`, and opens what a save makes of them.
fn opened_twice(bytes: &[u8]) -> [gridcraft_model::Workbook; 2] {
    let first = crate::io::open_bytes("rows.xlsx", bytes).unwrap().0;
    let again = crate::io::open_bytes("rows.xlsx", &gridcraft_xlsx::write_xlsx(&first).unwrap()).unwrap().0;
    [first, again]
}

/// A sheet with a wrapped text of several lines in A1, whose row says `attrs`.
fn wrapped(attrs: &str) -> Vec<u8> {
    let mut wb = gridcraft_model::Workbook::new();
    let wrap = wb.styles.derive(gridcraft_model::StyleId::DEFAULT, |s| s.align.wrap = true);
    let sheet = wb.sheet_mut(0).unwrap();
    sheet.set_value(CellRef::new(0, 0), Value::text("words that need several lines of this column"));
    sheet.set_style(CellRef::new(0, 0), wrap);
    with_sheet_xml(&gridcraft_xlsx::write_xlsx(&wb).unwrap(), |xml| {
        let edited = xml.replacen("<row r=\"1\"", &format!("<row r=\"1\" {attrs}"), 1);
        assert_ne!(edited, xml);
        edited
    })
}

const MEASURED: &str = r#"xmlns:x14ac="http://schemas.microsoft.com/office/spreadsheetml/2009/9/ac" x14ac:dyDescent="0.25""#;

#[test]
fn a_row_the_file_has_no_height_for_fits_its_text() {
    for wb in opened_twice(&wrapped("")) {
        let sheet = &wb.sheets[0];
        assert!(sheet.row_height(0) > 2.0 * sheet.default_row_height, "{}", sheet.row_height(0));
    }
}

/// Excel leaves the height out of a row it measured when that is the default one: the text of the row does not show whole there.
#[test]
fn a_row_excel_measured_keeps_the_default_height() {
    let bytes = wrapped(MEASURED);
    for wb in opened_twice(&bytes) {
        let sheet = &wb.sheets[0];
        assert_eq!(sheet.row_height(0), sheet.default_row_height);
    }
    // Any program that opens the saved file is told, because nothing in it says who measured the row.
    let saved = gridcraft_xlsx::write_xlsx(&opened_twice(&bytes)[0]).unwrap();
    with_sheet_xml(&saved, |xml| {
        let row = xml.split("<row ").nth(1).unwrap().split('>').next().unwrap();
        assert!(row.contains(r#"ht="15""#), "{row}");
        xml.to_string()
    });
}

#[test]
fn a_height_of_the_file_stays_however_little_it_is() {
    for wb in opened_twice(&wrapped(r#"ht="12""#)) {
        assert_eq!(wb.sheets[0].row_height(0), 16.0);
    }
}
