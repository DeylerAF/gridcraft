//! The automatic styles of the file: cell, column, row and table styles, and the number formats
//! they use. Each distinct style is written once; a cell refers to its style by name.

use std::collections::{BTreeSet, HashMap};

use craft_xml::esc_attr;
use gridcraft_model::{Alignment, BorderLine, BorderStyle, Color, Font, HAlign, PatternType, Style, StyleId, Underline, VAlign, VertAlign, Workbook};

use super::Losses;
use super::numfmt::{self, DataStyle, Piece, ValueKind};
use crate::ods::styles::MAX_INDENT;

/// The automatic styles written into `content.xml`, and what they refer to.
#[derive(Default)]
pub(super) struct Autos {
    /// Each automatic style's XML, in the order written.
    list: Vec<String>,
    /// The name of each style already written, by its family, parent and body.
    names: HashMap<String, String>,
    /// Per family prefix, how many names were given.
    counts: HashMap<&'static str, u32>,
    /// The name of each cell style of the workbook, by id.
    cells: HashMap<StyleId, String>,
    /// The data style of each number format code: its name and value type, or `None` when the
    /// format is not translated.
    data: HashMap<String, Option<(String, ValueKind)>>,
    /// Font names the document declares in `styles.xml`.
    pub(super) fonts: BTreeSet<String>,
}

impl Autos {
    /// The automatic styles, one after another.
    pub(super) fn xml(&self) -> String {
        self.list.concat()
    }

    /// A style of `family` with `parent`, `body` its inner XML and `attrs` its extra attributes; the
    /// same style twice is written once and gets the same name.
    pub(super) fn style(&mut self, family: &'static str, parent: &str, attrs: &str, body: &str) -> String {
        let key = format!("{family}|{parent}|{attrs}|{body}");
        if let Some(name) = self.names.get(&key) {
            return name.clone();
        }
        let prefix = match family {
            "table-cell" => "ce",
            "table-column" => "co",
            "table-row" => "ro",
            _ => "ta",
        };
        let n = self.counts.entry(prefix).or_insert(0);
        *n += 1;
        let name = format!("{prefix}{n}");
        let parent_attr = if parent.is_empty() { String::new() } else { format!(" style:parent-style-name=\"{}\"", esc_attr(parent)) };
        self.list.push(format!("<style:style style:name=\"{name}\" style:family=\"{family}\"{parent_attr}{attrs}>{body}</style:style>"));
        self.names.insert(key, name.clone());
        name
    }

    /// The name of the automatic text style of a run of rich text in `font`: its face, size, emphasis, colour
    /// and position, as a span of a cell's text states them.
    pub(super) fn run(&mut self, font: &Font) -> String {
        let body = text_props(font, &mut self.fonts);
        self.style("text", "", "", &body)
    }

    /// The name of the automatic style of cell style `id` (its font, fill, borders, alignment,
    /// protection and number format), or `None` for the default style, which the document declares.
    pub(super) fn cell(&mut self, wb: &Workbook, id: StyleId, losses: &mut Losses) -> String {
        if let Some(name) = self.cells.get(&id) {
            return name.clone();
        }
        let style = wb.styles.get(id).clone();
        let data = self.data_style(style.num_fmt.as_str(), losses).map(|(name, _)| name);
        let attrs = data.map_or(String::new(), |name| format!(" style:data-style-name=\"{name}\""));
        let body = cell_body(&style, &mut self.fonts, losses);
        let name = self.style("table-cell", "Default", &attrs, &body);
        self.cells.insert(id, name.clone());
        name
    }

    /// The data style of a number format code, its name and value type; `General` has none.
    /// A code that is not translated is written as General, and the losses say so.
    pub(super) fn data_style(&mut self, code: &str, losses: &mut Losses) -> Option<(String, ValueKind)> {
        if code.is_empty() || code == "General" {
            return None;
        }
        if let Some(known) = self.data.get(code) {
            return known.clone();
        }
        let found = numfmt::translate(code).map(|d| self.write_data_style(d));
        if found.is_none() {
            losses.formats.insert(code.to_string());
        }
        self.data.insert(code.to_string(), found.clone());
        found
    }

    /// Writes the main style, which maps each condition to its volatile clause, and the clauses.
    fn write_data_style(&mut self, d: DataStyle) -> (String, ValueKind) {
        let n = self.counts.entry("N").or_insert(0);
        *n += 1;
        let name = format!("N{n}");
        let mut maps = String::new();
        let mut clauses = Vec::with_capacity(d.clauses.len());
        for (i, (cond, piece)) in d.clauses.iter().enumerate() {
            let clause = format!("{name}P{i}");
            maps.push_str(&format!("<style:map style:condition=\"{}\" style:apply-style-name=\"{clause}\"/>", esc_attr(cond)));
            clauses.push(data_style_xml(&clause, piece, " style:volatile=\"true\"", ""));
        }
        self.list.push(data_style_xml(&name, &d.main, "", &maps));
        self.list.extend(clauses);
        (name, d.kind)
    }
}

/// One data style element: its name, its extra attributes, its own attributes, its content and
/// the maps that follow the content.
fn data_style_xml(name: &str, piece: &Piece, extra: &str, maps: &str) -> String {
    format!(
        "<number:{el} style:name=\"{name}\"{extra}{attrs}>{inner}{maps}</number:{el}>",
        el = piece.element,
        attrs = piece.attrs,
        inner = piece.inner
    )
}

/// The inner XML of an automatic cell style: its text, paragraph and cell properties.
fn cell_body(style: &Style, fonts: &mut BTreeSet<String>, losses: &mut Losses) -> String {
    let text = text_props(&style.font, fonts);
    let mut para = String::new();
    if let Some(h) = align_h(style.align.h) {
        para.push_str(&format!(" fo:text-align=\"{h}\""));
    }
    if style.align.indent > 0 {
        // The indent level as the paragraph's left margin (LibreOffice's step of 0.1042 inch).
        let level = f64::from(style.align.indent.min(MAX_INDENT));
        para.push_str(&format!(" fo:margin-left=\"{:.4}in\"", level * 0.10417));
    }
    let mut cell = fill_props(style, losses);
    cell.push_str(&borders(&style.borders));
    cell.push_str(&alignment(&style.align));
    if !style.protection.locked || style.protection.hidden {
        let p = match (style.protection.locked, style.protection.hidden) {
            (false, _) => "none",
            _ => "hidden-and-protected",
        };
        cell.push_str(&format!(" style:cell-protect=\"{p}\""));
    }
    let mut body = format!("<style:table-cell-properties{cell}/>{text}");
    if !para.is_empty() {
        body.push_str(&format!("<style:paragraph-properties{para}/>"));
    }
    body
}

/// `style:text-properties` for a font, and the font's name for the document's font declarations.
fn text_props(font: &Font, fonts: &mut BTreeSet<String>) -> String {
    let mut a = String::new();
    if !font.name.is_empty() {
        fonts.insert(font.name.clone());
        a.push_str(&format!(" style:font-name=\"{0}\" fo:font-family=\"'{0}'\"", esc_attr(&font.name)));
    }
    a.push_str(&format!(" fo:font-size=\"{}pt\"", font.size));
    a.push_str(if font.bold { " fo:font-weight=\"bold\"" } else { " fo:font-weight=\"normal\"" });
    a.push_str(if font.italic { " fo:font-style=\"italic\"" } else { " fo:font-style=\"normal\"" });
    let underline = match font.underline {
        Underline::None => "none",
        Underline::Double | Underline::DoubleAccounting => "double",
        Underline::Single | Underline::SingleAccounting => "solid",
    };
    a.push_str(&format!(" style:text-underline-style=\"{underline}\""));
    a.push_str(if font.strike { " style:text-line-through-style=\"solid\"" } else { " style:text-line-through-style=\"none\"" });
    if let Color::Rgb(c) = font.color {
        a.push_str(&format!(" fo:color=\"#{c:06x}\""));
    }
    match font.vert {
        VertAlign::Superscript => a.push_str(" style:text-position=\"super 58%\""),
        VertAlign::Subscript => a.push_str(" style:text-position=\"sub 58%\""),
        VertAlign::Baseline => {}
    }
    format!("<style:text-properties{a}/>")
}

/// The background of a cell. Only solid fills are written; a pattern is written as its colour.
fn fill_props(style: &Style, losses: &mut Losses) -> String {
    let fill = &style.fill;
    if fill.pattern != PatternType::None && fill.pattern != PatternType::Solid {
        losses.fills += 1;
    }
    // A gradient is written as its first colour, a solid background; the gradient itself is not written.
    let gradient = fill.gradient.as_deref().filter(|g| g.stops.len() >= 2);
    if gradient.is_some() {
        losses.features.insert("gradient fills");
    }
    let colour = gradient.filter(|_| fill.pattern == PatternType::Solid).map_or(fill.fg, |g| g.first_color());
    match (fill.pattern, colour) {
        (PatternType::None, _) => " fo:background-color=\"transparent\"".into(),
        (_, Color::Rgb(c)) => format!(" fo:background-color=\"#{c:06x}\""),
        _ => " fo:background-color=\"transparent\"".into(),
    }
}

/// The four sides and the two diagonals, each as `none` or a width, a style and a colour.
fn borders(b: &gridcraft_model::Borders) -> String {
    format!(
        " fo:border-left=\"{}\" fo:border-right=\"{}\" fo:border-top=\"{}\" fo:border-bottom=\"{}\" style:diagonal-tl-br=\"{}\" style:diagonal-bl-tr=\"{}\"",
        line(&b.left),
        line(&b.right),
        line(&b.top),
        line(&b.bottom),
        line(&b.diag_down),
        line(&b.diag_up)
    )
}

/// One border as the file states it (`0.75pt solid #000000`), or `none`.
fn line(b: &BorderLine) -> String {
    let (width, style) = match b.style {
        BorderStyle::None => return "none".into(),
        BorderStyle::Thin => (0.75, "solid"),
        BorderStyle::Medium => (1.5, "solid"),
        BorderStyle::Thick => (2.5, "solid"),
        BorderStyle::Hair | BorderStyle::Dotted => (0.75, "dotted"),
        BorderStyle::Dashed | BorderStyle::MediumDashed => (0.75, "dashed"),
        BorderStyle::Double => (0.75, "double"),
        BorderStyle::DashDot | BorderStyle::MediumDashDot | BorderStyle::SlantDashDot => (0.75, "dash-dot"),
        BorderStyle::DashDotDot | BorderStyle::MediumDashDotDot => (0.75, "dash-dot-dot"),
    };
    let colour = match b.color {
        Color::Rgb(c) => format!("#{c:06x}"),
        _ => "#000000".into(),
    };
    format!("{width}pt {style} {colour}")
}

fn alignment(a: &Alignment) -> String {
    let v = match a.v {
        VAlign::Top => "top",
        VAlign::Center => "middle",
        VAlign::Bottom | VAlign::Justify | VAlign::Distributed => "bottom",
    };
    let mut out = format!(" style:vertical-align=\"{v}\" fo:wrap-option=\"{}\"", if a.wrap { "wrap" } else { "no-wrap" });
    if a.shrink {
        out.push_str(" style:shrink-to-fit=\"true\"");
    }
    if a.rotation != 0 {
        out.push_str(&format!(" style:rotation-angle=\"{}\"", a.rotation));
    }
    out
}

/// The `fo:text-align` of a horizontal alignment; `General` states none.
fn align_h(h: HAlign) -> Option<&'static str> {
    Some(match h {
        HAlign::General => return None,
        HAlign::Left => "start",
        HAlign::Center | HAlign::CenterAcross => "center",
        HAlign::Right => "end",
        HAlign::Justify | HAlign::Fill | HAlign::Distributed => "justify",
    })
}
