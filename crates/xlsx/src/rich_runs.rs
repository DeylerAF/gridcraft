//! The formatted runs of a text cell (Excel's rich text): read from a shared string or an inline
//! string, and written back as the runs of a shared string item (`<si><r><rPr/><t/></r></si>`).

use std::fmt::Write as _;
use std::sync::Arc;

use craft_xlsx::TextRun;
use craft_xml::is_xml_char;
use gridcraft_model::{Font, RichRun, RichText};

use crate::styles::{model_font, read_font, run_props_xml};
use crate::xml::{self, El, decode_xstring, esc};

/// The rich text of a shared string item read from XML, for the text the cell shows (`text`, the
/// item's [`rich_text`](crate::xml::rich_text)). `None` unless a run has an `rPr` (a run without one
/// has the cell's own font, so a string without any is plain), and unless its runs join to `text`:
/// formats are never kept for characters they were not read with.
pub(crate) fn from_item(si: &El, text: &str, palette: &[u32]) -> Option<Arc<RichText>> {
    if !si.kids("r").any(|r| r.child("rPr").is_some()) {
        return None;
    }
    // The fonts of the `<t>` elements, in the order they are decoded in (see `decode_each_t`).
    let mut fonts: Vec<Option<Font>> = Vec::new();
    for c in &si.children {
        match c.name.as_str() {
            "t" => fonts.push(None),
            "r" => {
                let font = c.child("rPr").map(|p| read_font(p, palette));
                fonts.extend(c.kids("t").map(|_| font.clone()));
            }
            _ => {}
        }
    }
    let raws: Vec<&str> = xml::t_elements(si).into_iter().map(|t| t.text.as_str()).collect();
    let runs = xml::decode_each_t(&raws).into_iter().zip(fonts).map(|(text, font)| RichRun { text, font }).collect();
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
    RichText::from_runs(runs).filter(|rich| join_to(&rich.runs, text))
}

/// Whether the runs are those of `text`.
pub(crate) fn join_to(runs: &[RichRun], text: &str) -> bool {
    runs.iter().flat_map(|r| r.text.chars()).eq(text.chars())
}

/// The `<r>` runs of a rich text, for the body of a shared string item. `None` when the runs would
/// not read back as the same text: each run must read as its own text (the reader's reading), and
/// the runs as one joined text too, so a reader that decodes the whole item reads the same text.
/// `minor_font` is the workbook's body font, which a run's scheme link needs (see [`run_props_xml`]).
pub(crate) fn runs_xml(rich: &RichText, minor_font: &str) -> Option<String> {
    let text: Vec<char> = rich.runs.iter().flat_map(|r| r.text.chars()).collect();
    let mut out = String::new();
    let mut raw = String::new();
    let mut per_run = String::new();
    let mut at = 0;
    for run in &rich.runs {
        // What follows the run: an escape that starts here may end in the next run.
        let end = at + run.text.chars().count();
        let encoded = encode_run(&run.text, text.get(end..).unwrap_or_default());
        at = end;
        per_run.push_str(&decode_xstring(&encoded));
        raw.push_str(&encoded);
        out.push_str("<r>");
        if let Some(font) = &run.font {
            out.push_str(&run_props_xml(font, minor_font));
        }
        out.push_str("<t xml:space=\"preserve\">");
        out.push_str(&esc(&encoded));
        out.push_str("</t></r>");
    }
    let joined: String = text.iter().collect();
    (decode_xstring(&raw) == joined && per_run == joined).then_some(out)
}

/// The characters an escape `_xHHHH_` reaches past its start: `_xHHHH` is six.
const ESCAPE_REACH: usize = 6;

/// A run's text as its `<t>` spells it: the encoding of craft's `encode_xstring`, but with the
/// characters after the run (`following`) in view, so an escape that starts in this run and ends in
/// the next is spelled out here too (its underscore is protected). With no following text it is
/// `encode_xstring(s)`, and the runs of a string encode as the whole string does.
fn encode_run(s: &str, following: &[char]) -> String {
    let mut chars: Vec<char> = s.chars().collect();
    let len = chars.len();
    chars.extend(following.iter().take(ESCAPE_REACH));
    let mut out = String::with_capacity(s.len());
    for (i, &c) in chars.iter().take(len).enumerate() {
        // A literal `_xHHHH` followed by `_` or by a character that is escaped would read as an
        // escape: its underscore is protected as `_x005F_`.
        if escape_next(&chars, i).is_some_and(|next| next == '_' || needs_escape(next)) {
            out.push_str("_x005F_");
        } else if needs_escape(c) {
            let _ = write!(out, "_x{:04X}_", c as u32 & 0xFFFF);
        } else {
            out.push(c);
        }
    }
    out
}

/// The character after `_xHHHH` at `i`, when the characters there have the shape of an escape.
fn escape_next(chars: &[char], i: usize) -> Option<char> {
    let ['_', 'x', hex @ .., next] = chars.get(i..i + 7)? else { return None };
    hex.iter().all(char::is_ascii_hexdigit).then_some(*next)
}

/// A character the file cannot carry as it is: not an XML character, or a control character other
/// than tab and line feed.
fn needs_escape(c: char) -> bool {
    !is_xml_char(c) || (c.is_control() && !matches!(c, '\t' | '\n'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::encode_xstring;

    #[test]
    fn a_run_with_nothing_after_it_encodes_as_the_whole_string_does() {
        for s in ["plain", "_x0041_", "a_x00", "x\r\u{1}_", "_x005F_", "_xD83D_", "\u{FFFE}_x", "🙂_x0041"] {
            assert_eq!(encode_run(s, &[]), encode_xstring(s), "{s:?}");
        }
    }

    #[test]
    fn an_escape_split_by_a_run_boundary_is_spelled_out_in_the_first_run() {
        // `_x0041_` is `_x00` then `41_`: the first run protects its underscore, so both runs read
        // back as their own text and the runs join to the escape's text.
        assert_eq!(encode_run("_x00", &['4', '1', '_']), "_x005F_x00");
        assert_eq!(encode_run("41_", &[]), "41_");
        // Only six characters after a run matter: `_x0041_` reaches six past its underscore.
        assert_eq!(encode_run("a_", &['x', '0', '0', '4', '1', '_', 'z', '_']), "a_x005F_");
        // Not an escape when a digit is not hexadecimal, so the underscore stays.
        assert_eq!(encode_run("a_", &['x', '0', '0', '4', 'G', '_']), "a_");
    }
}
