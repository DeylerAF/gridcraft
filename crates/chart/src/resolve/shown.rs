//! What a chart and a sparkline plot of their cells: not the ones in hidden rows and columns (a
//! filtered list shows what the filter leaves), and an empty one as a gap or as a zero.

use gridcraft_calc::evaluate;
use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::{Sheet, SparklineEmpty, Workbook};

use super::{MAX_CATEGORY_BYTES, category_label, clipped_reference, eval_list_in, eval_values, parse_ref};

/// The hidden rows and columns of a block of cells.
struct Hidden {
    rows: Vec<u32>,
    cols: Vec<u32>,
}

impl Hidden {
    /// `None` when all of `range` is shown.
    fn of(sheet: &Sheet, range: RangeRef) -> Option<Hidden> {
        let rows: Vec<u32> = sheet.rows.range(range.start.row..=range.end.row).filter(|(_, line)| line.hidden).map(|(row, _)| *row).collect();
        let cols: Vec<u32> = sheet.cols.range(range.start.col..=range.end.col).filter(|(_, line)| line.hidden).map(|(col, _)| *col).collect();
        (!rows.is_empty() || !cols.is_empty()).then_some(Hidden { rows, cols })
    }

    fn row(&self, row: u32) -> bool {
        self.rows.binary_search(&row).is_ok()
    }

    fn col(&self, col: u32) -> bool {
        self.cols.binary_search(&col).is_ok()
    }
}

/// Where the cells of a series are among its shown ones: the points that have a colour of their own keep it when a filter
/// hides others.
pub(super) struct Places(Vec<(RangeRef, Option<Hidden>)>);

impl Places {
    /// `None` when all the cells are shown, and for a formula that is no reference.
    pub(super) fn of(wb: &Workbook, sheet: usize, formula: &str) -> Option<Places> {
        let areas = wb.reference_areas(sheet, formula.trim())?;
        let places: Vec<_> = areas.into_iter().map(|(at, range)| (range, wb.sheet(at).and_then(|sheet| Hidden::of(sheet, range)))).collect();
        places.iter().any(|(_, hidden)| hidden.is_some()).then_some(Places(places))
    }

    /// The place of the `index`-th cell among the shown ones, or `None` when it is hidden.
    pub(super) fn shown(&self, index: u32) -> Option<usize> {
        let (mut index, mut before) = (u64::from(index), 0u64);
        for (range, hidden) in &self.0 {
            let (width, height) = (u64::from(range.width()), u64::from(range.height()));
            let (rows, cols) = hidden.as_ref().map_or((0, 0), |hidden| (hidden.rows.len() as u64, hidden.cols.len() as u64));
            if index >= width.saturating_mul(height) {
                index -= width.saturating_mul(height);
                before = before.saturating_add(width.saturating_sub(cols).saturating_mul(height.saturating_sub(rows)));
                continue;
            }
            let (down, across) = (index / width, index % width);
            let Some(hidden) = hidden else { return usize::try_from(before + index).ok() };
            let (row, col) = (range.start.row + down as u32, range.start.col + across as u32);
            let above = hidden.rows.binary_search(&row).err()? as u64;
            let left = hidden.cols.binary_search(&col).err()? as u64;
            return usize::try_from(before + (down - above) * (width - cols) + across - left).ok();
        }
        None
    }
}

/// The first `limit` values of a reference that are in shown cells. `None` when all its cells are
/// shown, and for a formula that is no reference: both are read as any series formula is.
fn shown_values(wb: &Workbook, sheet: usize, formula: &str, limit: usize) -> Option<Vec<Value>> {
    let areas = wb.reference_areas(sheet, formula.trim())?;
    let hidden: Vec<Option<Hidden>> = areas.iter().map(|(at, range)| wb.sheet(*at).and_then(|sh| Hidden::of(sh, *range))).collect();
    if hidden.iter().all(Option::is_none) {
        return None;
    }
    let mut out: Vec<Value> = Vec::new();
    for ((at, range), hidden) in areas.into_iter().zip(hidden) {
        let left = limit.saturating_sub(out.len());
        if left == 0 {
            break;
        }
        let text = range.to_string();
        let Some(hidden) = hidden else {
            out.extend(eval_values(wb, at, &text, left));
            continue;
        };
        // all of it is read (up to where the sheet ends), since the shown cells can be at its end
        let clipped = clipped_reference(wb, at, &text, usize::MAX);
        match evaluate(wb, at, CellRef::default(), clipped.as_deref().unwrap_or(&text)) {
            Value::Array(block) => {
                let rows = (range.start.row..).zip(block.data.chunks(block.cols.max(1))).filter(|(row, _)| !hidden.row(*row));
                let cells = rows.flat_map(|(_, line)| (range.start.col..).zip(line)).filter(|(col, _)| !hidden.col(*col));
                out.extend(cells.take(left).map(|(_, value)| value.clone()));
            }
            value if !hidden.row(range.start.row) && !hidden.col(range.start.col) => out.push(value),
            _ => {}
        }
    }
    Some(out)
}

/// A value as it is plotted: only a number is, and an empty cell where empty ones are zeros.
pub(crate) fn point(value: &Value, blanks: SparklineEmpty) -> Option<f64> {
    match value {
        Value::Number(n) if n.is_finite() => Some(*n),
        Value::Empty if blanks == SparklineEmpty::Zero => Some(0.0),
        _ => None,
    }
}

/// The points of a series formula. `None` when it is a reference whose cells are all hidden: the
/// series is not in the chart then, nor in its legend.
pub(crate) fn points(wb: &Workbook, sheet: usize, formula: &str, limit: usize, hidden: bool, blanks: SparklineEmpty) -> Option<Vec<Option<f64>>> {
    let shown = if hidden { None } else { shown_values(wb, sheet, formula, limit) };
    match shown {
        Some(values) if values.is_empty() => None,
        Some(values) => Some(values.iter().map(|value| point(value, blanks)).collect()),
        None => Some(eval_list_in(wb, sheet, formula, limit, 0).iter().map(|value| point(value, blanks)).collect()),
    }
}

/// The X values of a series formula, or `None` when there is a text among them (they are labels then).
pub(super) fn numbers(wb: &Workbook, sheet: usize, formula: &str, limit: usize, hidden: bool) -> Option<Vec<Option<f64>>> {
    let shown = if hidden { None } else { shown_values(wb, sheet, formula, limit) };
    let values = shown.unwrap_or_else(|| eval_list_in(wb, sheet, formula, limit, 0));
    (!values.iter().any(Value::is_text)).then(|| values.iter().map(|value| point(value, SparklineEmpty::Gap)).collect())
}

/// The points of a series formula beside the ones of `days`, cell by cell, without the hidden ones.
pub(crate) fn dated_points(
    wb: &Workbook,
    sheet: usize,
    (formula, days): (&str, &str),
    limit: usize,
    hidden: bool,
    blanks: SparklineEmpty,
) -> Vec<(Option<f64>, Option<f64>)> {
    let block = parse_ref(wb, sheet, formula).filter(|_| !hidden);
    let lines = block.and_then(|(at, range)| Some((range, Hidden::of(wb.sheet(at)?, range)?)));
    let shown = |index: usize| {
        lines.as_ref().is_none_or(|(range, hidden)| {
            let (index, width) = (u32::try_from(index).unwrap_or(u32::MAX), range.width().max(1));
            !hidden.row(range.start.row.saturating_add(index / width)) && !hidden.col(range.start.col.saturating_add(index % width))
        })
    };
    let values = eval_list_in(wb, sheet, formula, limit, 0);
    let days = eval_list_in(wb, sheet, days, limit, 0);
    values
        .iter()
        .enumerate()
        .filter(|(index, _)| shown(*index))
        .map(|(index, value)| (days.get(index).and_then(|day| point(day, SparklineEmpty::Gap)), point(value, blanks)))
        .collect()
}

/// The labels of the shown cells of `formula`, and the outer levels above them, as
/// `category_table` gives them for all the cells: the name of a group goes to the first
/// of its cells that is shown. `None` when all of them are shown, or they are not in one block.
pub(super) fn category_table(
    wb: &Workbook,
    sheet: usize,
    (formula, values): (&str, &str),
    limit: usize,
    innermost: bool,
    own: Option<&str>,
) -> Option<(Vec<String>, Vec<Vec<String>>)> {
    let (at, whole) = parse_ref(wb, sheet, formula)?;
    let sh = wb.sheet(at)?;
    Hidden::of(sh, whole)?;
    // whole rows and columns are read as far as the sheet has something
    let used = sh.used_range().map_or(whole.start, |used| used.end);
    let end = CellRef::new(
        if whole.is_full_cols() { whole.end.row.min(used.row.max(whole.start.row)) } else { whole.end.row },
        if whole.is_full_rows() { whole.end.col.min(used.col.max(whole.start.col)) } else { whole.end.col },
    );
    let range = RangeRef::new(whole.start, end);
    let hidden = Hidden::of(sh, range)?;
    let down = match parse_ref(wb, sheet, values).map(|(_, range)| range) {
        Some(values) => values.height() >= values.width(),
        None => range.height() >= range.width(),
    };
    // a list along the other side of its values is one level all the same
    let down = if range.width() == 1 { true } else { range.height() != 1 && down };
    let (lines, levels) = if down {
        (range.start.row..=range.end.row, range.start.col..=range.end.col)
    } else {
        (range.start.col..=range.end.col, range.start.row..=range.end.row)
    };
    let cell = |line: u32, level: u32| if down { CellRef::new(line, level) } else { CellRef::new(level, line) };
    let line_hidden = |line: u32| if down { hidden.row(line) } else { hidden.col(line) };
    let mut shown: Vec<u32> = levels.filter(|level| if down { !hidden.col(*level) } else { !hidden.row(*level) }).collect();
    let mut room = MAX_CATEGORY_BYTES;
    let mut label = |at: CellRef| {
        let text = sh.value_ref(at).map_or_else(String::new, |value| category_label(wb, Some((sh, RangeRef::cell(at))), 0, value, room, own));
        room = room.saturating_sub(text.len());
        text
    };
    let Some(inner) = shown.pop() else { return Some((Vec::new(), Vec::new())) };
    let labels = lines.clone().filter(|line| !line_hidden(*line)).take(limit).map(|line| label(cell(line, inner))).collect();
    let mut outer = Vec::new();
    for level in shown.into_iter().rev().take(if innermost { 0 } else { 3 }) {
        let (mut names, mut group) = (Vec::new(), String::new());
        for line in lines.clone() {
            if names.len() >= limit {
                break;
            }
            let own = label(cell(line, level));
            if !own.is_empty() {
                group = own;
            }
            if !line_hidden(line) {
                names.push(std::mem::take(&mut group));
            }
        }
        outer.push(names);
    }
    Some((labels, outer))
}
