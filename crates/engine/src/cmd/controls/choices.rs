//! What the choice controls hold: the items of a drop-down or list box (the cells of its source),
//! the option buttons of each group, and the values their linked cells give back after an edit.
//!
//! A group is the option buttons inside the same group box (their middle inside its frame; the
//! innermost frame when group boxes nest), or the option buttons outside every group box. Members
//! take their positions in creation order (by id). The cell a group shares is the link of its
//! first member that has one.

use std::collections::{BTreeMap, HashSet};

use gridcraft_calc::Key;
use gridcraft_core::{CellError, CellRef, RangeRef, Value};
use gridcraft_model::{CheckState, ControlKind, FormControl, LineIndex, ListSelection, Sheet, Workbook};

use super::link_target;
use crate::display::cell_text;

/// The most items a list reports; the rest of its source is counted only.
pub const MAX_ITEMS: usize = 500;

/// Where a list's source is: (sheet index, range). `source` is reference text, `host` the sheet
/// the control is on. `None` when it names no range of an existing sheet.
pub fn source_range(wb: &Workbook, host: usize, source: &str) -> Option<(usize, RangeRef)> {
    let text = source.trim().trim_start_matches('=');
    let (sheet, body) = super::split_sheet(text);
    let si = match sheet {
        Some(n) => wb.sheet_index(&n)?,
        None => host,
    };
    wb.sheet(si)?;
    let body = body.trim();
    let range = RangeRef::parse(body).or_else(|| CellRef::parse(body).map(RangeRef::cell))?;
    Some((si, range))
}

/// The first and last row and column of a range, in order: (row, row, column, column).
fn bounds(r: &RangeRef) -> (u32, u32, u32, u32) {
    (r.start.row.min(r.end.row), r.start.row.max(r.end.row), r.start.col.min(r.end.col), r.start.col.max(r.end.col))
}

/// How many cells a range holds.
fn cells_in(r: &RangeRef) -> u64 {
    let (r0, r1, c0, c1) = bounds(r);
    (u64::from(r1 - r0) + 1) * (u64::from(c1 - c0) + 1)
}

/// The number of items of a list: the cells of its source. 0 for a control without a source, or
/// with a source that names no range (a broken one is an empty list).
pub fn item_count(wb: &Workbook, host: usize, c: &FormControl) -> u64 {
    if !c.kind.has_source() {
        return 0;
    }
    c.source.as_deref().and_then(|s| source_range(wb, host, s)).map_or(0, |(_, r)| cells_in(&r))
}

/// The items of a list as its cells show them, row by row, at most [`MAX_ITEMS`]. Empty for a
/// control without a source, or with a broken one.
pub fn items(wb: &Workbook, host: usize, c: &FormControl) -> Vec<String> {
    let Some((si, range)) = c.kind.has_source().then(|| c.source.as_deref().and_then(|s| source_range(wb, host, s))).flatten() else {
        return Vec::new();
    };
    let Some(sh) = wb.sheet(si) else { return Vec::new() };
    let (r0, r1, c0, c1) = bounds(&range);
    let mut out = Vec::new();
    for row in r0..=r1 {
        for col in c0..=c1 {
            if out.len() >= MAX_ITEMS {
                return out;
            }
            out.push(cell_text(wb, sh, CellRef::new(row, col)));
        }
    }
    out
}

/// The item at a position of a list (1 is the first), as its cell shows it, however far down it is.
pub fn item_at(wb: &Workbook, host: usize, c: &FormControl, position: u32) -> Option<String> {
    let (si, range) = c.kind.has_source().then(|| source_range(wb, host, c.source.as_deref()?)).flatten()?;
    let (r0, r1, c0, c1) = bounds(&range);
    let (at, wide) = (position.checked_sub(1)?, c1 - c0 + 1);
    let cell = CellRef::new(r0.checked_add(at / wide).filter(|row| *row <= r1)?, c0 + at % wide);
    wb.sheet(si).map(|sh| cell_text(wb, sh, cell))
}

/// A control's frame in sheet points: (left, top, right, bottom). `rows` and `cols` are where the lines of its sheet start.
fn frame(rows: &LineIndex, cols: &LineIndex, c: &FormControl) -> (f64, f64, f64, f64) {
    let a = &c.anchor;
    let left = cols.start(a.cell.col) + f64::from(a.dx);
    let top = rows.start(a.cell.row) + f64::from(a.dy);
    (left, top, left + f64::from(a.width), top + f64::from(a.height))
}

/// Whether the point (x, y) lies inside a frame (edges included).
fn inside(f: (f64, f64, f64, f64), x: f64, y: f64) -> bool {
    x >= f.0 && x <= f.2 && y >= f.1 && y <= f.3
}

/// A group box: its index into `sh.controls`, its area, and its frame as (left, top, right, bottom).
type Frame = (usize, f64, (f64, f64, f64, f64));

/// The option buttons of each group, as indexes into `sh.controls`, each group in creation order.
/// Option buttons outside every group box form one group of their own.
pub fn option_groups(sh: &Sheet) -> Vec<Vec<usize>> {
    // The places of the lines are worked out once: a sheet can have a size of its own for each of its rows.
    let rows = LineIndex::new(&sh.rows, sh.usual_row_height(), gridcraft_core::MAX_ROWS);
    let cols = LineIndex::new(&sh.cols, sh.default_col_width, gridcraft_core::MAX_COLS);
    // Group boxes with their frames, smallest first: the first frame that holds a button is its
    // innermost one.
    let mut frames: Vec<Frame> = sh
        .controls
        .iter()
        .enumerate()
        .filter(|(_, c)| c.kind == ControlKind::GroupBox)
        .map(|(i, c)| {
            let f = frame(&rows, &cols, c);
            (i, (f.2 - f.0) * (f.3 - f.1), f)
        })
        .collect();
    frames.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut groups: BTreeMap<Option<usize>, Vec<usize>> = BTreeMap::new();
    for (i, c) in sh.controls.iter().enumerate().filter(|(_, c)| c.kind == ControlKind::OptionButton) {
        let (left, top, right, bottom) = frame(&rows, &cols, c);
        let (x, y) = ((left + right) / 2.0, (top + bottom) / 2.0);
        let home = frames.iter().find(|(_, _, f)| inside(*f, x, y)).map(|(g, _, _)| *g);
        groups.entry(home).or_default().push(i);
    }
    groups
        .into_values()
        .map(|mut ids| {
            ids.sort_by_key(|&i| sh.controls.get(i).map_or(u32::MAX, |c| c.id));
            ids
        })
        .collect()
}

/// The ids of the option buttons in the group of option button `id`, in creation order (`id`
/// among them). Empty when `id` is not an option button of the sheet.
pub fn group_of(sh: &Sheet, id: u32) -> Vec<u32> {
    option_groups(sh)
        .into_iter()
        .find(|g| g.iter().any(|&i| sh.controls.get(i).is_some_and(|c| c.id == id)))
        .map(|g| g.into_iter().filter_map(|i| sh.controls.get(i)).map(|c| c.id).collect())
        .unwrap_or_default()
}

/// The value the cell a control's link names holds, if the control takes it. `None` without a link
/// or with one that names no cell of an existing sheet. An empty cell is no value yet, so it moves
/// nothing: a control loaded from a file keeps its state until its cell is set. A cell that the
/// command in `edited` emptied reads as cleared (Empty), as it did before.
fn held_value(wb: &Workbook, host: usize, c: &FormControl, edited: &HashSet<Key>) -> Option<Value> {
    let (si, cell) = link_target(wb, host, c.link.as_deref()?)?;
    let v = wb.sheet(si).and_then(|sh| sh.cell(cell)).map_or(Value::Empty, |x| x.value.clone());
    (!matches!(v, Value::Empty) || edited.contains(&(si, cell))).then_some(v)
}

/// The state a check box's linked value gives: TRUE checked, #N/A mixed, anything else unchecked.
fn state_of_value(v: &Value) -> CheckState {
    match v {
        Value::Bool(true) => CheckState::Checked,
        Value::Error(CellError::NA) => CheckState::Mixed,
        _ => CheckState::Unchecked,
    }
}

/// The position (1-based, within `len`) a number names, if it is a whole number in range. The
/// largest position is [`super::MAX_POSITION`], as a control's value takes no more.
fn position_of(n: f64, len: u64) -> Option<u32> {
    let len = len.min(u64::from(super::MAX_POSITION));
    (n.fract() == 0.0 && n >= 1.0 && n <= len as f64).then_some(n as u32)
}

/// A change a linked cell makes to a control: a new value (sliders, spin buttons, single-choice
/// lists) or a new state (check boxes, option buttons). The index is into the sheet's controls.
#[derive(Debug, PartialEq)]
pub enum Change {
    Value(usize, u32),
    State(usize, CheckState),
}

/// The changes the linked cells of sheet `si` make to its controls. A control changes only when
/// its cell says something else than it holds.
pub fn linked_changes(wb: &Workbook, si: usize, edited: &HashSet<Key>) -> Vec<Change> {
    let Some(sh) = wb.sheet(si) else { return Vec::new() };
    let mut out = Vec::new();
    for (i, c) in sh.controls.iter().enumerate() {
        match c.kind {
            ControlKind::Slider | ControlKind::Spin => {
                if let Some(n) = held_value(wb, si, c, edited).and_then(|v| v.as_f64()) {
                    let v = c.snap(n);
                    if v != c.value {
                        out.push(Change::Value(i, v));
                    }
                }
            }
            ControlKind::CheckBox => {
                if let Some(v) = held_value(wb, si, c, edited) {
                    let st = state_of_value(&v);
                    if st != c.state {
                        out.push(Change::State(i, st));
                    }
                }
            }
            ControlKind::DropDown | ControlKind::ListBox if c.selection == ListSelection::Single => {
                let Some(v) = held_value(wb, si, c, edited) else { continue };
                // A list with no items (its source is gone or broken) has nothing to choose from,
                // so the position its cell names is kept, up to the control's limit: the drop-down
                // and its cell agree, and the choice comes back when the source does.
                let count = item_count(wb, si, c);
                let limit = if count == 0 { u64::MAX } else { count };
                let pos = v.as_f64().and_then(|n| position_of(n, limit)).unwrap_or(0);
                if pos != c.value {
                    out.push(Change::Value(i, pos));
                }
            }
            _ => {}
        }
    }
    // The cell an option group shares chooses the member at the position it names. Groups are
    // only worked out when an option button's cell holds a value: otherwise no group can change.
    let owner_holds = sh.controls.iter().filter(|c| c.kind == ControlKind::OptionButton).any(|c| held_value(wb, si, c, edited).is_some());
    for g in if owner_holds { option_groups(sh) } else { Vec::new() } {
        let members: Vec<&FormControl> = g.iter().filter_map(|&i| sh.controls.get(i)).collect();
        let Some(owner) = members.iter().find(|m| m.link.is_some()) else { continue };
        let Some(v) = held_value(wb, si, owner, edited) else { continue };
        let chosen = v.as_f64().and_then(|n| position_of(n, g.len() as u64)).map(|p| p as usize - 1);
        for (k, &i) in g.iter().enumerate() {
            let want = if chosen == Some(k) { CheckState::Checked } else { CheckState::Unchecked };
            if sh.controls.get(i).is_some_and(|c| c.state != want) {
                out.push(Change::State(i, want));
            }
        }
    }
    out
}

/// After an edit: each control takes what its linked cell holds (see [`linked_changes`]), so
/// editing the cell moves the control. `edited` are the cells the command changed. Sheets without
/// linked controls are left untouched.
pub(crate) fn sync_linked_values(wb: &mut Workbook, edited: &[Key]) {
    // A set, built once: a commit can edit many cells, and each linked control looks its own cell up.
    let edited: HashSet<Key> = if wb.sheets.iter().any(|sh| sh.controls.iter().any(|c| c.link.is_some())) {
        edited.iter().copied().collect()
    } else {
        return;
    };
    for si in 0..wb.sheets.len() {
        if !wb.sheet(si).is_some_and(|sh| sh.controls.iter().any(|c| c.link.is_some())) {
            continue;
        }
        let changes = linked_changes(wb, si, &edited);
        if changes.is_empty() {
            continue;
        }
        let Some(sh) = wb.sheet_mut(si) else { continue };
        for change in changes {
            match change {
                Change::Value(i, v) => {
                    if let Some(c) = sh.controls.get_mut(i) {
                        c.value = v;
                    }
                }
                Change::State(i, st) => {
                    if let Some(c) = sh.controls.get_mut(i) {
                        c.state = st;
                    }
                }
            }
        }
    }
}

/// Marks the first option button of each group (in creation order) as Excel's `firstButton` does,
/// so a file says where each group starts. The groups come from the sheets' geometry, so this runs
/// after every commit and every load: an option button or group box may have been added, moved or
/// removed. Sheets without option buttons are not touched.
pub(crate) fn mark_first_buttons(wb: &mut Workbook) {
    for si in 0..wb.sheets.len() {
        let Some(sh) = wb.sheet(si) else { continue };
        if !sh.controls.iter().any(|c| c.kind == ControlKind::OptionButton) {
            continue;
        }
        let mut first = vec![false; sh.controls.len()];
        for g in option_groups(sh) {
            if let Some(f) = g.first().and_then(|&i| first.get_mut(i)) {
                *f = true;
            }
        }
        // A sheet is copied when it is changed, so one that is right already is only looked at.
        let wrong = |(c, f): (&FormControl, &bool)| c.kind == ControlKind::OptionButton && c.first_in_group != *f;
        if !sh.controls.iter().zip(&first).any(wrong) {
            continue;
        }
        let Some(sh) = wb.sheet_mut(si) else { continue };
        for (c, f) in sh.controls.iter_mut().zip(first).filter(|(c, _)| c.kind == ControlKind::OptionButton) {
            c.first_in_group = f;
        }
    }
}
