//! OpenDocument Spreadsheet import (`.ods`, `.ots`) on `craft-odf`. The sheets come with their
//! values, formulas, text and merged ranges; formulas are read into the engine's own syntax,
//! and a formula the engine does not read keeps its saved result.

mod calc;
mod cell;
mod conditional;
mod content;
mod currency;
mod database;
mod encrypted;
mod errors;
pub(crate) mod formula;
mod lines;
mod meta;
mod objects;
mod pivot;
mod print;
mod protection;
mod sparkline;
mod styles;
mod validation;
mod views;
mod write;
mod xml;

use std::io::{Cursor, Read};
use std::sync::Arc;

use craft_xml::{Canonical, Doctype, El, Options as XmlOptions};
use gridcraft_core::{CellError, CellRef, RangeRef, Value};
use gridcraft_model::{Cell, Sheet, Workbook};

use crate::package::MAX_ENTRIES;
use crate::{FunctionInfo, IoError, ReadReport};

pub use encrypted::{decrypt_ods, is_encrypted_ods};
pub use write::{write_ods, write_ods_report, write_ods_report_with};

/// The media type of a spreadsheet, and of a spreadsheet template (`.ots`), which reads the same.
const MIMES: [&[u8]; 2] = [b"application/vnd.oasis.opendocument.spreadsheet", b"application/vnd.oasis.opendocument.spreadsheet-template"];
/// Rows and columns whose size, visibility or outline level one read keeps, over all sheets.
const MAX_LINES: u64 = 1_000_000;
/// Cells with content one read keeps, over all sheets.
const MAX_CELLS: u64 = 1_000_000;
/// Blank cells that state a style of their own one read keeps, over all sheets. LibreOffice
/// writes a formatted range as blank cells, so they are counted apart from the cells with content.
const MAX_BLANK_STYLED: u64 = 200_000;
/// Merged ranges one read keeps, over all sheets.
const MAX_MERGES: u64 = 100_000;
/// Cell placements one read makes over all rows: each piece of a row, placed once on every row it repeats
/// on. Past it the read is refused, since the work grows with rows times pieces and not with what is kept.
const MAX_PLACEMENTS: u64 = 50_000_000;
/// Bytes of cell text and formula text one read keeps, over all sheets.
const MAX_TEXT: u64 = 64 << 20;
/// Bytes of one cell's text, and of one attribute value.
const MAX_CELL_TEXT: usize = 1 << 20;

/// Reads only the small, exact mimetype entry, including when the ZIP uses compression.
/// Looking at a filename or at arbitrary bytes inside the archive is not sufficient.
pub(crate) fn has_mimetype(bytes: &[u8]) -> bool {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else { return false };
    if zip.len() > MAX_ENTRIES {
        return false;
    }
    let Ok(mut file) = zip.by_name("mimetype") else { return false };
    let size = file.size();
    if !MIMES.iter().any(|m| size == m.len() as u64) {
        return false;
    }
    let mut value = Vec::new();
    (&mut file).take(size + 1).read_to_end(&mut value).is_ok() && MIMES.iter().any(|m| value == *m)
}

/// The names of the sheets as the document has them, and as the workbook names them.
pub(crate) struct SheetMap {
    pairs: Vec<(String, String)>,
}

impl SheetMap {
    pub(crate) fn new(ods: &[String], finals: &[String]) -> SheetMap {
        SheetMap { pairs: ods.iter().cloned().zip(finals.iter().cloned()).collect() }
    }

    /// The workbook's name of the sheet the document calls `name`.
    pub(crate) fn final_name(&self, name: &str) -> Option<&str> {
        let exact = self.pairs.iter().find(|(o, _)| o == name);
        exact.or_else(|| self.pairs.iter().find(|(o, _)| o.eq_ignore_ascii_case(name))).map(|(_, f)| f.as_str())
    }
}

/// Imports ODS sheets: values, formulas, displayed text and merged ranges. A formula the engine
/// reads is a live formula; one it does not read keeps its saved result. The report lists, one
/// warning per kind, what was left out. A template (`.ots`) reads the same as a spreadsheet. The
/// writer is [`write_ods`], whose file reads back the same workbook.
pub fn read_ods(bytes: &[u8]) -> Result<(Workbook, ReadReport), IoError> {
    read_ods_with(bytes, FunctionInfo::default())
}

/// [`read_ods`] with what the function library knows about the functions, which decides where a formula
/// outside a matrix takes one value of a range (written with `@`, as Excel shows it).
pub fn read_ods_with(bytes: &[u8], functions: FunctionInfo) -> Result<(Workbook, ReadReport), IoError> {
    // The exact mimetype, as `sniff` requires: craft-odf alone accepts some near misses.
    if !has_mimetype(bytes) {
        return Err(IoError::Format("missing or invalid ODS mimetype".into()));
    }
    let mut package = craft_odf::Package::open(bytes, &craft_odf::Limits::DEFAULT).map_err(map_odf)?;
    if package.is_encrypted() {
        return Err(IoError::Format("the ODS file is encrypted (password-protected); open it with its password".into()));
    }
    let content = package.read("content.xml").map_err(map_odf)?.ok_or_else(|| IoError::Format("the ODS package has no content.xml".into()))?;

    let mut scan = content::scan(&content)?;
    let protected = scan.protected;
    let ods_names = scan.names;
    if ods_names.is_empty() {
        return Err(IoError::Format("ODS contains no worksheets".into()));
    }
    if ods_names.len() > content::MAX_SHEETS {
        return Err(IoError::TooLarge(format!("ODS contains more than {} sheets", content::MAX_SHEETS)));
    }
    let (finals, renamed) = content::final_names(&ods_names);
    let map = SheetMap::new(&ods_names, &finals);

    let mut styles_xml = match package.read("styles.xml").map_err(map_odf)? {
        Some(bytes) => Some(parse_part(&bytes)?),
        None => None,
    };
    let country = styles_xml.as_ref().and_then(currency::country).map(str::to_string);
    for part in styles_xml.iter_mut().chain([&mut scan.styles]) {
        currency::name_symbols(part, country.as_deref());
    }
    let (mut views, settings_failed) = read_views(&mut package)?;
    views.resolve(&ods_names);
    let global = views.global.clone();
    let mut reader = content::Reader::new(&finals, &map, styles::CellStyles::new(styles_xml.as_ref(), &scan.styles), views);
    content::read(&content, &mut reader)?;
    let objects = std::mem::take(&mut reader.objects);
    let (mut wb, mut report) = reader.finish();
    objects::attach(&mut package, &mut wb, &map, objects, &mut report)?;
    if settings_failed {
        report.warn("settings.xml could not be read; the views of the sheets were left out.");
    }
    wb.view = global.workbook_view();
    wb.protected_structure = protected;
    if let Some(mode) = global.calc_mode() {
        wb.calc.mode = mode;
    }
    wb.props = read_props(&mut package, &mut report)?;
    if wb.sheets.is_empty() {
        return Err(IoError::Format("the ODS has no tables".into()));
    }
    if renamed {
        report.warn("Some ODS sheet names were shortened or renamed to valid, unique XLSX sheet names.");
    }
    let mut outside = Vec::with_capacity(wb.sheets.len());
    let mut room = MAX_MATRIX_CELLS;
    for (index, sheet) in wb.sheets.iter_mut().enumerate() {
        let blocked: Vec<CellRef> = sheet.cells.iter().filter(|(_, cell)| has_no_room(cell)).map(|(at, _)| at).collect();
        for &at in &blocked {
            if let Some(f) = Arc::make_mut(sheet).cells.get_mut(at).and_then(|cell| cell.formula.as_mut()) {
                Arc::make_mut(f).array = None;
            }
        }
        let formulas = sheet.cells.iter().filter_map(|(at, cell)| Some((at, cell.formula.as_ref()?.array)));
        let (matrices, single): (Vec<_>, Vec<_>) = formulas.partition(|(_, array)| array.is_some());
        // `blocked` is in the order of the cells, as they are.
        outside.push((index, single.into_iter().map(|(at, _)| at).filter(|at| blocked.binary_search(at).is_err()).collect()));
        let ranges: Vec<RangeRef> = matrices.into_iter().filter_map(|(_, array)| array).filter(|r| !r.is_single()).collect();
        if !ranges.is_empty() {
            clear_matrices(Arc::make_mut(sheet), &ranges, &mut room);
        }
    }
    crate::array_formula::apply_legacy(&mut wb, outside, FunctionInfo { open_document: true, ..functions });
    Ok((wb, report))
}

/// Whether a cell holds a formula that had no room for the cells it fills when the file was saved. A file can only
/// give it as a matrix of one cell, which shows its first value; it stays a formula that fills them once it can.
fn has_no_room(cell: &Cell) -> bool {
    cell.value == Value::Error(CellError::Spill) && cell.formula.as_ref().is_some_and(|f| f.array.is_some_and(|range| range.is_single()))
}

/// Cells of matrix formulas whose saved values are looked at in one file. Past them the values stay.
const MAX_MATRIX_CELLS: usize = 2_000_000;

/// Takes the saved values out of the cells the matrix formulas of a sheet fill. The file holds each as a cell
/// with a value; the formula gives them again, and a value left there would be in its way.
fn clear_matrices(sheet: &mut Sheet, ranges: &[RangeRef], room: &mut usize) {
    for range in ranges {
        let mut looked = 0;
        let under: Vec<CellRef> = sheet
            .cells
            .iter_range(*range)
            .take(*room)
            .inspect(|_| looked += 1)
            .filter(|(at, cell)| *at != range.start && cell.formula.is_none() && !cell.value.is_empty())
            .map(|(at, _)| at)
            .collect();
        *room -= looked;
        for at in under {
            let Some(cell) = sheet.cells.get_mut(at) else { continue };
            (cell.value, cell.rich) = (Value::Empty, None);
            if *cell == Cell::default() {
                sheet.cells.remove(at);
            }
        }
    }
}

/// `styles.xml` as a tree.
fn parse_part(bytes: &[u8]) -> Result<El, IoError> {
    let canonical = Canonical::new(craft_odf::NAMESPACES);
    XmlOptions { doctype: Doctype::Reject, ..XmlOptions::canonical(&canonical).strict() }
        .parse(bytes)
        .map_err(|e| IoError::Xml(format!("ODS styles: {e}")))
}

/// The view settings of `settings.xml`. A part that does not parse leaves the views out and is
/// reported by the caller; it does not stop the read.
fn read_views(package: &mut craft_odf::Package) -> Result<(views::Views, bool), IoError> {
    let Some(bytes) = package.read("settings.xml").map_err(map_odf)? else {
        return Ok((views::Views::default(), false));
    };
    match parse_part(&bytes) {
        Ok(el) => Ok((views::read(&el), false)),
        Err(_) => Ok((views::Views::default(), true)),
    }
}

/// The document properties of `meta.xml`. A part that does not parse leaves them out, with a
/// warning, and does not stop the read.
fn read_props(package: &mut craft_odf::Package, report: &mut ReadReport) -> Result<gridcraft_model::DocProps, IoError> {
    let Some(bytes) = package.read("meta.xml").map_err(map_odf)? else {
        return Ok(gridcraft_model::DocProps::default());
    };
    match parse_part(&bytes) {
        Ok(el) => Ok(meta::read(&el, report)),
        Err(_) => {
            report.warn("meta.xml could not be read; the document properties were left out.");
            Ok(gridcraft_model::DocProps::default())
        }
    }
}

fn map_odf(e: craft_odf::Error) -> IoError {
    if e.is_limit() { IoError::TooLarge(e.to_string()) } else { IoError::Format(e.to_string()) }
}
