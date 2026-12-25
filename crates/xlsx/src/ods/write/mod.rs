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
pub(super) mod print;
mod shape;
mod sparkline;
mod styles;
mod text;
mod validation;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use craft_xml::{esc, esc_attr};
use gridcraft_core::{CellRef, Value};
use gridcraft_model::{CalcMode, DEFAULT_FONT, Font, Sheet, ShowObjects, StyleId, Workbook};

use super::calc;
use super::map_odf;
use crate::{FunctionInfo, IoError};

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
    /// The cells of the sheet being written that hold an object.
    anchored: BTreeSet<CellRef>,
    /// The named cell styles of the conditional formats, written into `styles.xml`.
    cond_styles: conditional::CondStyles,
    /// The number formats of the styles of `styles.xml`.
    numbers: styles::Numbers,
    /// The rules and ranges of the conditional formats written so far, against the file's budget.
    cond_room: crate::ods::conditional::Room,
    /// The index of the sheet being written, which its formulas stand in.
    sheet: usize,
    /// The master pages of the workbook, and the page layouts and header and footer styles they use.
    pages: print::Pages,
    /// Which formulas take arrays, and so stand in a matrix of the file.
    functions: FunctionInfo,
    /// The defined names those formulas refer to, as analysed so far.
    names: crate::array_formula::NameCache,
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
    /// Page margins the file holds only approximately, as notes for the warnings (see `print::gap`).
    gaps: BTreeSet<&'static str>,
}

/// The workbook as the bytes of an `.ods` file, showing each cell's plain value as its text.
pub fn write_ods(wb: &Workbook) -> Result<Vec<u8>, IoError> {
    write_ods_report(wb, &plain_text).map(|(bytes, _)| bytes)
}

/// The workbook as the bytes of an `.ods` file, with the text of each cell taken from `text`
/// (the program's display), and the warnings naming what the file does not hold.
pub fn write_ods_report(wb: &Workbook, text: &dyn Fn(&Sheet, CellRef) -> String) -> Result<(Vec<u8>, Vec<String>), IoError> {
    write_ods_report_with(wb, text, FunctionInfo::default())
}

/// [`write_ods_report`] with what the function library knows about the functions, which decides the
/// formulas that stand in a matrix: outside one, a program that reads the file takes one value of a range.
pub fn write_ods_report_with(
    wb: &Workbook,
    text: &dyn Fn(&Sheet, CellRef) -> String,
    functions: FunctionInfo,
) -> Result<(Vec<u8>, Vec<String>), IoError> {
    let mut losses = Losses::default();
    let pages = print::Pages::of(wb, &mut losses);
    let mut ctx = Ctx {
        wb,
        text,
        autos: styles::Autos::default(),
        losses,
        validations_written: BTreeSet::new(),
        cell_validation: BTreeMap::new(),
        parts: objects::Parts::default(),
        z_order: Arc::default(),
        anchored: BTreeSet::new(),
        cond_styles: conditional::CondStyles::default(),
        numbers: styles::Numbers::default(),
        cond_room: crate::ods::conditional::Room::default(),
        sheet: 0,
        pages,
        functions: FunctionInfo { open_document: true, ..functions },
        names: Default::default(),
    };
    // The calculation settings come first, then the validations, then the sheets and the workbook's
    // names, as ODS orders them.
    let mut body = calc::block(wb);
    body.push_str(&validation::block(&mut ctx, wb));
    for (index, sheet) in wb.sheets.iter().enumerate() {
        content::sheet_losses(sheet, &mut ctx.losses);
        body.push_str(&content::table(&mut ctx, index, sheet));
    }
    body.push_str(&content::named_expressions(&mut ctx, wb, |n| n.scope.is_none()));
    body.push_str(&database::ranges(&mut ctx, wb));
    body.push_str(&pivot::block(&mut ctx, wb));
    workbook_losses(wb, &mut ctx.losses);
    let meta = meta_xml(wb, &mut ctx.losses.text);
    let mut pkg = craft_odf::PackageWriter::new(MIME);
    // The named cell styles come before the content, which declares the fonts they use.
    let named = styles::named_cell_styles(&mut ctx);
    pkg.file("content.xml", "text/xml", content_xml(&ctx, &body).as_bytes());
    let default = styles::default_style(&mut ctx);
    let common = format!("{}{default}{named}{}", ctx.numbers.xml(), ctx.cond_styles.xml());
    let font = &wb.styles.get(StyleId::DEFAULT).font;
    pkg.file("styles.xml", "text/xml", styles_xml(&common, font, &ctx.autos.fonts, &ctx.pages).as_bytes());
    pkg.file("settings.xml", "text/xml", settings_xml(wb).as_bytes());
    pkg.file("meta.xml", "text/xml", meta.as_bytes());
    for (path, (media, data)) in &ctx.parts.pictures {
        // the others are compressed already
        if [".svg", ".svm", ".tiff", ".bmp", ".emf", ".wmf"].iter().any(|end| path.ends_with(end)) {
            pkg.file(path, media, data.as_slice());
        } else {
            pkg.stored(path, media, data.as_slice());
        }
    }
    for (index, files) in ctx.parts.charts.iter().enumerate() {
        let folder = format!("Object {}", index + 1);
        pkg.folder(&format!("{folder}/"), CHART_MIME);
        for (path, media, data) in files {
            pkg.file(&format!("{folder}/{path}"), media, data);
        }
    }
    let bytes = pkg.finish().map_err(map_odf)?;
    Ok((bytes, warnings(&ctx.losses)))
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
    // LibreOffice states the structure protection on the spreadsheet element.
    let protected = if ctx.wb.protected_structure { " table:structure-protected=\"true\"" } else { "" };
    format!(
        "{XML_DECL}<office:document-content{ns} office:version=\"1.3\"><office:scripts/>\
         <office:font-face-decls>{fonts}</office:font-face-decls>\
         <office:automatic-styles>{autos}</office:automatic-styles>\
         <office:body><office:spreadsheet{protected}>{body}</office:spreadsheet></office:body></office:document-content>",
        ns = namespaces(),
        autos = autos,
    )
}

/// `styles.xml`: the default cell style (the one the cells without a style of their own take), the
/// named cell styles, the page layouts and master pages of the sheets, and the text styles of their
/// headers and footers. It declares the font of the workbook's own style and every font the styles use.
fn styles_xml(named: &str, font: &Font, fonts: &BTreeSet<String>, pages: &print::Pages) -> String {
    let mut faces: BTreeSet<&str> = fonts.iter().chain(&pages.autos.fonts).map(String::as_str).collect();
    let name = if font.name.is_empty() { DEFAULT_FONT } else { font.name.as_str() };
    faces.insert(name);
    let face: String = faces.into_iter().map(font_face).collect();
    format!(
        "{XML_DECL}<office:document-styles{ns} office:version=\"1.3\">\
         <office:font-face-decls>{face}</office:font-face-decls>\
         <office:styles>\
         <style:default-style style:family=\"table-cell\"><style:text-properties style:font-name=\"{font}\" fo:font-size=\"{size}pt\"/></style:default-style>\
         {named}</office:styles>\
         <office:automatic-styles>{layouts}{autos}</office:automatic-styles>\
         <office:master-styles>{masters}</office:master-styles>\
         </office:document-styles>",
        ns = namespaces(),
        font = esc_attr(name),
        size = font.size,
        layouts = pages.layouts_xml(),
        autos = pages.autos.xml(),
        masters = pages.masters_xml(),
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
    let global = global_items(wb);
    format!(
        "{XML_DECL}<office:document-settings{ns} office:version=\"1.3\"><office:settings>\
         <config:config-item-set config:name=\"ooo:view-settings\">\
         <config:config-item-map-indexed config:name=\"Views\"><config:config-item-map-entry>\
         <config:config-item config:name=\"ActiveTable\" config:type=\"string\">{active}</config:config-item>\
         <config:config-item-map-named config:name=\"Tables\">{tables}</config:config-item-map-named>\
         </config:config-item-map-entry></config:config-item-map-indexed>\
         </config:config-item-set>\
         <config:config-item-set config:name=\"ooo:configuration-settings\">{global}</config:config-item-set>\
         </office:settings></office:document-settings>",
        ns = namespaces(),
    )
}

/// The document-wide items of `ooo:configuration-settings`. The file has one value of each for the
/// whole document, so they are the active sheet's, which is how LibreOffice keeps them.
fn global_items(wb: &Workbook) -> String {
    let sheet = wb.sheets.get(wb.active_sheet());
    let headings = sheet.is_none_or(|s| s.show_headings);
    let zeros = sheet.is_none_or(|s| s.show_zeros);
    let outline = sheet.is_none_or(|s| s.show_outline_symbols);
    let breaks = sheet.is_none_or(|s| s.show_page_breaks);
    let auto = wb.calc.mode != CalcMode::Manual;
    let items = [
        ("HasColumnRowHeaders", headings),
        ("ShowZeroValues", zeros),
        ("IsOutlineSymbolsSet", outline),
        ("ShowPageBreaks", breaks),
        ("HasSheetTabs", wb.view.show_sheet_tabs),
        ("AutoCalculate", auto),
    ];
    items
        .iter()
        .map(|(name, value)| format!("<config:config-item config:name=\"{name}\" config:type=\"boolean\">{value}</config:config-item>"))
        .collect()
}

/// What the workbook's parts cannot hold, named as losses. The document-wide view options come from
/// the active sheet, so a sheet that sets one of them differently loses its own value.
fn workbook_losses(wb: &Workbook, losses: &mut Losses) {
    let active = wb.sheets.get(wb.active_sheet());
    let differs = active.is_some_and(|a| {
        wb.sheets.iter().any(|s| {
            s.show_headings != a.show_headings
                || s.show_zeros != a.show_zeros
                || s.show_outline_symbols != a.show_outline_symbols
                || s.show_page_breaks != a.show_page_breaks
        })
    });
    if differs {
        losses
            .features
            .insert("headings, zero values, outline symbols and page breaks set differently on each sheet (the file keeps one value for all sheets)");
    }
    if wb.sheets.iter().any(|s| !s.summary_below || !s.summary_right) {
        losses.features.insert("the place of the outline summary rows and columns");
    }
    if wb.sheets.iter().any(|s| s.show_formulas) {
        losses.features.insert("show formulas");
    }
    if !matches!(wb.show_objects, ShowObjects::All) {
        losses.features.insert("whether objects are shown");
    }
    if wb.calc.r1c1 {
        losses.features.insert("the R1C1 reference style");
    }
    if wb.calc.indirect_reference_syntax.is_some() {
        losses.features.insert("the reference syntax of INDIRECT");
    }
    if wb.calc.mode == CalcMode::AutomaticExceptTables {
        losses.features.insert("automatic calculation except data tables");
    }
    // The protection itself is written; only its password has no place in the file.
    if wb.structure_password.is_some() {
        losses.features.insert("the password of the workbook's structure protection");
    }
    if wb.props.custom_properties.is_some() {
        losses.features.insert("custom document properties");
    }
    if !wb.props.others.is_empty() {
        losses.features.insert("the category, the status and the manager of the document");
    }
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

/// `meta.xml`: the document properties. Who made the workbook and who saved it are left out while
/// personal information is removed.
fn meta_xml(wb: &Workbook, losses: &mut text::TextLosses) -> String {
    let p = &wb.props;
    let person = |name: &str| if wb.remove_personal_info { String::new() } else { name.to_string() };
    let mut items = String::new();
    for (tag, value) in [
        ("dc:title", p.title.clone()),
        ("dc:subject", p.subject.clone()),
        ("dc:description", p.description.clone()),
        ("meta:keyword", p.keywords.clone()),
        ("dc:creator", person(&p.last_saved_by)),
        ("meta:initial-creator", person(&p.author)),
        ("meta:creation-date", p.created.clone()),
        ("dc:date", p.modified.clone()),
    ] {
        if !value.is_empty() {
            items.push_str(&format!("<{tag}>{}</{tag}>", text::esc_counted(&value, losses)));
        }
    }
    // The company is personal information too, so it goes with the author when that is removed.
    if !p.company.is_empty() && !wb.remove_personal_info {
        items.push_str(&format!("<meta:user-defined meta:name=\"Company\">{}</meta:user-defined>", text::esc_counted(&p.company, losses)));
    }
    format!("{XML_DECL}<office:document-meta{ns} office:version=\"1.3\"><office:meta>{items}</office:meta></office:document-meta>", ns = namespaces())
}

/// The warnings for what the file does not hold, one line each.
fn warnings(losses: &Losses) -> Vec<String> {
    let mut out = Vec::new();
    // What is written in another form says which one in its name, and is not said to be missing. Some
    // names are lists themselves, so a semicolon parts them.
    let (changed, missing): (Vec<&str>, Vec<&str>) = losses.features.iter().copied().partition(|name| name.contains("written"));
    for (names, what) in [(missing, "not written to the file"), (changed, "written to the file in another form")] {
        if !names.is_empty() {
            out.push(format!("{what}: {}", names.join("; ")));
        }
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
    if !losses.gaps.is_empty() {
        let notes: Vec<&str> = losses.gaps.iter().copied().collect();
        out.push(format!("page margins the file cannot hold exactly: {}", notes.join("; ")));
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
