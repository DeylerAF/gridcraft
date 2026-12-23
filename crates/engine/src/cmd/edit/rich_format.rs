//! `cell.formatText`: the formats of some characters of a text cell (Excel's rich text, one word
//! bold or red inside a cell).

use std::sync::Arc;

use gridcraft_core::Value;
use gridcraft_model::{Cell, Color, Font, RichRun, RichText, Underline, VertAlign};
use serde_json::{Value as Json, json};

use super::{EngineError, Result, Session, bad, cell_param_on, edit, locked_cell_error, target_sheet};

/// The largest font size Excel keeps, in points.
const MAX_SIZE: f64 = 409.0;

/// What `cell.formatText` changes in the characters it covers. A property that is `None` stays.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Change {
    /// Takes away the characters' own formats: they show the cell's font again.
    pub clear: bool,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    pub color: Option<Color>,
    pub size: Option<f32>,
    pub name: Option<String>,
    pub vert: Option<VertAlign>,
}

impl Change {
    /// The font of a character with this change applied to `f`.
    fn apply(&self, f: &mut Font) {
        if let Some(b) = self.bold {
            f.bold = b;
        }
        if let Some(i) = self.italic {
            f.italic = i;
        }
        if let Some(u) = self.underline {
            f.underline = if u { Underline::Single } else { Underline::None };
        }
        if let Some(s) = self.strike {
            f.strike = s;
        }
        if let Some(c) = self.color {
            f.color = c;
        }
        if let Some(size) = self.size {
            f.size = size;
        }
        if let Some(name) = &self.name {
            f.name = name.clone();
        }
        if let Some(v) = self.vert {
            f.vert = v;
        }
    }

    /// The change the parameters of `cell.formatText` ask for.
    pub(crate) fn from_params(p: &Json) -> Result<Change> {
        let flag = |k: &str| p.get(k).and_then(Json::as_bool);
        let mut change = Change {
            clear: flag("clear").unwrap_or(false),
            bold: flag("bold"),
            italic: flag("italic"),
            underline: flag("underline"),
            strike: flag("strike"),
            ..Change::default()
        };
        if let Some(text) = p.get("color") {
            change.color = Some(parse_color(text.as_str().ok_or_else(|| bad("cell.formatText", "`color` is text: RRGGBB or auto"))?)?);
        }
        if let Some(size) = p.get("size") {
            let n = size
                .as_f64()
                .filter(|n| n.is_finite() && *n >= 1.0)
                .ok_or_else(|| bad("cell.formatText", "`size` is a number of points, 1 or more"))?;
            change.size = Some(n.min(MAX_SIZE) as f32);
        }
        if let Some(name) = p.get("name") {
            let name = name.as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or_else(|| bad("cell.formatText", "`name` is a font name"))?;
            change.name = Some(name.chars().take(31).collect());
        }
        if let Some(v) = p.get("vert") {
            change.vert = Some(match v.as_str() {
                Some("sub") => VertAlign::Subscript,
                Some("super") => VertAlign::Superscript,
                Some("none") => VertAlign::Baseline,
                _ => return Err(bad("cell.formatText", "`vert` is sub, super or none")),
            });
        }
        Ok(change)
    }
}

/// `RRGGBB` (with or without `#`), or `auto` for the automatic colour.
fn parse_color(text: &str) -> Result<Color> {
    if text.eq_ignore_ascii_case("auto") {
        return Ok(Color::Auto);
    }
    let hex = text.strip_prefix('#').unwrap_or(text);
    // Exactly six hex digits: from_str_radix alone would also take a leading sign.
    match u32::from_str_radix(hex, 16) {
        Ok(v) if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) => Ok(Color::Rgb(v)),
        _ => Err(bad("cell.formatText", "`color` is RRGGBB or auto")),
    }
}

/// The runs of `cell` after `change` is applied to its characters `start..end` (Unicode characters,
/// `end` not included). A character's font is its run's font, or the cell's own `base` font. A run
/// whose font comes out equal to `base` has none; neighbours with equal fonts are one run. `None`
/// when no character keeps a font of its own. Refuses a cell that holds no text (a number, nothing,
/// a formula or Python code) and a range outside the text.
pub(crate) fn formatted_runs(
    cell: &Cell,
    base: &Font,
    start: usize,
    end: usize,
    change: &Change,
) -> std::result::Result<Option<Arc<RichText>>, String> {
    if cell.formula.is_some() || cell.py.is_some() {
        return Err("Formats of parts of a text can only be set on a text cell, not on a formula or Python cell.".into());
    }
    let Value::Text(text) = &cell.value else {
        return Err("Formats of parts of a text can only be set on a cell with text.".into());
    };
    let chars: Vec<char> = text.chars().collect();
    if start >= end || end > chars.len() {
        return Err(format!("The characters {start} to {end} are not in the text, which has {} characters.", chars.len()));
    }
    // A stale run (see Cell::rich_runs) is no run: the characters start plain.
    let mut fonts: Vec<Option<Font>> = match cell.rich_runs() {
        Some(runs) => runs.iter().flat_map(|r| r.text.chars().map(move |_| r.font.clone())).collect(),
        None => vec![None; chars.len()],
    };
    for font in fonts.iter_mut().take(end).skip(start) {
        *font = if change.clear {
            None
        } else {
            let mut f = font.clone().unwrap_or_else(|| base.clone());
            change.apply(&mut f);
            Some(f)
        };
    }
    let runs = chars.iter().zip(fonts).map(|(ch, font)| RichRun { text: ch.to_string(), font: font.filter(|f| f != base) }).collect();
    Ok(RichText::from_runs(runs))
}

/// `cell.formatText`: sets the formats of the characters `start..end` of a text cell.
pub(super) fn format_text(s: &mut Session, p: &Json) -> Result<Json> {
    let sheet = target_sheet(s, p)?;
    let at = match cell_param_on(s, p, "cell", sheet)? {
        Some(c) => c,
        None => s.doc()?.selection.active,
    };
    let index = |k: &str| {
        p.get(k).and_then(Json::as_u64).map(|n| n as usize).ok_or_else(|| bad("cell.formatText", format!("missing `{k}`, the character number")))
    };
    let (start, end) = (index("start")?, index("end")?);
    let change = Change::from_params(p)?;
    let d = s.doc()?;
    if let Some(sh) = d.wb.sheet(sheet)
        && sh.is_protected()
        && d.wb.styles.get(sh.style_id(at)).protection.locked
        && let Some(m) = locked_cell_error(sh, at, &d.unlocked_ranges)
    {
        return Err(EngineError::Other(m));
    }
    edit(s, |cx| {
        let base = cx.wb.styles.get(cx.wb.sheet(sheet).map(|sh| sh.style_id(at)).unwrap_or_default()).font.clone();
        let cell = cx.wb.sheet(sheet).and_then(|sh| sh.cell(at)).cloned().unwrap_or_default();
        let rich = formatted_runs(&cell, &base, start, end, &change).map_err(EngineError::Other)?;
        let sh = cx.sheet_mut(sheet)?;
        let mut cell = cell;
        cell.rich = rich;
        sh.set_cell(at, cell);
        cx.touch(sheet, at);
        Ok(())
    })?;
    Ok(json!({"cell": at.a1(), "start": start, "end": end}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_cell(text: &str) -> Cell {
        Cell::value(Value::text(text))
    }

    fn base() -> Font {
        Font::default()
    }

    /// The bold flag of each character, as `B` and `.`, for a cell after a change.
    fn bold_map(cell: &Cell) -> String {
        let text = cell.value.as_text().unwrap_or_default();
        let fonts: Vec<Option<Font>> =
            cell.rich_runs().map(|runs| runs.iter().flat_map(|r| r.text.chars().map(move |_| r.font.clone())).collect()).unwrap_or_default();
        text.chars().enumerate().map(|(i, _)| if fonts.get(i).cloned().flatten().is_some_and(|f| f.bold) { 'B' } else { '.' }).collect()
    }

    fn with(cell: &Cell, start: usize, end: usize, change: &Change) -> Cell {
        let mut out = cell.clone();
        out.rich = formatted_runs(cell, &base(), start, end, change).expect("formats");
        out
    }

    fn bold() -> Change {
        Change { bold: Some(true), ..Change::default() }
    }

    #[test]
    fn a_range_takes_the_change_and_the_rest_stays_plain() {
        let cell = text_cell("hello world");
        let out = with(&cell, 6, 11, &bold());
        assert_eq!(bold_map(&out), "......BBBBB");
        assert_eq!(out.rich_runs().map(|r| r.len()), Some(2));
    }

    #[test]
    fn changes_join_and_splits_keep_the_other_properties() {
        let cell = text_cell("abcdef");
        let red = Change { color: Some(Color::Rgb(0xFF0000)), ..Change::default() };
        let first = with(&cell, 0, 4, &red);
        let both = with(&first, 2, 6, &bold());
        let runs = both.rich_runs().expect("runs");
        assert_eq!(runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["ab", "cd", "ef"]);
        // cd: red and bold; ef: bold only; ab: red only.
        assert!(runs[1].font.as_ref().is_some_and(|f| f.bold && f.color == Color::Rgb(0xFF0000)));
        assert!(runs[2].font.as_ref().is_some_and(|f| f.bold && f.color == Color::Auto));
        assert_eq!(runs[0].font.as_ref().map(|f| f.color), Some(Color::Rgb(0xFF0000)));
    }

    #[test]
    fn a_font_equal_to_the_cells_own_has_none_and_a_text_without_any_has_no_rich_text() {
        let cell = text_cell("abc");
        let out = with(&cell, 0, 3, &bold());
        let undone = formatted_runs(&out, &base(), 0, 3, &Change { bold: Some(false), ..Change::default() }).expect("formats");
        assert!(undone.is_none(), "the characters are plain again, so the cell has no rich text");
    }

    #[test]
    fn clear_takes_the_formats_away() {
        let cell = with(&text_cell("abcd"), 0, 4, &bold());
        let cleared = formatted_runs(&cell, &base(), 1, 3, &Change { clear: true, ..Change::default() }).expect("formats");
        let out = Cell { rich: cleared, ..cell };
        assert_eq!(bold_map(&out), "B..B");
    }

    #[test]
    fn a_number_a_formula_or_a_range_outside_the_text_is_refused() {
        let number = Cell::value(Value::Number(2.0));
        assert!(formatted_runs(&number, &base(), 0, 1, &bold()).is_err());
        let mut formula = text_cell("x");
        formula.formula = Some(Arc::new(gridcraft_model::Formula::new("=1")));
        assert!(formatted_runs(&formula, &base(), 0, 1, &bold()).is_err());
        assert!(formatted_runs(&text_cell("abc"), &base(), 1, 4, &bold()).is_err());
        assert!(formatted_runs(&text_cell("abc"), &base(), 2, 2, &bold()).is_err());
    }

    #[test]
    fn characters_are_counted_not_bytes() {
        let cell = text_cell("aé日b");
        assert_eq!(bold_map(&with(&cell, 1, 3, &bold())), ".BB.");
    }

    #[test]
    fn colours_sizes_and_positions_parse_or_are_refused() {
        assert_eq!(parse_color("auto").ok(), Some(Color::Auto));
        assert_eq!(parse_color("#00FF7F").ok(), Some(Color::Rgb(0x00FF7F)));
        assert!(parse_color("red").is_err());
        // from_str_radix takes a leading sign, which is not a hex digit.
        assert!(parse_color("+FFFFF").is_err());
        assert!(parse_color("#+00000").is_err());
        let bad_vert = Change::from_params(&json!({"vert": "middle"}));
        assert!(bad_vert.is_err());
        let sub = Change::from_params(&json!({"vert": "sub", "size": 999})).expect("valid");
        assert_eq!((sub.vert, sub.size), (Some(VertAlign::Subscript), Some(409.0)));
    }
}
