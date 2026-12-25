//! What the styles of tables and of PivotTables draw. A style says something of some parts of a
//! table (its header row, its stripes, its last column…), and a cell takes what the parts it stands
//! in say: where two of them speak of the same thing, the later one of [`Part`] is heard. Where two
//! cells have different lines between them, the heavier one is drawn, and of two as heavy the darker.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::sync::Arc;

use gridcraft_core::{CellRef, RangeRef};
use gridcraft_model::preserved::TablePartFormat;
use gridcraft_model::{
    BorderLine, Borders, Color, Fill, Font, PatternType, PivotLine, PivotLineKind, PivotShape, PivotStyleOptions, PivotTable, Sheet, Style, Table,
    Theme, Underline, Workbook,
};

mod reports;
mod styles;

pub use styles::gallery;

/// The parts of a table and of a PivotTable that a style can dress, from the one all others go
/// over to the one that goes over all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    WholeTable,
    FilterLabels,
    FilterValues,
    FirstColumnStripe,
    SecondColumnStripe,
    FirstRowStripe,
    SecondRowStripe,
    LastColumn,
    FirstColumn,
    HeaderRow,
    TotalRow,
    FirstHeaderCell,
    LastHeaderCell,
    FirstTotalCell,
    LastTotalCell,
    FirstSubtotalColumn,
    SecondSubtotalColumn,
    ThirdSubtotalColumn,
    BlankRow,
    FirstSubtotalRow,
    SecondSubtotalRow,
    ThirdSubtotalRow,
    FirstColumnSubheading,
    SecondColumnSubheading,
    ThirdColumnSubheading,
    FirstRowSubheading,
    SecondRowSubheading,
    ThirdRowSubheading,
    GrandTotalColumn,
    GrandTotalRow,
}

/// How many parts there are.
const PARTS: usize = Part::GrandTotalRow as usize + 1;

impl Part {
    /// The parts the name in a file stands for. What a table calls its last column and its total
    /// row are the grand totals of a PivotTable.
    fn named(kind: &str) -> &'static [Part] {
        match kind {
            "wholeTable" => &[Part::WholeTable],
            "pageFieldLabels" => &[Part::FilterLabels],
            "pageFieldValues" => &[Part::FilterValues],
            "firstColumnStripe" => &[Part::FirstColumnStripe],
            "secondColumnStripe" => &[Part::SecondColumnStripe],
            "firstRowStripe" => &[Part::FirstRowStripe],
            "secondRowStripe" => &[Part::SecondRowStripe],
            "lastColumn" => &[Part::LastColumn, Part::GrandTotalColumn],
            "firstColumn" => &[Part::FirstColumn],
            "headerRow" => &[Part::HeaderRow],
            "totalRow" => &[Part::TotalRow, Part::GrandTotalRow],
            "firstHeaderCell" => &[Part::FirstHeaderCell],
            "lastHeaderCell" => &[Part::LastHeaderCell],
            "firstTotalCell" => &[Part::FirstTotalCell],
            "lastTotalCell" => &[Part::LastTotalCell],
            "firstSubtotalColumn" => &[Part::FirstSubtotalColumn],
            "secondSubtotalColumn" => &[Part::SecondSubtotalColumn],
            "thirdSubtotalColumn" => &[Part::ThirdSubtotalColumn],
            "blankRow" => &[Part::BlankRow],
            "firstSubtotalRow" => &[Part::FirstSubtotalRow],
            "secondSubtotalRow" => &[Part::SecondSubtotalRow],
            "thirdSubtotalRow" => &[Part::ThirdSubtotalRow],
            "firstColumnSubheading" => &[Part::FirstColumnSubheading],
            "secondColumnSubheading" => &[Part::SecondColumnSubheading],
            "thirdColumnSubheading" => &[Part::ThirdColumnSubheading],
            "firstRowSubheading" => &[Part::FirstRowSubheading],
            "secondRowSubheading" => &[Part::SecondRowSubheading],
            "thirdRowSubheading" => &[Part::ThirdRowSubheading],
            _ => &[],
        }
    }
}

/// What a style says of a part. What it leaves out is as the parts before it have it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PartLook {
    pub fill: Option<Fill>,
    pub font: Option<Color>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub strike: Option<bool>,
    pub underline: Option<Underline>,
    /// The lines around the part.
    pub top: BorderLine,
    pub bottom: BorderLine,
    pub left: BorderLine,
    pub right: BorderLine,
    /// The lines between its rows and between its columns.
    pub inner_h: BorderLine,
    pub inner_v: BorderLine,
    /// How many rows or columns a stripe takes; 0 is one, as in a file that says nothing.
    pub size: u32,
}

impl PartLook {
    /// The look a format of a file's own style gives.
    fn of(format: &TablePartFormat, size: u32) -> PartLook {
        let TablePartFormat { style, horizontal, vertical } = format;
        let (font, stated) = (&style.font, &style.dxf_stated);
        let said = |on: bool, off: bool| if on { Some(true) } else { off.then_some(false) };
        PartLook {
            fill: (style.fill.pattern != PatternType::None).then(|| style.fill.clone()),
            font: (font.color != Color::Auto).then_some(font.color),
            bold: said(font.bold, stated.bold),
            italic: said(font.italic, stated.italic),
            strike: said(font.strike, stated.strike),
            underline: (font.underline != Underline::None || stated.underline).then_some(font.underline),
            top: style.borders.top,
            bottom: style.borders.bottom,
            left: style.borders.left,
            right: style.borders.right,
            inner_h: *horizontal,
            inner_v: *vertical,
            size,
        }
    }

    /// The line of the part at a side of one of its cells: around it where the part ends there.
    fn line(&self, side: Side, ends: bool) -> BorderLine {
        match (side, ends) {
            (Side::Top, true) => self.top,
            (Side::Bottom, true) => self.bottom,
            (Side::Left, true) => self.left,
            (Side::Right, true) => self.right,
            (Side::Top | Side::Bottom, false) => self.inner_h,
            (Side::Left | Side::Right, false) => self.inner_v,
        }
    }
}

/// A style of tables or of PivotTables: what it says of each part it speaks of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StyleLook {
    parts: Vec<Option<PartLook>>,
}

impl StyleLook {
    fn new(parts: impl IntoIterator<Item = (Part, PartLook)>) -> StyleLook {
        let mut style = StyleLook { parts: vec![None; PARTS] };
        for (part, look) in parts {
            if let Some(slot) = style.parts.get_mut(part as usize) {
                *slot = Some(look);
            }
        }
        style
    }

    /// The style of tables called `name`: one of the workbook's own, or one of those every
    /// workbook has. `None` for a table without a style and for a name nobody knows.
    pub fn of_tables(wb: &Workbook, name: &str) -> Option<StyleLook> {
        Self::own(wb, name).or_else(|| styles::table(name))
    }

    /// The style of PivotTables called `name`, found in the same way.
    pub fn of_reports(wb: &Workbook, name: &str) -> Option<StyleLook> {
        Self::own(wb, name).or_else(|| reports::report(name))
    }

    /// A style that came with the workbook.
    fn own(wb: &Workbook, name: &str) -> Option<StyleLook> {
        let kept = wb.preserved_table_styles.as_deref()?;
        let style = kept.styles.iter().find(|s| s.name.eq_ignore_ascii_case(name))?;
        let looks = style.elements.iter().flat_map(|e| {
            let look = e.dxf.and_then(|i| kept.formats.get(i)).map(|f| PartLook::of(f, e.size.unwrap_or(1)));
            let look = look.unwrap_or(PartLook { size: e.size.unwrap_or(1), ..Default::default() });
            Part::named(&e.kind).iter().map(move |part| (*part, look.clone()))
        });
        Some(StyleLook::new(looks))
    }

    pub fn part(&self, part: Part) -> Option<&PartLook> {
        self.parts.get(part as usize)?.as_ref()
    }

    /// Which of two stripes line `i` of them falls into, and whether it is the first and the last of its stripe.
    fn stripe(&self, i: u32, first: Part, second: Part) -> (Part, bool, bool) {
        let size = |part| self.part(part).map_or(1, |l| l.size.max(1));
        let (a, b) = (size(first), size(second));
        let at = i % a.saturating_add(b);
        if at < a { (first, at == 0, at + 1 == a) } else { (second, at == a, at + 1 == a.saturating_add(b)) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

/// The two sides of a part that is one row or one column.
const ONE: (bool, bool) = (true, true);

const SIDES: [Side; 4] = [Side::Top, Side::Bottom, Side::Left, Side::Right];

impl Side {
    fn opposite(self) -> Side {
        match self {
            Side::Top => Side::Bottom,
            Side::Bottom => Side::Top,
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }
    fn of(self, b: &Borders) -> BorderLine {
        match self {
            Side::Top => b.top,
            Side::Bottom => b.bottom,
            Side::Left => b.left,
            Side::Right => b.right,
        }
    }
    fn set(self, b: &mut Borders, line: BorderLine) {
        match self {
            Side::Top => b.top = line,
            Side::Bottom => b.bottom = line,
            Side::Left => b.left = line,
            Side::Right => b.right = line,
        }
    }
}

/// The part of a field `level` deep, where the parts of the three outermost are `parts`: those
/// farther in take the second and the third by turns.
fn level(level: u32, [first, second, third]: [Part; 3]) -> Part {
    match level {
        0 => first,
        n if n % 2 == 1 => second,
        _ => third,
    }
}

/// How a line stands against another one between the same two cells: by its width, then by how dark it is.
fn strength(line: BorderLine, theme: &Theme) -> (u32, u32) {
    let [r, g, b] = line.color.resolve(theme).unwrap_or_default().map(u32::from);
    let width = if line.is_none() { 0 } else { line.style.width() as u32 };
    (width, 1020 - (r + 2 * g + b))
}

/// A part a cell stands in, and at which sides of the cell the part ends.
#[derive(Clone, Copy, Debug)]
struct Spot {
    part: Part,
    top: bool,
    bottom: bool,
    left: bool,
    right: bool,
}

impl Spot {
    fn new(part: Part, (top, bottom): (bool, bool), (left, right): (bool, bool)) -> Spot {
        Spot { part, top, bottom, left, right }
    }
    fn ends(&self, side: Side) -> bool {
        match side {
            Side::Top => self.top,
            Side::Bottom => self.bottom,
            Side::Left => self.left,
            Side::Right => self.right,
        }
    }
}

/// What a style gives a cell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CellLook {
    pub fill: Option<Fill>,
    pub font: Option<Color>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub strike: Option<bool>,
    pub underline: Option<Underline>,
    /// Each line between two cells is at one of them only: at the one that gives it, and at the one
    /// above or to the left where both give the same.
    pub borders: Borders,
}

/// The rows or the columns of a table, some of them hidden: the stripes count the others only,
/// and the lines around the table are at the outermost of them.
#[derive(Clone, Debug, PartialEq)]
struct Axis {
    first: u32,
    last: u32,
    /// Runs of hidden ones (first and last), each with how many are hidden before it.
    hidden: Vec<(u32, u32, u32)>,
}

impl Axis {
    fn whole(first: u32, last: u32) -> Axis {
        Axis { first, last, hidden: Vec::new() }
    }

    /// The axis from `first` to `last` where a line is hidden when `hides` says so. `odd` gives the
    /// ones that may differ from the others, in order; `others` is whether those are hidden.
    fn new(first: u32, last: u32, others: bool, odd: impl Iterator<Item = u32>, hides: impl Fn(u32) -> bool) -> Axis {
        let mut axis = Axis::whole(first, last);
        let mut next = first;
        for line in odd {
            if others && line > next {
                axis.hide(next, line - 1);
            }
            if hides(line) {
                axis.hide(line, line);
            }
            next = line.saturating_add(1);
        }
        if others && next <= last {
            axis.hide(next, last);
        }
        axis
    }

    fn hide(&mut self, from: u32, to: u32) {
        let before = self.hidden.last().map_or(0, |(start, end, before)| before + (end - start) + 1);
        match self.hidden.last_mut() {
            Some((_, end, _)) if end.saturating_add(1) == from => *end = to,
            _ => self.hidden.push((from, to, before)),
        }
    }

    /// The rows of `r` on `sh`, and its columns.
    fn rows(sh: &Sheet, r: RangeRef) -> Axis {
        let (first, last) = (r.start.row, r.end.row);
        Axis::new(first, last, sh.usual_row_height() <= 0.0, sh.rows.range(first..=last).map(|(row, _)| *row), |row| sh.row_height(row) <= 0.0)
    }
    fn cols(sh: &Sheet, r: RangeRef) -> Axis {
        let (first, last) = (r.start.col, r.end.col);
        Axis::new(first, last, sh.default_col_width <= 0.0, sh.cols.range(first..=last).map(|(col, _)| *col), |col| sh.col_width(col) <= 0.0)
    }

    /// The last run of hidden ones that begins at `line` or before it.
    fn run(&self, line: u32) -> Option<(u32, u32, u32)> {
        let n = self.hidden.partition_point(|(start, ..)| *start <= line);
        n.checked_sub(1).and_then(|i| self.hidden.get(i)).copied()
    }

    /// How many are seen before `line`.
    fn place(&self, line: u32) -> u32 {
        let hidden = self.run(line).map_or(0, |(start, end, before)| before + line.min(end.saturating_add(1)) - start);
        line.saturating_sub(self.first).saturating_sub(hidden)
    }

    /// How many are seen.
    fn seen(&self) -> u32 {
        self.place(self.last.saturating_add(1))
    }

    fn hides(&self, line: u32) -> bool {
        self.run(line).is_some_and(|(_, end, _)| line <= end)
    }

    /// The seen one after `line`, or before it.
    fn beside(&self, line: u32, after: bool) -> Option<u32> {
        let next = if after { line.checked_add(1)? } else { line.checked_sub(1)? };
        let next = match self.run(next) {
            Some((_, end, _)) if after && next <= end => end.checked_add(1)?,
            Some((start, end, _)) if !after && next <= end => start.checked_sub(1)?,
            _ => next,
        };
        (self.first..=self.last).contains(&next).then_some(next)
    }
}

/// Which parts a table has: its rows of headers and of totals that are seen, and what its style
/// options turn on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TableParts {
    header: u32,
    total: u32,
    banded_rows: bool,
    banded_cols: bool,
    first_col: bool,
    last_col: bool,
}

/// Which parts the report of a PivotTable has.
#[derive(Clone, Debug, PartialEq)]
struct ReportParts {
    /// Rows of report filters, and all the rows above the body of the report.
    filters: u32,
    above: u32,
    options: PivotStyleOptions,
    shape: Arc<PivotShape>,
    /// Which of the row fields are in tabular form: the items of the next one begin on the row of
    /// theirs.
    tabular: Vec<bool>,
}

#[derive(Clone, Debug, PartialEq)]
enum Parts {
    Table(TableParts),
    Report(ReportParts),
}

/// A table or the report of a PivotTable as its style dresses it. The grid and print make one per
/// table and paint ([`crate::cf::CfCache`] keeps them).
#[derive(Clone, Debug)]
pub struct Dress {
    style: StyleLook,
    rows: Axis,
    cols: Axis,
    parts: Parts,
}

impl Dress {
    /// The dress of `t`, with the stripes and the outer lines on the rows and columns that are
    /// seen. `None` when it has no style that is known.
    pub fn of_table(wb: &Workbook, sh: &Sheet, t: &Table) -> Option<Dress> {
        Self::table(wb, t, Axis::rows(sh, t.range), Axis::cols(sh, t.range))
    }

    /// The dress of `t` with nothing hidden: what Convert to Range leaves in the cells.
    pub fn of_whole_table(wb: &Workbook, t: &Table) -> Option<Dress> {
        let r = t.range;
        Self::table(wb, t, Axis::whole(r.start.row, r.end.row), Axis::whole(r.start.col, r.end.col))
    }

    fn table(wb: &Workbook, t: &Table, rows: Axis, cols: Axis) -> Option<Dress> {
        let style = StyleLook::of_tables(wb, &t.style)?;
        let seen = |on: bool, row: u32| u32::from(on && !rows.hides(row));
        let parts = Parts::Table(TableParts {
            header: seen(t.header_row, t.range.start.row),
            total: seen(t.totals_row, t.range.end.row),
            banded_rows: t.banded_rows,
            banded_cols: t.banded_cols,
            first_col: t.first_col,
            last_col: t.last_col,
        });
        Some(Dress { style, rows, cols, parts })
    }

    /// The dress of the report of `pt`, a PivotTable of sheet `si`.
    pub fn of_report(wb: &Workbook, si: usize, pt: &PivotTable) -> Option<Dress> {
        let (sh, r) = (wb.sheet(si)?, pt.last_range?);
        let style = StyleLook::of_reports(wb, &pt.style)?;
        let shape = pt.shape.get_or_find(|| crate::pivot::find_shape(wb, si, pt))?;
        let above = pt.anchor.row.saturating_sub(r.start.row);
        let shares = |field: u32| shape.rows.iter().any(|l| l.kind == PivotLineKind::Item && l.from <= field && field < l.to);
        let tabular = (0..shape.row_fields).map(shares).collect();
        // The filters and an empty row stand above the body.
        let parts = Parts::Report(ReportParts { filters: above.saturating_sub(1), above, options: pt.style_options, shape, tabular });
        Some(Dress { style, rows: Axis::rows(sh, r), cols: Axis::cols(sh, r), parts })
    }

    /// Says each part cell `c` stands in, the first of [`Part`] first.
    fn spots(&self, c: CellRef, say: &mut dyn FnMut(Spot)) {
        match &self.parts {
            Parts::Table(parts) => self.table_spots(parts, self.rows.place(c.row), self.cols.place(c.col), say),
            Parts::Report(parts) => {
                let (row, col) = (c.row.saturating_sub(self.rows.first), c.col.saturating_sub(self.cols.first));
                match row.checked_sub(parts.above) {
                    Some(row) => self.report_spots(parts, row, col, say),
                    None if row < parts.filters => {
                        let part = match col {
                            0 => Part::FilterLabels,
                            1 => Part::FilterValues,
                            _ => return,
                        };
                        say(Spot::new(part, (row == 0, row + 1 == parts.filters), ONE));
                    }
                    None => {}
                }
            }
        }
    }

    /// The parts of a table that the cell at (`row`, `col`) of those seen stands in.
    fn table_spots(&self, parts: &TableParts, row: u32, col: u32, say: &mut dyn FnMut(Spot)) {
        let TableParts { header, total, banded_rows, banded_cols, first_col, last_col } = *parts;
        let (height, width) = (self.rows.seen(), self.cols.seen());
        let (rows, cols) = ((row == 0, row + 1 >= height), (col == 0, col + 1 >= width));
        let (is_header, is_total) = (row < header, row + total >= height);
        say(Spot::new(Part::WholeTable, rows, cols));
        if !is_header && !is_total {
            let body = (row == header, row + total + 1 >= height);
            if banded_cols {
                let (part, first, last) = self.style.stripe(col, Part::FirstColumnStripe, Part::SecondColumnStripe);
                say(Spot::new(part, body, (first, last || cols.1)));
            }
            if banded_rows {
                let (part, first, last) = self.style.stripe(row - header, Part::FirstRowStripe, Part::SecondRowStripe);
                say(Spot::new(part, (first, last || body.1), cols));
            }
        }
        let (first, last) = (first_col && cols.0, last_col && cols.1);
        if last {
            say(Spot::new(Part::LastColumn, rows, ONE));
        }
        if first {
            say(Spot::new(Part::FirstColumn, rows, ONE));
        }
        for (here, whole, left, right) in [
            (is_header, Part::HeaderRow, Part::FirstHeaderCell, Part::LastHeaderCell),
            (is_total && !is_header, Part::TotalRow, Part::FirstTotalCell, Part::LastTotalCell),
        ] {
            if here {
                say(Spot::new(whole, ONE, cols));
                if first {
                    say(Spot::new(left, ONE, ONE));
                }
                if last {
                    say(Spot::new(right, ONE, ONE));
                }
            }
        }
    }

    /// The parts of a report that the cell at (`row`, `col`) of its body stands in.
    fn report_spots(&self, parts: &ReportParts, row: u32, col: u32, say: &mut dyn FnMut(Spot)) {
        let ReportParts { options, shape, .. } = parts;
        let (height, width) = (shape.header_rows + shape.rows.len() as u32, shape.label_cols + shape.cols.len() as u32);
        let (rows, cols) = ((row == 0, row + 1 >= height), (col == 0, col + 1 >= width));
        // The line of the report this row is, and this column; none in the headers and the labels.
        let (row_line, col_line) = (row.checked_sub(shape.header_rows), col.checked_sub(shape.label_cols));
        say(Spot::new(Part::WholeTable, rows, cols));
        if let (Some(i), Some(_), true) = (col_line, row_line, options.banded_columns) {
            let (part, first, last) = self.style.stripe(i, Part::FirstColumnStripe, Part::SecondColumnStripe);
            say(Spot::new(part, (row_line == Some(0), rows.1), (first, last || cols.1)));
        }
        if let (Some(i), true) = (row_line, options.banded_rows) {
            let (part, first, last) = self.style.stripe(i, Part::FirstRowStripe, Part::SecondRowStripe);
            say(Spot::new(part, (first, last || rows.1), cols));
        }
        let labels = (cols.0, col + 1 == shape.label_cols);
        if col_line.is_none() && options.row_headers {
            say(Spot::new(Part::FirstColumn, rows, labels));
        }
        if row_line.is_none() && options.column_headers {
            say(Spot::new(Part::HeaderRow, (rows.0, row + 1 == shape.header_rows), cols));
            // The block over the names of the row fields.
            if col_line.is_none() && options.row_headers && row + 1 < shape.header_rows {
                say(Spot::new(Part::FirstHeaderCell, (rows.0, row + 2 == shape.header_rows), labels));
            }
        }
        self.report_lines(parts, (row, row_line), (col, col_line), (rows, cols), say);
    }

    /// The parts that a cell of a report stands in for what its row and its column show.
    fn report_lines(
        &self,
        parts: &ReportParts,
        (row, row_line): (u32, Option<u32>),
        (col, col_line): (u32, Option<u32>),
        (rows, cols): ((bool, bool), (bool, bool)),
        say: &mut dyn FnMut(Spot),
    ) {
        let ReportParts { options, shape, .. } = parts;
        let row_is = row_line.and_then(|i| shape.rows.get(i as usize));
        let col_is = col_line.and_then(|i| shape.cols.get(i as usize));
        // The row of the headers of the outermost column field.
        let headers = shape.header_rows.saturating_sub(shape.col_fields);
        if let Some(line) = col_is.filter(|l| l.kind == PivotLineKind::Subtotal && row >= headers + l.to) {
            let part = level(line.to, [Part::FirstSubtotalColumn, Part::SecondSubtotalColumn, Part::ThirdSubtotalColumn]);
            say(Spot::new(part, (row == headers + line.to, rows.1), ONE));
        }
        match row_is {
            Some(line) if line.kind == PivotLineKind::Blank => say(Spot::new(Part::BlankRow, ONE, cols)),
            Some(line) if line.kind == PivotLineKind::Subtotal => {
                let parts = [Part::FirstSubtotalRow, Part::SecondSubtotalRow, Part::ThirdSubtotalRow];
                self.along_its_label(shape, line.to, parts, (col, cols.1), say);
            }
            _ => {}
        }
        if let (None, Some(i), Some(field), true) = (row_line, col_line, row.checked_sub(headers), options.column_headers) {
            self.column_subheadings(shape, field, i, say);
        }
        if let (Some(i), Some(line), true) = (row_line, row_is, options.row_headers) {
            self.row_subheadings(parts, (i, line), (col, cols.1), say);
        }
        if options.last_column && col_is.is_some_and(|l| l.kind == PivotLineKind::Grand) {
            say(Spot::new(Part::GrandTotalColumn, rows, ONE));
        }
        if row_is.is_some_and(|l| l.kind == PivotLineKind::Grand) {
            say(Spot::new(Part::GrandTotalRow, ONE, cols));
        }
    }

    /// The subheadings a header of column `i` of a report stands in, on the row of `field`: that of
    /// the field, and under the label of a subtotal that of the field it is of.
    fn column_subheadings(&self, shape: &PivotShape, field: u32, i: u32, say: &mut dyn FnMut(Spot)) {
        const SUBHEADINGS: [Part; 3] = [Part::FirstColumnSubheading, Part::SecondColumnSubheading, Part::ThirdColumnSubheading];
        let at = |i: u32| shape.cols.get(i as usize).filter(|l| l.kind != PivotLineKind::Grand);
        let Some(line) = at(i) else { return };
        if line.kind == PivotLineKind::Subtotal && field > line.to {
            say(Spot::new(level(line.to, SUBHEADINGS), (field == line.to + 1, field + 1 >= shape.col_fields), ONE));
        }
        say(Spot::new(level(field, SUBHEADINGS), ONE, (i == 0, at(i + 1).is_none())));
    }

    /// One of three parts for a row of the report that begins at the label of `field`.
    fn along_its_label(&self, shape: &PivotShape, field: u32, parts: [Part; 3], (col, last): (u32, bool), say: &mut dyn FnMut(Spot)) {
        let label = field.min(shape.label_cols.saturating_sub(1));
        if col >= label {
            say(Spot::new(level(field, parts), ONE, (col == label, last)));
        }
    }

    /// The subheading a cell of row `i` of a report stands in. That of an item in tabular form is
    /// its column of labels, over all its rows; in the other forms it is the row of the item.
    fn row_subheadings(&self, parts: &ReportParts, (i, line): (u32, &PivotLine), (col, last): (u32, bool), say: &mut dyn FnMut(Spot)) {
        const SUBHEADINGS: [Part; 3] = [Part::FirstRowSubheading, Part::SecondRowSubheading, Part::ThirdRowSubheading];
        let shape = &parts.shape;
        if parts.tabular.get(col as usize) == Some(&true) {
            // Whether a row is a further one of the item that the row before it is of.
            let goes_on = |l: &PivotLine| match l.kind {
                PivotLineKind::Item => l.from > col,
                PivotLineKind::Subtotal => l.to > col,
                PivotLineKind::Blank | PivotLineKind::Grand => false,
            };
            let begins = line.kind == PivotLineKind::Item && line.from <= col;
            if begins || goes_on(line) {
                let ends = !shape.rows.get(i as usize + 1).is_some_and(goes_on);
                say(Spot::new(level(col, SUBHEADINGS), (begins, ends), ONE));
            }
        } else if line.kind == PivotLineKind::Item && line.to + 1 < shape.row_fields {
            self.along_its_label(shape, line.to, SUBHEADINGS, (col, last), say);
        }
    }

    /// The line the style gives a side of a cell.
    fn line(&self, c: CellRef, side: Side) -> BorderLine {
        let mut found = BorderLine::default();
        self.spots(c, &mut |spot| {
            let line = self.style.part(spot.part).map(|look| look.line(side, spot.ends(side))).unwrap_or_default();
            if !line.is_none() {
                found = line;
            }
        });
        found
    }

    /// What the style gives cell `c`.
    pub fn look(&self, theme: &Theme, c: CellRef) -> CellLook {
        let mut out = self.inside(c);
        for side in SIDES {
            let line = self.line(c, side);
            if line.is_none() {
                continue;
            }
            let theirs = self.beside(c, side).map(|c| self.line(c, side.opposite())).unwrap_or_default();
            let keeps = matches!(side, Side::Bottom | Side::Right);
            match strength(line, theme).cmp(&strength(theirs, theme)) {
                Ordering::Greater => side.set(&mut out.borders, line),
                Ordering::Equal if keeps => side.set(&mut out.borders, line),
                _ => {}
            }
        }
        out
    }

    /// What it gives the cell but its lines.
    fn inside(&self, c: CellRef) -> CellLook {
        let mut out = CellLook::default();
        self.spots(c, &mut |spot| {
            let Some(look) = self.style.part(spot.part) else { return };
            if let Some(fill) = &look.fill {
                out.fill = Some(fill.clone());
            }
            out.font = look.font.or(out.font);
            out.bold = look.bold.or(out.bold);
            out.italic = look.italic.or(out.italic);
            out.strike = look.strike.or(out.strike);
            out.underline = look.underline.or(out.underline);
        });
        out
    }

    /// The seen cell of the table beside `c`.
    fn beside(&self, c: CellRef, side: Side) -> Option<CellRef> {
        Some(match side {
            Side::Top | Side::Bottom => CellRef::new(self.rows.beside(c.row, side == Side::Bottom)?, c.col),
            Side::Left | Side::Right => CellRef::new(c.row, self.cols.beside(c.col, side == Side::Right)?),
        })
    }

    /// The font cell `c` is drawn in, `own` being its own.
    pub fn font(&self, c: CellRef, own: &Font) -> Font {
        let mut font = own.clone();
        self.inside(c).letters(&mut font);
        font
    }

    /// `own`, the style of cell `c`, over what the table's style gives it: the cell's own fill,
    /// colour of letters and lines stay, and so do those of the cells beside it.
    pub fn over(&self, wb: &Workbook, sh: &Sheet, c: CellRef, own: &Style) -> Style {
        let look = self.look(&wb.theme, c);
        let mut s = own.clone();
        look.letters(&mut s.font);
        if let Some(fill) = look.fill
            && own.fill.pattern == PatternType::None
        {
            s.fill = fill;
        }
        for side in SIDES {
            let line = side.of(&look.borders);
            let theirs = || self.beside(c, side).map(|c| side.opposite().of(&wb.styles.get(sh.style_id(c)).borders)).unwrap_or_default();
            if !line.is_none() && side.of(&own.borders).is_none() && theirs().is_none() {
                side.set(&mut s.borders, line);
            }
        }
        s
    }
}

impl CellLook {
    /// Gives a cell's own `font` what the style says of its letters.
    fn letters(&self, font: &mut Font) {
        if let Some(color) = self.font
            && font.color == Color::Auto
        {
            font.color = color;
        }
        font.bold |= self.bold == Some(true);
        font.italic |= self.italic == Some(true);
        font.strike |= self.strike == Some(true);
        if font.underline == Underline::None {
            font.underline = self.underline.unwrap_or_default();
        }
    }
}

/// The style cell `c` of sheet `si` is drawn in, without its conditional formats: its own over that
/// of the table or of the PivotTable it is in.
pub fn shown_style(wb: &Workbook, si: usize, sh: &Sheet, c: CellRef, cache: &mut crate::cf::CfCache) -> Style {
    let own = wb.styles.get(sh.style_id(c));
    cache.dress(wb, si, sh, c).map_or_else(|| own.clone(), |dress| dress.over(wb, sh, c, own))
}

/// `wb` with what the styles of its tables and PivotTables give in the cells themselves, for a kind of
/// file that has no such styles.
pub fn in_cells(wb: &Workbook) -> Cow<'_, Workbook> {
    if wb.sheets.iter().all(|sh| sh.tables.is_empty() && sh.pivots.is_empty()) {
        return Cow::Borrowed(wb);
    }
    let mut out = wb.clone();
    for (si, sh) in wb.sheets.iter().enumerate() {
        let mut cache = crate::cf::CfCache::default();
        let areas = sh.tables.iter().map(|t| t.range).chain(sh.pivots.iter().filter_map(|pt| pt.last_range));
        for area in areas {
            for c in area.iter() {
                let shown = shown_style(wb, si, sh, c, &mut cache);
                if shown == *wb.styles.get(sh.style_id(c)) {
                    continue;
                }
                let id = out.styles.intern(shown);
                if let Some(sh) = out.sheet_mut(si) {
                    sh.set_style(c, id);
                }
            }
        }
    }
    Cow::Owned(out)
}

/// A style of tables as a gallery shows it: a table of `rows` by `cols` cells with a header and
/// striped rows, and the look of each of its cells, row by row.
pub fn sample(wb: &Workbook, style: &str, rows: u32, cols: u32) -> Vec<Vec<CellLook>> {
    let (Some(last_row), Some(last_col)) = (rows.checked_sub(1), cols.checked_sub(1)) else { return Vec::new() };
    let parts = TableParts { header: 1, total: 0, banded_rows: true, banded_cols: false, first_col: false, last_col: false };
    let dress = StyleLook::of_tables(wb, style).map(|style| Dress {
        style,
        rows: Axis::whole(0, last_row),
        cols: Axis::whole(0, last_col),
        parts: Parts::Table(parts),
    });
    let look = |row, col| dress.as_ref().map(|d| d.look(&wb.theme, CellRef::new(row, col))).unwrap_or_default();
    (0..rows).map(|row| (0..cols).map(|col| look(row, col)).collect()).collect()
}
