//! Writes a workbook as an OpenDocument spreadsheet (ODF 1.3). It is the mirror of the reader in
//! the parent module: a file written here reads back to the same workbook.
//!
//! The parts are `content.xml` (the sheets and the automatic styles they use), `styles.xml` (the
//! default style and the page), `settings.xml` (the views: active sheet, frozen or split panes,
//! zoom, gridlines) and `meta.xml` (the document properties). What the file cannot hold is left
//! out, and [`write_ods_report`] names it in the warnings it returns.

mod chart;
mod conditional;
mod content;
mod database;
mod formula;
mod numfmt;
mod objects;
mod pivot;
mod shape;
mod sparkline;
mod styles;
mod text;
mod validation;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use craft_xml::{esc, esc_attr};
use gridcraft_core::{CellRef, Value};
use gridcraft_model::{DEFAULT_FONT, DEFAULT_FONT_SIZE, Sheet, Workbook};

use super::map_odf;
use crate::IoError;

/// The media type of a spreadsheet package, which is also its first entry.
const MIME: &str = "application/vnd.oasis.opendocument.spreadsheet";
/// The media type of a chart object's folder.
const CHART_MIME: &str = "application/vnd.oasis.opendocument.chart";
const XML_DECL: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";
/// How many function names one warning names before it says how many more there are.
const NAMED_FUNCTIONS: usize = 10;

/// What one write needs: the workbook, the display text of each cell, and what it has built.
pub(super) struct Ctx<'a> {
    wb: &'a Workbook,
    /// The text a cell shows, as the program displays it.
    text: &'a dyn Fn(&Sheet, CellRef) -> String,
    autos: styles::Autos,
    losses: Losses,
    /// The validations written, as (sheet index, validation index).
    validations_written: BTreeSet<(usize, usize)>,
    /// The validation name of each position of the sheet being written that carries one.
    cell_validation: BTreeMap<CellRef, String>,
    /// The package parts of the pictures, charts and shapes.
    parts: objects::Parts,
    /// The `draw:z-index` of each object of the sheet being written (see `objects::ZOrder`).
    z_order: Arc<objects::ZOrder>,
    /// The named cell styles of the conditional formats, written into `styles.xml`.
    cond_styles: conditional::CondStyles,
    /// The number formats of the styles of `styles.xml`.
    numbers: styles::Numbers,
    /// The rules and ranges of the conditional formats written so far, against the file's budget.
    cond_room: crate::ods::conditional::Room,
    /// The index of the sheet being written, which its formulas stand in.
    sheet: usize,
}

/// What the file could not hold, counted or named for the warnings.
#[derive(Default)]
pub(super) struct Losses {
    /// Features of the workbook the file does not hold yet, by name.
    features: BTreeSet<&'static str>,
    /// Number format codes that are not translated into a data style.
    formats: BTreeSet<String>,
    /// Why formulas were written as values only.
    formula_reasons: BTreeSet<&'static str>,
    formulas: u64,
    /// Functions written as they are that LibreOffice does not know (see `formula::unknown_functions`).
    unknown_functions: BTreeSet<String>,
    /// Cell styles whose pattern fill is not solid; they keep the pattern's colour.
    fills: u64,
    /// What cell text could not keep as it was (see `text::TextLosses`).
    text: text::TextLosses,
}

/// The workbook as the bytes of an `.ods` file, showing each cell's plain value as its text.
pub fn write_ods(wb: &Workbook) -> Result<Vec<u8>, IoError> {
    write_ods_report(wb, &plain_text).map(|(bytes, _)| bytes)
}

/// The workbook as the bytes of an `.ods` file, with the text of each cell taken from `text`
/// (the program's display), and the warnings naming what the file does not hold.
pub fn write_ods_report(wb: &Workbook, text: &dyn Fn(&Sheet, CellRef) -> String) -> Result<(Vec<u8>, Vec<String>), IoError> {
    let mut ctx = Ctx {
        wb,
        text,
        autos: styles::Autos::default(),
        losses: Losses::default(),
        validations_written: BTreeSet::new(),
        cell_validation: BTreeMap::new(),
        parts: objects::Parts::default(),
        z_order: Arc::default(),
        cond_styles: conditional::CondStyles::default(),
        numbers: styles::Numbers::default(),
        cond_room: crate::ods::conditional::Room::default(),
        sheet: 0,
    };
    // The validations come before the sheets and the workbook's names after them, as ODS orders them.
    let mut body = validation::block(&mut ctx, wb);
    for (index, sheet) in wb.sheets.iter().enumerate() {
        content::sheet_losses(sheet, &mut ctx.losses);
        body.push_str(&content::table(&mut ctx, index, sheet));
    }
    body.push_str(&content::named_expressions(&mut ctx, wb, |n| n.scope.is_none()));
    body.push_str(&database::ranges(&mut ctx, wb));
    body.push_str(&pivot::block(&mut ctx, wb));
    let mut pkg = craft_odf::PackageWriter::new(MIME);
    // The named cell styles come before the content, which declares the fonts they use.
    let named = styles::named_cell_styles(&mut ctx);
    pkg.file("content.xml", "text/xml", content_xml(&ctx, &body).as_bytes());
    pkg.file("styles.xml", "text/xml", styles_xml(&format!("{}{named}{}", ctx.numbers.xml(), ctx.cond_styles.xml()), &ctx.autos.fonts).as_bytes());
    pkg.file("settings.xml", "text/xml", settings_xml(wb).as_bytes());
    pkg.file("meta.xml", "text/xml", meta_xml(wb).as_bytes());
    for (path, (media, data)) in &ctx.parts.pictures {
        pkg.stored(path, media, data.as_slice());
    }
    for (index, content) in ctx.parts.charts.iter().enumerate() {
        let folder = format!("Object {}", index + 1);
        pkg.folder(&format!("{folder}/"), CHART_MIME);
        pkg.file(&format!("{folder}/content.xml"), "text/xml", content.as_bytes());
        pkg.file(&format!("{folder}/styles.xml"), "text/xml", chart_styles_xml().as_bytes());
    }
    let bytes = pkg.finish().map_err(map_odf)?;
    Ok((bytes, warnings(&ctx.losses)))
}

/// `styles.xml` of a chart object: an empty style set, which the object needs to load.
fn chart_styles_xml() -> String {
    format!("{XML_DECL}<office:document-styles{ns} office:version=\"1.3\"><office:styles/></office:document-styles>", ns = namespaces())
}

/// The namespace declarations every part carries, from the reader's table of prefixes.
fn namespaces() -> String {
    craft_odf::NAMESPACES.iter().map(|(prefix, uri)| format!(" xmlns:{prefix}=\"{uri}\"")).collect()
}

/// `content.xml`: the fonts and automatic styles the sheets use, then the sheets themselves.
fn content_xml(ctx: &Ctx<'_>, body: &str) -> String {
    let fonts: String = ctx.autos.fonts.iter().map(|f| font_face(f)).collect();
    // The arrow-head marker of a line lives with the automatic styles of the document.
    let autos = ctx.autos.xml() + &objects::marker_xml(&ctx.parts);
    format!(
        "{XML_DECL}<office:document-content{ns} office:version=\"1.3\"><office:scripts/>\
         <office:font-face-decls>{fonts}</office:font-face-decls>\
         <office:automatic-styles>{autos}</office:automatic-styles>\
         <office:body><office:spreadsheet>{body}</office:spreadsheet></office:body></office:document-content>",
        ns = namespaces(),
        autos = autos,
    )
}

/// `styles.xml`: the default cell style (the one the cells without a style of their own take), the
/// named cell styles, the page layout, and the master page the sheets name. It declares the default
/// font and every font the styles use.
fn styles_xml(named: &str, fonts: &BTreeSet<String>) -> String {
    let mut faces: BTreeSet<&str> = fonts.iter().map(String::as_str).collect();
    faces.insert(DEFAULT_FONT);
    let face: String = faces.into_iter().map(font_face).collect();
    format!(
        "{XML_DECL}<office:document-styles{ns} office:version=\"1.3\">\
         <office:font-face-decls>{face}</office:font-face-decls>\
         <office:styles>\
         <style:default-style style:family=\"table-cell\"><style:text-properties style:font-name=\"{font}\" fo:font-size=\"{size}pt\"/></style:default-style>\
         <style:style style:name=\"Default\" style:family=\"table-cell\"/>\
         {named}</office:styles>\
         <office:automatic-styles>\
         <style:page-layout style:name=\"pm1\"><style:page-layout-properties fo:page-width=\"21cm\" fo:page-height=\"29.7cm\" style:print-orientation=\"portrait\" fo:margin-top=\"2cm\" fo:margin-bottom=\"2cm\" fo:margin-left=\"2cm\" fo:margin-right=\"2cm\"/></style:page-layout>\
         </office:automatic-styles>\
         <office:master-styles><style:master-page style:name=\"Default\" style:page-layout-name=\"pm1\"/></office:master-styles>\
         </office:document-styles>",
        ns = namespaces(),
        font = esc_attr(DEFAULT_FONT),
        size = DEFAULT_FONT_SIZE,
    )
}

fn font_face(name: &str) -> String {
    format!("<style:font-face style:name=\"{0}\" svg:font-family=\"'{0}'\"/>", esc_attr(name))
}

/// `settings.xml`: the view of each sheet (its frozen or split panes, zoom and gridlines) and the
/// sheet that is active when the file opens.
fn settings_xml(wb: &Workbook) -> String {
    let mut tables = String::new();
    for sheet in &wb.sheets {
        let (h_mode, h_pos, v_mode, v_pos) = view_modes(sheet);
        tables.push_str(&format!(
            "<config:config-item-map-entry config:name=\"{name}\">\
             <config:config-item config:name=\"HorizontalSplitMode\" config:type=\"short\">{h_mode}</config:config-item>\
             <config:config-item config:name=\"HorizontalSplitPosition\" config:type=\"int\">{h_pos}</config:config-item>\
             <config:config-item config:name=\"VerticalSplitMode\" config:type=\"short\">{v_mode}</config:config-item>\
             <config:config-item config:name=\"VerticalSplitPosition\" config:type=\"int\">{v_pos}</config:config-item>\
             <config:config-item config:name=\"ZoomValue\" config:type=\"int\">{zoom}</config:config-item>\
             <config:config-item config:name=\"ShowGrid\" config:type=\"boolean\">{grid}</config:config-item>\
             <config:config-item config:name=\"CursorPositionX\" config:type=\"int\">{cur_x}</config:config-item>\
             <config:config-item config:name=\"CursorPositionY\" config:type=\"int\">{cur_y}</config:config-item>\
             <config:config-item config:name=\"PositionLeft\" config:type=\"int\">{left}</config:config-item>\
             <config:config-item config:name=\"PositionTop\" config:type=\"int\">{top}</config:config-item>\
             </config:config-item-map-entry>",
            name = esc_attr(&sheet.name),
            zoom = sheet.zoom,
            grid = sheet.show_gridlines,
            cur_x = sheet.view_active.col,
            cur_y = sheet.view_active.row,
            left = sheet.view_top_left.col,
            top = sheet.view_top_left.row,
        ));
    }
    let active = wb.sheets.get(wb.active_sheet()).map_or(String::new(), |s| esc(&s.name));
    format!(
        "{XML_DECL}<office:document-settings{ns} office:version=\"1.3\"><office:settings>\
         <config:config-item-set config:name=\"ooo:view-settings\">\
         <config:config-item-map-indexed config:name=\"Views\"><config:config-item-map-entry>\
         <config:config-item config:name=\"ActiveTable\" config:type=\"string\">{active}</config:config-item>\
         <config:config-item-map-named config:name=\"Tables\">{tables}</config:config-item-map-named>\
         </config:config-item-map-entry></config:config-item-map-indexed>\
         </config:config-item-set></office:settings></office:document-settings>",
        ns = namespaces(),
    )
}

/// The split modes and positions of a sheet: a freeze is mode 2 in both directions, with its
/// rows and columns; a split is mode 1 with its position in twips; none is mode 0.
fn view_modes(sheet: &Sheet) -> (u8, i64, u8, i64) {
    if let Some((rows, cols)) = sheet.freeze {
        return (2, i64::from(cols), 2, i64::from(rows));
    }
    let (mut h_mode, mut h_pos, mut v_mode, mut v_pos) = (0u8, 0i64, 0u8, 0i64);
    if let Some(split) = &sheet.split_pane {
        if let Some(x) = split.x {
            h_mode = 1;
            h_pos = x.round() as i64;
        }
        if let Some(y) = split.y {
            v_mode = 1;
            v_pos = y.round() as i64;
        }
    }
    (h_mode, h_pos, v_mode, v_pos)
}

/// `meta.xml`: the document properties. The author is left out while personal information is
/// removed.
fn meta_xml(wb: &Workbook) -> String {
    let p = &wb.props;
    let author = if wb.remove_personal_info { "" } else { p.author.as_str() };
    let mut items = String::new();
    for (tag, value) in [
        ("dc:title", p.title.as_str()),
        ("dc:subject", p.subject.as_str()),
        ("dc:description", p.description.as_str()),
        ("meta:keyword", p.keywords.as_str()),
        ("dc:creator", author),
        ("meta:initial-creator", author),
    ] {
        if !value.is_empty() {
            items.push_str(&format!("<{tag}>{}</{tag}>", esc(value)));
        }
    }
    format!("{XML_DECL}<office:document-meta{ns} office:version=\"1.3\"><office:meta>{items}</office:meta></office:document-meta>", ns = namespaces())
}

/// The warnings for what the file does not hold, one line each.
fn warnings(losses: &Losses) -> Vec<String> {
    let mut out = Vec::new();
    if !losses.features.is_empty() {
        let names: Vec<&str> = losses.features.iter().copied().collect();
        out.push(format!("not written to the file: {}", names.join(", ")));
    }
    if !losses.formats.is_empty() {
        out.push(format!(
            "{} number format(s) have no data style in the file; those cells keep their value and text without the format",
            losses.formats.len()
        ));
    }
    if losses.formulas > 0 {
        let reasons: Vec<&str> = losses.formula_reasons.iter().copied().collect();
        out.push(format!("{} formula(s) written as values only: {}", losses.formulas, reasons.join(", ")));
    }
    if losses.fills > 0 {
        out.push(format!("{} cell style(s) with a pattern fill are written with the pattern's colour only", losses.fills));
    }
    if !losses.unknown_functions.is_empty() {
        // One warning for all of them: the names, at most ten, then how many more there are.
        let mut names = losses.unknown_functions.iter().take(NAMED_FUNCTIONS).cloned().collect::<Vec<_>>().join(", ");
        let more = losses.unknown_functions.len().saturating_sub(NAMED_FUNCTIONS);
        if more > 0 {
            names.push_str(&format!(" and {more} more"));
        }
        out.push(format!("formulas call functions that LibreOffice does not know, and it shows #NAME? for them: {names}"));
    }
    if losses.text.dropped > 0 {
        out.push(format!("{} character(s) that XML cannot hold were left out of the text", losses.text.dropped));
    }
    if losses.text.carriage_returns > 0 {
        out.push(format!(
            "{} carriage return(s) in the text were written as line breaks; ODF cannot hold them, so they read back as line feeds",
            losses.text.carriage_returns
        ));
    }
    out
}

/// The text a cell shows when the caller gives none: its value, plainly.
fn plain_text(sheet: &Sheet, at: CellRef) -> String {
    match sheet.cells.get(at).map(|c| &c.value) {
        None | Some(Value::Empty) | Some(Value::Array(_)) => String::new(),
        Some(Value::Number(n)) => format!("{n}"),
        Some(Value::Text(t)) => t.to_string(),
        Some(Value::Bool(b)) => (if *b { "TRUE" } else { "FALSE" }).to_string(),
        Some(Value::Error(e)) => e.to_string(),
    }
}
