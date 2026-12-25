//! How cells look as text: number formats applied, for the grid, clipboard, CSV and agents.

use gridcraft_core::parse::{parse_input_in, starts_formula_in};
use gridcraft_core::region::EN_US;
use gridcraft_core::{CellRef, DateSystem, RangeRef, Region, Value};
use gridcraft_model::{Color, RichRun, Sheet, Underline, Workbook};
use gridcraft_numfmt::{Formatted, NumberFormat, format_value_full, format_value_in};

/// Parsed number formats are cached by code, per thread (numfmt's cache).
pub(crate) fn parsed(code: &str) -> NumberFormat {
    // A code of more bytes than 4 × the character limit can't be within it: it shows as General
    // without being hashed or scanned again for every cell that shares it.
    if code.len() > 4 * gridcraft_numfmt::MAX_FORMAT_CODE_CHARS {
        return NumberFormat::parse("General");
    }
    NumberFormat::parse_cached(code)
}

/// The parsed format of `code`; one longer than the character limit is a General format that keeps
/// the code it was made from. The engine itself formats through `parsed`, which doesn't copy it.
pub fn number_format(code: &str) -> NumberFormat {
    if code.len() > 4 * gridcraft_numfmt::MAX_FORMAT_CODE_CHARS {
        return NumberFormat::parse(code);
    }
    parsed(code)
}

/// Formats a value with a format code.
pub fn format(v: &Value, code: &str, wb: &Workbook) -> Formatted {
    format_in(v, code, wb, wb.region)
}

/// [`format`] in an explicit region instead of the workbook's.
pub fn format_in(v: &Value, code: &str, wb: &Workbook, region: &Region) -> Formatted {
    format_value_in(v, &parsed(code), wb.date_system, region)
}

/// [`text_needs_quote_prefix`] for text the person reads in `region`: `1,5` is a number there.
fn text_needs_quote_prefix_in(t: &str, sys: DateSystem, region: &Region) -> bool {
    if t.is_empty() {
        return false;
    }
    let first = t.chars().next();
    if matches!(first, Some('=' | '\'')) {
        return true;
    }
    // A `+` or `-` entry that reads as a regional formula becomes one, as `text_needs_quote_prefix` says.
    if matches!(first, Some('+' | '-'))
        && starts_formula_in(t, sys, region)
        && gridcraft_formula::canonical(t, region)
            .ok()
            .and_then(|c| crate::cmd::edit::parse_typed_formula(&c).ok())
            .is_some_and(|e| crate::cmd::edit::check_arg_counts(&e).is_ok())
    {
        return true;
    }
    !matches!(parse_input_in(t, sys, region).value, Value::Text(ref x) if x.as_ref() == t)
}

/// Whether typing `t` back into a General cell would not give the text `t` again (it would parse
/// as a number, boolean, error, date or formula, or lose a leading apostrophe). Such text is shown
/// for editing with a leading `'`, as Excel does for text carrying a quote prefix, so that
/// committing the editor unchanged keeps the cell as text.
fn text_needs_quote_prefix(t: &str, sys: DateSystem) -> bool {
    if t.is_empty() {
        return false;
    }
    let first = t.chars().next();
    if matches!(first, Some('=' | '\'')) {
        return true;
    }
    // A `+` or `-` entry that reads as a formula becomes one (`+5+4`, `-abc`); one that doesn't
    // stays text (`--`, `+49 170 1234567`), as `input_to_cell` decides it.
    if matches!(first, Some('+' | '-'))
        && gridcraft_core::parse::starts_formula(t)
        && crate::cmd::edit::parse_typed_formula(t).is_ok_and(|e| crate::cmd::edit::check_arg_counts(&e).is_ok())
    {
        return true;
    }
    !matches!(gridcraft_core::parse::parse_input(t, sys).value, Value::Text(ref x) if x.as_ref() == t)
}

/// What the cell editor and the formula bar start from. Same as `Cell::input_text`, except that a
/// constant number in a date or time format is shown as a date (as the grid shows it), not as its
/// serial. When the formatted text would not read back as the same date (for example
/// `dddd, mmmm d`), an ISO `yyyy-mm-dd` (with `hh:mm:ss` for a time of day; just `hh:mm:ss`
/// for a time alone) is used instead, and if even that would not read back, the serial.
pub fn edit_text(wb: &Workbook, sheet: &Sheet, c: CellRef) -> String {
    let raw = sheet.input_text(c);
    let Some(cell) = sheet.cell(c) else { return raw };
    if let Value::Text(t) = &cell.value
        && cell.formula.is_none()
        && wb.styles.get(cell.style).num_fmt.as_str() != "@"
        && (wb.styles.get(cell.style).quote_prefix
            || text_needs_quote_prefix(t, wb.date_system)
            || gridcraft_core::parse::canonical_typed_input(t, wb.date_system, wb.region).is_some_and(|c| !c.starts_with('\'')))
    {
        return format!("'{raw}");
    }
    let Value::Number(n) = &cell.value else { return raw };
    let code = wb.styles.get(cell.style).num_fmt.as_str();
    // Formulas, Python code and Text-formatted cells keep their canonical text.
    if cell.formula.is_some() || cell.py.is_some() || code == "@" {
        return raw;
    }
    let number = || if wb.region.decimal == '.' { raw.clone() } else { raw.replace('.', &wb.region.decimal.to_string()) };
    if !parsed(code).is_date() {
        return number();
    }
    // Read the candidate back as the editor commits it, in the region's conventions first, so a
    // date shown as `1.000` isn't taken back as a grouped 1000.
    let reads_back = |s: &str| {
        let entry = match gridcraft_core::parse::canonical_typed_input(s, wb.date_system, wb.region) {
            Some(c) if c.starts_with('\'') => return false,
            Some(c) => c,
            None => s.to_string(),
        };
        matches!(gridcraft_core::parse::parse_input(&entry, wb.date_system).value, Value::Number(m) if (m - n).abs() < 1e-9)
    };
    let shown = format(&cell.value, code, wb).text;
    if reads_back(&shown) {
        return shown;
    }
    let Some(iso) = iso_date_text(wb.date_system, *n) else { return number() };
    if reads_back(&iso) { iso } else { number() }
}

/// What the editor starts from for `c` in `region`: [`edit_text`] written the way the person reads
/// and types numbers there. A decimal comma, a date in the region's order, a percentage with its
/// sign (150% is typed as 150%, where a bare 1.5 would be 0.015) and a formula in the region's
/// syntax. Committing the text unchanged with `regional: true` gives the same cell for a number of
/// up to 15 significant digits: the text is the one the en-US editor starts from, which keeps 15.
pub fn edit_text_in(wb: &Workbook, sheet: &Sheet, c: CellRef, region: &Region) -> String {
    let raw = sheet.input_text(c);
    let Some(cell) = sheet.cell(c) else { return raw };
    if let Value::Text(t) = &cell.value
        && cell.formula.is_none()
        && wb.styles.get(cell.style).num_fmt.as_str() != "@"
        && (wb.styles.get(cell.style).quote_prefix || text_needs_quote_prefix_in(t, wb.date_system, region))
    {
        return format!("'{raw}");
    }
    if cell.py.is_some() {
        return raw;
    }
    if cell.formula.is_some() {
        let body = raw.strip_prefix('=').unwrap_or(&raw);
        return gridcraft_formula::localize(body, region).map(|l| format!("={l}")).unwrap_or(raw);
    }
    let Value::Number(n) = &cell.value else { return raw };
    let code = wb.styles.get(cell.style).num_fmt.as_str();
    if parsed(code).is_date() {
        return date_text_in(wb, cell, *n, code, region).unwrap_or(raw);
    }
    if code.ends_with('%') {
        return percent_text(*n, region);
    }
    raw.replace('.', &region.decimal.to_string())
}

/// A text the file keeps the en-US way, as the person types it in `region`: a formula with its `=`
/// (`=MAX(B1,2.5)` is `=MAX(B1;2,5)`), a number (`1.5` is `1,5`), an ISO day or time (`2026-12-25` is
/// `25/12/2026`). Any other text is the same everywhere.
pub fn typed_text_in(text: &str, sys: DateSystem, region: &Region) -> String {
    if let Some(body) = text.strip_prefix('=') {
        return gridcraft_formula::localize(body, region).map_or_else(|_| text.to_string(), |l| format!("={l}"));
    }
    let digits = text.trim_start_matches(['+', '-']);
    if digits.starts_with(|c: char| c.is_ascii_digit() || c == '.') && text.parse::<f64>().is_ok_and(f64::is_finite) {
        return text.replace('.', &region.decimal.to_string());
    }
    match parse_input_in(text, sys, &EN_US).value {
        Value::Number(serial) if iso_date_text(sys, serial).is_some_and(|iso| iso == text) => typed_date_in(serial, sys, region),
        _ => text.to_string(),
    }
}

/// What typed in `region` gives this value: a number with every digit and the region's decimal mark, a text
/// behind an apostrophe where it would read as something else.
pub fn typed_value_in(value: &Value, sys: DateSystem, region: &Region) -> String {
    match value {
        Value::Number(n) => {
            let text = gridcraft_core::number_to_text(*n);
            let text = if text.parse() == Ok(*n) { text } else { all_digits(*n) };
            text.replace('.', &region.decimal.to_string())
        }
        Value::Text(t) if text_needs_quote_prefix_in(t, sys, region) => format!("'{t}"),
        value => value.display(),
    }
}

/// A day, a time or both as the person types them in `region`: the region's short date with a 24-hour time,
/// or the ISO form where that would read as another moment.
pub fn typed_date_in(serial: f64, sys: DateSystem, region: &Region) -> String {
    let reads_back = |s: &str| matches!(parse_input_in(s, sys, region).value, Value::Number(m) if (m - serial).abs() < 1e-9);
    let codes: &[&str] = match serial {
        n if (0.0..1.0).contains(&n) => &["h:mm", "h:mm:ss"],
        n if n.fract() == 0.0 => &["m/d/yyyy"],
        _ => &["m/d/yyyy h:mm", "m/d/yyyy h:mm:ss"],
    };
    let shown = |code: &&str| format_value_in(&Value::Number(serial), &parsed(code), sys, region).text;
    (codes.iter().map(shown).chain(iso_date_text(sys, serial)).find(|text| reads_back(text)))
        .unwrap_or_else(|| typed_value_in(&Value::Number(serial), sys, region))
}

/// A date or time for the editor in `region`: its shown text when that reads back as the same
/// serial, else the ISO form (see [`edit_text`]), else `None`.
fn date_text_in(wb: &Workbook, cell: &gridcraft_model::Cell, n: f64, code: &str, region: &Region) -> Option<String> {
    let reads_back = |s: &str| matches!(parse_input_in(s, wb.date_system, region).value, Value::Number(m) if (m - n).abs() < 1e-9);
    let shown = format_in(&cell.value, code, wb, region).text;
    if reads_back(&shown) {
        return Some(shown);
    }
    let iso = iso_date_text(wb.date_system, n)?;
    reads_back(&iso).then_some(iso)
}

/// The ISO form of a serial: `yyyy-mm-dd`, `hh:mm:ss` for a time alone, both for a date-time.
pub(crate) fn iso_date_text(sys: DateSystem, n: f64) -> Option<String> {
    let dt = gridcraft_core::date::datetime_from_serial(sys, n)?;
    let time = format!("{:02}:{:02}:{:02}", dt.hour, dt.minute, dt.second);
    let date = format!("{:04}-{:02}-{:02}", dt.year, dt.month, dt.day);
    Some(if n < 1.0 {
        time
    } else if n.fract() == 0.0 {
        date
    } else {
        format!("{date} {time}")
    })
}

/// A fraction shown as a percentage in `region`: `7%` for 0.07. The percentage is the value times
/// 100 rounded to 15 significant digits, when reading it back gives the same value; otherwise the
/// fraction itself, or the scaled value with its sign when that reads back. A value whose
/// percentage is past the largest number, or reads back as another, is written in scientific
/// notation: that reads back as the same number, and is not divided by 100 on commit as a bare
/// number of 1 or more is.
fn percent_text(n: f64, region: &Region) -> String {
    let scaled = n * 100.0;
    let rounded: f64 = format!("{scaled:.14e}").parse().unwrap_or(scaled);
    let shown = if rounded / 100.0 == n {
        format!("{rounded}") + "%"
    } else if n.abs() < 1.0 {
        format!("{n}")
    } else if scaled / 100.0 == n {
        format!("{scaled}") + "%"
    } else {
        format!("{n:e}")
    };
    shown.replace('.', &region.decimal.to_string())
}

/// Whether `c` has a formula or Python code that must not be shown: its cell is formatted
/// Hidden on a protected sheet. A spilled cell follows its anchor.
pub fn formula_hidden(wb: &Workbook, sheet: &Sheet, c: CellRef) -> bool {
    if !sheet.is_protected() {
        return false;
    }
    let at = match sheet.cell(c) {
        Some(x) if x.formula.is_some() || x.py.is_some() => c,
        _ => match sheet.spill_ranges.iter().find(|(_, r)| r.contains(c)) {
            Some((anchor, _)) => *anchor,
            None => return false,
        },
    };
    wb.styles.get(sheet.style_id(at)).protection.hidden
}

/// Only text values and visible formula text can wrap across lines. A number format does not
/// turn a numeric value into text for layout.
pub fn cell_can_wrap(wb: &Workbook, sheet: &Sheet, c: CellRef, value: &Value) -> bool {
    matches!(value, Value::Text(_))
        || (sheet.show_formulas && sheet.cell(c).is_some_and(|cell| cell.formula.is_some()) && !formula_hidden(wb, sheet, c))
}

/// The text a cell shows (General up to the 11-character cell width; the grid narrows General
/// further to fit the column).
pub fn cell_text(wb: &Workbook, sheet: &Sheet, c: CellRef) -> String {
    cell_text_in(wb, sheet, c, wb.region)
}

/// [`cell_text`] in an explicit region.
pub fn cell_text_in(wb: &Workbook, sheet: &Sheet, c: CellRef, region: &Region) -> String {
    if sheet.show_formulas
        && let Some(f) = sheet.cell(c).and_then(|x| x.formula.as_ref())
        && !formula_hidden(wb, sheet, c)
    {
        return format!("={}", f.text);
    }
    shown_text_in(wb, sheet, c, region)
}

/// The runs of a text cell for a program that draws them, each with its font resolved: a run
/// without its own font takes the cell's effective font (its style, changed by the conditional
/// format `look` when one applies; a run's own colour is kept). `None` when the cell has no runs,
/// or when the text as shown is not the text of its runs (a number format that writes the text
/// differently).
pub fn rich_runs(wb: &Workbook, sheet: &Sheet, c: CellRef, look: Option<&crate::cf::CfLook>) -> Option<Vec<RichRun>> {
    let cell = sheet.cell(c)?;
    let runs = cell.rich_runs()?;
    let joined: String = runs.iter().map(|r| r.text.as_str()).collect();
    if shown_text_in(wb, sheet, c, wb.region) != joined {
        return None;
    }
    let mut base = wb.styles.get(cell.style).font.clone();
    if let Some(st) = look.and_then(|l| l.style.as_ref()) {
        // The same overrides the grid paints with: a conditional colour, bold, italic, underline, strike.
        if st.font.color != Color::Auto {
            base.color = st.font.color;
        }
        base.bold |= st.font.bold;
        base.italic |= st.font.italic;
        if st.font.underline != Underline::None {
            base.underline = st.font.underline;
        }
        base.strike |= st.font.strike;
    }
    Some(runs.iter().map(|r| RichRun { text: r.text.clone(), font: Some(r.font.clone().unwrap_or_else(|| base.clone())) }).collect())
}

/// A cell's value with its number format applied, independent of column width: no `#####`
/// and no General narrowing (Save As CSV/Text writes this). Formulas give their result. A number
/// shown as General (also through a coloured or sectioned General, or a Text format) is written
/// as [`format_value_full`] writes it, never with an exponent: `&`'s 15 significant digits below
/// 1E+15 (`124412140710`, not `1.24412E+11`), the shortest round-trip digits from 1E+15 (every
/// integer below 1e16 exactly). Excel writes the cell display. Always en-US, whatever the
/// workbook's region: CSV is read back with en-US rules, so a region's separators must not reach it.
pub fn value_text(wb: &Workbook, sheet: &Sheet, c: CellRef) -> String {
    value_text_of(wb, sheet, c, &sheet.value(c))
}

/// [`value_text`] in `region`: its decimal mark, group separator, names and dates, with the same
/// full digits. Save As CSV with `csvRegional` writes this; the default is en-US.
pub fn value_text_in(wb: &Workbook, sheet: &Sheet, c: CellRef, region: &Region) -> String {
    let style = wb.styles.get(sheet.style_id(c));
    with_fill_space(gridcraft_numfmt::format_value_full_in(&sheet.value(c), &parsed(style.num_fmt.as_str()), wb.date_system, region))
}

/// The text of `c` in the text file its workbook was read from, as that file writes its values.
pub(crate) fn written_text(wb: &Workbook, sheet: &Sheet, c: CellRef, form: &gridcraft_model::TextForm) -> String {
    let code = &wb.styles.get(sheet.style_id(c)).num_fmt;
    match sheet.value(c) {
        Value::Bool(is) => form.booleans.get(usize::from(!is)).copied().unwrap_or_default().to_string(),
        value => {
            let constant = sheet.cell(c).is_some_and(|cell| cell.formula.is_none());
            let text = if constant {
                constant_text_in(&value, code.as_str(), wb.date_system, form.region)
            } else {
                with_fill_space(gridcraft_numfmt::format_value_full_in(&value, &parsed(code.as_str()), wb.date_system, form.region))
            };
            if form.group == form.region.group || !matches!(value, Value::Number(_)) {
                text
            } else {
                text.replace(form.region.group, &form.group.to_string())
            }
        }
    }
}

/// The text of a value nobody calculated through a format, in a region, with every digit it has: a file that
/// says `0.30000000000000004` keeps them. (A calculated 0.1 + 0.2 is written as 0.3.)
pub(crate) fn constant_text(value: &Value, code: &str, region: &Region) -> String {
    constant_text_in(value, code, DateSystem::D1900, region)
}

/// The digits of a number that needs more than 15, as other programs write them: the fewest that read back as
/// it, the last one rounded to even.
fn all_digits(n: f64) -> String {
    let magnitude: i32 = format!("{n:e}").split_once('e').and_then(|(_, size)| size.parse().ok()).unwrap_or(0);
    let decimals = [15, 16].into_iter().filter_map(|most: i32| usize::try_from(most - magnitude).ok());
    decimals.map(|decimals| format!("{n:.decimals$}")).find(|text| text.parse() == Ok(n)).unwrap_or_else(|| n.to_string())
}

fn constant_text_in(value: &Value, code: &str, sys: DateSystem, region: &Region) -> String {
    let format = parsed(code);
    if let Value::Number(n) = value
        && format.is_general()
        && gridcraft_core::number_to_text(*n).parse::<f64>().is_ok_and(|read| read != *n)
    {
        return all_digits(*n).replace('.', &region.decimal.to_string());
    }
    with_fill_space(gridcraft_numfmt::format_value_full_in(value, &format, sys, region))
}

/// [`value_text`] of a value given apart from the cell (a formula's result not yet stored),
/// through the cell's number format.
pub(crate) fn value_text_of(wb: &Workbook, sheet: &Sheet, c: CellRef, v: &Value) -> String {
    let style = wb.styles.get(sheet.style_id(c));
    with_fill_space(format_value_full(v, &parsed(style.num_fmt.as_str()), wb.date_system))
}

/// A cell's value through its number format in `region`, General at the 11-character cell width.
fn shown_text_in(wb: &Workbook, sheet: &Sheet, c: CellRef, region: &Region) -> String {
    let style = wb.styles.get(sheet.style_id(c));
    value_text_as_in(wb, &sheet.value(c), style.num_fmt.as_str(), region)
}

/// A value through a format code given apart from a cell, as a cell shows it (General at the
/// 11-character cell width). Print takes the code from the cell's effective look, which a
/// conditional format can override.
pub fn value_text_as(wb: &Workbook, v: &Value, code: &str) -> String {
    value_text_as_in(wb, v, code, wb.region)
}

/// [`value_text_as`] in an explicit region.
pub fn value_text_as_in(wb: &Workbook, v: &Value, code: &str, region: &Region) -> String {
    with_fill_space(format_in(v, code, wb, region))
}

/// A value through a format code given apart from a cell, not narrowed to the cell width: a number
/// shown as General keeps every digit (`124412140710`, not `1.24412E+11`), as [`format_value_full`]
/// writes it. For comparing values, where the display text's rounding would merge two of them.
pub(crate) fn value_text_full_as(wb: &Workbook, v: &Value, code: &str) -> String {
    with_fill_space(format_value_full(v, &parsed(code), wb.date_system))
}

/// The formatted text with a single space where a `*x` repeat fill would expand.
fn with_fill_space(f: Formatted) -> String {
    match f.fill {
        Some((_, pos)) => {
            let mut t = f.text;
            if pos <= t.len() && t.is_char_boundary(pos) {
                t.insert(pos, ' ');
            }
            t
        }
        None => f.text,
    }
}

/// Tab-separated text of a range, as the system clipboard gets it. Always en-US, whatever the
/// workbook's region: `edit.paste` and Get Data from a range read it back the en-US way, so a
/// regional `1.234,50` would come back as text.
pub fn range_text(wb: &Workbook, sheet: usize, r: RangeRef) -> String {
    range_text_in(wb, sheet, r, &EN_US)
}

/// [`range_text`] as the person reads the cells in `region`: decimal marks, dates in their order
/// and money in their sign, for the other programs the person pastes into. The internal paste
/// takes its own copy from the clipboard's stored cells, so this text is not what it reads back.
pub fn range_text_in(wb: &Workbook, sheet: usize, r: RangeRef, region: &Region) -> String {
    let Some(sh) = wb.sheet(sheet) else { return String::new() };
    let mut out = String::new();
    let r = clipboard_range(r);
    for row in r.start.row..=r.end.row {
        if sh.is_row_hidden(row) {
            continue;
        }
        let mut first = true;
        for col in r.start.col..=r.end.col {
            if !first {
                out.push('\t');
            }
            first = false;
            let t = cell_text_in(wb, sh, CellRef::new(row, col), region);
            // Like Excel, only text with a tab or line break is quoted (its quotes doubled);
            // `say "hi"` is copied as it is (#2225).
            if t.contains(['\t', '\n', '\r']) {
                out.push('"');
                out.push_str(&t.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(&t);
            }
        }
        out.push('\n');
    }
    out
}

/// The existing plain-text clipboard limit, shared with its HTML representation.
pub(crate) fn clipboard_range(r: RangeRef) -> RangeRef {
    if r.count() > 2_000_000 { RangeRef::new(r.start, r.start.offset_clamped(1999, 999)) } else { r }
}

/// Status-bar statistics for a selection: average, count (non-empty), numerical count, min,
/// max, sum.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Stats {
    pub count: u64,
    pub numeric: u64,
    pub sum: f64,
    pub min: f64,
    pub max: f64,
    pub average: Option<f64>,
}

pub fn stats(sheet: &Sheet, ranges: &[RangeRef]) -> Stats {
    let mut s = Stats { min: f64::INFINITY, max: f64::NEG_INFINITY, ..Default::default() };
    let mut seen = std::collections::HashSet::new();
    for r in ranges {
        let r = match sheet.used_range().and_then(|u| r.intersection(&u)) {
            Some(x) => x,
            None => continue,
        };
        let mut visit = |c: CellRef, v: &Value| {
            if !seen.insert(c) || sheet.is_row_hidden(c.row) {
                return;
            }
            if v.is_empty() {
                return;
            }
            s.count += 1;
            if let Value::Number(n) = v {
                s.numeric += 1;
                s.sum += n;
                s.min = s.min.min(*n);
                s.max = s.max.max(*n);
            }
        };
        for (c, cell) in sheet.cells.iter_range(r) {
            visit(c, &cell.value);
        }
        for (c, v) in sheet.spill.range(r.start..=r.end) {
            if r.contains(*c) {
                visit(*c, v);
            }
        }
    }
    if s.numeric > 0 {
        s.average = Some(s.sum / s.numeric as f64);
    } else {
        s.min = 0.0;
        s.max = 0.0;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A format code far past Excel's 255 characters shows its values as General, for every cell
    /// that shares it, without being hashed into the cache each time.
    #[test]
    fn an_overlong_code_formats_as_general() {
        let wb = Workbook::new();
        let code = format!("0.00{}", "\"x\"".repeat(400_000));
        for _ in 0..1_000 {
            assert_eq!(format(&Value::Number(1.5), &code, &wb).text, "1.5");
        }
        assert_eq!(format(&Value::Number(1.5), "0.00", &wb).text, "1.50");
    }

    /// The public `number_format` keeps the code of an overlong format; it is General, but not the
    /// same format as a real `General`.
    #[test]
    fn number_format_keeps_an_overlong_code() {
        let code = format!("0.00{}", "\"x\"".repeat(2_000));
        let f = number_format(&code);
        assert!(f.is_general());
        assert_eq!(f.code(), code);
        assert_ne!(f, number_format("General"));
    }
}
