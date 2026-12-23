//! The choice controls: check boxes, option buttons, drop-downs, list boxes, group boxes and labels.

use std::sync::Arc;

use gridcraft_calc::Key;
use gridcraft_core::{CellError, CellRef, Value};
use gridcraft_model::{CheckState, ControlAction, FormControl, MacroInput, Workbook};
use serde_json::{Value as Json, json};

use super::s;
use crate::{EngineError, Session, Trust};

fn id(r: &Json) -> u64 {
    r["control"].as_u64().unwrap()
}

fn err(r: crate::Result<Json>) -> String {
    r.unwrap_err().to_string()
}

/// A cell of the active sheet.
fn at(s: &Session, a1: &str) -> Value {
    s.doc().unwrap().wb.active().unwrap().value(CellRef::parse(a1).unwrap())
}

/// The control `id` as control.list reports it.
fn entry(s: &mut Session, id: u64) -> Json {
    let all = s.execute("control.list", json!({})).unwrap();
    all.as_array().unwrap().iter().find(|c| c["id"].as_u64() == Some(id)).cloned().unwrap()
}

/// The option buttons of the group `id` belongs to, as the engine groups them.
fn group(s: &Session, id: u64) -> Vec<u32> {
    crate::cmd::controls::group_of(s.doc().unwrap().wb.active().unwrap(), id as u32)
}

/// Sheet A1:A3 holds `apple`, 2 and `pear`: a list's items as shown.
fn fruit(s: &mut Session) {
    s.execute("cell.set", json!({"cell": "A1", "input": "apple"})).unwrap();
    s.execute("cell.set", json!({"cell": "A2", "input": "2"})).unwrap();
    s.execute("cell.set", json!({"cell": "A3", "input": "pear"})).unwrap();
}

/// A macro that writes `ran` to H1 when it runs.
fn ping(s: &mut Session) {
    s.execute("macro.save", json!({"name": "Ping", "steps": [{"command": "cell.set", "params": {"cell": "H1", "input": "ran"}}]})).unwrap();
}

#[test]
fn check_box_writes_true_false_and_mixed_and_follows_its_cell() {
    let mut s = s();
    let c = id(&s.execute("insert.checkBoxControl", json!({"at": "D2", "link": "$B$1", "text": "Agree"})).unwrap());
    assert_eq!(at(&s, "B1"), Value::Empty);
    s.execute("control.setValue", json!({"id": c, "value": true})).unwrap();
    assert_eq!(at(&s, "B1"), Value::Bool(true));
    assert_eq!(entry(&mut s, c)["value"], json!(true));
    s.execute("control.setValue", json!({"id": c, "value": false})).unwrap();
    assert_eq!(at(&s, "B1"), Value::Bool(false));
    s.execute("control.setValue", json!({"id": c, "value": "mixed"})).unwrap();
    assert_eq!(at(&s, "B1"), Value::Error(CellError::NA));
    assert_eq!(entry(&mut s, c)["value"], json!("mixed"));
    // The cell moves the box: TRUE checks it again.
    s.execute("cell.set", json!({"cell": "B1", "input": "TRUE"})).unwrap();
    assert_eq!(entry(&mut s, c)["value"], json!(true));
    // Anything but true, false or "mixed" is refused, and the cell keeps its value.
    assert!(err(s.execute("control.setValue", json!({"id": c, "value": 3}))).contains("true, false or"));
    assert_eq!(at(&s, "B1"), Value::Bool(true));
}

#[test]
fn option_buttons_group_by_their_box_and_write_their_position() {
    let mut s = s();
    s.execute("insert.groupBox", json!({"at": "A1", "width": 240.0, "height": 120.0, "text": "Size"})).unwrap();
    let small = id(&s
        .execute("insert.optionButton", json!({"at": "A1", "dx": 10.0, "dy": 10.0, "width": 100.0, "height": 18.0, "text": "Small", "link": "$B$1"}))
        .unwrap());
    let large = id(&s
        .execute("insert.optionButton", json!({"at": "A1", "dx": 10.0, "dy": 40.0, "width": 100.0, "height": 18.0, "text": "Large", "link": "$B$1"}))
        .unwrap());
    let loose = id(&s.execute("insert.optionButton", json!({"at": "A20", "text": "Outside", "link": "$B$2"})).unwrap());
    // Inside the box the two form one group; the button outside every box forms a group of its own.
    assert_eq!(group(&s, small), vec![small as u32, large as u32]);
    assert_eq!(group(&s, loose), vec![loose as u32]);
    s.execute("control.setValue", json!({"id": large, "value": true})).unwrap();
    assert_eq!((entry(&mut s, small)["value"].clone(), entry(&mut s, large)["value"].clone()), (json!(false), json!(true)));
    assert_eq!(at(&s, "B1"), Value::Number(2.0));
    s.execute("control.setValue", json!({"id": small, "value": true})).unwrap();
    assert_eq!(at(&s, "B1"), Value::Number(1.0));
    assert_eq!(entry(&mut s, large)["value"], json!(false));
    // Choosing the button outside writes its own group's cell and leaves the box alone.
    s.execute("control.setValue", json!({"id": loose, "value": true})).unwrap();
    assert_eq!(at(&s, "B2"), Value::Number(1.0));
    assert_eq!(at(&s, "B1"), Value::Number(1.0));
    // A group is cleared by choosing another of it, so false is refused.
    assert!(err(s.execute("control.setValue", json!({"id": small, "value": false}))).contains("chosen"));
    // The shared cell moves the choice: position 2 chooses Large.
    s.execute("cell.set", json!({"cell": "B1", "input": "2"})).unwrap();
    assert_eq!(entry(&mut s, large)["value"], json!(true));
    assert_eq!(entry(&mut s, small)["value"], json!(false));
}

#[test]
fn drop_down_lists_its_source_cells_as_shown_and_writes_a_position() {
    let mut s = s();
    fruit(&mut s);
    let d = id(&s.execute("insert.dropDownControl", json!({"at": "D2", "source": "$A$1:$A$3", "link": "$B$1"})).unwrap());
    let e = entry(&mut s, d);
    assert_eq!((e["count"].clone(), e["items"].clone()), (json!(3), json!(["apple", "2", "pear"])));
    s.execute("control.setValue", json!({"id": d, "value": 2})).unwrap();
    assert_eq!(at(&s, "B1"), Value::Number(2.0));
    s.execute("control.setValue", json!({"id": d, "value": 0})).unwrap();
    assert_eq!(at(&s, "B1"), Value::Number(0.0));
    assert!(err(s.execute("control.setValue", json!({"id": d, "value": 4}))).contains("from 0 to 3"));
    // Typing a position into the cell moves the drop-down to it.
    s.execute("cell.set", json!({"cell": "B1", "input": "3"})).unwrap();
    assert_eq!(entry(&mut s, d)["value"], json!(3));
}

#[test]
fn a_list_with_several_choices_keeps_them_and_writes_no_cell() {
    let mut s = s();
    fruit(&mut s);
    let m = id(&s.execute("insert.listBox", json!({"at": "F2", "source": "$A$1:$A$3", "selection": "multi", "link": "$B$5"})).unwrap());
    let r = s.execute("control.setValue", json!({"id": m, "selected": [3, 1, 3]})).unwrap();
    assert_eq!(r["selected"], json!([1, 3]));
    let e = entry(&mut s, m);
    assert_eq!((e["selection"].clone(), e["selected"].clone()), (json!("multi"), json!([1, 3])));
    assert_eq!(at(&s, "B5"), Value::Empty);
    assert!(err(s.execute("control.setValue", json!({"id": m, "selected": [4]}))).contains("from 1 to 3"));
    assert!(err(s.execute("control.setValue", json!({"id": m, "value": 1}))).contains("`selected`"));
    // A single-choice list box writes its one position into its cell.
    let one = id(&s.execute("insert.listBox", json!({"at": "F10", "source": "$A$1:$A$3", "link": "$C$1"})).unwrap());
    s.execute("control.setValue", json!({"id": one, "value": 3})).unwrap();
    assert_eq!(at(&s, "C1"), Value::Number(3.0));
}

#[test]
fn a_list_source_is_bounded_and_a_broken_one_is_refused() {
    let mut s = s();
    // The whole sheet is over a million cells: the list shows 500 of them and counts all.
    let big = id(&s.execute("insert.listBox", json!({"at": "H2", "source": "$A$1:$XFD$1048576", "selection": "multi"})).unwrap());
    let e = entry(&mut s, big);
    assert_eq!(e["items"].as_array().unwrap().len(), 500);
    assert!(e["count"].as_u64().unwrap() > 1_000_000);
    // A source must name a range of this workbook.
    assert!(err(s.execute("insert.dropDownControl", json!({"source": "Nowhere!A1:A3"}))).contains("isn't a range of this workbook"));
    assert!(err(s.execute("insert.dropDownControl", json!({"source": "hello"}))).contains("isn't a range of this workbook"));
    // Positions past the end, and more of them than one command takes, are refused.
    assert!(err(s.execute("control.setValue", json!({"id": big, "selected": [1_048_577]}))).contains("from 1 to 1048576"));
    let many: Vec<u32> = (0..10_001).map(|n| n % 3 + 1).collect();
    assert!(err(s.execute("control.setValue", json!({"id": big, "selected": many}))).contains("at most 10000"));
}

#[test]
fn a_choice_control_refuses_what_its_kind_does_not_have() {
    let mut s = s();
    let checked = id(&s.execute("insert.checkBoxControl", json!({"at": "D2"})).unwrap());
    assert!(err(s.execute("control.format", json!({"id": checked, "min": 0}))).contains("is not a property of this control (Check Box)"));
    assert!(err(s.execute("control.format", json!({"id": checked, "source": "$A$1:$A$3"}))).contains("`source`"));
    let label = id(&s.execute("insert.labelControl", json!({"at": "K1", "text": "Totals"})).unwrap());
    let group_box = id(&s.execute("insert.groupBox", json!({"at": "K5", "text": "Size"})).unwrap());
    assert!(err(s.execute("control.setValue", json!({"id": label, "value": 1}))).contains("has no value"));
    assert!(err(s.execute("control.setValue", json!({"id": group_box, "value": true}))).contains("has no value"));
    assert!(err(s.execute("control.assign", json!({"id": label, "macro": "Ping"}))).contains("does nothing"));
    // A caption takes new text.
    s.execute("control.format", json!({"id": label, "text": "Grand total"})).unwrap();
    assert_eq!(entry(&mut s, label)["text"], json!("Grand total"));
    // A locked control on a protected sheet is refused, as the other kinds are.
    s.execute("review.protectSheet", json!({})).unwrap();
    assert!(err(s.execute("control.format", json!({"id": checked, "text": "x"}))).contains("protected"));
}

#[test]
fn a_choice_runs_its_macro_after_its_value_changes_and_not_before() {
    let mut s = s();
    ping(&mut s);
    let c = id(&s.execute("insert.checkBoxControl", json!({"at": "D2", "link": "$B$1"})).unwrap());
    s.execute("control.assign", json!({"id": c, "macro": "Ping"})).unwrap();
    s.execute("control.setValue", json!({"id": c, "value": true})).unwrap();
    assert_ne!(at(&s, "H1"), Value::Empty);
    // The same value again changes nothing, so nothing runs.
    s.execute("cell.set", json!({"cell": "H1", "input": ""})).unwrap();
    s.execute("control.setValue", json!({"id": c, "value": true})).unwrap();
    assert_eq!(at(&s, "H1"), Value::Empty);
    s.execute("control.setValue", json!({"id": c, "value": false})).unwrap();
    assert_ne!(at(&s, "H1"), Value::Empty);
}

#[test]
fn a_macro_from_a_file_asks_first_and_the_change_waits_for_the_answer() {
    let mut s = s();
    ping(&mut s);
    let c = id(&s.execute("insert.checkBoxControl", json!({"at": "D2", "link": "$B$1"})).unwrap());
    s.execute("control.assign", json!({"id": c, "macro": "Ping"})).unwrap();
    s.doc_mut().unwrap().trust = Trust::FromFile;
    let before = s.doc().unwrap().undo.len();
    let Err(EngineError::Approve(question)) = s.execute("control.setValue", json!({"id": c, "value": true})) else {
        panic!("a macro from a file must ask first");
    };
    assert!(question.contains("came with a workbook you opened"), "{question}");
    // Until it is answered, the box, its cell and the macro's cell are as they were.
    assert_eq!(entry(&mut s, c)["value"], json!(false));
    assert_eq!(at(&s, "B1"), Value::Empty);
    assert_eq!(at(&s, "H1"), Value::Empty);
    assert_eq!(s.doc().unwrap().undo.len(), before);
    s.execute("control.setValue", json!({"id": c, "value": true, "approve": true})).unwrap();
    assert_eq!(at(&s, "B1"), Value::Bool(true));
    assert_ne!(at(&s, "H1"), Value::Empty);
}

/// The link and the source of control `id` on sheet `sheet`.
fn refs_of(s: &Session, sheet: usize, id: u64) -> (Option<String>, Option<String>) {
    let c = s.doc().unwrap().wb.sheet(sheet).unwrap().controls.iter().find(|c| u64::from(c.id) == id).unwrap().clone();
    (c.link, c.source)
}

/// The anchor cell of control `id` on sheet `sheet`.
fn cell_of(s: &Session, sheet: usize, id: u64) -> String {
    let c = s.doc().unwrap().wb.sheet(sheet).unwrap().controls.iter().find(|c| u64::from(c.id) == id).unwrap().clone();
    c.anchor.cell.a1()
}

/// Choice controls follow their cells and sheets the way the older kinds do: insertions, a rename,
/// a cut-move and a deletion that empties the source all update or refuse as they do for buttons.
#[test]
fn choice_controls_follow_their_cells_and_sheets_like_the_others() {
    let mut s = s();
    s.execute("home.insertSheet", json!({"name": "Data"})).unwrap();
    s.execute("sheet.activate", json!({"sheet": 1})).unwrap();
    fruit(&mut s);
    s.execute("sheet.activate", json!({"sheet": 0})).unwrap();
    let check = id(&s.execute("insert.checkBoxControl", json!({"at": "D2", "link": "$B$1"})).unwrap());
    let list = id(&s.execute("insert.dropDownControl", json!({"at": "E2", "source": "Data!$A$1:$A$3", "link": "Data!$B$1"})).unwrap());

    // Inserting a row on this sheet moves the check box's link; the drop-down's cells are on Data.
    s.execute("home.insertRows", json!({"rows": "1:1"})).unwrap();
    assert_eq!(refs_of(&s, 0, check).0.as_deref(), Some("$B$2"));
    assert_eq!(refs_of(&s, 0, list), (Some("Data!$B$1".to_string()), Some("Data!$A$1:$A$3".to_string())));

    // Inserting a row on Data moves the drop-down's source and link.
    s.execute("sheet.activate", json!({"sheet": 1})).unwrap();
    s.execute("home.insertRows", json!({"rows": "1:1"})).unwrap();
    s.execute("sheet.activate", json!({"sheet": 0})).unwrap();
    assert_eq!(refs_of(&s, 0, list), (Some("Data!$B$2".to_string()), Some("Data!$A$2:$A$4".to_string())));

    // A rename of Data rewrites both references.
    s.execute("sheet.rename", json!({"sheet": 1, "name": "Inputs"})).unwrap();
    assert_eq!(refs_of(&s, 0, list), (Some("Inputs!$B$2".to_string()), Some("Inputs!$A$2:$A$4".to_string())));

    // A cut-move of the check box's linked cell takes the link with it.
    s.execute("edit.cut", json!({"range": "B2"})).unwrap();
    s.execute("edit.paste", json!({"at": "G9"})).unwrap();
    assert_eq!(refs_of(&s, 0, check).0.as_deref(), Some("$G$9"));

    // Deleting the rows of the source leaves a reference that is no longer a range: the list is
    // empty, and one undo brings the items back.
    s.execute("sheet.activate", json!({"sheet": 1})).unwrap();
    s.execute("home.deleteRows", json!({"rows": "2:4"})).unwrap();
    s.execute("sheet.activate", json!({"sheet": 0})).unwrap();
    let gone = refs_of(&s, 0, list).1.unwrap();
    assert!(gone.contains("#REF!"), "{gone}");
    assert_eq!(entry(&mut s, list)["count"], json!(0));
    s.execute("edit.undo", json!({})).unwrap();
    s.execute("sheet.activate", json!({"sheet": 0})).unwrap();
    assert_eq!(refs_of(&s, 0, list).1.as_deref(), Some("Inputs!$A$2:$A$4"));
    assert_eq!(entry(&mut s, list)["count"], json!(3));

    // Moving and deleting the check box are object commands, and undo brings a deleted one back.
    s.execute("object.move", json!({"kind": "control", "id": check, "at": "H12"})).unwrap();
    assert_eq!(cell_of(&s, 0, check), "H12");
    let before = s.doc().unwrap().wb.sheet(0).unwrap().controls.len();
    s.execute("object.delete", json!({"kind": "control", "id": check})).unwrap();
    assert_eq!(s.doc().unwrap().wb.sheet(0).unwrap().controls.len(), before - 1);
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(s.doc().unwrap().wb.sheet(0).unwrap().controls.len(), before);
    assert_eq!(cell_of(&s, 0, check), "H12");
}

/// Sets control `id` on the active sheet the way a file loads it: its state or position changes
/// and its linked cell does not.
fn load_state(s: &mut Session, id: u64, f: impl FnOnce(&mut FormControl)) {
    let d = s.doc_mut().unwrap();
    let wb = Arc::make_mut(&mut d.wb);
    let si = wb.active_sheet();
    let c = wb.sheet_mut(si).unwrap().controls.iter_mut().find(|c| u64::from(c.id) == id).unwrap();
    f(c);
}

#[test]
fn option_buttons_with_different_links_share_the_groups_first_link() {
    let mut s = s();
    s.execute("insert.groupBox", json!({"at": "A1", "width": 240.0, "height": 120.0, "text": "Size"})).unwrap();
    let small = id(&s
        .execute("insert.optionButton", json!({"at": "A1", "dx": 10.0, "dy": 10.0, "width": 100.0, "height": 18.0, "text": "Small", "link": "$B$1"}))
        .unwrap());
    let large = id(&s
        .execute("insert.optionButton", json!({"at": "A1", "dx": 10.0, "dy": 40.0, "width": 100.0, "height": 18.0, "text": "Large", "link": "$C$1"}))
        .unwrap());
    let states = |s: &mut Session| (entry(s, small)["value"].clone(), entry(s, large)["value"].clone());
    s.execute("control.setValue", json!({"id": large, "value": true})).unwrap();
    // The group's cell is its first link, B1, so Large writes position 2 there and C1 stays empty;
    // Large is checked at once, as the cell says.
    assert_eq!(at(&s, "B1"), Value::Number(2.0));
    assert_eq!(at(&s, "C1"), Value::Empty);
    assert_eq!(states(&mut s), (json!(false), json!(true)));
    s.execute("cell.set", json!({"cell": "B1", "input": "1"})).unwrap();
    assert_eq!(states(&mut s), (json!(true), json!(false)));
}

#[test]
fn a_control_whose_linked_cell_is_empty_keeps_its_state_through_an_unrelated_edit() {
    let mut s = s();
    let c = id(&s.execute("insert.checkBoxControl", json!({"at": "D2", "link": "$B$1"})).unwrap());
    let d = id(&s.execute("insert.dropDownControl", json!({"at": "E2", "source": "$A$1:$A$3", "link": "$C$1"})).unwrap());
    fruit(&mut s);
    // The state a file brings in: checked and at position 2, with both linked cells empty.
    load_state(&mut s, c, |c| c.state = CheckState::Checked);
    load_state(&mut s, d, |c| c.value = 2);
    assert_eq!((entry(&mut s, c)["value"].clone(), entry(&mut s, d)["value"].clone()), (json!(true), json!(2)));
    s.execute("cell.set", json!({"cell": "Z9", "input": "1"})).unwrap();
    assert_eq!((entry(&mut s, c)["value"].clone(), entry(&mut s, d)["value"].clone()), (json!(true), json!(2)));
    assert_eq!((at(&s, "B1"), at(&s, "C1")), (Value::Empty, Value::Empty));
    // Setting the cell moves the control as before.
    s.execute("cell.set", json!({"cell": "C1", "input": "3"})).unwrap();
    assert_eq!(entry(&mut s, d)["value"], json!(3));
}

#[test]
fn clearing_a_linked_cell_clears_its_control() {
    let mut s = s();
    fruit(&mut s);
    let c = id(&s.execute("insert.checkBoxControl", json!({"at": "D2", "link": "$B$1", "value": true})).unwrap());
    let d = id(&s.execute("insert.dropDownControl", json!({"at": "E2", "source": "$A$1:$A$3", "link": "$C$1", "value": 2})).unwrap());
    assert_eq!((entry(&mut s, c)["value"].clone(), entry(&mut s, d)["value"].clone()), (json!(true), json!(2)));
    // Deleting the content the person edited clears the control, as Excel's blank cell does.
    s.execute("cell.set", json!({"cell": "B1", "input": ""})).unwrap();
    s.execute("cell.set", json!({"cell": "C1", "input": ""})).unwrap();
    assert_eq!((entry(&mut s, c)["value"].clone(), entry(&mut s, d)["value"].clone()), (json!(false), json!(0)));
}

#[test]
fn a_linked_position_past_the_control_range_is_no_choice() {
    let mut s = s();
    let big = id(&s.execute("insert.dropDownControl", json!({"at": "H2", "source": "$A$1:$XFD$1048576", "link": "$B$1"})).unwrap());
    // 2^32 + 1 is more than a control's value takes: it reads as no choice, not as item 1.
    s.execute("cell.set", json!({"cell": "B1", "input": "4294967297"})).unwrap();
    assert_eq!(entry(&mut s, big)["value"], json!(0));
    s.execute("cell.set", json!({"cell": "B1", "input": "1048576"})).unwrap();
    assert_eq!(entry(&mut s, big)["value"], json!(1_048_576));
}

#[test]
fn a_source_with_a_sheet_name_that_needs_quotes_is_stored_quoted() {
    let mut s = s();
    s.execute("home.insertSheet", json!({"name": "My Sheet"})).unwrap();
    s.execute("sheet.activate", json!({"sheet": 1})).unwrap();
    fruit(&mut s);
    s.execute("sheet.activate", json!({"sheet": 0})).unwrap();
    let plain = id(&s.execute("insert.dropDownControl", json!({"at": "D2", "source": "My Sheet!$A$1:$A$3"})).unwrap());
    let quoted = id(&s.execute("insert.dropDownControl", json!({"at": "D5", "source": "'My Sheet'!$A$1:$A$3"})).unwrap());
    // The source is stored as a link is, so Excel and LibreOffice find the list.
    assert_eq!(refs_of(&s, 0, plain).1.as_deref(), Some("'My Sheet'!$A$1:$A$3"));
    assert_eq!(refs_of(&s, 0, quoted).1.as_deref(), Some("'My Sheet'!$A$1:$A$3"));
    assert_eq!(entry(&mut s, plain)["items"], json!(["apple", "2", "pear"]));
}

#[test]
fn an_approval_in_a_macro_step_does_not_approve_a_macro_that_a_control_starts() {
    let mut s = s();
    // The person approves Outer, a macro from a file. Its step gives `approve` to a control whose
    // macro, also from the file, writes Z9: that macro still asks.
    s.execute("macro.save", json!({"name": "Inner", "steps": [{"command": "cell.set", "params": {"cell": "Z9", "input": "x"}}]})).unwrap();
    let c = id(&s.execute("insert.checkBoxControl", json!({"at": "D2", "link": "$B$1"})).unwrap());
    s.execute("control.assign", json!({"id": c, "macro": "Inner"})).unwrap();
    s.execute(
        "macro.save",
        json!({"name": "Outer", "steps": [{"command": "control.setValue", "params": {"id": c, "value": true, "approve": true}}]}),
    )
    .unwrap();
    s.doc_mut().unwrap().trust = Trust::FromFile;
    let e = err(s.execute("macro.run", json!({"name": "Outer", "approve": true})));
    assert!(e.contains("came with a workbook you opened"), "{e}");
    assert_eq!(at(&s, "Z9"), Value::Empty, "the inner macro did not run");
    assert_eq!(at(&s, "B1"), Value::Empty, "the outer run changed nothing");
    // The person's own answer to the inner macro's question still runs it.
    s.execute("control.setValue", json!({"id": c, "value": true, "approve": true})).unwrap();
    assert_ne!(at(&s, "Z9"), Value::Empty);
}

/// Check boxes in a chain: the macro of each one sets the next, and the last has none.
fn chain(s: &mut crate::Session, len: usize) -> Vec<u64> {
    let ids: Vec<u64> = (0..len)
        .map(|k| id(&s.execute("insert.checkBoxControl", json!({"at": format!("D{}", k + 2), "link": format!("B{}", k + 1)})).unwrap()))
        .collect();
    for k in 0..len - 1 {
        s.execute(
            "macro.save",
            json!({"name": format!("Next{k}"), "steps": [{"command": "control.setValue", "params": {"id": ids[k + 1], "value": true}}]}),
        )
        .unwrap();
        s.execute("control.assign", json!({"id": ids[k], "macro": format!("Next{k}")})).unwrap();
    }
    ids
}

#[test]
fn a_chain_of_control_actions_completes_when_short_and_stops_past_its_depth_limit() {
    {
        let mut short = s();
        let ids = chain(&mut short, 3);
        short.execute("control.setValue", json!({"id": ids[0], "value": true})).unwrap();
        assert_eq!(at(&short, "B3"), Value::Bool(true));
    }
    // Each link starts the next macro inside the last one's step; past the limit the whole chain
    // stops, and nothing it changed stays.
    let mut long = s();
    let ids = chain(&mut long, 12);
    let e = err(long.execute("control.setValue", json!({"id": ids[0], "value": true})));
    assert!(e.contains("more than 8 macros or controls"), "{e}");
    assert_eq!(at(&long, "B1"), Value::Empty);
    assert_eq!(at(&long, "B12"), Value::Empty);
}

#[test]
fn a_drop_down_whose_source_is_gone_keeps_the_position_its_cell_names() {
    let mut s = s();
    s.execute("home.insertSheet", json!({"name": "Data"})).unwrap();
    s.execute("sheet.activate", json!({"sheet": 1})).unwrap();
    s.execute("cell.set", json!({"cell": "A1", "input": "apple"})).unwrap();
    s.execute("cell.set", json!({"cell": "A2", "input": "pear"})).unwrap();
    s.execute("sheet.activate", json!({"sheet": 0})).unwrap();
    let d = id(&s.execute("insert.dropDownControl", json!({"at": "E2", "source": "Data!$A$1:$A$2", "link": "$B$1"})).unwrap());
    s.execute("control.setValue", json!({"id": d, "value": 2})).unwrap();
    assert_eq!((entry(&mut s, d)["value"].clone(), at(&s, "B1")), (json!(2), Value::Number(2.0)));
    // Deleting the source leaves no item, but the drop-down keeps the position its cell names.
    s.execute("home.deleteSheet", json!({"sheet": 1})).unwrap();
    assert_eq!((entry(&mut s, d)["count"].clone(), entry(&mut s, d)["value"].clone()), (json!(0), json!(2)));
    assert_eq!(at(&s, "B1"), Value::Number(2.0));
    s.execute("cell.set", json!({"cell": "Z9", "input": "1"})).unwrap();
    assert_eq!((entry(&mut s, d)["value"].clone(), at(&s, "B1")), (json!(2), Value::Number(2.0)));
    // A position the cell names afterwards is taken too, so the two still agree.
    s.execute("cell.set", json!({"cell": "B1", "input": "1"})).unwrap();
    assert_eq!(entry(&mut s, d)["value"], json!(1));
    // Past the control's limit it is no choice, as for any list.
    s.execute("cell.set", json!({"cell": "B1", "input": "4294967297"})).unwrap();
    assert_eq!(entry(&mut s, d)["value"], json!(0));
}

#[test]
#[allow(clippy::disallowed_methods)] // a native-only timing test: the clock is read off wasm
fn a_commit_that_changed_many_cells_stays_quick_with_many_linked_controls_whose_cells_are_empty() {
    let mut s = s();
    // Two thousand check boxes whose cells are empty, so none of them takes a value.
    for k in 0..2_000u32 {
        s.execute("insert.checkBoxControl", json!({"at": format!("D{}", k + 2), "link": format!("Z{}", k + 2)})).unwrap();
    }
    // A commit that changed a million cells: each linked control looks its own empty cell up among
    // them, which must be a set lookup rather than a scan of the whole list.
    let edited: Vec<Key> = (0..1_000_000u32).map(|r| (0usize, CellRef::new(r, 0))).collect();
    let d = s.doc_mut().unwrap();
    let wb = Arc::make_mut(&mut d.wb);
    let start = std::time::Instant::now();
    crate::cmd::controls::sync_linked_values(wb, &edited);
    let took = start.elapsed();
    // A scan of the list for each of them takes minutes; a busy computer may take a second or two for the set.
    assert!(took < std::time::Duration::from_secs(20), "{took:?}");
    assert_eq!(entry(&mut s, 1)["value"], json!(false));
}

#[test]
#[allow(clippy::disallowed_methods)] // a native-only timing test: the clock is read off wasm
fn option_buttons_of_many_group_boxes_are_grouped_and_quick_to_sync_while_no_cell_holds_a_value() {
    let mut s = s();
    let mut boxes = Vec::new();
    for g in 0..300u32 {
        let row = g * 5 + 1;
        boxes.push(id(&s
            .execute("insert.groupBox", json!({"at": format!("F{row}"), "width": 240.0, "height": 60.0, "text": format!("Box {g}")}))
            .unwrap()));
        let mut members = Vec::new();
        for (k, dy) in [10.0, 30.0, 45.0].into_iter().enumerate() {
            members.push(id(&s
                .execute(
                    "insert.optionButton",
                    json!({"at": format!("F{row}"), "dx": 10.0, "dy": dy, "width": 100.0, "height": 18.0, "text": format!("Choice {k}"), "link": format!("B{}", g + 1)}),
                )
                .unwrap()));
        }
        // Each box holds its three buttons, and no other.
        assert_eq!(group(&s, members[0]), members.iter().map(|&m| m as u32).collect::<Vec<_>>());
    }
    assert_eq!(boxes.len(), 300);
    // Their cells are empty, so no group can change: a thousand option buttons in three hundred
    // boxes must not be grouped again for every commit.
    let start = std::time::Instant::now();
    let d = s.doc_mut().unwrap();
    let wb = Arc::make_mut(&mut d.wb);
    for _ in 0..1_000 {
        crate::cmd::controls::sync_linked_values(wb, &[]);
    }
    let took = start.elapsed();
    assert!(took < std::time::Duration::from_secs(20), "{took:?}");
    // A cell that holds a position moves its group's buttons, as before.
    s.execute("cell.set", json!({"cell": "B1", "input": "2"})).unwrap();
    let first = boxes.first().copied().unwrap() + 1;
    assert_eq!(entry(&mut s, first)["value"], json!(false));
    assert_eq!(entry(&mut s, first + 1)["value"], json!(true));
}

#[test]
fn each_group_of_option_buttons_starts_with_a_marked_first_button_in_the_file() {
    let mut s = s();
    s.execute("insert.groupBox", json!({"at": "A1", "width": 240.0, "height": 120.0, "text": "Size"})).unwrap();
    let small = id(&s
        .execute("insert.optionButton", json!({"at": "A1", "dx": 10.0, "dy": 10.0, "width": 100.0, "height": 18.0, "text": "Small", "link": "$B$1"}))
        .unwrap());
    let large = id(&s
        .execute("insert.optionButton", json!({"at": "A1", "dx": 10.0, "dy": 40.0, "width": 100.0, "height": 18.0, "text": "Large", "link": "$B$1"}))
        .unwrap());
    let loose = id(&s.execute("insert.optionButton", json!({"at": "A20", "text": "Outside", "link": "$B$2"})).unwrap());
    let first_of = |wb: &Workbook, id: u64| wb.sheet(0).and_then(|sh| sh.controls.iter().find(|c| u64::from(c.id) == id)).map(|c| c.first_in_group);
    // The first button of each group, in creation order, is marked; the others are not.
    assert_eq!(first_of(&s.doc().unwrap().wb, small), Some(true));
    assert_eq!(first_of(&s.doc().unwrap().wb, large), Some(false));
    assert_eq!(first_of(&s.doc().unwrap().wb, loose), Some(true));
    // The file says the same: the marks are written as firstButton and read back.
    let bytes = gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap();
    let (back, _) = gridcraft_xlsx::read_xlsx(&bytes).unwrap();
    assert_eq!((first_of(&back, small), first_of(&back, large), first_of(&back, loose)), (Some(true), Some(false), Some(true)));
    // Moving the small button out of its box leaves the large one alone in it, so it is the first.
    s.execute("object.move", json!({"kind": "control", "id": small, "at": "A30"})).unwrap();
    assert_eq!((first_of(&s.doc().unwrap().wb, small), first_of(&s.doc().unwrap().wb, large)), (Some(true), Some(true)));
}

/// Check boxes in a binary tree of `depth` levels: the macro of each one starts its two children.
fn tree(s: &mut crate::Session, depth: u32) -> Vec<u64> {
    let n = (1u32 << depth) - 1;
    let ids: Vec<u64> = (0..n)
        .map(|k| id(&s.execute("insert.checkBoxControl", json!({"at": format!("D{}", k + 2), "link": format!("B{}", k + 1)})).unwrap()))
        .collect();
    for k in 0..n {
        let kids: Vec<u64> = [2 * k + 1, 2 * k + 2].into_iter().filter(|&c| c < n).map(|c| ids[c as usize]).collect();
        if kids.is_empty() {
            continue;
        }
        let steps: Vec<Json> = kids.iter().map(|&c| json!({"command": "control.setValue", "params": {"id": c, "value": true}})).collect();
        s.execute("macro.save", json!({"name": format!("Kids{k}"), "steps": steps})).unwrap();
        s.execute("control.assign", json!({"id": ids[k as usize], "macro": format!("Kids{k}")})).unwrap();
    }
    ids
}

#[test]
fn a_click_that_starts_a_binary_tree_of_control_actions_runs_each_node_once() {
    let mut s = s();
    // 255 nodes, eight levels: each node's macro is run once, not once per level above it.
    let ids = tree(&mut s, 8);
    s.execute("control.setValue", json!({"id": ids[0], "value": true})).unwrap();
    // Every node was reached: the last leaf's cell is set.
    assert_eq!(at(&s, "B255"), Value::Bool(true));
    assert!(s.macro_steps < 5_000, "{} steps", s.macro_steps);
}

#[test]
fn an_approval_in_the_command_of_a_control_does_not_approve_the_macro_of_another() {
    let mut s = s();
    s.execute("macro.save", json!({"name": "Inner", "steps": [{"command": "cell.set", "params": {"cell": "Z9", "input": "x"}}]})).unwrap();
    let inner = id(&s.execute("insert.checkBoxControl", json!({"at": "D2", "link": "$B$1"})).unwrap());
    s.execute("control.assign", json!({"id": inner, "macro": "Inner"})).unwrap();
    // The command of the other box was written by whoever made the file, and its `approve` with it.
    let outer = id(&s.execute("insert.checkBoxControl", json!({"at": "D3", "link": "$B$2"})).unwrap());
    let sets = json!({"id": outer, "command": "control.setValue", "params": {"id": inner, "value": true, "approve": true}});
    s.execute("control.assign", sets).unwrap();
    s.doc_mut().unwrap().trust = Trust::FromFile;
    let e = err(s.execute("control.setValue", json!({"id": outer, "value": true})));
    assert!(e.contains("came with a workbook you opened"), "{e}");
    assert_eq!((at(&s, "Z9"), at(&s, "B1"), at(&s, "B2")), (Value::Empty, Value::Empty, Value::Empty));
}

#[test]
fn a_long_chain_of_controls_that_run_commands_is_stopped() {
    let mut s = s();
    // Far more links than the stack of a thread has room for.
    let len = 3_000usize;
    let ids: Vec<u64> = (0..len).map(|k| id(&s.execute("insert.checkBoxControl", json!({"at": format!("D{}", k + 2)})).unwrap())).collect();
    for pair in ids.windows(2) {
        let next = json!({"id": pair[0], "command": "control.setValue", "params": {"id": pair[1], "value": true}});
        s.execute("control.assign", next).unwrap();
    }
    let e = err(s.execute("control.setValue", json!({"id": ids[0], "value": true})));
    assert!(e.contains("more than 8 macros or controls"), "{e}");
    assert_eq!(entry(&mut s, ids[0])["value"], json!(false), "nothing it changed stays");
    // The last eight are a chain that is short enough.
    s.execute("control.setValue", json!({"id": ids[len - 8], "value": true})).unwrap();
    assert_eq!(entry(&mut s, ids[len - 1])["value"], json!(true));
}

#[test]
fn a_control_whose_macro_the_workbook_lacks_still_takes_its_value() {
    let mut s = s();
    let c = id(&s.execute("insert.checkBoxControl", json!({"at": "D2", "link": "$B$1"})).unwrap());
    let slider = id(&s.execute("insert.slider", json!({"at": "D4", "link": "$B$2"})).unwrap());
    // As a workbook with macros of Excel has them: the names are kept, the macros are not run.
    for control in [c, slider] {
        load_state(&mut s, control, |control| {
            control.action = Some(ControlAction::Macro { name: "Refresh".into(), input: MacroInput::Selection, output: None });
        });
    }
    s.doc_mut().unwrap().trust = Trust::FromFile;
    let answer = s.execute("control.setValue", json!({"id": c, "value": true})).unwrap();
    assert_eq!(answer, json!({"value": true, "missingMacro": "Refresh"}));
    s.execute("control.setValue", json!({"id": slider, "value": 7})).unwrap();
    assert_eq!((at(&s, "B1"), at(&s, "B2")), (Value::Bool(true), Value::Number(7.0)));
}

#[test]
fn an_edit_leaves_a_sheet_whose_groups_have_not_changed_as_it_is() {
    let mut s = s();
    s.execute("insert.optionButton", json!({"at": "D2", "text": "One"})).unwrap();
    s.execute("insert.optionButton", json!({"at": "D3", "text": "Two"})).unwrap();
    s.execute("home.insertSheet", json!({"name": "Other"})).unwrap();
    let first = |s: &Session| Arc::as_ptr(&s.doc().unwrap().wb.sheets[0]);
    let before = first(&s);
    s.execute("cell.set", json!({"cell": "A1", "input": "1"})).unwrap();
    assert_eq!(first(&s), before, "the sheet with the buttons is not copied for an edit of the other one");
}

#[test]
fn a_nested_run_that_would_write_over_data_fails_the_click_and_changes_nothing() {
    let mut s = s();
    s.execute("cell.set", json!({"cell": "Z9", "input": "keep"})).unwrap();
    let outer = id(&s.execute("insert.checkBoxControl", json!({"at": "D2", "link": "$B$1"})).unwrap());
    let inner = id(&s.execute("insert.checkBoxControl", json!({"at": "D3", "link": "$B$2"})).unwrap());
    s.execute("macro.save", json!({"name": "Inner", "steps": [{"command": "cell.set", "params": {"cell": "Z9", "input": "over"}}]})).unwrap();
    s.execute("control.assign", json!({"id": inner, "macro": "Inner"})).unwrap();
    s.execute("macro.save", json!({"name": "Outer", "steps": [{"command": "control.setValue", "params": {"id": inner, "value": true}}]})).unwrap();
    s.execute("control.assign", json!({"id": outer, "macro": "Outer"})).unwrap();
    // The nested run's conflict is found inside the click, which is put back as a whole.
    let e = err(s.execute("control.setValue", json!({"id": outer, "value": true})));
    assert!(e.contains("Inner") && e.contains("Z9"), "{e}");
    assert_eq!((at(&s, "Z9"), at(&s, "B1"), at(&s, "B2")), (Value::Text("keep".into()), Value::Empty, Value::Empty));
}
