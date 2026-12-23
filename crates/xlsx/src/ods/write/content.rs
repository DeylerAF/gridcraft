//! The sheets of `content.xml`: columns, rows (with outline groups), cells with their values,
//! formulas, notes and links, merged ranges, protection, and the names that belong to a sheet.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use craft_xml::esc_attr;
use gridcraft_core::{CellRef, Value};
use gridcraft_formula::Expr;
use gridcraft_model::{Cell, Comment, Formula, Hyperlink, LineInfo, PrintSettings, Sheet, StyleId, Visibility, Workbook};

use super::conditional;
use super::formula;
use super::numfmt::ValueKind;
use super::objects;
use super::sparkline;
use super::text::esc_attr_counted;
use super::text::{paragraphs, styled_paragraphs};
use super::validation;
use super::{Ctx, Losses};

/// Positions a sheet's merged ranges may cover in one file; a merge past the budget is not written.
const MAX_COVERED: u64 = 1_000_000;
/// Columns the file has: a sheet's grid.
const MAX_COLS: u32 = 16_384;

/// What one position of a row holds.
#[derive(Clone, Copy)]
enum Slot<'a> {
    /// A cell (or a merge's anchor with no cell), spanning `rows` by `cols` positions.
    Cell { cell: Option<&'a Cell>, rows: u32, cols: u32 },
    /// A position covered by a merge, which is not its anchor.
    Covered,
}

/// One row of the sheet's output: its XML, its outline level and whether it is hidden. A run of
/// identical rows (blank rows are level 0 and shown) is one item with a repeat count.
struct Item {
    level: u8,
    hidden: bool,
    xml: String,
    repeat: u32,
}

impl Item {
    /// Writes the row, with `table:number-rows-repeated` when it stands for a run of rows.
    fn write(&self, out: &mut String) {
        if self.repeat > 1 {
            out.push_str(&self.xml.replacen("<table:table-row", &format!("<table:table-row table:number-rows-repeated=\"{}\"", self.repeat), 1));
        } else {
            out.push_str(&self.xml);
        }
    }
}

/// The `table:table` of sheet number `index`, which is `sheet`.
pub(super) fn table(ctx: &mut Ctx, index: usize, sheet: &Sheet) -> String {
    let wb = ctx.wb;
    let mut out = String::new();
    let style = table_style(ctx, sheet);
    let protected = if sheet.protection.is_some() { " table:protected=\"true\"" } else { "" };
    let name = esc_attr_counted(&sheet.name, &mut ctx.losses.text);
    out.push_str(&format!("<table:table table:name=\"{}\"{}{}>", name, style_attr(style.as_deref()), protected));
    let names = named_expressions(ctx, wb, |n| n.scope == Some(index));
    out.push_str(&names);
    ctx.cell_validation = validation::cell_names(ctx, index, sheet);
    ctx.z_order = Arc::new(objects::ZOrder::of(sheet));
    ctx.sheet = index;
    let rows = placed_rows(ctx, sheet);
    let last_col = last_column(sheet, &rows);
    out.push_str(&columns(ctx, sheet, last_col));
    out.push_str(&row_groups(ctx, sheet, &rows));
    out.push_str(&conditional::sheet_block(ctx, sheet, &sheet.name));
    out.push_str(&sparkline::sheet_block(ctx, sheet));
    out.push_str("</table:table>");
    out
}

fn style_attr(name: Option<&str>) -> String {
    name.map_or(String::new(), |n| format!(" table:style-name=\"{}\"", esc_attr(n)))
}

/// The table style of a sheet: its tab colour, direction and visibility, when any is set.
fn table_style(ctx: &mut Ctx, sheet: &Sheet) -> Option<String> {
    let mut props = String::new();
    if sheet.visibility != Visibility::Visible {
        props.push_str(" table:display=\"false\"");
        if sheet.visibility == Visibility::VeryHidden {
            ctx.losses.features.insert("very hidden sheets (written as hidden)");
        }
    }
    if sheet.right_to_left {
        props.push_str(" style:writing-mode=\"rl-tb\"");
    }
    // A theme colour is written as the RGB it resolves to: the file has no theme of its own for a tab.
    if let Some(hex) = sheet.tab_color.as_ref().and_then(|c| c.hex(&ctx.wb.theme)) {
        props.push_str(&format!(" table:tab-color=\"{}\"", hex.to_ascii_lowercase()));
    }
    if props.is_empty() {
        return None;
    }
    let body = format!("<style:table-properties{props}/>");
    Some(ctx.autos.style("table", "", " style:master-page-name=\"Default\"", &body))
}

/// The `table:named-expressions` of the names `keep` selects; empty when none is kept.
pub(super) fn named_expressions(ctx: &mut Ctx, wb: &Workbook, keep: impl Fn(&gridcraft_model::DefinedName) -> bool) -> String {
    let mut out = String::new();
    for name in wb.names.iter().filter(|n| keep(n)) {
        let expr = match gridcraft_formula::parse(&name.formula) {
            Ok(e) => e,
            Err(_) => {
                ctx.losses.features.insert("names that cannot be read as formulas");
                continue;
            }
        };
        match formula::formula_text(wb, None, &expr, &mut ctx.losses) {
            Ok(text) => {
                formula::unknown_functions(&expr, &mut ctx.losses.unknown_functions);
                let (n, t) = (esc_attr_counted(&name.name, &mut ctx.losses.text), esc_attr_counted(&text, &mut ctx.losses.text));
                out.push_str(&format!("<table:named-expression table:name=\"{n}\" table:expression=\"{t}\"/>"))
            }
            Err(_) => {
                ctx.losses.features.insert("names that have no OpenFormula spelling");
            }
        }
    }
    if out.is_empty() { String::new() } else { format!("<table:named-expressions>{out}</table:named-expressions>") }
}

/// Every position a sheet places content at, by row and column: its cells, the anchors of its
/// merged ranges and their covered positions, and a matrix formula's anchor with its size.
fn placed_rows<'a>(ctx: &mut Ctx, sheet: &'a Sheet) -> BTreeMap<u32, BTreeMap<u32, Slot<'a>>> {
    let mut rows: BTreeMap<u32, BTreeMap<u32, Slot<'a>>> = BTreeMap::new();
    for (addr, cell) in sheet.cells.iter() {
        rows.entry(addr.row).or_default().insert(addr.col, Slot::Cell { cell: Some(cell), rows: 1, cols: 1 });
    }
    for (addr, cell) in sheet.cells.iter() {
        if let Some(range) = cell.formula.as_ref().and_then(|f| f.array) {
            let (r, c) = (range.end.row - range.start.row + 1, range.end.col - range.start.col + 1);
            rows.entry(addr.row).or_default().insert(addr.col, Slot::Cell { cell: Some(cell), rows: r, cols: c });
        }
    }
    // A note or a link on a cell that holds nothing still needs the cell's element.
    for addr in sheet.comments.keys().chain(sheet.hyperlinks.keys()) {
        rows.entry(addr.row).or_default().entry(addr.col).or_insert(Slot::Cell { cell: sheet.cells.get(*addr), rows: 1, cols: 1 });
    }
    // A blank cell that carries a validation needs its element as well.
    for addr in ctx.cell_validation.keys() {
        rows.entry(addr.row).or_default().entry(addr.col).or_insert(Slot::Cell { cell: None, rows: 1, cols: 1 });
    }
    // An object sits in the cell it is anchored to, which needs its element even when it is empty.
    for addr in objects::anchors(sheet) {
        rows.entry(addr.row).or_default().entry(addr.col).or_insert(Slot::Cell { cell: sheet.cells.get(addr), rows: 1, cols: 1 });
    }
    let mut budget = MAX_COVERED;
    for merge in &sheet.merges {
        let (r, c) = (merge.end.row - merge.start.row + 1, merge.end.col - merge.start.col + 1);
        let area = u64::from(r) * u64::from(c);
        if area > budget {
            ctx.losses.features.insert("merged ranges past the size limit (left unmerged)");
            continue;
        }
        budget -= area;
        for row in merge.start.row..=merge.end.row {
            for col in merge.start.col..=merge.end.col {
                let slot = if row == merge.start.row && col == merge.start.col {
                    Slot::Cell { cell: sheet.cells.get(CellRef::new(row, col)), rows: r, cols: c }
                } else {
                    Slot::Covered
                };
                rows.entry(row).or_default().insert(col, slot);
            }
        }
    }
    // A covered cell holds no element, so an object anchored under a merge is left out.
    if objects::anchors(sheet).iter().any(|a| matches!(rows.get(&a.row).and_then(|r| r.get(&a.col)), Some(Slot::Covered))) {
        ctx.losses.features.insert("objects under merged cells");
    }
    rows
}

/// One past the last column that has a size, content or a merge: where the column list ends.
fn last_column(sheet: &Sheet, rows: &BTreeMap<u32, BTreeMap<u32, Slot<'_>>>) -> u32 {
    let from_cols = sheet.cols.keys().next_back().copied().unwrap_or(0);
    let from_cells = rows.values().filter_map(|r| r.keys().next_back().copied()).max().unwrap_or(0);
    (from_cols.max(from_cells) + 1).min(MAX_COLS)
}

/// The `table:table-column` elements that cover columns `0..end`, one per run of equal columns.
fn columns(ctx: &mut Ctx, sheet: &Sheet, end: u32) -> String {
    let mut out = String::new();
    let mut col = 0;
    while col < end {
        let key = column_key(sheet.cols.get(&col));
        let mut next = col + 1;
        while next < end && column_key(sheet.cols.get(&next)) == key {
            next += 1;
        }
        let repeat = next - col;
        let mut attrs = String::new();
        if let Some(width) = sheet.cols.get(&col).and_then(|l| l.size).filter(|w| w.is_finite()) {
            let body = format!("<style:table-column-properties style:column-width=\"{}\"/>", pt(width));
            let name = ctx.autos.style("table-column", "", "", &body);
            attrs.push_str(&format!(" table:style-name=\"{name}\""));
        }
        if let Some(info) = sheet.cols.get(&col) {
            if info.hidden {
                attrs.push_str(" table:visibility=\"collapse\"");
            }
            if let Some(style) = info.style {
                let name = ctx.autos.cell(ctx.wb, style, &mut ctx.losses);
                attrs.push_str(&format!(" table:default-cell-style-name=\"{name}\""));
            }
        }
        if repeat > 1 {
            attrs.push_str(&format!(" table:number-columns-repeated=\"{repeat}\""));
        }
        out.push_str(&format!("<table:table-column{attrs}/>"));
        col = next;
    }
    out
}

/// What makes two columns alike in the file: their width, visibility and default cell style.
fn column_key(line: Option<&LineInfo>) -> (Option<u32>, bool, Option<StyleId>) {
    match line {
        None => (None, false, None),
        Some(l) => (l.size.map(f32::to_bits), l.hidden, l.style),
    }
}

/// The rows of a sheet as outline groups: each row, each run of blank rows, and the groups that
/// hold the rows of a deeper outline level.
fn row_groups(ctx: &mut Ctx, sheet: &Sheet, rows: &BTreeMap<u32, BTreeMap<u32, Slot<'_>>>) -> String {
    let all: BTreeSet<u32> = rows.keys().copied().chain(sheet.rows.keys().copied()).collect();
    let mut items = Vec::new();
    let mut next = 0u32;
    for row in all {
        if row > next {
            push_item(&mut items, 0, false, "<table:table-row/>".into(), row - next);
        }
        let line = sheet.rows.get(&row);
        let xml = row_xml(ctx, sheet, row, rows.get(&row), line);
        push_item(&mut items, line.map_or(0, |l| l.outline), line.is_some_and(|l| l.hidden), xml, 1);
        next = row + 1;
    }
    let mut out = String::new();
    grouped(&items, 0, &mut out);
    out
}

/// Adds `count` rows of one shape to `items`, joined to the last item when it is the same row, so
/// a sheet of a million equal rows is one element.
fn push_item(items: &mut Vec<Item>, level: u8, hidden: bool, xml: String, count: u32) {
    match items.last_mut() {
        Some(last) if last.level == level && last.hidden == hidden && last.xml == xml => last.repeat += count,
        _ => items.push(Item { level, hidden, xml, repeat: count }),
    }
}

/// Writes `items` with a group of depth `depth + 1` around each run of deeper rows. A group is
/// written hidden when every row in it is, which is how the file collapses an outline.
fn grouped(items: &[Item], depth: u8, out: &mut String) {
    let mut i = 0;
    while i < items.len() {
        if items[i].level > depth {
            let end = items[i..].iter().position(|it| it.level <= depth).map_or(items.len(), |p| i + p);
            let all_hidden = items[i..end].iter().all(|it| it.hidden);
            let display = if all_hidden { " table:display=\"false\"" } else { "" };
            out.push_str(&format!("<table:table-row-group{display}>"));
            grouped(&items[i..end], depth + 1, out);
            out.push_str("</table:table-row-group>");
            i = end;
        } else {
            items[i].write(out);
            i += 1;
        }
    }
}

/// One `table:table-row`: its height and visibility, and its cells.
fn row_xml(ctx: &mut Ctx, sheet: &Sheet, row: u32, slots: Option<&BTreeMap<u32, Slot<'_>>>, line: Option<&LineInfo>) -> String {
    let mut attrs = String::new();
    if let Some(l) = line {
        if let Some(height) = l.size.filter(|h| h.is_finite()) {
            let body = format!("<style:table-row-properties style:row-height=\"{}\" style:use-optimal-row-height=\"{}\"/>", pt(height), !l.custom);
            let name = ctx.autos.style("table-row", "", "", &body);
            attrs.push_str(&format!(" table:style-name=\"{name}\""));
        }
        if l.hidden {
            // A row the sheet's filter hid says so, so the filter can show it again; any other is
            // collapsed by hand.
            let visibility = if sheet.is_row_filtered(row) { "filter" } else { "collapse" };
            attrs.push_str(&format!(" table:visibility=\"{visibility}\""));
        }
        if let Some(style) = l.style {
            let name = ctx.autos.cell(ctx.wb, style, &mut ctx.losses);
            attrs.push_str(&format!(" table:default-cell-style-name=\"{}\"", esc_attr(&name)));
        }
    }
    // Cells of a row with a default style name their own style even when it is the default, so
    // they do not take the row's.
    let row_default = line.is_some_and(|l| l.style.is_some());
    let cells = match slots {
        Some(slots) => row_cells(ctx, sheet, row, slots, row_default),
        None => String::new(),
    };
    if cells.is_empty() { format!("<table:table-row{attrs}/>") } else { format!("<table:table-row{attrs}>{cells}</table:table-row>") }
}

/// The cells of one row in column order: blank gaps, then each position, with a run of identical
/// plain cells written once with a repeat count.
fn row_cells(ctx: &mut Ctx, sheet: &Sheet, row: u32, slots: &BTreeMap<u32, Slot<'_>>, row_default: bool) -> String {
    let wb = ctx.wb;
    // Each position is rendered once, so what it reports to the losses is counted once.
    let rendered: Vec<(u32, String, bool)> = slots
        .iter()
        .map(|(&col, &slot)| {
            let (xml, plain) = slot_xml(ctx, wb, sheet, CellRef::new(row, col), slot, col, row_default);
            (col, xml, plain)
        })
        .collect();
    let mut out = String::new();
    let mut next = 0u32;
    let mut i = 0;
    while i < rendered.len() {
        let (col, xml, plain) = &rendered[i];
        if *col > next {
            out.push_str(&format!("<table:table-cell table:number-columns-repeated=\"{}\"/>", col - next));
        }
        let mut run = 1usize;
        if *plain {
            while let Some((other_col, other, other_plain)) = rendered.get(i + run) {
                if !other_plain || other != xml || *other_col != col + run as u32 {
                    break;
                }
                run += 1;
            }
        }
        if run > 1 {
            out.push_str(&with_repeat(xml, run as u32));
        } else {
            out.push_str(xml);
        }
        next = col + run as u32;
        i += run;
    }
    out
}

/// A cell's element with a repeat count inserted in its start tag.
fn with_repeat(xml: &str, repeat: u32) -> String {
    let tag = if xml.starts_with("<table:covered-table-cell") { "<table:covered-table-cell" } else { "<table:table-cell" };
    xml.replacen(tag, &format!("{tag} table:number-columns-repeated=\"{repeat}\""), 1)
}

/// The XML of one position, and whether it may repeat (a plain cell, or a covered one).
fn slot_xml(ctx: &mut Ctx, wb: &Workbook, sheet: &Sheet, addr: CellRef, slot: Slot<'_>, col: u32, row_default: bool) -> (String, bool) {
    match slot {
        Slot::Covered => ("<table:covered-table-cell/>".into(), true),
        Slot::Cell { cell, rows, cols } => {
            let col_default = row_default || sheet.cols.get(&col).and_then(|l| l.style).is_some();
            cell_xml(ctx, wb, sheet, addr, cell, (rows, cols), col_default)
        }
    }
}

/// A cell's element. `span` is the size of a merge or a matrix anchor; `col_default` says the
/// column states a default style, so a cell with the default style must name it.
fn cell_xml(ctx: &mut Ctx, wb: &Workbook, sheet: &Sheet, addr: CellRef, cell: Option<&Cell>, span: (u32, u32), col_default: bool) -> (String, bool) {
    let mut attrs = String::new();
    let mut plain = span == (1, 1);
    // A matrix anchor states its size in the formula attributes; a merge states its span.
    let matrix = cell.and_then(|c| c.formula.as_deref()).is_some_and(|f| f.array.is_some());
    if let Some(cell) = cell {
        let style = match cell.style {
            StyleId::DEFAULT if col_default => Some("Default".to_string()),
            StyleId::DEFAULT => None,
            id => Some(ctx.autos.cell(wb, id, &mut ctx.losses)),
        };
        if let Some(name) = style {
            attrs.push_str(&format!(" table:style-name=\"{}\"", esc_attr(&name)));
        }
        if cell.formula.is_some() {
            plain = false;
        }
        attrs.push_str(&formula_attrs(ctx, cell.formula.as_deref(), addr, span));
        attrs.push_str(&value_attrs(ctx, wb, cell, cell.formula.is_some()));
    }
    let note = sheet.comments.get(&addr);
    let link = sheet.hyperlinks.get(&addr);
    if note.is_some() || link.is_some() {
        plain = false;
    }
    if let Some(name) = ctx.cell_validation.get(&addr) {
        attrs.push_str(&format!(" table:content-validation-name=\"{}\"", esc_attr(name)));
    }
    if span != (1, 1) && !matrix {
        attrs.push_str(&format!(" table:number-columns-spanned=\"{}\" table:number-rows-spanned=\"{}\"", span.1, span.0));
    }
    let mut inner = String::new();
    if let Some(note) = note {
        inner.push_str(&annotation(ctx, note));
    }
    let shown = match cell {
        Some(c) if !matches!(c.value, Value::Empty) || c.formula.is_some() => (ctx.text)(sheet, addr),
        _ => String::new(),
    };
    let href = link.map(href);
    // The formats of parts of the text, when they join to the text the cell shows: each becomes a span.
    let parts: Option<Vec<(Option<String>, String)>> = match cell.and_then(Cell::rich_runs) {
        Some(runs) if runs.iter().flat_map(|r| r.text.chars()).eq(shown.chars()) => {
            Some(runs.iter().map(|r| (r.font.as_ref().map(|f| ctx.autos.run(f, &ctx.wb.theme)), r.text.clone())).collect())
        }
        _ => None,
    };
    match (shown.is_empty(), &href) {
        (true, Some(target)) => {
            let target = esc_attr_counted(target, &mut ctx.losses.text);
            inner.push_str(&format!("<text:p><text:a xlink:href=\"{target}\"/></text:p>"));
        }
        (false, _) => match &parts {
            Some(parts) => {
                let parts: Vec<(Option<&str>, &str)> = parts.iter().map(|(style, text)| (style.as_deref(), text.as_str())).collect();
                styled_paragraphs(&mut inner, &parts, href.as_deref(), &mut ctx.losses.text);
            }
            None => paragraphs(&mut inner, &shown, href.as_deref(), &mut ctx.losses.text),
        },
        (true, None) => {}
    }
    let frames = objects::frames(ctx, sheet, addr);
    if !frames.is_empty() {
        inner.push_str(&frames);
        plain = false;
    }
    let xml = if inner.is_empty() { format!("<table:table-cell{attrs}/>") } else { format!("<table:table-cell{attrs}>{inner}</table:table-cell>") };
    (xml, plain)
}

/// `table:formula` (and the matrix size of an array formula) for the formula of the cell at `at`. A
/// formula with no OpenFormula spelling is left out: the cell keeps its value, and the save reports it.
fn formula_attrs(ctx: &mut Ctx, formula: Option<&Formula>, at: CellRef, span: (u32, u32)) -> String {
    let Some(f) = formula else { return String::new() };
    let parsed;
    let expr: &Expr = match &f.expr {
        Some(e) => e,
        None => match gridcraft_formula::parse(&f.text) {
            Ok(e) => {
                parsed = e;
                &parsed
            }
            Err(_) => {
                ctx.losses.formulas += 1;
                ctx.losses.formula_reasons.insert("formulas the engine cannot read");
                return String::new();
            }
        },
    };
    match formula::formula_text(ctx.wb, Some((ctx.sheet, at)), expr, &mut ctx.losses) {
        Ok(text) => {
            formula::unknown_functions(expr, &mut ctx.losses.unknown_functions);
            let mut attrs = format!(" table:formula=\"{}\"", esc_attr_counted(&text, &mut ctx.losses.text));
            if f.array.is_some() {
                attrs.push_str(&format!(" table:number-matrix-columns-spanned=\"{}\" table:number-matrix-rows-spanned=\"{}\"", span.1, span.0));
            }
            attrs
        }
        Err(why) => {
            ctx.losses.formulas += 1;
            ctx.losses.formula_reasons.insert(why);
            String::new()
        }
    }
}

/// The value attributes of a cell: its value type and value, as LibreOffice writes them for the
/// cell's number format (percentage, currency, date and time from the format).
fn value_attrs(ctx: &mut Ctx, wb: &Workbook, cell: &Cell, formula: bool) -> String {
    match &cell.value {
        Value::Empty | Value::Array(_) => String::new(),
        Value::Number(n) if !n.is_finite() => error_attrs(),
        Value::Number(n) => number_attrs(ctx, wb, cell, *n),
        Value::Text(t) => {
            let extra = if formula { format!(" office:string-value=\"{}\"", esc_attr_counted(t, &mut ctx.losses.text)) } else { String::new() };
            format!(" office:value-type=\"string\"{extra}")
        }
        Value::Bool(b) => format!(" office:value-type=\"boolean\" office:boolean-value=\"{b}\""),
        Value::Error(_) => error_attrs(),
    }
}

/// An error value: LibreOffice's error extension, with a float 0 under it.
fn error_attrs() -> String {
    " office:value-type=\"float\" office:value=\"0\" calcext:value-type=\"error\"".into()
}

fn number_attrs(ctx: &mut Ctx, wb: &Workbook, cell: &Cell, n: f64) -> String {
    let code = wb.styles.get(cell.style).num_fmt.as_str().to_string();
    let kind = ctx.autos.data_style(&code, &mut ctx.losses).map_or(ValueKind::Float, |(_, k)| k);
    let date = |n: f64| iso_date(wb, n);
    match kind {
        ValueKind::Float => format!(" office:value-type=\"float\" office:value=\"{n}\""),
        ValueKind::Percentage => format!(" office:value-type=\"percentage\" office:value=\"{n}\""),
        ValueKind::Currency(code) => format!(" office:value-type=\"currency\" office:value=\"{n}\" office:currency=\"{code}\""),
        ValueKind::Date | ValueKind::DateTime => match date(n) {
            Some(text) => format!(" office:value-type=\"date\" office:date-value=\"{text}\""),
            None => format!(" office:value-type=\"float\" office:value=\"{n}\""),
        },
        ValueKind::Time => match duration(n) {
            Some(text) => format!(" office:value-type=\"time\" office:time-value=\"{text}\""),
            None => format!(" office:value-type=\"float\" office:value=\"{n}\""),
        },
    }
}

/// A serial date (with its time, when it has one) as ISO 8601. The reader takes only the dates of
/// the calendar from 1900 to 9999: serial 0 to 1 (day 0) and the spreadsheet's 1900-02-29 are not
/// ISO dates, so such a value is written as a number and keeps its format.
fn iso_date(wb: &Workbook, n: f64) -> Option<String> {
    let d = gridcraft_core::date::datetime_from_serial(wb.date_system, n)?;
    if d.day == 0 || !(1900..=9999).contains(&d.year) || (d.year == 1900 && d.month == 2 && d.day == 29) {
        return None;
    }
    let mut text = format!("{:04}-{:02}-{:02}", d.year, d.month, d.day);
    if n.fract() != 0.0 {
        text.push_str(&format!("T{:02}:{:02}:{:02}", d.hour, d.minute, d.second));
        if d.milli != 0 {
            text.push_str(&format!(".{:03}", d.milli));
        }
    }
    Some(text)
}

/// Most days a spreadsheet time may hold: the last day a spreadsheet counts, the reader's limit too.
const MAX_DURATION_DAYS: f64 = 2_958_465.0;

/// A time as an ISO 8601 duration to the millisecond (`PT12H30M00.500S`). A negative time, or one
/// past the last day a spreadsheet counts, is written as a number and keeps its format.
fn duration(n: f64) -> Option<String> {
    if !n.is_finite() || !(0.0..=MAX_DURATION_DAYS).contains(&n) {
        return None;
    }
    let ms = (n * 86_400_000.0).round() as u64;
    let (total, milli) = (ms / 1000, ms % 1000);
    let fraction = if milli == 0 { String::new() } else { format!(".{milli:03}") };
    Some(format!("PT{}H{:02}M{:02}{fraction}S", total / 3600, (total / 60) % 60, total % 60))
}

/// A note as `office:annotation`: its author (left out while personal information is removed)
/// and its text.
fn annotation(ctx: &mut Ctx, note: &Comment) -> String {
    let author = if ctx.wb.remove_personal_info { String::new() } else { note.author.clone() };
    if note.threaded || !note.replies.is_empty() {
        ctx.losses.features.insert("threaded comments (written as notes)");
    }
    let mut text = String::new();
    paragraphs(&mut text, &note.text, None, &mut ctx.losses.text);
    let shown = if note.visible { "true" } else { "false" };
    format!("<office:annotation office:display=\"{shown}\"><dc:creator>{}</dc:creator>{text}</office:annotation>", craft_xml::esc(&author))
}

/// The target of a link as the file states it: `#Sheet.A1` inside the document, else the target.
fn href(h: &Hyperlink) -> String {
    if h.external {
        return h.target.clone();
    }
    match gridcraft_formula::parse(&h.target).ok().and_then(|e| formula::location(&e)) {
        Some(location) => format!("#{location}"),
        None => h.target.clone(),
    }
}

/// Points to pixels: the file states lengths in points, the model in pixels at 96 dpi.
fn pt(px: f32) -> String {
    format!("{}pt", f64::from(px) * 72.0 / 96.0)
}

/// The losses a sheet's content carries that the file cannot hold yet, by name.
pub(super) fn sheet_losses(sheet: &Sheet, losses: &mut Losses) {
    let kinds = [
        (!sheet.cell_pictures.is_empty(), "pictures in cells"),
        (!sheet.slicers.is_empty(), "slicers"),
        (!sheet.controls.is_empty(), "form controls"),
        (!sheet.kept_objects.is_empty(), "objects kept from the file"),
        (sheet.tables.iter().any(|t| !t.style.is_empty()), "table styles"),
        (sheet.tables.iter().any(|t| t.banded_rows || t.banded_cols || t.first_col || t.last_col), "table style options"),
        (sheet.tables.iter().any(|t| t.columns.iter().any(|c| c.formula.is_some())), "calculated table columns"),
        (sheet.tables.iter().any(|t| t.table_type.is_some() || t.connection_id.is_some() || t.query_table.is_some()), "XML-mapped and query tables"),
        (sheet.print != PrintSettings::default(), "print settings"),
        (view_options_set(sheet), "sheet view options"),
    ];
    for (present, what) in kinds {
        if present {
            losses.features.insert(what);
        }
    }
}

/// Whether the sheet sets a view or outline option away from its default, which the file does not
/// hold yet.
fn view_options_set(sheet: &Sheet) -> bool {
    !sheet.show_headings
        || sheet.show_formulas
        || !sheet.show_zeros
        || !sheet.show_outline_symbols
        || !sheet.summary_below
        || !sheet.summary_right
        || sheet.show_page_breaks
}
