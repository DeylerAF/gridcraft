//! The room a text with formats of its parts takes: each part in its own letters.

use gridcraft_model::{Font, RichRun};

/// The width in points of a `piece` of the text of `runs` ([`crate::display::rich_runs`]), which begins at its byte `at`.
pub(crate) fn width(runs: &[RichRun], at: usize, piece: &str, measure: impl Fn(&str, &Font) -> f32) -> f32 {
    let end = at + piece.len();
    let mut from = 0;
    let mut width = 0.0;
    for run in runs {
        let to = from + run.text.len();
        if at < to
            && end > from
            && let Some(font) = &run.font
            && let Some(part) = run.text.get(at.max(from) - from..end.min(to) - from)
        {
            width += measure(part, font);
        }
        from = to;
    }
    width
}

/// The size of the largest letters of the text.
pub(crate) fn largest(runs: &[RichRun]) -> f32 {
    runs.iter().filter(|run| !run.text.is_empty()).filter_map(|run| run.font.as_ref()).map(|font| font.size).fold(0.0, f32::max)
}

/// Where a line or a word of `text` begins in it.
pub(crate) fn offset(text: &str, piece: &str) -> usize {
    (piece.as_ptr() as usize).saturating_sub(text.as_ptr() as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;
    use gridcraft_core::CellRef;
    use serde_json::json;

    fn run(text: &str, size: f32) -> RichRun {
        RichRun { text: text.into(), font: Some(Font { size, ..Font::default() }) }
    }

    #[test]
    fn each_part_is_measured_in_its_own_letters() {
        let runs = [run("one ", 10.0), run("twö", 20.0), run(" three", 10.0)];
        let measure = |part: &str, font: &Font| part.chars().count() as f32 * font.size;
        let text = "one twö three";
        assert_eq!(width(&runs, 0, text, measure), 40.0 + 60.0 + 60.0);
        assert_eq!(width(&runs, offset(text, &text[2..9]), &text[2..9], measure), 20.0 + 60.0 + 10.0);
        assert_eq!(width(&runs, 0, "", measure), 0.0);
        assert_eq!(largest(&runs), 20.0);
        assert_eq!(largest(&[]), 0.0);
    }

    #[test]
    fn a_large_word_raises_its_row_and_widens_its_column() {
        let mut session = Session::new();
        session.new_workbook();
        let at = |cell: &str| CellRef::parse(cell).unwrap();
        let mut size = |cell: &str, large: bool| {
            let runs = json!([run("a ", 11.0), run("word", if large { 24.0 } else { 11.0 })]);
            session.run("cell.set", json!({"cell": cell, "input": "a word", "runs": runs})).unwrap();
            session.run("home.autofitColumnWidth", json!({"cols": cell.trim_end_matches(char::is_numeric)})).unwrap();
            let book = session.active().unwrap().wb.clone();
            (book.sheets[0].row_height(at(cell).row), book.sheets[0].col_width(at(cell).col))
        };
        let (plain, large) = (size("B2", false), size("D4", true));
        assert_eq!(plain.0, gridcraft_model::DEFAULT_ROW_HEIGHT);
        assert!(large.0 > plain.0 * 1.8, "{plain:?} {large:?}");
        assert!(large.1 > plain.1 * 1.5, "{plain:?} {large:?}");
        // the row goes back once the word is as small as the others
        assert_eq!(size("D4", false).0, plain.0);
    }

    #[test]
    fn large_words_take_more_lines() {
        let mut session = Session::new();
        session.new_workbook();
        session.run("home.wrapText", json!({"range": "A1:A2", "on": true})).unwrap();
        for (cell, size) in [("A1", 11.0), ("A2", 22.0)] {
            let runs = json!([run("short ", 11.0), run("and some more words", size)]);
            session.run("cell.set", json!({"cell": cell, "input": "short and some more words", "runs": runs})).unwrap();
        }
        let sheet = session.active().unwrap().wb.sheets[0].clone();
        assert!(sheet.row_height(1) > sheet.row_height(0) * 2.5, "{} {}", sheet.row_height(0), sheet.row_height(1));
    }
}
