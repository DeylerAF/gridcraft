//! The original XML of the pictures and shapes of a drawing part, kept so that an object the model
//! still holds unchanged is saved as it was read (see [`gridcraft_model::PreservedObject`]).
//!
//! The spans come from a quick-xml pass over the part's bytes, so an element's own bytes are
//! copied rather than re-serialized. Only the values a save changes are rewritten: the object's
//! id, its relationship ids, and the position and size of an object that was moved or resized.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::ops::Range;

use gridcraft_model::{Anchor, DrawingObject, PreservedObject, Sheet};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::tables::EMU_PER_PX;
use crate::xml;

/// The namespace of relationship ids (`r:id`, `r:embed`).
pub(crate) const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The anchors a drawing holds: `xdr:twoCellAnchor`, `xdr:oneCellAnchor` and `xdr:absoluteAnchor`.
const ANCHORS: [&str; 3] = ["twoCellAnchor", "oneCellAnchor", "absoluteAnchor"];
/// The children of an anchor that place it, rather than being its object.
const PLACEMENT: [&str; 5] = ["from", "to", "ext", "pos", "clientData"];

/// A drawing object's element as the part wrote it, with the namespace declarations it needs.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ObjectSpan {
    /// The element's local name (`sp`, `cxnSp`, `pic`, `AlternateContent`…).
    pub(crate) name: String,
    /// The element's XML, with the declarations of the elements it stands in added.
    pub(crate) xml: String,
}

/// A picture, shape or kept object the reader read from a drawing, to be kept with its XML.
#[derive(Debug)]
pub(crate) struct KeepCandidate {
    /// The drawing part it came from (its relationships are read from there).
    pub(crate) part: String,
    /// The id of the model object.
    pub(crate) id: u32,
    /// The object as the model read it.
    pub(crate) object: DrawingObject,
    /// The anchor it was read with.
    pub(crate) anchor: Anchor,
    /// The element's XML as the part wrote it.
    pub(crate) xml: String,
    /// Relationship ids of the drawing the element does not name but its parts do (a SmartArt's
    /// drawing part, named by its data part), kept with the element.
    pub(crate) extra: Vec<String>,
}

/// The spans of a drawing's objects, in the order `read_drawing` reads its anchors: the anchors
/// outside `mc:AlternateContent` first, then the anchors of each `mc:AlternateContent`'s chosen
/// branch. `expected` is the local name of each object in that order, as the reader found it; the
/// spans come back only when the part holds the same objects, so a part that does not line up
/// keeps nothing.
pub(crate) fn object_spans(bytes: &[u8], expected: &[String]) -> Option<Vec<ObjectSpan>> {
    let found = scan(bytes)?;
    let same = found.len() == expected.len() && found.iter().zip(expected).all(|(f, e)| f.name == *e);
    same.then_some(found)
}

/// An element open while the part is scanned.
struct Open {
    local: String,
    /// Where its start tag begins.
    start: usize,
    /// The namespace declarations of its start tag (prefix, or empty for the default namespace).
    decls: Vec<(String, String)>,
    role: Role,
    /// For an anchor: whether it has its `from` (a one- or two-cell anchor needs it).
    from: bool,
    /// For an anchor: whether its object has started (only the first child element is one).
    taken: bool,
    /// For an anchor: its object, once it has closed.
    object: Option<ObjectSpan>,
    /// For an object: the namespace declarations in scope where it stands, innermost first.
    scope: Vec<(String, String)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Root,
    /// An anchor, under the root (`None`) or in a branch of a root-level `mc:AlternateContent`:
    /// its index and whether the branch is the choice.
    Anchor(Option<(usize, bool)>),
    /// A root-level `mc:AlternateContent`, by its index in the scan's list.
    AlternateContent(usize),
    /// The `mc:Choice` (true) or `mc:Fallback` (false) of an alternate content, by its index.
    Branch(usize, bool),
    Object,
    Other,
}

/// The anchors an `mc:AlternateContent` at the root holds, by branch.
#[derive(Default)]
struct Alternate {
    has_choice: bool,
    choice: Vec<ObjectSpan>,
    fallback: Vec<ObjectSpan>,
}

struct Scan<'t> {
    text: &'t str,
    stack: Vec<Open>,
    direct: Vec<ObjectSpan>,
    alternates: Vec<Alternate>,
    alt: Vec<ObjectSpan>,
}

fn scan(bytes: &[u8]) -> Option<Vec<ObjectSpan>> {
    let data = xml::to_utf8(bytes);
    let text = std::str::from_utf8(&data).ok()?;
    let mut reader = Reader::from_str(text);
    let mut scan = Scan { text, stack: vec![], direct: vec![], alternates: vec![], alt: vec![] };
    loop {
        let before = usize::try_from(reader.buffer_position()).ok()?;
        match reader.read_event().ok()? {
            Event::Eof => break,
            Event::Start(e) => scan.start(&e, before)?,
            Event::Empty(e) => {
                scan.start(&e, before)?;
                scan.end(usize::try_from(reader.buffer_position()).ok()?)?;
            }
            Event::End(_) => scan.end(usize::try_from(reader.buffer_position()).ok()?)?,
            _ => {}
        }
    }
    if !scan.stack.is_empty() {
        return None;
    }
    let mut out = scan.direct;
    out.extend(scan.alt);
    Some(out)
}

impl Scan<'_> {
    fn start(&mut self, e: &BytesStart<'_>, start: usize) -> Option<()> {
        let local = e.local_name().as_ref().to_string();
        let decls = decls_of(e);
        let parent = self.stack.last().map(|p| p.role);
        let mut role = match parent {
            None => Role::Root,
            Some(Role::Root) if ANCHORS.contains(&local.as_str()) => Role::Anchor(None),
            Some(Role::Root) if local == "AlternateContent" => {
                self.alternates.push(Alternate::default());
                Role::AlternateContent(self.alternates.len() - 1)
            }
            Some(Role::AlternateContent(ac)) if local == "Choice" => {
                self.alternates.get_mut(ac)?.has_choice = true;
                Role::Branch(ac, true)
            }
            Some(Role::AlternateContent(ac)) if local == "Fallback" => Role::Branch(ac, false),
            Some(Role::Branch(ac, choice)) if ANCHORS.contains(&local.as_str()) => Role::Anchor(Some((ac, choice))),
            _ => Role::Other,
        };
        let under_anchor = matches!(parent, Some(Role::Anchor(_)));
        if let Some(parent) = self.stack.last_mut()
            && under_anchor
        {
            if local == "from" {
                parent.from = true;
            } else if !parent.taken && !PLACEMENT.contains(&local.as_str()) {
                parent.taken = true;
                role = Role::Object;
            }
        }
        let scope = if role == Role::Object { self.scope() } else { vec![] };
        self.stack.push(Open { local, start, decls, role, from: false, taken: false, object: None, scope });
        Some(())
    }

    /// The namespace declarations in scope at the current position, innermost first.
    fn scope(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = vec![];
        for open in self.stack.iter().rev() {
            for (p, v) in &open.decls {
                if !out.iter().any(|(q, _)| q == p) {
                    out.push((p.clone(), v.clone()));
                }
            }
        }
        out
    }

    fn end(&mut self, end: usize) -> Option<()> {
        let open = self.stack.pop()?;
        match open.role {
            Role::Object => {
                let xml = add_decls(self.text.get(open.start..end)?, &open.scope, &open.decls);
                if let Some(parent) = self.stack.last_mut() {
                    parent.object = Some(ObjectSpan { name: open.local, xml });
                }
            }
            Role::Anchor(place) => {
                let valid = (open.local == "absoluteAnchor" || open.from) && open.object.is_some();
                if let Some(span) = open.object.filter(|_| valid) {
                    match place {
                        None => self.direct.push(span),
                        Some((ac, true)) => self.alternates.get_mut(ac)?.choice.push(span),
                        Some((ac, false)) => self.alternates.get_mut(ac)?.fallback.push(span),
                    }
                }
            }
            Role::AlternateContent(ac) => {
                let alternate = self.alternates.get_mut(ac)?;
                let chosen = if alternate.has_choice { std::mem::take(&mut alternate.choice) } else { std::mem::take(&mut alternate.fallback) };
                self.alt.extend(chosen);
            }
            Role::Root | Role::Branch(..) | Role::Other => {}
        }
        Some(())
    }
}

/// The namespace declarations an element's start tag makes.
fn decls_of(e: &BytesStart<'_>) -> Vec<(String, String)> {
    e.attributes()
        .with_checks(false)
        .flatten()
        .filter_map(|a| {
            let key = a.key.as_ref();
            let value = a.value.to_string();
            if key == "xmlns" { Some((String::new(), value)) } else { key.strip_prefix("xmlns:").map(|p| (p.to_string(), value)) }
        })
        .collect()
}

/// A raw attribute value (as the part wrote it) in a value of double quotes: a double quote the
/// value holds, written inside single quotes in the part, becomes `&quot;`. The other escapes are
/// already in the raw value, so they stay as they are.
fn quoted(raw: &str) -> String {
    raw.replace('"', "&quot;")
}

/// `frag` with the declarations of `scope` it does not make itself (`own`) added to its start tag.
pub(crate) fn add_decls(frag: &str, scope: &[(String, String)], own: &[(String, String)]) -> String {
    let mut add = String::new();
    for (p, v) in scope {
        if own.iter().any(|(q, _)| q == p) {
            continue;
        }
        if p.is_empty() {
            let _ = write!(add, " xmlns=\"{}\"", quoted(v));
        } else {
            let _ = write!(add, " xmlns:{p}=\"{}\"", quoted(v));
        }
    }
    if add.is_empty() {
        return frag.to_string();
    }
    let name_end = frag.char_indices().skip(1).find(|(_, c)| c.is_whitespace() || *c == '/' || *c == '>').map_or(frag.len(), |(i, _)| i);
    format!("{}{add}{}", &frag[..name_end], &frag[name_end..])
}

/// The namespace declarations on a drawing's root element, as (prefix, uri) pairs.
pub(crate) fn root_declarations(xml: &str) -> Vec<(String, String)> {
    let Some(span) = first_tag(xml) else { return vec![] };
    let tag = &xml[span];
    attrs_of(tag).into_iter().filter_map(|(name, range)| Some((name.strip_prefix("xmlns:")?.to_string(), tag[range].to_string()))).collect()
}

/// `body`, an object's element, without the namespace declarations the drawing's root already
/// makes with the same URI: the object is written inside that root, which declares them.
pub(crate) fn without_declarations(body: &str, root: &[(String, String)]) -> String {
    let Some(span) = first_tag(body) else { return body.to_string() };
    let mut tag = body[span.clone()].to_string();
    for (prefix, uri) in root {
        tag = tag.replacen(&format!(" xmlns:{prefix}=\"{}\"", quoted(uri)), "", 1);
    }
    format!("{tag}{}", &body[span.end..])
}

/// The byte range of the first start tag (or empty element) of `xml`.
fn first_tag(xml: &str) -> Option<Range<usize>> {
    let mut reader = Reader::from_str(xml);
    let mut start = 0;
    while let Ok(event) = reader.read_event() {
        let end = usize::try_from(reader.buffer_position()).ok()?;
        match event {
            Event::Eof => return None,
            Event::Start(_) | Event::Empty(_) => return Some(start..end),
            _ => start = end,
        }
    }
    None
}

/// The relationship prefixes the element binds to the relationships namespace (`r`).
pub(crate) fn rel_prefixes(xml: &str) -> Vec<String> {
    let mut out = vec![];
    for span in start_tags(xml) {
        let tag = &xml[span];
        for (name, range) in attrs_of(tag) {
            if let Some(p) = name.strip_prefix("xmlns:")
                && &tag[range] == REL_NS
            {
                out.push(p.to_string());
            }
        }
    }
    out
}

/// Whether `xml` has an attribute of the relationships namespace, through one of `prefixes` (see
/// [`rel_prefixes`]): a relationship id the part must have.
pub(crate) fn refers_to_relationship(xml: &str, prefixes: &[String]) -> bool {
    start_tags(xml)
        .into_iter()
        .any(|span| attrs_of(&xml[span]).iter().any(|(name, _)| name.split_once(':').is_some_and(|(p, _)| prefixes.iter().any(|q| q == p))))
}

/// The relationship ids an object element refers to: a picture's own image (the `r:embed` of its
/// `a:blip`, returned apart when `picture` is set) and the others, such as hyperlinks and picture
/// fills, in file order.
pub(crate) fn referenced(xml: &str, picture: bool) -> (Option<String>, Vec<String>) {
    let prefixes = rel_prefixes(xml);
    let mut own = None;
    let mut others: Vec<String> = vec![];
    for span in start_tags(xml) {
        let tag = &xml[span];
        let blip = local_of(tag_name(tag)) == "blip";
        for (name, range) in attrs_of(tag) {
            let Some((p, local)) = name.split_once(':') else { continue };
            if !prefixes.iter().any(|q| q == p) {
                continue;
            }
            let value = tag[range].to_string();
            if picture && own.is_none() && blip && local == "embed" {
                own = Some(value);
            } else if !others.contains(&value) {
                others.push(value);
            }
        }
    }
    (own, others)
}

/// The XML an object is written with: its element with `id` as its drawing object id, its
/// relationship ids mapped through `rels` (old id → id in the new drawing), and, when it was moved
/// or resized, its `a:off` and `a:ext` as `anchor` places it. Everything else is the bytes read.
///
/// The object's own id goes to its first `cNvPr`; the pieces of a group (its other `cNvPr`s) get
/// fresh ids from `next_id`, so the drawing's ids stay unique. Only the object's own `off` and
/// `ext` (its first ones) take the new place and size: a group's pieces are in its child space and
/// follow the group's box by themselves.
pub(crate) fn element(k: &PreservedObject, anchor: &Anchor, id: usize, next_id: &mut u32, rels: &HashMap<String, String>, sheet: &Sheet) -> String {
    let read = &k.anchor;
    let moved = read.cell != anchor.cell || read.dx != anchor.dx || read.dy != anchor.dy;
    let resized = read.width != anchor.width || read.height != anchor.height;
    let emu = |px: f64| (px * EMU_PER_PX).round() as i64;
    let place = |a: &Anchor| (emu(sheet.col_left(a.cell.col) + f64::from(a.dx)), emu(sheet.row_top(a.cell.row) + f64::from(a.dy)));
    let size = |a: &Anchor| (emu(f64::from(a.width.max(0.0))), emu(f64::from(a.height.max(0.0))));
    let ((mut x, mut y), (mut cx, mut cy)) = (place(anchor), size(anchor));
    let is_group = matches!(k.object, DrawingObject::Kept(_));
    let prefixes = rel_prefixes(&k.xml);
    let (mut cnv_seen, mut xfrm_seen, mut off_seen, mut ext_seen) = (false, false, false, false);
    rewrite_attrs(&k.xml, |local, attrs| {
        let mut edits: Vec<(usize, String)> = vec![];
        let index = |name: &str| attrs.iter().position(|(n, _)| *n == name);
        match local {
            "cNvPr" => {
                if let Some(i) = index("id") {
                    let new = if std::mem::replace(&mut cnv_seen, true) {
                        *next_id = next_id.saturating_add(1);
                        *next_id
                    } else {
                        id as u32
                    };
                    edits.push((i, new.to_string()));
                }
            }
            // The box of a group that lies on its side is not the one of its anchor.
            "xfrm" if !std::mem::replace(&mut xfrm_seen, true) && is_group => {
                let rot = index("rot").and_then(|i| attrs.get(i)).and_then(|(_, rot)| rot.parse::<f64>().ok()).unwrap_or(0.0);
                if super::lies_on_its_side(rot / 60000.0) {
                    let own = super::on_its_side(anchor, sheet);
                    ((x, y), (cx, cy)) = (place(&own), size(&own));
                }
            }
            // An `a:ext` of an extension list has no `cx`, so it is not the object's size.
            "off" if index("x").is_some() && !std::mem::replace(&mut off_seen, true) => {
                if let (true, Some(i), Some(j)) = (moved, index("x"), index("y")) {
                    edits.push((i, x.to_string()));
                    edits.push((j, y.to_string()));
                }
            }
            "ext" if index("cx").is_some() && !std::mem::replace(&mut ext_seen, true) => {
                if let (true, Some(i), Some(j)) = (resized, index("cx"), index("cy")) {
                    edits.push((i, cx.to_string()));
                    edits.push((j, cy.to_string()));
                }
            }
            _ => {}
        }
        for (i, (name, value)) in attrs.iter().enumerate() {
            let is_rel = name.split_once(':').is_some_and(|(p, _)| prefixes.iter().any(|q| q == p));
            if let (true, Some(new)) = (is_rel, rels.get(*value)) {
                edits.push((i, new.clone()));
            }
        }
        edits
    })
}

/// Every start tag of `xml` (empty elements included), as byte ranges.
fn start_tags(xml: &str) -> Vec<Range<usize>> {
    let mut reader = Reader::from_str(xml);
    let mut out = vec![];
    // Events are contiguous: each one starts where the previous one ended.
    let mut start = 0;
    while let Ok(event) = reader.read_event() {
        let Ok(end) = usize::try_from(reader.buffer_position()) else { break };
        match event {
            Event::Eof => break,
            Event::Start(_) | Event::Empty(_) => out.push(start..end),
            _ => {}
        }
        start = end;
    }
    out
}

/// The name of a start tag (`xdr:sp` for `<xdr:sp …>`).
fn tag_name(tag: &str) -> &str {
    let end = tag.get(1..).and_then(|rest| rest.find(|c: char| c.is_whitespace() || c == '/' || c == '>')).map_or(tag.len(), |i| i + 1);
    tag.get(1..end).unwrap_or("")
}

/// The local part of a qualified name.
fn local_of(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// The attributes of a start tag: each name and the byte range of its value, between the quotes.
fn attrs_of(tag: &str) -> Vec<(&str, Range<usize>)> {
    let b = tag.as_bytes();
    let mut out = vec![];
    let mut i = tag_name(tag).len() + 1;
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() || b[i] == b'>' || b[i] == b'/' {
            break;
        }
        let name_start = i;
        while i < b.len() && b[i] != b'=' && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        let name = &tag[name_start..i];
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if b.get(i) != Some(&b'=') {
            break;
        }
        i += 1;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let Some(&quote @ (b'"' | b'\'')) = b.get(i) else { break };
        i += 1;
        let value_start = i;
        while i < b.len() && b[i] != quote {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        out.push((name, value_start..i));
        i += 1;
    }
    out
}

/// `xml` with attribute values replaced. `edit` gets each start tag's local name and its
/// attributes (name, raw value), and returns the new raw values by attribute index. Other bytes
/// stay as they are.
fn rewrite_attrs(xml: &str, mut edit: impl FnMut(&str, &[(&str, &str)]) -> Vec<(usize, String)>) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut last = 0;
    for span in start_tags(xml) {
        let Some(tag) = xml.get(span.clone()) else { continue };
        let attrs = attrs_of(tag);
        let pairs: Vec<(&str, &str)> = attrs.iter().map(|(n, r)| (*n, tag.get(r.clone()).unwrap_or(""))).collect();
        let mut edits = edit(local_of(tag_name(tag)), &pairs);
        if edits.is_empty() {
            continue;
        }
        edits.sort_by_key(|(i, _)| Reverse(attrs.get(*i).map_or(0, |(_, r)| r.start)));
        let mut new_tag = tag.to_string();
        for (i, value) in edits {
            if let Some((_, range)) = attrs.get(i) {
                new_tag.replace_range(range.clone(), &value);
            }
        }
        out.push_str(&xml[last..span.start]);
        out.push_str(&new_tag);
        last = span.end;
    }
    out.push_str(&xml[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attributes_are_found_with_their_value_ranges() {
        let tag = r#"<xdr:sp macro="" a:b='x>y' r:id="rId7"/>"#;
        let attrs = attrs_of(tag);
        let values: Vec<&str> = attrs.iter().map(|(_, r)| &tag[r.clone()]).collect();
        assert_eq!(attrs.iter().map(|(n, _)| *n).collect::<Vec<_>>(), ["macro", "a:b", "r:id"]);
        assert_eq!(values, ["", "x>y", "rId7"]);
        assert_eq!(tag_name(tag), "xdr:sp");
    }

    #[test]
    fn declarations_are_added_only_where_missing() {
        let scope = vec![("a".to_string(), "A".to_string()), ("r".to_string(), REL_NS.to_string())];
        let own = vec![("a".to_string(), "own".to_string())];
        let xml = add_decls("<xdr:sp id=\"1\"/>", &scope, &own);
        assert_eq!(xml, format!("<xdr:sp xmlns:r=\"{REL_NS}\" id=\"1\"/>"));
    }

    /// A declaration written in single quotes keeps its raw double quote: the value is written
    /// back escaped, so the object's start tag stays well-formed.
    #[test]
    fn a_double_quote_in_a_single_quoted_declaration_is_escaped_when_written() {
        let scope = vec![("q".to_string(), "urn:a\"b".to_string())];
        let xml = add_decls("<xdr:sp id=\"1\"/>", &scope, &[]);
        assert_eq!(xml, "<xdr:sp xmlns:q=\"urn:a&quot;b\" id=\"1\"/>");
        assert!(crate::xml::parse(xml.as_bytes()).is_ok(), "{xml}");
    }
}
