//! Rich text cells: the formats of some parts of a cell's text (one word bold, one superscript)
//! are read from shared and inline strings, kept, and written back as runs.

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::{Cell, Color, Font, RichRun, RichText, Table, TableColumn, TotalsFn, VertAlign, Workbook};

use super::minimal;
use crate::package::Package;
use crate::{read_xlsx, write_xlsx};

/// Three runs: the first without `rPr`, a bold one with a theme colour, a name and an escape
/// (`_x0041_` is `A`) with spaces at both edges kept by `xml:space`, and a superscript.
const RICH_SST: &str = r#"<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="1" uniqueCount="1"><si><r><t>Plain </t></r><r><rPr><b/><sz val="12"/><color theme="4" tint="-0.25"/><rFont val="Arial"/></rPr><t xml:space="preserve"> bold_x0041_ </t></r><r><rPr><vertAlign val="superscript"/><sz val="9"/></rPr><t>2</t></r></si></sst>"#;

const RICH_BODY: &str = r#"<sheetData><row r="1"><c r="A1" t="s"><v>0</v></c></row></sheetData>"#;

const SST_RELS: &str = r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>"#;

fn at(a: &str) -> CellRef {
    CellRef::parse(a).unwrap()
}

fn package(body: &str, sst: &str) -> Vec<u8> {
    minimal(body, &[("xl/sharedStrings.xml", sst)], SST_RELS, "")
}

fn part(bytes: &[u8], name: &str) -> String {
    let mut pkg = Package::open(bytes).unwrap();
    String::from_utf8(pkg.read(name).unwrap().unwrap()).unwrap()
}

fn texts(runs: &[RichRun]) -> Vec<&str> {
    runs.iter().map(|r| r.text.as_str()).collect()
}

#[test]
fn shared_string_runs_keep_their_fonts_and_join_to_the_text() -> Result<(), Box<dyn std::error::Error>> {
    let (wb, report) = read_xlsx(&package(RICH_BODY, RICH_SST))?;
    assert!(report.warnings.iter().all(|w| !w.contains("shared strings")), "{:?}", report.warnings);
    let cell = wb.sheet(0).and_then(|s| s.cell(at("A1"))).ok_or("no A1")?;
    // The escape decodes and the edge spaces stay, as rich_text() reads them.
    assert_eq!(cell.value, Value::text("Plain  boldA 2"));
    let runs = cell.rich_runs().ok_or("no runs")?;
    assert_eq!(texts(runs), ["Plain ", " boldA ", "2"]);
    assert_eq!(runs[0].font, None, "a run without rPr has the cell's own font");
    let bold = runs[1].font.as_ref().ok_or("no font")?;
    assert!(bold.bold && !bold.italic);
    assert_eq!((bold.name.as_str(), bold.size), ("Arial", 12.0));
    assert_eq!(bold.color, Color::Theme(4, -250));
    let sup = runs[2].font.as_ref().ok_or("no font")?;
    assert_eq!((sup.vert, sup.size), (VertAlign::Superscript, 9.0));
    assert!(!sup.bold);
    Ok(())
}

#[test]
fn rich_runs_are_saved_and_read_back_the_same() -> Result<(), Box<dyn std::error::Error>> {
    let (wb, _) = read_xlsx(&package(RICH_BODY, RICH_SST))?;
    let before = wb.sheet(0).and_then(|s| s.cell(at("A1"))).ok_or("no A1")?.rich_runs().ok_or("no runs")?.to_vec();
    let bytes = write_xlsx(&wb)?;
    let (back, _) = read_xlsx(&bytes)?;
    let after = back.sheet(0).and_then(|s| s.cell(at("A1"))).ok_or("no A1")?;
    assert_eq!(after.value, Value::text("Plain  boldA 2"));
    assert_eq!(after.rich_runs().ok_or("no runs after save")?, before.as_slice());
    // And a second save writes the same string table.
    let again = part(&write_xlsx(&back)?, "xl/sharedStrings.xml");
    assert_eq!(again, part(&bytes, "xl/sharedStrings.xml"));
    Ok(())
}

/// Whether `parts` occur in `s` one after another.
fn in_order(s: &str, parts: &[&str]) -> bool {
    let mut from = 0;
    for p in parts {
        match s[from..].find(p) {
            Some(i) => from += i + p.len(),
            None => return false,
        }
    }
    true
}

#[test]
fn the_runs_are_written_in_excels_property_order() -> Result<(), Box<dyn std::error::Error>> {
    let (wb, _) = read_xlsx(&package(RICH_BODY, RICH_SST))?;
    let sst = part(&write_xlsx(&wb)?, "xl/sharedStrings.xml");
    // The plain run has no rPr. The bold run lists b, sz, color, rFont, family; the superscript run
    // vertAlign, sz, rFont, family: Excel's order of CT_RPrElt children, and no colour, as in the file.
    assert!(sst.contains("<r><t xml:space=\"preserve\">Plain </t></r>"), "{sst}");
    assert!(in_order(&sst, &["<rPr><b/>", "<sz val=\"12\"/>", "<color theme=\"4\"", "<rFont val=\"Arial\"/>", "<family"]), "{sst}");
    assert!(sst.contains(r#"<rPr><vertAlign val="superscript"/><sz val="9"/><rFont val="Calibri"/>"#), "{sst}");
    assert!(sst.contains(r#"<t xml:space="preserve"> boldA </t>"#), "{sst}");
    Ok(())
}

#[test]
fn a_string_without_a_run_with_rpr_is_plain() -> Result<(), Box<dyn std::error::Error>> {
    let sst = r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><r><t>one</t></r><r><t> two</t></r></si></sst>"#;
    let (wb, _) = read_xlsx(&package(RICH_BODY, sst))?;
    let cell = wb.sheet(0).and_then(|s| s.cell(at("A1"))).ok_or("no A1")?;
    assert_eq!(cell.value, Value::text("one two"));
    assert!(cell.rich.is_none() && cell.rich_runs().is_none());
    Ok(())
}

#[test]
fn an_escape_split_by_a_run_boundary_is_read_as_each_run_reads_it() -> Result<(), Box<dyn std::error::Error>> {
    // `_x0041_` split as `_x00` | `41_` is not an escape: each `<t>` is read on its own, so the text
    // is `_x0041_` (as LibreOffice reads it), the runs keep their formats and join to that text.
    let cases = [("_x00", "41_", "_x0041_"), ("_xD83D", "_xDE00_", "_xD83D_xDE00_")];
    for (first, second, text) in cases {
        let sst = format!(
            r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><r><rPr><b/></rPr><t>{first}</t></r><r><t>{second}</t></r></si></sst>"#
        );
        let (wb, _) = read_xlsx(&package(RICH_BODY, &sst))?;
        let cell = wb.sheet(0).and_then(|s| s.cell(at("A1"))).ok_or("no A1")?;
        assert_eq!(cell.value, Value::text(text), "{first} | {second}");
        let runs = cell.rich_runs().ok_or("no runs")?;
        assert_eq!(bold_of_runs(runs), vec![(first.to_string(), true), (second.to_string(), false)], "{first} | {second}");
    }
    Ok(())
}

#[test]
fn a_plain_string_split_by_a_run_boundary_is_read_as_each_run_reads_it() -> Result<(), Box<dyn std::error::Error>> {
    let sst = r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><r><t>_x00</t></r><r><t>41_</t></r></si></sst>"#;
    let (wb, _) = read_xlsx(&package(RICH_BODY, sst))?;
    let cell = wb.sheet(0).and_then(|s| s.cell(at("A1"))).ok_or("no A1")?;
    assert_eq!(cell.value, Value::text("_x0041_"));
    assert!(cell.rich.is_none());
    Ok(())
}

#[test]
fn a_surrogate_pair_split_by_a_run_boundary_is_one_character_in_the_first_run() -> Result<(), Box<dyn std::error::Error>> {
    // The high half ends the first run and the low half starts the second: one character (with the
    // first run's format), as the pair reads within one `<t>`.
    let sst = r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><r><rPr><b/></rPr><t>_xD83D_</t></r><r><t>_xDE00_</t></r></si></sst>"#;
    let (wb, _) = read_xlsx(&package(RICH_BODY, sst))?;
    let cell = wb.sheet(0).and_then(|s| s.cell(at("A1"))).ok_or("no A1")?;
    assert_eq!(cell.value, Value::text("😀"));
    assert_eq!(bold_of_runs(cell.rich_runs().ok_or("no runs")?), vec![("😀".to_string(), true)]);
    Ok(())
}

#[test]
fn the_text_after_a_split_surrogate_pairs_low_half_keeps_its_own_run() -> Result<(), Box<dyn std::error::Error>> {
    // The second run starts with the low half, then plain text: the pair is the first run's, and
    // the text after it stays the second run's (plain), not the first run's (bold).
    let sst = r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><r><rPr><b/></rPr><t>_xD83D_</t></r><r><t>_xDE00_abc</t></r></si></sst>"#;
    let (wb, _) = read_xlsx(&package(RICH_BODY, sst))?;
    let cell = wb.sheet(0).and_then(|s| s.cell(at("A1"))).ok_or("no A1")?;
    assert_eq!(cell.value, Value::text("😀abc"));
    assert_eq!(bold_of_runs(cell.rich_runs().ok_or("no runs")?), vec![("😀".to_string(), true), ("abc".to_string(), false)]);
    Ok(())
}

#[test]
fn a_surrogate_pair_split_again_after_a_low_half_keeps_each_run_its_own_text() -> Result<(), Box<dyn std::error::Error>> {
    // The second run's rest ends with a high half that the third run's low half completes: each
    // pair belongs to the run that holds its high half, and the runs keep their formats.
    let sst = r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><r><rPr><b/></rPr><t>x_xD83D_</t></r><r><t>_xDE00_y_xD83D_</t></r><r><rPr><b/></rPr><t>_xDE00_z</t></r></si></sst>"#;
    let (wb, _) = read_xlsx(&package(RICH_BODY, sst))?;
    let cell = wb.sheet(0).and_then(|s| s.cell(at("A1"))).ok_or("no A1")?;
    assert_eq!(cell.value, Value::text("x😀y😀z"));
    let want = vec![("x😀".to_string(), true), ("y😀".to_string(), false), ("z".to_string(), true)];
    assert_eq!(bold_of_runs(cell.rich_runs().ok_or("no runs")?), want);
    Ok(())
}

#[test]
fn inline_split_escapes_and_surrogate_pairs_are_read_as_shared_strings_are() -> Result<(), Box<dyn std::error::Error>> {
    // Craft joins an inline string's `<t>` elements before it decodes them; these items are read again
    // from their own elements. The direct `<t>` of an item with runs is read too.
    let cases = [
        (r#"<is><r><rPr><b/></rPr><t>_x00</t></r><r><t>41_</t></r></is>"#, "_x0041_", vec![("_x00", true), ("41_", false)]),
        (r#"<is><r><rPr><b/></rPr><t>_xD83D_</t></r><r><t>_xDE00_</t></r></is>"#, "😀", vec![("😀", true)]),
        (r#"<is><t>_x00</t><r><rPr><b/></rPr><t>41_</t></r></is>"#, "_x0041_", vec![("_x00", false), ("41_", true)]),
    ];
    for (item, text, want) in cases {
        let body = format!(r#"<sheetData><row r="1"><c r="A1" t="inlineStr">{item}</c></row></sheetData>"#);
        let (wb, _) = read_xlsx(&minimal(&body, &[], "", ""))?;
        let cell = wb.sheet(0).and_then(|s| s.cell(at("A1"))).ok_or("no A1")?;
        assert_eq!(cell.value, Value::text(text), "{item}");
        let want: Vec<(String, bool)> = want.into_iter().map(|(t, b)| (t.to_string(), b)).collect();
        assert_eq!(bold_of_runs(cell.rich_runs().ok_or("no runs")?), want, "{item}");
    }
    Ok(())
}

#[test]
fn an_inline_string_without_an_address_is_read_as_one_with_it_is() -> Result<(), Box<dyn std::error::Error>> {
    // A row or cell may leave out its `r`: each takes the next row or cell, as craft places it, and
    // its `<t>` elements are read on their own, as those of a cell with an address are.
    let item = r#"<is><r><rPr><b/></rPr><t>_x00</t></r><r><t>41_</t></r></is>"#;
    let body = format!(
        r#"<sheetData><row r="1"><c r="A1" t="inlineStr">{item}</c></row><row><c t="inlineStr">{item}</c><c t="inlineStr">{item}</c></row></sheetData>"#
    );
    let (wb, _) = read_xlsx(&minimal(&body, &[], "", ""))?;
    let sheet = wb.sheet(0).ok_or("no sheet")?;
    let want = vec![("_x00".to_string(), true), ("41_".to_string(), false)];
    for address in ["A1", "A2", "B2"] {
        let cell = sheet.cell(at(address)).ok_or("no cell")?;
        assert_eq!(cell.value, Value::text("_x0041_"), "{address}");
        assert_eq!(bold_of_runs(cell.rich_runs().ok_or("no runs")?), want, "{address}");
    }
    Ok(())
}

#[test]
fn inline_string_runs_keep_their_fonts() -> Result<(), Box<dyn std::error::Error>> {
    let body = r#"<sheetData><row r="1"><c r="A1" t="inlineStr"><is><r><rPr><i/></rPr><t>it</t></r><r><t>al</t></r></is></c></row></sheetData>"#;
    let bytes = minimal(body, &[], "", "");
    let (wb, _) = read_xlsx(&bytes)?;
    let cell = wb.sheet(0).and_then(|s| s.cell(at("A1"))).ok_or("no A1")?;
    assert_eq!(cell.value, Value::text("ital"));
    let runs = cell.rich_runs().ok_or("no runs")?;
    assert_eq!(texts(runs), ["it", "al"]);
    assert!(runs[0].font.as_ref().is_some_and(|f| f.italic));
    assert_eq!(runs[1].font, None);
    Ok(())
}

#[test]
fn same_text_with_other_runs_is_a_second_string() -> Result<(), Box<dyn std::error::Error>> {
    let sst = r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="2" uniqueCount="1"><si><t>ab</t></si></sst>"#;
    let body = r#"<sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>0</v></c></row></sheetData>"#;
    let (mut wb, _) = read_xlsx(&package(body, sst))?;
    let sheet = wb.sheet_mut(0).ok_or("no sheet")?;
    let bold = gridcraft_model::Font { bold: true, ..Default::default() };
    let rich = RichText::from_runs(vec![RichRun { text: "a".into(), font: Some(bold) }, RichRun { text: "b".into(), font: None }]);
    let mut cell = Cell::value(Value::text("ab"));
    cell.rich = rich;
    sheet.cells.set(at("B1"), cell);
    let sst = part(&write_xlsx(&wb)?, "xl/sharedStrings.xml");
    assert!(sst.contains(r#"count="2" uniqueCount="2""#), "{sst}");
    assert!(sst.contains("<si><t>ab</t></si>"), "the plain string stays plain: {sst}");
    assert!(sst.contains("<r><rPr><b/>"), "{sst}");
    // The rich string reads back with its run.
    let (back, _) = read_xlsx(&write_xlsx(&wb)?)?;
    let sheet = back.sheet(0).ok_or("no sheet")?;
    assert_eq!(sheet.cell(at("A1")).and_then(|c| c.rich_runs()), None);
    assert_eq!(sheet.cell(at("B1")).and_then(|c| c.rich_runs()).map(|r| texts(r).join("|")), Some("a|b".to_string()));
    Ok(())
}

#[test]
fn a_cell_whose_runs_no_longer_join_its_value_is_saved_plain() -> Result<(), Box<dyn std::error::Error>> {
    // Runs left behind by a replaced value never reach the file.
    let (mut wb, _) = read_xlsx(&package(RICH_BODY, RICH_SST))?;
    let sheet = wb.sheet_mut(0).ok_or("no sheet")?;
    let mut cell = sheet.cell(at("A1")).cloned().ok_or("no A1")?;
    cell.value = Value::text("xyz");
    sheet.cells.set(at("A1"), cell);
    let sst = part(&write_xlsx(&wb)?, "xl/sharedStrings.xml");
    assert!(sst.contains("<si><t>xyz</t></si>"), "{sst}");
    assert!(!sst.contains("<rPr>"), "{sst}");
    Ok(())
}

fn bold() -> Option<Font> {
    Some(Font { bold: true, ..Font::default() })
}

/// The text of each run with whether it is bold, so a font that comes back equal still compares.
fn bold_of_runs(runs: &[RichRun]) -> Vec<(String, bool)> {
    runs.iter().map(|r| (r.text.clone(), r.font.as_ref().is_some_and(|f| f.bold))).collect()
}

/// The parts of a text, and whether each is bold.
type Parts = Vec<(String, bool)>;

/// Saves a cell with `text` and the `(text, bold)` runs, reads the file back, and returns the
/// cell's value and its runs as read.
fn save_and_read_runs(text: &str, parts: &[(&str, bool)]) -> Result<(Value, Option<Parts>), Box<dyn std::error::Error>> {
    let mut wb = Workbook::new();
    let mut cell = Cell::value(Value::text(text));
    cell.rich = RichText::from_runs(parts.iter().map(|(t, b)| RichRun { text: t.to_string(), font: b.then(bold).flatten() }).collect());
    wb.sheet_mut(0).ok_or("no sheet")?.cells.set(at("A1"), cell);
    let (back, _) = read_xlsx(&write_xlsx(&wb)?)?;
    let cell = back.sheet(0).and_then(|s| s.cell(at("A1"))).ok_or("no A1")?;
    Ok((cell.value.clone(), cell.rich_runs().map(bold_of_runs)))
}

#[test]
fn an_escape_split_by_a_run_boundary_keeps_its_runs_on_save() -> Result<(), Box<dyn std::error::Error>> {
    // Each case has an escape, or text that looks like one, across a run boundary (`_x0041_`, or
    // `_xE0F1` followed by an escaped CR): the file must spell it so that each run reads back as its
    // own text, and the runs keep their formats.
    let cases: [(&str, &[(&str, bool)]); 4] = [
        ("_x0041_", &[("_x00", true), ("41_", false)]),
        ("a_x0041_b", &[("a_x0", false), ("041_", true), ("b", false)]),
        ("_x0041_", &[("_", true), ("x00", false), ("41_", true)]),
        ("_xE0F1\rDF", &[("_xE0", true), ("F1\r", false), ("DF", true)]),
    ];
    for (text, parts) in cases {
        let (value, runs) = save_and_read_runs(text, parts)?;
        assert_eq!(value, Value::text(text), "{parts:?}");
        let want: Vec<(String, bool)> = parts.iter().map(|(t, b)| (t.to_string(), *b)).collect();
        assert_eq!(runs.as_deref(), Some(want.as_slice()), "{text:?} split as {parts:?}");
    }
    Ok(())
}

/// A table with one column per name, over `range`.
fn table(columns: &[&str], range: &str) -> Table {
    Table {
        id: 1,
        name: "Data".into(),
        range: RangeRef::parse(range).unwrap(),
        header_row: true,
        totals_row: false,
        columns: columns
            .iter()
            .map(|name| TableColumn {
                name: (*name).into(),
                totals: TotalsFn::None,
                totals_label: None,
                formula: None,
                unique_name: None,
                query_field_id: None,
                xml: None,
                no_button: None,
            })
            .collect(),
        style: "TableStyleLight1".into(),
        banded_rows: true,
        banded_cols: false,
        first_col: false,
        last_col: false,
        filter_button: true,
        filter: vec![],
        table_type: None,
        connection_id: None,
        query_table: None,
    }
}

#[test]
fn a_table_header_keeps_the_runs_of_its_own_name() -> Result<(), Box<dyn std::error::Error>> {
    let mut wb = Workbook::new();
    let sheet = wb.sheet_mut(0).ok_or("no sheet")?;
    let mut head = Cell::value(Value::text("Name"));
    head.rich = RichText::from_runs(vec![RichRun { text: "Na".into(), font: bold() }, RichRun { text: "me".into(), font: None }]);
    sheet.cells.set(at("A1"), head);
    sheet.cells.set(at("B1"), Cell::value(Value::text("Score")));
    sheet.cells.set(at("A2"), Cell::value(Value::Number(1.0)));
    sheet.cells.set(at("B2"), Cell::value(Value::Number(2.0)));
    sheet.tables.push(table(&["Name", "Score"], "A1:B2"));
    let (back, _) = read_xlsx(&write_xlsx(&wb)?)?;
    let head = back.sheet(0).and_then(|s| s.cell(at("A1"))).ok_or("no A1")?;
    assert_eq!(head.value, Value::text("Name"));
    assert_eq!(bold_of_runs(head.rich_runs().ok_or("header lost its runs")?), vec![("Na".to_string(), true), ("me".to_string(), false)]);
    Ok(())
}

#[test]
fn a_table_header_whose_text_is_not_its_column_name_is_saved_plain() -> Result<(), Box<dyn std::error::Error>> {
    // The column name is written, not the cell's text: the cell's runs do not describe it.
    let mut wb = Workbook::new();
    let sheet = wb.sheet_mut(0).ok_or("no sheet")?;
    let mut head = Cell::value(Value::text("Other"));
    head.rich = RichText::from_runs(vec![RichRun { text: "Ot".into(), font: bold() }, RichRun { text: "her".into(), font: None }]);
    sheet.cells.set(at("A1"), head);
    sheet.cells.set(at("A2"), Cell::value(Value::Number(1.0)));
    sheet.tables.push(table(&["Name"], "A1:A2"));
    let (back, _) = read_xlsx(&write_xlsx(&wb)?)?;
    let head = back.sheet(0).and_then(|s| s.cell(at("A1"))).ok_or("no A1")?;
    assert_eq!(head.value, Value::text("Name"));
    assert!(head.rich_runs().is_none());
    Ok(())
}

#[test]
fn equal_rich_strings_share_one_entry_of_the_string_table() -> Result<(), Box<dyn std::error::Error>> {
    let mut wb = Workbook::new();
    let sheet = wb.sheet_mut(0).ok_or("no sheet")?;
    for a in ["A1", "A2", "A3"] {
        let mut cell = Cell::value(Value::text("ab"));
        cell.rich = RichText::from_runs(vec![RichRun { text: "a".into(), font: bold() }, RichRun { text: "b".into(), font: None }]);
        sheet.cells.set(at(a), cell);
    }
    let sst = part(&write_xlsx(&wb)?, "xl/sharedStrings.xml");
    assert!(sst.contains(r#"count="3" uniqueCount="1""#), "{sst}");
    assert_eq!(sst.matches("<si>").count(), 1, "{sst}");
    Ok(())
}

#[test]
fn a_run_keeps_the_scheme_link_only_in_the_body_face() -> Result<(), Box<dyn std::error::Error>> {
    // The body face (Calibri, the default) links to the theme's minor font. A run renamed to another
    // face keeps the `minor` flag its font was made with, but must not write the link, as a cell's
    // font does not.
    let mut wb = Workbook::new();
    let mut cell = Cell::value(Value::text("ab"));
    let renamed = Font { name: "Arial".into(), ..Font::default() };
    cell.rich =
        RichText::from_runs(vec![RichRun { text: "a".into(), font: Some(Font::default()) }, RichRun { text: "b".into(), font: Some(renamed) }]);
    wb.sheet_mut(0).ok_or("no sheet")?.cells.set(at("A1"), cell);
    let sst = part(&write_xlsx(&wb)?, "xl/sharedStrings.xml");
    let props: Vec<&str> = sst.split("<rPr>").skip(1).map(|p| p.split("</rPr>").next().unwrap_or_default()).collect();
    let [body, other] = props.as_slice() else { return Err(format!("two run fonts expected: {sst}").into()) };
    assert!(body.contains(r#"<rFont val="Calibri"/>"#) && body.contains(r#"<scheme val="minor"/>"#), "{body}");
    assert!(other.contains(r#"<rFont val="Arial"/>"#) && !other.contains("scheme"), "{other}");
    Ok(())
}

/// A sheet of more elements than a whole part may hold: 250,000 rows with one plain inline string each
/// (four elements a row), then `last` as the row after them.
fn sheet_above_the_element_cap(last: &str) -> Vec<u8> {
    let mut body = String::from("<sheetData>");
    for r in 1..=250_000u32 {
        body.push_str(&format!(r#"<row r="{r}"><c r="A{r}" t="inlineStr"><is><t>a{r}</t></is></c></row>"#));
    }
    body.push_str(&format!(r#"<row r="250001">{last}</row></sheetData>"#));
    minimal(&body, &[], "", "")
}

#[test]
fn plain_inline_strings_of_a_sheet_above_the_element_cap_are_read_without_a_warning() -> Result<(), Box<dyn std::error::Error>> {
    // A plain string has one `<t>` and no runs, so craft's text is its own: the sheet is not read
    // again, and a valid sheet of this size gives no warning about its XML.
    let bytes = sheet_above_the_element_cap(r#"<c r="A250001" t="inlineStr"><is><t>end</t></is></c>"#);
    let (wb, rep) = read_xlsx(&bytes)?;
    assert!(rep.warnings.iter().all(|w| !w.contains("inline")), "{:?}", rep.warnings);
    let sheet = wb.sheet(0).ok_or("no sheet")?;
    assert_eq!(sheet.cell(at("A1")).map(|c| c.value.clone()), Some(Value::text("a1")));
    assert_eq!(sheet.cell(at("A250000")).map(|c| c.value.clone()), Some(Value::text("a250000")));
    assert_eq!(sheet.cell(at("A250001")).map(|c| c.value.clone()), Some(Value::text("end")));
    Ok(())
}

#[test]
fn a_rich_inline_string_of_a_sheet_above_the_element_cap_keeps_its_text_and_runs() -> Result<(), Box<dyn std::error::Error>> {
    // The part is read again a row at a time, so its rich strings are read as they are in a small
    // sheet: a split escape between two runs is one character with its runs, and no warning is given.
    let last = concat!(
        r#"<c r="A250001" t="inlineStr"><is><r><rPr><b/></rPr><t>_x00</t></r><r><t>41_</t></r></is></c>"#,
        r#"<c r="B250001" t="inlineStr"><is><r><rPr><i/></rPr><t>x</t></r><r><t>_x0041_</t></r></is></c>"#,
    );
    let (wb, rep) = read_xlsx(&sheet_above_the_element_cap(last))?;
    assert!(rep.warnings.iter().all(|w| !w.contains("inline")), "{:?}", rep.warnings);
    let sheet = wb.sheet(0).ok_or("no sheet")?;
    let a = sheet.cell(at("A250001")).ok_or("no A250001")?;
    assert_eq!(a.value, Value::text("_x0041_"));
    assert_eq!(bold_of_runs(a.rich_runs().ok_or("no runs")?), vec![("_x00".to_string(), true), ("41_".to_string(), false)]);
    let b = sheet.cell(at("B250001")).ok_or("no B250001")?;
    assert_eq!(b.value, Value::text("xA"));
    let runs = b.rich_runs().ok_or("no runs")?;
    assert_eq!(texts(runs), ["x", "A"]);
    assert!(runs[0].font.as_ref().is_some_and(|f| f.italic) && runs[1].font.is_none());
    Ok(())
}

#[test]
fn a_rich_inline_string_in_a_cell_past_the_element_cap_keeps_craft_reading_and_is_said_so() -> Result<(), Box<dyn std::error::Error>> {
    // The cell holds more elements than a row may keep, so the re-read drops it and its string keeps
    // craft's joined text, with a warning; the cell after it is read as usual.
    let body = format!(
        r#"<sheetData><row r="1"><c r="A1" t="inlineStr"><is><r><rPr><b/></rPr><t>_x00</t></r><r><t>41_</t></r></is>{}</c><c r="B1" t="inlineStr"><is><t>ok</t></is></c></row></sheetData>"#,
        "<pad/>".repeat(1_000_001)
    );
    let (wb, rep) = read_xlsx(&minimal(&body, &[], "", ""))?;
    assert!(rep.warnings.iter().any(|w| w.contains("inline strings of sheet \"Data\" are read joined")), "{:?}", rep.warnings);
    let sheet = wb.sheet(0).ok_or("no sheet")?;
    assert_eq!(sheet.cell(at("A1")).map(|c| c.value.clone()), Some(Value::text("A")));
    assert_eq!(sheet.cell(at("B1")).map(|c| c.value.clone()), Some(Value::text("ok")));
    Ok(())
}
