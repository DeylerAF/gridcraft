//! Formats of whole rows and columns, the cells they cross, and the default style of a workbook that is not Excel's.

use gridcraft_core::{CellRef, Value};
use gridcraft_model::{BorderLine, BorderStyle, Borders, Cell, Color, Fill, Style, StyleId, StyleTable, Workbook};
use serde_json::json;

use super::s;
use crate::Session;

/// How the cell at `a` looks: `y` in yellow, `b` bold, `i` italic, `|` with a line at its left.
fn look(s: &Session, a: &str) -> String {
    let wb = &s.doc().unwrap().wb;
    let style = wb.styles.get(wb.active().unwrap().style_id(CellRef::parse(a).unwrap()));
    [(style.fill != Fill::default(), 'y'), (style.font.bold, 'b'), (style.font.italic, 'i'), (style.borders != Borders::default(), '|')]
        .iter()
        .filter_map(|(has, name)| has.then_some(*name))
        .collect()
}

fn looks<const N: usize>(s: &Session, cells: [&str; N]) -> [String; N] {
    cells.map(|a| look(s, a))
}

fn run(s: &mut Session, id: &str, params: serde_json::Value) {
    s.execute(id, params).unwrap_or_else(|e| panic!("{id}: {e}"));
}

/// The workbook saved as an XLSX file and opened again.
fn reopened(s: &Session) -> Session {
    let bytes = gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap();
    opened(&bytes)
}

fn opened(bytes: &[u8]) -> Session {
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"name": "book.xlsx", "base64": crate::io::base64_encode(bytes)}));
    s
}

fn yellow_column(s: &mut Session) {
    run(s, "home.fillColor", json!({"range": "B:B", "color": "FFFF00"}));
}

#[test]
fn a_cell_of_a_filled_column_can_have_no_fill() {
    let mut s = s();
    yellow_column(&mut s);
    run(&mut s, "home.fillColor", json!({"range": "B3:C4", "color": "none"}));
    let cells = ["B2", "B3", "B4", "B5", "C3"];
    assert_eq!(looks(&s, cells), ["y", "", "", "y", ""]);
    assert!(s.doc().unwrap().wb.active().unwrap().cells.get(CellRef::parse("C3").unwrap()).is_none(), "nothing is kept where nothing is needed");
    assert_eq!(looks(&reopened(&s), cells), ["y", "", "", "y", ""]);
    // The next format is added to what it is now.
    run(&mut s, "home.bold", json!({"range": "B:B"}));
    assert_eq!(looks(&s, cells), ["yb", "b", "b", "yb", ""]);
    // And the whole column can be white again.
    run(&mut s, "home.fillColor", json!({"range": "B:B", "color": "none"}));
    run(&mut s, "home.bold", json!({"range": "B:B", "on": false}));
    assert_eq!(looks(&s, cells), ["", "", "", "", ""]);
}

#[test]
fn a_cell_that_looked_plain_still_does_when_it_is_emptied() {
    let mut s = s();
    type Way = fn(&mut Session);
    let ways: [(&str, Way); 2] = [
        ("Delete", |s| run(s, "edit.clearContents", json!({"range": "B2"}))),
        ("typing nothing", |s| run(s, "cell.set", json!({"cell": "B2", "input": ""}))),
    ];
    yellow_column(&mut s);
    for (way, empty) in ways {
        // As a file has it: a number in the default style in a column with a fill.
        let wb = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().wb);
        wb.sheet_mut(0).unwrap().cells.set(CellRef::parse("B2").unwrap(), Cell::value(Value::Number(5.0)));
        assert_eq!(looks(&s, ["B2", "B3"]), ["", "y"]);
        empty(&mut s);
        assert_eq!(looks(&s, ["B2", "B3"]), ["", "y"], "{way}");
    }
}

#[test]
fn the_formats_of_a_row_and_a_column_meet_where_they_cross() {
    let mut s = s();
    yellow_column(&mut s);
    run(&mut s, "home.bold", json!({"range": "5:6"}));
    let cells = ["A5", "B5", "C5", "B4", "B6"];
    assert_eq!(looks(&s, cells), ["b", "yb", "b", "y", "yb"], "a row takes a format");
    run(&mut s, "home.italic", json!({"range": "B:C"}));
    assert_eq!(looks(&s, cells), ["b", "ybi", "bi", "yi", "ybi"], "a column takes a format");
    run(&mut s, "home.bold", json!({"range": "5:5", "on": false}));
    assert_eq!(looks(&s, cells), ["", "yi", "i", "yi", "ybi"], "a row loses its format");
    assert_eq!(looks(&reopened(&s), cells), ["", "yi", "i", "yi", "ybi"]);
}

#[test]
fn a_sheet_with_a_format_as_a_whole_keeps_it_in_its_rows() {
    let mut s = s();
    run(&mut s, "home.bold", json!({"range": "2:2"}));
    run(&mut s, "home.fillColor", json!({"range": "A1:XFD1048576", "color": "FFFF00"}));
    assert_eq!(looks(&s, ["A1", "B2", "XFD2"]), ["y", "yb", "yb"]);
    run(&mut s, "home.italic", json!({"range": "3:3"}));
    assert_eq!(looks(&s, ["A1", "B2", "A3", "XFD3"]), ["y", "yb", "yi", "yi"]);
    let stored = s.doc().unwrap().wb.active().unwrap().cells.len();
    assert_eq!(stored, 0, "the row says it for all of its cells");
}

#[test]
fn a_format_of_nearly_every_row_or_column_leaves_the_others_alone() {
    let stored = |s: &Session| s.doc().unwrap().wb.active().unwrap().cells.len();
    let mut s = s();
    yellow_column(&mut s);
    run(&mut s, "home.fillColor", json!({"range": "D:F", "color": "FFFF00"}));
    run(&mut s, "home.italic", json!({"range": "4:4"}));
    run(&mut s, "cell.set", json!({"cell": "C1", "input": "Title"}));
    // Every row but the first two: four million cells of the columns with a fill cross them.
    run(&mut s, "home.bold", json!({"range": "3:1048576"}));
    let cells = ["A1", "B1", "C1", "D2", "A3", "B3", "XFD9", "F1048576", "A4", "B4"];
    let shown = ["", "y", "", "y", "b", "yb", "b", "yb", "bi", "ybi"];
    assert_eq!(looks(&s, cells), shown);
    assert!(stored(&s) < 50, "{} cells", stored(&s));
    assert_eq!(looks(&reopened(&s), cells), shown);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(looks(&s, ["B2", "B3", "A4"]), ["y", "y", "i"]);

    // Every column but the first, over many rows with a format.
    let mut s = crate::tests::s();
    run(&mut s, "home.italic", json!({"range": "1:300"}));
    run(&mut s, "home.bold", json!({"range": "B:XFD"}));
    let cells = ["A1", "B1", "XFD300", "A301", "B301"];
    assert_eq!(looks(&s, cells), ["i", "bi", "bi", "", "b"]);
    assert_eq!((stored(&s), looks(&reopened(&s), cells)), (300, looks(&s, cells)));
    // And without it again.
    run(&mut s, "edit.clearFormats", json!({"range": "B:XFD"}));
    assert_eq!(looks(&s, cells), ["i", "", "", "", ""]);
    run(&mut s, "home.fillColor", json!({"range": "A:B", "color": "FFFF00"}));
    run(&mut s, "edit.clearFormats", json!({"range": "2:1048576"}));
    assert_eq!(looks(&s, ["A1", "B1", "A2", "B2", "B1048576"]), ["yi", "y", "", "", ""]);
}

#[test]
fn a_format_of_the_last_column_is_not_the_one_of_the_rows() {
    let mut s = s();
    run(&mut s, "home.bold", json!({"range": "XFD:XFD"}));
    run(&mut s, "home.italic", json!({"range": "1:20"}));
    assert_eq!(looks(&s, ["A1", "XFD1", "XFD20", "XFD21"]), ["i", "bi", "bi", "b"]);
    assert_eq!(s.doc().unwrap().wb.active().unwrap().cells.len(), 20);
}

#[test]
fn inserted_cells_look_like_the_ones_before_them() {
    let mut s = s();
    yellow_column(&mut s);
    run(&mut s, "home.bold", json!({"range": "C2:D3"}));
    run(&mut s, "cell.set", json!({"cell": "C3", "input": "Text"}));
    run(&mut s, "home.italic", json!({"range": "3:3"}));
    run(&mut s, "home.insertRows", json!({"rows": "4:5"}));
    let cells = ["A4", "B4", "C4", "D5", "E5", "C6"];
    assert_eq!(looks(&s, cells), ["i", "yi", "bi", "bi", "i", ""]);
    assert!(s.doc().unwrap().wb.active().unwrap().value(CellRef::parse("C4").unwrap()).is_empty(), "their formats, not what they say");
    run(&mut s, "home.insertColumns", json!({"cols": "E:E"}));
    assert_eq!(looks(&s, ["E1", "E2", "E3", "E4"]), ["", "b", "bi", "bi"]);
    // Nothing is before the first row, and a part of a row takes the formats of the part before it.
    run(&mut s, "home.insertRows", json!({"rows": "1:1"}));
    assert_eq!(looks(&s, ["A1", "C1", "C3"]), ["", "", "b"]);
    run(&mut s, "home.insertCells", json!({"range": "C5:C6", "shift": "down"}));
    assert_eq!(looks(&s, ["C5", "C6", "C7", "D6"]), ["bi", "bi", "bi", "bi"]);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "home.insertCells", json!({"range": "F3", "shift": "right"}));
    assert_eq!(looks(&s, ["F3", "G3"]), ["b", ""]);
}

#[test]
fn clearing_formats_reaches_the_ones_of_rows_and_columns() {
    let filled = || {
        let mut s = s();
        yellow_column(&mut s);
        run(&mut s, "home.bold", json!({"range": "3:3"}));
        s
    };
    let cells = ["B1", "B2", "B3", "C2", "C3"];
    assert_eq!(looks(&filled(), cells), ["y", "y", "yb", "", "b"]);
    for (id, range, left) in [
        ("edit.clearFormats", "B2:C3", ["y", "", "", "", ""]),
        ("edit.clearAll", "B2", ["y", "", "yb", "", "b"]),
        ("edit.clearFormats", "B:B", ["", "", "", "", "b"]),
        ("edit.clearFormats", "3:3", ["y", "y", "", "", ""]),
        ("edit.clearFormats", "A1:XFD1048576", ["", "", "", "", ""]),
        ("edit.clearContents", "B2:C3", ["y", "y", "yb", "", "b"]),
    ] {
        let mut s = filled();
        run(&mut s, id, json!({"range": range}));
        assert_eq!(looks(&s, cells), left, "{id} of {range}");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(looks(&s, cells), ["y", "y", "yb", "", "b"], "{id} of {range}, undone");
    }
}

#[test]
fn taking_lines_away_from_a_cell_of_a_line_with_some() {
    let mut s = s();
    let wb = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().wb);
    let lined = wb.styles.derive(StyleId::DEFAULT, |style| style.borders.left = BorderLine { style: BorderStyle::Thin, color: Color::Auto });
    wb.sheet_mut(0).unwrap().cols.entry(1).or_default().style = Some(lined);
    assert_eq!(looks(&s, ["B1", "B2"]), ["|", "|"]);
    run(&mut s, "home.borders", json!({"range": "B2", "preset": "none"}));
    assert_eq!(looks(&s, ["B1", "B2", "B3"]), ["|", "", "|"]);
}

/// A workbook whose default letters are `size` points of `name`, in rows as high as they need, with a text at A1.
fn book_of(name: &str, size: f32, row: f32) -> Workbook {
    let mut wb = Workbook::new();
    let mut normal = Style::default();
    normal.font.name = name.into();
    normal.font.size = size;
    normal.font.minor = false;
    wb.styles = StyleTable::with_default(normal);
    let sheet = wb.sheet_mut(0).unwrap();
    sheet.default_row_height = row;
    sheet.set_value(CellRef::new(0, 0), Value::text("plain"));
    wb
}

fn with(wb: Workbook) -> Session {
    let mut s = s();
    s.doc_mut().unwrap().wb = std::sync::Arc::new(wb);
    s
}

#[test]
fn normal_is_the_style_the_workbook_starts_from() {
    let mut s = with(book_of("Liberation Sans", 10.0, 17.0));
    run(&mut s, "home.bold", json!({"range": "A1"}));
    run(&mut s, "home.cellStyle", json!({"range": "A1", "name": "Normal"}));
    let id = |s: &Session| s.doc().unwrap().wb.active().unwrap().style_id(CellRef::new(0, 0));
    assert_eq!(id(&s), StyleId::DEFAULT);
    // The others are that one with a change.
    for (name, size) in [("Good", 10.0), ("Total", 10.0), ("Heading 1", 15.0), ("Accent2", 10.0)] {
        run(&mut s, "home.cellStyle", json!({"range": "A1", "name": name}));
        let wb = &s.doc().unwrap().wb;
        let font = &wb.styles.get(id(&s)).font;
        assert_eq!((font.name.as_str(), font.size), ("Liberation Sans", size), "{name}");
    }
}

#[test]
fn rows_of_the_workbooks_own_letters_keep_the_height_made_for_them() {
    let mut s = with(book_of("Liberation Sans", 14.0, 23.0));
    let height = |s: &Session, row: u32| s.doc().unwrap().wb.active().unwrap().row_height(row);
    run(&mut s, "cell.set", json!({"cell": "A2", "input": "typed"}));
    assert_eq!((height(&s, 0), height(&s, 1)), (23.0, 23.0));
    // Larger letters still grow their row, and it goes back with them.
    run(&mut s, "home.fontSize", json!({"range": "A2", "size": 28}));
    assert!(height(&s, 1) > 45.0);
    run(&mut s, "home.fontSize", json!({"range": "A2", "size": 14}));
    assert_eq!(height(&s, 1), 23.0);
    // A default height too small for the letters is no height for them.
    let mut s = with(book_of("Liberation Sans", 14.0, 15.0));
    run(&mut s, "cell.set", json!({"cell": "A2", "input": "typed"}));
    assert!(height(&s, 1) > 20.0, "{}", height(&s, 1));
}

#[test]
fn a_height_the_file_worked_out_stays() {
    // 14 points in rows of 23 and of 12 pixels, neither set by hand, among rows of 11 points. Excel shows the second one so low too.
    let mut wb = Workbook::new();
    let large = wb.styles.derive(StyleId::DEFAULT, |style| style.font.size = 14.0);
    let sheet = wb.sheet_mut(0).unwrap();
    for (row, height) in [(0, 23.0), (1, 12.0)] {
        sheet.set_value(CellRef::new(row, 0), Value::text("large"));
        sheet.set_style(CellRef::new(row, 0), large);
        sheet.rows.entry(row).or_default().size = Some(height);
    }
    let s = opened(&gridcraft_xlsx::write_xlsx(&wb).unwrap());
    let sheet = s.doc().unwrap().wb.active().unwrap();
    assert!((sheet.row_height(0) - 23.0).abs() < 0.1, "{}", sheet.row_height(0));
    assert!((sheet.row_height(1) - 12.0).abs() < 0.1, "{}", sheet.row_height(1));
}
