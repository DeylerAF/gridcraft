//! The database ranges of `table:database-ranges`, read into the sheets' AutoFilters and the
//! workbook's tables. LibreOffice keeps both as database ranges: the AutoFilter of a sheet is its
//! anonymous `__Anonymous_Sheet_DB__N` range, and every other named range is a table. The filter
//! spelling read here is the one LibreOffice writes. A criterion the model cannot hold is left out
//! and counted, so the file opens with the rest of its filter.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use craft_xml::El;
use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::{AutoFilter, Color, FilterCriterion, Sheet, Table, TableColumn, TotalsFn, Workbook};

use super::SheetMap;
use super::xml::attr;
use crate::IoError;

/// The name LibreOffice gives the database range of a sheet's AutoFilter.
const ANONYMOUS_PREFIX: &str = "__Anonymous_Sheet_DB__";
/// Most database ranges read from one document; the rest are counted and left out.
const MAX_RANGES: usize = 10_000;
/// Most conditions read from one filter; the rest are counted and left out.
const MAX_CONDITIONS: usize = 1_000;
/// Most set items in one value list; a longer list leaves its column out rather than cutting it.
const MAX_SET_ITEMS: usize = 10_000;

/// One database range of the file, with its filter read.
pub(super) struct Range {
    name: String,
    /// The index of the sheet the range is on.
    sheet: usize,
    range: RangeRef,
    buttons: bool,
    header: bool,
    footer: bool,
    /// Column offset within the range → criterion.
    criteria: Vec<(u32, FilterCriterion)>,
}

/// The database ranges of a `table:database-ranges` element. A range that cannot be read is left
/// out and counted in `unread`.
pub(super) fn read_block(el: &El, sheets: &SheetMap, finals: &[String], unread: &mut u64) -> Result<Vec<Range>, IoError> {
    let mut out = Vec::new();
    for child in el.elements().filter(|c| c.name == "table:database-range") {
        if out.len() >= MAX_RANGES {
            *unread += 1;
            continue;
        }
        match range(child, sheets, finals, unread)? {
            Some(r) => out.push(r),
            None => *unread += 1,
        }
    }
    Ok(out)
}

/// One `table:database-range`, or `None` when its name, address or orientation is not read.
fn range(el: &El, sheets: &SheetMap, finals: &[String], unread: &mut u64) -> Result<Option<Range>, IoError> {
    if text(el, "table:orientation") == Some("column") {
        return Ok(None);
    }
    let Some(name) = attr(el, "table:name")? else { return Ok(None) };
    let Some(target) = attr(el, "table:target-range-address")? else { return Ok(None) };
    let Some((sheet, cells)) = address(target, sheets, finals) else { return Ok(None) };
    let width = cells.end.col.saturating_sub(cells.start.col).saturating_add(1);
    let criteria = el.elements().find(|c| c.name == "table:filter").map_or_else(Vec::new, |f| criteria(f, width, unread));
    Ok(Some(Range {
        name: name.to_string(),
        sheet,
        range: cells,
        buttons: flag(el, "table:display-filter-buttons", false)?,
        header: flag(el, "table:contains-header", true)?,
        footer: flag(el, "calcext:contains-footer", false)?,
        criteria,
    }))
}

/// The sheet and the cells of a `table:target-range-address`, such as `Sheet1.A1:Sheet1.C6` (a
/// name that needs quotes is `'My sheet'.A1`). Both ends must name the same sheet.
pub(super) fn address(text: &str, sheets: &SheetMap, finals: &[String]) -> Option<(usize, RangeRef)> {
    let (first, last) = text.rsplit_once(':').unwrap_or((text, text));
    let (sheet_a, cell_a) = first.rsplit_once('.')?;
    let (sheet_b, cell_b) = last.rsplit_once('.')?;
    if sheet_a != sheet_b {
        return None;
    }
    let final_name = sheets.final_name(&unquote(sheet_a))?;
    let sheet = finals.iter().position(|n| n == final_name)?;
    let (a, b) = (CellRef::parse(cell_a)?, CellRef::parse(cell_b)?);
    let start = CellRef::new(a.row.min(b.row), a.col.min(b.col));
    let end = CellRef::new(a.row.max(b.row), a.col.max(b.col));
    Some((sheet, RangeRef::new(start, end)))
}

/// A sheet name without the quotes a name that needs them has.
fn unquote(name: &str) -> String {
    match name.strip_prefix('\'').and_then(|n| n.strip_suffix('\'')) {
        Some(inner) => inner.replace("''", "'"),
        None => name.to_string(),
    }
}

/// The criteria of a `table:filter`, by column offset within a range of `width` columns. A
/// condition that cannot be read leaves its column out, and is counted in `unread`.
fn criteria(filter: &El, width: u32, unread: &mut u64) -> Vec<(u32, FilterCriterion)> {
    let top: Vec<&El> = filter.elements().collect();
    // One and/or group around the conditions. LibreOffice writes one group of either kind.
    let group = match top.as_slice() {
        [only] if is_group(&only.name) => Some(*only),
        _ => None,
    };
    let (and, members): (bool, Vec<&El>) = match group {
        Some(g) => (g.name == "table:filter-and", g.elements().collect()),
        None => (true, top),
    };
    let mut by_field: Vec<(u32, Vec<&El>)> = Vec::new();
    let mut count = 0usize;
    for m in members {
        let field = text(m, "table:field-number").and_then(|f| f.parse::<u32>().ok());
        match field {
            Some(f) if m.name == "table:filter-condition" && f < width && count < MAX_CONDITIONS => {
                count += 1;
                match by_field.iter_mut().find(|(g, _)| *g == f) {
                    Some((_, conds)) => conds.push(m),
                    None => by_field.push((f, vec![m])),
                }
            }
            _ => *unread += 1,
        }
    }
    // Columns joined by or cannot be held: the model joins columns by and.
    if !and && by_field.len() > 1 {
        *unread += by_field.iter().map(|(_, c)| c.len() as u64).sum::<u64>();
        return Vec::new();
    }
    let mut out = Vec::new();
    for (field, conds) in by_field {
        match field_criterion(&conds, and) {
            Some(c) => out.push((field, c)),
            None => *unread += 1,
        }
    }
    out
}

fn is_group(name: &str) -> bool {
    name == "table:filter-and" || name == "table:filter-or"
}

/// The criterion the conditions of one column state, joined by `and` (or by or when `false`). `None`
/// when the model cannot hold them.
fn field_criterion(conds: &[&El], and: bool) -> Option<FilterCriterion> {
    let blanks = conds.iter().any(|c| op(c) == Some("empty"));
    let rest: Vec<&El> = conds.iter().copied().filter(|c| op(c) != Some("empty")).collect();
    if rest.is_empty() {
        return blanks.then(|| values(Vec::new(), true));
    }
    if let [only] = rest.as_slice() {
        if is_colour(only) {
            return if blanks { None } else { colour(only) };
        }
        if let Some(top) = top10(only) {
            return if blanks { None } else { Some(top) };
        }
    }
    if rest.iter().all(|c| op(c) == Some("=") && !is_colour(c)) {
        // Equal to each of several values is a value list; equal to two values at once is not.
        if and && (rest.len() > 1 || blanks) {
            return None;
        }
        return value_list(&rest, blanks);
    }
    if blanks {
        return None;
    }
    custom(&rest, and)
}

/// A value list: the values of its conditions, the set items of each one when it has them.
fn value_list(rest: &[&El], blanks: bool) -> Option<FilterCriterion> {
    let mut found = Vec::new();
    for c in rest {
        let items: Vec<&El> = c.elements().filter(|i| i.name == "table:filter-set-item").collect();
        if items.len() > MAX_SET_ITEMS || found.len() + items.len() > MAX_SET_ITEMS {
            return None;
        }
        if items.is_empty() {
            found.push(text(c, "table:value")?.to_string());
        }
        for item in items {
            found.push(text(item, "table:value")?.to_string());
        }
    }
    Some(values(found, blanks))
}

fn values(values: Vec<String>, blanks: bool) -> FilterCriterion {
    FilterCriterion::Values { values, blanks, identities: Vec::new(), dates: Vec::new(), calendar_type: None }
}

/// A custom filter: one comparison, or two joined by `and` (or by or).
fn custom(rest: &[&El], and: bool) -> Option<FilterCriterion> {
    if rest.iter().any(|c| is_colour(c)) {
        return None;
    }
    match rest {
        [only] => Some(FilterCriterion::Custom { a: comparison(only)?, b: None, and: false }),
        [first, second] => Some(FilterCriterion::Custom { a: comparison(first)?, b: Some(comparison(second)?), and }),
        _ => None,
    }
}

/// One comparison in the model's spelling. The model's `=` and `<>` honour `*` and `?`, so an
/// exact comparison with those characters in its value cannot be held.
fn comparison(c: &El) -> Option<(String, String)> {
    let value = text(c, "table:value")?;
    let wild = value.contains(['*', '?']);
    let model = match op(c)? {
        "=" | "!=" if wild => return None,
        "=" => "=",
        "!=" => "<>",
        ">" => ">",
        ">=" => ">=",
        "<" => "<",
        "<=" => "<=",
        "contains" => "contains",
        "begins-with" => "beginsWith",
        "ends-with" => "endsWith",
        "match" => "=",
        "!match" => "<>",
        _ => return None,
    };
    Some((model.to_string(), value.to_string()))
}

/// A top or bottom count, by number or by percent.
fn top10(c: &El) -> Option<FilterCriterion> {
    let (bottom, percent) = match op(c)? {
        "top values" => (false, false),
        "bottom values" => (true, false),
        "top percent" => (false, true),
        "bottom percent" => (true, true),
        _ => return None,
    };
    let count = text(c, "table:value")?.parse::<u32>().ok()?;
    Some(FilterCriterion::Top10 { bottom, percent, count })
}

/// A filter by the background colour of the cell (LibreOffice's `loext` extension). LibreOffice
/// reads a font-colour condition as a text comparison, so it is not read here.
fn colour(c: &El) -> Option<FilterCriterion> {
    let color = Color::from_hex(text(c, "table:value")?)?;
    match text(c, "loext:data-type")? {
        "background-color" => Some(FilterCriterion::FillColor(color)),
        _ => None,
    }
}

fn is_colour(c: &El) -> bool {
    c.attr("loext:data-type").is_some()
}

fn op(c: &El) -> Option<&str> {
    text(c, "table:operator")
}

/// An attribute's text, when it is short enough to keep.
fn text<'e>(el: &'e El, name: &str) -> Option<&'e str> {
    el.attr(name).filter(|v| v.len() <= super::MAX_CELL_TEXT)
}

fn flag(el: &El, name: &str, default: bool) -> Result<bool, IoError> {
    Ok(match attr(el, name)? {
        Some("true") => true,
        Some("false") => false,
        _ => default,
    })
}

/// Puts the database ranges into the workbook: an anonymous range becomes the AutoFilter of its
/// sheet, a named one a table. What does not fit is counted in `unread`, and an AutoFilter whose
/// buttons were hidden in `hidden_buttons`.
pub(super) fn apply(wb: &mut Workbook, ranges: Vec<Range>, unread: &mut u64, hidden_buttons: &mut u64) {
    let mut names = Names::default();
    let mut next_id = 1u32;
    let (filters, tables): (Vec<Range>, Vec<Range>) = ranges.into_iter().partition(|r| r.name.starts_with(ANONYMOUS_PREFIX));
    for r in tables {
        add_table(wb, r, &mut next_id, &mut names, unread);
    }
    // after the tables, whose cells have a filter of their own
    for r in filters {
        set_autofilter(wb, r, unread, hidden_buttons);
    }
}

/// The AutoFilter of a sheet. A range with no buttons and no criteria is a sort range, which has
/// nothing to show, so it is passed over. The model has no flag for hidden buttons, so an AutoFilter
/// read with its buttons hidden is counted in `hidden_buttons`, and its buttons show again.
fn set_autofilter(wb: &mut Workbook, r: Range, unread: &mut u64, hidden_buttons: &mut u64) {
    if !r.buttons && r.criteria.is_empty() {
        return;
    }
    let Some(sheet) = wb.sheets.get_mut(r.sheet) else {
        *unread += 1;
        return;
    };
    let sheet = Arc::make_mut(sheet);
    if sheet.autofilter.is_some() || !r.header {
        *unread += 1;
        return;
    }
    // A filter over a table's cells is the table's own, and a sheet's cannot cross a table.
    if let Some(table) = sheet.tables.iter_mut().find(|t| t.range.intersects(&r.range)) {
        if table.range != r.range || !table.header_row || !table.filter.is_empty() {
            *unread += 1;
            return;
        }
        table.filter_button |= r.buttons;
        table.filter = r.criteria;
        return;
    }
    if !r.buttons {
        *hidden_buttons += 1;
    }
    sheet.autofilter = Some(AutoFilter { range: r.range, criteria: r.criteria });
}

/// A table. LibreOffice's ranges may cover each other and may be all heading; a table has rows of data,
/// cells of its own and a name no defined name has, so a range without them is counted in `unread`.
fn add_table(wb: &mut Workbook, r: Range, next_id: &mut u32, names: &mut Names, unread: &mut u64) {
    let Some(sheet) = wb.sheets.get(r.sheet) else {
        *unread += 1;
        return;
    };
    let data = r.range.height() > u32::from(r.header) + u32::from(r.footer);
    let covered = sheet.tables.iter().any(|t| t.range.intersects(&r.range));
    let defined = wb.names.iter().any(|n| n.name.eq_ignore_ascii_case(&r.name));
    if r.name.is_empty() || !data || covered || defined || !names.free(&r.name) {
        *unread += 1;
        return;
    }
    let columns = table_columns(sheet, &r);
    let table = Table {
        id: *next_id,
        name: r.name.clone(),
        range: r.range,
        header_row: r.header,
        totals_row: r.footer,
        columns,
        style: String::new(),
        banded_rows: false,
        banded_cols: false,
        first_col: false,
        last_col: false,
        filter_button: r.buttons,
        filter: r.criteria,
        table_type: None,
        connection_id: None,
        query_table: None,
    };
    *next_id = next_id.saturating_add(1);
    if let Some(sheet) = wb.sheets.get_mut(r.sheet) {
        Arc::make_mut(sheet).tables.push(table);
    }
}

/// The columns of a table: the texts of its header row, or `ColumnN` where a header cell is empty.
/// A name an earlier column took gets a number after it, as Excel does.
fn table_columns(sheet: &Sheet, r: &Range) -> Vec<TableColumn> {
    let width = r.range.end.col.saturating_sub(r.range.start.col).saturating_add(1);
    let mut names = Names::default();
    (0..width)
        .map(|i| {
            let col = r.range.start.col.saturating_add(i);
            let header = if r.header { header_text(sheet, r.range.start.row, col) } else { None };
            let name = names.column(header.unwrap_or_else(|| format!("Column{}", i.saturating_add(1))));
            TableColumn { name, totals: TotalsFn::None, totals_label: None, formula: None, unique_name: None, query_field_id: None, xml: None }
        })
        .collect()
}

fn header_text(sheet: &Sheet, row: u32, col: u32) -> Option<String> {
    match &sheet.cells.get(CellRef::new(row, col))?.value {
        Value::Text(s) if !s.is_empty() => Some(s.to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// The names taken so far, compared without case. A name taken again gets the next free number.
#[derive(Default)]
struct Names {
    taken: HashSet<String>,
    last: HashMap<String, u32>,
}

impl Names {
    /// Takes `name` for a table, when no table has it yet.
    fn free(&mut self, name: &str) -> bool {
        self.taken.insert(name.to_lowercase())
    }

    /// A column name that is not taken yet: `name`, or `name` with the next number after it. Each
    /// name taken blocks one candidate, so the search ends within one step more than the names taken.
    fn column(&mut self, name: String) -> String {
        if self.taken.insert(name.to_lowercase()) {
            return name;
        }
        let limit = self.taken.len().saturating_add(1);
        let next = self.last.entry(name.to_lowercase()).or_insert(1);
        for _ in 0..limit {
            *next = next.saturating_add(1);
            let candidate = format!("{name}{next}");
            if self.taken.insert(candidate.to_lowercase()) {
                return candidate;
            }
        }
        name
    }
}
