//! The sheet filters and the tables, written as the database ranges of `table:database-ranges` the
//! way LibreOffice keeps them. A sheet's AutoFilter is the anonymous range `__Anonymous_Sheet_DB__N`
//! of sheet N; a table is a range under its own name, with its header and totals rows. The filter
//! spelling is the one LibreOffice reads (see `ods::database`, which reads it back).
//!
//! LibreOffice cannot read an alternative (an "or" of conditions) beside a condition on another
//! column: it keeps the condition and drops the alternative. So such a column is left out when
//! another column is filtered too, and that loss is reported. The rows the filter hid stay hidden,
//! because their `table:visibility` is written on their own.

use craft_xml::esc_attr;
use gridcraft_core::RangeRef;
use gridcraft_model::{Color, FilterCriterion, NoButton, Sheet, Workbook};

use super::Ctx;
use super::Losses;

const ALTERNATIVES_BESIDE_OTHERS: &str = "filters with alternatives over several columns";
const SOME_BUTTONS: &str = "filters without a button in some columns";

/// The `table:database-ranges` of the workbook, or nothing when no sheet has a filter or a table.
pub(super) fn ranges(ctx: &mut Ctx, wb: &Workbook) -> String {
    let mut out = String::new();
    for (index, sheet) in wb.sheets.iter().enumerate() {
        if let Some(af) = &sheet.autofilter {
            let filter = filter(&af.criteria, &mut ctx.losses);
            let flags = Flags { buttons: buttons(af.range, &af.no_button, &mut ctx.losses), header: true, footer: false };
            out.push_str(&range(&format!("__Anonymous_Sheet_DB__{index}"), sheet, af.range, flags, filter.as_deref()));
        }
        for table in &sheet.tables {
            let filter = filter(&table.filter, &mut ctx.losses);
            let shown = table.filter_button && buttons(table.range, &table.no_buttons(), &mut ctx.losses);
            let flags = Flags { buttons: shown, header: table.header_row, footer: table.totals_row };
            out.push_str(&range(&table.name, sheet, table.range, flags, filter.as_deref()));
        }
    }
    if out.is_empty() { String::new() } else { format!("<table:database-ranges>{out}</table:database-ranges>") }
}

/// Whether the filter over `cells` shows its buttons. A database range has all of them or none, so that some columns have
/// none is a loss.
fn buttons(cells: RangeRef, no_button: &[(u32, NoButton)], losses: &mut Losses) -> bool {
    let without = no_button.iter().filter(|(offset, _)| *offset < cells.width()).count();
    if without == 0 {
        return true;
    }
    let shown = without < cells.width() as usize;
    if shown {
        losses.features.insert(SOME_BUTTONS);
    }
    shown
}

/// What a database range says of its rows besides its address.
#[derive(Clone, Copy)]
struct Flags {
    buttons: bool,
    header: bool,
    footer: bool,
}

/// One `table:database-range` with its filter.
fn range(name: &str, sheet: &Sheet, cells: RangeRef, flags: Flags, filter: Option<&str>) -> String {
    let sheet_name = sheet_ref(&sheet.name);
    let target = format!("{sheet_name}.{}:{sheet_name}.{}", cells.start.a1(), cells.end.a1());
    let mut attrs = format!(
        " table:name=\"{}\" table:target-range-address=\"{}\" table:display-filter-buttons=\"{}\"",
        esc_attr(name),
        esc_attr(&target),
        flags.buttons
    );
    if !flags.header {
        attrs.push_str(" table:contains-header=\"false\"");
    }
    if flags.footer {
        attrs.push_str(" calcext:contains-footer=\"true\"");
    }
    match filter {
        Some(f) => format!("<table:database-range{attrs}>{f}</table:database-range>"),
        None => format!("<table:database-range{attrs}/>"),
    }
}

/// A sheet name as a cell address names it: bare when it is plain, in quotes otherwise.
pub(super) fn sheet_ref(name: &str) -> String {
    if name.chars().all(|c| c.is_alphanumeric() || c == '_') { name.to_string() } else { format!("'{}'", name.replace('\'', "''")) }
}

/// One column's conditions: its field, the conditions as XML, and whether they are alternatives
/// (joined by or) rather than all of them holding (joined by and).
struct Column {
    conds: Vec<String>,
    alternatives: bool,
}

/// The `table:filter` of the column criteria, or `None` when none of them can be written.
fn filter(criteria: &[(u32, FilterCriterion)], losses: &mut Losses) -> Option<String> {
    let columns: Vec<Column> = criteria.iter().filter_map(|(field, c)| column(*field, c, losses)).collect();
    match columns.as_slice() {
        [] => None,
        [only] => {
            let group = if only.alternatives { "table:filter-or" } else { "table:filter-and" };
            Some(format!("<table:filter><{group}>{}</{group}></table:filter>", only.conds.concat()))
        }
        _ => {
            let mut conds = String::new();
            for c in &columns {
                if c.alternatives {
                    losses.features.insert(ALTERNATIVES_BESIDE_OTHERS);
                } else {
                    conds.push_str(&c.conds.concat());
                }
            }
            (!conds.is_empty()).then(|| format!("<table:filter><table:filter-and>{conds}</table:filter-and></table:filter>"))
        }
    }
}

/// The conditions one column's criterion states, or `None` when the file cannot say it (the loss is
/// recorded in `losses`).
fn column(field: u32, criterion: &FilterCriterion, losses: &mut Losses) -> Option<Column> {
    match criterion {
        FilterCriterion::Values { values, blanks, dates, .. } => {
            if !dates.is_empty() {
                losses.features.insert("filters by date groups");
            }
            values_column(field, values, *blanks, losses)
        }
        FilterCriterion::Custom { a, b, and } => {
            let first = comparison(field, a, losses)?;
            match b {
                None => Some(Column { conds: vec![first], alternatives: false }),
                Some(b) => Some(Column { conds: vec![first, comparison(field, b, losses)?], alternatives: !and }),
            }
        }
        FilterCriterion::Top10 { bottom, percent, count } => {
            let op = match (bottom, percent) {
                (false, false) => "top values",
                (true, false) => "bottom values",
                (false, true) => "top percent",
                (true, true) => "bottom percent",
            };
            let cond = format!(
                r#"<table:filter-condition table:field-number="{field}" table:value="{count}" table:operator="{op}" table:data-type="number"/>"#
            );
            Some(Column { conds: vec![cond], alternatives: false })
        }
        FilterCriterion::FillColor(color) => colour_column(field, color, "background-color", losses),
        FilterCriterion::FontColor(_) => {
            losses.features.insert("font colour filters");
            None
        }
        FilterCriterion::Dynamic { .. } => {
            losses.features.insert("dynamic date filters");
            None
        }
        FilterCriterion::AboveAverage(_) => {
            losses.features.insert("average filters");
            None
        }
        FilterCriterion::Icon { .. } => {
            losses.features.insert("icon filters");
            None
        }
    }
}

/// A value list: an "=" whose set items are the values, and an "empty" for blanks. A list of one
/// value and no blanks is a single condition; an empty selection shows nothing and is not written.
fn values_column(field: u32, values: &[String], blanks: bool, losses: &mut Losses) -> Option<Column> {
    if values.is_empty() && !blanks {
        losses.features.insert("filters that show no rows");
        return None;
    }
    let mut conds = Vec::new();
    if let Some(first) = values.first() {
        let items: String = values.iter().map(|v| format!(r#"<table:filter-set-item table:value="{}"/>"#, esc_attr(v))).collect();
        conds.push(format!(
            r#"<table:filter-condition table:field-number="{field}" table:value="{}" table:operator="=">{items}</table:filter-condition>"#,
            esc_attr(first)
        ));
    }
    if blanks {
        // LibreOffice's own spelling of the empty condition, value included.
        conds.push(format!(
            r#"<table:filter-condition table:field-number="{field}" table:value="66" table:operator="empty" table:data-type="number"/>"#
        ));
    }
    let alternatives = values.len() + usize::from(blanks) > 1;
    Some(Column { conds, alternatives })
}

/// A background-colour condition. Automatic and theme colours have no spelling in the file.
fn colour_column(field: u32, color: &Color, kind: &str, losses: &mut Losses) -> Option<Column> {
    let Color::Rgb(rgb) = color else {
        losses.features.insert("colour filters with automatic or theme colours");
        return None;
    };
    let cond =
        format!(r##"<table:filter-condition loext:data-type="{kind}" table:value="#{rgb:06x}" table:operator="=" table:field-number="{field}"/>"##);
    Some(Column { conds: vec![cond], alternatives: false })
}

/// One comparison of a custom filter, in LibreOffice's spelling. A pair of comparisons that has no
/// spelling is not written.
fn comparison(field: u32, (op, value): &(String, String), losses: &mut Losses) -> Option<String> {
    let wild = value.contains(['*', '?']);
    let spelling = match op.as_str() {
        "=" if wild => "match",
        "=" => "=",
        "<>" if wild => "!match",
        "<>" => "!=",
        ">" => ">",
        ">=" => ">=",
        "<" => "<",
        "<=" => "<=",
        "contains" => "contains",
        "beginsWith" => "begins-with",
        "endsWith" => "ends-with",
        _ => {
            losses.features.insert("filter conditions ODS cannot say");
            return None;
        }
    };
    // The operator is an attribute too: a "<" in it must be escaped like the value is.
    Some(format!(
        r#"<table:filter-condition table:field-number="{field}" table:value="{}" table:operator="{}"/>"#,
        esc_attr(value),
        esc_attr(spelling)
    ))
}
