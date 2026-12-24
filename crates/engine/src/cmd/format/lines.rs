//! The formats of whole rows and columns, and the cells that have to say how they look because of them.
//!
//! A cell that is not stored shows the format of its row, or of its column when the row has none. So an empty cell
//! that looks otherwise than its line has to be stored, and two of them need care: the ones in the default style,
//! which a sheet does not keep (see [`gridcraft_model::StyleTable::over`]), and the ones where a row and a column with
//! formats of their own cross.

use std::collections::BTreeSet;

use gridcraft_core::{CellRef, MAX_COLS, RangeRef};
use gridcraft_model::{LineInfo, Sheet, StyleId};

use super::{Result, bad};
use crate::cmd::Ctx;

/// The most empty cells that clearing the formats of a range stores.
const MAX_CELLS: usize = 4_000_000;
/// The most empty cells that a format of whole rows or columns stores where they cross others, from the top.
const MAX_CROSSINGS: usize = 200_000;

impl Ctx<'_> {
    /// The id under which the cell at `at` keeps `style`, empty or not.
    pub(crate) fn own_style(&mut self, sheet: usize, at: CellRef, style: StyleId) -> StyleId {
        let inherited = self.wb.sheet(sheet).map(|sh| sh.inherited_style_id(at)).unwrap_or_default();
        self.wb.styles.over(style, inherited)
    }
}

fn has_format(info: &LineInfo) -> bool {
    info.style.is_some_and(|style| style != StyleId::DEFAULT)
}

/// The style a row without one takes over when it gets a format: the one of the columns at the end of the sheet, which
/// is that of every column when the sheet has a format as a whole.
pub(super) fn under_rows(sheet: &Sheet) -> StyleId {
    sheet.cols.get(&(MAX_COLS - 1)).and_then(|info| info.style).unwrap_or_default()
}

/// The empty cells of `range`, whole rows or whole columns, that will not look like the others of their line when it
/// gets a format: where a row without one crosses a column with one of its own, and where a column crosses a row with
/// one, which outranks it.
pub(super) fn crossings(sheet: &Sheet, range: RangeRef) -> Vec<CellRef> {
    let mut found = Vec::new();
    let mut add = |at: CellRef| {
        if found.len() < MAX_CROSSINGS && sheet.cells.get(at).is_none() {
            found.push(at);
        }
    };
    if range.is_full_rows() {
        let under = under_rows(sheet);
        let own = |col: &u32| sheet.cols.get(col).and_then(|info| info.style).unwrap_or_default() != under;
        let columns: Vec<u32> = (0..MAX_COLS).filter(own).collect();
        if !columns.is_empty() {
            let rows = (range.start.row..=range.end.row).filter(|row| sheet.rows.get(row).is_none_or(|info| info.style.is_none()));
            for row in rows.take(MAX_CROSSINGS) {
                columns.iter().for_each(|col| add(CellRef::new(row, *col)));
            }
        }
    } else {
        for (row, _) in sheet.rows.iter().filter(|(_, info)| info.style.is_some()) {
            (range.start.col..=range.end.col).for_each(|col| add(CellRef::new(*row, col)));
        }
    }
    found
}

/// Takes the formats of rows and columns away from the cells of `range`, less those in the rows `skip`: whole rows and
/// whole columns lose their own, and the cells where others with a format cross the range get the default style.
pub(crate) fn clear_line_formats(cx: &mut Ctx<'_>, sheet: usize, range: RangeRef, skip: &BTreeSet<u32>) -> Result<()> {
    let sh = cx.sheet_mut(sheet)?;
    if sh.protection.as_ref().is_some_and(|protection| !protection.format_cells) {
        return Ok(());
    }
    if range.is_full_rows() {
        sh.rows
            .iter_mut()
            .filter(|(row, _)| range_has(range.start.row, range.end.row, **row) && !skip.contains(row))
            .for_each(|(_, info)| info.style = None);
        sh.rows.retain(|_, info| *info != LineInfo::default());
    }
    if range.is_full_cols() {
        sh.cols.iter_mut().filter(|(col, _)| range_has(range.start.col, range.end.col, **col)).for_each(|(_, info)| info.style = None);
        sh.cols.retain(|_, info| *info != LineInfo::default());
    }
    let sh = &*sh;
    let rows: Vec<u32> = sh.rows.range(range.start.row..=range.end.row).filter(|(_, info)| has_format(info)).map(|(row, _)| *row).collect();
    let cols: Vec<u32> = sh.cols.range(range.start.col..=range.end.col).filter(|(_, info)| has_format(info)).map(|(col, _)| *col).collect();
    let cells = rows.len() * range.width() as usize + cols.len() * range.height() as usize;
    if cells > MAX_CELLS {
        return Err(bad("format", "selection too large to format cell by cell"));
    }
    let in_rows = rows.iter().flat_map(|row| (range.start.col..=range.end.col).map(|col| CellRef::new(*row, col)));
    let in_cols = cols.iter().flat_map(|col| (range.start.row..=range.end.row).map(|row| CellRef::new(row, *col)));
    let shown = |at: &CellRef| !skip.contains(&at.row) && sh.style_id(*at) != StyleId::DEFAULT;
    let cells: Vec<CellRef> = in_rows.chain(in_cols).filter(shown).collect();
    if !cells.is_empty() {
        let plain = cx.wb.styles.plain();
        let sh = cx.sheet_mut(sheet)?;
        cells.into_iter().for_each(|at| sh.set_style(at, plain));
    }
    Ok(())
}

fn range_has(first: u32, last: u32, line: u32) -> bool {
    (first..=last).contains(&line)
}
