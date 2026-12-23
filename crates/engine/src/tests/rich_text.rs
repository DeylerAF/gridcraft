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
fn a_text_edited_with_its_formats_is_entered_with_them() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("one ", false), ("two", true), (" three", false)]);
    let bold = Font { bold: true, ..Font::default() };
    let run = |text: &str, font: Option<&Font>| RichRun { text: text.to_string(), font: font.cloned() };
    let named = |runs: &[(&str, bool)]| Some(runs.iter().map(|(text, bold)| (text.to_string(), *bold)).collect::<Vec<_>>());
    // Both ends of the text change: the middle keeps its format, which the two texts alone do not tell.
    let runs = [run("1 ", None), run("two", Some(&bold)), run(" 3", Some(&Font::default()))];
    s.execute("cell.set", json!({"cell": "A1", "input": "1 two 3", "runs": runs})).unwrap();
    assert_eq!(bold_runs(&s, "A1"), named(&[("1 ", false), ("two", true), (" 3", false)]));
    // A font equal to the cell's own is not kept as one of the run, and it is all one step.
    assert_eq!(runs_on(&s, 0, "A1").expect("runs")[2].1, None);
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(bold_runs(&s, "A1"), named(&[("one ", false), ("two", true), (" three", false)]));
    // Runs that are not the ones of the text, or that come with a number, are not taken.
    s.execute("cell.set", json!({"cell": "A1", "input": "other", "runs": runs})).unwrap();
    assert_eq!((v(&s, "A1"), bold_runs(&s, "A1")), (Value::text("other"), None));
    s.execute("cell.set", json!({"cell": "B1", "input": "12", "runs": [run("12", Some(&bold))]})).unwrap();
    assert_eq!((v(&s, "B1"), bold_runs(&s, "B1")), (Value::Number(12.0), None));
    // The apostrophe that makes a text of a number is not in the text, nor in the runs.
    s.execute("cell.set", json!({"cell": "B2", "input": "'12", "runs": [run("1", None), run("2", Some(&bold))]})).unwrap();
    assert_eq!(bold_runs(&s, "B2"), named(&[("1", false), ("2", true)]));
    // A size no letter has is brought back to one it can have; runs of another shape are refused.
    let huge = Font { size: 1e9, ..Font::default() };
    s.execute("cell.set", json!({"cell": "B3", "input": "x", "runs": [run("x", Some(&huge))]})).unwrap();
    assert_eq!(runs_on(&s, 0, "B3").expect("runs")[0].1.as_ref().map(|f| f.size), Some(409.0));
    assert!(s.execute("cell.set", json!({"cell": "B3", "input": "y", "runs": [{"font": 3}]})).is_err());
    assert_eq!(v(&s, "B3"), Value::text("x"));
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

/// The runs of cell `a` on sheet `sheet`, each with its font (`None` = the cell's own font).
fn runs_on(s: &Session, sheet: usize, a: &str) -> Option<Vec<(String, Option<Font>)>> {
    let cell = s.doc().ok()?.wb.sheet(sheet)?.cell(CellRef::parse(a)?)?;
    Some(cell.rich_runs()?.iter().map(|r| (r.text.clone(), r.font.clone())).collect())
}

fn bold_of(runs: &[(String, Option<Font>)]) -> Vec<(String, bool)> {
    runs.iter().map(|(t, f)| (t.clone(), f.as_ref().is_some_and(|f| f.bold))).collect()
}

#[test]
fn a_font_command_on_the_cell_keeps_each_run_its_own_formats() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("ab", false), ("cd", true)]);
    s.execute("home.italic", json!({"range": "A1", "on": true})).unwrap();
    let runs = runs_on(&s, 0, "A1").expect("still rich");
    // The plain run now has exactly the cell's font (italic), so it has none of its own; the bold
    // run keeps its bold and gains the italic.
    assert_eq!(runs[0].1, None);
    assert!(runs[1].1.as_ref().is_some_and(|f| f.bold && f.italic));
    assert_eq!(bold_of(&runs), vec![("ab".to_string(), false), ("cd".to_string(), true)]);
}

#[test]
fn undo_of_a_font_command_on_the_cell_brings_its_runs_back() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("ab", false), ("cd", true)]);
    let before = runs_on(&s, 0, "A1");
    s.execute("home.italic", json!({"range": "A1", "on": true})).unwrap();
    assert_ne!(runs_on(&s, 0, "A1"), before, "the command changed the runs");
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(runs_on(&s, 0, "A1"), before);
}

#[test]
fn undo_of_a_format_text_command_brings_its_runs_back() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("ab", false), ("cd", true)]);
    let before = runs_on(&s, 0, "A1");
    s.execute("cell.formatText", json!({"cell": "A1", "start": 1, "end": 3, "bold": false})).unwrap();
    assert_ne!(runs_on(&s, 0, "A1"), before, "the command changed the runs");
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(runs_on(&s, 0, "A1"), before);
}

#[test]
fn clear_formats_takes_the_runs_away_and_undo_brings_them_back() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("ab", false), ("cd", true)]);
    s.execute("edit.clearFormats", json!({"range": "A1"})).unwrap();
    assert_eq!(runs_on(&s, 0, "A1"), None);
    assert_eq!(v(&s, "A1"), Value::text("abcd"));
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(bold_of(&runs_on(&s, 0, "A1").expect("back")), vec![("ab".to_string(), false), ("cd".to_string(), true)]);
}

#[test]
fn paste_all_carries_the_runs_and_paste_values_or_formats_do_not() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("ab", false), ("cd", true)]);
    s.execute("edit.copy", json!({"range": "A1"})).unwrap();
    s.execute("edit.pasteSpecial", json!({"what": "values", "at": "B1"})).unwrap();
    assert_eq!(runs_on(&s, 0, "B1"), None, "paste values drops the runs");
    assert_eq!(v(&s, "B1"), Value::text("abcd"));
    s.execute("edit.pasteSpecial", json!({"what": "all", "at": "C1"})).unwrap();
    assert_eq!(bold_of(&runs_on(&s, 0, "C1").expect("pasted all")), vec![("ab".to_string(), false), ("cd".to_string(), true)]);
    // Formats only: the destination's text keeps its value and loses its runs.
    put_rich(&mut s, "D1", &[("xy", true)]);
    s.execute("edit.pasteSpecial", json!({"what": "formats", "at": "D1"})).unwrap();
    assert_eq!(runs_on(&s, 0, "D1"), None, "paste formats drops the runs");
    assert_eq!(v(&s, "D1"), Value::text("xy"));
}

#[test]
fn cut_and_paste_move_the_runs() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("ab", false), ("cd", true)]);
    s.execute("edit.cut", json!({"range": "A1"})).unwrap();
    s.execute("edit.paste", json!({"at": "B2"})).unwrap();
    assert_eq!(runs_on(&s, 0, "A1"), None);
    assert_eq!(bold_of(&runs_on(&s, 0, "B2").expect("moved")), vec![("ab".to_string(), false), ("cd".to_string(), true)]);
}

#[test]
fn sort_and_insert_rows_carry_the_runs_with_their_cells() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("ba", false), ("se", true)]);
    s.execute("cell.set", json!({"cell": "A2", "input": "apple"})).unwrap();
    s.execute("data.sortAscending", json!({"range": "A1:A2"})).unwrap();
    assert_eq!(v(&s, "A1"), Value::text("apple"));
    assert_eq!(bold_of(&runs_on(&s, 0, "A2").expect("sorted with its cell")), vec![("ba".to_string(), false), ("se".to_string(), true)]);
    s.execute("home.insertRows", json!({"rows": "1:1"})).unwrap();
    assert_eq!(bold_of(&runs_on(&s, 0, "A3").expect("shifted down")), vec![("ba".to_string(), false), ("se".to_string(), true)]);
}

#[test]
fn a_copied_sheet_keeps_the_runs() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("ab", false), ("cd", true)]);
    s.execute("sheet.move", json!({"to": 1, "copy": true})).unwrap();
    assert_eq!(bold_of(&runs_on(&s, 1, "A1").expect("copy has runs")), vec![("ab".to_string(), false), ("cd".to_string(), true)]);
}

#[test]
fn copy_as_html_and_a_saved_page_wrap_each_formatted_run_in_a_span() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("a<", false), ("b", true)]);
    let out = s.execute("edit.copy", json!({"range": "A1", "html": true})).unwrap();
    let html = out["html"].as_str().expect("copy as html");
    assert!(html.contains("a&lt;<span style=\"font-weight:bold;\">b</span>"), "{html}");
    let page = crate::io::to_html(&s.doc().expect("doc").wb, 0).expect("page");
    assert!(page.contains("a&lt;<span style=\"font-weight:bold;\">b</span>"), "{page}");
}

#[test]
fn a_run_span_states_only_the_formats_that_differ_from_the_cell() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("x", false), ("y", true)]);
    s.execute("home.italic", json!({"range": "A1", "on": true})).unwrap();
    let out = s.execute("edit.copy", json!({"range": "A1", "html": true})).unwrap();
    let html = out["html"].as_str().expect("copy as html");
    // The cell is italic now, so its cell carries the italic and the bold run's span
    // states only its bold.
    assert!(html.contains("font-style:italic;"), "{html}");
    assert!(html.contains("x<span style=\"font-weight:bold;\">y</span>"), "{html}");
}

#[test]
fn a_copy_fill_keeps_the_runs_and_the_values_and_formats_fills_drop_them() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("ab", false), ("cd", true)]);
    let bold_ab_cd = vec![("ab".to_string(), false), ("cd".to_string(), true)];
    s.execute("edit.autoFill", json!({"source": "A1", "target": "A1:B1", "mode": "copy"})).unwrap();
    assert_eq!(bold_of(&runs_on(&s, 0, "B1").expect("copy fill keeps the runs")), bold_ab_cd);
    s.execute("edit.autoFill", json!({"source": "A1", "target": "A1:C1", "mode": "values"})).unwrap();
    assert_eq!(v(&s, "C1"), Value::text("abcd"));
    assert_eq!(runs_on(&s, 0, "C1"), None, "a values fill drops the runs");
    assert_eq!(runs_on(&s, 0, "B1"), None, "and the copy it writes over");
    put_rich(&mut s, "D1", &[("xy", true)]);
    s.execute("edit.autoFill", json!({"source": "A1", "target": "A1:D1", "mode": "formats"})).unwrap();
    assert_eq!(runs_on(&s, 0, "D1"), None, "a formats fill drops the target's runs");
    assert_eq!(v(&s, "D1"), Value::text("xy"), "its text is kept");
    // Each undo takes back one fill: the values fill first, which brings the copy's runs back.
    s.execute("edit.undo", json!({})).unwrap();
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(bold_of(&runs_on(&s, 0, "B1").expect("the copy's runs are back")), bold_ab_cd);
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(runs_on(&s, 0, "B1"), None, "the copy fill is undone too");
}

#[test]
fn pasting_copied_html_reads_the_text_of_a_formatted_cell_without_its_markup() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("a<", false), ("b", true)]);
    let out = s.execute("edit.copy", json!({"range": "A1", "html": true})).unwrap();
    let html = out["html"].as_str().expect("copy as html");
    // The spans are not text: a paste from this HTML gets the cell's text, decoded. The runs
    // themselves do not come back from HTML (a limit: HTML carries the formats, the paste does not).
    let cells = crate::clip_html::table_cells(html, 1, 1);
    assert_eq!(cells[0][0].text, "a<b");
}

#[test]
fn deleting_a_row_above_moves_the_runs_up_with_their_cell() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("gone", false)]);
    put_rich(&mut s, "A2", &[("ab", false), ("cd", true)]);
    s.execute("home.deleteRows", json!({"rows": "1:1"})).unwrap();
    assert_eq!(bold_of(&runs_on(&s, 0, "A1").expect("moved up")), vec![("ab".to_string(), false), ("cd".to_string(), true)]);
}

#[test]
fn a_transposed_paste_carries_the_runs_to_their_new_place() {
    let mut s = s();
    put_rich(&mut s, "A1", &[("ab", false), ("cd", true)]);
    s.execute("edit.copy", json!({"range": "A1"})).unwrap();
    s.execute("edit.pasteSpecial", json!({"what": "all", "transpose": true, "at": "C3"})).unwrap();
    assert_eq!(bold_of(&runs_on(&s, 0, "C3").expect("transposed paste keeps the runs")), vec![("ab".to_string(), false), ("cd".to_string(), true)]);
}
