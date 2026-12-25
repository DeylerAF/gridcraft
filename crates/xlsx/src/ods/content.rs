//! `content.xml`, read as a stream of events: the sheets in order, each row and column captured
//! as a small subtree when it closes, and the document-wide blocks (named expressions, database
//! ranges, validations) captured likewise. Nothing is held beyond what the workbook keeps.

use std::sync::Arc;

use craft_xml::{Canonical, Doctype, El, Event, Node, Options as XmlOptions};
use gridcraft_core::{CellRef, DateSystem, MAX_COLS, MAX_ROWS, RangeRef, Value};
use gridcraft_model::{Cell, CondFormat, Sheet, StyleId, StyleTable, Workbook};

use super::MAX_LINES;
use super::calc;
use super::cell::extra_text;
use super::cell::{Budget, Counts, Empty, Piece, RowCx, row_pieces, shift_cell};
use super::conditional;
use super::database;
use super::formula;
use super::lines;
use super::objects;
use super::pivot;
use super::print;
use super::protection;
use super::sparkline;
use super::styles::{self, CellStyles};
use super::validation;
use super::views::{Global, TableView, Views};
use super::xml::{Capture, attr, count};
use crate::read::SheetNames;
use crate::{IoError, ReadReport};
use gridcraft_model::LineInfo;
use gridcraft_model::sheet::SplitPane;
use gridcraft_model::{Color, DefinedName, SheetProtection, Visibility};
use std::collections::BTreeMap;

/// Most sheets in one document.
pub(super) const MAX_SHEETS: usize = 1024;
/// Page breaks one sheet keeps, over its rows and its columns.
const MAX_BREAKS: usize = 1024;

/// What a captured subtree is, by the element that opened it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keep {
    /// `table:table-row`.
    Row,
    /// `table:table-column`.
    Column,
    /// `table:named-expressions`.
    Named,
    /// `table:database-ranges`.
    Database,
    /// `table:data-pilot-tables`: the PivotTables of the sheets.
    Pivots,
    /// `table:content-validations`.
    Validations,
    /// `calcext:conditional-formats`.
    Conditional,
    /// `table:shapes`: the objects that sit on the sheet.
    Shapes,
    /// `calcext:sparkline-groups`: the sparklines of the sheet.
    Sparklines,
    /// `table:calculation-settings`: the workbook's calculation settings and null date.
    Calc,
    /// `loext:table-protection`: the operations a protected sheet allows.
    Protection,
}

/// The sheet being read.
struct SheetState {
    sheet: Sheet,
    /// The next row to fill, 0-based.
    row: u32,
    /// The next column to size, 0-based.
    col: u32,
    /// The cells set on each validation, by the validation's name.
    validated: BTreeMap<String, Vec<CellRef>>,
    /// The default cell style of each column, by its start: its end and the style.
    col_defaults: BTreeMap<u32, (u32, String)>,
    /// What the empty cells take from their columns.
    col_styles: lines::Columns,
    /// The sizes of the columns and of the rows.
    col_sizes: lines::Sizes,
    row_sizes: lines::Sizes,
    /// The objects of the sheet, read from its rows and its `table:shapes`.
    objects: Vec<objects::Pending>,
    /// The conditional formats of the sheet, in the order the file states them.
    conditional: Vec<CondFormat>,
    /// The `table:print-ranges` of the table, as the document states them.
    print_ranges: Option<String>,
    /// The repeated rows and columns (first and last, 0-based) read from the header containers.
    title_rows: Vec<(u32, u32)>,
    title_cols: Vec<(u32, u32)>,
    /// Whether a page break past the most one sheet keeps was left out.
    breaks_dropped: bool,
}

/// The reader's state over the whole document.
pub(super) struct Reader<'a> {
    /// The workbook's sheet names, in order (`finals[i]` names sheet `i`).
    finals: &'a [String],
    /// The document's own names of the sheets, for references.
    sheets: &'a super::SheetMap,
    styles: CellStyles,
    pub(super) wb: Workbook,
    pub(super) report: ReadReport,
    counts: Counts,
    budget: Budget,
    stack: Vec<String>,
    capture: Option<(Keep, Capture)>,
    sheet: Option<SheetState>,
    /// The open `table:table-row-group`s, outermost first: whether each one is shown.
    row_groups: Vec<bool>,
    /// The open `table:table-column-group`s, outermost first: whether each one is shown.
    col_groups: Vec<bool>,
    /// The view settings of `settings.xml`.
    views: Views,
    /// The open `table:table-header-rows` and `table:table-header-columns` containers.
    header_rows_open: u32,
    header_cols_open: u32,
    /// The validation definitions of `table:content-validations`, by name.
    definitions: BTreeMap<String, validation::Definition>,
    /// The database ranges of `table:database-ranges`, applied once the cells are read.
    database: Vec<database::Range>,
    /// The PivotTables of `table:data-pilot-tables`, attached once the sheets are read.
    pivots: Vec<pivot::Pending>,
    /// The validated cells of each sheet, by the sheet's index, joined once the document is read.
    validated: Vec<(usize, BTreeMap<String, Vec<CellRef>>)>,
    /// The pictures, charts and shapes read so far, by sheet, and the ones left out.
    pub(super) objects: objects::Read,
    /// The conditional formats of each sheet, by the sheet's index, joined once the document is read.
    conditional: Vec<(usize, Vec<CondFormat>)>,
    /// What is left of the file's room for conditional formats.
    room: conditional::Room,
}

impl<'a> Reader<'a> {
    pub(super) fn new(finals: &'a [String], sheets: &'a super::SheetMap, styles: CellStyles, views: Views) -> Reader<'a> {
        let mut wb = Workbook::new();
        wb.sheets.clear();
        wb.styles = StyleTable::with_default(styles.default());
        Reader {
            finals,
            sheets,
            styles,
            wb,
            report: ReadReport::default(),
            counts: Counts::default(),
            budget: Budget::default(),
            stack: Vec::new(),
            capture: None,
            sheet: None,
            row_groups: Vec::new(),
            col_groups: Vec::new(),
            views,
            header_rows_open: 0,
            header_cols_open: 0,
            definitions: BTreeMap::new(),
            database: Vec::new(),
            pivots: Vec::new(),
            validated: Vec::new(),
            objects: objects::Read::default(),
            conditional: Vec::new(),
            room: conditional::Room::default(),
        }
    }

    fn start(&mut self, name: &str, attrs: &[(String, String)]) -> Result<(), IoError> {
        if let Some((_, cap)) = self.capture.as_mut() {
            cap.start(name, attrs)?;
            self.stack.push(name.to_string());
            return Ok(());
        }
        let parent = self.stack.last().map(String::as_str);
        let in_spreadsheet = parent == Some("office:spreadsheet");
        match self.keep(name) {
            Some(keep) => self.capture = Some((keep, Capture::new(name, attrs)?)),
            None if name == "table:table" && in_spreadsheet => self.open_sheet(attrs)?,
            None if name == "table:table-row-group" => self.row_groups.push(!attrs.iter().any(|(k, v)| k == "table:display" && v == "false")),
            None if name == "table:table-column-group" => self.col_groups.push(!attrs.iter().any(|(k, v)| k == "table:display" && v == "false")),
            None if name == "table:table-header-rows" => self.header_rows_open += 1,
            None if name == "table:table-header-columns" => self.header_cols_open += 1,
            None => {}
        }
        self.stack.push(name.to_string());
        Ok(())
    }

    /// The kind of subtree an element starts, when it is one this reader keeps.
    fn keep(&self, name: &str) -> Option<Keep> {
        match name {
            "table:table-row" if self.sheet.is_some() => Some(Keep::Row),
            "table:table-column" if self.sheet.is_some() => Some(Keep::Column),
            "table:named-expressions" => Some(Keep::Named),
            "table:database-ranges" => Some(Keep::Database),
            "table:data-pilot-tables" => Some(Keep::Pivots),
            "table:content-validations" => Some(Keep::Validations),
            "calcext:conditional-formats" if self.sheet.is_some() => Some(Keep::Conditional),
            "table:shapes" if self.sheet.is_some() => Some(Keep::Shapes),
            "calcext:sparkline-groups" if self.sheet.is_some() => Some(Keep::Sparklines),
            "loext:table-protection" if self.sheet.is_some() => Some(Keep::Protection),
            "table:calculation-settings" => Some(Keep::Calc),
            _ => None,
        }
    }

    fn open_sheet(&mut self, attrs: &[(String, String)]) -> Result<(), IoError> {
        let index = self.wb.sheets.len();
        if index >= MAX_SHEETS {
            return Err(IoError::TooLarge(format!("more than {MAX_SHEETS} sheets")));
        }
        let name = self.finals.get(index).cloned().unwrap_or_default();
        let attr_of = |key: &str| attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        let mut sheet = Sheet::new(name);
        let master = print::master_name(self.styles.styles(), attr_of("table:style-name"));
        let usual = self.wb.styles.get(StyleId::DEFAULT).font.size;
        print::page_setup(self.styles.page_styles(), &master, usual, &mut sheet.print, &mut self.report);
        sheet.print.excluded = attr_of("table:print") == Some("false");
        let props = self.styles.sheet_props(attr_of("table:style-name"));
        sheet.tab_color = props.tab_color.map(Color::Rgb);
        sheet.right_to_left = props.right_to_left;
        if props.hidden {
            sheet.visibility = Visibility::Hidden;
        }
        if attr_of("table:protected") == Some("true") {
            // Without a `loext:table-protection` element the selection of cells is allowed and the
            // rest is not (LibreOffice's reading); when the element is there it names every
            // operation (read below). The password is not read: an ODS key is a digest of another kind.
            sheet.protection = Some(SheetProtection { select_locked: true, select_unlocked: true, ..Default::default() });
        }
        apply_global(&mut sheet, &self.views.global);
        if let Some(view) = attr_of("table:name").and_then(|n| self.views.tables.get(n)) {
            apply_view(&mut sheet, view);
        }
        let print_ranges = attr_of("table:print-ranges").map(str::to_string);
        self.sheet = Some(SheetState {
            sheet,
            row: 0,
            col: 0,
            col_defaults: BTreeMap::new(),
            col_styles: lines::Columns::default(),
            col_sizes: lines::Sizes::cols(),
            row_sizes: lines::Sizes::rows(),
            validated: BTreeMap::new(),
            objects: Vec::new(),
            conditional: Vec::new(),
            print_ranges,
            title_rows: Vec::new(),
            title_cols: Vec::new(),
            breaks_dropped: false,
        });
        Ok(())
    }

    fn end(&mut self) -> Result<(), IoError> {
        let name = self.stack.pop().unwrap_or_default();
        if let Some((_, cap)) = self.capture.as_mut() {
            if let Some(el) = cap.end() {
                let keep = self.capture.take().map(|(k, _)| k).unwrap_or(Keep::Row);
                self.dispatch(keep, el)?;
            }
            return Ok(());
        }
        if name == "table:table-row-group" {
            self.row_groups.pop();
        }
        if name == "table:table-column-group" {
            self.col_groups.pop();
        }
        if name == "table:table-header-rows" {
            self.header_rows_open = self.header_rows_open.saturating_sub(1);
        }
        if name == "table:table-header-columns" {
            self.header_cols_open = self.header_cols_open.saturating_sub(1);
        }
        if name == "table:table" {
            self.close_sheet();
        }
        Ok(())
    }

    fn close_sheet(&mut self) {
        if let Some(state) = self.sheet.take() {
            let index = self.wb.sheets.len();
            if !state.validated.is_empty() {
                self.validated.push((index, state.validated));
            }
            if !state.objects.is_empty() {
                self.objects.sheets.push((index, state.objects));
            }
            let mut conditional = state.conditional;
            for (i, format) in conditional.iter_mut().enumerate() {
                format.priority = u32::try_from(i + 1).unwrap_or(u32::MAX);
            }
            if !conditional.is_empty() {
                self.conditional.push((index, conditional));
            }
            let mut sheet = state.sheet;
            sheet.default_col_width = state.col_sizes.finish(&mut sheet.cols, &mut self.budget, &mut self.counts);
            sheet.default_row_height = state.row_sizes.finish(&mut sheet.rows, &mut self.budget, &mut self.counts);
            state.col_styles.finish(&mut sheet, state.row, &mut self.wb.styles, &mut self.budget, &mut self.counts);
            self.print_of(&mut sheet, state.print_ranges, state.title_rows, state.title_cols, state.breaks_dropped);
            self.wb.sheets.push(Arc::new(sheet));
        }
    }

    /// The print ranges, repeated rows and columns and page breaks of a sheet, as the model keeps
    /// them: the first of each, and a warning for what is left out.
    fn print_of(&mut self, sheet: &mut Sheet, ranges: Option<String>, rows: Vec<(u32, u32)>, cols: Vec<(u32, u32)>, breaks_dropped: bool) {
        if let Some(text) = ranges {
            let list = print::print_ranges(&text);
            if list.len() > 1 {
                self.report.warn("A sheet with several print ranges keeps the first one; the others are left out.");
            }
            sheet.print.print_area = list.into_iter().next();
        }
        // Rows that follow each other in the repeated group are one block: a title of two rows is
        // one block, not two.
        let (rows, cols) = (join_blocks(rows), join_blocks(cols));
        if rows.len() > 1 || cols.len() > 1 {
            self.report.warn("A sheet with several repeated row or column blocks keeps the first of each; the others are left out.");
        }
        sheet.print.title_rows = rows.first().copied();
        sheet.print.title_cols = cols.first().copied();
        if breaks_dropped {
            self.report.warn(format!("Page breaks past {MAX_BREAKS} on one sheet are left out."));
        }
    }

    fn text(&mut self, text: String) -> Result<(), IoError> {
        match self.capture.as_mut() {
            Some((_, cap)) => cap.text(text),
            None => Ok(()),
        }
    }

    fn dispatch(&mut self, keep: Keep, el: El) -> Result<(), IoError> {
        match keep {
            Keep::Row => self.row(&el),
            Keep::Column => self.column(&el),
            Keep::Shapes => {
                if let Some(state) = self.sheet.as_mut() {
                    objects::sheet_objects(&el, &mut state.objects, &mut self.objects.unread, &self.styles);
                }
                Ok(())
            }
            Keep::Sparklines => {
                if let Some(state) = self.sheet.as_mut() {
                    sparkline::read_block(&el, &mut state.sheet.sparklines, self.sheets, &mut self.budget, &mut self.counts)?;
                }
                Ok(())
            }
            Keep::Named => self.names(&el),
            Keep::Calc => {
                calc::read(&el, &mut self.wb, &mut self.report);
                Ok(())
            }
            Keep::Protection => {
                if let Some(protection) = self.sheet.as_mut().and_then(|state| state.sheet.protection.as_mut()) {
                    protection::read(&el, protection);
                }
                Ok(())
            }
            Keep::Validations => {
                self.definitions = validation::read_block(&el, self.sheets, &mut self.counts.unread_blocks)?;
                Ok(())
            }
            Keep::Conditional => {
                if let Some(state) = self.sheet.as_mut() {
                    conditional::read_block(
                        &el,
                        &mut state.conditional,
                        &mut self.room,
                        self.sheets,
                        &self.styles,
                        &mut self.counts.unread_conditional,
                        &mut self.counts.unread_conditional_ranges,
                    )?;
                }
                Ok(())
            }
            Keep::Database => {
                let ranges = database::read_block(&el, self.sheets, self.finals, &mut self.counts.unread_blocks)?;
                self.database.extend(ranges);
                Ok(())
            }
            Keep::Pivots => {
                let tables = pivot::read_block(&el, self.sheets, self.finals, &mut self.counts.unread_blocks)?;
                self.pivots.extend(tables);
                Ok(())
            }
        }
    }

    /// The named expressions of a `table:named-expressions` element: names of the workbook, or of
    /// the sheet when they sit in one. A name whose formula cannot be read is counted.
    fn names(&mut self, el: &El) -> Result<(), IoError> {
        let scope = self.sheet.as_ref().map(|_| self.wb.sheets.len());
        for child in el.elements() {
            let (name, source) = match child.name.as_str() {
                "table:named-range" => (attr(child, "table:name")?, attr(child, "table:cell-range-address")?.map(|a| format!("of:=[{a}]"))),
                "table:named-expression" => (attr(child, "table:name")?, attr(child, "table:expression")?.map(str::to_string)),
                _ => {
                    self.counts.unread_blocks += 1;
                    continue;
                }
            };
            let (Some(name), Some(source)) = (name, source) else {
                self.counts.unread_blocks += 1;
                continue;
            };
            // The print area and titles are read from the table, not kept as names.
            if matches!(name, "Excel_BuiltIn_Print_Area" | "Excel_BuiltIn_Print_Titles") {
                continue;
            }
            match formula::translate(&source, self.sheets) {
                Ok(expr) => self.wb.names.push(DefinedName {
                    name: name.to_string(),
                    scope,
                    formula: gridcraft_formula::print(&expr),
                    comment: String::new(),
                    hidden: false,
                }),
                Err(_) => self.counts.unread_blocks += 1,
            }
        }
        Ok(())
    }

    /// One `table:table-column` element: its width and visibility for each column it repeats for.
    fn column(&mut self, el: &El) -> Result<(), IoError> {
        let repeat = count(el, "table:number-columns-repeated")?;
        let size = self.styles.column_width(attr(el, "table:style-name")?);
        let hidden = attr(el, "table:visibility")? == Some("collapse") || self.col_groups.iter().any(|shown| !shown);
        let outline = self.col_groups.len().min(7) as u8;
        let default_style = attr(el, "table:default-cell-style-name")?.map(str::to_string);
        let style = self.styles.id(default_style.as_deref(), &mut self.wb.styles);
        let breaks = self.styles.breaks_before("table-column", attr(el, "table:style-name")?);
        let Some(state) = self.sheet.as_mut() else { return Ok(()) };
        let first = state.col;
        let end = first.saturating_add(repeat).min(MAX_COLS);
        if self.header_cols_open > 0 && end > first {
            state.title_cols.push((first, end - 1));
        }
        if breaks {
            for col in first..end {
                if !push_break(&mut state.sheet.print.col_breaks, col, MAX_COLS) {
                    state.breaks_dropped = true;
                    break;
                }
            }
        }
        let info = LineInfo { size, hidden, outline, custom: size.is_some(), ..LineInfo::default() };
        state.col_sizes.add(&mut state.sheet.cols, first..end, info, &mut self.budget, &mut self.counts);
        state.col_styles.add(first..end, style);
        if let Some(name) = default_style {
            state.col_defaults.insert(first, (end, name));
        }
        state.col = first.saturating_add(repeat);
        Ok(())
    }

    /// One `table:table-row`: its cells, placed at the sheet's next row and copied for each repeat
    /// of the row, and its height, visibility and outline level. A blank row only sets the
    /// sheet's next row; content past the last row is an error.
    fn row(&mut self, el: &El) -> Result<(), IoError> {
        let repeat = count(el, "table:number-rows-repeated")?;
        let (size, custom) = self.styles.row_height(attr(el, "table:style-name")?);
        let hidden = matches!(attr(el, "table:visibility")?, Some("collapse" | "filter")) || self.row_groups.iter().any(|shown| !shown);
        let outline = self.row_groups.len().min(7) as u8;
        // A row that states a default cell style (`table:default-cell-style-name`) keeps it.
        let row_default = attr(el, "table:default-cell-style-name")?;
        let mut style = row_default.map(|name| self.styles.id(Some(name), &mut self.wb.styles)).filter(|id| *id != StyleId::DEFAULT);
        let breaks = self.styles.breaks_before("table-row", attr(el, "table:style-name")?);
        let Some(state) = self.sheet.as_mut() else { return Ok(()) };
        let first = state.row;
        let end = first.saturating_add(repeat);
        let last = end.min(MAX_ROWS);
        if self.header_rows_open > 0 && last > first {
            state.title_rows.push((first, last - 1));
        }
        if breaks {
            for row in first..last {
                if !push_break(&mut state.sheet.print.row_breaks, row, MAX_ROWS) {
                    state.breaks_dropped = true;
                    break;
                }
            }
        }
        objects::row_objects(el, first, &mut state.objects, &mut self.objects.unread, &self.styles)?;
        let counts_from = if self.wb.date_system == DateSystem::D1904 { super::calc::DAYS_TO_1904 } else { 0.0 };
        let (mut pieces, empty) = {
            let mut cx = RowCx {
                map: self.sheets,
                wb: &mut self.wb.styles,
                styles: &mut self.styles,
                counts: &mut self.counts,
                budget: &mut self.budget,
                col_defaults: &state.col_defaults,
                row_default,
                counts_from,
            };
            row_pieces(el, &mut cx)?
        };
        // Empty cells of one style up to the last column are the style of the row: the last one of today's sheets, or of
        // those of the programs that had fewer, whose files describe that many.
        let described = if matches!(state.col, 256 | 1024) { state.col } else { MAX_COLS };
        let whole = |run: &Piece| run.col.saturating_add(run.copies) >= described && run.copies > described / 2 && run.validation.is_none();
        let from_run = row_default.is_none() && pieces.last().is_some_and(|run| whole(run) && run.cell.as_ref().is_some_and(is_blank));
        if from_run {
            style = pieces.pop().and_then(|run| run.cell).map(|cell| cell.style);
        }
        let info = LineInfo { size, hidden, outline, custom, style, ..LineInfo::default() };
        state.row_sizes.add(&mut state.sheet.rows, first..last, info, &mut self.budget, &mut self.counts);
        for Empty { cols, plain } in empty {
            match style {
                None => state.col_styles.empty(&(first..last), &cols, plain || row_default.is_some(), &mut self.budget),
                // The row has a style that these cells do not have.
                Some(_) if plain || from_run => {
                    if !plain {
                        state.col_styles.place(&mut state.sheet, &(first..last), &cols, &mut self.budget);
                    }
                    let plain = self.wb.styles.plain();
                    lines::fill(&mut state.sheet, &(first..last), &cols, plain, &mut self.budget);
                }
                Some(_) => {}
            }
        }
        if pieces.is_empty() {
            state.row = last;
            return Ok(());
        }
        if end > MAX_ROWS {
            return Err(IoError::TooLarge(format!("content in a row past row {MAX_ROWS}")));
        }
        if size.is_none() {
            self.report.leave_height(self.wb.sheets.len(), first, last - 1);
        }
        // Every piece is placed on every row of the repeat, so the work is counted over the whole read.
        let work = (pieces.len() as u64).saturating_mul(u64::from(end - first));
        self.budget.placements = self.budget.placements.saturating_add(work);
        if self.budget.placements > super::MAX_PLACEMENTS {
            return Err(IoError::TooLarge(format!("the rows repeat more than {} cell placements", super::MAX_PLACEMENTS)));
        }
        for row in first..end {
            let shift = row - first;
            for piece in &pieces {
                place(state, row, piece, shift, &mut self.budget)?;
            }
        }
        state.row = end;
        Ok(())
    }
}

/// A blank cell: no value and no formula, only the style it states.
pub(super) fn is_blank(cell: &Cell) -> bool {
    matches!(cell.value, Value::Empty) && cell.formula.is_none()
}

/// Places a run of blank cells: `piece.copies` cells from its column, on `row`. Each copy is charged to
/// the same limits as a single blank cell, but the run is placed in one step: the copies the limits keep
/// are stored and the rest are only counted, so the work is bounded by the limits, not by the repeats.
fn place_blank_run(state: &mut SheetState, row: u32, piece: &Piece, budget: &mut Budget) {
    let copies = piece.copies;
    if let Some(name) = &piece.validation {
        let room = validation::MAX_VALIDATED_CELLS.saturating_sub(budget.validated);
        let kept = room.min(u64::from(copies)) as u32;
        budget.validated += u64::from(kept);
        budget.validated_dropped += u64::from(copies - kept);
        if kept > 0 {
            let cells = state.validated.entry(name.clone()).or_default();
            cells.extend((0..kept).map(|k| CellRef::new(row, piece.col.saturating_add(k))));
        }
    }
    if let Some(cell) = &piece.cell {
        let before = budget.blank_styled;
        budget.blank_styled = before.saturating_add(u64::from(copies));
        let kept = super::MAX_BLANK_STYLED.saturating_sub(before).min(u64::from(copies)) as u32;
        budget.blank_dropped += u64::from(copies - kept);
        for k in 0..kept {
            state.sheet.set_cell(CellRef::new(row, piece.col.saturating_add(k)), cell.clone());
        }
    }
}

/// Charges one placed cell against its limit and tells whether it is kept. A cell with content
/// counts toward `MAX_CELLS`, which is an error past it. A blank styled cell counts toward
/// `MAX_BLANK_STYLED`; past that limit it is dropped and counted, not an error, since LibreOffice
/// writes a formatted range as blank cells.
fn charge_cell(budget: &mut Budget, blank: bool) -> Result<bool, IoError> {
    if blank {
        budget.blank_styled += 1;
        if budget.blank_styled > super::MAX_BLANK_STYLED {
            budget.blank_dropped += 1;
            return Ok(false);
        }
        return Ok(true);
    }
    budget.cells += 1;
    if budget.cells > super::MAX_CELLS {
        return Err(IoError::TooLarge(format!("more than {} cells with content", super::MAX_CELLS)));
    }
    Ok(true)
}

/// Puts one piece of a row at `row` (the row `shift` below the first copy of the row).
fn place(state: &mut SheetState, row: u32, piece: &Piece, shift: u32, budget: &mut Budget) -> Result<(), IoError> {
    if piece.copies > 1 {
        place_blank_run(state, row, piece, budget);
        return Ok(());
    }
    if let Some(name) = &piece.validation {
        // Past the limit a cell is not kept, and the validation it is under is counted as unread.
        if budget.validated < validation::MAX_VALIDATED_CELLS {
            budget.validated += 1;
            state.validated.entry(name.clone()).or_default().push(CellRef::new(row, piece.col));
        } else {
            budget.validated_dropped += 1;
        }
    }
    if piece.cols_span > 1 || piece.rows_span > 1 {
        let end_row = row.saturating_add(piece.rows_span - 1);
        let end_col = piece.col.saturating_add(piece.cols_span - 1);
        if end_row >= MAX_ROWS || end_col >= MAX_COLS {
            return Err(IoError::TooLarge("a merged range runs past the last row or column of the grid".into()));
        }
        budget.merges += 1;
        if budget.merges > super::MAX_MERGES {
            return Err(IoError::TooLarge(format!("more than {} merged ranges", super::MAX_MERGES)));
        }
        state.sheet.merges.push(RangeRef::new(CellRef::new(row, piece.col), CellRef::new(end_row, end_col)));
    }
    let kept = match &piece.cell {
        Some(cell) => {
            let cell = shift_cell(cell, shift, 0);
            charge_cell(budget, is_blank(&cell))?.then_some(cell)
        }
        None => None,
    };
    if let Some(mut cell) = kept {
        if let (Some(f), Some((cols, rows))) = (cell.formula.as_deref().cloned(), piece.matrix) {
            let mut f = f;
            let end = CellRef::new(row.saturating_add(rows - 1), piece.col.saturating_add(cols - 1));
            f.array = Some(RangeRef::new(CellRef::new(row, piece.col), end));
            cell.formula = Some(Arc::new(f));
        }
        // Every copy of a repeated cell counts, though the copies share their text.
        budget.placed_text = budget.placed_text.saturating_add(stored_text(&cell));
        if budget.placed_text > super::MAX_TEXT {
            return Err(IoError::TooLarge(format!("the spreadsheet's text is longer than {} bytes", super::MAX_TEXT)));
        }
        state.sheet.set_cell(CellRef::new(row, piece.col), cell);
    }
    if piece.note.is_some() || piece.link.is_some() {
        budget.cells += 1;
        if budget.cells > super::MAX_CELLS {
            return Err(IoError::TooLarge(format!("more than {} cells with content", super::MAX_CELLS)));
        }
        budget.placed_text = budget.placed_text.saturating_add(extra_text(piece.note.as_ref(), piece.link.as_ref()));
        if budget.placed_text > super::MAX_TEXT {
            return Err(IoError::TooLarge(format!("the spreadsheet's text is longer than {} bytes", super::MAX_TEXT)));
        }
        let at = CellRef::new(row, piece.col);
        if let Some(note) = &piece.note {
            // Each copy of a repeated cell gets its own thread identity.
            let mut note = note.clone();
            note.uid = Default::default();
            state.sheet.comments.insert(at, note);
        }
        if let Some(link) = &piece.link {
            state.sheet.hyperlinks.insert(at, link.clone());
        }
    }
    Ok(())
}

/// What the first pass over `content.xml` finds: the sheet names in order, and the font
/// declarations and automatic styles, which the cell styles need before any row is read.
pub(super) struct Scan {
    pub(super) names: Vec<String>,
    /// Whether the document's structure is protected: LibreOffice states it as
    /// `table:structure-protected="true"` on `office:spreadsheet`.
    pub(super) protected: bool,
    /// An `office:document-content` holding only the font declarations and automatic styles.
    pub(super) styles: El,
}

/// Reads the sheet names and the style parts of `content.xml`.
pub(super) fn scan(content: &[u8]) -> Result<Scan, IoError> {
    let canonical = Canonical::new(craft_odf::NAMESPACES);
    let xml = XmlOptions { doctype: Doctype::Reject, ..XmlOptions::canonical(&canonical).strict() };
    let text = craft_xml::to_utf8(content);
    let mut events = xml.events(&text);
    let mut stack: Vec<String> = Vec::new();
    let mut capture: Option<Capture> = None;
    let mut found = Scan { names: Vec::new(), protected: false, styles: El::new("office:document-content") };
    while let Some(event) = events.next().map_err(xml_error)? {
        match event {
            Event::Start { name, attrs } => {
                if let Some(cap) = capture.as_mut() {
                    cap.start(&name, &attrs)?;
                } else {
                    let parent = stack.last().map(String::as_str);
                    if name == "table:table" && parent == Some("office:spreadsheet") {
                        let sheet = attrs.iter().find(|(k, _)| k == "table:name").map(|(_, v)| v.clone()).unwrap_or_default();
                        found.names.push(sheet);
                    } else if name == "office:spreadsheet" {
                        found.protected = attrs.iter().any(|(k, v)| k == "table:structure-protected" && v == "true");
                    } else if matches!(name.as_str(), "office:font-face-decls" | "office:automatic-styles")
                        && parent == Some("office:document-content")
                    {
                        capture = Some(Capture::new(&name, &attrs)?);
                    }
                }
                stack.push(name);
            }
            Event::End { .. } => {
                stack.pop();
                if let Some(el) = capture.as_mut().and_then(|cap| cap.end()) {
                    found.styles.children.push(Node::El(el));
                    capture = None;
                }
            }
            Event::Text(t) | Event::CData(t) => {
                if let Some(cap) = capture.as_mut() {
                    cap.text(t)?;
                }
            }
            Event::Pi { .. } | Event::Comment(_) => {}
        }
    }
    Ok(found)
}

/// The final sheet names, the same way the workbook names them: unique, valid, not renamed
/// unless needed. Returns the names and whether any was changed.
pub(super) fn final_names(ods: &[String]) -> (Vec<String>, bool) {
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let mut names = SheetNames::default();
    let mut changed = false;
    let mut out = Vec::with_capacity(ods.len());
    for src in ods {
        let mut name = names.unique(src.trim_matches('\''), wb.sheets.len());
        if wb.check_sheet_name(&name, None).is_err() {
            name = wb.next_sheet_name();
            names.insert(&name);
        }
        changed |= name != *src;
        wb.sheets.push(Arc::new(Sheet::new(name.clone())));
        out.push(name);
    }
    (out, changed)
}

impl Reader<'_> {
    /// The workbook and its report, with one warning for each kind of thing left out.
    pub(super) fn finish(mut self) -> (Workbook, ReadReport) {
        self.counts.unread_blocks += self.budget.validated_dropped;
        for (index, cells) in std::mem::take(&mut self.validated) {
            let sheet_validations = validation::sheet_validations(cells, &self.definitions, &mut self.counts.unread_blocks);
            if let Some(sheet) = self.wb.sheets.get_mut(index) {
                Arc::make_mut(sheet).validations = sheet_validations;
            }
        }
        for (index, formats) in std::mem::take(&mut self.conditional) {
            if let Some(sheet) = self.wb.sheets.get_mut(index) {
                Arc::make_mut(sheet).cond_formats = formats;
            }
        }
        let named = self.styles.named();
        if named.over_limit > 0 {
            self.report.warn(format!(
                "{} named cell styles were left out: the file has more than {} of them.",
                named.over_limit,
                styles::MAX_NAMED_STYLES
            ));
        }
        if named.repeated > 0 {
            self.report.warn(format!("{} named cell styles were left out: another style of the file has the same name.", named.repeated));
        }
        self.wb.cell_styles = named.styles;
        database::apply(&mut self.wb, std::mem::take(&mut self.database), &mut self.counts.unread_blocks, &mut self.counts.hidden_buttons);
        pivot::apply(&mut self.wb, std::mem::take(&mut self.pivots), &mut self.counts.unread_blocks);
        let c = &self.counts;
        if c.external > 0 {
            self.report.warn(format!("{} formulas refer to other documents; their saved results were kept.", c.external));
        }
        if c.refused > 0 {
            self.report.warn(format!("{} formulas are not in a form GridCraft reads; their saved results were kept.", c.refused));
        }
        if c.unavailable > 0 {
            self.report.warn("Some ODS values or formula caches were unsupported or missing; their displayed text (or raw value) was kept as text. A formula without either is marked [Unavailable ODS formula result].");
        }
        if self.budget.blank_dropped > 0 {
            self.report.warn(format!(
                "{} blank cells with their own formatting were not kept: the sheets have more than {} of them.",
                self.budget.blank_dropped,
                super::MAX_BLANK_STYLED
            ));
        }
        if c.lines_left_out {
            self.report.warn(format!("Some row or column sizes were left out: the sheets have more than {MAX_LINES} of them."));
        }
        if c.unread_blocks > 0 {
            self.report.warn(format!("{} named expressions, database ranges, validations or PivotTables were not read.", c.unread_blocks));
        }
        if c.unread_conditional > 0 {
            self.report.warn(format!("{} conditional formats, or parts of them, were not read.", c.unread_conditional));
        }
        if c.unread_conditional_ranges > 0 {
            self.report.warn(format!(
                "{} ranges of conditional formats were not read: GridCraft reads at most {} ranges of one format, and each must be a cell range.",
                c.unread_conditional_ranges,
                conditional::MAX_RANGES
            ));
        }
        if c.unread_sparklines > 0 {
            self.report.warn(format!(
                "{} sparklines were not read: their data is not one range of cells GridCraft reads, or the file has more than {} sparklines.",
                c.unread_sparklines,
                sparkline::MAX_SPARKLINES
            ));
        }
        if c.sparkline_settings > 0 {
            self.report.warn(format!(
                "{} sparkline groups have a date axis, and an ODS file does not say where its dates are: their values are read one after the other.",
                c.sparkline_settings
            ));
        }
        if c.hidden_buttons > 0 {
            self.report.warn(format!(
                "The filter buttons of {} AutoFilter(s) are hidden in the file; they are shown here and in a saved copy.",
                c.hidden_buttons
            ));
        }
        if c.links_unread > 0 {
            self.report.warn(format!("{} hyperlinks were not read: a second link in a cell, or a location GridCraft cannot read.", c.links_unread));
        }
        if let Some(i) = self.views.active_sheet.filter(|i| *i < self.wb.sheets.len()) {
            self.wb.set_active_sheet(i);
        }
        (self.wb, self.report)
    }
}

/// Runs the reader over `content.xml`.
pub(super) fn read(content: &[u8], reader: &mut Reader<'_>) -> Result<(), IoError> {
    let canonical = Canonical::new(craft_odf::NAMESPACES);
    let xml = XmlOptions { doctype: Doctype::Reject, ..XmlOptions::canonical(&canonical).strict() };
    let text = craft_xml::to_utf8(content);
    let mut events = xml.events(&text);
    while let Some(event) = events.next().map_err(xml_error)? {
        match event {
            Event::Start { name, attrs } => reader.start(&name, &attrs)?,
            Event::End { .. } => reader.end()?,
            Event::Text(t) | Event::CData(t) => reader.text(t)?,
            Event::Pi { .. } | Event::Comment(_) => {}
        }
    }
    if !reader.stack.is_empty() {
        return Err(IoError::Xml("ODS: incomplete document".into()));
    }
    Ok(())
}

fn xml_error(e: impl std::fmt::Display) -> IoError {
    IoError::Xml(format!("ODS: {e}"))
}

/// The bytes of text a placed cell holds: its value and its formula.
pub(super) fn stored_text(cell: &Cell) -> u64 {
    let value = match &cell.value {
        Value::Text(t) => t.len(),
        _ => 0,
    };
    let formula = cell.formula.as_deref().map_or(0, |f| f.text.len());
    (value as u64).saturating_add(formula as u64)
}

/// The document-wide view options, which LibreOffice keeps once for the whole document: each one a
/// file states is set on every sheet, and the per-table view of the sheet follows.
fn apply_global(sheet: &mut Sheet, global: &Global) {
    if let Some(v) = global.headings {
        sheet.show_headings = v;
    }
    if let Some(v) = global.zero_values {
        sheet.show_zeros = v;
    }
    if let Some(v) = global.outline_symbols {
        sheet.show_outline_symbols = v;
    }
    if let Some(v) = global.page_breaks {
        sheet.show_page_breaks = v;
    }
}

/// Applies a sheet's saved view: its frozen or split panes, its zoom and its gridlines. A freeze
/// wins over a split; a position outside the grid is left out.
fn apply_view(sheet: &mut Sheet, view: &TableView) {
    if view.horizontal.mode == 2 || view.vertical.mode == 2 {
        let rows = if view.vertical.mode == 2 { view.vertical.position } else { 0 };
        let cols = if view.horizontal.mode == 2 { view.horizontal.position } else { 0 };
        if (0..i64::from(MAX_ROWS)).contains(&rows) && (0..i64::from(MAX_COLS)).contains(&cols) {
            sheet.freeze = Some((rows as u32, cols as u32));
        }
    } else if view.horizontal.mode == 1 || view.vertical.mode == 1 {
        // A split is in twips, as the split panes of XLSX are in twentieths of a point.
        sheet.split_pane = Some(SplitPane {
            x: (view.horizontal.mode == 1).then(|| view.horizontal.position.max(0) as f64),
            y: (view.vertical.mode == 1).then(|| view.vertical.position.max(0) as f64),
            top_left: None,
            active_pane: None,
        });
    }
    // The cursor and the scroll position: a cell outside the grid is left out.
    let cell = |(x, y): (i64, i64)| -> Option<CellRef> {
        let in_grid = (0..i64::from(MAX_COLS)).contains(&x) && (0..i64::from(MAX_ROWS)).contains(&y);
        in_grid.then(|| CellRef::new(y as u32, x as u32))
    };
    if let Some(at) = view.cursor.and_then(cell) {
        sheet.view_active = at;
    }
    if let Some(at) = view.scroll.and_then(cell) {
        sheet.view_top_left = at;
    }
    if let Some(zoom) = view.zoom.and_then(|z| u16::try_from(z).ok()).filter(|z| (10..=400).contains(z)) {
        sheet.zoom = zoom;
    }
    if let Some(grid) = view.grid {
        sheet.show_gridlines = grid;
    }
}

/// The repeated blocks of rows or columns with each block that follows the one before it joined to
/// it, so the rows of one repeated group are one block. The blocks are inclusive ranges, in order.
fn join_blocks(blocks: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::with_capacity(blocks.len());
    for (first, last) in blocks {
        match out.last_mut() {
            Some(prev) if prev.1.checked_add(1) == Some(first) => prev.1 = prev.1.max(last),
            _ => out.push((first, last)),
        }
    }
    out
}

/// Records a page break before row or column `at` (0-based): none before the first one, which
/// would print an empty page. Returns false once the sheet keeps [`MAX_BREAKS`] of them.
fn push_break(breaks: &mut Vec<u32>, at: u32, limit: u32) -> bool {
    if at == 0 || at >= limit {
        return true;
    }
    if breaks.len() >= MAX_BREAKS {
        return false;
    }
    breaks.push(at);
    true
}
