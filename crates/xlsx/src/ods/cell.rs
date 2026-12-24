//! The cells of one `table:table-row`: values, formulas, merges and text, with repeated columns
//! expanded and bounded by the grid and the read's budget.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use craft_xml::El;
use gridcraft_core::{MAX_COLS, Value};
use gridcraft_formula::Expr;
use gridcraft_model::{Cell, Comment, Formula, Hyperlink, NumFmt, RichRun, RichText, StyleId, StyleTable};

use super::content::{is_blank, stored_text};
use super::formula::{self, Refused};
use super::styles::CellStyles;
use super::xml::{attr, count, displayed_runs, displayed_text};
use super::{MAX_CELL_TEXT, MAX_TEXT, SheetMap};
use crate::IoError;

/// Warnings the read counts and reports once.
#[derive(Default)]
pub(super) struct Counts {
    /// Formulas that refer to another document; their saved results are kept.
    pub(super) external: u64,
    /// Formulas the engine does not read; their saved results are kept.
    pub(super) refused: u64,
    /// Values with no readable result, shown as their text.
    pub(super) unavailable: u64,
    /// Named expressions, database ranges and validations: not read yet.
    pub(super) unread_blocks: u64,
    /// Conditional formats, or a part of one, that are not read.
    pub(super) unread_conditional: u64,
    /// Ranges of conditional formats not read: past the limit of one format, or not a cell range.
    pub(super) unread_conditional_ranges: u64,
    /// Row or column sizes past the line limit, not kept.
    pub(super) lines_left_out: bool,
    /// Hyperlinks not kept: a second link in a cell, or a location GridCraft cannot read.
    pub(super) links_unread: u64,
    /// Sparklines, or parts of a sparkline group, that are not read.
    pub(super) unread_sparklines: u64,
    /// Sparkline groups with a date axis, which the file does not say the cells of.
    pub(super) sparkline_settings: u64,
    /// AutoFilters whose filter buttons the file hides: they are shown here and in a saved copy.
    pub(super) hidden_buttons: u64,
}

/// What the read has taken in and stored so far, against the limits.
#[derive(Default)]
pub(super) struct Budget {
    pub(super) cells: u64,
    pub(super) merges: u64,
    /// The text read from the document, each cell once.
    pub(super) text: u64,
    /// The text of the cells placed, every copy of a repeated cell counted.
    pub(super) placed_text: u64,
    /// Rows and columns whose size, visibility or outline level is stored.
    pub(super) lines: u64,
    /// Cells set on a validation and kept for it, up to the limit.
    pub(super) validated: u64,
    /// Cells set on a validation past the limit, which are not kept.
    pub(super) validated_dropped: u64,
    /// Blank cells that state a style of their own, counted apart from the cells with content.
    pub(super) blank_styled: u64,
    /// Blank styled cells past the limit, which are not kept.
    pub(super) blank_dropped: u64,
    /// Pieces placed, each once on every row it repeats on, over the whole read.
    pub(super) placements: u64,
    /// Sparklines kept so far, over all sheets.
    pub(super) sparklines: u64,
}

/// The borrows a row's cells need.
pub(super) struct RowCx<'c> {
    pub(super) map: &'c SheetMap,
    pub(super) wb: &'c mut StyleTable,
    pub(super) styles: &'c mut CellStyles,
    pub(super) counts: &'c mut Counts,
    pub(super) budget: &'c mut Budget,
    /// The default cell style of each column (its start, its end and the style), by start.
    pub(super) col_defaults: &'c BTreeMap<u32, (u32, String)>,
    /// The default cell style of the row, when its `table:table-row` states one.
    pub(super) row_default: Option<&'c str>,
    /// How many days after 1899-12-30 the workbook counts its dates from.
    pub(super) counts_from: f64,
}

/// One cell of a row, at its column, with its spans. `cell` is `None` for a merged cell with no
/// content, which still merges.
pub(super) struct Piece {
    /// The validation the cell is under (`table:content-validation-name`), by its name.
    pub(super) validation: Option<String>,
    pub(super) col: u32,
    pub(super) cols_span: u32,
    pub(super) rows_span: u32,
    /// The size of a matrix formula this cell holds, in columns and rows.
    pub(super) matrix: Option<(u32, u32)>,
    pub(super) cell: Option<Cell>,
    /// The note of the cell, when it has one.
    pub(super) note: Option<Comment>,
    /// The hyperlink of the cell, when it has one.
    pub(super) link: Option<Hyperlink>,
    /// How many consecutive columns the piece stands for, from `col`. A run of blank cells is one piece
    /// for all its copies; every other piece is one cell.
    pub(super) copies: u32,
}

/// A run of empty cells of a row that no piece holds.
pub(super) struct Empty {
    pub(super) cols: Range<u32>,
    /// Whether the cells state the file's own style. Those that state none take the style of the row or the column.
    pub(super) plain: bool,
}

/// The pieces of a row, repeated columns included, and its empty cells. A cell with content, a merge, a note or a link
/// past the last column cannot be kept: content and merges are an error, blank padding is left out.
/// The row's text is limited before its copies are made, so a repeated cell cannot multiply it.
pub(super) fn row_pieces(row: &El, cx: &mut RowCx<'_>) -> Result<(Vec<Piece>, Vec<Empty>), IoError> {
    let mut out = Vec::new();
    let mut empty: Vec<Empty> = Vec::new();
    let mut col: u32 = 0;
    let mut row_text: u64 = 0;
    for el in row.elements() {
        let covered = el.name == "table:covered-table-cell";
        if !covered && el.name != "table:table-cell" {
            continue;
        }
        let repeat = count(el, "table:number-columns-repeated")?;
        let cols_span = count(el, "table:number-columns-spanned")?;
        let rows_span = count(el, "table:number-rows-spanned")?;
        let template = read_cell(el, covered, col, cx)?;
        if template.is_none() && col < MAX_COLS {
            let cols = col..col.saturating_add(repeat).min(MAX_COLS);
            empty.push(Empty { cols, plain: attr(el, "table:style-name")?.is_some() });
        }
        let matrix = matrix_size(el)?;
        let merged = !covered && (cols_span > 1 || rows_span > 1);
        let note = if covered { None } else { annotation(el)? };
        let validation = if covered { None } else { attr(el, "table:content-validation-name")?.map(str::to_string) };
        let link = if covered { None } else { hyperlink(el, cx) };
        if template.is_some() || merged || note.is_some() || link.is_some() || validation.is_some() {
            if !merged && note.is_none() && link.is_none() && template.as_ref().is_none_or(is_blank) {
                // A run of blank cells is one piece: its copies are placed within the read's limits, not one by one.
                // Past the last column there is nothing to lose: a file can have more columns than a sheet has here.
                let copies = repeat.min(MAX_COLS.saturating_sub(col));
                if copies > 0 {
                    out.push(Piece { validation, col, cols_span: 1, rows_span: 1, matrix: None, cell: template, note: None, link: None, copies });
                }
            } else {
                let per_copy = template.as_ref().map_or(0, stored_text).saturating_add(extra_text(note.as_ref(), link.as_ref()));
                for k in 0..repeat {
                    let at = col.saturating_add(k);
                    let last = at.saturating_add(cols_span.max(1) - 1);
                    if at >= MAX_COLS || (merged && last >= MAX_COLS) {
                        if template.is_some() || merged {
                            return Err(IoError::TooLarge(format!("cell content or a merge past column {MAX_COLS}")));
                        }
                        break;
                    }
                    row_text = row_text.saturating_add(per_copy);
                    if row_text > MAX_TEXT {
                        return Err(IoError::TooLarge(format!("the spreadsheet's text is longer than {MAX_TEXT} bytes")));
                    }
                    let cell = template.as_ref().map(|t| shift_cell(t, 0, k));
                    let (cols_span, rows_span) = if merged { (cols_span, rows_span) } else { (1, 1) };
                    // A matrix formula is set in its anchor cell only; the copies are not matrices.
                    let matrix = if k == 0 { matrix } else { None };
                    out.push(Piece {
                        validation: validation.clone(),
                        col: at,
                        cols_span,
                        rows_span,
                        matrix,
                        cell,
                        note: note.clone(),
                        link: link.clone(),
                        copies: 1,
                    });
                }
            }
        }
        col = col.saturating_add(repeat);
    }
    Ok((out, empty))
}

/// The text a note and a hyperlink add to the spreadsheet, in bytes.
pub(super) fn extra_text(note: Option<&Comment>, link: Option<&Hyperlink>) -> u64 {
    let note = note.map_or(0, |c| c.text.len().saturating_add(c.author.len()));
    let link = link.map_or(0, |h| h.target.len());
    (note as u64).saturating_add(link as u64)
}

/// The note of a cell: its `office:annotation`. Its paragraphs are joined by new lines, and its
/// author is the `dc:creator`. `office:display` says whether the note is shown.
fn annotation(el: &El) -> Result<Option<Comment>, IoError> {
    let Some(ann) = el.elements().find(|e| e.name == "office:annotation") else { return Ok(None) };
    let mut text = String::new();
    for (i, p) in ann.elements().filter(|e| e.name == "text:p").enumerate() {
        let (paragraph, _) = displayed_text(p, MAX_CELL_TEXT)?;
        if i > 0 {
            text.push('\n');
        }
        text.push_str(&paragraph);
        if text.len() > MAX_CELL_TEXT {
            return Err(IoError::TooLarge(format!("a note is longer than {MAX_CELL_TEXT} bytes")));
        }
    }
    let author = ann.elements().find(|e| e.name == "dc:creator").map(|e| e.deep_text()).unwrap_or_default();
    // The date of the note's last change, as the file writes it (an ISO date and time).
    let dates =
        ann.elements().find(|e| e.name == "dc:date").map(|e| e.deep_text().trim().to_string()).filter(|d| !d.is_empty()).into_iter().collect();
    Ok(Some(Comment {
        uid: Default::default(),
        author,
        text,
        replies: vec![],
        other_threads: vec![],
        threaded: false,
        resolved: false,
        visible: attr(ann, "office:display")? == Some("true"),
        dates,
        note_box: None,
        preserved_note_text: None,
    }))
}

/// The `xlink:href` of each `text:a` in a cell's text, in document order. A note's own links and
/// the links of a drawing in the cell are not the cell's.
fn links(el: &El) -> Vec<&str> {
    let mut out = Vec::new();
    let mut stack: Vec<&El> = vec![el];
    while let Some(e) = stack.pop() {
        if let Some(href) = (e.name == "text:a").then(|| e.attr("xlink:href")).flatten() {
            out.push(href);
        }
        let mut children: Vec<&El> = e.elements().filter(|c| c.name != "office:annotation" && !c.name.starts_with("draw:")).collect();
        children.reverse();
        stack.extend(children);
    }
    out
}

/// The hyperlink of a cell: its first link. A location (`#Sheet2.A1`) becomes the engine's form
/// (`Sheet2!A1`); a link to another file or to the web is external. Further links, and a location
/// that cannot be read, are counted.
fn hyperlink(el: &El, cx: &mut RowCx<'_>) -> Option<Hyperlink> {
    let hrefs = links(el);
    cx.counts.links_unread = cx.counts.links_unread.saturating_add(hrefs.len().saturating_sub(1) as u64);
    let href = *hrefs.first()?;
    if let Some(location) = href.strip_prefix('#') {
        return match formula::translate(&format!("of:=[{location}]"), cx.map) {
            Ok(expr) => Some(Hyperlink { target: gridcraft_formula::print(&expr), tooltip: None, external: false, auto_pasted: false }),
            Err(_) => {
                cx.counts.links_unread = cx.counts.links_unread.saturating_add(1);
                None
            }
        };
    }
    Some(Hyperlink { target: href.to_string(), tooltip: None, external: true, auto_pasted: false })
}

/// A copy of a cell `rows` rows down and `cols` columns right: a formula moves with it.
pub(super) fn shift_cell(cell: &Cell, rows: u32, cols: u32) -> Cell {
    let mut out = cell.clone();
    if rows == 0 && cols == 0 {
        return out;
    }
    if let Some(f) = cell.formula.as_deref() {
        out.formula = Some(Arc::new(shifted(f, rows, cols)));
    }
    out
}

/// A formula moved by the given rows and columns: its relative references move with it.
fn shifted(f: &Formula, rows: u32, cols: u32) -> Formula {
    let Some(expr) = f.expr.as_deref() else { return f.clone() };
    let moved: Expr = gridcraft_formula::adjust::shift_relative(expr.clone(), i64::from(rows), i64::from(cols));
    let mut out = Formula::from_expr(moved);
    out.array = f.array;
    out
}

/// One cell element as a cell, or `None` when it holds nothing the grid keeps: no value, text or
/// formula. A covered cell with content is kept, as the grid shows it.
fn read_cell(el: &El, covered: bool, col: u32, cx: &mut RowCx<'_>) -> Result<Option<Cell>, IoError> {
    let value_type =
        if attr(el, "calcext:value-type")? == Some("error") { Some(ValueType::Error) } else { attr(el, "office:value-type")?.and_then(value_type) };
    let key = match value_type {
        Some(ValueType::Boolean) => "office:boolean-value",
        Some(ValueType::Date) => "office:date-value",
        Some(ValueType::Time) => "office:time-value",
        Some(ValueType::String) => "office:string-value",
        _ => "office:value",
    };
    let raw = attr(el, key)?.map(str::to_string);
    let (text, paragraphs, runs) = displayed_runs(el, MAX_CELL_TEXT)?;
    let formula_text = attr(el, "table:formula")?.map(str::to_string);
    let own_style = attr(el, "table:style-name")?.map(str::to_string);
    // Refused while the row is read, before the rest of it is: the text read so far, once per cell.
    let stored = raw.as_ref().map_or(0, String::len) + text.len() + formula_text.as_ref().map_or(0, String::len);
    cx.budget.text = cx.budget.text.saturating_add(stored as u64);
    if cx.budget.text > MAX_TEXT {
        return Err(IoError::TooLarge(format!("the spreadsheet's text is longer than {} bytes", MAX_TEXT)));
    }
    let has_content = raw.is_some() || !text.is_empty() || formula_text.is_some() || matches!(value_type, Some(t) if t != ValueType::Void);
    let own = own_style.is_some();
    if !has_content && !own {
        return Ok(None);
    }
    // A cell without a style of its own takes its column's default cell style.
    // The row's default comes before the column's: a row states its own style for its cells.
    let style_name =
        own_style.clone().or_else(|| cx.row_default.map(str::to_string)).or_else(|| column_default(cx.col_defaults, col).map(str::to_string));
    let src = craft_ods::Cell {
        value_type: value_type.map(to_ods),
        raw: raw.clone(),
        currency: attr(el, "office:currency")?.map(str::to_string),
        text: text.clone(),
        paragraphs,
        formula: formula_text.clone(),
        style: style_name.clone(),
        covered,
    };
    let formula = match formula_text.as_deref() {
        Some(f) => translate(f, cx),
        None => None,
    };
    // craft-ods has no value for an error cell: its displayed text is the error code.
    let cached = match value_type {
        _ if !has_content => Some(Value::Empty),
        Some(ValueType::Error) => Some(Value::Error(super::errors::shown(&text))),
        // The file states a date itself, and the workbook counts it from its own first day.
        Some(ValueType::Date) => src.value().map(map_value).map(|v| v.as_f64().map_or(v, |n| Value::Number(n - cx.counts_from))),
        _ => src.value().map(map_value),
    };
    let mut cell = match cached {
        Some(value) => Cell { value, formula, style: StyleId::DEFAULT, py: None, rich: None },
        None => {
            cx.counts.unavailable += 1;
            let shown = fallback_text(&text, raw.as_deref(), formula.is_some());
            Cell { value: Value::Text(Arc::from(shown)), formula, style: StyleId::DEFAULT, py: None, rich: None }
        }
    };
    // The formats of parts of a text: each styled span is a run in its own font, over the cell's font.
    if matches!(cell.value, Value::Text(_)) && runs.iter().any(|(style, _)| style.is_some()) {
        let cell_font = cx.styles.cell_font(style_name.as_deref());
        let parts = runs
            .into_iter()
            .map(|(style, text)| {
                let font = style.as_deref().and_then(|name| cx.styles.run_font(&cell_font, name)).filter(|f| *f != cell_font);
                RichRun { text, font }
            })
            .collect();
        cell.rich = RichText::from_runs(parts);
    }
    let base = cx.styles.id(style_name.as_deref(), cx.wb);
    cell.style = typed_style(base, value_type, raw.as_deref(), cx.wb);
    // A blank cell is a cell here only when it states a style of its own other than the default. The row's empty cells
    // say what the rest are (see `Empty`).
    if matches!(cell.value, Value::Empty) && cell.formula.is_none() && (!own || cell.style == StyleId::DEFAULT) {
        return Ok(None);
    }
    Ok(Some(cell))
}

/// The text a cell shows when its value cannot be read: its displayed text, else its raw value,
/// else a marker that tells a formula without a saved result from other unreadable values.
fn fallback_text(text: &str, raw: Option<&str>, formula: bool) -> String {
    if !text.is_empty() {
        text.to_string()
    } else if let Some(r) = raw {
        r.to_string()
    } else if formula {
        "[Unavailable ODS formula result]".to_string()
    } else {
        "[Unsupported ODS value]".to_string()
    }
}

/// The style of a typed value: its cell style, with the number format of its type when the cell
/// style states none.
fn typed_style(base: StyleId, value_type: Option<ValueType>, raw: Option<&str>, wb: &mut StyleTable) -> StyleId {
    let format = match value_type {
        Some(ValueType::Date) => {
            let with_time = raw.and_then(craft_ods::date_serial).is_some_and(|(_, time)| time);
            Some(if with_time { "yyyy-mm-dd hh:mm:ss.000" } else { "yyyy-mm-dd" })
        }
        Some(ValueType::Time) => Some("[h]:mm:ss.000"),
        Some(ValueType::Percentage) => Some("0.00%"),
        Some(ValueType::Currency) => Some("#,##0.00"),
        _ => None,
    };
    match format {
        Some(code) if wb.get(base).num_fmt.is_general() => wb.derive(base, |s| s.num_fmt = NumFmt::new(code)),
        _ => base,
    }
}

/// The default cell style of column `col`, when its `table:table-column` states one.
pub(super) fn column_default(defaults: &BTreeMap<u32, (u32, String)>, col: u32) -> Option<&str> {
    let (_, (end, name)) = defaults.range(..=col).next_back()?;
    (col < *end).then_some(name.as_str())
}

/// The formula of a cell as the engine reads it, or `None` (counted) when it is not read. A
/// formula is kept only when the engine spells it back, so the text it stores parses.
fn translate(text: &str, cx: &mut RowCx<'_>) -> Option<Arc<Formula>> {
    match formula::translate(text, cx.map) {
        Ok(expr) => {
            let f = Formula::from_expr(expr);
            if gridcraft_formula::parse(&f.text).is_ok() {
                return Some(Arc::new(f));
            }
            cx.counts.refused += 1;
            None
        }
        Err(Refused::External) => {
            cx.counts.external += 1;
            None
        }
        Err(Refused::Syntax) => {
            cx.counts.refused += 1;
            None
        }
    }
}

/// The size of a matrix formula (`number-matrix-columns-spanned`, `number-matrix-rows-spanned`),
/// in columns and rows, or `None` when the cell has none, or one that is no size: it is an ordinary formula then,
/// and the rest of the file opens, as it does in LibreOffice.
fn matrix_size(el: &El) -> Result<Option<(u32, u32)>, IoError> {
    let cols = attr(el, "table:number-matrix-columns-spanned")?;
    let rows = attr(el, "table:number-matrix-rows-spanned")?;
    if cols.is_none() && rows.is_none() {
        return Ok(None);
    }
    let size = |s: Option<&str>| s.map_or(Some(1), |v| v.trim().parse::<u32>().ok().filter(|n| *n >= 1));
    Ok(size(cols).zip(size(rows)))
}

/// The value types an `office:value-type` names (ODF 1.3 Part 3, 19.389), and `error`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ValueType {
    Float,
    Percentage,
    Currency,
    Date,
    Time,
    Boolean,
    String,
    Void,
    Error,
}

fn value_type(s: &str) -> Option<ValueType> {
    Some(match s {
        "float" => ValueType::Float,
        "percentage" => ValueType::Percentage,
        "currency" => ValueType::Currency,
        "date" => ValueType::Date,
        "time" => ValueType::Time,
        "boolean" => ValueType::Boolean,
        "string" => ValueType::String,
        "void" => ValueType::Void,
        _ => return None,
    })
}

fn to_ods(t: ValueType) -> craft_ods::ValueType {
    match t {
        ValueType::Float => craft_ods::ValueType::Float,
        ValueType::Percentage => craft_ods::ValueType::Percentage,
        ValueType::Currency => craft_ods::ValueType::Currency,
        ValueType::Date => craft_ods::ValueType::Date,
        ValueType::Time => craft_ods::ValueType::Time,
        ValueType::Boolean => craft_ods::ValueType::Boolean,
        ValueType::String => craft_ods::ValueType::String,
        ValueType::Void => craft_ods::ValueType::Void,
        ValueType::Error => craft_ods::ValueType::Error,
    }
}

/// A value the document holds, in the engine's terms.
fn map_value(v: craft_ods::Value) -> Value {
    match v {
        craft_ods::Value::Empty => Value::Empty,
        craft_ods::Value::Number(n) => Value::Number(n),
        craft_ods::Value::Text(s) => Value::Text(s),
        craft_ods::Value::Bool(b) => Value::Bool(b),
        craft_ods::Value::Error(e) => Value::Error(map_cell_error(e)),
    }
}

fn map_cell_error(e: craft_ods::CellError) -> gridcraft_core::CellError {
    use gridcraft_core::CellError as E;
    match e {
        craft_ods::CellError::Null => E::Null,
        craft_ods::CellError::Div0 => E::Div0,
        craft_ods::CellError::Value => E::Value,
        craft_ods::CellError::Ref => E::Ref,
        craft_ods::CellError::Name => E::Name,
        craft_ods::CellError::Num => E::Num,
        craft_ods::CellError::NA => E::NA,
        craft_ods::CellError::GettingData => E::GettingData,
        craft_ods::CellError::Spill => E::Spill,
        craft_ods::CellError::Calc => E::Calc,
        craft_ods::CellError::Blocked => E::Blocked,
        _ => E::Value,
    }
}
