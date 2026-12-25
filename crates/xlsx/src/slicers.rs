//! Slicers: the `xl/slicers` and `xl/slicerCaches` parts ([MS-XLSX] 2.1.31 and 2.1.32), the
//! extensions that point at them and the frame that places each one in the sheet's drawing.
//!
//! A table slicer's selection is not in these parts: it is the filter of its column in the table
//! part. A PivotTable slicer's selection is in its cache, where each item is marked selected; in the
//! model it is the item filter of the slicer's field in the PivotTable, so the two are one state.
//! A PivotTable slicer is linked to its PivotTable once every sheet is read ([`link_pivot_slicers`]).
//! Slicers of a table on another sheet, and of a PivotTable that is not modelled (kept as it is),
//! are not read: reading one warns that it was skipped.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::Arc;

use gridcraft_model::{Anchor, FilterCriterion, PivotFilter, Sheet, Slicer, Workbook};

use crate::package::Rel;
use crate::pivot::{CachesIn, PivotWriter, SlicerCache, slicer_field_writable};
use crate::read::Ctx;
use crate::write::{NS_MAIN, NS_REL, Out, Rels, XML_DECL};
use crate::xml::{El, decode_xstring, encode_xstring, esc_attr};

const NS_X14: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";
const NS_X15: &str = "http://schemas.microsoft.com/office/spreadsheetml/2010/11/main";
const REL_SLICER: &str = "http://schemas.microsoft.com/office/2007/relationships/slicer";
const REL_CACHE: &str = "http://schemas.microsoft.com/office/2007/relationships/slicerCache";
const CT_SLICER: &str = "application/vnd.ms-excel.slicer+xml";
const CT_CACHE: &str = "application/vnd.ms-excel.slicerCache+xml";
/// The sheet's list of table slicers (`x14:slicerList`).
const EXT_SHEET: &str = "{3A4CF648-6AED-40f4-86FF-DC5316D8AED3}";
/// The sheet's list of PivotTable slicers (`x14:slicerList`).
const EXT_SHEET_PIVOT: &str = "{A8765BA9-456A-4dab-B4F3-ACF838C121DE}";
/// The workbook's list of the caches of table slicers (`x15:slicerCaches`).
pub(crate) const EXT_WORKBOOK: &str = "{46BE6895-7355-4a93-B00E-2C351335B9C9}";
/// The workbook's list of the caches of PivotTable slicers (`x14:slicerCaches`).
pub(crate) const EXT_WORKBOOK_PIVOT: &str = "{BBE1A952-AA13-448e-AADC-164F8A28A991}";
/// A cache's own link to its table column (`x15:tableSlicerCache`).
const EXT_CACHE: &str = "{2F2917AC-EB37-4324-AD4E-5DD8C200BD13}";
/// The `graphicData` of a slicer's frame.
pub(crate) const GRAPHIC_URI: &str = "http://schemas.microsoft.com/office/drawing/2010/slicer";
/// The height of a tile in EMU, Excel's own default.
const ROW_HEIGHT: u32 = 241_300;
/// Most slicers read from one sheet.
const MAX_SLICERS: usize = 1000;
/// Most items read from one slicer cache.
const MAX_CACHE_ITEMS: usize = 1_048_576;

/// A table of the sheet being read: its id in the file, its name, and its columns' ids and names.
pub type SheetTable = (u32, String, Vec<(u32, String)>);

/// What is known of the slicers while a package is read.
#[derive(Default)]
pub struct SlicersIn {
    /// The table id and the column id each table slicer cache names, by the cache's lower-case name.
    caches: HashMap<String, (u32, u32)>,
    /// The PivotTable slicer caches, by their lower-case name.
    pivot_caches: HashMap<String, PivotCacheIn>,
    /// The PivotTable slicers read, not yet linked: the object id of each and its cache's name.
    pending: Vec<(u32, String)>,
    /// The caches a slicer was read for: their defined names are the writer's to make again.
    used: HashSet<String>,
    /// The current sheet's tables: the id in the file, the name, and the columns' ids and names.
    pub tables: Vec<SheetTable>,
    /// The current sheet's slicer frames, by the name of the slicer.
    pub frames: Vec<SlicerFrame>,
}

/// The place of a slicer in its sheet's drawing.
pub struct SlicerFrame {
    pub name: String,
    pub anchor: Anchor,
    /// The id the next object of the drawing takes: the slicer lies below that object.
    pub below: u32,
}

/// A PivotTable slicer's cache as it was read.
#[derive(Clone, Debug, Default)]
struct PivotCacheIn {
    /// The source field the slicer is on.
    field: String,
    /// The sheetId of the PivotTable's sheet, and the PivotTable's name.
    tab: u32,
    pivot: String,
    /// The id of the workbook's pivot cache the PivotTable uses.
    cache_id: u32,
    /// PivotTables connected after the first; the model keeps the first one only.
    extra: usize,
    /// Each item: its index among the cache field's shared items, and whether it is selected.
    items: Vec<(u32, bool)>,
}

impl SlicersIn {
    /// Whether `name` is the defined name of a cache whose slicer was read.
    pub fn is_cache_name(&self, name: &str) -> bool {
        self.used.contains(&name.to_lowercase())
    }
}

/// Reads the caches of the workbook, before its sheets.
pub fn read_caches(cx: &mut Ctx<'_>, wb_rels: &[Rel]) {
    for rel in wb_rels.iter().filter(|r| r.kind == "slicerCache" && !r.external) {
        let Ok(Some(x)) = cx.optional_xml(&rel.target) else { continue };
        let Some(name) = x.attr("name") else { continue };
        if let Some(pivot) = read_pivot_cache(&x) {
            cx.slicers.pivot_caches.insert(name.to_lowercase(), pivot);
            continue;
        }
        let table = x.child("extLst").and_then(|l| l.kids("ext").find_map(|e| e.child("tableSlicerCache")));
        if let Some((table, column)) = table.and_then(|t| Some((t.attr_u32("tableId")?, t.attr_u32("column")?))) {
            cx.slicers.caches.insert(name.to_lowercase(), (table, column));
        }
    }
}

/// A PivotTable slicer cache: the PivotTable it is connected to, the field, and the items shown.
fn read_pivot_cache(x: &El) -> Option<PivotCacheIn> {
    let mut tables = x.child("pivotTables")?.kids("pivotTable");
    let first = tables.next()?;
    let extra = tables.count();
    let tabular = x.child("data")?.child("tabular")?;
    let items = tabular
        .child("items")
        .map(|items| items.kids("i").take(MAX_CACHE_ITEMS).filter_map(|i| Some((i.attr_u32("x")?, i.flag("s", false)))).collect())
        .unwrap_or_default();
    Some(PivotCacheIn {
        field: decode_xstring(x.attr("sourceName")?),
        tab: first.attr_u32("tabId")?,
        pivot: decode_xstring(first.attr("name")?),
        cache_id: tabular.attr_u32("pivotCacheId")?,
        extra,
        items,
    })
}

/// Reads the slicers of a sheet, once its tables and its drawing are read. A PivotTable slicer is
/// added now and linked by [`link_pivot_slicers`] when every sheet is read.
pub fn read_sheet(cx: &mut Ctx<'_>, rels: &[Rel], sheet: &mut Sheet) {
    let tables = std::mem::take(&mut cx.slicers.tables);
    let mut frames = std::mem::take(&mut cx.slicers.frames);
    let mut skipped = 0usize;
    // Where each slicer lies among the objects of the drawing, which were read before.
    let mut lies: HashMap<u32, u32> = HashMap::new();
    for rel in rels.iter().filter(|r| r.kind == "slicer" && !r.external) {
        let Ok(Some(x)) = cx.optional_xml(&rel.target) else { continue };
        for el in x.kids("slicer") {
            let cache = el.attr("cache").unwrap_or("").to_lowercase();
            // The slicers' part escapes a name as cell text is, and a drawing holds it as it is.
            let written = el.attr("name").unwrap_or("");
            let name = decode_xstring(written);
            let frame = frames.iter().position(|f| f.name.eq_ignore_ascii_case(&name) || f.name == written).map(|i| frames.remove(i));
            if let Some(pivot) = cx.slicers.pivot_caches.get(&cache).cloned() {
                let Some(SlicerFrame { anchor, below, .. }) = frame else {
                    skipped += 1;
                    continue;
                };
                if sheet.slicers.len() >= MAX_SLICERS {
                    skipped += 1;
                    continue;
                }
                let id = cx.next_object_id();
                lies.insert(id, below);
                sheet.slicers.push(Slicer {
                    id,
                    table: String::new(),
                    pivot: None,
                    caption: el.attr("caption").map_or_else(|| pivot.field.clone(), decode_xstring),
                    column: pivot.field,
                    anchor,
                    selected: None,
                    columns: el.attr_u32("columnCount").unwrap_or(1).clamp(1, 10),
                });
                cx.slicers.pending.push((id, cache));
                continue;
            }
            let linked = cx.slicers.caches.get(&cache).and_then(|(table, column)| {
                let (_, table, columns) = tables.iter().find(|(id, ..)| id == table)?;
                Some((table.clone(), columns.iter().find(|(id, _)| id == column)?.1.clone()))
            });
            let (Some((table, column)), Some(SlicerFrame { anchor, below, .. })) = (linked, frame) else {
                skipped += 1;
                continue;
            };
            if sheet.slicers.len() >= MAX_SLICERS {
                skipped += 1;
                continue;
            }
            let selected = selection(sheet, &table, &column);
            cx.slicers.used.insert(cache);
            let id = cx.next_object_id();
            lies.insert(id, below);
            sheet.slicers.push(Slicer {
                id,
                table,
                pivot: None,
                caption: el.attr("caption").map_or_else(|| column.clone(), decode_xstring),
                column,
                anchor,
                selected,
                columns: el.attr_u32("columnCount").unwrap_or(1).clamp(1, 10),
            });
        }
    }
    if skipped > 0 {
        cx.warn(format!("{skipped} slicer(s) of a PivotTable or of a table on another sheet were skipped"));
    }
    stack(sheet, &lies);
}

/// Puts the slicers of a sheet where the drawing has them among its objects. The others lie in the
/// order of their ids; a slicer, read after them, has a larger one. `lies` has the id of the first
/// object above each slicer.
fn stack(sheet: &mut Sheet, lies: &HashMap<u32, u32>) {
    let mut order: Vec<u32> = sheet.stacked().into_iter().map(|(o, _)| o.id).collect();
    if order.iter().any(|id| !lies.contains_key(id) && lies.values().any(|below| below <= id)) {
        order.sort_by_key(|id| lies.get(id).map_or((*id, 1, *id), |below| (*below, 0, *id)));
        sheet.set_stacking(order);
    }
}

/// Links the PivotTable slicers read from the sheets to their PivotTables, once every sheet and
/// PivotTable is read. A slicer takes its PivotTable's id, its field's name as the cache spells it,
/// and the selection as the item filter of that field. One whose PivotTable or field is not in the
/// model is removed with a warning.
pub fn link_pivot_slicers(cx: &mut Ctx<'_>, wb: &mut Workbook, caches: &mut CachesIn) {
    for (id, cache) in std::mem::take(&mut cx.slicers.pending) {
        let Some(pivot) = cx.slicers.pivot_caches.get(&cache).cloned() else { continue };
        let target = wb.sheets.iter().enumerate().find_map(|(si, sh)| {
            if sh.file_id != pivot.tab {
                return None;
            }
            sh.pivots.iter().position(|p| p.name.eq_ignore_ascii_case(&pivot.pivot)).map(|pi| (si, pi))
        });
        let items = caches.field_items(cx, pivot.cache_id, &pivot.field);
        let (Some((si, pi)), Some((field, labels))) = (target, items) else {
            remove_slicer(wb, id);
            cx.warn(format!("a PivotTable slicer on \"{}\" was skipped: its PivotTable or its field is not modelled", pivot.field));
            continue;
        };
        if pivot.extra > 0 {
            cx.warn(format!("a slicer on \"{field}\" is connected to {} PivotTables: it is kept on the first one", pivot.extra + 1));
        }
        // Everything selected is no filter, as for a table slicer.
        let all = !pivot.items.is_empty() && pivot.items.iter().all(|(_, on)| *on);
        let selected = (!pivot.items.is_empty() && !all)
            .then(|| pivot.items.iter().filter(|(_, on)| *on).filter_map(|(x, _)| labels.get(*x as usize).cloned()).collect::<Vec<String>>());
        let pid = {
            let pt = &mut Arc::make_mut(&mut wb.sheets[si]).pivots[pi];
            // The filter belongs to the slicer whatever the field's area is, as the engine makes it.
            match pt.filters.iter().position(|f| f.source_col.eq_ignore_ascii_case(&field)) {
                Some(i) => {
                    pt.filters[i].selected = selected.clone();
                    // On an axis the filter is the field's hidden items, which the slicer owns. A report filter
                    // keeps its flag: a slicer filter is written as hidden items, never as a page field.
                    let on_axis = pt.rows.iter().chain(pt.columns.iter()).any(|a| a.source_col.eq_ignore_ascii_case(&field));
                    if on_axis {
                        pt.filters[i].slicer = true;
                    }
                }
                None if selected.is_some() => pt.filters.push(PivotFilter { source_col: field.clone(), selected: selected.clone(), slicer: true }),
                None => {}
            }
            pt.id
        };
        let Some(sheet) = wb.sheets.iter().position(|sh| sh.slicers.iter().any(|sl| sl.id == id)) else { continue };
        if let Some(sl) = Arc::make_mut(&mut wb.sheets[sheet]).slicers.iter_mut().find(|sl| sl.id == id) {
            sl.pivot = Some(pid);
            sl.column = field;
            sl.selected = selected;
        }
        cx.slicers.used.insert(cache);
    }
}

/// Takes a slicer out of whichever sheet holds it.
fn remove_slicer(wb: &mut Workbook, id: u32) {
    if let Some(i) = wb.sheets.iter().position(|sh| sh.slicers.iter().any(|sl| sl.id == id)) {
        Arc::make_mut(&mut wb.sheets[i]).slicers.retain(|sl| sl.id != id);
    }
}

/// The values a table's filter leaves in a column; `None` when the column is not filtered by values.
fn selection(sheet: &Sheet, table: &str, column: &str) -> Option<Vec<String>> {
    let t = sheet.tables.iter().find(|t| t.name.eq_ignore_ascii_case(table))?;
    let at = t.column_index(column)? as u32;
    t.filter.iter().find(|(offset, _)| *offset == at).and_then(|(_, criterion)| match criterion {
        FilterCriterion::Values { values, .. } => Some(values.clone()),
        _ => None,
    })
}

/// What is known of the slicers while a package is written.
#[derive(Default)]
pub struct SlicersOut {
    names: HashSet<String>,
    caches: Vec<CacheOut>,
    parts: u32,
}

/// A slicer's cache as it is written: the column of a table, or the field of a PivotTable.
enum CacheOut {
    Table { name: String, column: String, table: u32, at: u32 },
    Pivot { name: String, field: String, pivot: u32 },
}

impl CacheOut {
    fn name(&self) -> &str {
        match self {
            CacheOut::Table { name, .. } | CacheOut::Pivot { name, .. } => name,
        }
    }
}

/// A slicer to write, with the names it has in the file.
pub struct Named<'a> {
    pub slicer: &'a Slicer,
    pub name: String,
    cache: String,
}

fn unique(names: &mut HashSet<String>, wanted: &str, between: &str) -> String {
    let mut name = wanted.to_string();
    let mut n = 1u32;
    while !names.insert(name.to_lowercase()) {
        name = format!("{wanted}{between}{n}");
        n = n.saturating_add(1);
    }
    name
}

/// Whether a PivotTable slicer can be written: its PivotTable is written and has its field.
fn pivot_writable(wb: &Workbook, slicer: &Slicer) -> bool {
    let Some(pid) = slicer.pivot else { return false };
    wb.sheets
        .iter()
        .enumerate()
        .find_map(|(si, sh)| sh.pivots.iter().find(|pt| pt.id == pid).map(|pt| (si, pt)))
        .is_some_and(|(si, pt)| slicer_field_writable(wb, pt, si, &slicer.column))
}

/// The slicers of `sheet` that can be written, each with names no other part or defined name of the
/// workbook has: a table slicer whose table and column are there, a PivotTable slicer whose
/// PivotTable is written and has its field.
pub fn named<'a>(wb: &'a Workbook, sheet: &'a Sheet, out: &mut Out) -> Vec<Named<'a>> {
    if sheet.slicers.is_empty() {
        return vec![];
    }
    if out.slicers.names.is_empty() {
        out.slicers.names.extend(wb.names.iter().map(|n| n.name.to_lowercase()));
    }
    sheet
        .slicers
        .iter()
        .filter(|s| match s.pivot {
            Some(_) => pivot_writable(wb, s),
            None => sheet.tables.iter().any(|t| t.name.eq_ignore_ascii_case(&s.table) && t.header_row && t.column_index(&s.column).is_some()),
        })
        .map(|slicer| {
            let word: String = slicer.column.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
            // Two name spaces in one set: a cache always begins with `Slicer_`, a slicer's own name with a mark no name has.
            let name = unique(&mut out.slicers.names, &format!("\u{1}{}", slicer.column.replace(char::is_control, " ")), " ")
                .trim_start_matches('\u{1}')
                .to_string();
            Named { slicer, name, cache: unique(&mut out.slicers.names, &format!("Slicer_{word}"), "") }
        })
        .collect()
}

/// Writes the parts of a sheet's slicers and gives back the sheet's `<ext>`s for them: the table
/// slicers in one part, the PivotTable slicers in another. `tables` has the id each table was written
/// with, by its position in the sheet.
pub fn write_sheet(sheet: &Sheet, named: &[Named<'_>], tables: &[(String, u32)], rels: &mut Rels, out: &mut Out) -> String {
    let (mut table_body, mut pivot_body) = (String::new(), String::new());
    for n in named {
        let mut body = String::new();
        let _ = write!(body, "<slicer name=\"{}\" cache=\"{}\" caption=\"{}\"", attr(&n.name), attr(&n.cache), attr(&n.slicer.caption));
        if n.slicer.columns > 1 {
            let _ = write!(body, " columnCount=\"{}\"", n.slicer.columns);
        }
        let _ = write!(body, " rowHeight=\"{ROW_HEIGHT}\"/>");
        match n.slicer.pivot {
            Some(pivot) => {
                out.slicers.caches.push(CacheOut::Pivot { name: n.cache.clone(), field: n.slicer.column.clone(), pivot });
                pivot_body.push_str(&body);
            }
            None => {
                let Some((_, table)) = tables.iter().find(|(name, _)| name.eq_ignore_ascii_case(&n.slicer.table)) else { continue };
                let Some(at) =
                    sheet.tables.iter().find(|t| t.name.eq_ignore_ascii_case(&n.slicer.table)).and_then(|t| t.column_index(&n.slicer.column))
                else {
                    continue;
                };
                out.slicers.caches.push(CacheOut::Table { name: n.cache.clone(), column: n.slicer.column.clone(), table: *table, at: at as u32 + 1 });
                table_body.push_str(&body);
            }
        }
    }
    let mut exts = String::new();
    for (body, uri) in [(table_body, EXT_SHEET), (pivot_body, EXT_SHEET_PIVOT)] {
        if body.is_empty() {
            continue;
        }
        out.slicers.parts += 1;
        let part = format!("slicers/slicer{}.xml", out.slicers.parts);
        let xml = format!("{XML_DECL}<slicers xmlns=\"{NS_X14}\" xmlns:x=\"{NS_MAIN}\">{body}</slicers>");
        out.part(&format!("xl/{part}"), Some(CT_SLICER), xml.into_bytes());
        let id = rels.add_uri(REL_SLICER, &format!("../{part}"));
        let _ = write!(
            exts,
            "<ext uri=\"{uri}\" xmlns:x15=\"{NS_X15}\"><x14:slicerList xmlns:x14=\"{NS_X14}\"><x14:slicer xmlns:r=\"{NS_REL}\" r:id=\"{id}\"/></x14:slicerList></ext>"
        );
    }
    exts
}

/// Writes the caches and gives back the workbook's `<ext>`s for them: the table slicers' caches, and
/// the PivotTable slicers' (which take their items from the PivotTables as the writer made them).
pub fn write_caches(rels: &mut Rels, out: &mut Out, pivots: &PivotWriter, wb: &Workbook) -> String {
    let caches = std::mem::take(&mut out.slicers.caches);
    let (mut table_list, mut pivot_list) = (String::new(), String::new());
    let mut n = 0u32;
    for c in &caches {
        n += 1;
        let part = format!("slicerCaches/slicerCache{n}.xml");
        match c {
            CacheOut::Table { name, column, table, at } => {
                let xml = format!(
                    "{XML_DECL}<slicerCacheDefinition xmlns=\"{NS_X14}\" xmlns:x=\"{NS_MAIN}\" name=\"{}\" sourceName=\"{}\"><extLst><x:ext uri=\"{EXT_CACHE}\" xmlns:x15=\"{NS_X15}\"><x15:tableSlicerCache tableId=\"{table}\" column=\"{at}\"/></x:ext></extLst></slicerCacheDefinition>",
                    attr(name),
                    attr(column),
                );
                out.part(&format!("xl/{part}"), Some(CT_CACHE), xml.into_bytes());
                let _ = write!(table_list, "<x14:slicerCache r:id=\"{}\"/>", rels.add_uri(REL_CACHE, &part));
            }
            CacheOut::Pivot { name, field, pivot } => {
                // Written only for a slicer that can be (see `named`): its PivotTable has a cache.
                let Some(items) = pivots.slicer_cache(wb, *pivot, field) else {
                    n -= 1;
                    continue;
                };
                let xml = pivot_cache_xml(name, field, &items);
                out.part(&format!("xl/{part}"), Some(CT_CACHE), xml.into_bytes());
                let _ = write!(pivot_list, "<x14:slicerCache r:id=\"{}\"/>", rels.add_uri(REL_CACHE, &part));
            }
        }
    }
    out.slicers.caches = caches;
    let mut exts = String::new();
    if !table_list.is_empty() {
        let _ = write!(
            exts,
            "<ext uri=\"{EXT_WORKBOOK}\" xmlns:x15=\"{NS_X15}\"><x15:slicerCaches xmlns:x14=\"{NS_X14}\">{table_list}</x15:slicerCaches></ext>"
        );
    }
    if !pivot_list.is_empty() {
        let _ = write!(exts, "<ext uri=\"{EXT_WORKBOOK_PIVOT}\" xmlns:x14=\"{NS_X14}\"><x14:slicerCaches>{pivot_list}</x14:slicerCaches></ext>");
    }
    exts
}

/// The cache of a PivotTable slicer: the PivotTable it is connected to and each item of its field,
/// selected or not, and no data or not.
fn pivot_cache_xml(name: &str, field: &str, sc: &SlicerCache) -> String {
    let mut items = String::new();
    for (x, on, no_data) in &sc.items {
        let _ = write!(items, "<i x=\"{x}\"");
        if *on {
            items.push_str(" s=\"1\"");
        }
        if *no_data {
            items.push_str(" nd=\"1\"");
        }
        items.push_str("/>");
    }
    format!(
        "{XML_DECL}<slicerCacheDefinition xmlns=\"{NS_X14}\" name=\"{}\" sourceName=\"{}\"><pivotTables><pivotTable tabId=\"{}\" name=\"{}\"/></pivotTables><data><tabular pivotCacheId=\"{}\"><items count=\"{}\">{items}</items></tabular></data></slicerCacheDefinition>",
        attr(name),
        attr(field),
        sc.tab_id,
        attr(&sc.pivot_name),
        sc.cache_id,
        sc.items.len(),
    )
}

/// The defined name Excel gives each cache.
pub fn defined_names(out: &Out) -> String {
    out.slicers.caches.iter().map(|c| format!("<definedName name=\"{}\">#N/A</definedName>", attr(c.name()))).collect()
}

/// The drawing object of a slicer: its frame, and a note for the applications without slicers. A
/// PivotTable slicer's frame is chosen by `a14` (Excel 2010), a table slicer's by `sle15` (2013).
pub fn frame(name: &str, id: usize, frame: &str, shape: &str, pivot: bool) -> String {
    let name = esc_attr(name);
    let (choice, requires, what) = if pivot {
        ("xmlns:a14=\"http://schemas.microsoft.com/office/drawing/2010/main\"", "a14", "PivotTable slicer")
    } else {
        ("xmlns:sle15=\"http://schemas.microsoft.com/office/drawing/2012/slicer\"", "sle15", "table slicer")
    };
    format!(
        "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"><mc:Choice {choice} Requires=\"{requires}\"><xdr:graphicFrame macro=\"\"><xdr:nvGraphicFramePr><xdr:cNvPr id=\"{id}\" name=\"{name}\"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr>{frame}<a:graphic><a:graphicData uri=\"{GRAPHIC_URI}\"><sle:slicer xmlns:sle=\"{GRAPHIC_URI}\" name=\"{name}\"/></a:graphicData></a:graphic></xdr:graphicFrame></mc:Choice><mc:Fallback><xdr:sp macro=\"\" textlink=\"\"><xdr:nvSpPr><xdr:cNvPr id=\"0\" name=\"\"/><xdr:cNvSpPr><a:spLocks noTextEdit=\"1\"/></xdr:cNvSpPr></xdr:nvSpPr><xdr:spPr>{shape}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:solidFill><a:prstClr val=\"white\"/></a:solidFill><a:ln w=\"1\"><a:solidFill><a:prstClr val=\"green\"/></a:solidFill></a:ln></xdr:spPr><xdr:txBody><a:bodyPr vertOverflow=\"clip\" horzOverflow=\"clip\"/><a:lstStyle/><a:p><a:r><a:rPr lang=\"en-US\" sz=\"1100\"/><a:t>This shape represents a {what}. This application does not show {what}s.</a:t></a:r></a:p></xdr:txBody></xdr:sp></mc:Fallback></mc:AlternateContent>"
    )
}

fn attr(text: &str) -> String {
    esc_attr(&encode_xstring(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gridcraft_core::{CellRef, RangeRef};
    use gridcraft_model::{Table, TableColumn, Workbook};

    fn book() -> Workbook {
        let mut wb = Workbook::new();
        let sheet = wb.sheet_mut(0).unwrap();
        for (row, (region, kind)) in [("Region", "Kind & size"), ("East", "a"), ("West", "b"), ("East", "b")].iter().enumerate() {
            sheet.set_value(CellRef::new(row as u32, 0), (*region).into());
            sheet.set_value(CellRef::new(row as u32, 1), (*kind).into());
        }
        let column = |name: &str| TableColumn {
            name: name.into(),
            totals: gridcraft_model::TotalsFn::None,
            totals_label: None,
            formula: None,
            unique_name: None,
            query_field_id: None,
            xml: None,
            no_button: None,
        };
        sheet.tables.push(Table {
            id: 1,
            name: "Sales".into(),
            range: RangeRef::parse("A1:B4").unwrap(),
            header_row: true,
            filter_button: true,
            columns: vec![column("Region"), column("Kind & size")],
            filter: vec![(
                0,
                FilterCriterion::Values { values: vec!["East".into()], blanks: false, identities: vec![], dates: vec![], calendar_type: None },
            )],
            totals_row: false,
            style: "TableStyleMedium2".into(),
            banded_rows: true,
            banded_cols: false,
            first_col: false,
            last_col: false,
            table_type: None,
            connection_id: None,
            query_table: None,
        });
        let slicer = |id, column: &str, col, columns| Slicer {
            id,
            table: "Sales".into(),
            pivot: None,
            column: column.into(),
            caption: format!("By {column}"),
            anchor: Anchor { cell: CellRef::new(1, col), dx: 4.0, dy: 4.0, width: 168.0, height: 200.0, ..Default::default() },
            selected: None,
            columns,
        };
        sheet.slicers = vec![slicer(2, "Region", 4, 1), slicer(3, "Kind & size", 8, 3), slicer(4, "Region", 12, 1)];
        wb
    }

    fn parts(bytes: &[u8]) -> HashMap<String, String> {
        let mut pkg = crate::package::Package::open(bytes).unwrap();
        pkg.names().into_iter().map(|n| (n.clone(), String::from_utf8_lossy(&pkg.read(&n).unwrap().unwrap()).into_owned())).collect()
    }

    #[test]
    fn slicers_come_back_with_their_place_and_selection() {
        let wb = book();
        let mut bytes = crate::write_xlsx(&wb).unwrap();
        // twice: what was read is written again without a second set of names
        for _ in 0..2 {
            let (back, report) = crate::read_xlsx(&bytes).unwrap();
            assert!(report.warnings.is_empty(), "{:?}", report.warnings);
            assert!(back.names.is_empty(), "{:?}", back.names);
            let (was, now) = (&wb.sheets[0].slicers, &back.sheets[0].slicers);
            assert_eq!(now.len(), 3);
            for (a, b) in was.iter().zip(now) {
                assert_eq!((&a.table, &a.column, &a.caption, a.columns), (&b.table, &b.column, &b.caption, b.columns));
                assert_eq!(
                    (a.anchor.cell, a.anchor.width.round(), a.anchor.height.round()),
                    (b.anchor.cell, b.anchor.width.round(), b.anchor.height.round())
                );
            }
            assert_eq!(now[0].selected.as_deref(), Some(&["East".to_string()][..]));
            assert_eq!(now[1].selected, None);
            bytes = crate::write_xlsx(&back).unwrap();
        }
        let parts = parts(&bytes);
        // the names of the parts come back in lower case
        let of = |name: &str| parts.get(&name.to_lowercase()).unwrap_or_else(|| panic!("{name}: {:?}", parts.keys()));
        assert!(of("xl/slicers/slicer1.xml").contains(r#"name="Region 1" cache="Slicer_Region1""#));
        assert!(of("xl/slicerCaches/slicerCache2.xml").contains(r#"name="Slicer_Kind___size" sourceName="Kind &amp; size""#));
        assert!(of("xl/slicerCaches/slicerCache2.xml").contains(r#"<x15:tableSlicerCache tableId="1" column="2"/>"#));
        assert_eq!(of("xl/workbook.xml").matches("<definedName name=\"Slicer_").count(), 3);
        assert_eq!(of("xl/workbook.xml").matches(EXT_WORKBOOK).count(), 1);
        assert_eq!(of("xl/worksheets/sheet1.xml").matches(EXT_SHEET).count(), 1);
        assert_eq!(of("[Content_Types].xml").matches(CT_CACHE).count(), 3);
        assert_eq!(of("xl/drawings/drawing1.xml").matches("<sle:slicer").count(), 3);
    }

    /// A column's name can hold what the files escape: a new line, or the escape itself.
    #[test]
    fn a_slicer_of_a_column_with_an_escaped_name_keeps_its_place() {
        for name in ["Code_x0041_", "Two\nlines", "Tab\there"] {
            let mut wb = book();
            let sheet = wb.sheet_mut(0).unwrap();
            sheet.slicers.truncate(1);
            sheet.slicers[0].column = name.into();
            sheet.tables[0].columns[0].name = name.into();
            sheet.cells.set(sheet.tables[0].range.start, gridcraft_model::Cell::value(gridcraft_core::Value::text(name)));
            let (back, report) = crate::read_xlsx(&crate::write_xlsx(&wb).unwrap()).unwrap();
            let now = &back.sheets[0].slicers;
            assert_eq!(now.len(), 1, "{name:?}: {:?}", report.warnings);
            assert_eq!((now[0].column.as_str(), now[0].anchor.cell, now[0].anchor.width.round()), (name, CellRef::new(1, 4), 168.0));
        }
    }

    #[test]
    fn a_slicer_of_nothing_is_left_out() {
        let mut wb = book();
        let sheet = wb.sheet_mut(0).unwrap();
        sheet.slicers[0].column = "Gone".into();
        sheet.slicers[1].table = "Gone".into();
        sheet.slicers.pop();
        let bytes = crate::write_xlsx(&wb).unwrap();
        assert!(!parts(&bytes).keys().any(|name| name.contains("slicer") || name.contains("drawing")));
    }
}
