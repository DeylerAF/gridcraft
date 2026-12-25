//! What a filter says of its columns belongs to the columns: it goes with them when columns are inserted, deleted or moved.

use gridcraft_core::{CellRef, RangeRef};
use gridcraft_engine::Session;
use gridcraft_engine::model::{NoButton, Sheet};
use serde_json::json;

/// Names in A, amounts in B and notes in C, below their headings.
fn list() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["name", "amount", "note"], ["a", 1, "x"], ["b", 2, "y"], ["c", 3, "x"]]}))
        .unwrap();
    s
}

fn sheet(s: &Session) -> &Sheet {
    s.doc().unwrap().wb.active().unwrap()
}

fn sheet_mut(s: &mut Session) -> &mut Sheet {
    std::sync::Arc::make_mut(&mut s.active_mut().unwrap().wb).sheet_mut(0).unwrap()
}

fn hidden(s: &Session) -> Vec<u32> {
    (0..8).filter(|row| sheet(s).is_row_hidden(*row)).map(|row| row + 1).collect()
}

/// A filter of the list by its notes, whose names have no button.
fn filtered() -> Session {
    let mut s = list();
    s.execute("data.filter", json!({"range": "A1:C4"})).unwrap();
    s.execute("data.filterBy", json!({"column": "C", "values": ["x"]})).unwrap();
    sheet_mut(&mut s).autofilter.as_mut().unwrap().no_button = vec![(0, NoButton::Hidden)];
    assert_eq!(hidden(&s), [3]);
    s
}

/// The columns the sheet's filter has a criterion for, and the ones without a button.
fn columns(s: &Session) -> (Vec<u32>, Vec<u32>) {
    let af = sheet(s).autofilter.as_ref().unwrap();
    (af.criteria.iter().map(|(col, _)| *col).collect(), af.no_button.iter().map(|(col, _)| *col).collect())
}

#[test]
fn a_filter_follows_its_columns() {
    let mut s = filtered();
    s.execute("home.insertColumns", json!({"cols": "B:B"})).unwrap();
    assert_eq!(sheet(&s).autofilter.as_ref().unwrap().range, RangeRef::parse("A1:D4").unwrap());
    assert_eq!(columns(&s), (vec![3], vec![0]), "the notes are the fourth column now");
    s.execute("data.reapply", json!({})).unwrap();
    assert_eq!(hidden(&s), [3]);
    s.execute("home.deleteColumns", json!({"cols": "A:B"})).unwrap();
    assert_eq!(sheet(&s).autofilter.as_ref().unwrap().range, RangeRef::parse("A1:B4").unwrap());
    assert_eq!(columns(&s), (vec![1], vec![]), "the names and what was said of them are gone");
    // The deleted columns, the filter applied again and the inserted column.
    for _ in 0..3 {
        s.execute("edit.undo", json!({})).unwrap();
    }
    assert_eq!(columns(&s), (vec![2], vec![0]));
    s.execute("sheet.moveColumns", json!({"cols": "C:C", "before": 0})).unwrap();
    assert_eq!(sheet(&s).value(CellRef::new(0, 0)).display(), "note");
    assert_eq!(hidden(&s), [3]);
}

#[test]
fn rows_show_again_when_the_column_that_hid_them_is_deleted() {
    let mut s = filtered();
    s.execute("home.rowHeight", json!({"rows": "4:4", "height": 0})).unwrap();
    let by_hand = hidden(&s);
    s.execute("home.deleteColumns", json!({"cols": "B:B"})).unwrap();
    assert_eq!((columns(&s).0, hidden(&s)), (vec![1], by_hand.clone()), "another column hides nothing");
    s.execute("home.deleteColumns", json!({"cols": "B:B"})).unwrap();
    assert!(columns(&s).0.is_empty());
    assert_eq!(hidden(&s), by_hand.into_iter().filter(|row| *row != 3).collect::<Vec<_>>());
}

#[test]
fn a_filter_of_a_table_follows_its_columns() {
    let mut s = list();
    s.execute("insert.table", json!({"range": "A1:C4", "header": true})).unwrap();
    s.execute("data.filterBy", json!({"table": "Table1", "column": "C", "values": ["x"]})).unwrap();
    // As a file has it: the criteria are the table's.
    let sheet = sheet_mut(&mut s);
    let criteria = sheet.autofilter.take().unwrap().criteria;
    sheet.tables[0].filter = criteria;
    sheet.tables[0].columns[0].no_button = Some(NoButton::Hidden);
    s.execute("home.insertColumns", json!({"cols": "A:B"})).unwrap();
    s.execute("home.insertColumns", json!({"cols": "D:D"})).unwrap();
    let table = &self::sheet(&s).tables[0];
    assert_eq!(table.range, RangeRef::parse("C1:F4").unwrap());
    assert_eq!(table.filter.iter().map(|(col, _)| *col).collect::<Vec<_>>(), [3]);
    let shown: Vec<bool> = (2..6).map(|col| self::sheet(&s).has_filter_button(CellRef::new(0, col))).collect();
    assert_eq!(shown, [false, true, true, true]);
}

#[test]
fn turning_the_filter_of_a_table_on_shows_every_button() {
    let mut s = list();
    s.execute("insert.table", json!({"range": "A1:C4", "header": true})).unwrap();
    sheet_mut(&mut s).tables[0].columns[1].no_button = Some(NoButton::Hidden);
    let shown = |s: &Session| (0..3).filter(|col| sheet(s).has_filter_button(CellRef::new(0, *col))).count();
    assert_eq!(shown(&s), 2);
    s.execute("selection.set", json!({"cell": "A2"})).unwrap();
    for expected in [0, 3] {
        s.execute("data.filter", json!({})).unwrap();
        assert_eq!(shown(&s), expected);
    }
}
