//! The PivotTables of the sheets, written as `table:data-pilot-tables` the way LibreOffice keeps
//! them. The report's cells are written with the sheets, so a reader that does not know PivotTables
//! still shows the report; LibreOffice and the reader rebuild the definition from these elements.
//!
//! A PivotTable's output starts below its report filters, as the engine lays it out: a blank row
//! after the filters, and the filter caption row is off (`table:show-filter-button="false"`). A
//! filter on an axis field is the field's hidden items: its members list every item, so a reader
//! sees which ones are shown. What the file cannot say is named in the losses.

use std::collections::{HashMap, HashSet};

use craft_xml::esc_attr;
use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::{
    PivotDateGroup, PivotField, PivotFilter, PivotFunc, PivotLayout, PivotShowAs, PivotSort, PivotTable, PivotValue, Sheet, Workbook,
};

use super::Ctx;
use super::database::sheet_ref;
use crate::pivot::func_caption;
use crate::pivot::write::resolve_source;

/// The `table:data-pilot-tables` of the workbook, or nothing when no sheet has a PivotTable.
pub(super) fn block(ctx: &mut Ctx, wb: &Workbook) -> String {
    let mut out = String::new();
    for (index, sheet) in wb.sheets.iter().enumerate() {
        for pt in &sheet.pivots {
            match table(ctx, wb, index, sheet, pt) {
                Some(xml) => out.push_str(&xml),
                None => {
                    ctx.losses.features.insert("PivotTables whose source the file cannot name");
                }
            }
        }
    }
    if out.is_empty() { String::new() } else { format!("<table:data-pilot-tables>{out}</table:data-pilot-tables>") }
}

/// Whether a field is in the Rows or Columns area (its name ignores case and outer blanks).
fn on_axis(pt: &PivotTable, name: &str) -> bool {
    pt.rows.iter().chain(pt.columns.iter()).any(|f| same_name(&f.source_col, name))
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// The report filters: the filters on fields that are not on an axis.
fn page_filters(pt: &PivotTable) -> Vec<&PivotFilter> {
    pt.filters.iter().filter(|f| !on_axis(pt, &f.source_col)).collect()
}

/// The rows above the output's body: the report filters and the blank row after them.
fn above(pt: &PivotTable) -> u32 {
    let pages = page_filters(pt).len();
    if pages == 0 { 0 } else { (pages as u32).saturating_add(1) }
}

/// One `table:data-pilot-table`, or `None` when its source is not a range of the workbook.
fn table(ctx: &mut Ctx, wb: &Workbook, index: usize, sheet: &Sheet, pt: &PivotTable) -> Option<String> {
    let (src_index, src_range, _) = resolve_source(wb, &pt.source, index, 0)?;
    let src = wb.sheet(src_index)?;
    let area = pt.last_range.unwrap_or_else(|| {
        let row = pt.anchor.row.saturating_sub(above(pt));
        RangeRef::new(CellRef::new(row, pt.anchor.col), CellRef::new(row, pt.anchor.col))
    });
    let sheet_name = sheet_ref(&sheet.name);
    let target = format!("{sheet_name}.{}:{sheet_name}.{}", area.start.a1(), area.end.a1());
    let src_name = sheet_ref(&src.name);
    let source = format!("{src_name}.{}:{src_name}.{}", src_range.start.a1(), src_range.end.a1());
    let mut attrs = format!(
        " table:name=\"{}\" table:application-data=\"\" table:target-range-address=\"{}\" table:show-filter-button=\"false\"",
        esc_attr(&pt.name),
        esc_attr(&target)
    );
    let grand = grand_totals(pt);
    if grand != "both" {
        attrs.push_str(&format!(" table:grand-total=\"{grand}\""));
    }
    if !pt.enable_show_details {
        attrs.push_str(" table:drill-down-on-double-click=\"false\"");
    }
    let mut body = String::new();
    // The caption belongs to the grand totals the table shows; LibreOffice takes its orientation as
    // the grand totals' own, so it must say the same as `table:grand-total`.
    if let (Some(name), false) = (&pt.grand_total_caption, grand == "none") {
        body.push_str(&format!(
            "<tableooo:data-pilot-grand-total table:display=\"true\" table:orientation=\"{grand}\" tableooo:display-name=\"{}\"/>",
            esc_attr(name)
        ));
    }
    body.push_str(&format!("<table:source-cell-range table:cell-range-address=\"{}\"/>", esc_attr(&source)));
    let fields = Fields { pt, src, src_range, own_names: own_names(sheet, pt) };
    body.push_str(&fields.axis(ctx, &pt.rows, true));
    body.push_str(&fields.axis(ctx, &pt.columns, false));
    for filter in page_filters(pt) {
        body.push_str(&fields.page(ctx, filter));
    }
    body.push_str(&fields.values(ctx));
    losses(ctx, pt);
    Some(format!("<table:data-pilot-table{attrs}>{body}</table:data-pilot-table>"))
}

/// The grand totals of a PivotTable in LibreOffice's words: `column` is the Grand Total column
/// (the row totals), `row` the Grand Total row; `both` is the default and is not written.
fn grand_totals(pt: &PivotTable) -> &'static str {
    match (pt.grand_totals_rows, pt.grand_totals_cols) {
        (true, true) => "both",
        (true, false) => "column",
        (false, true) => "row",
        (false, false) => "none",
    }
}

/// The fields of one table, with what the writer needs of the source to name its items.
struct Fields<'a> {
    pt: &'a PivotTable,
    src: &'a Sheet,
    src_range: RangeRef,
    /// The names the report shows of values whose file gives them none, by their column.
    own_names: HashMap<String, Vec<String>>,
}

impl Fields<'_> {
    /// The Rows or Columns fields, with Σ Values where the table keeps it on this axis.
    fn axis(&self, ctx: &mut Ctx, fields: &[PivotField], rows: bool) -> String {
        let data_layout = self.data_layout(rows);
        // Σ Values on rows sits after the row fields it follows; on columns it comes last.
        let at = match (rows, self.pt.values_position) {
            (true, Some(p)) => p.min(fields.len()),
            _ => fields.len(),
        };
        let mut out = String::new();
        for (i, f) in fields.iter().enumerate() {
            if i == at {
                out.push_str(&data_layout);
            }
            out.push_str(&self.axis_field(ctx, f, rows));
        }
        if at >= fields.len() {
            out.push_str(&data_layout);
        }
        out
    }

    /// The Σ Values field, on the axis the table keeps it on, when there are values to choose between.
    fn data_layout(&self, rows: bool) -> String {
        if self.pt.values.len() < 2 || self.pt.values_on_rows != rows {
            return String::new();
        }
        let orientation = if rows { "row" } else { "column" };
        format!(
            "<table:data-pilot-field table:source-field-name=\"\" table:is-data-layout-field=\"true\" table:orientation=\"{orientation}\" table:used-hierarchy=\"-1\" table:function=\"auto\"><table:data-pilot-level calcext:repeat-item-labels=\"false\"/></table:data-pilot-field>"
        )
    }

    /// A Rows or Columns field: its sort, subtotals, layout, caption and the members a filter or a
    /// collapse changes.
    fn axis_field(&self, ctx: &mut Ctx, f: &PivotField, rows: bool) -> String {
        if f.date_group != PivotDateGroup::None {
            ctx.losses.features.insert("date groups of PivotTables");
        }
        let orientation = if rows { "row" } else { "column" };
        let selected = self.pt.filters.iter().find(|x| same_name(&x.source_col, &f.source_col)).and_then(|x| x.selected.as_deref());
        if f.number_format.is_some() {
            ctx.losses.features.insert("number formats of PivotTable fields");
        }
        let members = self.members(ctx, &f.source_col, selected, &f.collapsed_items);
        let caption = f.caption.as_ref().map(|c| format!(" tableooo:display-name=\"{}\"", esc_attr(c))).unwrap_or_default();
        let repeat = if f.repeat_labels { "true" } else { "false" };
        let subtotals = if f.subtotal.unwrap_or(self.pt.subtotals) { "sum" } else { "auto" };
        let sort = self.sort_info(ctx, f);
        format!(
            "<table:data-pilot-field table:source-field-name=\"{}\"{caption} table:orientation=\"{orientation}\" table:used-hierarchy=\"-1\" table:function=\"auto\"><table:data-pilot-level table:show-empty=\"false\" calcext:repeat-item-labels=\"{repeat}\"><table:data-pilot-subtotals><table:data-pilot-subtotal table:function=\"{subtotals}\"/></table:data-pilot-subtotals>{members}{sort}{layout}</table:data-pilot-level></table:data-pilot-field>",
            esc_attr(&f.source_col),
            layout = self.layout_info()
        )
    }

    /// A report filter: a page field whose members say which items it shows.
    fn page(&self, ctx: &mut Ctx, filter: &PivotFilter) -> String {
        let members = self.members(ctx, &filter.source_col, filter.selected.as_deref(), &[]);
        format!(
            "<table:data-pilot-field table:source-field-name=\"{}\" table:orientation=\"page\" table:used-hierarchy=\"-1\" table:function=\"auto\"><table:data-pilot-level table:show-empty=\"false\" calcext:repeat-item-labels=\"false\">{members}</table:data-pilot-level></table:data-pilot-field>",
            esc_attr(&filter.source_col)
        )
    }

    /// The members of a field. A field with a selection lists every item, the hidden ones with
    /// `display="false"`, so a reader sees the shown ones; a field with only collapsed items lists
    /// those alone. Each listed item carries `show-details="false"` when it is collapsed.
    fn members(&self, ctx: &mut Ctx, field: &str, selected: Option<&[String]>, collapsed: &[String]) -> String {
        if selected.is_none() && collapsed.is_empty() {
            return String::new();
        }
        let Some(items) = item_labels(self.src, self.src_range, field) else {
            ctx.losses.features.insert("PivotTable filters on fields the source does not have");
            return String::new();
        };
        // Set lookups, so the work grows with the items and not with their square.
        let shown: Option<HashSet<&str>> = selected.map(|s| s.iter().map(String::as_str).collect());
        let folded_items: HashSet<&str> = collapsed.iter().map(String::as_str).collect();
        let mut out = String::new();
        for label in &items {
            let hidden = shown.as_ref().is_some_and(|s| !s.contains(label.as_str()));
            let folded = folded_items.contains(label.as_str());
            if shown.is_none() && !folded {
                continue;
            }
            let display = if hidden { " table:display=\"false\"" } else { "" };
            let details = if folded { " table:show-details=\"false\"" } else { "" };
            out.push_str(&format!("<table:data-pilot-member table:name=\"{}\"{display}{details}/>", esc_attr(label)));
        }
        if out.is_empty() {
            return String::new();
        }
        format!("<table:data-pilot-members>{out}</table:data-pilot-members>")
    }

    /// The sort of a field: its direction, and the value it sorts by (its caption).
    fn sort_info(&self, ctx: &mut Ctx, f: &PivotField) -> String {
        if !f.sort_scope.is_empty() {
            ctx.losses.features.insert("PivotTable sorts by a value in a column");
        }
        let order = if f.sort == PivotSort::Desc { "descending" } else { "ascending" };
        let mode = match (f.sort, &f.sort_by) {
            (PivotSort::None, _) => "table:sort-mode=\"manual\"".to_string(),
            (_, Some(by)) => {
                let value = self.pt.values.iter().find(|v| v.name.eq_ignore_ascii_case(by));
                let name = value.map_or_else(|| by.clone(), |v| self.own_name(v).map_or_else(|| caption(v), str::to_string));
                format!("table:sort-mode=\"data\" table:data-field=\"{}\"", esc_attr(&name))
            }
            (_, None) => "table:sort-mode=\"name\"".to_string(),
        };
        format!("<table:data-pilot-sort-info table:order=\"{order}\" {mode}/>")
    }

    /// The layout of the table, which each field repeats (the reader takes the first one's).
    fn layout_info(&self) -> String {
        let mode = match (self.pt.layout, self.pt.subtotals_top) {
            (PivotLayout::Compact, _) => " table:layout-mode=\"tabular-layout\" loext:layout-mode=\"compact-layout\"",
            (PivotLayout::Tabular, _) => " table:layout-mode=\"tabular-layout\"",
            (PivotLayout::Outline, true) => " table:layout-mode=\"outline-subtotals-top\"",
            (PivotLayout::Outline, false) => " table:layout-mode=\"outline-subtotals-bottom\"",
        };
        format!("<table:data-pilot-layout-info table:add-empty-lines=\"false\"{mode}/>")
    }

    /// The value fields: the function, the caption and the show-values-as.
    fn values(&self, ctx: &mut Ctx) -> String {
        let first = self.pt.rows.first().or(self.pt.columns.first()).map(|f| f.source_col.as_str());
        self.pt.values.iter().map(|v| self.value(ctx, v, first)).collect()
    }

    /// One value field. A share or a running total names the first axis field it is taken over.
    fn value(&self, ctx: &mut Ctx, v: &PivotValue, first: Option<&str>) -> String {
        let (func, lossy) = function_name(v.func);
        if lossy {
            ctx.losses.features.insert("distinct counts (written as counts)");
        }
        if v.number_format.is_some() {
            ctx.losses.features.insert("number formats of PivotTable fields");
        }
        let reference = match (show_as_name(v.show_as), first) {
            (Some(kind), Some(field)) => format!(
                "<table:data-pilot-field-reference table:type=\"{kind}\" table:field-name=\"{}\" table:member-type=\"none\"/>",
                esc_attr(field)
            ),
            (Some(_), None) => {
                ctx.losses.features.insert("PivotTable values shown as a share of a table without fields");
                String::new()
            }
            (None, _) => String::new(),
        };
        let name = if self.own_name(v).is_some() { String::new() } else { format!(" tableooo:display-name=\"{}\"", esc_attr(&caption(v))) };
        format!(
            "<table:data-pilot-field table:source-field-name=\"{}\"{name} table:orientation=\"data\" table:used-hierarchy=\"-1\" table:function=\"{func}\"><table:data-pilot-level table:show-empty=\"false\" calcext:repeat-item-labels=\"false\"><table:data-pilot-subtotals><table:data-pilot-subtotal table:function=\"auto\"/></table:data-pilot-subtotals><table:data-pilot-sort-info table:order=\"descending\" table:sort-mode=\"manual\"/><table:data-pilot-layout-info table:add-empty-lines=\"false\" table:layout-mode=\"tabular-layout\"/></table:data-pilot-level>{reference}</table:data-pilot-field>",
            esc_attr(&v.source_col)
        )
    }

    /// The name the report shows of a value that has none of its own. Where several values are about one column, their names
    /// are in the order of the values, in whatever language they are.
    fn own_name(&self, v: &PivotValue) -> Option<&str> {
        let names = self.own_names.get(&v.source_col).filter(|_| unnamed(v))?;
        let alike: Vec<&PivotValue> = self.pt.values.iter().filter(|other| unnamed(other) && other.source_col == v.source_col).collect();
        let at = alike.iter().position(|other| std::ptr::eq(*other, v))?;
        names.get(at).filter(|_| alike.len() == 1 || alike.len() == names.len()).map(String::as_str)
    }
}

/// The caption of a value: its name, or the one a report gives a value without any.
fn caption(v: &PivotValue) -> String {
    if v.name.is_empty() { plain_name(v) } else { v.name.clone() }
}

/// The name a report of ours gives a value without any.
fn plain_name(v: &PivotValue) -> String {
    format!("{} of {}", func_caption(v.func), v.source_col)
}

/// Whether a value has no name but the one a report of ours gives it.
fn unnamed(v: &PivotValue) -> bool {
    v.name.is_empty() || v.name == plain_name(v)
}

/// The names LibreOffice itself gave the values of a report («Sum - Sales»), by the column each one is about. The reader
/// knows such a value by the name our own reports give it («Sum of Sales»), and it is to go back without any, or
/// LibreOffice shows it under the other name.
fn own_names(sheet: &Sheet, pt: &PivotTable) -> HashMap<String, Vec<String>> {
    let Some(area) = pt.last_range.filter(|_| pt.values.iter().any(unnamed)) else { return HashMap::new() };
    let columns: HashSet<&str> = pt.values.iter().map(|v| v.source_col.as_str()).collect();
    let mut found: HashMap<String, Vec<String>> = HashMap::new();
    for (_, cell) in sheet.cells.iter_range(area) {
        let Value::Text(text) = &cell.value else { continue };
        if let Some((_, column)) = text.split_once(" - ").filter(|(_, column)| columns.contains(column)) {
            let names = found.entry(column.to_string()).or_default();
            if names.len() <= pt.values.len() && !names.iter().any(|name| **name == **text) {
                names.push(text.to_string());
            }
        }
    }
    found
}

/// The distinct item labels of a source column, in the order they first appear. `None` when the
/// header row has no column of that name.
fn item_labels(src: &Sheet, range: RangeRef, field: &str) -> Option<Vec<String>> {
    let col = (range.start.col..=range.end.col).find(|c| same_name(&src.value(CellRef::new(range.start.row, *c)).display(), field))?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for row in range.start.row.saturating_add(1)..=range.end.row {
        let text = src.value(CellRef::new(row, col)).display();
        if !text.is_empty() && seen.insert(text.clone()) {
            out.push(text);
        }
    }
    Some(out)
}

/// The function name LibreOffice spells a summary function with, and whether the model's function
/// has no spelling of its own (a distinct count is written as a count).
fn function_name(func: PivotFunc) -> (&'static str, bool) {
    match func {
        PivotFunc::Sum => ("sum", false),
        PivotFunc::Count => ("count", false),
        PivotFunc::Average => ("average", false),
        PivotFunc::Max => ("max", false),
        PivotFunc::Min => ("min", false),
        PivotFunc::Product => ("product", false),
        PivotFunc::CountNumbers => ("countnums", false),
        PivotFunc::DistinctCount => ("count", true),
        PivotFunc::StdDev => ("stdev", false),
        PivotFunc::StdDevP => ("stdevp", false),
        PivotFunc::Var => ("var", false),
        PivotFunc::VarP => ("varp", false),
    }
}

/// LibreOffice's name of a show-values-as transform; `None` for one it has no spelling for.
fn show_as_name(show_as: PivotShowAs) -> Option<&'static str> {
    match show_as {
        PivotShowAs::Normal | PivotShowAs::Rank => None,
        PivotShowAs::PercentOfGrandTotal => Some("total-percentage"),
        PivotShowAs::PercentOfColumnTotal => Some("column-percentage"),
        PivotShowAs::PercentOfRowTotal => Some("row-percentage"),
        PivotShowAs::RunningTotal => Some("running-total"),
    }
}

/// Names what a PivotTable keeps that the file cannot hold.
fn losses(ctx: &mut Ctx, pt: &PivotTable) {
    let fields = || pt.rows.iter().chain(pt.columns.iter());
    let kinds = [
        (!pt.calculated_fields.is_empty(), "calculated fields in PivotTables"),
        (fields().any(|f| !f.item_order.is_empty()), "manual PivotTable item order"),
        (fields().any(|f| !f.item_captions.is_empty()), "renamed PivotTable items"),
        (pt.values.iter().any(|v| v.show_as == PivotShowAs::Rank), "PivotTable values shown as ranks"),
        (!pt.show_values_row || !pt.show_headers || pt.classic_layout, "PivotTable display options"),
        (pt.row_header_caption.is_some() || pt.col_header_caption.is_some() || pt.data_caption.is_some(), "PivotTable header captions"),
        (pt.empty_caption.is_some(), "PivotTable empty-cell captions"),
        (pt.style != PivotTable::default().style, "PivotTable styles"),
    ];
    for (present, what) in kinds {
        if present {
            ctx.losses.features.insert(what);
        }
    }
}
