//! What saving the workbook would lose: the notice an interactive save asks about first, and the
//! `warnings` of a programmatic one.

use serde_json::{Value as Json, json};

use super::{Result, Session, str_param};
use crate::io::FileKind;

/// Sheet names a warning spells out before it only counts the rest.
const MAX_NAMES: usize = 10;

/// What a save would lose. Worksheet UIDs and imported chart-sheet IDs with their names
/// identify the exact sheets affected, regardless of tab order.
#[derive(Clone, Debug, Default)]
pub struct SaveLosses {
    /// What an .ods save loses, as the messages the warnings give: what opening the file left out and
    /// what the ODS writer cannot hold.
    ods: Vec<String>,
    /// The sheets left out of whole-workbook printing: their identity and name, in tab order.
    excluded: Vec<(u64, String)>,
    /// Source sheet id and name of each chart sheet the native format cannot retain.
    omitted_charts: Vec<(u64, String)>,
    /// Omitted chart sheets whose opaque graphs contain unsupported external relationships.
    unsupported_external_charts: Vec<(u64, String)>,
    /// The sheets with a header or footer longer than an .xlsx file keeps: their identity and name.
    long_headers: Vec<(u64, String)>,
    native_alternative: bool,
}

impl PartialEq for SaveLosses {
    fn eq(&self, other: &SaveLosses) -> bool {
        let worksheets = |entries: &[(u64, String)]| entries.iter().map(|(uid, _)| *uid).collect::<std::collections::BTreeSet<_>>();
        worksheets(&self.excluded) == worksheets(&other.excluded)
            && worksheets(&self.long_headers) == worksheets(&other.long_headers)
            && self.ods == other.ods
            && self.omitted_charts.iter().collect::<std::collections::BTreeSet<_>>()
                == other.omitted_charts.iter().collect::<std::collections::BTreeSet<_>>()
            && self.unsupported_external_charts.iter().collect::<std::collections::BTreeSet<_>>()
                == other.unsupported_external_charts.iter().collect::<std::collections::BTreeSet<_>>()
    }
}

impl SaveLosses {
    pub fn is_empty(&self) -> bool {
        self.ods.is_empty()
            && self.excluded.is_empty()
            && self.omitted_charts.is_empty()
            && self.unsupported_external_charts.is_empty()
            && self.long_headers.is_empty()
    }

    /// Whether a native copy avoids this XLSX loss without omitting chart sheets.
    pub fn offers_native_alternative(&self) -> bool {
        self.native_alternative
    }

    /// What to tell the user, one message for each kind of loss.
    pub fn messages(&self) -> Vec<String> {
        let mut messages = Vec::new();
        // Each loss is its own message, so the list names it once: the save result carries the writer's
        // warnings too, and `with_warnings` does not repeat a message it already has.
        messages.extend(self.ods.iter().cloned());
        if !self.excluded.is_empty() {
            let list = sheet_list(&self.excluded);
            let alternative = if self.native_alternative {
                "A GridCraft workbook (.json) keeps it."
            } else {
                "A GridCraft workbook (.json) would keep it but would leave out chart sheets that it cannot retain."
            };
            messages.push(format!(
                "An .xlsx file can't keep that a sheet is left out of whole-workbook printing. Once the file is opened again, these sheets print with the others: {list}. {alternative}"
            ));
        }
        if !self.long_headers.is_empty() {
            let list = sheet_list(&self.long_headers);
            messages.push(format!(
                "An .xlsx file keeps {} characters of a header or footer. The end of a longer one is left out on these sheets: {list}.",
                gridcraft_xlsx::MAX_HEADER_FOOTER
            ));
        }
        if !self.omitted_charts.is_empty() {
            let unsupported_ids = self.unsupported_external_charts.iter().map(|(id, _)| *id).collect::<std::collections::BTreeSet<_>>();
            if !self.unsupported_external_charts.is_empty() {
                let list = sheet_list(&self.unsupported_external_charts);
                messages.push(format!("These chart sheets contain unsupported external relationships and will be omitted from the GridCraft workbook: {list}. Other valid chart sheets and workbook content are kept. Keep the original .xlsx file to retain them."));
            }
            let remaining = self.omitted_charts.iter().filter(|(id, _)| !unsupported_ids.contains(id)).cloned().collect::<Vec<_>>();
            if !remaining.is_empty() {
                let list = sheet_list(&remaining);
                messages
                    .push(format!("The native workbook format cannot keep these chart sheets: {list}. Keep the original .xlsx file to retain them."));
            }
        }
        messages
    }
}

fn sheet_list(entries: &[(u64, String)]) -> String {
    let mut list = entries.iter().take(MAX_NAMES).map(|(_, name)| name.as_str()).collect::<Vec<_>>().join(", ");
    if let Some(more) = entries.len().checked_sub(MAX_NAMES).filter(|n| *n > 0) {
        list.push_str(&format!(" (and {more} more)"));
    }
    list
}

/// What the save command `id` (`file.save`, `file.saveAs`) with these params would lose; nothing
/// when the format keeps everything, and when the command would ask for a file first (Save As
/// with no path always does, so nothing is known about what it writes). CSV and HTML are copies
/// that never become the workbook's file, so only workbook formats are asked about.
pub fn save_losses(s: &Session, id: &str, p: &Json) -> SaveLosses {
    let Some(d) = s.active() else { return SaveLosses::default() };
    let own = d.path.as_deref().filter(|_| id != "file.saveAs");
    let Some(path) = str_param(p, "path").or(own) else { return SaveLosses::default() };
    let kind = super::save_kind(d, path);
    // The workbook as the save writes it: relative links rebased for the new folder (JSON and ODS).
    let rebased = match kind {
        Some(FileKind::Json | FileKind::Ods) => crate::io::source_dir(path).and_then(|dir| gridcraft_xlsx::rebase_links(&d.wb, &dir)),
        _ => None,
    };
    let wb = rebased.as_ref().unwrap_or(&d.wb);
    if kind == Some(FileKind::Ods) {
        return ods_losses(d, wb);
    }
    format_losses(wb, kind)
}

/// What saving the document as .ods loses: what opening its file left out (`ods_read_losses`: the reader's
/// warnings of an ODS source, kept until an .ods save writes the file), and what the ODS writer cannot hold
/// of `wb`, the workbook as the save writes it.
fn ods_losses(d: &crate::DocState, wb: &gridcraft_model::Workbook) -> SaveLosses {
    let mut ods = d.ods_read_losses.clone();
    for warning in crate::io::ods_warnings(wb).unwrap_or_default() {
        if !ods.contains(&warning) {
            ods.push(warning);
        }
    }
    SaveLosses { ods, ..SaveLosses::default() }
}

/// What encoding the active workbook as .xlsx (a download) would lose.
pub fn xlsx_save_losses(s: &Session) -> SaveLosses {
    s.active().map(|d| xlsx_losses(&d.wb)).unwrap_or_default()
}

fn xlsx_losses(wb: &gridcraft_model::Workbook) -> SaveLosses {
    let excluded: Vec<_> = wb.sheets.iter().filter(|sh| sh.print.excluded).map(|sh| (sh.uid.get(), sh.name.clone())).collect();
    let native_alternative = !excluded.is_empty() && native_losses(wb).omitted_charts.is_empty();
    let long = |sh: &gridcraft_model::Sheet| {
        let p = &sh.print;
        let parts = [&p.header, &p.footer, &p.first_header, &p.first_footer, &p.even_header, &p.even_footer];
        parts.iter().any(|part| part.chars().count() > gridcraft_xlsx::MAX_HEADER_FOOTER)
    };
    let long_headers = wb.sheets.iter().filter(|sh| long(sh)).map(|sh| (sh.uid.get(), sh.name.clone())).collect();
    SaveLosses { excluded, long_headers, native_alternative, ..SaveLosses::default() }
}

/// What a native JSON save loses that an .xlsx save keeps. A chart sheet whose data sheet is gone
/// is left out of both.
fn native_losses(wb: &gridcraft_model::Workbook) -> SaveLosses {
    let named = |sheet: &gridcraft_model::PreservedSheet| (u64::from(sheet.sheet_id), sheet.name.clone());
    let mut losses =
        SaveLosses { omitted_charts: gridcraft_xlsx::native_chart_sheet_omissions(wb).into_iter().map(named).collect(), ..SaveLosses::default() };
    let native = gridcraft_xlsx::native_workbook(wb);
    if let Some(p) = native.as_ref().unwrap_or(wb).preserved.as_ref() {
        losses.omitted_charts.extend(p.native_chart_sheet_omissions().into_iter().map(named));
        losses.unsupported_external_charts = p.native_chart_sheet_unsupported_external_relationships().into_iter().map(named).collect();
    }
    losses
}

fn format_losses(wb: &gridcraft_model::Workbook, kind: Option<FileKind>) -> SaveLosses {
    match kind {
        Some(FileKind::Xlsx) => xlsx_losses(wb),
        Some(FileKind::Json) => native_losses(wb),
        _ => SaveLosses::default(),
    }
}

/// Runs a save and adds what it lost to the result as `warnings`. A save with no loss, and one
/// that only asked for a file, return what they did before.
pub(super) fn reported(s: &mut Session, id: &str, p: &Json, save: fn(&mut Session, &Json) -> Result<Json>) -> Result<Json> {
    let losses = save_losses(s, id, p);
    with_warnings(save(s, p)?, losses)
}

/// [`reported`] for `file.saveBytes`, whose format is named instead of a path. An .ods save encodes the
/// workbook once: the writer's warnings come back with the save's result, and only what the file it read
/// left out is added after them, each once (the same list [`ods_losses`] gives for the workbook).
pub(super) fn reported_bytes(s: &mut Session, p: &Json, save: fn(&mut Session, &Json) -> Result<Json>) -> Result<Json> {
    let name = format!("Book.{}", str_param(p, "format").unwrap_or("xlsx"));
    let kind = FileKind::from_path(&name);
    if kind == Some(FileKind::Ods) {
        // Read before the save: it leaves the read losses as they are, but they are the document's
        // until a save to the file itself writes it.
        let ods = s.doc()?.ods_read_losses.clone();
        return with_warnings(save(s, p)?, SaveLosses { ods, ..SaveLosses::default() });
    }
    let losses = format_losses(&s.doc()?.wb, kind);
    with_warnings(save(s, p)?, losses)
}

/// Adds what a save loses to its `warnings`, after any the save itself returned (each message once).
fn with_warnings(mut r: Json, losses: SaveLosses) -> Result<Json> {
    let messages = losses.messages();
    if let Some(o) = r.as_object_mut().filter(|_| !messages.is_empty()) {
        let mut all: Vec<Json> = o.get("warnings").and_then(Json::as_array).cloned().unwrap_or_default();
        for message in messages {
            if !all.iter().any(|w| w.as_str() == Some(message.as_str())) {
                all.push(json!(message));
            }
        }
        o.insert("warnings".into(), Json::Array(all));
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_longer_than_an_xlsx_file_keeps_is_said_before_the_save() {
        let mut s = Session::new();
        s.new_workbook();
        let said = |s: &Session| xlsx_save_losses(s).messages();
        assert!(said(&s).is_empty());
        let long = "a".repeat(gridcraft_xlsx::MAX_HEADER_FOOTER + 1);
        let doc = s.active_mut().expect("a workbook");
        std::sync::Arc::make_mut(&mut doc.wb).sheet_mut(0).expect("a sheet").print.even_footer = long;
        let messages = said(&s);
        assert!(messages.len() == 1 && messages[0].contains("255 characters") && messages[0].contains("Sheet1"), "{messages:?}");
        // the other formats keep all of it
        assert!(save_losses(&s, "file.saveAs", &json!({"path": "book.ods"})).is_empty());
    }
}
