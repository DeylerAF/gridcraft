//! OpenDocument Spreadsheet import (`.ods`, `.ots`) on `craft-odf`. The sheets come with their
//! values, formulas, text and merged ranges; formulas are read into the engine's own syntax,
//! and a formula the engine does not read keeps its saved result.

mod calc;
mod cell;
mod conditional;
mod content;
mod database;
mod encrypted;
pub(crate) mod formula;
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

use craft_xml::{Canonical, Doctype, El, Options as XmlOptions};
use gridcraft_model::Workbook;

use crate::package::MAX_ENTRIES;
use crate::{IoError, ReadReport};

pub use encrypted::{decrypt_ods, is_encrypted_ods};
pub use write::{write_ods, write_ods_report};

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
    // The exact mimetype, as `sniff` requires: craft-odf alone accepts some near misses.
    if !has_mimetype(bytes) {
        return Err(IoError::Format("missing or invalid ODS mimetype".into()));
    }
    let mut package = craft_odf::Package::open(bytes, &craft_odf::Limits::DEFAULT).map_err(map_odf)?;
    if package.is_encrypted() {
        return Err(IoError::Format("the ODS file is encrypted (password-protected); open it with its password".into()));
    }
    let content = package.read("content.xml").map_err(map_odf)?.ok_or_else(|| IoError::Format("the ODS package has no content.xml".into()))?;

    let scan = content::scan(&content)?;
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

    let styles_xml = match package.read("styles.xml").map_err(map_odf)? {
        Some(bytes) => Some(parse_part(&bytes)?),
        None => None,
    };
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
    Ok((wb, report))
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
