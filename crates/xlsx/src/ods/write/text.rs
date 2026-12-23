//! Cell text as ODF paragraphs. Lines are paragraphs; a run of spaces is a space plus `text:s` (the spaces
//! at a paragraph's edges are all `text:s`), a tab is `text:tab`, and the characters XML 1.0 cannot hold are
//! left out and counted.

use craft_xml::{esc, esc_attr, is_xml_char};

/// What writing cell text could not keep as it was.
#[derive(Default)]
pub(super) struct TextLosses {
    /// Characters XML 1.0 cannot hold, left out of the text.
    pub(super) dropped: u64,
    /// Carriage returns, written as paragraph breaks: an ODF text cannot hold one (XML reads a literal
    /// one as a line feed, and whitespace in `text:p` is collapsed), so they read back as line feeds.
    pub(super) carriage_returns: u64,
}

/// Writes `text` as `text:p` paragraphs into `out`. With `link`, the first paragraph's text is
/// wrapped in a `text:a` to that location. `losses` counts what the text could not keep.
pub(super) fn paragraphs(out: &mut String, text: &str, link: Option<&str>, losses: &mut TextLosses) {
    losses.carriage_returns += text.matches('\r').count() as u64;
    for (i, line) in lines(text).enumerate() {
        let wrap = if i == 0 { link } else { None };
        if let Some(href) = wrap {
            out.push_str(&format!("<text:p><text:a xlink:href=\"{}\">", esc_attr(href)));
            runs(out, line, losses);
            out.push_str("</text:a></text:p>");
        } else if line.is_empty() {
            out.push_str("<text:p/>");
        } else {
            out.push_str("<text:p>");
            runs(out, line, losses);
            out.push_str("</text:p>");
        }
    }
}

/// `parts` (a style name, if any, and the text) as paragraphs: the parts join to a cell's text, which is split
/// into lines as [`paragraphs`] splits it. A part with a style is written in a `text:span` of that style.
pub(super) fn styled_paragraphs(out: &mut String, parts: &[(Option<&str>, &str)], link: Option<&str>, losses: &mut TextLosses) {
    let text: String = parts.iter().map(|(_, t)| *t).collect();
    losses.carriage_returns += text.matches('\r').count() as u64;
    let mut at = 0;
    let segments: Vec<(usize, usize, Option<&str>)> = parts
        .iter()
        .map(|(style, t)| {
            let segment = (at, at + t.len(), *style);
            at += t.len();
            segment
        })
        .collect();
    for (i, line) in line_ranges(&text).into_iter().enumerate() {
        let mut inner = String::new();
        for &(start, end, style) in &segments {
            let (s, e) = (start.max(line.start), end.min(line.end));
            if s >= e {
                continue;
            }
            match style {
                Some(name) => styled_runs(&mut inner, &text[s..e], name, losses),
                None => runs(&mut inner, &text[s..e], losses),
            }
        }
        match (i == 0).then_some(link).flatten() {
            Some(href) => out.push_str(&format!("<text:p><text:a xlink:href=\"{}\">{inner}</text:a></text:p>", esc_attr(href))),
            None if inner.is_empty() => out.push_str("<text:p/>"),
            None => out.push_str(&format!("<text:p>{inner}</text:p>")),
        }
    }
}

/// `piece`, a part of one line, in a `text:span` of `style`. A tab is written outside the span: LibreOffice
/// drops a `text:tab` inside a span when it reads the file, so each stretch of text between tabs has a span
/// of its own, and the tabs stand between them.
fn styled_runs(out: &mut String, piece: &str, style: &str, losses: &mut TextLosses) {
    for (i, stretch) in piece.split('\t').enumerate() {
        if i > 0 {
            out.push_str("<text:tab/>");
        }
        if stretch.is_empty() {
            continue;
        }
        out.push_str(&format!("<text:span text:style-name=\"{}\">", esc_attr(style)));
        runs(out, stretch, losses);
        out.push_str("</text:span>");
    }
}

/// The byte ranges of the lines of `text`, split as [`lines`] splits it: the same breaks, one range for the
/// empty text too.
fn line_ranges(text: &str) -> Vec<std::ops::Range<usize>> {
    let bytes = text.as_bytes();
    let (mut out, mut start, mut i) = (Vec::new(), 0, 0);
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                out.push(start..i);
                i += if bytes.get(i + 1) == Some(&b'\n') { 2 } else { 1 };
                start = i;
            }
            b'\n' => {
                out.push(start..i);
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    out.push(start..text.len());
    out
}

/// `text` as an attribute value. The characters XML 1.0 cannot hold are left out by the escape, so they are
/// counted in `losses` here, as [`paragraphs`] counts them in text.
pub(super) fn esc_attr_counted(text: &str, losses: &mut TextLosses) -> String {
    losses.dropped += text.chars().filter(|c| !is_xml_char(*c)).count() as u64;
    esc_attr(text)
}

/// `text` as the inside of an element, the characters XML 1.0 cannot hold counted as [`esc_attr_counted`] counts them.
pub(super) fn esc_counted(text: &str, losses: &mut TextLosses) -> String {
    losses.dropped += text.chars().filter(|c| !is_xml_char(*c)).count() as u64;
    esc(text)
}

/// The lines of `text`, split at `\n`, `\r\n` or a lone `\r`. Text with no line break is one line,
/// and the empty text is one empty line.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let current = rest?;
        match current.find(['\n', '\r']) {
            Some(at) => {
                let len = if current[at..].starts_with("\r\n") { 2 } else { 1 };
                rest = Some(&current[at + len..]);
                Some(&current[..at])
            }
            None => {
                rest = None;
                Some(current)
            }
        }
    })
}

/// The inside of a `text:p` for a text that is not a cell's (a chart's title or label, a validation message):
/// its spaces and tabs are written as cell text writes them, so the spaces at its edges survive. A line break
/// stays a literal one, as these texts have always been written.
pub(super) fn inline_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    runs(&mut out, text, &mut TextLosses::default());
    out
}

/// The runs of one line: escaped text, spaces as `text:s`, tabs as `text:tab`.
fn runs(out: &mut String, line: &str, losses: &mut TextLosses) {
    let mut spaces = 0usize;
    let mut started = false;
    for c in line.chars() {
        if c == ' ' {
            spaces += 1;
            continue;
        }
        // A character that is left out writes nothing, so the spaces after it still start the line.
        if !is_xml_char(c) {
            losses.dropped += 1;
            continue;
        }
        flush_spaces(out, &mut spaces, !started);
        started = true;
        match c {
            '\t' => out.push_str("<text:tab/>"),
            c => out.push_str(&esc(c.encode_utf8(&mut [0; 4]))),
        }
    }
    // The spaces at the end of the line are at the end of the paragraph.
    flush_spaces(out, &mut spaces, true);
}

/// `n` spaces. Inside a line: one literal space, then `text:s` for the rest (ODF collapses plain runs). At
/// the edge of a line (`edge`) every space is a `text:s`: this crate's reader drops a literal space at a
/// paragraph's edge (the ODF white-space rule), while a `text:s` is kept, and LibreOffice keeps both.
fn flush_spaces(out: &mut String, spaces: &mut usize, edge: bool) {
    match (*spaces, edge) {
        (0, _) => {}
        (1, true) => out.push_str("<text:s/>"),
        (n, true) => out.push_str(&format!("<text:s text:c=\"{n}\"/>")),
        (1, false) => out.push(' '),
        (n, false) => out.push_str(&format!(" <text:s text:c=\"{}\"/>", n - 1)),
    }
    *spaces = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn para(text: &str, link: Option<&str>) -> (String, TextLosses) {
        let mut out = String::new();
        let mut losses = TextLosses::default();
        paragraphs(&mut out, text, link, &mut losses);
        (out, losses)
    }

    #[test]
    fn lines_become_paragraphs_and_breaks_of_every_kind_split() {
        assert_eq!(para("a\nb\r\nc\rd", None).0, "<text:p>a</text:p><text:p>b</text:p><text:p>c</text:p><text:p>d</text:p>");
        assert_eq!(para("", None).0, "<text:p/>");
        assert_eq!(para("x\n", None).0, "<text:p>x</text:p><text:p/>");
    }

    #[test]
    fn markup_characters_are_escaped_and_spaces_and_tabs_are_runs() {
        let (xml, losses) = para("a<b>&c\t  d   e", None);
        assert_eq!(xml, "<text:p>a&lt;b&gt;&amp;c<text:tab/> <text:s text:c=\"1\"/>d <text:s text:c=\"2\"/>e</text:p>");
        assert_eq!(losses.dropped, 0);
    }

    #[test]
    fn spaces_at_the_edges_of_a_line_are_text_spaces() {
        assert_eq!(para(" one", None).0, "<text:p><text:s/>one</text:p>");
        assert_eq!(para("one ", None).0, "<text:p>one<text:s/></text:p>");
        assert_eq!(para("  two  ", None).0, "<text:p><text:s text:c=\"2\"/>two<text:s text:c=\"2\"/></text:p>");
        assert_eq!(para(" ", None).0, "<text:p><text:s/></text:p>");
        assert_eq!(para("  ", None).0, "<text:p><text:s text:c=\"2\"/></text:p>");
    }

    #[test]
    fn inline_text_writes_its_spaces_and_tabs_as_cell_text_does() {
        assert_eq!(inline_text(" Sales "), "<text:s/>Sales<text:s/>");
        assert_eq!(inline_text("a  b\tc<"), "a <text:s text:c=\"1\"/>b<text:tab/>c&lt;");
        assert_eq!(inline_text("a\nb"), "a\nb");
    }

    #[test]
    fn control_characters_xml_cannot_hold_are_left_out_and_counted() {
        let (xml, losses) = para("a\u{1}b", None);
        assert_eq!(xml, "<text:p>ab</text:p>");
        assert_eq!(losses.dropped, 1);
        // The spaces after a left-out character are still at the start of the line: they stay text spaces.
        let (xml, losses) = para("\u{1}  x", None);
        assert_eq!(xml, "<text:p><text:s text:c=\"2\"/>x</text:p>");
        assert_eq!(losses.dropped, 1);
    }

    #[test]
    fn a_tab_in_a_styled_part_stands_outside_its_span() {
        let mut out = String::new();
        let mut losses = TextLosses::default();
        styled_paragraphs(&mut out, &[(Some("It"), "x\tb"), (None, "c")], None, &mut losses);
        assert_eq!(
            out,
            "<text:p><text:span text:style-name=\"It\">x</text:span><text:tab/><text:span text:style-name=\"It\">b</text:span>c</text:p>"
        );
        let mut out = String::new();
        styled_paragraphs(&mut out, &[(Some("It"), "\t\tz")], None, &mut TextLosses::default());
        assert_eq!(out, "<text:p><text:tab/><text:tab/><text:span text:style-name=\"It\">z</text:span></text:p>");
    }

    #[test]
    fn a_link_wraps_the_first_paragraph() {
        let (xml, _) = para("go\nnext", Some("#Sheet2.A1"));
        assert_eq!(xml, "<text:p><text:a xlink:href=\"#Sheet2.A1\">go</text:a></text:p><text:p>next</text:p>");
    }
}
