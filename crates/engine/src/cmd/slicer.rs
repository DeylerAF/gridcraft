//! Slicers: on-sheet widgets that filter one column of a table, or one field of a PivotTable, by
//! clicking value tiles.
//!
//! A table slicer is a thin front-end over the existing filter machinery: its selection is written
//! as a [`FilterCriterion::Values`] into the sheet's [`AutoFilter`] (over the table's range) and
//! [`super::data::apply_filter`] hides the rows. A PivotTable slicer's selection is the item filter
//! of its field in that PivotTable ([`PivotFilter`]): the two are one state, kept equal by
//! [`reconcile`]. Creating a slicer (`insert.slicer` / `table.insertSlicer`) selects everything,
//! i.e. applies no filter.

use std::collections::{BTreeSet, HashMap, HashSet};

use gridcraft_core::{CellRef, Value};
use gridcraft_model::{Anchor, AnchorMode, Color, FilterCriterion, PivotDateGroup, PivotFilter, PivotSort, PivotTable, Slicer, Theme, Workbook};
use serde_json::{Value as Json, json};

use super::{
    CommandSpec, EngineError, Result, Session, bad, bool_param, cell_param_on, cmd, edit, f64_param, has_doc, str_param, target_sheet, u32_param,
};
use crate::pivot as pv;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "insert.slicer",
            "Slicer",
            ["Insert", "Filters"],
            None,
            "{table? | pivot?: \"PivotTable 1\" or id, column?: \"Region\", columns?: 1, at?: \"H2\", width?, height?}; without table or pivot: the PivotTable whose report holds the active cell, else the table at it",
            has_doc,
            insert_slicer
        ),
        cmd!(
            "table.insertSlicer",
            "Insert Slicer",
            ["Table", "Tools"],
            None,
            "{table?, column?: \"Region\", columns?: 1, at?, width?, height?}",
            has_doc,
            insert_slicer
        ),
        cmd!("slicer.toggle", "Toggle Slicer Value", [], None, "{slicer?: id, value: \"East\", multi?: false}", has_doc, slicer_toggle),
        cmd!("slicer.selectAll", "Clear Slicer Filter", [], None, "{slicer?: id}", has_doc, slicer_select_all),
        cmd!("slicer.clear", "Clear Slicer Filter", [], None, "{slicer?: id}", has_doc, slicer_select_all),
        cmd!("slicer.delete", "Delete Slicer", [], None, "{slicer?: id}", has_doc, slicer_delete),
    ]
}

/// Distinct, non-blank display values of a table column, in ascending order, as Excel lists them.
/// Used to populate a slicer's tiles and to detect "everything selected".
pub fn column_values(wb: &Workbook, sheet: usize, table: &str, column: &str) -> Vec<String> {
    let Some(sh) = wb.sheet(sheet) else { return vec![] };
    let Some(t) = sh.tables.iter().find(|t| t.name.eq_ignore_ascii_case(table)) else { return vec![] };
    let Some(ci) = t.column_index(column) else { return vec![] };
    let Some(dr) = t.data_range() else { return vec![] };
    let col = dr.start.col + ci as u32;
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for row in dr.start.row..=dr.end.row {
        let Some(tile) = super::data::slicer_tile_text(wb, sh, CellRef::new(row, col)) else {
            continue;
        };
        if seen.insert(tile.to_lowercase()) {
            out.push((sh.value(CellRef::new(row, col)), tile));
        }
    }
    pv::in_item_order(wb, out)
}

/// The parts of a slicer as it is drawn, in pixels: the header with the caption, the room at the
/// sides of the tiles and above the first, the height of a tile, the gap between two, and the
/// room before the words of a tile.
pub const HEAD: f32 = 26.0;
pub const SIDE: f32 = 10.0;
pub const ABOVE: f32 = 6.0;
pub const TILE: f32 = 25.0;
pub const GAP: f32 = 3.0;
pub const INSET: f32 = 7.0;

/// What a tile of a slicer is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileLook {
    pub fill: [u8; 3],
    pub edge: [u8; 3],
    pub letters: [u8; 3],
}

/// The colour of a slicer's frame and of the line under its header: the first accent, as in the
/// style Excel gives a new slicer.
pub fn frame_color(theme: &Theme) -> [u8; 3] {
    Color::Theme(4, 0).resolve(theme).unwrap_or_default()
}

/// The look of a tile in that style: a chosen one is filled in a tint of the accent, and the
/// letters of one that the other slicers leave with no data are grey.
pub fn tile_look(theme: &Theme, chosen: bool, has_data: bool) -> TileLook {
    let tint = |tint| Color::Theme(4, tint).resolve(theme).unwrap_or_default();
    match (chosen, has_data) {
        (true, true) => TileLook { fill: tint(600), edge: [0x99; 3], letters: [0; 3] },
        (true, false) => TileLook { fill: tint(800), edge: [0xC0; 3], letters: [0x82; 3] },
        (false, true) => TileLook { fill: [0xFF; 3], edge: [0xCC; 3], letters: [0; 3] },
        (false, false) => TileLook { fill: [0xFF; 3], edge: [0xE0; 3], letters: [0x95; 3] },
    }
}

/// The PivotTable with id `pid`: its sheet and its index there.
pub(crate) fn pivot_position(wb: &Workbook, pid: u32) -> Option<(usize, usize)> {
    wb.sheets.iter().enumerate().find_map(|(si, sh)| sh.pivots.iter().position(|pt| pt.id == pid).map(|pi| (si, pi)))
}

/// Labels without repeats: two labels that differ only in outer spaces or case are one item; the
/// first one stays.
fn dedupe_tiles(labels: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    labels.into_iter().filter(|l| seen.insert(l.trim().to_lowercase())).collect()
}

/// The tiles of a PivotTable slicer: the distinct items of its field in the order the PivotTable
/// shows them (ascending, descending, or source order when the field is sorted by none). Empty when
/// the source has no such field.
fn pivot_tiles(wb: &Workbook, pid: u32, field: &str) -> Vec<String> {
    let Some((si, pi)) = pivot_position(wb, pid) else { return vec![] };
    let Some(pt) = wb.sheet(si).and_then(|sh| sh.pivots.get(pi)) else { return vec![] };
    let Ok(src) = pv::read_source(wb, &pt.source, si) else { return vec![] };
    let Some(col) = src.col(field) else { return vec![] };
    let axis = pt.rows.iter().chain(pt.columns.iter()).find(|f| f.source_col.eq_ignore_ascii_case(field));
    let group = axis.map(|f| f.date_group).unwrap_or_default();
    let labels = match axis.map(|f| f.sort) {
        Some(PivotSort::None) => {
            let fmt = src.formats.get(col).map(String::as_str).unwrap_or("General");
            src.rows.iter().filter_map(|r| r.get(col)).map(|v| pv::item_label(wb, v, group, fmt)).collect()
        }
        Some(PivotSort::Desc) => {
            let mut labels = pv::distinct_labels(wb, &src, col, group, usize::MAX);
            labels.reverse();
            labels
        }
        _ => pv::distinct_labels(wb, &src, col, group, usize::MAX),
    };
    dedupe_tiles(labels)
}

/// A slicer's tiles, in the order its table or PivotTable shows them.
pub fn slicer_tiles(wb: &Workbook, sheet: usize, sl: &Slicer) -> Vec<String> {
    match sl.pivot {
        Some(pid) => pivot_tiles(wb, pid, &sl.column),
        None => column_values(wb, sheet, &sl.table, &sl.column),
    }
}

/// A slicer's tiles as `(value, selected)`, for the UI. `selected` is true for every tile when the
/// slicer has no filter (`selected == None`).
pub fn slicer_items(wb: &Workbook, sheet: usize, sl: &Slicer) -> Vec<(String, bool)> {
    let tiles = slicer_tiles(wb, sheet, sl);
    let Some(selected) = &sl.selected else { return tiles.into_iter().map(|v| (v, true)).collect() };
    let plain = |label: &str| label.trim().to_lowercase();
    let labels: HashSet<String> = selected.iter().map(|x| plain(x)).collect();
    // A tile is selected by its label, or by the number it shows.
    let shown = sl.pivot.map(|pid| pivot_numbers(wb, pid, &sl.column)).unwrap_or_default();
    let named: HashSet<_> = if shown.is_empty() { HashSet::new() } else { selected.iter().filter_map(|x| pv::number_item(x)).collect() };
    let mut numbers = HashMap::new();
    for (number, label) in &shown {
        numbers.entry(plain(label)).or_insert(*number);
    }
    tiles
        .into_iter()
        .map(|v| {
            let label = plain(&v);
            let on = labels.contains(&label) || numbers.get(&label).is_some_and(|number| named.contains(number));
            (v, on)
        })
        .collect()
}

/// The tiles of each table slicer on `sheet` that have data once the OTHER slicers of their table
/// filter the rows: slicer id → labels (trimmed, lowercase). Excel greys the tiles that the other
/// slicers leave with no rows; a printed slicer does the same, and an empty set greys every tile. A
/// PivotTable slicer has no entry (its items come from the field, not from the rows). The table's own
/// filter buttons are not counted: the rows they hide are not kept apart per filter.
pub fn tiles_with_data(wb: &Workbook, sheet: usize) -> HashMap<u32, HashSet<String>> {
    let mut out: HashMap<u32, HashSet<String>> = HashMap::new();
    let Some(sh) = wb.sheet(sheet) else { return out };
    // The table slicers, grouped by the table they filter (table names do not depend on case).
    let mut groups: HashMap<String, Vec<&Slicer>> = HashMap::new();
    for sl in sh.slicers.iter().filter(|s| s.pivot.is_none()) {
        groups.entry(sl.table.to_lowercase()).or_default().push(sl);
    }
    for group in groups.values() {
        let Some(first) = group.first() else { continue };
        let Some(t) = sh.tables.iter().find(|t| t.name.eq_ignore_ascii_case(&first.table)) else { continue };
        let Some(dr) = t.data_range() else { continue };
        for sl in group {
            out.entry(sl.id).or_default();
        }
        // Each slicer's column in the sheet, and its selection as trimmed lowercase labels (None: all).
        let columns: Vec<Option<u32>> = group
            .iter()
            .map(|sl| t.column_index(&sl.column).and_then(|ci| u32::try_from(ci).ok()).and_then(|ci| dr.start.col.checked_add(ci)))
            .collect();
        let picked: Vec<Option<HashSet<String>>> =
            group.iter().map(|sl| sl.selected.as_ref().map(|set| set.iter().map(|x| x.trim().to_lowercase()).collect())).collect();
        for row in dr.start.row..=dr.end.row {
            let labels: Vec<Option<String>> = columns
                .iter()
                .map(|col| col.and_then(|col| super::data::slicer_tile_text(wb, sh, CellRef::new(row, col))).map(|v| v.trim().to_lowercase()))
                .collect();
            // Count the slicers whose selection leaves this row out; a second one ends the count.
            let (mut outside, mut first_outside) = (0usize, 0usize);
            for (j, (label, set)) in labels.iter().zip(&picked).enumerate() {
                let inside = match set {
                    None => true,
                    Some(set) => label.as_ref().is_some_and(|l| set.contains(l)),
                };
                if !inside {
                    if outside == 0 {
                        first_outside = j;
                    }
                    outside += 1;
                    if outside > 1 {
                        break;
                    }
                }
            }
            match outside {
                // Inside every selection: each slicer's tile in this row has data.
                0 => {
                    for (sl, label) in group.iter().zip(&labels) {
                        if let Some(l) = label {
                            out.entry(sl.id).or_default().insert(l.clone());
                        }
                    }
                }
                // Left out by one slicer only: that slicer's tile in this row still has data.
                1 => {
                    if let (Some(sl), Some(Some(l))) = (group.get(first_outside), labels.get(first_outside)) {
                        out.entry(sl.id).or_default().insert(l.clone());
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// The numbers of a PivotTable's field, each with its label under the source's format, when the field
/// is not grouped by dates on an axis (the items of a grouped field are its groups).
fn pivot_numbers(wb: &Workbook, pid: u32, field: &str) -> Vec<(u64, String)> {
    let Some((si, pi)) = pivot_position(wb, pid) else { return vec![] };
    let Some(pt) = wb.sheet(si).and_then(|sh| sh.pivots.get(pi)) else { return vec![] };
    if date_grouped_on_axis(pt, field) {
        return vec![];
    }
    let Ok(src) = pv::read_source(wb, &pt.source, si) else { return vec![] };
    let Some(col) = src.col(field) else { return vec![] };
    let fmt = src.formats.get(col).map(String::as_str).unwrap_or("General");
    let mut seen: HashMap<u64, String> = HashMap::new();
    for r in &src.rows {
        if let Some(Value::Number(n)) = r.get(col) {
            seen.entry(pv::number_key(*n)).or_insert_with(|| pv::item_label(wb, &Value::Number(*n), PivotDateGroup::None, fmt));
        }
    }
    seen.into_iter().collect()
}

/// The selection without the items the source no longer has. An item is kept while the source has it,
/// as its label or as its number under any format (`5` is `5.00` once the format shows two decimals),
/// and it is kept as it was written. Everything selected is `None`, as for a table slicer.
fn prune(selected: Option<Vec<String>>, tiles: &[String], numbers: &[(u64, String)]) -> Option<Vec<String>> {
    if tiles.is_empty() {
        return selected;
    }
    let key = |s: &str| s.trim().to_lowercase();
    let items = selected?;
    let labels: BTreeSet<String> = tiles.iter().map(|t| key(t)).collect();
    let keys: HashSet<u64> = numbers.iter().map(|(k, _)| *k).collect();
    let kept: Vec<String> =
        items.iter().filter(|x| labels.contains(&key(x)) || pv::number_item(x).is_some_and(|k| keys.contains(&k))).cloned().collect();
    if tiles.iter().all(|t| items.iter().any(|x| key(x) == key(t))) { None } else { Some(kept) }
}

/// Makes a PivotTable's item filters and its slicers one state. With `from_pivot`, the filters are
/// what a command just set and the slicers follow them; otherwise the slicers are, and the one named
/// by `prefer` (the one just clicked) decides for its field. Either way each field a slicer is
/// connected to gets its filter (made when missing), the selection keeps only the items the source
/// still has, and a filter that only slicers made goes once no slicer is on its field.
pub(crate) fn reconcile(wb: &mut Workbook, pid: u32, prefer: Option<u32>, from_pivot: bool) {
    let Some((si, pi)) = pivot_position(wb, pid) else { return };
    let connected: Vec<(u32, String, Option<Vec<String>>)> = wb
        .sheets
        .iter()
        .flat_map(|sh| sh.slicers.iter())
        .filter(|sl| sl.pivot == Some(pid))
        .map(|sl| (sl.id, sl.column.clone(), sl.selected.clone()))
        .collect();
    let mut fields: Vec<(String, Option<Vec<String>>)> = Vec::new();
    for (_, column, selected) in &connected {
        if fields.iter().any(|(f, _)| f.eq_ignore_ascii_case(column)) {
            continue;
        }
        let base = if from_pivot {
            wb.sheet(si)
                .and_then(|sh| sh.pivots.get(pi))
                .and_then(|pt| pt.filters.iter().find(|f| f.source_col.eq_ignore_ascii_case(column)))
                .and_then(|f| f.selected.clone())
        } else {
            match connected.iter().find(|(id, c, _)| Some(*id) == prefer && c.eq_ignore_ascii_case(column)) {
                Some((_, _, chosen)) => chosen.clone(),
                None => selected.clone(),
            }
        };
        fields.push((column.clone(), base));
    }
    let resolved: Vec<(String, Option<Vec<String>>)> = fields
        .into_iter()
        .map(|(field, base)| {
            let tiles = pivot_tiles(wb, pid, &field);
            let numbers = pivot_numbers(wb, pid, &field);
            let selected = prune(base, &tiles, &numbers);
            (field, selected)
        })
        .collect();
    // Only the sheets holding a slicer of this PivotTable are copied for writing.
    let slicer_sheets: Vec<usize> =
        (0..wb.sheets.len()).filter(|i| wb.sheet(*i).is_some_and(|sh| sh.slicers.iter().any(|sl| sl.pivot == Some(pid)))).collect();
    let Some(pt) = wb.sheet_mut(si).and_then(|sh| sh.pivots.get_mut(pi)) else { return };
    for (field, selected) in &resolved {
        match pt.filters.iter_mut().find(|f| f.source_col.eq_ignore_ascii_case(field)) {
            Some(f) => f.selected = selected.clone(),
            None => pt.filters.push(PivotFilter { source_col: field.clone(), selected: selected.clone(), slicer: true }),
        }
    }
    pt.filters.retain(|f| !f.slicer || resolved.iter().any(|(field, _)| field.eq_ignore_ascii_case(&f.source_col)));
    for i in slicer_sheets {
        let Some(sh) = wb.sheet_mut(i) else { continue };
        for sl in sh.slicers.iter_mut().filter(|sl| sl.pivot == Some(pid)) {
            if let Some((_, selected)) = resolved.iter().find(|(field, _)| field.eq_ignore_ascii_case(&sl.column)) {
                sl.selected = selected.clone();
            }
        }
    }
}

/// Whether a PivotTable's field is grouped by dates on an axis. Its items are then the groups, which
/// a slicer cannot select, and a slicer on it is not written.
pub(crate) fn date_grouped_on_axis(pt: &PivotTable, field: &str) -> bool {
    pt.rows.iter().chain(pt.columns.iter()).any(|f| f.source_col.eq_ignore_ascii_case(field) && f.date_group != PivotDateGroup::None)
}

/// A slicer change never overwrites cells. A report that would grow into data says so without the
/// `replace` hint: a slicer command cannot pass `replace`, so the hint would send the user nowhere.
fn click_refresh_error(e: String) -> String {
    match e.strip_prefix("There's already data in ").and_then(|rest| rest.split(". Do you want").next()) {
        Some(cell) => format!("The PivotTable report would grow into data at {cell}. Clear that data first: a slicer does not overwrite cells."),
        None => e,
    }
}

/// Writes a slicer's selection into what it filters and re-applies it: the table's filter, or, for a
/// PivotTable slicer, the PivotTable's item filter, after which the PivotTable is recalculated.
fn reapply_slicer(wb: &mut Workbook, sheet: usize, id: u32) -> Result<()> {
    let Some(sl) = wb.sheet(sheet).and_then(|sh| sh.slicers.iter().find(|s| s.id == id)).cloned() else { return Ok(()) };
    if let Some(pid) = sl.pivot {
        reconcile(wb, pid, Some(id), false);
        if let Some((si, pi)) = pivot_position(wb, pid) {
            pv::refresh(wb, si, pi, false).map_err(|e| EngineError::Other(click_refresh_error(e)))?;
        }
        return Ok(());
    }
    let criterion = sl.selected.map(|values| {
        let identities = values.iter().map(|v| super::data::slicer_identity_token(v)).collect();
        FilterCriterion::Values { values, blanks: false, identities, dates: vec![], calendar_type: None }
    });
    super::data::set_table_criterion(wb, sheet, &sl.table, &sl.column, criterion);
    Ok(())
}

fn insert_slicer(s: &mut Session, p: &Json) -> Result<Json> {
    if let Some(pivot) = p.get("pivot").filter(|v| !v.is_null()) {
        return insert_pivot_slicer(s, p, pivot);
    }
    // Without `table`, a cell in a PivotTable's report picks that PivotTable.
    if str_param(p, "table").is_none() {
        let d = s.doc()?;
        let sh = d.wb.active().ok_or(EngineError::NoDocument)?;
        let at = d.selection.active;
        if let Some(pt) = sh.pivots.iter().find(|pt| pt.last_range.is_some_and(|r| r.contains(at))) {
            let pivot = Json::from(pt.id);
            return insert_pivot_slicer(s, p, &pivot);
        }
    }
    // A table named by `table` is found on any sheet, as the other table commands find it, and the slicer goes on that
    // table's sheet. Looked up on the active sheet only, a named table on another sheet gave "Select a cell inside a
    // table first, or pass `table`" although `table` was passed.
    let named = match str_param(p, "table") {
        Some(name) => Some(s.doc()?.wb.table(name).ok_or_else(|| bad("insert.slicer", format!("no table named `{name}`")))?),
        None => None,
    };
    let sheet = match named {
        Some((si, _)) => si,
        None => target_sheet(s, p)?,
    };
    crate::cmd::refuse_locked_objects(s, sheet)?;
    let d = s.doc()?;
    let sh = d.wb.sheet(sheet).ok_or(EngineError::NoDocument)?;
    let t = match named {
        Some((_, ti)) => sh.tables.get(ti),
        None => sh.table_at(d.selection.active),
    }
    .ok_or_else(|| EngineError::Other("Select a cell inside a table first, or pass `table`.".into()))?;
    let column = match str_param(p, "column") {
        Some(c) => t
            .columns
            .iter()
            .find(|tc| tc.name.eq_ignore_ascii_case(c))
            .map(|tc| tc.name.clone())
            .ok_or_else(|| bad("insert.slicer", format!("table has no column `{c}`")))?,
        None => {
            // Default to the active cell's column within the table, else the first column.
            let idx = d.selection.active.col.checked_sub(t.range.start.col).map(|o| o as usize).filter(|o| *o < t.columns.len()).unwrap_or(0);
            t.columns.get(idx).map(|tc| tc.name.clone()).ok_or_else(|| bad("insert.slicer", "the table has no columns"))?
        }
    };
    let table = t.name.clone();
    let at = cell_param_on(s, p, "at", sheet)?
        .unwrap_or_else(|| CellRef::new(t.range.start.row, t.range.end.col.saturating_add(2).min(gridcraft_core::MAX_COLS - 1)));
    let columns = u32_param(p, "columns").unwrap_or(1).clamp(1, 10);
    let width = f64_param(p, "width").unwrap_or(168.0).clamp(60.0, 10000.0) as f32;
    let height = f64_param(p, "height").unwrap_or(200.0).clamp(60.0, 10000.0) as f32;
    let id = d.wb.next_object_id();
    let slicer = Slicer {
        id,
        table,
        pivot: None,
        column: column.clone(),
        caption: column,
        anchor: Anchor { cell: at, dx: 4.0, dy: 4.0, width, height, mode: AnchorMode::MoveOnly },
        selected: None,
        columns,
    };
    edit(s, |cx| {
        cx.sheet_mut(sheet)?.slicers.push(slicer);
        Ok(json!({"slicer": id}))
    })
}

/// A slicer on a PivotTable field. It goes on the PivotTable's sheet, starts from the PivotTable's
/// own filter of the field, and is named by `pivot` (name or id).
fn insert_pivot_slicer(s: &mut Session, p: &Json, pivot: &Json) -> Result<Json> {
    const C: &str = "insert.slicer";
    let shown = pivot.as_str().map_or_else(|| pivot.to_string(), str::to_string);
    let (si, pt, column, selected, anchor_at) = {
        let d = s.doc()?;
        let (si, pi) =
            d.wb.sheets
                .iter()
                .enumerate()
                .find_map(|(si, sh)| {
                    sh.pivots
                        .iter()
                        .position(|pt| match pivot {
                            Json::String(n) => pt.name.eq_ignore_ascii_case(n),
                            Json::Number(n) => n.as_u64() == Some(u64::from(pt.id)),
                            _ => false,
                        })
                        .map(|pi| (si, pi))
                })
                .ok_or_else(|| bad(C, format!("no PivotTable `{shown}`")))?;
        let pt = d.wb.sheet(si).and_then(|sh| sh.pivots.get(pi)).cloned().ok_or_else(|| bad(C, format!("no PivotTable `{shown}`")))?;
        let src = pv::read_source(&d.wb, &pt.source, si).map_err(|e| bad(C, e))?;
        let field = |name: &str| src.col(name).and_then(|c| src.headers.get(c).cloned());
        let column = match str_param(p, "column") {
            Some(c) => field(c).ok_or_else(|| bad(C, format!("the PivotTable has no field `{c}`")))?,
            None => pt
                .rows
                .first()
                .or(pt.columns.first())
                .and_then(|f| field(&f.source_col))
                .or_else(|| src.headers.first().cloned())
                .ok_or_else(|| bad(C, "the PivotTable has no fields"))?,
        };
        let selected = pt.filters.iter().find(|f| f.source_col.eq_ignore_ascii_case(&column)).and_then(|f| f.selected.clone());
        let anchor_at = pt.last_range.map_or((pt.anchor.row, pt.anchor.col), |r| (r.start.row, r.end.col));
        (si, pt, column, selected, anchor_at)
    };
    crate::cmd::refuse_locked_objects(s, si)?;
    if date_grouped_on_axis(&pt, &column) {
        return Err(bad(C, format!("`{column}` is grouped by dates on an axis, so a slicer cannot filter it; remove the grouping first")));
    }
    let at = match cell_param_on(s, p, "at", si)? {
        Some(at) => at,
        None => CellRef::new(anchor_at.0, anchor_at.1.saturating_add(2).min(gridcraft_core::MAX_COLS - 1)),
    };
    let columns = u32_param(p, "columns").unwrap_or(1).clamp(1, 10);
    let width = f64_param(p, "width").unwrap_or(168.0).clamp(60.0, 10000.0) as f32;
    let height = f64_param(p, "height").unwrap_or(200.0).clamp(60.0, 10000.0) as f32;
    let id = s.doc()?.wb.next_object_id();
    let slicer = Slicer {
        id,
        table: String::new(),
        pivot: Some(pt.id),
        column: column.clone(),
        caption: column,
        anchor: Anchor { cell: at, dx: 4.0, dy: 4.0, width, height, mode: AnchorMode::MoveOnly },
        selected,
        columns,
    };
    let pid = pt.id;
    let name = pt.name.clone();
    edit(s, |cx| {
        cx.sheet_mut(si)?.slicers.push(slicer);
        reconcile(&mut cx.wb, pid, Some(id), false);
        Ok(json!({"slicer": id, "pivot": name}))
    })
}

/// The target slicer: by `slicer` id, else the last one on the active sheet.
fn find_slicer(s: &Session, p: &Json) -> Result<(usize, u32)> {
    let d = s.doc()?;
    let sh = d.wb.active().ok_or(EngineError::NoDocument)?;
    let idx = match u32_param(p, "slicer") {
        Some(id) => sh.slicers.iter().position(|x| x.id == id),
        None => sh.slicers.len().checked_sub(1),
    };
    idx.and_then(|i| sh.slicers.get(i).map(|x| (i, x.id))).ok_or_else(|| bad("slicer", "no slicer on this sheet"))
}

fn slicer_toggle(s: &mut Session, p: &Json) -> Result<Json> {
    let (idx, id) = find_slicer(s, p)?;
    let value = str_param(p, "value").ok_or_else(|| bad("slicer.toggle", "missing `value`"))?.to_string();
    let multi = bool_param(p, "multi").unwrap_or(false);
    let sheet = s.doc()?.wb.active_sheet();
    let (slicer, current) = {
        let d = s.doc()?;
        let sl = d.wb.active().and_then(|sh| sh.slicers.get(idx)).ok_or_else(|| bad("slicer.toggle", "no slicer"))?;
        (sl.clone(), sl.selected.clone())
    };
    let all = slicer_tiles(&s.doc()?.wb, sheet, &slicer);
    let trimmed_val = value.trim();
    if !all.iter().any(|v| v.trim().to_lowercase() == trimmed_val.to_lowercase()) {
        return Err(bad("slicer.toggle", "value is not in the column"));
    }
    let dedup_tiles = |items: Vec<String>| -> Vec<String> {
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        for item in items {
            let t = item.trim();
            if !t.is_empty() && seen.insert(t.to_lowercase()) {
                out.push(t.to_string());
            }
        }
        out
    };
    let normalized_current = current.map(dedup_tiles);
    let new_selected: Option<Vec<String>> = if multi {
        let mut set: Vec<String> = normalized_current.unwrap_or_else(|| all.clone());
        let before = set.len();
        set.retain(|x| x.trim().to_lowercase() != trimmed_val.to_lowercase());
        if set.len() == before {
            set.push(trimmed_val.to_string());
        }
        // Everything selected is the same as no filter.
        if set.len() == all.len() && all.iter().all(|a| set.iter().any(|x| x.trim().to_lowercase() == a.trim().to_lowercase())) {
            None
        } else {
            Some(set)
        }
    } else {
        // Single click: show only this value; clicking the sole selected value clears the filter.
        match &normalized_current {
            Some(set) if set.len() == 1 && set.iter().any(|x| x.trim().to_lowercase() == trimmed_val.to_lowercase()) => None,
            _ => Some(vec![trimmed_val.to_string()]),
        }
    };
    edit(s, |cx| {
        if let Some(sl) = cx.sheet_mut(sheet)?.slicers.get_mut(idx) {
            sl.selected = new_selected;
        }
        reapply_slicer(&mut cx.wb, sheet, id)?;
        cx.structural = true;
        Ok(Json::Null)
    })
}

fn slicer_select_all(s: &mut Session, p: &Json) -> Result<Json> {
    let (idx, id) = find_slicer(s, p)?;
    let sheet = s.doc()?.wb.active_sheet();
    edit(s, |cx| {
        if let Some(sl) = cx.sheet_mut(sheet)?.slicers.get_mut(idx) {
            sl.selected = None;
        }
        reapply_slicer(&mut cx.wb, sheet, id)?;
        cx.structural = true;
        Ok(Json::Null)
    })
}

fn slicer_delete(s: &mut Session, p: &Json) -> Result<Json> {
    let (idx, id) = find_slicer(s, p)?;
    let sheet = s.doc()?.wb.active_sheet();
    crate::cmd::refuse_locked_objects(s, sheet)?;
    edit(s, |cx| {
        let pivot = cx.wb.sheet(sheet).and_then(|sh| sh.slicers.get(idx)).and_then(|sl| sl.pivot);
        if let Some(sl) = cx.sheet_mut(sheet)?.slicers.get_mut(idx) {
            sl.selected = None;
        }
        // Its filter goes with it: the table's, or the PivotTable's item filter of its field.
        reapply_slicer(&mut cx.wb, sheet, id)?;
        cx.sheet_mut(sheet)?.slicers.retain(|x| x.id != id);
        if let Some(pid) = pivot {
            reconcile(&mut cx.wb, pid, None, false);
        }
        cx.structural = true;
        Ok(Json::Null)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sheet with two tables, a slicer on each.
    fn two_tables() -> (Session, u64, u64) {
        let mut s = Session::new();
        s.execute("file.new", json!({})).unwrap();
        s.execute("range.setValues", json!({"range": "A1", "values": [["Region", "N"], ["East", 1], ["West", 2], ["East", 3]]})).unwrap();
        s.execute("insert.table", json!({"range": "A1:B4"})).unwrap();
        s.execute("range.setValues", json!({"range": "A11", "values": [["City", "N"], ["Oslo", 1], ["Rome", 2]]})).unwrap();
        s.execute("insert.table", json!({"range": "A11:B13"})).unwrap();
        let names: Vec<String> = s.doc().unwrap().wb.sheets[0].tables.iter().map(|t| t.name.clone()).collect();
        let mut add = |table: &str, column: &str| {
            s.execute("insert.slicer", json!({"table": table, "column": column})).unwrap().get("slicer").and_then(Json::as_u64).unwrap()
        };
        let (a, b) = (add(&names[0], "Region"), add(&names[1], "City"));
        (s, a, b)
    }

    fn hidden(s: &Session) -> Vec<u32> {
        let sheet = &s.doc().unwrap().wb.sheets[0];
        sheet.rows.iter().filter(|(_, r)| r.hidden).map(|(row, _)| row + 1).collect()
    }

    #[test]
    fn slicers_of_two_tables_filter_each_its_own() {
        let (mut s, a, b) = two_tables();
        s.execute("slicer.toggle", json!({"slicer": a, "value": "East"})).unwrap();
        s.execute("slicer.toggle", json!({"slicer": b, "value": "Rome"})).unwrap();
        assert_eq!(hidden(&s), [3, 12]);
        s.execute("slicer.clear", json!({"slicer": a})).unwrap();
        assert_eq!(hidden(&s), [12]);
        s.execute("slicer.delete", json!({"slicer": b})).unwrap();
        assert!(hidden(&s).is_empty());
    }

    #[test]
    fn a_slicer_follows_its_table_and_its_column() {
        let (mut s, a, _) = two_tables();
        let table = s.doc().unwrap().wb.sheets[0].tables[0].name.clone();
        s.execute("table.rename", json!({"table": table, "name": "Sales"})).unwrap();
        s.execute("range.setValues", json!({"range": "A1", "values": [["Zone"]]})).unwrap();
        let sl = s.doc().unwrap().wb.sheets[0].slicers[0].clone();
        assert_eq!((sl.table.as_str(), sl.column.as_str()), ("Sales", "Zone"));
        s.execute("slicer.toggle", json!({"slicer": a, "value": "West"})).unwrap();
        assert_eq!(hidden(&s), [2, 4]);
    }

    #[test]
    fn a_saved_selection_can_be_taken_off_again() {
        let (mut s, a, b) = two_tables();
        s.execute("slicer.toggle", json!({"slicer": a, "value": "East"})).unwrap();
        s.execute("slicer.toggle", json!({"slicer": b, "value": "Rome"})).unwrap();
        let bytes = gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap();
        let (wb, _) = gridcraft_xlsx::read_xlsx(&bytes).unwrap();
        assert_eq!(wb.sheets[0].slicers.iter().map(|x| x.selected.clone().unwrap()).collect::<Vec<_>>(), [["East"], ["Rome"]]);
        let ids: Vec<u32> = wb.sheets[0].slicers.iter().map(|x| x.id).collect();
        s.doc_mut().unwrap().wb = wb.into();
        assert_eq!(hidden(&s), [3, 12]);
        for id in ids {
            s.execute("slicer.clear", json!({"slicer": id})).unwrap();
        }
        assert!(hidden(&s).is_empty());
    }
}

#[cfg(test)]
mod pivot_tests {
    use super::*;
    use gridcraft_core::CellRef;

    /// Region, Product, Units, Sales: 12 records; East 415, West 285, North 135 in Sales.
    fn sales() -> Session {
        let mut s = Session::new();
        s.new_workbook();
        let rows = json!([
            ["Region", "Product", "Units", "Sales"],
            ["East", "Apples", 10, 100],
            ["West", "Apples", 5, 50],
            ["East", "Pears", 8, 120],
            ["North", "Pears", 2, 30],
            ["West", "Plums", 7, 70],
            ["East", "Plums", 4, 60],
            ["North", "Apples", 9, 90],
            ["West", "Pears", 3, 45],
            ["East", "Apples", 6, 60],
            ["North", "Plums", 1, 15],
            ["West", "Apples", 12, 120],
            ["East", "Pears", 5, 75]
        ]);
        s.execute("range.setValues", json!({"range": "A1", "values": rows})).unwrap();
        s.execute("selection.set", json!({"range": "A1"})).unwrap();
        s
    }

    fn text(s: &Session, a: &str) -> String {
        s.doc().unwrap().wb.active().unwrap().value(CellRef::parse(a).unwrap()).display()
    }

    /// Writes `value` into the data sheet's cell `a1`, then makes the report's sheet active again.
    fn set_source(s: &mut Session, a1: &str, value: &str) {
        let report = s.doc().unwrap().wb.active_sheet();
        let data = s.doc().unwrap().wb.sheets.len() - 1;
        s.execute("sheet.activate", json!({"sheet": data})).unwrap();
        s.execute("range.setValues", json!({"range": a1, "values": [[value]]})).unwrap();
        s.execute("sheet.activate", json!({"sheet": report})).unwrap();
    }

    /// The report's row (0-based) whose first column holds `label`.
    fn row_of(s: &Session, label: &str) -> Option<u32> {
        let sh = s.doc().unwrap().wb.active().unwrap();
        let r = sh.pivots.last().unwrap().last_range.unwrap();
        (r.start.row..=r.end.row).find(|row| sh.value(CellRef::new(*row, r.start.col)).display() == label)
    }

    /// The grand total of the report's Sales column.
    fn grand_total(s: &Session) -> f64 {
        let row = row_of(s, "Grand Total").unwrap();
        let sh = s.doc().unwrap().wb.active().unwrap();
        let r = sh.pivots.last().unwrap().last_range.unwrap();
        sh.value(CellRef::new(row, r.start.col + 1)).as_f64().unwrap()
    }

    fn pivot_of(s: &Session) -> gridcraft_model::PivotTable {
        s.doc().unwrap().wb.active().unwrap().pivots.last().unwrap().clone()
    }

    /// A PivotTable of Sales by Product, and a slicer on `column` of it, with its id.
    fn product_pivot_with_slicer(column: &str) -> (Session, u32) {
        let mut s = sales();
        s.execute("insert.pivotTable", json!({"rows": ["Product"], "values": ["Sales"]})).unwrap();
        let pid = pivot_of(&s).id;
        let id = s.execute("insert.slicer", json!({"pivot": pid, "column": column})).unwrap()["slicer"].as_u64().unwrap() as u32;
        (s, id)
    }

    fn slicer(s: &Session, id: u32) -> Slicer {
        s.doc().unwrap().wb.active().unwrap().slicers.iter().find(|x| x.id == id).unwrap().clone()
    }

    fn region_filter(s: &Session) -> Option<PivotFilter> {
        pivot_of(s).filters.iter().find(|f| f.source_col == "Region").cloned()
    }

    #[test]
    fn a_pivot_slicer_on_a_field_not_on_an_axis_filters_the_report_without_a_filter_row() {
        let (mut s, id) = product_pivot_with_slicer("Region");
        assert_eq!(slicer(&s, id).pivot, Some(pivot_of(&s).id));
        assert_eq!(slicer(&s, id).table, "");
        assert_eq!(slicer(&s, id).selected, None, "a new slicer applies no filter");
        assert_eq!(grand_total(&s), 835.0);
        s.execute("slicer.toggle", json!({"slicer": id, "value": "East"})).unwrap();
        assert_eq!(grand_total(&s), 415.0);
        assert_eq!(text(&s, "A1"), "", "the field is not a report filter: no filter row above the body");
        assert_eq!(text(&s, "A3"), "Row Labels");
        assert_eq!(region_filter(&s), Some(PivotFilter { source_col: "Region".into(), selected: Some(vec!["East".into()]), slicer: true }));
        assert_eq!(slicer(&s, id).selected, Some(vec!["East".into()]));
    }

    #[test]
    fn a_single_click_shows_one_value_and_a_second_one_is_added_with_multi() {
        let (mut s, id) = product_pivot_with_slicer("Region");
        s.execute("slicer.toggle", json!({"slicer": id, "value": "East"})).unwrap();
        s.execute("slicer.toggle", json!({"slicer": id, "value": "West", "multi": true})).unwrap();
        assert_eq!(grand_total(&s), 700.0);
        assert_eq!(slicer(&s, id).selected.map(|v| v.len()), Some(2));
        // Selecting every value is no filter.
        s.execute("slicer.toggle", json!({"slicer": id, "value": "North", "multi": true})).unwrap();
        assert_eq!(slicer(&s, id).selected, None);
        assert_eq!(grand_total(&s), 835.0);
        // Clicking the only selected value again clears the filter.
        s.execute("slicer.toggle", json!({"slicer": id, "value": "West"})).unwrap();
        s.execute("slicer.toggle", json!({"slicer": id, "value": "West"})).unwrap();
        assert_eq!(grand_total(&s), 835.0);
        // Clear leaves the filter with nothing selected, as the pivot shows nothing in the table.
        s.execute("slicer.clear", json!({"slicer": id})).unwrap();
        assert_eq!(region_filter(&s).and_then(|f| f.selected), None);
        assert_eq!(grand_total(&s), 835.0);
    }

    #[test]
    fn the_field_on_columns_and_on_rows_are_filtered_too() {
        let mut s = sales();
        s.execute("insert.pivotTable", json!({"rows": ["Product"], "columns": ["Region"], "values": ["Sales"]})).unwrap();
        let pid = pivot_of(&s).id;
        let id = s.execute("insert.slicer", json!({"pivot": pid, "column": "Region"})).unwrap()["slicer"].as_u64().unwrap() as u32;
        s.execute("slicer.toggle", json!({"slicer": id, "value": "West"})).unwrap();
        // The West column is the only column left: its total is the grand total of the report.
        assert_eq!(grand_total(&s), 285.0);
        let on_rows = {
            let (mut s, id) = product_pivot_with_slicer("Product");
            s.execute("slicer.toggle", json!({"slicer": id, "value": "Plums"})).unwrap();
            grand_total(&s)
        };
        assert_eq!(on_rows, 145.0);
    }

    #[test]
    fn the_filter_area_shows_the_slicer_state_and_the_filter_drives_the_slicer() {
        let mut s = sales();
        s.execute("insert.pivotTable", json!({"rows": ["Product"], "values": ["Sales"], "filters": ["Region"]})).unwrap();
        let pid = pivot_of(&s).id;
        let id = s.execute("insert.slicer", json!({"pivot": pid, "column": "Region"})).unwrap()["slicer"].as_u64().unwrap() as u32;
        s.execute("slicer.toggle", json!({"slicer": id, "value": "East"})).unwrap();
        assert_eq!(text(&s, "B1"), "East", "the report filter shows the slicer's selection");
        s.execute("pivot.filter", json!({"field": "Region", "selected": ["North"]})).unwrap();
        assert_eq!(slicer(&s, id).selected, Some(vec!["North".into()]), "the filter changed, so does the slicer");
        assert_eq!(grand_total(&s), 135.0);
        s.execute("pivot.filter", json!({"field": "Region", "selected": null})).unwrap();
        assert_eq!(slicer(&s, id).selected, None);
        assert_eq!(region_filter(&s).map(|f| f.slicer), Some(false), "a report filter stays a report filter");
    }

    #[test]
    fn a_hidden_item_of_a_row_field_is_the_slicer_selection() {
        let mut s = sales();
        s.execute("insert.pivotTable", json!({"rows": ["Product"], "values": ["Sales"]})).unwrap();
        let pid = pivot_of(&s).id;
        let id = s.execute("insert.slicer", json!({"pivot": pid, "column": "Product"})).unwrap()["slicer"].as_u64().unwrap() as u32;
        assert_eq!(slicer(&s, id).selected, None);
        s.execute("pivot.filter", json!({"field": "Product", "selected": ["Apples"]})).unwrap();
        assert_eq!(slicer(&s, id).selected, Some(vec!["Apples".into()]));
        assert_eq!(text(&s, "A4"), "Apples");
        s.execute("slicer.toggle", json!({"slicer": id, "value": "Pears"})).unwrap();
        assert_eq!(text(&s, "A4"), "Pears");
        assert_eq!(text(&s, "A5"), "Grand Total");
    }

    #[test]
    fn tiles_follow_the_pivot_order_for_ascending_descending_and_source_order() {
        let mut s = sales();
        s.execute("insert.pivotTable", json!({"rows": ["Region"], "values": ["Sales"]})).unwrap();
        let pid = pivot_of(&s).id;
        let id = s.execute("insert.slicer", json!({"pivot": pid, "column": "Region"})).unwrap()["slicer"].as_u64().unwrap() as u32;
        let tiles = |s: &Session| slicer_items(&s.doc().unwrap().wb, 0, &slicer(s, id)).into_iter().map(|(v, _)| v).collect::<Vec<_>>();
        assert_eq!(tiles(&s), ["East", "North", "West"]);
        s.execute("pivot.sort", json!({"field": "Region", "order": "desc"})).unwrap();
        assert_eq!(tiles(&s), ["West", "North", "East"]);
        s.execute("pivot.sort", json!({"field": "Region", "order": "none"})).unwrap();
        assert_eq!(tiles(&s), ["East", "West", "North"], "source order: first appearance");
    }

    #[test]
    fn tiles_of_a_table_are_in_ascending_order_and_months_by_the_calendar() {
        let mut s = Session::new();
        s.new_workbook();
        let rows = json!([["Month", "Name", "Size"], ["Mar", "pear", 10], ["Jan", "Fig", 9], ["Total", "apple", 100], ["feb", "Fig", 9]]);
        s.execute("range.setValues", json!({"range": "A1", "values": rows})).unwrap();
        s.execute("insert.table", json!({"range": "A1:C5", "name": "Fruit"})).unwrap();
        let wb = &s.doc().unwrap().wb;
        assert_eq!(column_values(wb, 0, "Fruit", "Month"), ["Jan", "feb", "Mar", "Total"], "months first, by the calendar");
        assert_eq!(column_values(wb, 0, "Fruit", "Name"), ["apple", "Fig", "pear"]);
        assert_eq!(column_values(wb, 0, "Fruit", "Size"), ["9", "10", "100"]);
    }

    #[test]
    fn undo_takes_back_one_click() {
        let (mut s, id) = product_pivot_with_slicer("Region");
        s.execute("slicer.toggle", json!({"slicer": id, "value": "East"})).unwrap();
        s.execute("slicer.toggle", json!({"slicer": id, "value": "West", "multi": true})).unwrap();
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(slicer(&s, id).selected, Some(vec!["East".into()]));
        assert_eq!(grand_total(&s), 415.0);
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(slicer(&s, id).selected, None);
        assert_eq!(grand_total(&s), 835.0);
    }

    #[test]
    fn refresh_keeps_the_slicer_and_drops_items_the_source_no_longer_has() {
        let (mut s, id) = product_pivot_with_slicer("Region");
        s.execute("slicer.toggle", json!({"slicer": id, "value": "West"})).unwrap();
        s.execute("slicer.toggle", json!({"slicer": id, "value": "East", "multi": true})).unwrap();
        // Every West record becomes South.
        // The West records are rows 3, 6, 9 and 12.
        for row in [3u32, 6, 9, 12] {
            set_source(&mut s, &format!("A{row}"), "South");
        }
        let pid = pivot_of(&s).id;
        s.execute("pivot.refresh", json!({"pivot": pid})).unwrap();
        assert_eq!(slicer(&s, id).selected, Some(vec!["East".into()]), "West is gone and drops out of the selection");
        assert_eq!(region_filter(&s).and_then(|f| f.selected), Some(vec!["East".into()]));
        assert_eq!(grand_total(&s), 415.0);
    }

    #[test]
    fn a_selection_whose_items_all_vanish_selects_nothing() {
        let (mut s, id) = product_pivot_with_slicer("Region");
        s.execute("slicer.toggle", json!({"slicer": id, "value": "North"})).unwrap();
        // The North records are rows 5, 8 and 11.
        for row in [5u32, 8, 11] {
            set_source(&mut s, &format!("A{row}"), "Elsewhere");
        }
        let pid = pivot_of(&s).id;
        s.execute("pivot.refresh", json!({"pivot": pid})).unwrap();
        assert_eq!(slicer(&s, id).selected, Some(vec![]), "nothing of the selection is left, so nothing is selected");
        assert_eq!(text(&s, "A3"), "Row Labels", "the header stays");
        assert_eq!(text(&s, "B4"), "", "no record is selected, so the total is empty");
    }

    #[test]
    fn deleting_the_slicer_clears_its_filter_and_deleting_the_pivot_deletes_it() {
        let (mut s, id) = product_pivot_with_slicer("Region");
        s.execute("slicer.toggle", json!({"slicer": id, "value": "East"})).unwrap();
        s.execute("slicer.delete", json!({"slicer": id})).unwrap();
        assert!(pivot_of(&s).filters.is_empty(), "the filter the slicer made goes with it");
        assert_eq!(grand_total(&s), 835.0);

        let (mut s, _) = product_pivot_with_slicer("Region");
        s.execute("pivot.delete", json!({})).unwrap();
        assert!(s.doc().unwrap().wb.active().unwrap().slicers.is_empty());
    }

    #[test]
    fn renaming_the_sheet_keeps_the_slicer_working() {
        let (mut s, id) = product_pivot_with_slicer("Region");
        s.execute("sheet.rename", json!({"sheet": 0, "name": "Renamed"})).unwrap();
        s.execute("slicer.toggle", json!({"slicer": id, "value": "North"})).unwrap();
        assert_eq!(grand_total(&s), 135.0);
    }

    #[test]
    fn renaming_the_pivot_keeps_its_slicer_working() {
        let (mut s, id) = product_pivot_with_slicer("Region");
        let si = s.doc().unwrap().wb.active_sheet();
        let wb = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().wb);
        let sheet = std::sync::Arc::make_mut(&mut wb.sheets[si]);
        sheet.pivots.last_mut().unwrap().name = "Renamed".into();
        s.execute("slicer.toggle", json!({"slicer": id, "value": "North"})).unwrap();
        assert_eq!(grand_total(&s), 135.0, "the slicer is linked by the PivotTable's id, not its name");
        assert_eq!(pivot_of(&s).name, "Renamed");
    }

    #[test]
    fn a_field_on_the_values_area_is_filtered_by_its_slicer() {
        let mut s = sales();
        s.execute("insert.pivotTable", json!({"rows": ["Region"], "values": ["Sales"]})).unwrap();
        let pid = pivot_of(&s).id;
        let id = s.execute("insert.slicer", json!({"pivot": pid, "column": "Sales"})).unwrap()["slicer"].as_u64().unwrap() as u32;
        // Sales 100 is one record, the East Apples row: only East is left.
        s.execute("slicer.toggle", json!({"slicer": id, "value": "100"})).unwrap();
        assert!(row_of(&s, "East").is_some(), "East is still listed");
        assert_eq!(row_of(&s, "West"), None, "West has no record with Sales 100");
        assert_eq!(grand_total(&s), 100.0);
    }

    #[test]
    fn insert_slicer_without_a_pivot_or_table_uses_the_pivot_at_the_active_cell() {
        let mut s = sales();
        s.execute("insert.pivotTable", json!({"rows": ["Product"], "values": ["Sales"]})).unwrap();
        let pid = pivot_of(&s).id;
        s.execute("selection.set", json!({"range": "A4"})).unwrap();
        let r = s.execute("insert.slicer", json!({"column": "Region"})).unwrap();
        assert_eq!(slicer(&s, r["slicer"].as_u64().unwrap() as u32).pivot, Some(pid));
        // Outside the report and no table: no slicer.
        s.execute("selection.set", json!({"range": "Z20"})).unwrap();
        assert!(s.execute("insert.slicer", json!({"column": "Region"})).is_err());
    }

    #[test]
    fn a_pivot_slicer_on_a_field_the_pivot_does_not_have_is_refused() {
        let mut s = sales();
        s.execute("insert.pivotTable", json!({"rows": ["Product"], "values": ["Sales"]})).unwrap();
        let pid = pivot_of(&s).id;
        assert!(s.execute("insert.slicer", json!({"pivot": pid, "column": "Nope"})).is_err());
        assert!(s.execute("insert.slicer", json!({"pivot": "NoSuchPivot", "column": "Region"})).is_err());
    }

    /// Day serials and Sales, with the Day field on the rows of a PivotTable.
    fn days_pivot() -> Session {
        let mut s = Session::new();
        s.new_workbook();
        let rows = json!([["Day", "Sales"], [45292, 10], [45323, 20], [45352, 30], [45383, 40]]);
        s.execute("range.setValues", json!({"range": "A1", "values": rows})).unwrap();
        s.execute("selection.set", json!({"range": "A1"})).unwrap();
        s.execute("insert.pivotTable", json!({"rows": ["Day"], "values": ["Sales"]})).unwrap();
        s
    }

    #[test]
    fn a_slicer_cannot_be_made_on_a_field_grouped_by_dates_on_an_axis() {
        let mut s = days_pivot();
        let pid = pivot_of(&s).id;
        s.execute("pivot.group", json!({"pivot": pid, "field": "Day", "by": "months"})).unwrap();
        let err = s.execute("insert.slicer", json!({"pivot": pid, "column": "Day"})).unwrap_err().to_string();
        assert!(err.contains("grouped by dates"), "{err}");
        assert!(s.doc().unwrap().wb.active().unwrap().slicers.is_empty());
    }

    #[test]
    fn grouping_a_field_with_a_slicer_is_refused_and_changes_nothing() {
        let mut s = days_pivot();
        let pid = pivot_of(&s).id;
        s.execute("insert.slicer", json!({"pivot": pid, "column": "Day"})).unwrap();
        let err = s.execute("pivot.group", json!({"pivot": pid, "field": "Day", "by": "months"})).unwrap_err().to_string();
        assert!(err.contains("delete the slicer first"), "{err}");
        assert_eq!(pivot_of(&s).rows[0].date_group, PivotDateGroup::None);
        assert_eq!(s.doc().unwrap().wb.active().unwrap().slicers.len(), 1);
    }

    #[test]
    fn a_copied_sheet_has_its_own_pivot_table_and_its_slicer() {
        let (mut s, id) = product_pivot_with_slicer("Region");
        s.execute("slicer.toggle", json!({"slicer": id, "value": "East"})).unwrap();
        s.execute("sheet.move", json!({"sheet": 0, "to": 1, "copy": true})).unwrap();
        let copy_slicer = s.doc().unwrap().wb.sheets[1].slicers[0].id;
        assert_ne!(s.doc().unwrap().wb.sheets[0].pivots[0].id, s.doc().unwrap().wb.sheets[1].pivots[0].id);

        // The copy is the active sheet: its slicer drives the copy's PivotTable only.
        s.execute("slicer.toggle", json!({"slicer": copy_slicer, "value": "West"})).unwrap();
        assert_eq!(grand_total(&s), 285.0);
        s.execute("sheet.activate", json!({"sheet": 0})).unwrap();
        assert_eq!(grand_total(&s), 415.0, "the original keeps its East selection");
        assert_eq!(slicer(&s, id).selected, Some(vec!["East".into()]));

        // Deleting the copy's PivotTable leaves the original's slicer and its PivotTable alone.
        s.execute("sheet.activate", json!({"sheet": 1})).unwrap();
        s.execute("pivot.delete", json!({})).unwrap();
        s.execute("sheet.activate", json!({"sheet": 0})).unwrap();
        assert_eq!(slicer(&s, id).selected, Some(vec!["East".into()]));
        assert_eq!(grand_total(&s), 415.0);
    }

    #[test]
    fn deleting_the_sheet_of_a_pivot_table_deletes_its_slicer_on_another_sheet() {
        let (mut s, _) = product_pivot_with_slicer("Region");
        let pt_sheet = s.doc().unwrap().wb.active_sheet();
        s.execute("home.insertSheet", json!({})).unwrap();
        let other = s.doc().unwrap().wb.active_sheet();
        {
            // The slicer on a sheet of its own, as a file can have it.
            let wb = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().wb);
            let sl = std::sync::Arc::make_mut(&mut wb.sheets[pt_sheet]).slicers.pop().unwrap();
            std::sync::Arc::make_mut(&mut wb.sheets[other]).slicers.push(sl);
        }
        s.execute("sheet.activate", json!({"sheet": pt_sheet})).unwrap();
        s.execute("home.deleteSheet", json!({"sheet": pt_sheet})).unwrap();
        let wb = s.doc().unwrap().wb.clone();
        assert!(wb.sheets.iter().all(|sh| sh.slicers.is_empty()), "the slicer went with its PivotTable");
        assert!(wb.sheets.iter().all(|sh| sh.pivots.is_empty()));
    }

    #[test]
    fn a_slicer_change_that_would_grow_the_report_into_data_says_so_without_replace() {
        let (mut s, id) = product_pivot_with_slicer("Product");
        s.execute("slicer.toggle", json!({"slicer": id, "value": "Apples"})).unwrap();
        // The report grows to row 6 when Pears joins Apples: a value there blocks the growth.
        s.execute("range.setValues", json!({"range": "A6", "values": [["X"]]})).unwrap();
        let err = s.execute("slicer.toggle", json!({"slicer": id, "value": "Pears", "multi": true})).unwrap_err().to_string();
        assert!(err.contains("would grow into data at") && !err.contains("replace"), "{err}");
        assert_eq!(slicer(&s, id).selected, Some(vec!["Apples".into()]), "the click changed nothing");
    }

    #[test]
    fn undo_takes_back_the_insert_and_the_delete_of_a_pivot_slicer() {
        let mut s = sales();
        s.execute("insert.pivotTable", json!({"rows": ["Product"], "values": ["Sales"]})).unwrap();
        let pid = pivot_of(&s).id;
        let id = s.execute("insert.slicer", json!({"pivot": pid, "column": "Region"})).unwrap()["slicer"].as_u64().unwrap() as u32;
        s.execute("edit.undo", json!({})).unwrap();
        assert!(s.doc().unwrap().wb.active().unwrap().slicers.is_empty());
        assert!(pivot_of(&s).filters.is_empty());

        s.execute("edit.redo", json!({})).unwrap();
        s.execute("slicer.toggle", json!({"slicer": id, "value": "East"})).unwrap();
        s.execute("slicer.delete", json!({"slicer": id})).unwrap();
        assert!(pivot_of(&s).filters.is_empty());
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(slicer(&s, id).selected, Some(vec!["East".into()]));
        assert_eq!(region_filter(&s).and_then(|f| f.selected), Some(vec!["East".into()]));
        assert_eq!(grand_total(&s), 415.0);
    }

    #[test]
    fn a_number_selection_survives_a_number_format_and_a_sort() {
        let mut s = sales();
        s.execute("insert.pivotTable", json!({"rows": ["Units"], "values": ["Sales"]})).unwrap();
        let pid = pivot_of(&s).id;
        let id = s.execute("insert.slicer", json!({"pivot": pid, "column": "Units"})).unwrap()["slicer"].as_u64().unwrap() as u32;
        s.execute("slicer.toggle", json!({"slicer": id, "value": "10"})).unwrap();
        s.execute("slicer.toggle", json!({"slicer": id, "value": "5", "multi": true})).unwrap();
        assert_eq!(grand_total(&s), 225.0);

        // The source's Units show two decimals now: the same numbers, under other labels.
        let report = s.doc().unwrap().wb.active_sheet();
        let data = s.doc().unwrap().wb.sheets.len() - 1;
        s.execute("sheet.activate", json!({"sheet": data})).unwrap();
        s.execute("home.numberFormat", json!({"range": "C2:C13", "code": "0.00"})).unwrap();
        s.execute("sheet.activate", json!({"sheet": report})).unwrap();
        s.execute("pivot.sort", json!({"pivot": pid, "field": "Units", "order": "desc"})).unwrap();
        assert_eq!(slicer(&s, id).selected, Some(vec!["10".into(), "5".into()]), "the selection is kept as it was written");
        assert_eq!(grand_total(&s), 225.0, "the report shows the same records");
        let sl = slicer(&s, id);
        let mut on: Vec<String> = slicer_items(&s.doc().unwrap().wb, report, &sl).into_iter().filter(|(_, on)| *on).map(|(v, _)| v).collect();
        on.sort();
        assert_eq!(on, vec!["10.00".to_string(), "5.00".to_string()], "the tiles show the same items selected");

        // Back to the General format: the selection still holds.
        s.execute("sheet.activate", json!({"sheet": data})).unwrap();
        s.execute("home.numberFormat", json!({"range": "C2:C13", "code": "General"})).unwrap();
        s.execute("sheet.activate", json!({"sheet": report})).unwrap();
        s.execute("pivot.refresh", json!({"pivot": pid})).unwrap();
        assert_eq!(grand_total(&s), 225.0);
        assert_eq!(slicer(&s, id).selected, Some(vec!["10".into(), "5".into()]));
    }

    /// Number formats a Units selection is made under, each with the tile it shows for 5.
    const SHOWN_FORMATS: [(&str, &str); 3] = [("0.00", "5.00"), ("\"$\"0.00", "$5.00"), ("0%", "500%")];

    #[test]
    fn a_selection_under_a_currency_or_percent_format_survives_a_return_to_general() {
        for (code, shown) in SHOWN_FORMATS {
            let mut s = sales();
            s.execute("home.numberFormat", json!({"range": "C2:C13", "code": code})).unwrap();
            s.execute("insert.pivotTable", json!({"rows": ["Units"], "values": ["Sales"]})).unwrap();
            let pid = pivot_of(&s).id;
            let id = s.execute("insert.slicer", json!({"pivot": pid, "column": "Units"})).unwrap()["slicer"].as_u64().unwrap() as u32;
            s.execute("slicer.toggle", json!({"slicer": id, "value": shown})).unwrap();
            assert_eq!(grand_total(&s), 125.0, "{code}");

            // The source goes back to General: the tile of 5 reads `5`, and the selection still holds it.
            let report = s.doc().unwrap().wb.active_sheet();
            let data = s.doc().unwrap().wb.sheets.len() - 1;
            s.execute("sheet.activate", json!({"sheet": data})).unwrap();
            s.execute("home.numberFormat", json!({"range": "C2:C13", "code": "General"})).unwrap();
            s.execute("sheet.activate", json!({"sheet": report})).unwrap();
            s.execute("pivot.refresh", json!({"pivot": pid})).unwrap();
            assert_eq!(slicer(&s, id).selected, Some(vec![shown.to_string()]), "{code}");
            assert_eq!(grand_total(&s), 125.0, "{code}");
        }
    }

    #[test]
    fn a_selection_made_under_a_number_format_is_saved_as_the_report_shows_it() {
        for (code, shown) in SHOWN_FORMATS {
            let mut s = sales();
            s.execute("home.numberFormat", json!({"range": "C2:C13", "code": code})).unwrap();
            s.execute("insert.pivotTable", json!({"rows": ["Units"], "values": ["Sales"]})).unwrap();
            let pid = pivot_of(&s).id;
            let id = s.execute("insert.slicer", json!({"pivot": pid, "column": "Units"})).unwrap()["slicer"].as_u64().unwrap() as u32;
            s.execute("slicer.toggle", json!({"slicer": id, "value": shown})).unwrap();
            assert_eq!(grand_total(&s), 125.0, "{code}");

            // Saved and read back, the slicer holds the item 5 under the label the file gives it.
            let bytes = gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap();
            let (back, report) = gridcraft_xlsx::read_xlsx(&bytes).unwrap();
            assert!(report.warnings.is_empty(), "{:?}", report.warnings);
            let sl = back.sheets.iter().flat_map(|sh| sh.slicers.iter()).next().unwrap();
            assert_eq!(sl.selected, Some(vec!["5".to_string()]), "{code}");
        }
    }

    #[test]
    fn a_table_slicer_and_a_pivot_slicer_are_both_saved_and_read_back() {
        let mut s = sales();
        s.execute("insert.table", json!({"range": "A1:D13"})).unwrap();
        let table = s.doc().unwrap().wb.active().unwrap().tables[0].name.clone();
        let table_slicer = s.execute("insert.slicer", json!({"table": table, "column": "Region"})).unwrap()["slicer"].as_u64().unwrap();
        s.execute("slicer.toggle", json!({"slicer": table_slicer, "value": "East"})).unwrap();

        s.execute("selection.set", json!({"range": "A1"})).unwrap();
        s.execute("insert.pivotTable", json!({"rows": ["Product"], "values": ["Sales"]})).unwrap();
        let pid = pivot_of(&s).id;
        let pivot_slicer = s.execute("insert.slicer", json!({"pivot": pid, "column": "Product"})).unwrap()["slicer"].as_u64().unwrap();
        s.execute("slicer.toggle", json!({"slicer": pivot_slicer, "value": "Apples"})).unwrap();

        let bytes = gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap();
        let (back, report) = gridcraft_xlsx::read_xlsx(&bytes).unwrap();
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let all: Vec<&Slicer> = back.sheets.iter().flat_map(|sh| sh.slicers.iter()).collect();
        assert_eq!(all.len(), 2, "both slicers are kept");
        let on_table = all.iter().find(|sl| sl.pivot.is_none()).unwrap();
        assert_eq!((on_table.column.as_str(), on_table.selected.clone()), ("Region", Some(vec!["East".into()])));
        let on_pivot = all.iter().find(|sl| sl.pivot.is_some()).unwrap();
        assert_eq!((on_pivot.column.as_str(), on_pivot.selected.clone()), ("Product", Some(vec!["Apples".into()])));
        assert!(back.sheets.iter().any(|sh| sh.pivots.iter().any(|p| Some(p.id) == on_pivot.pivot)), "the pivot slicer finds its PivotTable");
    }
}
