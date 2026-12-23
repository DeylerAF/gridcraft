//! The data validations of a workbook as ODS writes them: the `table:content-validations` block
//! with one definition per validation, and the name each validated cell carries
//! (`table:content-validation-name`), blank cells included up to a limit.
//!
//! A definition's formulas are relative to its base cell, the top-left cell of the validation's
//! first range. The model keeps its formulas relative to that cell too, so they are written as
//! they are.

use std::collections::BTreeMap;

use craft_xml::esc_attr;
use gridcraft_core::{CellRef, RangeRef};
use gridcraft_model::{CfOperator, ErrorStyle, Sheet, Validation, ValidationKind, Workbook};

use super::Ctx;
use super::formula::{formula_text_unplaced, unknown_functions};
use super::text::inline_text;

/// The most blank cells the validations of one sheet are written on. A rule over a whole column
/// would otherwise write a cell for every row of the grid; past the limit the cells are left out
/// and the save says so.
pub(super) const MAX_BLANK_CELLS: usize = 100_000;

/// The most validations one sheet may carry in the file; the rest are left out and the save says so.
const MAX_PER_SHEET: usize = 1_000;

/// The name of a validation: the index of its sheet and its own index.
fn name(sheet: usize, index: usize) -> String {
    format!("val{sheet}_{index}")
}

/// The `table:content-validations` element of the workbook, or nothing when no validation can be
/// written. A validation with no spelling, or past the per-sheet limit, is left out and named.
pub(super) fn block(ctx: &mut Ctx, wb: &Workbook) -> String {
    let mut out = String::new();
    for (si, sheet) in wb.sheets.iter().enumerate() {
        // The cells the validations written on this sheet cover, in the order they are written.
        let mut claimed: Vec<RangeRef> = Vec::new();
        for (j, v) in sheet.validations.iter().enumerate() {
            let Some(first) = v.ranges.first() else { continue };
            if j >= MAX_PER_SHEET {
                ctx.losses.features.insert("data validations past the per-sheet limit");
                break;
            }
            if shares_anchor(v, &claimed) {
                ctx.losses.features.insert("data validations that share their top-left cell with another");
                continue;
            }
            match definition(&name(si, j), v, &sheet.name, first.start) {
                Some(xml) => {
                    out.push_str(&xml);
                    ctx.validations_written.insert((si, j));
                    // The functions of the formulas written are named by the save (see `Losses`).
                    for text in std::iter::once(&v.f1).chain(v.f2.as_ref()) {
                        if let Ok(expr) = gridcraft_formula::parse(text.trim()) {
                            unknown_functions(&expr, &mut ctx.losses.unknown_functions);
                        }
                    }
                    claimed.extend(v.ranges.iter().cloned());
                }
                None => {
                    ctx.losses.features.insert("data validations that have no OpenFormula spelling");
                }
            }
        }
    }
    if out.is_empty() { String::new() } else { format!("<table:content-validations>{out}</table:content-validations>") }
}

/// True when the validation's base cell (the top-left cell of its first range) is covered by an
/// earlier validation of the sheet, or a range of it starts above or left of the base. The file
/// names one validation per cell and reads the first named cell as the base, so such a validation
/// could not keep its formulas; it is left out and the save says so.
fn shares_anchor(v: &Validation, claimed: &[RangeRef]) -> bool {
    let Some(anchor) = v.ranges.first().map(|r| r.start) else { return true };
    claimed.iter().any(|r| r.contains(anchor)) || v.ranges.iter().any(|r| (r.start.row, r.start.col) < (anchor.row, anchor.col))
}

/// The `table:content-validation` element of one validation, or `None` when a part of it has no
/// OpenFormula spelling.
fn definition(name: &str, v: &Validation, sheet: &str, base: CellRef) -> Option<String> {
    let condition = condition(v)?;
    let mut attrs = format!(
        " table:name=\"{}\" table:condition=\"{}\" table:allow-empty-cell=\"{}\" table:base-cell-address=\"{}\"",
        esc_attr(name),
        esc_attr(&condition),
        v.allow_blank,
        esc_attr(&format!("{}.{}", sheet_ref(sheet), base.a1()))
    );
    if v.kind == ValidationKind::List {
        attrs.push_str(if v.in_cell_dropdown { " table:display-list=\"unsorted\"" } else { " table:display-list=\"none\"" });
    }
    let mut inner = String::new();
    if v.show_input || !v.input_title.is_empty() || !v.input_message.is_empty() {
        inner.push_str(&format!(
            "<table:help-message table:title=\"{}\" table:display=\"{}\"><text:p>{}</text:p></table:help-message>",
            esc_attr(&v.input_title),
            v.show_input,
            inline_text(&v.input_message)
        ));
    }
    if v.show_error || !v.error_title.is_empty() || !v.error_message.is_empty() {
        inner.push_str(&error_message(v));
    }
    Some(if inner.is_empty() {
        format!("<table:content-validation{attrs}/>")
    } else {
        format!("<table:content-validation{attrs}>{inner}</table:content-validation>")
    })
}

/// The `table:error-message` of a validation, with its message type.
fn error_message(v: &Validation) -> String {
    let style = match v.error_style {
        ErrorStyle::Stop => "stop",
        ErrorStyle::Warning => "warning",
        ErrorStyle::Information => "information",
    };
    format!(
        "<table:error-message table:message-type=\"{style}\" table:title=\"{}\" table:display=\"{}\"><text:p>{}</text:p></table:error-message>",
        esc_attr(&v.error_title),
        v.show_error,
        inline_text(&v.error_message)
    )
}

/// A sheet name as a base cell address names it: bare when it is a plain word, else quoted.
pub(super) fn sheet_ref(name: &str) -> String {
    if name.chars().all(|c| c.is_alphanumeric() || c == '_') { name.to_string() } else { format!("'{}'", name.replace('\'', "''")) }
}

/// The OpenFormula condition a validation is written with, as the reader spells it.
fn condition(v: &Validation) -> Option<String> {
    match v.kind {
        ValidationKind::Any => Some("of:true()".into()),
        ValidationKind::Custom => Some(format!("of:is-true-formula({})", body(&v.f1)?)),
        ValidationKind::List => list_condition(&v.f1),
        ValidationKind::TextLength => Some(format!("of:cell-content-text-length{}", restriction(v)?)),
        ValidationKind::Whole => typed("whole-number", v),
        ValidationKind::Decimal => typed("decimal-number", v),
        ValidationKind::Date => typed("date", v),
        ValidationKind::Time => typed("time", v),
    }
}

/// A condition on the content's type (`cell-content-is-date()`) and the restriction on its value.
fn typed(kind: &str, v: &Validation) -> Option<String> {
    Some(format!("of:cell-content-is-{kind}() and cell-content{}", restriction(v)?))
}

/// The list condition: quoted items for a literal list (`"a,b"` in the model), or the range the
/// model keeps after `=`. An item with a quote cannot be written.
fn list_condition(f1: &str) -> Option<String> {
    if let Some(items) = f1.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        if items.contains('"') {
            return None;
        }
        let quoted: Vec<String> = items.split(',').map(|item| format!("\"{item}\"")).collect();
        return Some(format!("of:cell-content-is-in-list({})", quoted.join(";")));
    }
    let range = f1.strip_prefix('=')?;
    Some(format!("of:cell-content-is-in-list({})", body(range)?))
}

/// The restriction of a condition on its content: `()>1`, or `-is-between(1,2)` (or not between).
fn restriction(v: &Validation) -> Option<String> {
    let a = body(&v.f1)?;
    let symbol = match v.op {
        CfOperator::Between | CfOperator::NotBetween => {
            let b = body(v.f2.as_deref()?)?;
            let word = if v.op == CfOperator::Between { "-is-between" } else { "-is-not-between" };
            return Some(format!("{word}({a},{b})"));
        }
        CfOperator::Equal => "=",
        CfOperator::NotEqual => "!=",
        CfOperator::Greater => ">",
        CfOperator::Less => "<",
        CfOperator::GreaterOrEqual => ">=",
        CfOperator::LessOrEqual => "<=",
    };
    Some(format!("(){symbol}{a}"))
}

/// The OpenFormula body of an A1 formula, without its `of:=` prefix. A formula that has no
/// spelling is `None`.
pub(super) fn body(a1: &str) -> Option<String> {
    let expr = gridcraft_formula::parse(a1.trim()).ok()?;
    formula_text_unplaced(&expr).ok()?.strip_prefix("of:=").map(str::to_string)
}

/// The validation name of each position of sheet `index` that carries one: the cells that hold
/// content, and blank positions inside the ranges of the validations written, up to
/// `MAX_BLANK_CELLS`. Past the limit the blank positions are left out and the save says so.
pub(super) fn cell_names(ctx: &mut Ctx, index: usize, sheet: &Sheet) -> BTreeMap<CellRef, String> {
    let written: Vec<(usize, &Validation)> =
        sheet.validations.iter().enumerate().filter(|(j, _)| ctx.validations_written.contains(&(index, *j))).collect();
    let mut out: BTreeMap<CellRef, String> = BTreeMap::new();
    let mut blank = 0usize;
    let mut exhausted = false;
    for (j, v) in &written {
        let label = name(index, *j);
        if blank >= MAX_BLANK_CELLS {
            exhausted = true;
            continue;
        }
        'ranges: for range in &v.ranges {
            for row in range.start.row..=range.end.row {
                for col in range.start.col..=range.end.col {
                    let at = CellRef::new(row, col);
                    if out.contains_key(&at) {
                        continue;
                    }
                    if sheet.cells.get(at).is_none() {
                        if blank >= MAX_BLANK_CELLS {
                            exhausted = true;
                            break 'ranges;
                        }
                        blank += 1;
                    }
                    out.insert(at, label.clone());
                }
            }
        }
    }
    if exhausted {
        // The cells that hold content are named even past the limit, from the cells themselves.
        for (at, _) in sheet.cells.iter() {
            if out.contains_key(&at) {
                continue;
            }
            if let Some((j, _)) = written.iter().find(|(_, v)| v.ranges.iter().any(|r| r.contains(at))) {
                out.insert(at, name(index, *j));
            }
        }
        ctx.losses.features.insert("validated blank cells past the save's limit (left without their validation)");
    }
    out
}
