//! The sheets of `content.xml`: columns, rows (with outline groups), cells with their values,
//! formulas, notes and links, merged ranges, protection, and the names that belong to a sheet.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use craft_xml::esc_attr;
use gridcraft_core::{CellRef, DateSystem, MAX_ROWS, RangeRef, Value};
use gridcraft_formula::Expr;
use gridcraft_model::{Cell, Comment, Formula, Hyperlink, LineInfo, PrintSettings, Sheet, StyleId, VertAlign, Visibility, Workbook};

use super::conditional;
use super::formula;
use super::numfmt::ValueKind;
use super::objects;
use super::print;
use super::sparkline;
use super::text::{esc_attr_counted, esc_counted, paragraphs, styled_paragraphs};
use super::validation;
use super::{Ctx, Losses};
use crate::array_formula::{self, Export};
use crate::ods::lines::{COL_WIDTH, ROW_HEIGHT, same};
use crate::ods::protection;

/// Positions a sheet's merged ranges may cover in one file; a merge past the budget is not written.
const MAX_COVERED: u64 = 1_000_000;
/// Columns the file has: a sheet's grid.
const MAX_COLS: u32 = 16_384;

/// What one position of a row holds.
#[derive(Clone, Copy)]
enum Slot<'a> {
    /// A cell (or a merge's anchor with no cell), spanning `rows` by `cols` positions.
    Cell { cell: Option<&'a Cell>, rows: u32, cols: u32 },
    /// A position covered by a merge, which is not its anchor, and what the sheet has there under it.
    Covered(Option<&'a Cell>),
}

/// One row of the sheet's output: its XML, its outline level, whether it is hidden and whether it is one
/// of the repeated rows. A run of identical rows (blank rows are level 0 and shown) is one item with a repeat count.
struct Item {
    level: u8,
    hidden: bool,
    header: bool,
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

/// The elements that hold rows or columns: the outline group, and the header that repeats at the top.
struct Holds {
    group: &'static str,
    header: &'static str,
}

const ROWS: Holds = Holds { group: "table:table-row-group", header: "table:table-header-rows" };
const COLUMNS: Holds = Holds { group: "table:table-column-group", header: "table:table-header-columns" };

/// The `table:table` of sheet number `index`, which is `sheet`.
pub(super) fn table(ctx: &mut Ctx, index: usize, sheet: &Sheet) -> String {
    let wb = ctx.wb;
    let mut out = String::new();
    let master = ctx.pages.master_name(&sheet.print).to_string();
    let style = table_style(ctx, sheet, &master);
    let protected = if sheet.protection.is_some() { " table:protected=\"true\"" } else { "" };
    let name = esc_attr_counted(&sheet.name, &mut ctx.losses.text);
    let print_ranges = print::print_ranges_attr(&sheet.name, sheet.print.print_area);
    let printed = if sheet.print.excluded { " table:print=\"false\"" } else { "" };
    out.push_str(&format!("<table:table table:name=\"{}\"{}{}{}{}>", name, style_attr(style.as_deref()), print_ranges, printed, protected));
    out.push_str(&protection::element(sheet.protection.as_ref()));
    let names = named_expressions(ctx, wb, |n| n.scope == Some(index));
    out.push_str(&names);
    ctx.cell_validation = validation::cell_names(ctx, index, sheet);
    ctx.z_order = Arc::new(objects::ZOrder::of(sheet));
    ctx.anchored = objects::anchors(sheet);
    ctx.sheet = index;
    let spilled = spilled_cells(sheet);
    let rows = placed_rows(ctx, sheet, &spilled);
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

/// The table style of a sheet: its tab colour, direction and visibility, and the master page it names
/// (the default one needs no style when the table has nothing else to say).
fn table_style(ctx: &mut Ctx, sheet: &Sheet, master: &str) -> Option<String> {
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
    if props.is_empty() && master == print::DEFAULT_MASTER {
        return None;
    }
    let body = format!("<style:table-properties{props}/>");
    let attrs = format!(" style:master-page-name=\"{}\"", esc_attr(master));
    Some(ctx.autos.style("table", "", &attrs, &body))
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

/// The cells a formula's further results stand in, with the values they show and the formats of their own:
/// a file of matrix formulas holds each as a cell with its value.
fn spilled_cells(sheet: &Sheet) -> BTreeMap<CellRef, Cell> {
    let mut out = BTreeMap::new();
    for (anchor, range) in sheet.spill_ranges.iter().filter(|(_, range)| !range.is_single()) {
        for (at, value) in sheet.spill.range(range.start..=range.end) {
            let own = sheet.cells.get(*at);
            if at != anchor && range.contains(*at) && own.is_none_or(|c| c.formula.is_none() && c.value.is_empty()) {
                let own = own.cloned().unwrap_or_else(|| Cell { style: sheet.inherited_style_id(*at), ..Cell::default() });
                out.insert(*at, Cell { value: value.clone(), ..own });
            }
        }
    }
    out
}

/// Every position a sheet places content at, by row and column: its cells and the ones formulas spill
/// into, and the anchors of its merged ranges and their covered positions.
fn placed_rows<'a>(ctx: &mut Ctx, sheet: &'a Sheet, spilled: &'a BTreeMap<CellRef, Cell>) -> BTreeMap<u32, BTreeMap<u32, Slot<'a>>> {
    let mut rows: BTreeMap<u32, BTreeMap<u32, Slot<'a>>> = BTreeMap::new();
    for (addr, cell) in sheet.cells.iter().chain(spilled.iter().map(|(at, cell)| (*at, cell))) {
        rows.entry(addr.row).or_default().insert(addr.col, Slot::Cell { cell: Some(cell), rows: 1, cols: 1 });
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
    for addr in &ctx.anchored {
        rows.entry(addr.row).or_default().entry(addr.col).or_insert(Slot::Cell { cell: sheet.cells.get(*addr), rows: 1, cols: 1 });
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
                let cell = sheet.cells.get(CellRef::new(row, col));
                let slot = if row == merge.start.row && col == merge.start.col { Slot::Cell { cell, rows: r, cols: c } } else { Slot::Covered(cell) };
                rows.entry(row).or_default().insert(col, slot);
            }
        }
    }
    let covered = |a: &CellRef| matches!(rows.get(&a.row).and_then(|r| r.get(&a.col)), Some(Slot::Covered(_)));
    if sheet.comments.keys().chain(sheet.hyperlinks.keys()).any(covered) {
        ctx.losses.features.insert("notes and links under merged cells");
    }
    rows
}

/// One past the last column that has a size, content or a merge: where the column list ends. It ends with the sheet
/// when the columns without a width have another one than LibreOffice gives them.
fn last_column(sheet: &Sheet, rows: &BTreeMap<u32, BTreeMap<u32, Slot<'_>>>) -> u32 {
    if !same(sheet.default_col_width, COL_WIDTH) {
        return MAX_COLS;
    }
    let from_cols = sheet.cols.keys().next_back().copied().unwrap_or(0);
    let from_cells = rows.values().filter_map(|r| r.keys().next_back().copied()).max().unwrap_or(0);
    // A page break before a column with no cells still needs that column in the table.
    let from_breaks = sheet.print.col_breaks.iter().copied().filter(|&c| c > 0 && c < MAX_COLS).max().unwrap_or(0);
    // And so do the repeated columns, which can go past the last one with cells.
    let from_titles = sheet.print.title_cols.filter(|(first, _)| *first == 0).map_or(0, |(_, last)| last.min(MAX_COLS - 1));
    (from_cols.max(from_cells).max(from_breaks).max(from_titles) + 1).min(MAX_COLS)
}

/// The `table:table-column` elements that cover columns `0..end`, one per run of equal columns. The
/// columns of an outline group sit in a `table:table-column-group`, the repeated columns in a
/// `table:table-header-columns` element, and a column that starts a page has a style that says so.
fn columns(ctx: &mut Ctx, sheet: &Sheet, end: u32) -> String {
    let title = top_titles(sheet.print.title_cols, &mut ctx.losses);
    let breaks: BTreeSet<u32> = sheet.print.col_breaks.iter().copied().filter(|&c| c > 0 && c < MAX_COLS).collect();
    let is_title = |c: u32| title.is_some_and(|(a, b)| (a..=b).contains(&c));
    let is_break = |c: u32| breaks.contains(&c);
    let level = |c: u32| sheet.cols.get(&c).map_or(0, |l| l.outline);
    let mut items = Vec::new();
    let mut col = 0;
    while col < end {
        let key = (column_key(sheet.cols.get(&col)), is_title(col), is_break(col), level(col));
        let mut next = col + 1;
        while next < end && (column_key(sheet.cols.get(&next)), is_title(next), is_break(next), level(next)) == key {
            next += 1;
        }
        let (title_col, level_col) = (key.1, key.3);
        if title_col && level_col > 0 {
            ctx.losses.features.insert("repeated columns inside an outline group (written as plain columns)");
        }
        let xml = column_xml(ctx, sheet, col, next - col, key.2);
        let hidden = sheet.cols.get(&col).is_some_and(|l| l.hidden);
        items.push(Item { level: level_col, hidden, header: title_col && level_col == 0, xml, repeat: 1 });
        col = next;
    }
    let mut out = String::new();
    grouped(&items, 0, &mut out, &COLUMNS);
    out
}

/// The `table:table-column` of the run of `repeat` columns that starts at `col`: its width, its
/// page break, its visibility and its default cell style.
fn column_xml(ctx: &mut Ctx, sheet: &Sheet, col: u32, repeat: u32, breaks: bool) -> String {
    let mut attrs = String::new();
    let mut props = String::new();
    let own = sheet.cols.get(&col).and_then(|l| l.size).or(Some(sheet.default_col_width).filter(|w| !same(*w, COL_WIDTH)));
    if let Some(width) = own.filter(|w| w.is_finite()) {
        props.push_str(&format!(" style:column-width=\"{}\"", pt(width)));
    }
    if breaks {
        props.push_str(" fo:break-before=\"page\"");
    }
    if !props.is_empty() {
        let name = ctx.autos.style("table-column", "", "", &format!("<style:table-column-properties{props}/>"));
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
    format!("<table:table-column{attrs}/>")
}

/// What makes two columns alike in the file: their width, visibility and default cell style.
fn column_key(line: Option<&LineInfo>) -> (Option<u32>, bool, Option<StyleId>) {
    match line {
        None => (None, false, None),
        Some(l) => (l.size.map(f32::to_bits), l.hidden, l.style),
    }
}

/// The rows of a sheet as outline groups: each row, each run of blank rows, and the groups that
/// hold the rows of a deeper outline level. The repeated rows sit in a `table:table-header-rows`
/// element (a group cannot hold one, so a repeated row in a group is written as a plain row), and a
/// row that starts a page has a style that says so.
fn row_groups(ctx: &mut Ctx, sheet: &Sheet, rows: &BTreeMap<u32, BTreeMap<u32, Slot<'_>>>) -> String {
    let title = top_titles(sheet.print.title_rows, &mut ctx.losses);
    let is_title = |r: u32| title.is_some_and(|(a, b)| (a..=b).contains(&r));
    let breaks: BTreeSet<u32> = sheet.print.row_breaks.iter().copied().filter(|&r| r > 0 && r < MAX_ROWS).collect();
    // The last repeated row is written even when it and the ones before it are blank.
    let last_title = title.map(|(_, last)| last.min(MAX_ROWS - 1));
    let all: BTreeSet<u32> = rows.keys().chain(sheet.rows.keys()).chain(&breaks).copied().chain(last_title).collect();
    let mut items = Vec::new();
    let mut next = 0u32;
    let styled = styled_columns(sheet);
    let blank = row_xml(ctx, sheet, styled, MAX_ROWS, None, None, false);
    for row in all {
        if row > next {
            for (from, to) in split_at_title(next, row, title) {
                push_item(&mut items, 0, sheet.hides_unused_rows, blank.clone(), to - from, is_title(from));
            }
        }
        let line = sheet.rows.get(&row);
        let level = line.map_or(0, |l| l.outline);
        let header = is_title(row);
        if header && level > 0 {
            ctx.losses.features.insert("repeated rows inside an outline group (written as plain rows)");
        }
        let xml = row_xml(ctx, sheet, styled, row, rows.get(&row), line, breaks.contains(&row));
        push_item(&mut items, level, sheet.is_row_hidden(row), xml, 1, header);
        next = row + 1;
    }
    // The rows below, when the file has something to say of them: their height, or the style of a column.
    if next < MAX_ROWS && (styled > 0 || !same(sheet.default_row_height, ROW_HEIGHT) || sheet.hides_unused_rows) {
        push_item(&mut items, 0, sheet.hides_unused_rows, blank, MAX_ROWS - next, false);
    }
    let mut out = String::new();
    grouped(&items, 0, &mut out, &ROWS);
    out
}

/// The repeated rows or columns a file can hold: ODF repeats only those that start at the first row or
/// column, so any other block stays in the model and is named as left out.
fn top_titles(title: Option<(u32, u32)>, losses: &mut Losses) -> Option<(u32, u32)> {
    match title {
        Some((0, last)) => Some((0, last)),
        Some(_) => {
            losses.features.insert("repeated rows or columns that do not start at the first row or column");
            None
        }
        None => None,
    }
}

/// The span `from..to` cut where the repeated rows (`title`, first and last row) begin and end, so
/// each piece is either all repeated or none.
fn split_at_title(from: u32, to: u32, title: Option<(u32, u32)>) -> Vec<(u32, u32)> {
    let mut cuts = vec![from, to];
    if let Some((a, b)) = title {
        cuts.extend([a, b.saturating_add(1)].into_iter().filter(|&c| c > from && c < to));
    }
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2).map(|w| (w[0], w[1])).collect()
}

/// Adds `count` rows of one shape to `items`, joined to the last item when it is the same row, so
/// a sheet of a million equal rows is one element. Rows with the same formula stay apart: in a repeated
/// row its relative references move down with each copy.
fn push_item(items: &mut Vec<Item>, level: u8, hidden: bool, xml: String, count: u32, header: bool) {
    match items.last_mut() {
        Some(last)
            if last.level == level && last.hidden == hidden && last.header == header && last.xml == xml && !xml.contains(" table:formula=\"") =>
        {
            last.repeat += count;
        }
        _ => items.push(Item { level, hidden, header, xml, repeat: count }),
    }
}

/// Writes `items` with a group of depth `depth + 1` around each run of deeper rows or columns (as
/// `holds` names them). A group is written hidden when every item in it is, which is how the file
/// collapses an outline. At the top level the repeated items are wrapped in the header element.
fn grouped(items: &[Item], depth: u8, out: &mut String, holds: &Holds) {
    let mut i = 0;
    let mut in_header = false;
    while i < items.len() {
        if items[i].level > depth {
            if in_header {
                out.push_str(&format!("</{}>", holds.header));
                in_header = false;
            }
            let end = items[i..].iter().position(|it| it.level <= depth).map_or(items.len(), |p| i + p);
            let all_hidden = items[i..end].iter().all(|it| it.hidden);
            let display = if all_hidden { " table:display=\"false\"" } else { "" };
            out.push_str(&format!("<{}{display}>", holds.group));
            grouped(&items[i..end], depth + 1, out, holds);
            out.push_str(&format!("</{}>", holds.group));
            i = end;
        } else {
            if depth == 0 && items[i].header != in_header {
                out.push_str(&if items[i].header { format!("<{}>", holds.header) } else { format!("</{}>", holds.header) });
                in_header = items[i].header;
            }
            items[i].write(out);
            i += 1;
        }
    }
    if in_header {
        out.push_str(&format!("</{}>", holds.header));
    }
}

/// How many columns each row has cells for whether it uses them or not: up to the last column with a style, since a
/// program gives an empty cell the style of its column only where the row has the cell.
fn styled_columns(sheet: &Sheet) -> u32 {
    let styled = |line: &LineInfo| line.style.is_some_and(|style| style != StyleId::DEFAULT);
    sheet.cols.iter().rev().find(|(_, line)| styled(line)).map_or(0, |(col, _)| (col + 1).min(MAX_COLS))
}

/// Whether a row of `height` pixels is about as tall as LibreOffice makes one for text of `size` points, so that it can
/// go on following its text: 118 % of the size and 17 twips, and 256 twips at least.
fn follows_text(height: f32, size: f32) -> bool {
    let own = ((size * 23.6 + 17.0) / 15.0).max(ROW_HEIGHT);
    (height / own - 1.0).abs() <= 0.12
}

/// One `table:table-row`: its height and visibility, its cells, and the style that starts it on a new
/// page when `breaks`. It has cells for the first `styled` columns at least.
fn row_xml(
    ctx: &mut Ctx,
    sheet: &Sheet,
    styled: u32,
    row: u32,
    slots: Option<&BTreeMap<u32, Slot<'_>>>,
    line: Option<&LineInfo>,
    breaks: bool,
) -> String {
    let mut attrs = String::new();
    let mut props = String::new();
    let own = line.and_then(|l| l.size.map(|height| (height, l.custom)));
    let usual = || (sheet.default_row_height, !follows_text(sheet.default_row_height, ctx.wb.styles.get(StyleId::DEFAULT).font.size));
    let height = own.or_else(|| (!same(sheet.default_row_height, ROW_HEIGHT)).then(usual));
    if let Some((height, custom)) = height.filter(|(height, _)| height.is_finite()) {
        props.push_str(&format!(" style:row-height=\"{}\" style:use-optimal-row-height=\"{}\"", pt(height), !custom));
    }
    if breaks {
        props.push_str(" fo:break-before=\"page\"");
    }
    if !props.is_empty() {
        let name = ctx.autos.style("table-row", "", "", &format!("<style:table-row-properties{props}/>"));
        attrs.push_str(&format!(" table:style-name=\"{name}\""));
    }
    if sheet.is_row_hidden(row) {
        // A row the sheet's filter hid says so, so the filter can show it again; any other is
        // collapsed by hand.
        let visibility = if sheet.is_row_filtered(row) { "filter" } else { "collapse" };
        attrs.push_str(&format!(" table:visibility=\"{visibility}\""));
    }
    // The style of a row is the one of its empty cells, up to the last column: a default cell style of the row is not
    // what every program reads.
    let row_style = line.and_then(|l| l.style).map(|style| match style {
        StyleId::DEFAULT => "Default".to_string(),
        _ => ctx.autos.cell(ctx.wb, style, &mut ctx.losses),
    });
    let end = if row_style.is_some() { MAX_COLS } else { styled.max(1) };
    let cells = row_cells(ctx, sheet, row, slots, row_style.as_deref(), end);
    format!("<table:table-row{attrs}>{cells}</table:table-row>")
}

/// `count` empty cells of a row, in the style of the row when it has one.
fn empty_cells(count: u32, row_style: Option<&str>) -> String {
    let style = row_style.map_or(String::new(), |name| format!(" table:style-name=\"{}\"", esc_attr(name)));
    let repeat = if count > 1 { format!(" table:number-columns-repeated=\"{count}\"") } else { String::new() };
    format!("<table:table-cell{style}{repeat}/>")
}

/// The cells of one row in column order: blank gaps, then each position, with a run of identical
/// plain cells written once with a repeat count, and blank ones up to column `end`.
fn row_cells(ctx: &mut Ctx, sheet: &Sheet, row: u32, slots: Option<&BTreeMap<u32, Slot<'_>>>, row_style: Option<&str>, end: u32) -> String {
    // Each position is rendered once, so what it reports to the losses is counted once.
    let rendered: Vec<(u32, String, bool)> = slots
        .into_iter()
        .flatten()
        .map(|(&col, &slot)| {
            let (xml, plain) = slot_xml(ctx, sheet, CellRef::new(row, col), slot, row_style);
            (col, xml, plain)
        })
        .collect();
    let mut out = String::new();
    let mut next = 0u32;
    let mut i = 0;
    while i < rendered.len() {
        let (col, xml, plain) = &rendered[i];
        if *col > next {
            out.push_str(&empty_cells(col - next, row_style));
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
    if next < end {
        out.push_str(&empty_cells(end - next, row_style));
    }
    out
}

/// A cell's element with a repeat count inserted in its start tag.
fn with_repeat(xml: &str, repeat: u32) -> String {
    let tag = if xml.starts_with("<table:covered-table-cell") { "<table:covered-table-cell" } else { "<table:table-cell" };
    xml.replacen(tag, &format!("{tag} table:number-columns-repeated=\"{repeat}\""), 1)
}

/// The XML of one position, and whether it may repeat (a plain cell).
fn slot_xml(ctx: &mut Ctx, sheet: &Sheet, addr: CellRef, slot: Slot<'_>, row_style: Option<&str>) -> (String, bool) {
    match slot {
        // What a merge covers is not shown, and it is still what the formulas read.
        Slot::Covered(cell) => cell_xml(ctx, sheet, addr, cell, None, row_style),
        Slot::Cell { cell, rows, cols } => cell_xml(ctx, sheet, addr, cell, Some((rows, cols)), row_style),
    }
}

/// A cell's element. `span` is the size of a merge at its anchor, and `None` for a cell a merge covers. A cell in the
/// default style names it when its row (`row_style`) or its column has another.
fn cell_xml(ctx: &mut Ctx, sheet: &Sheet, addr: CellRef, cell: Option<&Cell>, span: Option<(u32, u32)>, row_style: Option<&str>) -> (String, bool) {
    let wb = ctx.wb;
    let covered = span.is_none();
    let span = span.unwrap_or((1, 1));
    let mut attrs = String::new();
    let mut plain = span == (1, 1);
    if let Some(name) = row_style.filter(|_| cell.is_none()) {
        attrs.push_str(&format!(" table:style-name=\"{}\"", esc_attr(name)));
    }
    if let Some(cell) = cell {
        let in_styled = row_style.is_some() || sheet.cols.get(&addr.col).and_then(|l| l.style).is_some();
        let style = match cell.style {
            StyleId::DEFAULT if in_styled => Some("Default".to_string()),
            StyleId::DEFAULT => None,
            id => Some(ctx.autos.cell(wb, id, &mut ctx.losses)),
        };
        if let Some(name) = style {
            attrs.push_str(&format!(" table:style-name=\"{}\"", esc_attr(&name)));
        }
        if cell.formula.is_some() {
            plain = false;
        }
        attrs.push_str(&formula_attrs(ctx, sheet, cell.formula.as_deref(), addr));
        attrs.push_str(&value_attrs(ctx, wb, cell, cell.formula.is_some()));
    }
    let note = sheet.comments.get(&addr).filter(|_| !covered);
    let link = sheet.hyperlinks.get(&addr).filter(|_| !covered);
    if note.is_some() || link.is_some() {
        plain = false;
    }
    if let Some(name) = ctx.cell_validation.get(&addr).filter(|_| !covered) {
        attrs.push_str(&format!(" table:content-validation-name=\"{}\"", esc_attr(name)));
    }
    if span != (1, 1) {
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
    // The formats of parts of the text, when they join to the text the cell shows: each becomes a span. So does all of a
    // raised or lowered text: LibreOffice has such letters in the text of a cell and not in its style.
    let text = cell.filter(|c| matches!(c.value, Value::Text(_)) && c.formula.is_none());
    let own = &ctx.wb.styles.get(cell.map_or(StyleId::DEFAULT, |c| c.style)).font;
    let raised = (text.is_some() && own.vert != VertAlign::Baseline).then_some(own);
    let parts: Option<Vec<(Option<String>, String)>> = match cell.and_then(Cell::rich_runs) {
        Some(runs) if runs.iter().flat_map(|r| r.text.chars()).eq(shown.chars()) => {
            Some(runs.iter().map(|r| (r.font.as_ref().or(raised).map(|f| ctx.autos.run(f, own, &ctx.wb.theme)), r.text.clone())).collect())
        }
        _ => raised.map(|font| vec![(Some(ctx.autos.run(font, own, &ctx.wb.theme)), shown.clone())]),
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
    let tag = if covered { "table:covered-table-cell" } else { "table:table-cell" };
    let xml = if inner.is_empty() { format!("<{tag}{attrs}/>") } else { format!("<{tag}{attrs}>{inner}</{tag}>") };
    (xml, plain)
}

/// `table:formula` for the formula of the cell at `at`, and the size of the matrix it stands in when it is an
/// array formula, fills more cells than its own or takes arrays where a formula outside a matrix takes one
/// value. A formula with no OpenFormula spelling is left out: the cell keeps its value, and the save reports it.
fn formula_attrs(ctx: &mut Ctx, sheet: &Sheet, formula: Option<&Formula>, at: CellRef) -> String {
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
    let mut matrix = f.array.or_else(|| sheet.spill_ranges.get(&at).copied().filter(|r| !r.is_single()));
    let single;
    let expr = match f.array.is_none().then(|| array_formula::export(ctx.wb, ctx.sheet, at, f, ctx.functions, &mut ctx.names)) {
        None | Some(Export::Unchanged) => expr,
        Some(Export::Dynamic) => {
            matrix = matrix.or(Some(RangeRef::cell(at)));
            expr
        }
        // Without the `@` that a formula outside a matrix implies.
        Some(Export::Legacy(e)) => {
            single = e;
            &single
        }
    };
    match formula::formula_text(ctx.wb, Some((ctx.sheet, at)), expr, &mut ctx.losses) {
        Ok(text) => {
            formula::unknown_functions(expr, &mut ctx.losses.unknown_functions);
            let mut attrs = format!(" table:formula=\"{}\"", esc_attr_counted(&text, &mut ctx.losses.text));
            if let Some(range) = matrix {
                let (cols, rows) = (range.width(), range.height());
                attrs.push_str(&format!(" table:number-matrix-columns-spanned=\"{cols}\" table:number-matrix-rows-spanned=\"{rows}\""));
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
    if n.fract() == 0.0 {
        return Some(format!("{:04}-{:02}-{:02}", d.year, d.month, d.day));
    }
    let since = if wb.date_system == DateSystem::D1904 { crate::ods::calc::DAYS_TO_1904 } else { 0.0 };
    to_the_second(n.fract(), |clock, rest| {
        // A clock that rounds to the next midnight is on the next day.
        let d = gridcraft_core::date::datetime_from_serial(wb.date_system, n.floor() + (clock / DAY) as f64)?;
        let clock = clock % DAY;
        let text = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{rest}", d.year, d.month, d.day, clock / 3600, (clock / 60) % 60, clock % 60);
        let read = craft_ods::date_serial(&text).map(|(serial, _)| serial - since);
        Some((text, read == Some(n)))
    })
}

/// The seconds of a day.
const DAY: u64 = 86_400;
/// How many decimals of a second a time is written with, the first of them that reads back as the same number.
const DECIMALS: [u32; 4] = [0, 3, 6, 9];

/// A time of `days` days as `write` writes it from its whole seconds and the decimals of the last one (`.25`, or nothing). It
/// says too whether what it wrote reads back as the same number: the time gets as many decimals as that takes.
fn to_the_second(days: f64, write: impl Fn(u64, &str) -> Option<(String, bool)>) -> Option<String> {
    let mut last = None;
    for decimals in DECIMALS {
        let parts = 10u64.pow(decimals);
        let ticks = (days * DAY as f64 * parts as f64).round() as u64;
        let rest = if ticks.is_multiple_of(parts) { String::new() } else { format!(".{:0width$}", ticks % parts, width = decimals as usize) };
        let (text, same) = write(ticks / parts, rest.trim_end_matches('0'))?;
        if same {
            return Some(text);
        }
        last = Some(text);
    }
    last
}

/// Most days a spreadsheet time may hold: the last day a spreadsheet counts, the reader's limit too.
const MAX_DURATION_DAYS: f64 = 2_958_465.0;

/// A time as an ISO 8601 duration (`PT12H30M00.5S`). A negative time, or one past the last day a
/// spreadsheet counts, is written as a number and keeps its format.
fn duration(n: f64) -> Option<String> {
    if !n.is_finite() || !(0.0..=MAX_DURATION_DAYS).contains(&n) {
        return None;
    }
    to_the_second(n, |total, rest| {
        let text = format!("PT{}H{:02}M{:02}{rest}S", total / 3600, (total / 60) % 60, total % 60);
        let same = craft_ods::duration_days(&text) == Some(n);
        Some((text, same))
    })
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
    // The note's date is its last change; the dates before it are a comment's history, which the file has no place for.
    if note.dates.len() > 1 {
        ctx.losses.features.insert("the earlier dates of a comment");
    }
    let losses = &mut ctx.losses.text;
    let date = note.dates.last().filter(|d| !d.is_empty()).map_or(String::new(), |d| format!("<dc:date>{}</dc:date>", esc_counted(d, losses)));
    format!("<office:annotation office:display=\"{shown}\"><dc:creator>{}</dc:creator>{date}{text}</office:annotation>", esc_counted(&author, losses))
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
        (!sheet.ignored_errors.is_empty(), "the errors marked to be ignored"),
        (!sheet.slicers.is_empty(), "slicers"),
        (!sheet.controls.is_empty(), "form controls"),
        (!sheet.kept_objects.is_empty(), "objects kept from the file"),
        (sheet.tables.iter().any(|t| !t.style.is_empty()), "table styles"),
        (sheet.tables.iter().any(|t| t.banded_rows || t.banded_cols || t.first_col || t.last_col), "table style options"),
        (sheet.tables.iter().any(|t| t.columns.iter().any(|c| c.formula.is_some())), "calculated table columns"),
        (sheet.tables.iter().any(|t| t.table_type.is_some() || t.connection_id.is_some() || t.query_table.is_some()), "XML-mapped and query tables"),
        (sheet.hyperlinks.values().any(|h| h.tooltip.is_some()), "hyperlink tooltips"),
    ];
    for (present, what) in kinds {
        if present {
            losses.features.insert(what);
        }
    }
    if let Some(p) = &sheet.protection {
        for name in protection::unsaved(p) {
            losses.features.insert(name);
        }
    }
    print_losses(&sheet.print, losses);
}

/// The print settings the file cannot hold, one name each. The page setup, the print area, the
/// repeated rows and columns, the breaks and whether the sheet prints are written.
fn print_losses(print: &PrintSettings, losses: &mut Losses) {
    let kinds = [
        (print.draft, "draft printing"),
        (print.black_and_white == Some(true), "black-and-white printing"),
        (print.error_print_mode.is_some_and(|m| m != gridcraft_model::ErrorPrintMode::Displayed), "error display when printing"),
        (print.note_print_mode == Some(gridcraft_model::NotePrintMode::AtEnd), "notes printed at the end of the sheet"),
        (!print.hf_scale_with_doc, "headers and footers that do not scale with the document"),
        (!print.hf_align_with_margins, "headers and footers not aligned with the margins"),
    ];
    for (present, what) in kinds {
        if present {
            losses.features.insert(what);
        }
    }
}
