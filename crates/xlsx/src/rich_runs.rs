//! The formatted runs of a text cell (Excel's rich text): read from a shared string or an inline
//! string, and written back as the runs of a shared string item (`<si><r><rPr/><t/></r></si>`).

use std::sync::Arc;

use craft_xlsx::TextRun;
use gridcraft_model::{RichRun, RichText};

use crate::styles::{model_font, read_font, run_props_xml};
use crate::xml::{El, decode_xstring, encode_xstring, esc};

/// The rich text of a shared string item read from XML, for the text the cell shows (`text`, the
/// item's [`rich_text`](crate::xml::rich_text)). `None` unless a run has an `rPr` (a run without one
/// has the cell's own font, so a string without any is plain), and unless its runs join to `text`:
/// formats are never kept for characters they were not read with.
pub(crate) fn from_item(si: &El, text: &str, palette: &[u32]) -> Option<Arc<RichText>> {
    if !si.kids("r").any(|r| r.child("rPr").is_some()) {
        return None;
    }
    let mut runs = Vec::new();
    for c in &si.children {
        match c.name.as_str() {
            "t" => runs.push(RichRun { text: decode_xstring(&c.text), font: None }),
            "r" => {
                let font = c.child("rPr").map(|p| read_font(p, palette));
                runs.extend(c.kids("t").map(|t| RichRun { text: decode_xstring(&t.text), font: font.clone() }));
            }
            _ => {}
        }
    }
    joined_to(runs, text)
}

/// The rich text of an inline string (`is`), whose runs the format crate has read (`text` is the
/// string's text, as the cell shows it). Same rules as [`from_item`].
pub(crate) fn from_inline(runs: &[TextRun], text: &str, palette: &[u32]) -> Option<Arc<RichText>> {
    if !runs.iter().any(|r| r.font.is_some()) {
        return None;
    }
    let runs = runs.iter().map(|r| RichRun { text: r.text.clone(), font: r.font.as_ref().map(|f| model_font(f, palette)) }).collect();
    joined_to(runs, text)
}

/// The rich text of `runs` when they join to `text` and keep a font of their own.
fn joined_to(runs: Vec<RichRun>, text: &str) -> Option<Arc<RichText>> {
    let rich = RichText::from_runs(runs)?;
    rich.runs.iter().flat_map(|r| r.text.chars()).eq(text.chars()).then_some(rich)
}

/// The `<r>` runs of a rich text, for the body of a shared string item. `None` when the runs would
/// not read back as the same text: an escape such as `_x0041_` that a run boundary splits is then
/// written plain, which is the one case where formats are lost on save.
pub(crate) fn runs_xml(rich: &RichText) -> Option<String> {
    let mut out = String::new();
    let mut raw = String::new();
    let mut joined = String::new();
    for run in &rich.runs {
        let encoded = encode_xstring(&run.text);
        raw.push_str(&encoded);
        joined.push_str(&run.text);
        out.push_str("<r>");
        if let Some(font) = &run.font {
            out.push_str(&run_props_xml(font));
        }
        out.push_str("<t xml:space=\"preserve\">");
        out.push_str(&esc(&encoded));
        out.push_str("</t></r>");
    }
    (decode_xstring(&raw) == joined).then_some(out)
}
