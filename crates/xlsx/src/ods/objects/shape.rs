//! The drawn shapes of a sheet: a custom shape (`draw:custom-shape`, whose preset is in its
//! `draw:enhanced-geometry`), a rectangle, an ellipse, a line or connector, and a text box (a frame
//! holding a `draw:text-box`). The fill, outline and text come from the graphic and paragraph styles
//! the element names. A rotated shape has a `draw:transform`: `rotate` turns the shape about the
//! origin of its frame, and `translate` moves that origin first, so the top-left corner is worked
//! out from the centre the shape turns about.

use craft_odf::style::Properties;
use craft_odf::units;
use craft_xml::El;
use gridcraft_model::{Color, ShapeFormat, ShapeGeometry, ShapeKind, ShapeTextAlign, ShapeTextAnchor};

use super::super::MAX_CELL_TEXT;
use super::super::styles::CellStyles;
use super::super::xml::displayed_text;
use super::px;

const GRAPHIC: &str = "graphic";
const PARAGRAPH: &str = "paragraph";
const GRAPHIC_PROPS: &str = "style:graphic-properties";
const TEXT_PROPS: &str = "style:text-properties";
const PARA_PROPS: &str = "style:paragraph-properties";

/// A shape as the sheet holds it, before its position is set in the workbook.
pub(in crate::ods) struct Draft {
    pub(in crate::ods) kind: ShapeKind,
    pub(in crate::ods) fill: Color,
    pub(in crate::ods) line: Color,
    pub(in crate::ods) text: String,
    pub(in crate::ods) format: ShapeFormat,
    pub(in crate::ods) rotation: f32,
    pub(in crate::ods) geometry: Option<ShapeGeometry>,
}

/// A shape's place (its top-left corner and size in pixels, from its cell or the sheet like every
/// object) and what it is.
pub(super) struct Placed {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) draft: Draft,
}

/// The shape of an element, when it is one the reader knows; `None` for anything else.
pub(super) fn read(el: &El, styles: &CellStyles) -> Option<Placed> {
    match el.name.as_str() {
        "draw:line" | "draw:connector" => line(el, styles),
        "draw:rect" => closed(el, styles, el, ShapeKind::Rectangle, None),
        "draw:ellipse" => closed(el, styles, el, ShapeKind::Ellipse, None),
        "draw:custom-shape" => {
            let name = preset_name(el.child("draw:enhanced-geometry")?.attr("draw:type")?)?;
            let (kind, geometry) = preset(name);
            closed(el, styles, el, kind, geometry)
        }
        "draw:frame" => closed(el, styles, el.child("draw:text-box")?, ShapeKind::TextBox, None),
        _ => None,
    }
}

/// The preset a drawing type names: an OpenXML preset (`ooxml-rect`) or one of the few native
/// types with a preset of the same shape.
fn preset_name(draw_type: &str) -> Option<&str> {
    if let Some(name) = draw_type.strip_prefix("ooxml-") {
        return (!name.is_empty()).then_some(name);
    }
    Some(match draw_type {
        "rectangle" => "rect",
        "round-rectangle" => "roundRect",
        "ellipse" => "ellipse",
        "isosceles-triangle" => "triangle",
        "right-arrow" => "rightArrow",
        _ => return None,
    })
}

/// The kind a preset is read as: the four presets the kinds describe, a block arrow as an arrow, and
/// any other preset as a rectangle that keeps its name.
fn preset(name: &str) -> (ShapeKind, Option<ShapeGeometry>) {
    let kind = match name {
        "rect" => return (ShapeKind::Rectangle, None),
        "roundRect" => return (ShapeKind::RoundedRectangle, None),
        "ellipse" => return (ShapeKind::Ellipse, None),
        "triangle" => return (ShapeKind::Triangle, None),
        "rightArrow" => ShapeKind::Arrow,
        _ => ShapeKind::Rectangle,
    };
    (kind, Some(ShapeGeometry { preset: name.to_string(), ..Default::default() }))
}

/// A closed shape whose text is in `text_src`: its size must be positive, or it is not a shape.
fn closed(el: &El, styles: &CellStyles, text_src: &El, kind: ShapeKind, geometry: Option<ShapeGeometry>) -> Option<Placed> {
    let width = px(el, "svg:width")?;
    let height = px(el, "svg:height")?;
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let (x, y, rotation) = place(el, width, height)?;
    let text = text_of(text_src);
    let draft = draft(el, styles, kind, geometry, rotation, text);
    Some(Placed { x, y, width, height, draft })
}

/// A line or a connector: from `svg:x1`, `svg:y1` to `svg:x2`, `svg:y2`, with its heads from the
/// markers the graphic style names. An arrow has its head at the end only, which is the kind's
/// default; a line that flips, or has other heads, keeps them in its geometry.
fn line(el: &El, styles: &CellStyles) -> Option<Placed> {
    let (x1, y1) = (px(el, "svg:x1")?, px(el, "svg:y1")?);
    let (x2, y2) = (px(el, "svg:x2")?, px(el, "svg:y2")?);
    let g = styles.drawing(GRAPHIC, el.attr("draw:style-name"));
    let head = if g.get(GRAPHIC_PROPS, "draw:marker-start").is_some() { "triangle" } else { "none" };
    let tail = if g.get(GRAPHIC_PROPS, "draw:marker-end").is_some() { "triangle" } else { "none" };
    let arrow = head == "none" && tail == "triangle";
    let kind = if arrow { ShapeKind::Arrow } else { ShapeKind::Line };
    let flip_h = x2 < x1;
    let flip_v = y2 < y1;
    let line_ends = (!arrow && (head, tail) != ("none", "none")).then(|| (head.to_string(), tail.to_string()));
    let geometry = (flip_h || flip_v || line_ends.is_some()).then(|| ShapeGeometry {
        preset: "line".into(),
        flip_h,
        flip_v,
        line_ends,
        ..ShapeGeometry::default()
    });
    let mut format = ShapeFormat::default();
    outline(&g, &mut format);
    text_format(&g, &styles.drawing(PARAGRAPH, el.attr("draw:text-style-name")), &mut format);
    let line = g.get(GRAPHIC_PROPS, "svg:stroke-color").and_then(units::rgb).map_or(Color::Auto, color);
    let draft = Draft { kind, fill: Color::Auto, line, text: String::new(), format, rotation: 0.0, geometry };
    Some(Placed { x: x1.min(x2), y: y1.min(y2), width: (x2 - x1).abs(), height: (y2 - y1).abs(), draft })
}

/// The draft of a closed shape from its graphic and paragraph styles.
fn draft(el: &El, styles: &CellStyles, kind: ShapeKind, geometry: Option<ShapeGeometry>, rotation: f32, text: String) -> Draft {
    let g = styles.drawing(GRAPHIC, el.attr("draw:style-name"));
    let para = styles.drawing(PARAGRAPH, el.attr("draw:text-style-name"));
    let mut format = ShapeFormat::default();
    let mut fill = Color::Auto;
    if g.get(GRAPHIC_PROPS, "draw:fill") == Some("none") {
        format.no_fill = true;
    } else if let Some(c) = g.get(GRAPHIC_PROPS, "draw:fill-color").and_then(units::rgb) {
        fill = color(c);
    }
    outline(&g, &mut format);
    let line = g.get(GRAPHIC_PROPS, "svg:stroke-color").and_then(units::rgb).map_or(Color::Auto, color);
    text_format(&g, &para, &mut format);
    Draft { kind, fill, line, text, format, rotation, geometry }
}

/// The text formatting of a shape: its size, weight, slant, typeface, colour, and the alignment of
/// its text. A paragraph style's text properties win over the graphic style's.
fn text_format(g: &Properties, para: &Properties, format: &mut ShapeFormat) {
    let text_prop = |key: &str| para.get(TEXT_PROPS, key).or_else(|| g.get(TEXT_PROPS, key));
    format.font_size = text_prop("fo:font-size").and_then(units::length_pt).map(|pt| pt as f32);
    format.bold = text_prop("fo:font-weight").is_some_and(|w| w == "bold" || w.parse::<u32>().is_ok_and(|n| n >= 600));
    format.italic = text_prop("fo:font-style").is_some_and(|s| matches!(s, "italic" | "oblique"));
    format.font = text_prop("style:font-name").or_else(|| text_prop("fo:font-family")).map(|f| f.trim_matches(['\'', '"']).to_string());
    format.text_color = text_prop("fo:color").and_then(units::rgb).map(color);
    format.align = match g.get(GRAPHIC_PROPS, "draw:textarea-horizontal-align").or_else(|| para.get(PARA_PROPS, "fo:text-align")) {
        Some("center" | "justify") => Some(ShapeTextAlign::Center),
        Some("end" | "right") => Some(ShapeTextAlign::Right),
        Some("start" | "left") => Some(ShapeTextAlign::Left),
        _ => None,
    };
    format.anchor = match g.get(GRAPHIC_PROPS, "draw:textarea-vertical-align") {
        Some("top") => Some(ShapeTextAnchor::Top),
        Some("middle") => Some(ShapeTextAnchor::Middle),
        Some("bottom") => Some(ShapeTextAnchor::Bottom),
        _ => None,
    };
}

/// The outline of a shape: no outline, and its width in points.
fn outline(g: &Properties, format: &mut ShapeFormat) {
    if g.get(GRAPHIC_PROPS, "draw:stroke") == Some("none") {
        format.no_line = true;
    }
    format.line_width_pt = g.get(GRAPHIC_PROPS, "svg:stroke-width").and_then(units::length_pt);
}

/// The top-left corner of a shape of `width` by `height` pixels, and its rotation in degrees
/// clockwise. Without a `draw:transform` the corner is `svg:x` and `svg:y`. With one, `rotate` is in
/// radians counter-clockwise on the screen, and `translate` moves the origin of the frame before that
/// turn: the centre of the shape is the turned point `(w/2 + tx, h/2 + ty)`.
fn place(el: &El, width: f64, height: f64) -> Option<(f64, f64, f32)> {
    let Some(transform) = el.attr("draw:transform") else {
        return Some((px(el, "svg:x").unwrap_or(0.0), px(el, "svg:y").unwrap_or(0.0), 0.0));
    };
    let (angle, tx, ty) = transform_parts(transform)?;
    // LibreOffice puts the centre of the turned frame at the translate plus the half size turned by
    // the opposite of the rotate angle; the translate itself is not turned.
    let (cos, sin) = ((-angle).cos(), (-angle).sin());
    let (hx, hy) = (width / 2.0, height / 2.0);
    let (rx, ry) = (cos * hx - sin * hy, sin * hx + cos * hy);
    let rotation = (-angle.to_degrees()).rem_euclid(360.0) as f32;
    Some((tx + rx - hx, ty + ry - hy, rotation))
}

/// The rotation in radians and the translate in pixels of a `draw:transform`. A missing part is zero.
fn transform_parts(text: &str) -> Option<(f64, f64, f64)> {
    let angle = match argument(text, "rotate") {
        Some(a) => a.trim().parse::<f64>().ok()?,
        None => 0.0,
    };
    let (tx, ty) = match argument(text, "translate") {
        Some(t) => {
            let mut parts = t.split_whitespace();
            let x = parts.next().and_then(units::length_pt)? * 96.0 / 72.0;
            let y = parts.next().and_then(units::length_pt)? * 96.0 / 72.0;
            (x, y)
        }
        None => (0.0, 0.0),
    };
    (angle.is_finite() && tx.is_finite() && ty.is_finite()).then_some((angle, tx, ty))
}

/// The text between the parentheses after `name` in a transform.
fn argument<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let start = text.find(name)? + name.len();
    let rest = text.get(start..)?.trim_start().strip_prefix('(')?;
    rest.get(..rest.find(')')?)
}

/// The text of a shape: its paragraphs, one per line.
fn text_of(src: &El) -> String {
    let lines: Vec<String> = src
        .elements()
        .filter(|c| matches!(c.name.as_str(), "text:p" | "text:h"))
        .map(|p| displayed_text(p, MAX_CELL_TEXT).map(|(t, _)| t).unwrap_or_default())
        .collect();
    lines.join("\n")
}

/// A colour from its `0xRRGGBB` value.
fn color(hex: u32) -> Color {
    Color::rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}
