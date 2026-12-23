//! Shapes as the file holds them: a custom shape (a rectangle, an ellipse, a triangle or any other
//! preset), a line or an arrow, and a text box. Each has a graphic style of its own that gives its
//! fill, outline and text. Icons, ink, WordArt and equations have no form in the file; they are named
//! in the losses. A turned shape is placed as the reader reads it: its `draw:transform` turns it about
//! its centre.

use craft_xml::esc_attr;
use gridcraft_model::{Anchor, Color, Shape, ShapeFormat, ShapeKind, ShapeTextAlign, ShapeTextAnchor};

use super::Ctx;
use super::text::paragraphs;

/// The name of the arrow head a line ends with: the marker that `marker_xml` defines.
pub(super) const ARROW: &str = "msArrowEnd_20_5";

/// The element of a shape in its cell, or nothing when the file cannot hold the kind.
pub(super) fn frame(ctx: &mut Ctx, shape: &Shape) -> String {
    if matches!(shape.kind, ShapeKind::Icon | ShapeKind::Ink | ShapeKind::WordArt | ShapeKind::Equation) {
        ctx.losses.features.insert("icons, ink, WordArt and equations");
        return String::new();
    }
    let ends = line_ends(shape);
    let style = graphic_style(ctx, shape, &ends);
    let name = format!("Shape {}", shape.id);
    if is_line(shape) {
        return line(shape, &name, &style);
    }
    let mut text = String::new();
    paragraphs(&mut text, &shape.text, None, &mut ctx.losses.dropped_chars);
    if text.is_empty() {
        text.push_str("<text:p/>");
    }
    let place = placement(&shape.anchor, shape.rotation);
    match shape.kind {
        ShapeKind::TextBox => {
            format!("<draw:frame draw:name=\"{name}\" draw:style-name=\"{style}\"{place}><draw:text-box>{text}</draw:text-box></draw:frame>")
        }
        _ => {
            let preset = preset_of(shape);
            format!(
                "<draw:custom-shape draw:name=\"{name}\" draw:style-name=\"{style}\"{place}><draw:enhanced-geometry svg:viewBox=\"0 0 21600 21600\" draw:type=\"ooxml-{preset}\"/>{text}</draw:custom-shape>"
            )
        }
    }
}

/// Whether a shape is written as a line: a line, or an arrow that is not a block arrow.
fn is_line(shape: &Shape) -> bool {
    match shape.kind {
        ShapeKind::Line => true,
        ShapeKind::Arrow => shape.geometry.as_ref().is_none_or(|g| g.preset == "line" || g.preset == "straightConnector1"),
        _ => false,
    }
}

/// The preset of a custom shape: the geometry's, or the one the kind is drawn with.
fn preset_of(shape: &Shape) -> String {
    if let Some(g) = shape.geometry.as_ref() {
        return g.preset.clone();
    }
    match shape.kind {
        ShapeKind::RoundedRectangle => "roundRect",
        ShapeKind::Ellipse => "ellipse",
        ShapeKind::Triangle => "triangle",
        ShapeKind::Arrow => "rightArrow",
        _ => "rect",
    }
    .to_string()
}

/// The arrow heads of a line, as `(head, tail)`: the geometry's, or the kind's default, where an
/// arrow has its head at the end.
fn line_ends(shape: &Shape) -> (String, String) {
    if let Some(ends) = shape.geometry.as_ref().and_then(|g| g.line_ends.clone()) {
        return ends;
    }
    let tail = if shape.kind == ShapeKind::Arrow { "triangle" } else { "none" };
    ("none".to_string(), tail.to_string())
}

/// The `draw:line` of a line or an arrow, from its start to its end. A line that flips starts at its
/// other corner.
fn line(shape: &Shape, name: &str, style: &str) -> String {
    let (x, y) = (f64::from(shape.anchor.dx), f64::from(shape.anchor.dy));
    let (w, h) = (f64::from(shape.anchor.width), f64::from(shape.anchor.height));
    let (flip_h, flip_v) = shape.geometry.as_ref().map_or((false, false), |g| (g.flip_h, g.flip_v));
    let (x1, x2) = if flip_h { (x + w, x) } else { (x, x + w) };
    let (y1, y2) = if flip_v { (y + h, y) } else { (y, y + h) };
    format!(
        "<draw:line draw:name=\"{name}\" draw:style-name=\"{style}\" svg:x1=\"{}\" svg:y1=\"{}\" svg:x2=\"{}\" svg:y2=\"{}\"/>",
        inches(x1),
        inches(y1),
        inches(x2),
        inches(y2)
    )
}

/// The graphic style of a shape (its fill, outline, arrow heads, text alignment and text properties),
/// and the name of the style.
fn graphic_style(ctx: &mut Ctx, shape: &Shape, ends: &(String, String)) -> String {
    let format: &ShapeFormat = &shape.format;
    let mut props = String::new();
    if format.no_fill {
        props.push_str(" draw:fill=\"none\"");
    } else if let Some(c) = hex(&shape.fill) {
        props.push_str(&format!(" draw:fill=\"solid\" draw:fill-color=\"{c}\""));
    }
    if format.no_line {
        props.push_str(" draw:stroke=\"none\"");
    } else if let Some(c) = hex(&shape.line) {
        props.push_str(&format!(" draw:stroke=\"solid\" svg:stroke-color=\"{c}\""));
    }
    if let Some(pt) = format.line_width_pt {
        props.push_str(&format!(" svg:stroke-width=\"{pt}pt\""));
    }
    if !is_line(shape) {
        // LibreOffice shrinks a shape that carries text to the text's size unless its text box is
        // fixed, so a shape keeps its size the way LibreOffice writes its own (auto-grow off, no shrink).
        props.push_str(" draw:auto-grow-height=\"false\" draw:fit-to-size=\"false\" style:shrink-to-fit=\"false\" fo:min-height=\"0in\" fo:min-width=\"0in\" fo:wrap-option=\"wrap\"");
    }
    if ends.0 == "triangle" {
        ctx.parts.markers = true;
        props.push_str(&format!(" draw:marker-start=\"{ARROW}\""));
    }
    if ends.1 == "triangle" {
        ctx.parts.markers = true;
        props.push_str(&format!(" draw:marker-end=\"{ARROW}\""));
    }
    let align = match format.align {
        Some(ShapeTextAlign::Left) => Some("start"),
        Some(ShapeTextAlign::Center) => Some("center"),
        Some(ShapeTextAlign::Right) => Some("end"),
        None => None,
    };
    if let Some(a) = align {
        props.push_str(&format!(" draw:textarea-horizontal-align=\"{a}\""));
    }
    let anchor = match format.anchor {
        Some(ShapeTextAnchor::Top) => Some("top"),
        Some(ShapeTextAnchor::Middle) => Some("middle"),
        Some(ShapeTextAnchor::Bottom) => Some("bottom"),
        None => None,
    };
    if let Some(a) = anchor {
        props.push_str(&format!(" draw:textarea-vertical-align=\"{a}\""));
    }
    let mut text = String::new();
    if let Some(pt) = format.font_size {
        text.push_str(&format!(" fo:font-size=\"{pt}pt\""));
    }
    if format.bold {
        text.push_str(" fo:font-weight=\"bold\"");
    }
    if format.italic {
        text.push_str(" fo:font-style=\"italic\"");
    }
    if let Some(font) = format.font.as_deref() {
        text.push_str(&format!(" fo:font-family=\"{}\"", esc_attr(&format!("'{font}'"))));
    }
    if let Some(c) = format.text_color.as_ref().and_then(hex) {
        text.push_str(&format!(" fo:color=\"{c}\""));
    }
    let mut body = format!("<style:graphic-properties{props}/>");
    if !text.is_empty() {
        body.push_str(&format!("<style:text-properties{text}/>"));
    }
    ctx.autos.style("graphic", "", "", &body)
}

/// The position and size of a shape in its cell, in inches. A shape that is not turned has `svg:x`
/// and `svg:y`. A turned one has a `draw:transform`: `rotate` is the turn counter-clockwise in
/// radians (the negative of the shape's clockwise turn), and `translate` is chosen so that LibreOffice
/// puts the centre of the frame at the position plus the half size, turned by the shape's clockwise
/// turn. The translate is not turned itself. This is the inverse of the reader's rule.
fn placement(anchor: &Anchor, rotation: f32) -> String {
    let (x, y) = (f64::from(anchor.dx), f64::from(anchor.dy));
    let (w, h) = (f64::from(anchor.width), f64::from(anchor.height));
    let size = format!(" svg:width=\"{}\" svg:height=\"{}\"", inches(w), inches(h));
    if rotation == 0.0 {
        return format!(" svg:x=\"{}\" svg:y=\"{}\"{size}", inches(x), inches(y));
    }
    let turn = f64::from(rotation).to_radians();
    let (cos, sin) = (turn.cos(), turn.sin());
    let (hx, hy) = (w / 2.0, h / 2.0);
    let (rx, ry) = (cos * hx - sin * hy, sin * hx + cos * hy);
    let (tx, ty) = (x + hx - rx, y + hy - ry);
    format!("{size} draw:transform=\"rotate ({}) translate ({} {})\"", -turn, inches(tx), inches(ty))
}

/// A length in pixels as inches, with four decimals.
fn inches(px: f64) -> String {
    format!("{:.4}in", px / 96.0)
}

/// A colour as `#rrggbb`, or `None` for the automatic colour.
fn hex(c: &Color) -> Option<String> {
    match c {
        Color::Rgb(v) => Some(format!("#{:06x}", v & 0xFF_FFFF)),
        _ => None,
    }
}
