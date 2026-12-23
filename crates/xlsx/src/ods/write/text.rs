//! Cell text as ODF paragraphs. Lines are paragraphs; a run of spaces is a space plus `text:s`, a
//! tab is `text:tab`, and the characters XML 1.0 cannot hold are left out and counted.

use craft_xml::{esc, esc_attr, is_xml_char};

/// Writes `text` as `text:p` paragraphs into `out`. With `link`, the first paragraph's text is
/// wrapped in a `text:a` to that location. `dropped` counts the characters XML cannot hold.
pub(super) fn paragraphs(out: &mut String, text: &str, link: Option<&str>, dropped: &mut u64) {
    for (i, line) in lines(text).enumerate() {
        let wrap = if i == 0 { link } else { None };
        if let Some(href) = wrap {
            out.push_str(&format!("<text:p><text:a xlink:href=\"{}\">", esc_attr(href)));
            runs(out, line, dropped);
            out.push_str("</text:a></text:p>");
        } else if line.is_empty() {
            out.push_str("<text:p/>");
        } else {
            out.push_str("<text:p>");
            runs(out, line, dropped);
            out.push_str("</text:p>");
        }
    }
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

/// The runs of one line: escaped text, spaces as `text:s`, tabs as `text:tab`.
fn runs(out: &mut String, line: &str, dropped: &mut u64) {
    let mut spaces = 0usize;
    for c in line.chars() {
        if c == ' ' {
            spaces += 1;
            continue;
        }
        flush_spaces(out, &mut spaces);
        match c {
            '\t' => out.push_str("<text:tab/>"),
            c if !is_xml_char(c) => *dropped += 1,
            c => out.push_str(&esc(c.encode_utf8(&mut [0; 4]))),
        }
    }
    flush_spaces(out, &mut spaces);
}

/// `n` spaces: one literal space, then `text:s` for the rest (ODF collapses plain runs).
fn flush_spaces(out: &mut String, spaces: &mut usize) {
    match *spaces {
        0 => {}
        1 => out.push(' '),
        n => out.push_str(&format!(" <text:s text:c=\"{}\"/>", n - 1)),
    }
    *spaces = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn para(text: &str, link: Option<&str>) -> (String, u64) {
        let mut out = String::new();
        let mut dropped = 0;
        paragraphs(&mut out, text, link, &mut dropped);
        (out, dropped)
    }

    #[test]
    fn lines_become_paragraphs_and_breaks_of_every_kind_split() {
        assert_eq!(para("a\nb\r\nc\rd", None).0, "<text:p>a</text:p><text:p>b</text:p><text:p>c</text:p><text:p>d</text:p>");
        assert_eq!(para("", None).0, "<text:p/>");
        assert_eq!(para("x\n", None).0, "<text:p>x</text:p><text:p/>");
    }

    #[test]
    fn markup_characters_are_escaped_and_spaces_and_tabs_are_runs() {
        let (xml, dropped) = para("a<b>&c\t  d   e", None);
        assert_eq!(xml, "<text:p>a&lt;b&gt;&amp;c<text:tab/> <text:s text:c=\"1\"/>d <text:s text:c=\"2\"/>e</text:p>");
        assert_eq!(dropped, 0);
    }

    #[test]
    fn control_characters_xml_cannot_hold_are_left_out_and_counted() {
        let (xml, dropped) = para("a\u{1}b", None);
        assert_eq!(xml, "<text:p>ab</text:p>");
        assert_eq!(dropped, 1);
    }

    #[test]
    fn a_link_wraps_the_first_paragraph() {
        let (xml, _) = para("go\nnext", Some("#Sheet2.A1"));
        assert_eq!(xml, "<text:p><text:a xlink:href=\"#Sheet2.A1\">go</text:a></text:p><text:p>next</text:p>");
    }
}
