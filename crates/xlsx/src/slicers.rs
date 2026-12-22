//! Table slicers: the `xl/slicers` and `xl/slicerCaches` parts ([MS-XLSX] 2.1.31 and 2.1.32), the
//! extensions that point at them and the frame that places each one in the sheet's drawing.
//!
//! A slicer's selection is not in these parts: it is the filter of its column in the table part.
//! Slicers of PivotTables, and slicers whose table is on another sheet, are not modelled; reading
//! one warns that it was skipped.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use gridcraft_model::{Anchor, FilterCriterion, Sheet, Slicer};

use crate::package::Rel;
use crate::read::Ctx;
use crate::write::{NS_MAIN, NS_REL, Out, Rels, XML_DECL};
use crate::xml::{decode_xstring, encode_xstring, esc_attr};

const NS_X14: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";
const NS_X15: &str = "http://schemas.microsoft.com/office/spreadsheetml/2010/11/main";
const REL_SLICER: &str = "http://schemas.microsoft.com/office/2007/relationships/slicer";
const REL_CACHE: &str = "http://schemas.microsoft.com/office/2007/relationships/slicerCache";
const CT_SLICER: &str = "application/vnd.ms-excel.slicer+xml";
const CT_CACHE: &str = "application/vnd.ms-excel.slicerCache+xml";
/// The sheet's list of table slicers (`x14:slicerList`).
const EXT_SHEET: &str = "{3A4CF648-6AED-40f4-86FF-DC5316D8AED3}";
/// The workbook's list of the caches of table slicers (`x15:slicerCaches`).
pub(crate) const EXT_WORKBOOK: &str = "{46BE6895-7355-4a93-B00E-2C351335B9C9}";
/// A cache's own link to its table column (`x15:tableSlicerCache`).
const EXT_CACHE: &str = "{2F2917AC-EB37-4324-AD4E-5DD8C200BD13}";
/// The `graphicData` of a slicer's frame.
pub(crate) const GRAPHIC_URI: &str = "http://schemas.microsoft.com/office/drawing/2010/slicer";
/// The height of a tile in EMU, Excel's own default.
const ROW_HEIGHT: u32 = 241_300;
/// Most slicers read from one sheet.
const MAX_SLICERS: usize = 1000;

/// What is known of the slicers while a package is read.
#[derive(Default)]
pub struct SlicersIn {
    /// The table id and the column id each table slicer cache names, by the cache's lower-case name.
    caches: HashMap<String, (u32, u32)>,
    /// The caches a slicer was read for: their defined names are the writer's to make again.
    used: HashSet<String>,
    /// The current sheet's tables: the id in the file, the name, and the columns' ids and names.
    pub tables: Vec<(u32, String, Vec<(u32, String)>)>,
    /// The current sheet's slicer frames, by the name of the slicer.
    pub frames: Vec<(String, Anchor)>,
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
        let table = x.child("extLst").and_then(|l| l.kids("ext").find_map(|e| e.child("tableSlicerCache")));
        if let Some((table, column)) = table.and_then(|t| Some((t.attr_u32("tableId")?, t.attr_u32("column")?))) {
            cx.slicers.caches.insert(name.to_lowercase(), (table, column));
        }
    }
}

/// Reads the slicers of a sheet, once its tables and its drawing are read.
pub fn read_sheet(cx: &mut Ctx<'_>, rels: &[Rel], sheet: &mut Sheet) {
    let tables = std::mem::take(&mut cx.slicers.tables);
    let mut frames = std::mem::take(&mut cx.slicers.frames);
    let mut skipped = 0usize;
    for rel in rels.iter().filter(|r| r.kind == "slicer" && !r.external) {
        let Ok(Some(x)) = cx.optional_xml(&rel.target) else { continue };
        for el in x.kids("slicer") {
            let cache = el.attr("cache").unwrap_or("").to_lowercase();
            let linked = cx.slicers.caches.get(&cache).and_then(|(table, column)| {
                let (_, table, columns) = tables.iter().find(|(id, ..)| id == table)?;
                Some((table.clone(), columns.iter().find(|(id, _)| id == column)?.1.clone()))
            });
            let name = el.attr("name").unwrap_or("");
            let frame = frames.iter().position(|(n, _)| n.eq_ignore_ascii_case(name)).map(|i| frames.swap_remove(i).1);
            let (Some((table, column)), Some(anchor)) = (linked, frame) else {
                skipped += 1;
                continue;
            };
            if sheet.slicers.len() >= MAX_SLICERS {
                skipped += 1;
                continue;
            }
            let selected = selection(sheet, &table, &column);
            cx.slicers.used.insert(cache);
            sheet.slicers.push(Slicer {
                id: cx.next_object_id(),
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

struct CacheOut {
    name: String,
    column: String,
    table: u32,
    at: u32,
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

/// The slicers of `sheet` whose table and column are there, each with names no other part or
/// defined name of the workbook has.
pub fn named<'a>(sheet: &'a Sheet, defined: &[gridcraft_model::DefinedName], out: &mut Out) -> Vec<Named<'a>> {
    if sheet.slicers.is_empty() {
        return vec![];
    }
    if out.slicers.names.is_empty() {
        out.slicers.names.extend(defined.iter().map(|n| n.name.to_lowercase()));
    }
    sheet
        .slicers
        .iter()
        .filter(|s| sheet.tables.iter().any(|t| t.name.eq_ignore_ascii_case(&s.table) && t.header_row && t.column_index(&s.column).is_some()))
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

/// Writes the part of a sheet's slicers and gives back the sheet's `<ext>` for it. `tables` has
/// the id each table was written with, by its position in the sheet.
pub fn write_sheet(sheet: &Sheet, named: &[Named<'_>], tables: &[(String, u32)], rels: &mut Rels, out: &mut Out) -> String {
    let mut body = String::new();
    for n in named {
        let Some((_, table)) = tables.iter().find(|(name, _)| name.eq_ignore_ascii_case(&n.slicer.table)) else { continue };
        let Some(at) = sheet.tables.iter().find(|t| t.name.eq_ignore_ascii_case(&n.slicer.table)).and_then(|t| t.column_index(&n.slicer.column))
        else {
            continue;
        };
        out.slicers.caches.push(CacheOut { name: n.cache.clone(), column: n.slicer.column.clone(), table: *table, at: at as u32 + 1 });
        let _ = write!(body, "<slicer name=\"{}\" cache=\"{}\" caption=\"{}\"", attr(&n.name), attr(&n.cache), attr(&n.slicer.caption));
        if n.slicer.columns > 1 {
            let _ = write!(body, " columnCount=\"{}\"", n.slicer.columns);
        }
        let _ = write!(body, " rowHeight=\"{ROW_HEIGHT}\"/>");
    }
    if body.is_empty() {
        return String::new();
    }
    out.slicers.parts += 1;
    let part = format!("slicers/slicer{}.xml", out.slicers.parts);
    let xml = format!("{XML_DECL}<slicers xmlns=\"{NS_X14}\" xmlns:x=\"{NS_MAIN}\">{body}</slicers>");
    out.part(&format!("xl/{part}"), Some(CT_SLICER), xml.into_bytes());
    let id = rels.add_uri(REL_SLICER, &format!("../{part}"));
    format!(
        "<ext uri=\"{EXT_SHEET}\" xmlns:x15=\"{NS_X15}\"><x14:slicerList xmlns:x14=\"{NS_X14}\"><x14:slicer xmlns:r=\"{NS_REL}\" r:id=\"{id}\"/></x14:slicerList></ext>"
    )
}

/// Writes the caches and gives back the workbook's `<ext>` for them.
pub fn write_caches(rels: &mut Rels, out: &mut Out) -> String {
    let caches = std::mem::take(&mut out.slicers.caches);
    if caches.is_empty() {
        return String::new();
    }
    let mut list = String::new();
    for (i, c) in caches.iter().enumerate() {
        let part = format!("slicerCaches/slicerCache{}.xml", i + 1);
        let xml = format!(
            "{XML_DECL}<slicerCacheDefinition xmlns=\"{NS_X14}\" xmlns:x=\"{NS_MAIN}\" name=\"{}\" sourceName=\"{}\"><extLst><x:ext uri=\"{EXT_CACHE}\" xmlns:x15=\"{NS_X15}\"><x15:tableSlicerCache tableId=\"{}\" column=\"{}\"/></x:ext></extLst></slicerCacheDefinition>",
            attr(&c.name),
            attr(&c.column),
            c.table,
            c.at
        );
        out.part(&format!("xl/{part}"), Some(CT_CACHE), xml.into_bytes());
        let _ = write!(list, "<x14:slicerCache r:id=\"{}\"/>", rels.add_uri(REL_CACHE, &part));
    }
    out.slicers.caches = caches;
    format!("<ext uri=\"{EXT_WORKBOOK}\" xmlns:x15=\"{NS_X15}\"><x15:slicerCaches xmlns:x14=\"{NS_X14}\">{list}</x15:slicerCaches></ext>")
}

/// The defined name Excel gives each cache.
pub fn defined_names(out: &Out) -> String {
    out.slicers.caches.iter().map(|c| format!("<definedName name=\"{}\">#N/A</definedName>", attr(&c.name))).collect()
}

/// The drawing object of a slicer: its frame, and a note for the applications without slicers.
pub fn frame(name: &str, id: usize, frame: &str, shape: &str) -> String {
    let name = esc_attr(name);
    format!(
        "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"><mc:Choice xmlns:sle15=\"http://schemas.microsoft.com/office/drawing/2012/slicer\" Requires=\"sle15\"><xdr:graphicFrame macro=\"\"><xdr:nvGraphicFramePr><xdr:cNvPr id=\"{id}\" name=\"{name}\"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr>{frame}<a:graphic><a:graphicData uri=\"{GRAPHIC_URI}\"><sle:slicer xmlns:sle=\"{GRAPHIC_URI}\" name=\"{name}\"/></a:graphicData></a:graphic></xdr:graphicFrame></mc:Choice><mc:Fallback><xdr:sp macro=\"\" textlink=\"\"><xdr:nvSpPr><xdr:cNvPr id=\"0\" name=\"\"/><xdr:cNvSpPr><a:spLocks noTextEdit=\"1\"/></xdr:cNvSpPr></xdr:nvSpPr><xdr:spPr>{shape}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:solidFill><a:prstClr val=\"white\"/></a:solidFill><a:ln w=\"1\"><a:solidFill><a:prstClr val=\"green\"/></a:solidFill></a:ln></xdr:spPr><xdr:txBody><a:bodyPr vertOverflow=\"clip\" horzOverflow=\"clip\"/><a:lstStyle/><a:p><a:r><a:rPr lang=\"en-US\" sz=\"1100\"/><a:t>This shape represents a table slicer. This application does not show table slicers.</a:t></a:r></a:p></xdr:txBody></xdr:sp></mc:Fallback></mc:AlternateContent>"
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
        };
        sheet.tables.push(Table {
            id: 1,
            name: "Sales".into(),
            range: RangeRef::parse("A1:B4").unwrap(),
            header_row: true,
            filter_button: true,
            columns: vec![column("Region"), column("Kind & size")],
            filter: vec![(0, FilterCriterion::Values { values: vec!["East".into()], blanks: false, identities: vec![] })],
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
