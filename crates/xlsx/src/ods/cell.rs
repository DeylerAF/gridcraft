//! The cells of one `table:table-row`: values, formulas, merges and text, with repeated columns
//! expanded and bounded by the grid and the read's budget.

use std::sync::Arc;

use craft_xml::El;
use gridcraft_core::{CellError, MAX_COLS, Value};
use gridcraft_formula::Expr;
use gridcraft_model::{Cell, Formula, NumFmt, StyleId, StyleTable};

use super::formula::{self, Refused};
use super::styles::CellStyles;
use super::xml::{attr, count, displayed_text};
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
    /// Named expressions, database ranges, validations and conditional formats: not read yet.
    pub(super) unread_blocks: u64,
    /// Row or column sizes past the line limit, not kept.
    pub(super) lines_left_out: bool,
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
}

/// The borrows a row's cells need.
pub(super) struct RowCx<'c> {
    pub(super) map: &'c SheetMap,
    pub(super) wb: &'c mut StyleTable,
    pub(super) styles: &'c mut CellStyles,
    pub(super) counts: &'c mut Counts,
    pub(super) budget: &'c mut Budget,
}

/// One cell of a row, at its column, with its spans. `cell` is `None` for a merged cell with no
/// content, which still merges.
pub(super) struct Piece {
    pub(super) col: u32,
    pub(super) cols_span: u32,
    pub(super) rows_span: u32,
    /// The size of a matrix formula this cell holds, in columns and rows.
    pub(super) matrix: Option<(u32, u32)>,
    pub(super) cell: Option<Cell>,
}

/// The pieces of a row, repeated columns included. A cell with content, or a merge, past the
/// last column cannot be kept and is an error. Blank cells past the edge are left out.
pub(super) fn row_pieces(row: &El, cx: &mut RowCx<'_>) -> Result<Vec<Piece>, IoError> {
    let mut out = Vec::new();
    let mut col: u32 = 0;
    for el in row.elements() {
        let covered = el.name == "table:covered-table-cell";
        if !covered && el.name != "table:table-cell" {
            continue;
        }
        let repeat = count(el, "table:number-columns-repeated")?;
        let cols_span = count(el, "table:number-columns-spanned")?;
        let rows_span = count(el, "table:number-rows-spanned")?;
        let template = read_cell(el, covered, cx)?;
        let matrix = matrix_size(el)?;
        let merged = !covered && (cols_span > 1 || rows_span > 1);
        if template.is_some() || merged {
            for k in 0..repeat {
                let at = col.saturating_add(k);
                let last = at.saturating_add(cols_span.max(1) - 1);
                if at >= MAX_COLS || (merged && last >= MAX_COLS) {
                    return Err(IoError::TooLarge(format!("cell content or a merge past column {MAX_COLS}")));
                }
                let cell = template.as_ref().map(|t| shift_cell(t, 0, k));
                let (cols_span, rows_span) = if merged { (cols_span, rows_span) } else { (1, 1) };
                // A matrix formula is set in its anchor cell only; the copies are not matrices.
                let matrix = if k == 0 { matrix } else { None };
                out.push(Piece { col: at, cols_span, rows_span, matrix, cell });
            }
        }
        col = col.saturating_add(repeat);
    }
    Ok(out)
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
fn read_cell(el: &El, covered: bool, cx: &mut RowCx<'_>) -> Result<Option<Cell>, IoError> {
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
    let (text, paragraphs) = displayed_text(el, MAX_CELL_TEXT)?;
    let formula_text = attr(el, "table:formula")?.map(str::to_string);
    let style_name = attr(el, "table:style-name")?.map(str::to_string);
    // Refused while the row is read, before the rest of it is: the text read so far, once per cell.
    let stored = raw.as_ref().map_or(0, String::len) + text.len() + formula_text.as_ref().map_or(0, String::len);
    cx.budget.text = cx.budget.text.saturating_add(stored as u64);
    if cx.budget.text > MAX_TEXT {
        return Err(IoError::TooLarge(format!("the spreadsheet's text is longer than {} bytes", MAX_TEXT)));
    }
    let has_content = raw.is_some() || !text.is_empty() || formula_text.is_some() || matches!(value_type, Some(t) if t != ValueType::Void);
    if !has_content && style_name.is_none() {
        return Ok(None);
    }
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
        Some(ValueType::Error) => CellError::parse(text.trim()).map(Value::Error),
        _ => src.value().map(map_value),
    };
    let mut cell = match cached {
        Some(value) => Cell { value, formula, style: StyleId::DEFAULT, py: None },
        None => {
            cx.counts.unavailable += 1;
            let shown = fallback_text(&text, raw.as_deref(), formula.is_some());
            Cell { value: Value::Text(Arc::from(shown)), formula, style: StyleId::DEFAULT, py: None }
        }
    };
    if matches!(cell.value, Value::Empty) && cell.formula.is_none() {
        return Ok(None);
    }
    let base = cx.styles.id(style_name.as_deref(), cx.wb);
    cell.style = typed_style(base, value_type, raw.as_deref(), cx.wb);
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
/// in columns and rows, or `None` when the cell has none.
fn matrix_size(el: &El) -> Result<Option<(u32, u32)>, IoError> {
    let cols = attr(el, "table:number-matrix-columns-spanned")?;
    let rows = attr(el, "table:number-matrix-rows-spanned")?;
    if cols.is_none() && rows.is_none() {
        return Ok(None);
    }
    let n = |s: Option<&str>| -> Result<u32, IoError> {
        match s {
            None => Ok(1),
            Some(v) => v.parse::<u32>().ok().filter(|n| *n >= 1).ok_or_else(|| IoError::Format("invalid ODS matrix size".into())),
        }
    };
    Ok(Some((n(cols)?, n(rows)?)))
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
