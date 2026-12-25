//! A sheet that hides the rows nobody uses ends where the ones somebody uses do: the keys stop there, and what is inserted
//! or shown there is seen.

use gridcraft_core::{CellRef, MAX_ROWS};
use gridcraft_engine::Session;
use gridcraft_engine::model::Sheet;
use serde_json::json;

/// A form of ten rows.
fn form() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["name"], ["city"]]})).unwrap();
    let sheet = std::sync::Arc::make_mut(&mut s.active_mut().unwrap().wb).sheet_mut(0).unwrap();
    sheet.hides_unused_rows = true;
    sheet.show_rows(0, 9);
    s
}

fn sheet(s: &Session) -> &Sheet {
    s.doc().unwrap().wb.active().unwrap()
}

/// How many of the first rows are shown, when no other one is.
fn shown(s: &Session) -> u32 {
    let rows: Vec<u32> = (0..60).chain([MAX_ROWS - 1]).filter(|row| !sheet(s).is_row_hidden(*row)).collect();
    assert!(rows.iter().copied().eq(0..rows.len() as u32), "{rows:?}");
    rows.len() as u32
}

fn active(s: &Session) -> String {
    s.doc().unwrap().selection.active.a1()
}

#[test]
fn the_keys_stay_where_rows_are_shown() {
    let mut s = form();
    s.execute("selection.set", json!({"range": "A9"})).unwrap();
    for expected in ["A10", "A10"] {
        s.execute("selection.move", json!({"dr": 1, "dc": 0})).unwrap();
        assert_eq!(active(&s), expected);
    }
    s.execute("selection.set", json!({"range": "B4"})).unwrap();
    s.execute("selection.move", json!({"dr": 30, "dc": 0})).unwrap();
    assert_eq!(active(&s), "B10", "a page down");
    s.execute("selection.set", json!({"range": "B4"})).unwrap();
    s.execute("selection.move", json!({"dr": 1, "dc": 0, "jump": true})).unwrap();
    assert_eq!(active(&s), "B10", "the end of the sheet");
    s.execute("selection.set", json!({"range": "B9"})).unwrap();
    for _ in 0..3 {
        s.execute("selection.move", json!({"dr": 1, "dc": 0, "extend": true})).unwrap();
    }
    assert_eq!(s.doc().unwrap().selection.a1(), "B9:B10");
}

#[test]
fn what_is_inserted_or_shown_is_seen() {
    let mut s = form();
    s.execute("home.insertRows", json!({"rows": "3:4"})).unwrap();
    assert_eq!(shown(&s), 12);
    s.execute("home.insertRows", json!({"rows": "1:1"})).unwrap();
    assert_eq!(shown(&s), 13);
    s.execute("home.deleteRows", json!({"rows": "2:4"})).unwrap();
    assert_eq!(shown(&s), 10, "the ones that come up are not used");
    s.execute("home.unhideRows", json!({"rows": "11:12"})).unwrap();
    assert_eq!(shown(&s), 12);
    s.execute("home.hideRows", json!({"rows": "11:12"})).unwrap();
    assert_eq!(shown(&s), 10);
    s.execute("home.unhideRows", json!({"rows": format!("1:{MAX_ROWS}")})).unwrap();
    assert!(!sheet(&s).hides_unused_rows && !sheet(&s).is_row_hidden(MAX_ROWS - 1));
}

/// A row is as high as its letters need, and as the others when they are small again: never hidden for that.
#[test]
fn a_row_fitted_to_its_text_stays_shown() {
    let mut s = form();
    let usual = sheet(&s).default_row_height;
    s.execute("home.fontSize", json!({"range": "A2", "size": 40})).unwrap();
    assert!(sheet(&s).row_height(1) > 1.5 * usual);
    s.execute("home.fontSize", json!({"range": "A2", "size": 11})).unwrap();
    assert_eq!((sheet(&s).row_height(1), shown(&s)), (usual, 10));
    s.execute("home.autofitRowHeight", json!({"rows": "1:10"})).unwrap();
    assert_eq!((sheet(&s).row_height(1), shown(&s)), (usual, 10));
    // A text in a row nobody sees does not show it.
    s.execute("range.setValues", json!({"range": "A30", "values": [["below"]]})).unwrap();
    s.execute("home.fontSize", json!({"range": "A30", "size": 40})).unwrap();
    assert!(sheet(&s).is_row_hidden(29) && sheet(&s).value(CellRef::new(29, 0)).display() == "below");
}

#[test]
fn sorted_and_grouped_rows_stay_shown() {
    let mut s = form();
    s.execute("home.rowHeight", json!({"rows": "1:1", "height": 40})).unwrap();
    let high = sheet(&s).row_height(0);
    s.execute("data.sort", json!({"range": "A1:A2", "keys": [{"column": "A"}], "header": false})).unwrap();
    assert_eq!(sheet(&s).value(CellRef::new(0, 0)).display(), "city");
    assert_eq!((sheet(&s).row_height(1), shown(&s)), (high, 10));
    s.execute("data.group", json!({"rows": "4:6"})).unwrap();
    s.execute("data.hideDetail", json!({"rows": "4:6"})).unwrap();
    assert!((3..6).all(|row| sheet(&s).is_row_hidden(row)));
    s.execute("data.showDetail", json!({"rows": "4:6"})).unwrap();
    assert_eq!(shown(&s), 10);
}
