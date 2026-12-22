//! Rich text cells in the engine: a plain edit keeps the formats it shares with the old text, a
//! replace does the same, and the runs a program draws come with their fonts resolved.

use gridcraft_core::{CellRef, Value};
use gridcraft_model::{Cell, Font, RichRun, RichText};
use serde_json::json;

use super::{s, v};
use crate::Session;

/// Puts a text cell with the given `(text, bold)` runs at `a` on the first sheet.
fn put_rich(s: &mut Session, a: &str, runs: &[(&str, bool)]) {
    let text: String = runs.iter().map(|(t, _)| *t).collect();
    let mut cell = Cell::value(Value::text(text));
    let runs = runs.iter().map(|(t, bold)| RichRun { text: t.to_string(), font: bold.then(|| Font { bold: true, ..Font::default() }) }).collect();
    cell.rich = RichText::from_runs(runs);
    let wb = std::sync::Arc::make_mut(&mut s.doc_mut().expect("doc").wb);
    wb.sheet_mut(0).expect("sheet").cells.set(CellRef::parse(a).expect("ref"), cell);
}

/// The text of each run of `a` with whether it is bold (`None` when the cell has no runs).
fn bold_runs(s: &Session, a: &str) -> Option<Vec<(String, bool)>> {
    let cell = s.doc().ok()?.wb.sheet(0)?.cell(CellRef::parse(a)?)?;
    Some(cell.rich_runs()?.iter().map(|r| (r.text.clone(), r.font.as_ref().is_some_and(|f| f.bold))).collect())
}

#[test]
fn a_plain_edit_keeps_the_formats_of_the_characters_it_shares() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("ab", false), ("cd", true)]);
    // XY are typed after the bold d, so they take its format; the shared start stays plain.
    s.execute("cell.set", json!({"cell": "A1", "input": "abcdXY"})).unwrap();
    assert_eq!(v(&s, "A1"), Value::text("abcdXY"));
    assert_eq!(bold_runs(&s, "A1"), Some(vec![("ab".to_string(), false), ("cdXY".to_string(), true)]));
}

#[test]
fn typing_a_number_or_a_formula_over_a_rich_cell_drops_its_runs() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("ab", false), ("cd", true)]);
    s.execute("cell.set", json!({"cell": "A1", "input": "42"})).unwrap();
    assert_eq!(bold_runs(&s, "A1"), None);
    put_rich(&mut s, "A2", &[("xy", true)]);
    s.execute("cell.set", json!({"cell": "A2", "input": "=1+1"})).unwrap();
    assert_eq!(bold_runs(&s, "A2"), None);
}

#[test]
fn replace_keeps_the_formats_of_the_shared_text() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("Hello", true), (" world", false)]);
    s.execute("edit.replace", json!({"what": "world", "with": "there"})).unwrap();
    assert_eq!(v(&s, "A1"), Value::text("Hello there"));
    assert_eq!(bold_runs(&s, "A1"), Some(vec![("Hello".to_string(), true), (" there".to_string(), false)]));
}

#[test]
fn a_rich_cell_draws_with_its_runs_resolved_to_the_cell_font() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("plain ", false), ("bold", true)]);
    let doc = s.doc().expect("doc");
    let sheet = doc.wb.sheet(0).expect("sheet");
    let at = CellRef::parse("A1").expect("ref");
    let runs = crate::display::rich_runs(&doc.wb, sheet, at, None).expect("runs");
    let base = doc.wb.styles.get(sheet.cell(at).expect("cell").style).font.clone();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].font.as_ref(), Some(&base), "a run without its own font takes the cell's font");
    assert!(runs[1].font.as_ref().is_some_and(|f| f.bold));
    // A plain cell has no runs to draw.
    assert!(crate::display::rich_runs(&doc.wb, sheet, CellRef::parse("B1").expect("ref"), None).is_none());
}

#[test]
fn format_text_formats_the_characters_and_one_undo_takes_it_back() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("hello world", false)]);
    s.execute("cell.formatText", json!({"cell": "A1", "start": 6, "end": 11, "bold": true})).unwrap();
    assert_eq!(bold_runs(&s, "A1"), Some(vec![("hello ".to_string(), false), ("world".to_string(), true)]));
    assert_eq!(v(&s, "A1"), Value::text("hello world"), "the text itself is unchanged");
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(bold_runs(&s, "A1"), None);
}

#[test]
fn format_text_refuses_a_number_and_a_range_outside_the_text() {
    let mut s = s();
    s.execute("cell.set", json!({"cell": "A1", "input": "42"})).unwrap();
    assert!(s.execute("cell.formatText", json!({"cell": "A1", "start": 0, "end": 1, "bold": true})).is_err());
    put_rich(&mut s, "A2", &[("abc", false)]);
    assert!(s.execute("cell.formatText", json!({"cell": "A2", "start": 1, "end": 9, "bold": true})).is_err());
    assert!(s.execute("cell.formatText", json!({"cell": "A2", "start": 0, "bold": true})).is_err(), "end is required");
}
