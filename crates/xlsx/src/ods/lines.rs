//! What an OpenDocument sheet says of its whole rows and columns: how large they are, and the style their empty cells
//! take.
//!
//! LibreOffice describes every row and column up to the last one, most of them at the size any sheet has. It gives a
//! column a default cell style too, which an empty cell without a style of its own takes. The model keeps one size for
//! the sheet, the lines that differ from it, and a style for a line that has one from end to end.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use gridcraft_core::{CellRef, MAX_COLS, MAX_ROWS};
use gridcraft_model::{Cell, LineInfo, Sheet, StyleId, StyleTable};

use super::cell::{Budget, Counts};
use super::{MAX_BLANK_STYLED, MAX_LINES};

/// The width of a column and the height of a row a file says nothing about, in pixels: LibreOffice's 1280 and 256 twips.
pub(super) const COL_WIDTH: f32 = 1280.0 / 15.0;
pub(super) const ROW_HEIGHT: f32 = 256.0 / 15.0;
/// Rows a file describes from which on it describes all of its sheet, and not only the rows in use.
const WHOLE_SHEET: u32 = 32_000;
/// Runs of empty cells one sheet remembers until its columns are known.
const MAX_RUNS: usize = 1_000_000;

/// Whether two sizes in pixels are the same one: a file states a size with three or four decimals of an inch.
pub(super) fn same(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.06
}

/// The sizes of the rows, or of the columns, of a sheet.
pub(super) struct Sizes {
    /// The size of a line the file says nothing about.
    usual: f32,
    /// How many lines the sheet has.
    all: u32,
    /// Whether a line of another size counts as sized by hand, as every column with a width does.
    by_hand: bool,
    /// The lines of the usual size, which are not stored.
    plain: Vec<Range<u32>>,
    /// The last run of lines of one other size with nothing else to say: the size of the sheet when it reaches the end.
    last: Option<(Range<u32>, LineInfo)>,
}

impl Sizes {
    pub(super) fn rows() -> Sizes {
        Sizes { usual: ROW_HEIGHT, all: MAX_ROWS, by_hand: false, plain: Vec::new(), last: None }
    }

    pub(super) fn cols() -> Sizes {
        Sizes { usual: COL_WIDTH, all: MAX_COLS, by_hand: true, plain: Vec::new(), last: None }
    }

    /// What the file says of the lines of `range`, which follow the ones before.
    pub(super) fn add(
        &mut self,
        lines: &mut BTreeMap<u32, LineInfo>,
        range: Range<u32>,
        mut info: LineInfo,
        budget: &mut Budget,
        counts: &mut Counts,
    ) {
        if range.is_empty() {
            return;
        }
        if info.size.is_none_or(|size| same(size, self.usual)) && (self.by_hand || !info.custom) {
            (info.size, info.custom) = (None, false);
            match self.plain.last_mut() {
                Some(run) if run.end == range.start => run.end = range.end,
                _ => self.plain.push(range.clone()),
            }
        }
        if let Some((run, held)) = &mut self.last
            && *held == info
            && run.end == range.start
        {
            run.end = range.end;
            return;
        }
        if let Some((run, held)) = self.last.take() {
            store(lines, run, &held, budget, counts);
        }
        let hidden = info.hidden && !self.by_hand;
        if (info.size.is_some() || hidden) && (LineInfo { size: info.size, custom: info.custom, hidden, ..LineInfo::default() }) == info {
            self.last = Some((range, info));
        } else if info != LineInfo::default() {
            store(lines, range, &info, budget, counts);
        }
    }

    /// The size of the lines the sheet does not store, once the whole sheet is read, and whether they are hidden. The last
    /// run of lines gives it when it reaches the end of the sheet and is most of it.
    pub(super) fn finish(self, lines: &mut BTreeMap<u32, LineInfo>, budget: &mut Budget, counts: &mut Counts) -> (f32, bool) {
        let Some((run, info)) = self.last else { return (self.usual, false) };
        if info.hidden {
            if run.end < self.all || run.len() <= run.start as usize {
                store(lines, run, &info, budget, counts);
                return (self.usual, false);
            }
            // The lines shown above have a size, or they would be hidden too.
            let own = LineInfo { size: Some(self.usual), ..LineInfo::default() };
            for n in self.plain.into_iter().flatten().take_while(|n| *n < run.start) {
                match lines.get_mut(&n) {
                    Some(line) => line.size = own.size,
                    None => store(lines, n..n + 1, &own, budget, counts),
                }
            }
            return (self.usual, true);
        }
        let plain: usize = self.plain.iter().map(ExactSizeIterator::len).sum();
        let Some(size) = info.size.filter(|_| run.end >= self.all && run.len() > plain) else {
            store(lines, run, &info, budget, counts);
            return (self.usual, false);
        };
        // What was left out because it had the usual size has a size of its own now.
        let own = LineInfo { size: Some(self.usual), custom: self.by_hand, ..LineInfo::default() };
        for n in self.plain.into_iter().flatten() {
            match lines.get_mut(&n) {
                Some(line) => (line.size, line.custom) = (own.size, own.custom),
                None => store(lines, n..n + 1, &own, budget, counts),
            }
        }
        lines.retain(|_, line| {
            if line.custom == info.custom && line.size.is_some_and(|own| same(own, size)) {
                (line.size, line.custom) = (None, false);
            }
            *line != LineInfo::default()
        });
        (size, false)
    }
}

/// Stores `info` for each line of `range`, within the read's line limit. Past the limit the lines are left out, and the
/// report says so.
fn store(lines: &mut BTreeMap<u32, LineInfo>, range: Range<u32>, info: &LineInfo, budget: &mut Budget, counts: &mut Counts) {
    for n in range {
        if budget.lines >= MAX_LINES {
            counts.lines_left_out = true;
            return;
        }
        budget.lines += 1;
        lines.insert(n, *info);
    }
}

/// Runs of empty cells, each a range of rows and one of columns. The runs of rows that follow each other over the same
/// columns are one.
#[derive(Default)]
struct Runs {
    list: Vec<(Range<u32>, Range<u32>)>,
    last: HashMap<(u32, u32), usize>,
}

impl Runs {
    fn add(&mut self, rows: Range<u32>, cols: Range<u32>, budget: &mut Budget) {
        let key = (cols.start, cols.end);
        if let Some((seen, _)) = self.last.get(&key).and_then(|&i| self.list.get_mut(i))
            && seen.end == rows.start
        {
            seen.end = rows.end;
        } else if self.list.len() < MAX_RUNS {
            self.last.insert(key, self.list.len());
            self.list.push((rows, cols));
        } else {
            budget.blank_dropped += rows.len() as u64 * cols.len() as u64;
        }
    }
}

/// The styles the empty cells of a sheet take from their columns. LibreOffice gives a column the style most of its cells
/// in use have, so the style of a table is often the one of its columns, and the rows below the table say that they are
/// plain. A column keeps the style here only when it has it down to the end of the sheet; elsewhere the cells keep it.
#[derive(Default)]
pub(super) struct Columns {
    /// The columns with a default cell style other than the file's own, neighbours of one style as one run.
    styled: Vec<(Range<u32>, StyleId)>,
    /// By column, in how many more rows its empty cells take its style than those of the column before it.
    given: BTreeMap<u32, i64>,
    /// The empty cells that take the style of their column, where it has one.
    inherited: Runs,
    /// The empty cells that are plain in a column that may have a style.
    cleared: Runs,
}

impl Columns {
    /// The columns of `cols` have the default cell style `style`.
    pub(super) fn add(&mut self, cols: Range<u32>, style: StyleId) {
        if style == StyleId::DEFAULT || cols.is_empty() {
            return;
        }
        match self.styled.last_mut() {
            Some((run, held)) if *held == style && run.end == cols.start => run.end = cols.end,
            _ => self.styled.push((cols, style)),
        }
    }

    /// The empty cells of `rows` and `cols`, which state no style, or state the file's own when `plain`. A file may have as
    /// many of these runs as rows and as many styles as columns, so a run is one entry however many styles it goes over.
    pub(super) fn empty(&mut self, rows: &Range<u32>, cols: &Range<u32>, plain: bool, budget: &mut Budget) {
        if self.styled.is_empty() {
            return;
        }
        if plain {
            self.cleared.add(rows.clone(), cols.clone(), budget);
        } else {
            *self.given.entry(cols.start).or_default() += rows.len() as i64;
            *self.given.entry(cols.end).or_default() -= rows.len() as i64;
            self.inherited.add(rows.clone(), cols.clone(), budget);
        }
    }

    /// Puts the style of their column in the empty cells of `rows` and `cols` that have one.
    pub(super) fn place(&self, sheet: &mut Sheet, rows: &Range<u32>, cols: &Range<u32>, budget: &mut Budget) {
        fill_parts(sheet, rows, cols, &self.styled, budget);
    }

    /// Gives the columns of `sheet` and its empty cells their styles, once its rows are read: the file describes the
    /// first `described` of them.
    pub(super) fn finish(self, sheet: &mut Sheet, described: u32, styles: &mut StyleTable, budget: &mut Budget, counts: &mut Counts) {
        if self.styled.is_empty() {
            return;
        }
        let most = i64::from(if described >= WHOLE_SHEET { described / 2 } else { MAX_ROWS });
        // The runs of columns that keep their style, and the ones between them.
        let mut kept: Vec<Range<u32>> = Vec::new();
        let mut rows = 0;
        let mut open = None;
        for (&col, change) in &self.given {
            rows += change;
            match open {
                None if rows > most => open = Some(col),
                Some(start) if rows <= most => {
                    kept.push(start..col);
                    open = None;
                }
                _ => {}
            }
        }
        // The columns that keep their style, whose plain cells are to be stored, and the ones that leave it to their cells.
        let (mut plain, mut own) = (Vec::new(), Vec::new());
        for (cols, style) in &self.styled {
            for part in within(cols, &kept) {
                for col in part.clone() {
                    let Some(line) = sheet.cols.get_mut(&col) else {
                        store(&mut sheet.cols, col..col + 1, &LineInfo { style: Some(*style), ..LineInfo::default() }, budget, counts);
                        continue;
                    };
                    line.style = Some(*style);
                }
                plain.push((part, styles.plain()));
            }
            own.extend(without(cols, &kept).into_iter().map(|part| (part, *style)));
        }
        for (runs, parts) in [(&self.inherited.list, &own), (&self.cleared.list, &plain)] {
            for (rows, cols) in runs {
                fill_parts(sheet, rows, cols, parts, budget);
            }
        }
    }
}

/// Puts an empty cell in each place of `rows` and `cols` in one of `parts`, columns in order with the style they give. Past
/// the read's limit of empty cells nothing is placed, and the parts are not looked at one by one.
fn fill_parts(sheet: &mut Sheet, rows: &Range<u32>, cols: &Range<u32>, parts: &[(Range<u32>, StyleId)], budget: &mut Budget) {
    let from = parts.partition_point(|(part, _)| part.end <= cols.start);
    for (part, style) in parts[from..].iter().take_while(|(part, _)| part.start < cols.end) {
        let part = part.start.max(cols.start)..part.end.min(cols.end);
        if budget.blank_styled >= MAX_BLANK_STYLED {
            budget.blank_dropped += rows.len() as u64 * u64::from(cols.end - part.start);
            return;
        }
        fill(sheet, rows, &part, *style, budget);
    }
}

/// The parts of `cols` in the runs of `kept`, which are in order.
fn within(cols: &Range<u32>, kept: &[Range<u32>]) -> Vec<Range<u32>> {
    let from = kept.partition_point(|run| run.end <= cols.start);
    kept[from..].iter().take_while(|run| run.start < cols.end).map(|run| run.start.max(cols.start)..run.end.min(cols.end)).collect()
}

/// The parts of `cols` outside the runs of `kept`, which are in order.
fn without(cols: &Range<u32>, kept: &[Range<u32>]) -> Vec<Range<u32>> {
    let mut out = Vec::new();
    let mut next = cols.start;
    for run in within(cols, kept) {
        out.push(next..run.start);
        next = run.end;
    }
    out.push(next..cols.end);
    out.retain(|part| !part.is_empty());
    out
}

/// Puts an empty cell of `style` in each place of `rows` and `cols` that has no cell, within the read's limit of them.
pub(super) fn fill(sheet: &mut Sheet, rows: &Range<u32>, cols: &Range<u32>, style: StyleId, budget: &mut Budget) {
    for row in rows.clone() {
        let room = MAX_BLANK_STYLED.saturating_sub(budget.blank_styled).min(cols.len() as u64) as u32;
        budget.blank_styled += u64::from(room);
        budget.blank_dropped += cols.len() as u64 - u64::from(room);
        for col in cols.start..cols.start + room {
            let at = CellRef::new(row, col);
            if sheet.cells.get(at).is_none() {
                sheet.cells.set(at, Cell { style, ..Cell::default() });
            }
        }
        if room == 0 {
            budget.blank_dropped += u64::from(rows.end - row - 1) * cols.len() as u64;
            return;
        }
    }
}
