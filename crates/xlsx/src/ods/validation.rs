//! Data validations of ODS files: the `table:content-validations` block read as the model's
//! validations, the cells each one is set on (`table:content-validation-name`), and the
//! rectangles those cells join into.
//!
//! A validation's formulas are relative to its base cell. The model keeps them relative to the
//! top-left cell of its first range, so they are moved by the distance between the two.

use std::collections::{BTreeMap, BTreeSet};

use craft_xml::El;
use gridcraft_core::{CellRef, MAX_COLS, MAX_ROWS, RangeRef};
use gridcraft_model::{CfOperator, ErrorStyle, Validation, ValidationKind};

use super::SheetMap;
use super::formula;
use super::xml::{attr, displayed_text};
use crate::IoError;

/// The most validation definitions one file may hold; the rest are counted and not read.
pub(super) const MAX_DEFINITIONS: usize = 100_000;
/// The most cells one file may set validations on; the rest are counted and not read.
pub(super) const MAX_VALIDATED_CELLS: u64 = 1_000_000;

/// One validation definition: the model's validation (without ranges) and its base cell.
pub(super) struct Definition {
    pub(super) validation: Validation,
    pub(super) base: CellRef,
}

/// The definitions of a `table:content-validations` element, by name. A definition that cannot be
/// read is counted in `unread` and left out; the names past `MAX_DEFINITIONS` are counted too.
pub(super) fn read_block(el: &El, sheets: &SheetMap, unread: &mut u64) -> Result<BTreeMap<String, Definition>, IoError> {
    let mut out = BTreeMap::new();
    for child in el.elements().filter(|c| c.name == "table:content-validation") {
        let Some(name) = attr(child, "table:name")?.map(str::to_string) else {
            *unread += 1;
            continue;
        };
        if out.len() >= MAX_DEFINITIONS {
            *unread += 1;
            continue;
        }
        match definition(child, sheets)? {
            Some(def) => {
                out.entry(name).or_insert(def);
            }
            None => *unread += 1,
        }
    }
    Ok(out)
}

/// The definition a `table:content-validation` states, or `None` when a part of it is not read.
fn definition(el: &El, sheets: &SheetMap) -> Result<Option<Definition>, IoError> {
    let Some(base) = attr(el, "table:base-cell-address")?.and_then(base_cell) else { return Ok(None) };
    let Some(condition) = attr(el, "table:condition")? else { return Ok(None) };
    let Some(cond) = parse_condition(condition, sheets) else { return Ok(None) };
    let (help_title, help_text, help_shown) = message(el, "table:help-message")?;
    let (error_title, error_text, error_style, error_shown) = error_message(el)?;
    let validation = Validation {
        kind: cond.kind,
        op: cond.op,
        f1: cond.f1,
        f2: cond.f2,
        allow_blank: attr(el, "table:allow-empty-cell")? == Some("true"),
        // ODS lists drop down unless the file says `none`.
        in_cell_dropdown: attr(el, "table:display-list")?.is_none_or(|v| v != "none"),
        input_title: help_title,
        input_message: help_text,
        show_input: help_shown,
        error_title,
        error_message: error_text,
        error_style,
        show_error: error_shown,
        ..Validation::default()
    };
    Ok(Some(Definition { validation, base }))
}

/// A base cell address (`Sheet.B2`, or `B2`) as a cell of the grid. The sheet part is not read:
/// the formulas are relative to the cell, and the sheet a file names there is not always the
/// sheet the validation sits on.
pub(super) fn base_cell(address: &str) -> Option<CellRef> {
    let cell = CellRef::parse(address.rsplit('.').next()?)?;
    (cell.row < MAX_ROWS && cell.col < MAX_COLS).then_some(cell)
}

/// What a condition states, with formulas as their A1 text relative to the base cell.
struct Condition {
    kind: ValidationKind,
    op: CfOperator,
    f1: String,
    f2: Option<String>,
}

/// The validation a `table:condition` states, when this reader spells it. An unread condition is
/// `None`; `of:true()` is no rule and reads as `Any`.
fn parse_condition(condition: &str, sheets: &SheetMap) -> Option<Condition> {
    let body = condition.trim().strip_prefix("of:")?;
    if body == "true()" {
        return Some(Condition { kind: ValidationKind::Any, op: CfOperator::Between, f1: String::new(), f2: None });
    }
    if let Some(inner) = body.strip_prefix("is-true-formula(").and_then(|s| s.strip_suffix(')')) {
        let f1 = expr_text(inner, sheets)?;
        return Some(Condition { kind: ValidationKind::Custom, op: CfOperator::Between, f1, f2: None });
    }
    if let Some(list) = body.strip_prefix("cell-content-is-in-list(").and_then(|s| s.strip_suffix(')')) {
        return list_condition(list, sheets);
    }
    if let Some(tail) = body.strip_prefix("cell-content-text-length") {
        let (op, f1, f2) = restriction(tail, sheets)?;
        return Some(Condition { kind: ValidationKind::TextLength, op, f1, f2 });
    }
    let (head, rest) = body.split_once(" and ")?;
    let kind = match head {
        "cell-content-is-whole-number()" => ValidationKind::Whole,
        "cell-content-is-decimal-number()" => ValidationKind::Decimal,
        "cell-content-is-date()" => ValidationKind::Date,
        "cell-content-is-time()" => ValidationKind::Time,
        _ => return None,
    };
    let (op, f1, f2) = restriction(rest.strip_prefix("cell-content")?, sheets)?;
    Some(Condition { kind, op, f1, f2 })
}

/// The comparison or range a condition states after its content name: `()>1`, `-is-between(1,2)`
/// or `-is-not-between(1,2)`.
fn restriction(tail: &str, sheets: &SheetMap) -> Option<(CfOperator, String, Option<String>)> {
    if let Some(comparison) = tail.strip_prefix("()") {
        let (op, value) = split_operator(comparison)?;
        return Some((op, expr_text(value, sheets)?, None));
    }
    let (op, args) = if let Some(args) = tail.strip_prefix("-is-between(") {
        (CfOperator::Between, args)
    } else {
        (CfOperator::NotBetween, tail.strip_prefix("-is-not-between(")?)
    };
    let args = args.strip_suffix(')')?;
    let (a, b) = args.split_once(',')?;
    Some((op, expr_text(a, sheets)?, Some(expr_text(b, sheets)?)))
}

/// The operator at the start of `text` and the value after it, longest operator first.
pub(super) fn split_operator(text: &str) -> Option<(CfOperator, &str)> {
    const OPERATORS: [(&str, CfOperator); 6] = [
        (">=", CfOperator::GreaterOrEqual),
        ("<=", CfOperator::LessOrEqual),
        ("!=", CfOperator::NotEqual),
        (">", CfOperator::Greater),
        ("<", CfOperator::Less),
        ("=", CfOperator::Equal),
    ];
    OPERATORS.iter().find_map(|(text_op, op)| text.strip_prefix(text_op).map(|value| (*op, value)))
}

/// A list condition: a range (`[.$A$2:.$A$4]`, kept as the model's `=` list source) or quoted items
/// (`"yes";"no"`, kept as the model's literal `"yes,no"`). Items with a comma or a quote are not read.
fn list_condition(list: &str, sheets: &SheetMap) -> Option<Condition> {
    let f1 = if list.starts_with('[') {
        format!("={}", expr_text(list, sheets)?)
    } else {
        let mut items = Vec::new();
        for item in list.split(';') {
            let inner = item.strip_prefix('"')?.strip_suffix('"')?;
            if inner.contains([',', '"']) {
                return None;
            }
            items.push(inner);
        }
        format!("\"{}\"", items.join(","))
    };
    Some(Condition { kind: ValidationKind::List, op: CfOperator::Between, f1, f2: None })
}

/// The A1 text of an OpenFormula expression, with the sheet names the workbook gives.
pub(super) fn expr_text(odf: &str, sheets: &SheetMap) -> Option<String> {
    let expr = formula::translate(&format!("of:={}", odf.trim()), sheets).ok()?;
    Some(gridcraft_formula::print(&expr))
}

/// The title, text and display flag of a message element (`table:help-message`).
fn message(el: &El, name: &str) -> Result<(String, String, bool), IoError> {
    let Some(message) = el.child(name) else { return Ok((String::new(), String::new(), false)) };
    let title = attr(message, "table:title")?.unwrap_or("").to_string();
    let (text, _) = displayed_text(message, MAX_MESSAGE)?;
    Ok((title, text, attr(message, "table:display")? != Some("false")))
}

/// The error message of a validation with its style (`table:message-type`).
fn error_message(el: &El) -> Result<(String, String, ErrorStyle, bool), IoError> {
    let (title, text, shown) = message(el, "table:error-message")?;
    let style = match el.child("table:error-message").map(|m| attr(m, "table:message-type")).transpose()?.flatten() {
        Some("warning") => ErrorStyle::Warning,
        Some("information") => ErrorStyle::Information,
        _ => ErrorStyle::Stop,
    };
    Ok((title, text, style, shown))
}

/// The most text of one validation message that is read.
const MAX_MESSAGE: usize = 32 * 1024;

/// Joins the cells one validation is set on into rectangles, row by row from the top-left one.
/// The first rectangle is the top-left-most, which is the anchor the formulas move to.
pub(super) fn rectangles(mut cells: Vec<CellRef>) -> Vec<RangeRef> {
    cells.sort_unstable_by_key(|c| (c.row, c.col));
    cells.dedup();
    let free: BTreeSet<(u32, u32)> = cells.iter().map(|c| (c.row, c.col)).collect();
    let mut taken = BTreeSet::new();
    let mut out = Vec::new();
    for &(row, col) in &free {
        if taken.contains(&(row, col)) {
            continue;
        }
        let open = |r: u32, c: u32| free.contains(&(r, c)) && !taken.contains(&(r, c));
        let mut right = col;
        while right + 1 < MAX_COLS && open(row, right + 1) {
            right += 1;
        }
        let mut bottom = row;
        'grow: while bottom + 1 < MAX_ROWS {
            for c in col..=right {
                if !open(bottom + 1, c) {
                    break 'grow;
                }
            }
            bottom += 1;
        }
        for r in row..=bottom {
            for c in col..=right {
                taken.insert((r, c));
            }
        }
        out.push(RangeRef::new(CellRef::new(row, col), CellRef::new(bottom, right)));
    }
    out
}

/// The A1 text of a formula moved by `(dr, dc)`. A literal list is not moved; a text that does not
/// parse is `None`, so its validation is left out.
pub(super) fn shift_text(text: &str, dr: i64, dc: i64) -> Option<String> {
    if text.is_empty() || text.starts_with('"') {
        return Some(text.to_string());
    }
    let (prefix, body) = match text.strip_prefix('=') {
        Some(body) => ("=", body),
        None => ("", text),
    };
    let expr = gridcraft_formula::parse(body).ok()?;
    let shifted = gridcraft_formula::adjust::shift_relative(expr, dr, dc);
    Some(format!("{prefix}{}", gridcraft_formula::print(&shifted)))
}

/// The validations a sheet gets from the cells each name is set on. A name with no definition, or
/// a definition whose formulas cannot be moved, is left out and counted in `unread`.
pub(super) fn sheet_validations(
    cells: BTreeMap<String, Vec<CellRef>>,
    definitions: &BTreeMap<String, Definition>,
    unread: &mut u64,
) -> Vec<Validation> {
    let mut out = Vec::new();
    for (name, set) in cells {
        let Some(def) = definitions.get(&name) else {
            *unread += 1;
            continue;
        };
        let ranges = rectangles(set);
        let Some(first) = ranges.first() else { continue };
        let (dr, dc) = (i64::from(first.start.row) - i64::from(def.base.row), i64::from(first.start.col) - i64::from(def.base.col));
        let f1 = shift_text(&def.validation.f1, dr, dc);
        let f2 = match def.validation.f2.as_deref() {
            Some(text) => shift_text(text, dr, dc).map(Some),
            None => Some(None),
        };
        let (Some(f1), Some(f2)) = (f1, f2) else {
            *unread += 1;
            continue;
        };
        let mut validation = def.validation.clone();
        validation.ranges = ranges;
        validation.f1 = f1;
        validation.f2 = f2;
        out.push(validation);
    }
    out
}
