//! `content.xml`, read as a stream of events: the sheets in order, each row and column captured
//! as a small subtree when it closes, and the document-wide blocks (named expressions, database
//! ranges, validations) captured likewise. Nothing is held beyond what the workbook keeps.

use std::sync::Arc;

use craft_xml::{Canonical, Doctype, El, Event, Options as XmlOptions};
use gridcraft_core::{CellRef, MAX_COLS, MAX_ROWS, RangeRef, Value};
use gridcraft_model::{Cell, Sheet, Workbook};

use super::cell::{Budget, Counts, Piece, RowCx, row_pieces, shift_cell};
use super::xml::{Capture, count};
use crate::read::SheetNames;
use crate::{IoError, ReadReport};

/// Most sheets in one document.
pub(super) const MAX_SHEETS: usize = 1024;

/// What a captured subtree is, by the element that opened it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keep {
    /// `table:table-row`.
    Row,
    /// `table:named-expressions`.
    Named,
    /// `table:database-ranges`.
    Database,
    /// `table:content-validations`.
    Validations,
    /// `calcext:conditional-formats`.
    Conditional,
}

/// The sheet being read.
struct SheetState {
    sheet: Sheet,
    /// The next row to fill, 0-based.
    row: u32,
}

/// The reader's state over the whole document.
pub(super) struct Reader<'a> {
    /// The workbook's sheet names, in order (`finals[i]` names sheet `i`).
    finals: &'a [String],
    /// The document's own names of the sheets, for references.
    sheets: &'a super::SheetMap,
    pub(super) wb: Workbook,
    pub(super) report: ReadReport,
    counts: Counts,
    budget: Budget,
    stack: Vec<String>,
    capture: Option<(Keep, Capture)>,
    sheet: Option<SheetState>,
}

impl<'a> Reader<'a> {
    pub(super) fn new(finals: &'a [String], sheets: &'a super::SheetMap) -> Reader<'a> {
        let mut wb = Workbook::new();
        wb.sheets.clear();
        Reader {
            finals,
            sheets,
            wb,
            report: ReadReport::default(),
            counts: Counts::default(),
            budget: Budget::default(),
            stack: Vec::new(),
            capture: None,
            sheet: None,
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
            None if name == "table:table" && in_spreadsheet => self.open_sheet()?,
            None => {}
        }
        self.stack.push(name.to_string());
        Ok(())
    }

    /// The kind of subtree an element starts, when it is one this reader keeps.
    fn keep(&self, name: &str) -> Option<Keep> {
        match name {
            "table:table-row" if self.sheet.is_some() => Some(Keep::Row),
            "table:named-expressions" => Some(Keep::Named),
            "table:database-ranges" => Some(Keep::Database),
            "table:content-validations" => Some(Keep::Validations),
            "calcext:conditional-formats" if self.sheet.is_some() => Some(Keep::Conditional),
            _ => None,
        }
    }

    fn open_sheet(&mut self) -> Result<(), IoError> {
        let index = self.wb.sheets.len();
        if index >= MAX_SHEETS {
            return Err(IoError::TooLarge(format!("more than {MAX_SHEETS} sheets")));
        }
        let name = self.finals.get(index).cloned().unwrap_or_default();
        self.sheet = Some(SheetState { sheet: Sheet::new(name), row: 0 });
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
        if name == "table:table" {
            self.close_sheet();
        }
        Ok(())
    }

    fn close_sheet(&mut self) {
        if let Some(state) = self.sheet.take() {
            self.wb.sheets.push(Arc::new(state.sheet));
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
            Keep::Named | Keep::Database | Keep::Validations | Keep::Conditional => {
                self.counts.unread_blocks += 1;
                Ok(())
            }
        }
    }

    /// One `table:table-row`: its cells, placed at the sheet's next row and copied for each repeat
    /// of the row. A blank row only moves the sheet's next row; content past the last row is an error.
    fn row(&mut self, el: &El) -> Result<(), IoError> {
        let Some(state) = self.sheet.as_mut() else { return Ok(()) };
        let repeat = count(el, "table:number-rows-repeated")?;
        let first = state.row;
        let end = first.saturating_add(repeat);
        let mut cx = RowCx { map: self.sheets, wb: &mut self.wb.styles, counts: &mut self.counts, budget: &mut self.budget };
        let pieces = row_pieces(el, &mut cx)?;
        if pieces.is_empty() {
            state.row = end.min(MAX_ROWS);
            return Ok(());
        }
        if end > MAX_ROWS {
            return Err(IoError::TooLarge(format!("content in a row past row {MAX_ROWS}")));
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

/// Puts one piece of a row at `row` (the row `shift` below the first copy of the row).
fn place(state: &mut SheetState, row: u32, piece: &Piece, shift: u32, budget: &mut Budget) -> Result<(), IoError> {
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
    if let Some(cell) = &piece.cell {
        let mut cell = shift_cell(cell, shift, 0);
        if let (Some(f), Some((cols, rows))) = (cell.formula.as_deref().cloned(), piece.matrix) {
            let mut f = f;
            let end = CellRef::new(row.saturating_add(rows - 1), piece.col.saturating_add(cols - 1));
            f.array = Some(RangeRef::new(CellRef::new(row, piece.col), end));
            cell.formula = Some(Arc::new(f));
        }
        budget.cells += 1;
        if budget.cells > super::MAX_CELLS {
            return Err(IoError::TooLarge(format!("more than {} cells with content", super::MAX_CELLS)));
        }
        // Every copy of a repeated cell counts, though the copies share their text.
        budget.placed_text = budget.placed_text.saturating_add(stored_text(&cell));
        if budget.placed_text > super::MAX_TEXT {
            return Err(IoError::TooLarge(format!("the spreadsheet's text is longer than {} bytes", super::MAX_TEXT)));
        }
        state.sheet.set_cell(CellRef::new(row, piece.col), cell);
    }
    Ok(())
}

/// The sheet names of a `content.xml` in order, as the document has them.
pub(super) fn sheet_names(content: &[u8]) -> Result<Vec<String>, IoError> {
    let canonical = Canonical::new(craft_odf::NAMESPACES);
    let xml = XmlOptions { doctype: Doctype::Reject, ..XmlOptions::canonical(&canonical).strict() };
    let text = craft_xml::to_utf8(content);
    let mut events = xml.events(&text);
    let mut stack: Vec<String> = Vec::new();
    let mut names = Vec::new();
    while let Some(event) = events.next().map_err(xml_error)? {
        match event {
            Event::Start { name, attrs } => {
                if name == "table:table" && stack.last().map(String::as_str) == Some("office:spreadsheet") {
                    let n = attrs.iter().find(|(k, _)| k == "table:name").map(|(_, v)| v.clone()).unwrap_or_default();
                    names.push(n);
                }
                stack.push(name);
            }
            Event::End { .. } => {
                stack.pop();
            }
            _ => {}
        }
    }
    Ok(names)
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
        if c.unread_blocks > 0 {
            self.report.warn(format!("{} named expressions, database ranges, validations or conditional formats were not read.", c.unread_blocks));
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
fn stored_text(cell: &Cell) -> u64 {
    let value = match &cell.value {
        Value::Text(t) => t.len(),
        _ => 0,
    };
    let formula = cell.formula.as_deref().map_or(0, |f| f.text.len());
    (value as u64).saturating_add(formula as u64)
}
