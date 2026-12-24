//! The formats of whole rows and columns, and the cells that have to say how they look because of them.
//!
//! A cell that is not stored shows the format of its row, or of its column when the row has none. So an empty cell
//! that looks otherwise than its line has to be stored, and two of them need care: the ones in the default style,
//! which a sheet does not keep (see [`gridcraft_model::StyleTable::over`]), and the ones where a row and a column with
//! formats of their own cross.
//!
//! Where so many cross that they cannot all be stored, as with every row but the first, the format is given to the lines
//! that cross, and what is stored is the look of the few cells that are left out.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap};

use gridcraft_core::{CellRef, MAX_COLS, MAX_ROWS, RangeRef};
use gridcraft_model::{LineInfo, Sheet, StyleId};

use super::{Result, bad};
use crate::cmd::Ctx;

/// The most empty cells that a format of whole lines, or taking formats away, stores.
const MAX_CELLS: usize = 4_000_000;
/// How many empty cells a format of whole rows stores before it is given to the columns instead.
const MANY: usize = 200_000;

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

fn too_many() -> crate::EngineError {
    bad("format", "selection too large to format cell by cell")
}

/// The style most columns give, which is that of the sheet when it has a format as a whole: what a row without one takes
/// over when it gets a format.
fn under_rows(sheet: &Sheet) -> StyleId {
    let mut columns: HashMap<StyleId, u32> = HashMap::new();
    for style in sheet.cols.values().filter_map(|info| info.style) {
        *columns.entry(style).or_default() += 1;
    }
    let said: u32 = columns.values().sum();
    *columns.entry(StyleId::DEFAULT).or_default() += MAX_COLS.saturating_sub(said);
    columns.into_iter().max_by_key(|(style, count)| (*count, Reverse(style.0))).map(|(style, _)| style).unwrap_or_default()
}

/// What a format of whole rows or columns changes, and what a sheet has to store for it. Each has the style it shows before.
#[derive(Default)]
pub(super) struct Plan {
    /// The lines that take the format, rows as `true`.
    pub(super) lines: Vec<(bool, u32, StyleId)>,
    /// The empty cells that take it by themselves, because they do not look like their line.
    pub(super) cells: Vec<(CellRef, StyleId)>,
    /// The rows outside of the range that need a style to stay as they are when all the columns take the format.
    pub(super) rows: Vec<(u32, StyleId)>,
    /// The empty cells outside of the range that have to be stored to stay as they are.
    pub(super) still: Vec<(CellRef, StyleId)>,
}

impl Plan {
    /// The plan for `range`, whole rows, whole columns or all of the sheet. The empty cells that will not look like the
    /// others of their line are the ones where a row without a style crosses a column with one, and the ones where a
    /// column crosses a row with one, which outranks it.
    pub(super) fn of(sheet: &Sheet, range: RangeRef) -> Result<Plan> {
        let mut plan = Plan::default();
        let column = |col: u32| (false, col, sheet.cols.get(&col).and_then(|info| info.style).unwrap_or_default());
        let styled = || sheet.rows.iter().filter_map(|(row, info)| Some((*row, info.style?)));
        let empty = |at: &CellRef| sheet.cells.get(*at).is_none();
        if range.is_full_cols() {
            plan.lines.extend((range.start.col..=range.end.col).map(column));
            if range.is_full_rows() {
                plan.lines.extend(styled().map(|(row, style)| (true, row, style)));
                return Ok(plan);
            }
            for (row, style) in styled() {
                let look = |at: CellRef| (at, style);
                if within_half(range) {
                    plan.cells.extend(in_row(row, range).filter(empty).map(look));
                } else {
                    plan.lines.push((true, row, style));
                    plan.still.extend(beside(row, range).filter(empty).map(look));
                }
                plan.check()?;
            }
            return Ok(plan);
        }
        let under = under_rows(sheet);
        let own: Vec<(u32, StyleId)> = (0..MAX_COLS).map(|col| (col, column(col).2)).filter(|(_, style)| *style != under).collect();
        let inside = |row: u32| range_has(range.start.row, range.end.row, row);
        let bare = |row: &u32| sheet.rows.get(row).is_none_or(|info| info.style.is_none());
        let (here, elsewhere) =
            styled().fold((0, 0), |(here, elsewhere), (row, _)| if inside(row) { (here + 1, elsewhere) } else { (here, elsewhere + 1) });
        let to_format = range.height().saturating_sub(here);
        let to_keep = MAX_ROWS.saturating_sub(range.height()).saturating_sub(elsewhere);
        let crossed = |row: u32| own.iter().map(move |(col, style)| (CellRef::new(row, *col), *style)).filter(|(at, _)| empty(at));
        if to_format as usize * own.len() <= MANY || to_format <= to_keep {
            plan.lines
                .extend((range.start.row..=range.end.row).map(|row| (true, row, sheet.rows.get(&row).and_then(|info| info.style).unwrap_or(under))));
            if !own.is_empty() {
                for row in (range.start.row..=range.end.row).filter(bare) {
                    plan.cells.extend(crossed(row));
                    plan.check()?;
                }
            }
        } else {
            plan.lines.extend((0..MAX_COLS).map(column));
            plan.lines.extend(styled().filter(|(row, _)| inside(*row)).map(|(row, style)| (true, row, style)));
            for row in (0..MAX_ROWS).filter(|row| !inside(*row)).filter(bare) {
                plan.rows.push((row, under));
                plan.still.extend(crossed(row));
                plan.check()?;
            }
        }
        Ok(plan)
    }

    fn check(&self) -> Result<()> {
        if self.cells.len() + self.still.len() > MAX_CELLS { Err(too_many()) } else { Ok(()) }
    }
}

/// Whether the columns of `range` are at most half of the sheet's.
fn within_half(range: RangeRef) -> bool {
    range.width() <= MAX_COLS / 2
}

/// The cells of `row` in the columns of `range`.
fn in_row(row: u32, range: RangeRef) -> impl Iterator<Item = CellRef> {
    (range.start.col..=range.end.col).map(move |col| CellRef::new(row, col))
}

/// The cells of `row` in the columns outside of `range`.
fn beside(row: u32, range: RangeRef) -> impl Iterator<Item = CellRef> {
    (0..range.start.col).chain(range.end.col + 1..MAX_COLS).map(move |col| CellRef::new(row, col))
}

/// Takes the formats of rows and columns away from the cells of `range`, less those in the rows `skip`: whole columns and
/// rows lose their own, and what others with a format cross gets the default style, a row as a whole and the rest by cells.
pub(crate) fn clear_line_formats(cx: &mut Ctx<'_>, sheet: usize, range: RangeRef, skip: &BTreeSet<u32>) -> Result<()> {
    let sh = cx.sheet_mut(sheet)?;
    if sh.protection.as_ref().is_some_and(|protection| !protection.format_cells) {
        return Ok(());
    }
    if range.is_full_cols() {
        sh.cols.range_mut(range.start.col..=range.end.col).for_each(|(_, info)| info.style = None);
        sh.cols.retain(|_, info| *info != LineInfo::default());
    }
    let columns: Vec<u32> = sh.cols.range(range.start.col..=range.end.col).filter(|(_, info)| has_format(info)).map(|(col, _)| *col).collect();
    let styled = || sh.rows.range(range.start.row..=range.end.row).filter(|(row, info)| has_format(info) && !skip.contains(row));
    let styled: Vec<(u32, StyleId)> = styled().filter_map(|(row, info)| Some((*row, info.style?))).collect();
    let (mut rows, mut cells, mut still) = (Vec::new(), Vec::new(), Vec::new());
    if range.is_full_rows() {
        for (row, _) in styled {
            sh.rows.entry(row).or_default().style = None;
        }
        sh.rows.retain(|_, info| *info != LineInfo::default());
        if !columns.is_empty() {
            rows.extend((range.start.row..=range.end.row).filter(|row| !skip.contains(row)));
        }
    } else if range.is_full_cols() {
        for (row, style) in styled {
            if within_half(range) {
                cells.extend(in_row(row, range));
            } else {
                rows.push(row);
                still.extend(beside(row, range).filter(|at| sh.cells.get(*at).is_none()).map(|at| (at, style)));
            }
            if cells.len() + still.len() > MAX_CELLS {
                return Err(too_many());
            }
        }
    } else {
        if styled.len() * range.width() as usize + columns.len() * range.height() as usize > MAX_CELLS {
            return Err(too_many());
        }
        cells.extend(styled.iter().flat_map(|(row, _)| in_row(*row, range)));
        cells.extend(columns.iter().flat_map(|col| (range.start.row..=range.end.row).map(|row| CellRef::new(row, *col))));
    }
    cells.retain(|at| !skip.contains(&at.row) && sh.style_id(*at) != StyleId::DEFAULT);
    if rows.is_empty() && cells.is_empty() {
        return Ok(());
    }
    let plain = cx.wb.styles.plain();
    let sh = cx.sheet_mut(sheet)?;
    for row in rows {
        sh.rows.entry(row).or_default().style = Some(plain);
    }
    for (at, style) in still.into_iter().chain(cells.into_iter().map(|at| (at, plain))) {
        if sh.style_id(at) != style {
            sh.set_style(at, style);
        }
    }
    Ok(())
}

fn range_has(first: u32, last: u32, line: u32) -> bool {
    (first..=last).contains(&line)
}
