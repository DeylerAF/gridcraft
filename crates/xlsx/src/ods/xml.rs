//! Subtrees of `content.xml` and the attribute and text helpers the cell and row readers share.

use craft_xml::{El, Node};

use crate::IoError;

/// Most nodes one captured subtree may hold (a row, a column, a block of names).
const MAX_CAPTURE_NODES: usize = 2_000_000;
/// Most bytes of attribute values and character data one captured subtree may hold.
const MAX_CAPTURE_BYTES: usize = 64 << 20;

/// Builds one element and its descendants from the stream of events, as the reader meets them.
pub(super) struct Capture {
    /// The open elements, outermost first.
    stack: Vec<El>,
    nodes: usize,
    bytes: usize,
}

impl Capture {
    /// A capture whose root is the element that starts with `name` and `attrs`.
    pub(super) fn new(name: &str, attrs: &[(String, String)]) -> Result<Capture, IoError> {
        let mut cap = Capture { stack: Vec::new(), nodes: 0, bytes: 0 };
        cap.start(name, attrs)?;
        Ok(cap)
    }

    /// Opens an element inside the capture (the root first).
    pub(super) fn start(&mut self, name: &str, attrs: &[(String, String)]) -> Result<(), IoError> {
        self.count(1, attrs.iter().map(|(_, v)| v.len()).sum())?;
        self.stack.push(element(name, attrs));
        Ok(())
    }

    /// Adds character data to the innermost open element.
    pub(super) fn text(&mut self, text: String) -> Result<(), IoError> {
        let len = text.len();
        self.count(1, len)?;
        if let Some(top) = self.stack.last_mut() {
            top.children.push(Node::Text(text));
        }
        Ok(())
    }

    /// Closes the innermost open element. Returns the root when it is the one that closes.
    pub(super) fn end(&mut self) -> Option<El> {
        let done = self.stack.pop()?;
        match self.stack.last_mut() {
            Some(parent) => {
                parent.children.push(Node::El(done));
                None
            }
            None => Some(done),
        }
    }

    fn count(&mut self, nodes: usize, bytes: usize) -> Result<(), IoError> {
        self.nodes = self.nodes.saturating_add(nodes);
        self.bytes = self.bytes.saturating_add(bytes);
        if self.nodes > MAX_CAPTURE_NODES {
            return Err(IoError::TooLarge("an ODS element holds more than 2,000,000 nodes".into()));
        }
        if self.bytes > MAX_CAPTURE_BYTES {
            return Err(IoError::TooLarge("an ODS element holds more than 64 MiB of text".into()));
        }
        Ok(())
    }
}

fn element(name: &str, attrs: &[(String, String)]) -> El {
    El { name: name.to_string(), attrs: attrs.to_vec(), children: Vec::new() }
}

/// The value of an attribute, refused when it is longer than a cell may hold.
pub(super) fn attr<'e>(el: &'e El, name: &str) -> Result<Option<&'e str>, IoError> {
    match el.attr(name) {
        Some(v) if v.len() > super::MAX_CELL_TEXT => {
            Err(IoError::TooLarge(format!("an ODS attribute is longer than {} bytes", super::MAX_CELL_TEXT)))
        }
        other => Ok(other),
    }
}

/// A repeat or span count: 1 when absent, refused when it is 0 or not a number.
pub(super) fn count(el: &El, name: &str) -> Result<u32, IoError> {
    match attr(el, name)? {
        None => Ok(1),
        Some(s) => match s.parse::<u32>() {
            Ok(0) | Err(_) => Err(IoError::Format("invalid ODS repeat or span count".into())),
            Ok(n) => Ok(n),
        },
    }
}

/// The displayed text of a cell or annotation, as ODF shows it: the paragraphs joined with line
/// feeds; every run of XML white space becomes one space, except at the start or end of a
/// paragraph; `text:s` spaces are kept as written; `text:tab` and `text:line-break` expand.
/// Returns the text and the number of paragraphs. Annotations are left out.
pub(super) fn displayed_text(el: &El, max: usize) -> Result<(String, usize), IoError> {
    let (value, paragraphs, _) = displayed_runs(el, max)?;
    Ok((value, paragraphs))
}

/// The stretches of a text, each with the name of its style.
pub(super) type StyledRuns = Vec<(Option<String>, String)>;

/// [`displayed_text`] with its runs: the text of each stretch written in one style, in order. A stretch is in
/// the style of the `text:span` (with a `text:style-name`) it is written in, and `None` outside any such span.
pub(super) fn displayed_runs(el: &El, max: usize) -> Result<(String, usize, StyledRuns), IoError> {
    let mut out =
        Text { value: String::new(), paragraphs: 0, max, pending: false, at_start: true, style: None, pending_style: None, starts: Vec::new() };
    out.inline(el)?;
    let mut runs = Vec::with_capacity(out.starts.len());
    for (i, (style, start)) in out.starts.iter().enumerate() {
        let end = out.starts.get(i + 1).map_or(out.value.len(), |next| next.1);
        if end > *start {
            runs.push((style.clone(), out.value[*start..end].to_string()));
        }
    }
    Ok((out.value, out.paragraphs, runs))
}

struct Text {
    value: String,
    paragraphs: usize,
    max: usize,
    /// The style name of the span being read (`None` outside a styled span).
    style: Option<String>,
    /// The style the pending white space was seen in: a space before a span is written in the text around it.
    pending_style: Option<String>,
    /// Each stretch of the text that starts in one style: the style, and where it starts in `value`.
    starts: Vec<(Option<String>, usize)>,
    /// White space seen in the XML and not yet written. It becomes one space before the next
    /// character, unless nothing has been written in the paragraph yet.
    pending: bool,
    /// Nothing has been written in the current paragraph yet.
    at_start: bool,
}

impl Text {
    /// Writes literal text, first the pending space when there is one.
    fn write(&mut self, s: &str) -> Result<(), IoError> {
        if s.is_empty() {
            return Ok(());
        }
        if self.pending && !self.at_start {
            let outer = std::mem::replace(&mut self.style, self.pending_style.clone());
            self.raw(" ")?;
            self.style = outer;
        }
        self.pending = false;
        self.raw(s)?;
        self.at_start = false;
        Ok(())
    }

    fn raw(&mut self, s: &str) -> Result<(), IoError> {
        if self.value.len().saturating_add(s.len()) > self.max {
            return Err(IoError::TooLarge(format!("an ODS cell's text is longer than {} bytes", self.max)));
        }
        if self.starts.last().is_none_or(|(style, _)| *style != self.style) {
            self.starts.push((self.style.clone(), self.value.len()));
        }
        self.value.push_str(s);
        Ok(())
    }

    /// Walks the children of a cell or paragraph-like element.
    fn inline(&mut self, el: &El) -> Result<(), IoError> {
        for node in &el.children {
            match node {
                Node::Text(t) | Node::CData(t) => {
                    for c in t.chars() {
                        if matches!(c, ' ' | '\t' | '\r' | '\n') {
                            if !self.pending {
                                self.pending_style = self.style.clone();
                            }
                            self.pending = true;
                        } else {
                            let mut buf = [0u8; 4];
                            self.write(c.encode_utf8(&mut buf))?;
                        }
                    }
                }
                Node::El(child) => match child.name.as_str() {
                    "office:annotation" | "office:annotation-end" => {}
                    // A drawing in a cell (a picture, a chart, a shape) is read as an object of the
                    // sheet, not as text of the cell.
                    name if name.starts_with("draw:") => {}
                    "text:p" | "text:h" => {
                        if self.paragraphs > 0 {
                            self.raw("\n")?;
                        }
                        self.paragraphs += 1;
                        self.pending = false;
                        self.at_start = true;
                        self.inline(child)?;
                        // The white space at the end of a paragraph is not shown.
                        self.pending = false;
                    }
                    "text:s" => {
                        let n = child.attr("text:c").and_then(|c| c.parse::<usize>().ok()).unwrap_or(1);
                        if n > self.max {
                            return Err(IoError::TooLarge(format!("an ODS run of spaces is longer than {} bytes", self.max)));
                        }
                        self.write(&" ".repeat(n))?;
                    }
                    "text:tab" => self.write("\t")?,
                    "text:span" => {
                        let outer = self.style.clone();
                        if let Some(name) = child.attr("text:style-name") {
                            self.style = Some(name.to_string());
                        }
                        self.inline(child)?;
                        self.style = outer;
                    }
                    "text:line-break" => {
                        self.pending = false;
                        self.raw("\n")?;
                    }
                    _ => self.inline(child)?,
                },
                _ => {}
            }
        }
        Ok(())
    }
}
