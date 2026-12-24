//! The automatic styles of the file: cell, column, row and table styles, and the number formats
//! they use. Each distinct style is written once; a cell refers to its style by name.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use craft_xml::esc_attr;
use gridcraft_model::style::{GradientFill, GradientStop, Theme};
use gridcraft_model::{
    Alignment, BorderLine, BorderStyle, Borders, Color, Font, HAlign, PatternType, Style, StyleId, Underline, VAlign, VertAlign, Workbook,
};

use super::numfmt::{self, DataStyle, Piece, ValueKind};
use super::{Ctx, Losses};
use crate::ods::styles::{MAX_INDENT, MAX_NAMED_STYLES, STACKED};

/// The room LibreOffice leaves between the text of a cell and its sides, in hundredths of a point (0.35 mm).
const OWN_PADDING: u16 = 99;
/// The data style of a number that is shown as it is.
const GENERAL: &str = "<number:number-style style:name=\"N0\"><number:number number:min-integer-digits=\"1\"/></number:number-style>";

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
    pub(super) fn run(&mut self, font: &Font, cell: &Font, theme: &Theme) -> String {
        let [font, cell] = [font, cell].map(|font| {
            let color = font.color.resolve(theme).map_or(font.color, |[r, g, b]| Color::rgb(r, g, b));
            Font { color, ..font.clone() }
        });
        let body = text_props(&font, &cell, &mut self.fonts);
        self.style("text", "", "", &body)
    }

    /// The name of the automatic style of cell style `id` (its font, fill, borders, alignment,
    /// protection and number format), or `None` for the default style, which the document declares.
    pub(super) fn cell(&mut self, wb: &Workbook, id: StyleId, losses: &mut Losses) -> String {
        if let Some(name) = self.cells.get(&id) {
            return name.clone();
        }
        let style = with_rgb(wb.styles.get(id), &wb.theme);
        let base = with_rgb(wb.styles.get(StyleId::DEFAULT), &wb.theme);
        let data = self.data_style(style.num_fmt.as_str(), losses).map(|(name, _)| name);
        let data = data.or_else(|| (!base.num_fmt.is_general()).then(|| self.general()));
        let attrs = data.map_or(String::new(), |name| format!(" style:data-style-name=\"{name}\""));
        let body = cell_body(&style, &base, &mut self.fonts, losses);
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

    /// The data style that shows a number as it is, for a cell without a format where the file's own style has one.
    fn general(&mut self) -> String {
        if !self.list.first().is_some_and(|first| first == GENERAL) {
            self.list.insert(0, GENERAL.into());
        }
        "N0".into()
    }

    /// Writes the main style, which maps each condition to its volatile clause, and the clauses.
    fn write_data_style(&mut self, d: DataStyle) -> (String, ValueKind) {
        let n = self.counts.entry("N").or_insert(0);
        *n += 1;
        let name = format!("N{n}");
        self.list.extend(data_style_parts(&name, &d));
        (name, d.kind)
    }
}

/// The elements of a data style: the main one, which maps each condition to its volatile clause, and the clauses.
fn data_style_parts(name: &str, d: &DataStyle) -> Vec<String> {
    let mut maps = String::new();
    let mut clauses = Vec::with_capacity(d.clauses.len());
    for (i, (cond, piece)) in d.clauses.iter().enumerate() {
        let clause = format!("{name}P{i}");
        maps.push_str(&format!("<style:map style:condition=\"{}\" style:apply-style-name=\"{clause}\"/>", esc_attr(cond)));
        clauses.push(data_style_xml(&clause, piece, " style:volatile=\"true\"", ""));
    }
    let mut parts = vec![data_style_xml(name, &d.main, "", &maps)];
    parts.extend(clauses);
    parts
}

/// The number formats of the styles of `styles.xml`, which cannot name a data style of `content.xml`: each code is
/// written once, as `NS{n}`.
#[derive(Default)]
pub(super) struct Numbers {
    list: Vec<String>,
    names: HashMap<String, Option<String>>,
}

impl Numbers {
    /// The data styles, one after another.
    pub(super) fn xml(&self) -> String {
        self.list.concat()
    }

    /// The attribute that names the data style of a number format code. `General` has none, nor has a code that is not
    /// translated, which the losses name.
    pub(super) fn attr(&mut self, code: &str, losses: &mut Losses) -> String {
        if code.is_empty() || code == "General" {
            return String::new();
        }
        if !self.names.contains_key(code) {
            let name = format!("NS{}", self.names.len() + 1);
            let found = numfmt::translate(code).map(|d| {
                self.list.extend(data_style_parts(&name, &d));
                name
            });
            if found.is_none() {
                losses.formats.insert(code.to_string());
            }
            self.names.insert(code.to_string(), found);
        }
        self.names.get(code).and_then(Option::as_ref).map_or_else(String::new, |name| format!(" style:data-style-name=\"{name}\""))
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

/// The named cell styles of the workbook, as `styles.xml` declares them: each style of
/// `Workbook.cell_styles` but the default one, with its own properties and the default style as its
/// parent. Past `MAX_NAMED_STYLES` the styles are left out, and the losses say so; `Default` is not
/// written, and an empty key or a repeat of an earlier one is left out and named in the losses.
pub(super) fn named_cell_styles(ctx: &mut Ctx) -> String {
    let wb = ctx.wb;
    let base = with_rgb(wb.styles.get(StyleId::DEFAULT), &wb.theme);
    let mut styles = String::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut count = 0usize;
    for (key, style) in &wb.cell_styles {
        if key == "Default" {
            continue;
        }
        if key.is_empty() || !seen.insert(key.as_str()) {
            ctx.losses.features.insert("named cell styles with an empty or repeated name");
            continue;
        }
        if count == MAX_NAMED_STYLES {
            ctx.losses.features.insert("named cell styles past the file's limit");
            break;
        }
        count += 1;
        let attrs = ctx.numbers.attr(style.num_fmt.as_str(), &mut ctx.losses);
        let body = cell_body(&with_rgb(style, &wb.theme), &base, &mut ctx.autos.fonts, &mut ctx.losses);
        styles.push_str(&format!(
            "<style:style style:name=\"CellStyle_5f_{count}\" style:display-name=\"{display}\" style:family=\"table-cell\" style:parent-style-name=\"Default\"{attrs}>{body}</style:style>",
            display = esc_attr(key),
        ));
    }
    styles
}

/// The style with each theme colour replaced by the RGB it has in `theme`: an ODS file has no theme for the colours
/// of its cells. An automatic colour has no RGB and stays automatic.
pub(super) fn with_rgb(style: &Style, theme: &Theme) -> Style {
    let rgb = |c: Color| c.resolve(theme).map_or(c, |[r, g, b]| Color::rgb(r, g, b));
    let mut out = style.clone();
    out.font.color = rgb(out.font.color);
    out.fill.fg = rgb(out.fill.fg);
    out.fill.bg = rgb(out.fill.bg);
    if let Some(gradient) = &style.fill.gradient {
        let stops = gradient.stops.iter().map(|s| GradientStop { position: s.position, color: rgb(s.color) }).collect();
        out.fill.gradient = Some(Arc::new(GradientFill { kind: gradient.kind, stops }));
    }
    let borders = &mut out.borders;
    for side in [&mut borders.left, &mut borders.right, &mut borders.top, &mut borders.bottom, &mut borders.diag_down, &mut borders.diag_up] {
        side.color = rgb(side.color);
    }
    out
}

/// The style every cell starts from, which the file names «Default»: what it has beyond a plain cell. Its font and the
/// size of it are the ones of the whole file (see `styles_xml`), and what it does not have it does not state, since a
/// conditional format takes from here whatever is stated.
pub(super) fn default_style(ctx: &mut Ctx) -> String {
    let plain = Style::default();
    let style = with_rgb(ctx.wb.styles.get(StyleId::DEFAULT), &ctx.wb.theme);
    let (font, align) = (&style.font, &style.align);
    let attrs = ctx.numbers.attr(style.num_fmt.as_str(), &mut ctx.losses);
    let mut cell = String::new();
    if style.fill != plain.fill {
        cell.push_str(&fill_props(&style, &mut ctx.losses));
    }
    for (name, side) in sides(&style.borders).into_iter().filter(|(_, side)| side.style != BorderStyle::None) {
        cell.push_str(&border(name, side));
    }
    if (align.v, align.wrap, align.shrink, align.rotation) != (plain.align.v, false, false, 0) {
        cell.push_str(&alignment(align, &style.borders));
    }
    cell.push_str(align_source(align.h, plain.align.h));
    cell.push_str(&padding(align, &plain.align));
    cell.push_str(&protect(&style, &plain));
    let mut para = align_h(align.h).map_or(String::new(), |h| format!(" fo:text-align=\"{h}\""));
    if align.indent > 0 {
        para.push_str(&indent_margin(align.indent));
    }
    let own = Font { name: String::new(), size: 0.0, ..font.clone() };
    let text = if own == (Font { name: String::new(), size: 0.0, ..plain.font }) {
        String::new()
    } else {
        text_props(&own, &Font::default(), &mut ctx.autos.fonts)
    };
    let mut body = String::new();
    for (tag, props) in [("style:table-cell-properties", cell), ("style:paragraph-properties", para)] {
        if !props.is_empty() {
            body.push_str(&format!("<{tag}{props}/>"));
        }
    }
    format!("<style:style style:name=\"Default\" style:family=\"table-cell\"{attrs}>{body}{text}</style:style>")
}

/// Where the alignment of a cell comes from, which a cell states when it is not what the text and the numbers have.
fn align_source(h: HAlign, base: HAlign) -> &'static str {
    match h {
        HAlign::Fill => " style:text-align-source=\"fix\" style:repeat-content=\"true\"",
        HAlign::General if base != HAlign::General => " style:text-align-source=\"value-type\" style:repeat-content=\"false\"",
        HAlign::General => "",
        _ => " style:text-align-source=\"fix\" style:repeat-content=\"false\"",
    }
}

/// The protection of a cell, when it is not what the file's own style has or a cell has by itself.
fn protect(style: &Style, base: &Style) -> String {
    let p = match (style.protection.locked, style.protection.hidden) {
        (true, false) if base.protection == style.protection => return String::new(),
        (true, false) => "protected",
        (false, false) => "none",
        (false, true) => "formula-hidden",
        (true, true) => "hidden-and-protected",
    };
    format!(" style:cell-protect=\"{p}\"")
}

/// The inner XML of an automatic cell style: its text, paragraph and cell properties. `base` is the style of the file it
/// starts from, so that what `base` has and `style` does not is taken back.
fn cell_body(style: &Style, base: &Style, fonts: &mut BTreeSet<String>, losses: &mut Losses) -> String {
    let text = text_props(&style.font, &base.font, fonts);
    let mut para = String::new();
    if let Some(h) = align_h(style.align.h) {
        para.push_str(&format!(" fo:text-align=\"{h}\""));
    }
    if style.align.indent > 0 || base.align.indent > 0 {
        para.push_str(&indent_margin(style.align.indent));
    }
    let mut cell = fill_props(style, losses);
    cell.push_str(&borders(&style.borders));
    cell.push_str(&alignment(&style.align, &style.borders));
    if style.align.rotation != STACKED && base.align.rotation == STACKED {
        cell.push_str(" style:direction=\"ltr\"");
    } else if style.align.rotation == 0 && base.align.rotation != 0 {
        cell.push_str(" style:rotation-angle=\"0\"");
    }
    if !style.align.shrink && base.align.shrink {
        cell.push_str(" style:shrink-to-fit=\"false\"");
    }
    cell.push_str(align_source(style.align.h, base.align.h));
    cell.push_str(&padding(&style.align, &base.align));
    cell.push_str(&protect(style, base));
    let mut body = format!("<style:table-cell-properties{cell}/>{text}");
    if !para.is_empty() {
        body.push_str(&format!("<style:paragraph-properties{para}/>"));
    }
    body
}

/// The paragraph margin of an indent level, the indent as LibreOffice writes it: one step of 0.10417 inch
/// a level, at most `MAX_INDENT` levels.
pub(super) fn indent_margin(indent: u8) -> String {
    let level = f64::from(indent.min(MAX_INDENT));
    format!(" fo:margin-left=\"{:.4}in\"", level * 0.10417)
}

/// `style:text-properties` for a font, and the font's name for the document's font declarations. What `base`, the font
/// it is written over, has and `font` does not is taken back.
fn text_props(font: &Font, base: &Font, fonts: &mut BTreeSet<String>) -> String {
    let mut a = String::new();
    if !font.name.is_empty() {
        fonts.insert(font.name.clone());
        a.push_str(&format!(" style:font-name=\"{0}\" fo:font-family=\"'{0}'\"", esc_attr(&font.name)));
    }
    if font.size > 0.0 {
        a.push_str(&format!(" fo:font-size=\"{}pt\"", font.size));
    }
    a.push_str(if font.bold { " fo:font-weight=\"bold\"" } else { " fo:font-weight=\"normal\"" });
    a.push_str(if font.italic { " fo:font-style=\"italic\"" } else { " fo:font-style=\"normal\"" });
    a.push_str(underline(font.underline));
    a.push_str(if font.strike { " style:text-line-through-style=\"solid\"" } else { " style:text-line-through-style=\"none\"" });
    match font.color {
        Color::Rgb(c) => a.push_str(&format!(" fo:color=\"#{c:06x}\"")),
        _ if matches!(base.color, Color::Rgb(_)) => a.push_str(" style:use-window-font-color=\"true\""),
        _ => {}
    }
    match font.vert {
        VertAlign::Superscript => a.push_str(" style:text-position=\"super 58%\""),
        VertAlign::Subscript => a.push_str(" style:text-position=\"sub 58%\""),
        VertAlign::Baseline if base.vert != VertAlign::Baseline => a.push_str(" style:text-position=\"0% 100%\""),
        VertAlign::Baseline => {}
    }
    match font.outline {
        true => a.push_str(" style:text-outline=\"true\""),
        false if base.outline => a.push_str(" style:text-outline=\"false\""),
        false => {}
    }
    match font.shadow {
        true => a.push_str(" fo:text-shadow=\"1pt 1pt\""),
        false if base.shadow => a.push_str(" fo:text-shadow=\"none\""),
        false => {}
    }
    format!("<style:text-properties{a}/>")
}

/// The background of a cell, whose colours are plain ones already ([`with_rgb`]). Only solid fills are written: a pattern
/// and a gradient are written as the colour they mix to.
pub(super) fn fill_props(style: &Style, losses: &mut Losses) -> String {
    let fill = &style.fill;
    if fill.pattern != PatternType::None && fill.pattern != PatternType::Solid {
        losses.fills += 1;
    }
    if fill.gradient.as_deref().is_some_and(|g| g.stops.len() >= 2) {
        losses.features.insert("gradient fills");
    }
    match fill.mixed(&Theme::default()) {
        Some([r, g, b]) => format!(" fo:background-color=\"#{r:02x}{g:02x}{b:02x}\""),
        None => " fo:background-color=\"transparent\"".into(),
    }
}

/// The underline of a text. ODF tells how many lines there are apart from how they look.
pub(super) fn underline(line: Underline) -> &'static str {
    match line {
        Underline::None => " style:text-underline-style=\"none\"",
        Underline::Double | Underline::DoubleAccounting => " style:text-underline-style=\"solid\" style:text-underline-type=\"double\"",
        Underline::Single | Underline::SingleAccounting => " style:text-underline-style=\"solid\" style:text-underline-type=\"single\"",
    }
}

/// The four sides and the two diagonals, each as `none` or a width, a style and a colour.
pub(super) fn borders(b: &Borders) -> String {
    sides(b).into_iter().map(|(name, side)| border(name, side)).collect()
}

/// The sides and the diagonals of a cell, by the names the file has for them.
fn sides(b: &Borders) -> [(&'static str, &BorderLine); 6] {
    [
        ("fo:border-left", &b.left),
        ("fo:border-right", &b.right),
        ("fo:border-top", &b.top),
        ("fo:border-bottom", &b.bottom),
        ("style:diagonal-tl-br", &b.diag_down),
        ("style:diagonal-bl-tr", &b.diag_up),
    ]
}

/// The border `name` of a cell: its line, and how thick each of the two of a double one is, and the gap between them.
fn border(name: &str, side: &BorderLine) -> String {
    let widths = match name.strip_prefix("fo:border") {
        Some(side_name) if side.style == BorderStyle::Double => format!(" style:border-line-width{side_name}=\"0.0071in 0.0102in 0.0071in\""),
        _ => String::new(),
    };
    format!(" {name}=\"{}\"{widths}", line(side))
}

/// One border as the file states it (`0.74pt solid #000000`), or `none`: the widths LibreOffice gives the lines of an
/// Excel file.
pub(super) fn line(b: &BorderLine) -> String {
    let (width, style) = match b.style {
        BorderStyle::None => return "none".into(),
        BorderStyle::Hair => (0.06, "solid"),
        BorderStyle::Thin => (0.74, "solid"),
        BorderStyle::Medium => (1.76, "solid"),
        BorderStyle::Thick => (2.49, "solid"),
        BorderStyle::Dotted => (0.74, "dotted"),
        BorderStyle::Dashed => (0.74, "fine-dashed"),
        BorderStyle::MediumDashed => (1.76, "dashed"),
        BorderStyle::Double => (1.76, "double"),
        BorderStyle::DashDot => (0.74, "dash-dot"),
        BorderStyle::MediumDashDot | BorderStyle::SlantDashDot => (1.76, "dash-dot"),
        BorderStyle::DashDotDot => (0.74, "dash-dot-dot"),
        BorderStyle::MediumDashDotDot => (1.76, "dash-dot-dot"),
    };
    let colour = match b.color {
        Color::Rgb(c) => format!("#{c:06x}"),
        _ => "#000000".into(),
    };
    format!("{width}pt {style} {colour}")
}

/// The place of a text in its cell but its side. The borders and the fill of a cell that has both `borders` and a turned
/// text lean with it, as Excel's do, unless the cell says that it stays upright.
pub(super) fn alignment(a: &Alignment, borders: &Borders) -> String {
    let (v, wrap) = match a.v {
        VAlign::Top => ("top", a.wrap),
        VAlign::Center => ("middle", a.wrap),
        VAlign::Bottom => ("bottom", a.wrap),
        // These break their lines by themselves; ODF has no word for them, and LibreOffice has these.
        VAlign::Justify => ("justify", true),
        VAlign::Distributed => ("justify\" loext:vertical-justify=\"distribute", true),
    };
    let mut out = format!(" style:vertical-align=\"{v}\" fo:wrap-option=\"{}\"", if wrap { "wrap" } else { "no-wrap" });
    if a.shrink {
        out.push_str(" style:shrink-to-fit=\"true\"");
    }
    match a.rotation {
        0 => {}
        STACKED => out.push_str(" style:direction=\"ttb\""),
        turn => {
            let bare = Borders { diag_down: BorderLine::default(), diag_up: BorderLine::default(), ..*borders } == Borders::default();
            let align = if a.upright || bare { "none" } else { "bottom" };
            // The angles go from 0 to 359, as LibreOffice counts them.
            out.push_str(&format!(" style:rotation-angle=\"{}\" style:rotation-align=\"{align}\"", turn.rem_euclid(360)));
        }
    }
    out
}

/// The room between the text of a cell and its sides, where it states another than `base`. One that has none where `base`
/// has takes the one of LibreOffice's own cells.
fn padding(a: &Alignment, base: &Alignment) -> String {
    let sides = ["left", "right", "top", "bottom"].into_iter().zip(a.padding.into_iter().zip(base.padding));
    let stated = |(side, (own, base)): (&str, (Option<u16>, Option<u16>))| {
        (own != base).then(|| format!(" fo:padding-{side}=\"{}pt\"", f64::from(own.unwrap_or(OWN_PADDING)) / 100.0))
    };
    sides.filter_map(stated).collect()
}

/// The `fo:text-align` of a horizontal alignment; `General` states none.
pub(super) fn align_h(h: HAlign) -> Option<&'static str> {
    Some(match h {
        HAlign::General => return None,
        HAlign::Left => "start",
        HAlign::Center | HAlign::CenterAcross => "center",
        HAlign::Right => "end",
        HAlign::Fill => "start",
        HAlign::Justify => "justify\" css3t:text-justify=\"auto",
        HAlign::Distributed => "justify\" css3t:text-justify=\"distribute",
    })
}
