//! The PivotTables of `table:data-pilot-tables`, read into the sheets' PivotTable definitions.
//! LibreOffice keeps a table's source, output area, fields, items, sorts, subtotals and value
//! functions here. Its report cells are read as plain cells like any others, and the engine
//! rebuilds the report on the next refresh, so nothing is recomputed on open. What the model
//! cannot hold is left out and counted as unread: LibreOffice's own group fields, sorts by a value
//! in a column scope, manual item order and the value functions the model has no name for.

use std::sync::Arc;

use craft_xml::El;
use gridcraft_core::CellRef;
use gridcraft_model::{PivotDateGroup, PivotField, PivotFilter, PivotFunc, PivotLayout, PivotShowAs, PivotSort, PivotTable, PivotValue, Workbook};

use super::SheetMap;
use super::database::address;
use super::xml::attr;
use crate::IoError;
use crate::pivot::{MAX_FIELDS, func_caption};

/// Most PivotTables read from one document; the rest are counted and left out.
const MAX_PIVOTS: usize = 4_096;

/// One PivotTable of the file, with the index of the sheet its output sits on.
pub(super) struct Pending {
    sheet: usize,
    pivot: PivotTable,
}

/// The PivotTables of a `table:data-pilot-tables` element. A table that cannot be read (no source
/// the workbook has, no output area) is left out and counted in `unread`.
pub(super) fn read_block(el: &El, sheets: &SheetMap, finals: &[String], unread: &mut u64) -> Result<Vec<Pending>, IoError> {
    let mut out = Vec::new();
    for table in el.elements().filter(|c| c.name == "table:data-pilot-table") {
        if out.len() >= MAX_PIVOTS {
            *unread += 1;
            continue;
        }
        match table_of(table, sheets, finals, unread)? {
            Some(p) => out.push(p),
            None => *unread += 1,
        }
    }
    Ok(out)
}

/// Attaches the read PivotTables to their sheets. A table whose output area overlaps one already
/// attached is left out: two reports cannot occupy the same cells, so the first one wins.
pub(super) fn apply(wb: &mut Workbook, pending: Vec<Pending>, unread: &mut u64) {
    let mut next_id = 1u32;
    for p in pending {
        let Some(sheet) = wb.sheets.get_mut(p.sheet) else {
            *unread += 1;
            continue;
        };
        let overlaps = |q: &PivotTable| match (q.last_range, p.pivot.last_range) {
            (Some(a), Some(b)) => a.intersects(&b),
            _ => false,
        };
        if sheet.pivots.iter().any(overlaps) {
            *unread += 1;
            continue;
        }
        let mut pt = p.pivot;
        pt.id = next_id;
        next_id = next_id.saturating_add(1);
        Arc::make_mut(sheet).pivots.push(pt);
    }
}

/// One `table:data-pilot-table`, or `None` when its name, source or output area is not read.
fn table_of(el: &El, sheets: &SheetMap, finals: &[String], unread: &mut u64) -> Result<Option<Pending>, IoError> {
    let Some(name) = attr(el, "table:name")? else { return Ok(None) };
    let Some(target) = attr(el, "table:target-range-address")? else { return Ok(None) };
    let Some((sheet, area)) = address(target, sheets, finals) else { return Ok(None) };
    let Some(source) = source_of(el, sheets, finals)? else { return Ok(None) };
    let mut pt = PivotTable { name: name.to_string(), source, ..PivotTable::default() };
    pt.last_range = Some(area);
    let grand = attr(el, "table:grand-total")?;
    pt.grand_totals_rows = matches!(grand, None | Some("both") | Some("column"));
    pt.grand_totals_cols = matches!(grand, None | Some("both") | Some("row"));
    pt.enable_show_details = attr(el, "table:drill-down-on-double-click")? != Some("false");
    pt.grand_total_caption = match el.elements().find(|c| c.name == "tableooo:data-pilot-grand-total") {
        Some(g) => attr(g, "tableooo:display-name")?.filter(|c| !c.is_empty()).map(str::to_string),
        None => None,
    };
    let fields: Vec<&El> = el.elements().filter(|c| c.name == "table:data-pilot-field").take(MAX_FIELDS.saturating_add(1)).collect();
    if fields.len() > MAX_FIELDS {
        *unread += 1;
    }
    let mut read = Fields::default();
    for f in fields.into_iter().take(MAX_FIELDS) {
        read.field(f, unread)?;
    }
    // The output starts `pages + 1` rows below the area: a blank row after the report filters.
    // LibreOffice adds one more row, its "Filter" caption, unless the filter button is off.
    let pages = read.pages;
    read.finish(&mut pt, unread);
    let filter_row = u32::from(pages > 0 && attr(el, "table:show-filter-button")? != Some("false"));
    let above = if pages == 0 { 0 } else { pages.saturating_add(1).saturating_add(filter_row) };
    pt.anchor = CellRef::new(area.start.row.saturating_add(above), area.start.col);
    Ok(Some(Pending { sheet, pivot: pt }))
}

/// The source of a table, as the model writes it: `Sheet!A1:C9`. A source that is not a cell range
/// of a sheet the workbook has (a database range, another document) is `None`.
fn source_of(el: &El, sheets: &SheetMap, finals: &[String]) -> Result<Option<String>, IoError> {
    let Some(src) = el.elements().find(|c| c.name == "table:source-cell-range") else { return Ok(None) };
    let Some(cells) = attr(src, "table:cell-range-address")? else { return Ok(None) };
    let Some((sheet, range)) = address(cells, sheets, finals) else { return Ok(None) };
    let name = finals.get(sheet).map(String::as_str).unwrap_or_default();
    Ok(Some(format!("{}!{}:{}", sheet_ref(name), range.start.a1(), range.end.a1())))
}

/// A sheet name as a formula names it: bare when it is plain, in quotes otherwise.
fn sheet_ref(name: &str) -> String {
    if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        name.to_string()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

/// The fields of one table, collected in document order and placed into the model at the end.
#[derive(Default)]
struct Fields {
    /// Row and column fields in document order: (is row, field, own subtotals, sort-by caption).
    axis: Vec<(bool, PivotField, bool, Option<String>)>,
    /// Value fields, each with the captions a sort-by may name it by.
    values: Vec<(PivotValue, Vec<String>)>,
    /// Report filters of the page fields, then the hidden-item filters of the axis fields.
    filters: Vec<PivotFilter>,
    /// Lower-cased names of the fields that have a filter, so a field gets one.
    filtered: Vec<String>,
    /// Report filters read from page fields.
    pages: u32,
    /// Row fields read so far, which place Σ Values among them.
    rows_seen: usize,
    /// Σ Values on rows, after this many row fields (`None` = on columns).
    values_on_rows: Option<usize>,
    /// The layout and subtotal position of the first axis field, which the table takes.
    layout: Option<(PivotLayout, bool)>,
}

impl Fields {
    /// Reads one `table:data-pilot-field`.
    fn field(&mut self, f: &El, unread: &mut u64) -> Result<(), IoError> {
        if attr(f, "table:is-data-layout-field")? == Some("true") {
            if attr(f, "table:orientation")? == Some("row") {
                self.values_on_rows = Some(self.rows_seen);
            }
            return Ok(());
        }
        let Some(name) = attr(f, "table:source-field-name")? else { return Ok(()) };
        let level = level(f);
        match attr(f, "table:orientation")? {
            Some(orientation @ ("row" | "column")) => self.axis_field(f, name, orientation == "row", level, unread),
            Some("page") => {
                let items = members(level)?;
                let selected = shown_if_hidden(&items);
                if selected.as_ref().is_some_and(Vec::is_empty) {
                    *unread += 1;
                    return Ok(());
                }
                self.pages = self.pages.saturating_add(1);
                self.filters.push(PivotFilter { source_col: name.to_string(), selected, slicer: false });
                Ok(())
            }
            Some("data") => self.value(f, name, unread),
            _ => Ok(()),
        }
    }

    /// A row or column field: its sort, its collapsed items, its subtotals, and the hidden items
    /// it filters. The first axis field's layout is the table's.
    fn axis_field(&mut self, f: &El, name: &str, is_row: bool, level: Option<&El>, unread: &mut u64) -> Result<(), IoError> {
        let Some(date_group) = date_group(f)? else {
            *unread += 1;
            return Ok(());
        };
        let (sort, sort_by) = sort_of(level, unread)?;
        let mut field = PivotField { source_col: name.to_string(), sort, date_group, ..PivotField::default() };
        field.caption = attr(f, "tableooo:display-name")?.filter(|c| !c.is_empty()).map(str::to_string);
        field.repeat_labels = level.is_some_and(|l| l.attr("calcext:repeat-item-labels") == Some("true"));
        let items = members(level)?;
        field.collapsed_items = items.iter().filter(|m| !m.expanded).map(|m| m.name.clone()).collect();
        self.hidden_items(name, &items, unread);
        if is_row {
            self.rows_seen += 1;
        }
        if self.layout.is_none() {
            self.layout = Some(layout_of(level)?);
        }
        self.axis.push((is_row, field, subtotals_on(level)?, sort_by));
        Ok(())
    }

    /// The hidden items of an axis field become a filter on it, unless the field has one already.
    fn hidden_items(&mut self, name: &str, items: &[Member], unread: &mut u64) {
        let Some(shown) = shown_if_hidden(items) else { return };
        if shown.is_empty() {
            *unread += 1;
            return;
        }
        let key = name.to_lowercase();
        if self.filtered.contains(&key) {
            return;
        }
        self.filtered.push(key);
        self.filters.push(PivotFilter { source_col: name.to_string(), selected: Some(shown), slicer: false });
    }

    /// A value field: its function, its caption and its show-values-as.
    fn value(&mut self, f: &El, source: &str, unread: &mut u64) -> Result<(), IoError> {
        let (func, word) = match func_of(attr(f, "table:function")?) {
            Some(known) => known,
            None => {
                *unread += 1;
                (PivotFunc::Sum, "Sum")
            }
        };
        let display = attr(f, "tableooo:display-name")?.filter(|c| !c.is_empty()).map(str::to_string);
        let name = display.clone().unwrap_or_else(|| format!("{} of {source}", func_caption(func)));
        let show_as = show_as_of(f, unread)?;
        // A sort-by may name the value by its caption, or by LibreOffice's default one ("Sum - Sales").
        let captions = vec![display.unwrap_or_default(), format!("{word} - {source}")];
        let value = PivotValue { source_col: source.to_string(), func, name, show_as, number_format: None };
        self.values.push((value, captions));
        Ok(())
    }

    /// Places the fields into the table. The sort-by captions name a value; one that names none is
    /// counted and the field sorts by its labels.
    fn finish(self, pt: &mut PivotTable, unread: &mut u64) {
        let table_subtotals = self.axis.first().is_some_and(|a| a.2);
        pt.subtotals = table_subtotals;
        if let Some((layout, top)) = self.layout {
            pt.layout = layout;
            pt.subtotals_top = top;
        }
        for (is_row, mut field, own, sort_by) in self.axis {
            field.subtotal = (own != table_subtotals).then_some(own);
            if let Some(caption) = sort_by {
                let found = self.values.iter().find(|(_, captions)| captions.contains(&caption));
                if found.is_none() {
                    *unread += 1;
                }
                field.sort_by = found.map(|(v, _)| v.name.clone());
            }
            if is_row {
                pt.rows.push(field);
            } else {
                pt.columns.push(field);
            }
        }
        pt.values = self.values.iter().map(|(v, _)| v.clone()).collect();
        pt.values_on_rows = self.values_on_rows.is_some();
        pt.values_position = self.values_on_rows.filter(|p| *p < pt.rows.len());
        pt.filters = self.filters;
    }
}

/// One item of a field's member list.
struct Member {
    name: String,
    shown: bool,
    expanded: bool,
}

/// The `table:data-pilot-level` of a field, which holds its members, sort, subtotals and layout.
fn level(f: &El) -> Option<&El> {
    f.elements().find(|c| c.name == "table:data-pilot-level")
}

/// The items of a field, as its level lists them. An item the list leaves out is shown. Every item
/// is read, with no count to stop at: the capture of the block the list sits in already bounds it
/// (`xml::Capture`), and a cut would show or expand the items past it wrongly.
fn members(level: Option<&El>) -> Result<Vec<Member>, IoError> {
    let Some(list) = level.and_then(|l| l.elements().find(|c| c.name == "table:data-pilot-members")) else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for m in list.elements().filter(|c| c.name == "table:data-pilot-member") {
        let Some(name) = attr(m, "table:name")? else { continue };
        out.push(Member {
            name: name.to_string(),
            shown: attr(m, "table:display")? != Some("false"),
            expanded: attr(m, "table:show-details")? != Some("false"),
        });
    }
    Ok(out)
}

/// The shown items, when some listed item is hidden; `None` when every listed item is shown.
fn shown_if_hidden(items: &[Member]) -> Option<Vec<String>> {
    if items.iter().all(|m| m.shown) {
        return None;
    }
    Some(items.iter().filter(|m| m.shown).map(|m| m.name.clone()).collect())
}

/// The sort of an axis field, and the caption of the value a sort by value names. LibreOffice's
/// "manual" sort is the source order. A sort by value with no name, or an empty one (which would
/// match the empty caption of a value that has none), keeps its direction, sorts by the labels and
/// is counted in `unread`, as a name that matches no value is.
fn sort_of(level: Option<&El>, unread: &mut u64) -> Result<(PivotSort, Option<String>), IoError> {
    let Some(info) = level.and_then(|l| l.elements().find(|c| c.name == "table:data-pilot-sort-info")) else {
        return Ok((PivotSort::None, None));
    };
    let dir = if attr(info, "table:order")? == Some("descending") { PivotSort::Desc } else { PivotSort::Asc };
    match attr(info, "table:sort-mode")? {
        Some("name") => Ok((dir, None)),
        Some("data") => match attr(info, "table:data-field")?.filter(|name| !name.is_empty()) {
            Some(name) => Ok((dir, Some(name.to_string()))),
            None => {
                *unread += 1;
                Ok((dir, None))
            }
        },
        _ => Ok((PivotSort::None, None)),
    }
}

/// Whether a field's level lists subtotals: any function other than LibreOffice's "auto" and "none".
fn subtotals_on(level: Option<&El>) -> Result<bool, IoError> {
    let Some(list) = level.and_then(|l| l.elements().find(|c| c.name == "table:data-pilot-subtotals")) else { return Ok(false) };
    for s in list.elements().filter(|c| c.name == "table:data-pilot-subtotal") {
        if !matches!(attr(s, "table:function")?, None | Some("auto") | Some("none")) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The layout of the table, and whether its subtotals sit at the top. LibreOffice writes the compact
/// layout as tabular with a compact marker; a level with no layout is compact.
fn layout_of(level: Option<&El>) -> Result<(PivotLayout, bool), IoError> {
    let Some(info) = level.and_then(|l| l.elements().find(|c| c.name == "table:data-pilot-layout-info")) else {
        return Ok((PivotLayout::Compact, true));
    };
    if attr(info, "loext:layout-mode")? == Some("compact-layout") {
        return Ok((PivotLayout::Compact, true));
    }
    Ok(match attr(info, "table:layout-mode")? {
        Some("tabular-layout") => (PivotLayout::Tabular, true),
        Some("outline-subtotals-top") => (PivotLayout::Outline, true),
        Some("outline-subtotals-bottom") => (PivotLayout::Outline, false),
        _ => (PivotLayout::Compact, true),
    })
}

/// The date grouping of a field from its `table:data-pilot-groups`. `None` for a grouping the model
/// has no name for, which leaves the field out.
fn date_group(f: &El) -> Result<Option<PivotDateGroup>, IoError> {
    let Some(g) = f.elements().find(|c| c.name == "table:data-pilot-groups") else { return Ok(Some(PivotDateGroup::None)) };
    Ok(match attr(g, "table:grouped-by")? {
        Some("years") => Some(PivotDateGroup::Years),
        Some("quarters") => Some(PivotDateGroup::Quarters),
        Some("months") => Some(PivotDateGroup::Months),
        Some("days") => Some(PivotDateGroup::Days),
        _ => None,
    })
}

/// The function of a value field and the word LibreOffice uses for it in a caption. `auto` sums.
fn func_of(name: Option<&str>) -> Option<(PivotFunc, &'static str)> {
    Some(match name {
        None | Some("auto") | Some("sum") => (PivotFunc::Sum, "Sum"),
        Some("average") => (PivotFunc::Average, "Average"),
        Some("count") => (PivotFunc::Count, "Count"),
        Some("countnums") => (PivotFunc::CountNumbers, "Count"),
        Some("max") => (PivotFunc::Max, "Max"),
        Some("min") => (PivotFunc::Min, "Min"),
        Some("product") => (PivotFunc::Product, "Product"),
        Some("stdev") => (PivotFunc::StdDev, "StdDev"),
        Some("stdevp") => (PivotFunc::StdDevP, "StdDevP"),
        Some("var") => (PivotFunc::Var, "Var"),
        Some("varp") => (PivotFunc::VarP, "VarP"),
        Some(_) => return None,
    })
}

/// The show-values-as of a value field. A transform the model has no name for is counted, and the
/// value is shown as it is.
fn show_as_of(f: &El, unread: &mut u64) -> Result<PivotShowAs, IoError> {
    let Some(r) = f.elements().find(|c| c.name == "table:data-pilot-field-reference") else { return Ok(PivotShowAs::Normal) };
    Ok(match attr(r, "table:type")? {
        None | Some("none") => PivotShowAs::Normal,
        Some("total-percentage") => PivotShowAs::PercentOfGrandTotal,
        Some("column-percentage") => PivotShowAs::PercentOfColumnTotal,
        Some("row-percentage") => PivotShowAs::PercentOfRowTotal,
        Some("running-total") => PivotShowAs::RunningTotal,
        Some(_) => {
            *unread += 1;
            PivotShowAs::Normal
        }
    })
}
