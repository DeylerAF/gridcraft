//! Number formats whose meaning depends on the reader's locale are written with their code: the
//! currency formats 5–8 and the number and accounting formats 37–44. Written as a bare
//! built-in id, LibreOffice and Excel in other locales show their own version (a 44 cell holding
//! -0.14 reads `$ (0.14)` in US Excel but `- 0.14` in LibreOffice). A file that names one of them
//! by its id alone asks for that, and keeps the id.

use std::io::Read;
use std::sync::Arc;

use gridcraft_core::{CellRef, Value};
use gridcraft_model::*;

use crate::tables::builtin_format;
use crate::{read_xlsx, write_xlsx};

fn styles_xml(bytes: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut s = String::new();
    zip.by_name("xl/styles.xml").unwrap().read_to_string(&mut s).unwrap();
    s
}

/// Writes one cell formatted with `code`; returns the `numFmtId` its cell format points at, the
/// `styles.xml` and the code read back.
fn round_trip(code: &str) -> (u32, String, String) {
    let mut wb = Workbook::new();
    let style = wb.styles.derive(StyleId::DEFAULT, |s| s.num_fmt = NumFmt::new(code));
    let mut sheet = Sheet::new("Sheet1");
    sheet.cells.set(CellRef::new(0, 0), Cell { value: Value::Number(-0.14), formula: None, style, py: None, rich: None });
    wb.sheets = vec![Arc::new(sheet)];
    let bytes = write_xlsx(&wb).unwrap();
    let xml = styles_xml(&bytes);
    let xfs = &xml[xml.find("<cellXfs").unwrap()..];
    let id = xfs
        .match_indices("numFmtId=\"")
        .map(|(i, m)| xfs[i + m.len()..].split('"').next().unwrap().parse::<u32>().unwrap())
        .find(|&id| id != 0)
        .unwrap();
    let (back, _) = read_xlsx(&bytes).unwrap();
    let st = back.styles.get(back.sheet(0).unwrap().cell(CellRef::new(0, 0)).unwrap().style);
    (id, xml, st.num_fmt.as_str().to_string())
}

#[test]
fn currency_and_accounting_formats_are_written_with_their_code() {
    for builtin in (5..=8).chain(37..=44) {
        let code = builtin_format(builtin).unwrap();
        let (id, xml, back) = round_trip(code);
        assert!(id >= 164, "format {builtin} written as built-in id {id}");
        assert!(xml.contains(&format!("<numFmt numFmtId=\"{id}\"")), "format {builtin}: no <numFmt> for id {id}");
        assert_eq!(back, code, "format {builtin}");
    }
}

#[test]
fn locale_independent_built_ins_keep_their_id() {
    for builtin in [3, 4, 10, 14, 49] {
        let (id, _, back) = round_trip(builtin_format(builtin).unwrap());
        assert_eq!(id, builtin);
        assert_eq!(back, builtin_format(builtin).unwrap());
    }
}

#[test]
fn a_cell_that_names_a_format_of_the_locale_by_its_id_keeps_it() {
    let styles = |formats: &str| {
        format!(
            r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">{formats}<fonts count="1"><font/></fonts><fills count="1"><fill/></fills><borders count="1"><border/></borders><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="44" applyNumberFormat="1"/></cellXfs></styleSheet>"#
        )
    };
    let rel = r#"<Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#;
    let opened = |formats: &str| {
        let body = r#"<sheetData><row r="1"><c r="A1" s="1"><v>-0.14</v></c></row></sheetData>"#;
        read_xlsx(&super::minimal(body, &[("xl/styles.xml", &styles(formats))], rel, "")).unwrap().0
    };
    let format_of = |wb: &Workbook| wb.styles.get(wb.sheets[0].cell(CellRef::new(0, 0)).unwrap().style).num_fmt.clone();

    let mut wb = opened("");
    let format = format_of(&wb);
    assert_eq!((format.as_str(), format.xlsx_builtin_id()), (builtin_format(44).unwrap(), Some(44)));
    let xml = styles_xml(&write_xlsx(&wb).unwrap());
    assert!(xml.contains(r#"numFmtId="44""#) && !xml.contains("<numFmt "), "{xml}");
    // Another code is another format, though the cell was of that id.
    let id = wb.sheets[0].cell(CellRef::new(0, 0)).unwrap().style;
    let changed = wb.styles.derive(id, |s| s.num_fmt = NumFmt::new("0.0"));
    wb.sheet_mut(0).unwrap().cells.get_mut(CellRef::new(0, 0)).unwrap().style = changed;
    assert!(
        !styles_xml(&write_xlsx(&wb).unwrap())
            .contains(r#"<xf numFmtId="44" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/></cellXfs>"#)
    );

    // Excel states the code when the workbook has one of its own under that id: that one is a custom format to us.
    let format = format_of(&opened(r#"<numFmts count="1"><numFmt numFmtId="44" formatCode="0.000"/></numFmts>"#));
    assert_eq!((format.as_str(), format.xlsx_builtin_id()), ("0.000", None));
}
