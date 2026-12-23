//! Conditional formats of ODS files: the `calcext:conditional-formats` block of a sheet read as the
//! model's conditional formats. LibreOffice writes one `calcext:conditional-format` per range set:
//! its conditions are children of it, and its ranges are a space-separated attribute.
//!
//! LibreOffice applies the first condition of a block that holds, so a block of several conditions
//! reads as rules that stop at the first match: every condition but the last has `stop_if_true`.
//! A condition's formulas are relative to its base cell and move to the top-left cell of the
//! block's first range, as the model keeps them (see `validation`).

use craft_odf::units;
use craft_xml::El;
use gridcraft_core::{CellRef, RangeRef};
use gridcraft_model::{BarAxis, BarDirection, BarLook, CfOperator, CfRule, CfValueKind, Color, CondFormat, IconLook, Style};

use super::SheetMap;
use super::styles::CellStyles;
use super::validation::{base_cell, expr_text, shift_text, split_operator};
use super::xml::attr;
use crate::IoError;

/// The most conditional rules one file may hold; the rest are counted and not read.
pub(super) const MAX_RULES: usize = 100_000;
/// The most ranges all the rules of one file may name together; the rest are counted and not read.
pub(super) const MAX_RANGE_ENTRIES: usize = 1_000_000;
/// The most ranges one `calcext:target-range-address` may name; the rest are counted and not read. The
/// writer keeps the same number, so a save names the ranges it leaves out.
pub(super) const MAX_RANGES: usize = 1_024;

/// What is left of one file's room for conditional formats.
#[derive(Default)]
pub(super) struct Room {
    rules: usize,
    ranges: usize,
}

impl Room {
    /// Takes room for one rule naming `ranges` ranges; `false` when the file has no room left.
    pub(super) fn take(&mut self, ranges: usize) -> bool {
        if self.rules >= MAX_RULES || ranges > MAX_RANGE_ENTRIES.saturating_sub(self.ranges) {
            return false;
        }
        self.rules += 1;
        self.ranges += ranges;
        true
    }
}

/// Reads the formats of one `calcext:conditional-formats` element into `out`. A format or a part of
/// one that cannot be read is counted in `unread`, and a range that is not read in `unread_ranges`.
pub(super) fn read_block(
    el: &El,
    out: &mut Vec<CondFormat>,
    room: &mut Room,
    sheets: &SheetMap,
    styles: &CellStyles,
    unread: &mut u64,
    unread_ranges: &mut u64,
) -> Result<(), IoError> {
    for child in el.elements() {
        match child.name.as_str() {
            "calcext:conditional-format" => read_format(child, out, room, sheets, styles, unread, unread_ranges)?,
            _ => *unread += 1,
        }
    }
    Ok(())
}

/// One `calcext:conditional-format`: its ranges and the rules its children state.
fn read_format(
    el: &El,
    out: &mut Vec<CondFormat>,
    room: &mut Room,
    sheets: &SheetMap,
    styles: &CellStyles,
    unread: &mut u64,
    unread_ranges: &mut u64,
) -> Result<(), IoError> {
    let (ranges, left) = match attr(el, "calcext:target-range-address")? {
        Some(text) => target_ranges(text),
        None => (Vec::new(), 0),
    };
    let Some(first) = ranges.first().copied() else {
        *unread += 1;
        return Ok(());
    };
    *unread_ranges += left;
    let mut parts: Vec<(CfRule, bool)> = Vec::new();
    for child in el.elements() {
        let part = match child.name.as_str() {
            "calcext:condition" => condition(child, first, sheets, styles)?.map(|rule| (rule, true)),
            "calcext:date-is" => date_is(child, styles)?.map(|rule| (rule, true)),
            "calcext:color-scale" => colour_scale(child, sheets)?.map(|rule| (rule, false)),
            "calcext:data-bar" => data_bar(child, sheets)?.map(|rule| (rule, false)),
            "calcext:icon-set" => icon_set(child, sheets)?.map(|rule| (rule, false)),
            _ => None,
        };
        match part {
            Some(part) => parts.push(part),
            None => *unread += 1,
        }
    }
    let conditions = parts.iter().filter(|(_, is_condition)| *is_condition).count();
    let mut seen = 0;
    for (rule, is_condition) in parts {
        let stop_if_true = if is_condition {
            seen += 1;
            seen < conditions
        } else {
            false
        };
        if !room.take(ranges.len()) {
            *unread += 1;
            continue;
        }
        out.push(CondFormat { ranges: ranges.clone(), rule, priority: 0, stop_if_true });
    }
    Ok(())
}

/// The ranges of a `calcext:target-range-address` (`Sheet.A1:Sheet.B2`, or one cell), as many as
/// `MAX_RANGES` and as read. Returns them with how many were left out.
fn target_ranges(text: &str) -> (Vec<RangeRef>, u64) {
    let mut out = Vec::new();
    let mut left = 0;
    for token in unquoted_pieces(text, |c| c.is_ascii_whitespace()).filter(|t| !t.is_empty()) {
        match range(token) {
            Some(range) if out.len() < MAX_RANGES => out.push(range),
            _ => left += 1,
        }
    }
    (out, left)
}

/// One range token. The corners may come in either order; the sheet part is not read.
fn range(token: &str) -> Option<RangeRef> {
    let mut corners = unquoted_pieces(token, |c| c == ':');
    let from = corners.next()?;
    let to = corners.next().unwrap_or(from);
    if corners.next().is_some() {
        return None;
    }
    let (a, b) = (cell(from)?, cell(to)?);
    Some(RangeRef::new(CellRef::new(a.row.min(b.row), a.col.min(b.col)), CellRef::new(a.row.max(b.row), a.col.max(b.col))))
}

/// The pieces of `text` between the characters `is_sep` that lie outside single quotes. LibreOffice
/// quotes a sheet name that holds a space or a colon (`'My Data'.A1:'My Data'.A3`); a quote inside a
/// name is doubled, and each quote toggles the state, so a doubled one toggles it back.
fn unquoted_pieces(text: &str, is_sep: fn(char) -> bool) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let text = rest?;
        let mut quoted = false;
        for (i, c) in text.char_indices() {
            if c == '\'' {
                quoted = !quoted;
            } else if !quoted && is_sep(c) {
                rest = Some(&text[i + c.len_utf8()..]);
                return Some(&text[..i]);
            }
        }
        rest = None;
        Some(text)
    })
}

/// A cell of a range token (`Sheet.$B$2`), when it is inside the grid.
fn cell(text: &str) -> Option<CellRef> {
    base_cell(&text.replace('$', ""))
}

/// The rule a `calcext:condition` states, or `None` when this reader does not spell it. Its formulas
/// move to the first range, from the condition's base cell.
fn condition(el: &El, first: RangeRef, sheets: &SheetMap, styles: &CellStyles) -> Result<Option<CfRule>, IoError> {
    let Some(value) = attr(el, "calcext:value")? else { return Ok(None) };
    let style = styles.differential(attr(el, "calcext:apply-style-name")?);
    let base = attr(el, "calcext:base-cell-address")?.and_then(base_cell).unwrap_or(first.start);
    let moves = Moves { sheets, dr: i64::from(first.start.row) - i64::from(base.row), dc: i64::from(first.start.col) - i64::from(base.col) };
    Ok(rule_of(value, &style, &moves))
}

/// Formulas moved by a fixed distance, read from OpenFormula with the workbook's sheet names.
struct Moves<'a> {
    sheets: &'a SheetMap,
    dr: i64,
    dc: i64,
}

impl Moves<'_> {
    fn formula(&self, odf: &str) -> Option<String> {
        shift_text(&expr_text(odf, self.sheets)?, self.dr, self.dc)
    }
}

/// The text inside `name(...)`, when `value` is that call.
fn call<'a>(value: &'a str, name: &str) -> Option<&'a str> {
    value.strip_prefix(name)?.strip_prefix('(')?.strip_suffix(')')
}

/// The rule a condition value states (`=5`, `between(1,2)`, `formula-is(...)`, `contains-text("x")`,
/// `top-elements(3)`, `is-error` and so on), or `None` when it is a kind this reader does not know.
fn rule_of(value: &str, style: &Style, moves: &Moves<'_>) -> Option<CfRule> {
    if let Some(body) = call(value, "formula-is") {
        return Some(CfRule::Expression { formula: moves.formula(body)?, style: Box::new(style.clone()) });
    }
    if let Some(args) = call(value, "between") {
        return between(args, CfOperator::Between, moves, style);
    }
    if let Some(args) = call(value, "not-between") {
        return between(args, CfOperator::NotBetween, moves, style);
    }
    if let Some(rule) = text_rule(value, style).or_else(|| ranked_rule(value, style)) {
        return Some(rule);
    }
    let (op, operand) = split_operator(value)?;
    Some(CfRule::CellIs { op, a: moves.formula(operand)?, b: None, style: Box::new(style.clone()) })
}

/// `between(a,b)` or `not-between(a,b)`: two formulas, the second after the top-level comma.
fn between(args: &str, op: CfOperator, moves: &Moves<'_>, style: &Style) -> Option<CfRule> {
    let (a, b) = split_args(args)?;
    Some(CfRule::CellIs { op, a: moves.formula(a)?, b: Some(moves.formula(b)?), style: Box::new(style.clone()) })
}

/// The comma that separates two arguments: not inside brackets, parentheses or quotes.
fn split_args(args: &str) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    let mut quoted = false;
    for (i, c) in args.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '[' | '(' if !quoted => depth += 1,
            ']' | ')' if !quoted => depth -= 1,
            ',' if !quoted && depth == 0 => return Some((&args[..i], &args[i + 1..])),
            _ => {}
        }
    }
    None
}

/// The rules on text and on errors, duplicates and averages, which need no formula.
fn text_rule(value: &str, style: &Style) -> Option<CfRule> {
    let style = Box::new(style.clone());
    let rule = if let Some(text) = call(value, "contains-text") {
        CfRule::ContainsText { text: quoted(text)?, style }
    } else if let Some(text) = call(value, "not-contains-text") {
        CfRule::NotContainsText { text: quoted(text)?, style }
    } else if let Some(text) = call(value, "begins-with") {
        CfRule::BeginsWith { text: quoted(text)?, style }
    } else if let Some(text) = call(value, "ends-with") {
        CfRule::EndsWith { text: quoted(text)?, style }
    } else {
        match value {
            "is-error" => CfRule::Errors { style },
            "is-no-error" => CfRule::NoErrors { style },
            "duplicate" => CfRule::Duplicate { style },
            "unique" => CfRule::Unique { style },
            "above-average" => CfRule::AboveAverage { below: false, equal: false, std_dev: 0, style },
            "below-average" => CfRule::AboveAverage { below: true, equal: false, std_dev: 0, style },
            "above-equal-average" => CfRule::AboveAverage { below: false, equal: true, std_dev: 0, style },
            "below-equal-average" => CfRule::AboveAverage { below: true, equal: true, std_dev: 0, style },
            _ => return None,
        }
    };
    Some(rule)
}

/// The text literal between the first and the last quote, with each doubled quote inside it read as one,
/// as OpenFormula spells a quote in a string. A single quote inside is kept as it is, which is how
/// LibreOffice writes some of its own rules.
fn quoted(text: &str) -> Option<String> {
    Some(text.strip_prefix('"')?.strip_suffix('"')?.replace("\"\"", "\""))
}

/// The top and bottom rules, by count or by percent.
fn ranked_rule(value: &str, style: &Style) -> Option<CfRule> {
    let (bottom, percent, count) = if let Some(n) = call(value, "top-elements") {
        (false, false, n)
    } else if let Some(n) = call(value, "bottom-elements") {
        (true, false, n)
    } else if let Some(n) = call(value, "top-percent") {
        (false, true, n)
    } else {
        (true, true, call(value, "bottom-percent")?)
    };
    let rank = count.parse::<u32>().ok()?;
    Some(CfRule::Top10 { bottom, percent, rank, style: Box::new(style.clone()) })
}

/// A `calcext:date-is`: a period from the list LibreOffice writes, with its cell style.
fn date_is(el: &El, styles: &CellStyles) -> Result<Option<CfRule>, IoError> {
    let period = match attr(el, "calcext:date")? {
        Some("today") => "today",
        Some("yesterday") => "yesterday",
        Some("tomorrow") => "tomorrow",
        Some("last-7-days") => "last7Days",
        Some("last-week") => "lastWeek",
        Some("this-week") => "thisWeek",
        Some("next-week") => "nextWeek",
        Some("last-month") => "lastMonth",
        Some("this-month") => "thisMonth",
        Some("next-month") => "nextMonth",
        _ => return Ok(None),
    };
    let style = styles.differential(attr(el, "calcext:style")?);
    Ok(Some(CfRule::TimePeriod { period: period.to_string(), style: Box::new(style) }))
}

/// A colour (`#rrggbb`) of the file's own spelling.
fn colour(text: Option<&str>) -> Option<Color> {
    Some(Color::Rgb(units::rgb(text?)?))
}

/// One threshold of a colour scale, data bar or icon set: its type and value. A formula is read as
/// the file writes it (no moving), and a threshold that cannot be read is `None`.
fn threshold(el: &El, sheets: &SheetMap) -> Result<Option<CfValueKind>, IoError> {
    let value = attr(el, "calcext:value")?;
    let kind = match attr(el, "calcext:type")? {
        Some("minimum") => Some(CfValueKind::Min),
        Some("maximum") => Some(CfValueKind::Max),
        Some("number") => finite(value).map(CfValueKind::Number),
        Some("percent") => finite(value).map(CfValueKind::Percent),
        Some("percentile") => finite(value).map(CfValueKind::Percentile),
        Some("formula") => value.and_then(|v| expr_text(v.strip_prefix('=').unwrap_or(v), sheets)).map(CfValueKind::Formula),
        _ => None,
    };
    Ok(kind)
}

/// A finite number from an attribute, or `None` when there is none.
fn finite(value: Option<&str>) -> Option<f64> {
    value?.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A `calcext:color-scale` of two or three colours.
fn colour_scale(el: &El, sheets: &SheetMap) -> Result<Option<CfRule>, IoError> {
    let mut stops = Vec::new();
    for entry in el.elements().filter(|c| c.name == "calcext:color-scale-entry") {
        let (Some(kind), Some(color)) = (threshold(entry, sheets)?, colour(attr(entry, "calcext:color")?)) else { return Ok(None) };
        stops.push((kind, color));
    }
    if !(2..=3).contains(&stops.len()) {
        return Ok(None);
    }
    Ok(Some(CfRule::ColorScale { stops }))
}

/// One end of a data bar, and whether it is an automatic one: the least or the greatest value, or zero.
fn bar_end(el: &El, sheets: &SheetMap) -> Result<Option<(CfValueKind, bool)>, IoError> {
    Ok(match attr(el, "calcext:type")? {
        Some("auto-minimum") => Some((CfValueKind::Min, true)),
        Some("auto-maximum") => Some((CfValueKind::Max, true)),
        _ => threshold(el, sheets)?.map(|kind| (kind, false)),
    })
}

/// A `calcext:data-bar`: its two ends, its colours, its lengths, its axis, whether it fades and whether it shows the
/// values. The ones an XLSX file of Excel 2007 can hold have no look of their own.
fn data_bar(el: &El, sheets: &SheetMap) -> Result<Option<CfRule>, IoError> {
    let entries: Vec<&El> = el.elements().filter(|c| c.name == "calcext:formatting-entry").collect();
    let [low, high] = entries.as_slice() else { return Ok(None) };
    let (Some((min, auto_min)), Some((max, auto_max))) = (bar_end(low, sheets)?, bar_end(high, sheets)?) else { return Ok(None) };
    let Some(color) = colour(attr(el, "calcext:positive-color")?) else { return Ok(None) };
    let length = |text: Option<&str>, other: u8| text.and_then(|v| v.parse::<f64>().ok()).map_or(other, |v| v.clamp(0.0, 100.0) as u8);
    let look = BarLook {
        auto_min,
        auto_max,
        min_length: length(attr(el, "calcext:min-length")?, 0),
        max_length: length(attr(el, "calcext:max-length")?, 100),
        border: None,
        negative_fill: colour(attr(el, "calcext:negative-color")?).filter(|negative| *negative != color),
        negative_border: None,
        axis: match attr(el, "calcext:axis-position")? {
            Some("none") => BarAxis::None,
            Some("middle") => BarAxis::Middle,
            _ => BarAxis::Automatic,
        },
        axis_color: colour(attr(el, "calcext:axis-color")?),
        direction: BarDirection::Context,
    };
    // LibreOffice gives a data bar of Excel 2007 the colour and the axis such a bar does not have.
    let negative_fill = Some(Color::Rgb(0xFF0000)).filter(|red| *red != color);
    let of_2007 = BarLook { negative_fill, axis_color: Some(Color::Rgb(0)), ..BarLook::OLD };
    Ok(Some(CfRule::DataBar {
        min,
        max,
        color,
        gradient: attr(el, "calcext:gradient")? != Some("false"),
        show_value: attr(el, "calcext:show-value")? != Some("false"),
        look: (look != BarLook::OLD && look != of_2007).then(|| Box::new(look)),
    }))
}

/// A `calcext:icon-set`: its set, one threshold per icon, and the icons chosen one by one. LibreOffice writes
/// "show-value" on the first entry only. It has no reverse order: the icons of a set in the reverse order are one.
fn icon_set(el: &El, sheets: &SheetMap) -> Result<Option<CfRule>, IoError> {
    let Some(set) = attr(el, "calcext:icon-set-type")? else { return Ok(None) };
    let entries: Vec<&El> = el.elements().filter(|c| c.name == "calcext:formatting-entry").collect();
    let Some(first) = entries.first() else { return Ok(None) };
    let show_value = attr(first, "calcext:show-value")? != Some("false");
    let (mut thresholds, mut above) = (Vec::new(), Vec::new());
    for entry in entries {
        let Some(kind) = threshold(entry, sheets)? else { return Ok(None) };
        thresholds.push(kind);
        above.push(attr(entry, "calcext:greater_equal")? == Some("false"));
    }
    let mut icons = Vec::new();
    if attr(el, "calcext:custom")? == Some("true") {
        for icon in el.elements().filter(|c| c.name == "calcext:custom-iconset").take(thresholds.len()) {
            let name = attr(icon, "calcext:custom-iconset-name")?;
            let level = attr(icon, "calcext:custom-iconset-index")?.and_then(|v| v.parse::<u8>().ok());
            icons.push(name.zip(level).map(|(name, level)| (name.to_string(), level)));
        }
        icons.resize(thresholds.len(), None);
    }
    let last = thresholds.len() - 1;
    let reverse = !icons.is_empty()
        && icons.iter().enumerate().all(|(i, icon)| matches!(icon, Some((name, level)) if name == set && usize::from(*level) == last - i));
    if reverse {
        icons.clear();
    }
    if !above.contains(&true) {
        above.clear();
    }
    let look = IconLook { above, icons };
    let look = (look != IconLook::default()).then(|| Box::new(look));
    Ok(Some(CfRule::IconSet { set: set.to_string(), thresholds, reverse, show_value, look }))
}
