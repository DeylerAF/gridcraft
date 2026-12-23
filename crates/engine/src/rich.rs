//! Rich text in the engine: the formats of some parts of a text cell, carried through edits. The
//! model keeps the runs (`Cell::rich`); this module decides what a new text keeps.

use gridcraft_core::Value;
use gridcraft_model::{Cell, Font, RichRun, RichText};

/// The font of each character of `runs`' text (a run without its own font gives `None`).
fn char_fonts(runs: &[RichRun]) -> Vec<Option<Font>> {
    runs.iter().flat_map(|r| r.text.chars().map(move |_| r.font.clone())).collect()
}

/// Gives `new` the runs it keeps when it replaces `old` (the cell's content before the edit). Only a
/// plain text keeps runs; a number, a formula or Python code has none. The characters that the old
/// and new texts share at the start and at the end keep their formats. The characters typed in
/// between take the format of the character before them, or of the one after them at the very
/// start, as Excel does.
pub(crate) fn carry_over(old: Option<&Cell>, new: &mut Cell) {
    new.rich = None;
    let (Value::Text(new_text), None, None) = (&new.value, &new.formula, &new.py) else {
        return;
    };
    let Some(old) = old else {
        return;
    };
    let (Some(runs), Value::Text(old_text)) = (old.rich_runs(), &old.value) else {
        return;
    };
    let old_fonts = char_fonts(runs);
    let old_chars: Vec<char> = old_text.chars().collect();
    let new_chars: Vec<char> = new_text.chars().collect();
    let prefix = old_chars.iter().zip(&new_chars).take_while(|(a, b)| a == b).count();
    let suffix = old_chars
        .iter()
        .rev()
        .zip(new_chars.iter().rev())
        .take_while(|(a, b)| a == b)
        .count()
        .min(old_chars.len() - prefix)
        .min(new_chars.len() - prefix);
    let new_len = new_chars.len();
    let font_at = |i: usize| old_fonts.get(i).cloned().flatten();
    let mut out = Vec::with_capacity(new_len);
    for (i, ch) in new_chars.iter().enumerate() {
        let font = if i < prefix {
            font_at(i)
        } else if i >= new_len - suffix {
            font_at(old_chars.len() - (new_len - i))
        } else if prefix > 0 {
            font_at(prefix - 1)
        } else if suffix > 0 {
            font_at(old_chars.len() - suffix)
        } else {
            None
        };
        out.push(RichRun { text: ch.to_string(), font });
    }
    new.rich = RichText::from_runs(out);
}

/// The largest font size Excel keeps, in points.
const MAX_SIZE: f32 = 409.0;

/// The `runs` a program gives `cell.set` along with a text it edited with its formats: each a piece of
/// the text and, when it is not the cell's own, its whole font. `None` when there are none.
pub(crate) fn given_runs(p: &serde_json::Value) -> std::result::Result<Option<Vec<RichRun>>, String> {
    match p.get("runs") {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(runs) => serde_json::from_value(runs.clone()).map(Some).map_err(|e| format!("`runs`: {e}")),
    }
}

/// Gives `cell` the runs it was entered with, in place of the ones it carried over. They are taken only
/// while they join to the text the cell holds: a number, a formula or a text that was cut or read as
/// something else has none. A font equal to `base`, the cell's own, is no font of a run.
pub(crate) fn take_runs(runs: Vec<RichRun>, base: &Font, cell: &mut Cell) {
    cell.rich = None;
    let (Value::Text(text), None, None) = (&cell.value, &cell.formula, &cell.py) else {
        return;
    };
    let joined: String = runs.iter().map(|r| r.text.as_str()).collect();
    if joined != text.as_ref() {
        return;
    }
    let own = |mut font: Font| {
        font.size = if font.size.is_finite() { font.size.clamp(1.0, MAX_SIZE) } else { base.size };
        (font != *base).then_some(font)
    };
    cell.rich = RichText::from_runs(runs.into_iter().map(|r| RichRun { text: r.text, font: r.font.and_then(own) }).collect());
}

/// The runs of the cell at `c`, when they are still a true rich text of its text (a formula or a
/// number has none): what a copy or a move takes along.
pub(crate) fn kept_at(sh: &gridcraft_model::Sheet, c: gridcraft_core::CellRef) -> Option<std::sync::Arc<RichText>> {
    sh.cell(c).filter(|x| x.rich_runs().is_some()).and_then(|x| x.rich.clone())
}

/// Takes the runs of the cell at `c` away when it has some: a paste of formats only leaves the
/// text plain.
pub(crate) fn drop_runs(sh: &mut gridcraft_model::Sheet, c: gridcraft_core::CellRef) {
    if let Some(mut cell) = sh.cell(c).filter(|x| x.rich.is_some()).cloned() {
        cell.rich = None;
        sh.set_cell(c, cell);
    }
}

/// A style change to a whole cell (`f`, a font command) reaches the runs of the cell at `c` too, as
/// in Excel: each run's font is changed as the cell's own font is, and the run's other properties
/// stay. `old` and `new` are the cell's style before and after. A run that comes out equal to the
/// cell's new font has none.
pub(crate) fn restyle_cell_runs(
    sh: &mut gridcraft_model::Sheet,
    c: gridcraft_core::CellRef,
    old: &gridcraft_model::Style,
    new: &gridcraft_model::Style,
    f: &dyn Fn(&mut gridcraft_model::Style),
) {
    let Some(cell) = sh.cell(c).cloned() else {
        return;
    };
    let Some(runs) = cell.rich_runs() else {
        return;
    };
    let changed: Vec<RichRun> = runs
        .iter()
        .map(|r| {
            let mut st = old.clone();
            if let Some(font) = &r.font {
                st.font = font.clone();
            }
            f(&mut st);
            RichRun { text: r.text.clone(), font: Some(st.font).filter(|font| *font != new.font) }
        })
        .collect();
    let mut cell = cell;
    cell.rich = RichText::from_runs(changed);
    sh.set_cell(c, cell);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bold() -> Font {
        Font { bold: true, ..Font::default() }
    }

    /// `text` with its bold characters (`bold` gives a font to each char in the range).
    fn cell_with(text: &str, bold_chars: std::ops::Range<usize>) -> Cell {
        let mut cell = Cell::value(Value::text(text));
        let runs: Vec<RichRun> =
            text.chars().enumerate().map(|(i, ch)| RichRun { text: ch.to_string(), font: bold_chars.contains(&i).then(bold) }).collect();
        cell.rich = RichText::from_runs(runs);
        cell
    }

    /// The bold flags of `cell`'s characters, as a string of `B` and `.`.
    fn bold_map(cell: &Cell) -> String {
        let fonts = cell.rich_runs().map(char_fonts).unwrap_or_default();
        let text = cell.value.as_text().unwrap_or_default();
        text.chars().enumerate().map(|(i, _)| if fonts.get(i).cloned().flatten().is_some_and(|f| f.bold) { 'B' } else { '.' }).collect()
    }

    fn replaced(old: &Cell, text: &str) -> Cell {
        let mut new = Cell::value(Value::text(text));
        carry_over(Some(old), &mut new);
        new
    }

    #[test]
    fn shared_start_and_end_keep_their_formats() {
        let old = cell_with("abcdef", 1..3); // ".BB..."
        // Typed XY between the shared b and e: the middle takes the format of the char before (b, bold).
        assert_eq!(bold_map(&replaced(&old, "abXYef")), ".BBB..");
        // Appended after f, which is plain: the new text is plain there.
        assert_eq!(bold_map(&replaced(&old, "abcdefgh")), ".BB.....");
    }

    #[test]
    fn typed_text_takes_the_format_of_the_character_before_it() {
        let old = cell_with("abc", 0..1); // "B.."
        // Q replaces b, typed after the bold a: bold.
        assert_eq!(bold_map(&replaced(&old, "aQc")), "BB.");
        // Appended after the plain c: plain.
        assert_eq!(bold_map(&replaced(&old, "abcQ")), "B...");
    }

    #[test]
    fn at_the_very_start_typed_text_takes_the_format_of_the_character_after_it() {
        let old = cell_with("bc", 0..2); // "BB"
        assert_eq!(bold_map(&replaced(&old, "xbc")), "BBB");
        let plain = cell_with("bc", 0..0);
        assert_eq!(bold_map(&replaced(&plain, "xbc")), "...");
    }

    #[test]
    fn a_number_or_empty_text_drops_the_runs() {
        let old = cell_with("abc", 0..3);
        let mut number = Cell::value(Value::Number(4.0));
        carry_over(Some(&old), &mut number);
        assert!(number.rich.is_none());
        let mut empty = Cell::value(Value::text(""));
        carry_over(Some(&old), &mut empty);
        assert!(empty.rich.is_none());
    }

    #[test]
    fn a_cell_without_runs_or_with_a_formula_keeps_none() {
        let plain = Cell::value(Value::text("abc"));
        assert!(replaced(&plain, "abd").rich.is_none());
        let mut formula = Cell::value(Value::text("abc"));
        formula.formula = Some(std::sync::Arc::new(gridcraft_model::Formula::new("=1")));
        let old = cell_with("abc", 0..3);
        carry_over(Some(&old), &mut formula);
        assert!(formula.rich.is_none());
    }

    #[test]
    fn replacing_with_the_same_text_keeps_every_run() {
        let old = cell_with("abc", 1..2);
        let kept = replaced(&old, "abc");
        assert_eq!(kept.rich, old.rich);
    }
}
