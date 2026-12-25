//! The outline of a shape that keeps the geometry its file gave it: a preset no kind describes (a
//! star, a connector), a preset with values or flips of its own, or a freeform. The sheet's window
//! and its print draw the same. A shape that keeps none is drawn by its kind.

use craft_drawingml::custgeom;
use craft_drawingml::preset::{self, FillMode};
use gridcraft_model::{PathFill, Shape, ShapeGeometry, ShapeKind, ShapePath};
pub use gridcraft_pdf::Step;
use kurbo::{Affine, BezPath, ParamCurve, ParamCurveArclen, PathEl, PathSeg, Point, Rect, Shape as _, Vec2};

/// What a part of an outline is filled with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    None,
    /// The shape's fill.
    Fill,
    /// The shape's fill mixed with this much white, or black.
    Lighter(f32),
    Darker(f32),
    /// The colour of the outline: an arrow's head.
    Line,
}

impl Paint {
    /// The colour of a part, for the shape's fill and the colour of its outline.
    pub fn color(self, fill: Option<[u8; 3]>, line: Option<[u8; 3]>) -> Option<[u8; 3]> {
        let mixed = |to: f32, share: f32| fill.map(|c| c.map(|v| (f32::from(v) + (to - f32::from(v)) * share).round().clamp(0.0, 255.0) as u8));
        match self {
            Paint::None => None,
            Paint::Fill => fill,
            Paint::Lighter(share) => mixed(255.0, share),
            Paint::Darker(share) => mixed(0.0, share),
            Paint::Line => line,
        }
    }
}

/// A part of an outline, drawn over the ones before it.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub steps: Vec<Step>,
    pub paint: Paint,
    /// Whether the outline is drawn with the shape's line.
    pub stroke: bool,
    /// Whether what two of its rings cover is left empty (the hole of a donut).
    pub even_odd: bool,
}

/// The outline of a shape in a box whose corner is at (0, 0).
#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    pub parts: Vec<Part>,
    /// Where the text goes: left, top, width and height.
    pub text: [f32; 4],
    /// The shape is mirrored top to bottom, which turns its text upside down where it is.
    pub text_turned: bool,
}

impl Outline {
    /// Whether it is a line (a connector, an arc): nothing of it has a fill. Such a one is black when it
    /// has no colour of its own.
    pub fn is_line(&self) -> bool {
        self.parts.iter().all(|part| matches!(part.paint, Paint::None | Paint::Line))
    }
}

/// Most steps an outline is drawn with.
const MAX_STEPS: usize = 100_000;

/// The room between a shape's text and the sides of the area it goes in, and above and below it, in points: a file that says nothing means these.
pub const TEXT_MARGINS: (f32, f32) = (7.2, 3.6);

/// Where the text of a shape without an [`outline`] goes in its box of `width` by `height`: left, top, width and height. An ellipse and a triangle keep
/// it off their sides.
pub fn text_area(shape: &Shape, width: f32, height: f32) -> [f32; 4] {
    let whole = [0.0, 0.0, width, height];
    if !(width.is_finite() && height.is_finite()) {
        return whole;
    }
    let preset = shape.kind.preset();
    let built = preset::build(preset, f64::from(width.max(0.0)), f64::from(height.max(0.0)), preset::adjust_defaults(preset));
    built.map_or(whole, |built| [built.text_rect.x0, built.text_rect.y0, built.text_rect.width(), built.text_rect.height()].map(|v| v as f32))
}

/// The outline of `shape` in a box of `width` by `height`, or `None` when it is drawn by its kind: a
/// rounded rectangle always has one, the preset's, for its corners. `line` is how wide its line is and
/// `point` how long a point is, in the units of the box: they size the arrow heads.
pub fn outline(shape: &Shape, width: f32, height: f32, line: f32, point: f32) -> Option<Outline> {
    let rounded;
    let geometry = match shape.own_geometry() {
        Some(geometry) => geometry,
        None if shape.kind == ShapeKind::RoundedRectangle => {
            rounded = ShapeGeometry { preset: shape.kind.preset().into(), ..ShapeGeometry::default() };
            &rounded
        }
        None => return None,
    };
    if ![width, height, line, point].iter().all(|v| v.is_finite()) {
        return None;
    }
    let (w, h) = (f64::from(width.max(0.0)), f64::from(height.max(0.0)));
    let mut text = Rect::new(0.0, 0.0, w, h);
    // The outlines, from back to front, with how each is painted.
    let mut paths: Vec<(BezPath, Paint, bool, bool)> = Vec::new();
    if geometry.paths.is_empty() {
        let built = preset::build(&geometry.preset, w, h, &adjust_values(geometry))?;
        text = built.text_rect;
        paths.extend(built.paths.into_iter().map(|p| (p.path, paint_of(p.fill), p.stroke, p.even_odd)));
    } else {
        paths.extend(geometry.paths.iter().map(|p| (freeform(p, w, h), paint_of(mode_of(p.fill)), p.stroke, false)));
    }
    let ends = geometry.line_ends.as_ref().map_or_else(|| shape.kind.line_ends(&geometry.preset), |(head, tail)| (head.as_str(), tail.as_str()));
    let heads = arrow_heads(&mut paths, ends, f64::from(line), f64::from(point));
    paths.extend(heads);
    // Mirrored in its box.
    let flip = |on: bool, side: f64| if on { (-1.0, side) } else { (1.0, 0.0) };
    let ((sx, dx), (sy, dy)) = (flip(geometry.flip_h, w), flip(geometry.flip_v, h));
    let mirror = Affine::new([sx, 0.0, 0.0, sy, dx, dy]);
    text = mirror.transform_rect_bbox(text);
    let mut left = MAX_STEPS;
    let parts = paths
        .into_iter()
        .map(|(path, paint, stroke, even_odd)| {
            let steps = steps_of(&(mirror * path), left);
            left -= steps.len();
            Part { steps, paint, stroke, even_odd }
        })
        .filter(|part| !part.steps.is_empty())
        .collect();
    let text = [text.x0, text.y0, text.width(), text.height()].map(|v| v as f32);
    Some(Outline { parts, text, text_turned: geometry.flip_v })
}

/// The values of a preset's handles in their places: `adj` is the first, `adj3` the third. The other
/// names presets have (`hf`, `vf`) are not handles.
fn adjust_values(geometry: &ShapeGeometry) -> Vec<f64> {
    let mut out = preset::adjust_defaults(&geometry.preset).to_vec();
    for (name, formula) in &geometry.adjust {
        let Some(rest) = name.strip_prefix("adj") else { continue };
        let place = if rest.is_empty() { Some(0) } else { rest.parse::<usize>().ok().and_then(|n| n.checked_sub(1)) };
        let value = formula.trim().strip_prefix("val ").and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite());
        if let (Some(place @ 0..16), Some(value)) = (place, value) {
            if out.len() <= place {
                out.resize(place + 1, 0.0);
            }
            if let Some(slot) = out.get_mut(place) {
                *slot = value;
            }
        }
    }
    out
}

fn paint_of(fill: FillMode) -> Paint {
    match fill {
        FillMode::Norm => Paint::Fill,
        FillMode::None => Paint::None,
        FillMode::Lighten => Paint::Lighter(0.4),
        FillMode::LightenLess => Paint::Lighter(0.2),
        FillMode::Darken => Paint::Darker(0.4),
        FillMode::DarkenLess => Paint::Darker(0.2),
    }
}

fn mode_of(fill: PathFill) -> FillMode {
    match fill {
        PathFill::Normal => FillMode::Norm,
        PathFill::None => FillMode::None,
        PathFill::Lighten => FillMode::Lighten,
        PathFill::LightenLess => FillMode::LightenLess,
        PathFill::Darken => FillMode::Darken,
        PathFill::DarkenLess => FillMode::DarkenLess,
    }
}

/// A freeform's path in a box of `w` by `h`.
fn freeform(path: &ShapePath, w: f64, h: f64) -> BezPath {
    let mut out = BezPath::new();
    let mut open = false;
    for (step, v) in custgeom::parse_path(&path.outline) {
        let at = |i: usize| -> Option<Point> { Some(Point::new(v.get(2 * i)? / ShapePath::BOX * w, v.get(2 * i + 1)? / ShapePath::BOX * h)) };
        let points = (at(0), at(1), at(2));
        match (step, points) {
            ('M', (Some(a), ..)) => {
                out.move_to(a);
                open = true;
            }
            // A path has to begin somewhere.
            _ if !open => {}
            ('L', (Some(a), ..)) => out.line_to(a),
            ('Q', (Some(a), Some(b), _)) => out.quad_to(a, b),
            ('C', (Some(a), Some(b), Some(c))) => out.curve_to(a, b, c),
            ('Z', _) => out.close_path(),
            _ => {}
        }
    }
    out
}

/// The steps of a path, its quadratic curves as cubic ones; at most `most`.
fn steps_of(path: &BezPath, most: usize) -> Vec<Step> {
    let flat = |p: Point| [p.x as f32, p.y as f32];
    let mut last = Point::ZERO;
    let mut out = Vec::with_capacity(path.elements().len().min(most));
    for el in path.elements().iter().take(most) {
        out.push(match *el {
            PathEl::MoveTo(p) => {
                last = p;
                Step::Move(flat(p))
            }
            PathEl::LineTo(p) => {
                last = p;
                Step::Line(flat(p))
            }
            PathEl::QuadTo(a, p) => {
                let (c1, c2) = (last + (a - last) * (2.0 / 3.0), p + (a - p) * (2.0 / 3.0));
                last = p;
                Step::Curve(flat(c1), flat(c2), flat(p))
            }
            PathEl::CurveTo(a, b, p) => {
                last = p;
                Step::Curve(flat(a), flat(b), flat(p))
            }
            PathEl::ClosePath => Step::Close,
        });
    }
    out
}

/// The arrow heads of an open line, as parts drawn over it; the line is cut short under them, so that
/// a wide one does not show beside the tip. The heads are as long and as wide as three lines, and
/// never smaller than for one of two points.
fn arrow_heads(paths: &mut [(BezPath, Paint, bool, bool)], (head, tail): (&str, &str), line: f64, point: f64) -> Vec<(BezPath, Paint, bool, bool)> {
    let mut out = Vec::new();
    if head == "none" && tail == "none" {
        return out;
    }
    let Some((path, ..)) = paths.iter_mut().find(|(_, _, stroke, _)| *stroke) else { return out };
    let begins = path.elements().iter().filter(|el| matches!(el, PathEl::MoveTo(_))).count();
    if begins != 1 || path.elements().contains(&PathEl::ClosePath) {
        return out;
    }
    let mut segments: Vec<PathSeg> = path.segments().filter(|s| s.arclen(0.01) > 1e-6).take(MAX_STEPS).collect();
    let (Some(first), Some(last)) = (segments.first().copied(), segments.last().copied()) else { return out };
    let size = line.max(2.0 * point) * 3.0;
    // Where the line goes at an end: from a point a little way in, to the end.
    let near = |s: PathSeg, end: f64| s.eval(if end > 0.5 { 0.99 } else { 0.01 });
    let ends = [(head, first.start(), first.start() - near(first, 0.0)), (tail, last.end(), last.end() - near(last, 1.0))];
    let mut cut = [0.0, 0.0];
    for ((kind, tip, toward), cut) in ends.into_iter().zip(&mut cut) {
        if kind == "none" || toward.hypot() < 1e-9 {
            continue;
        }
        let dir = toward.normalize();
        let (side, base) = (Vec2::new(-dir.y, dir.x) * size / 2.0, tip - dir * size);
        let ring = |points: &[Point]| {
            let mut p = BezPath::new();
            for (i, at) in points.iter().enumerate() {
                if i == 0 { p.move_to(*at) } else { p.line_to(*at) }
            }
            p
        };
        // Two strokes that meet at the end of the line.
        if kind == "arrow" {
            out.push((ring(&[base + side, tip, base - side]), Paint::None, true, false));
            continue;
        }
        let mut shape = match kind {
            "oval" => kurbo::Circle::new(tip, size / 2.0).to_path(0.05),
            "diamond" => ring(&[tip + dir * size / 2.0, tip + side, tip - dir * size / 2.0, tip - side]),
            "stealth" => {
                *cut = size * 0.6;
                ring(&[tip, base + side, tip - dir * size * 0.6, base - side])
            }
            _ => {
                *cut = size;
                ring(&[tip, base + side, base - side])
            }
        };
        shape.close_path();
        out.push((shape, Paint::Line, false, false));
    }
    cut_segments(&mut segments, cut[1], false);
    cut_segments(&mut segments, cut[0], true);
    *path = BezPath::from_path_segments(segments.into_iter());
    out
}

/// Leaves `by` of the length of a line off its end, or off its beginning.
fn cut_segments(segments: &mut Vec<PathSeg>, by: f64, beginning: bool) {
    let mut left = by;
    while left > 0.0 {
        let at = if beginning { 0 } else { segments.len().saturating_sub(1) };
        let Some(segment) = segments.get(at).copied() else { return };
        let length = segment.arclen(0.01);
        if length > left {
            let keeps = if beginning { segment.inv_arclen(left, 0.01)..1.0 } else { 0.0..segment.inv_arclen(length - left, 0.01) };
            if let Some(slot) = segments.get_mut(at) {
                *slot = segment.subsegment(keeps);
            }
            return;
        }
        left -= length;
        segments.remove(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gridcraft_model::{Anchor, Color, ShapeFormat, ShapeKind};

    fn shape(kind: ShapeKind, geometry: ShapeGeometry) -> Shape {
        Shape {
            id: 1,
            kind,
            anchor: Anchor::default(),
            fill: Color::Auto,
            line: Color::Auto,
            text: String::new(),
            format: ShapeFormat::default(),
            rotation: 0.0,
            geometry: Some(geometry),
            math: Default::default(),
        }
    }

    fn preset(name: &str) -> ShapeGeometry {
        ShapeGeometry { preset: name.into(), ..ShapeGeometry::default() }
    }

    /// The corners of a part, without its curves.
    fn corners(part: &Part) -> Vec<[f32; 2]> {
        part.steps
            .iter()
            .filter_map(|s| match s {
                Step::Move(p) | Step::Line(p) | Step::Curve(_, _, p) => Some(p.map(|v| (v * 10.0).round() / 10.0)),
                Step::Close => None,
            })
            .collect()
    }

    #[test]
    fn a_star_has_its_points_and_a_plain_shape_none_of_this() {
        let star = outline(&shape(ShapeKind::Rectangle, preset("star5")), 100.0, 100.0, 1.0, 1.0).unwrap();
        assert_eq!(star.parts.len(), 1);
        assert_eq!(corners(&star.parts[0]).len(), 10, "five points and the corners between them");
        assert_eq!((star.parts[0].paint, star.parts[0].stroke, star.is_line()), (Paint::Fill, true, false));
        // The kind was changed: the file's star is left behind.
        assert!(outline(&shape(ShapeKind::Ellipse, preset("star5")), 100.0, 100.0, 1.0, 1.0).is_none());
        let mut plain = shape(ShapeKind::Rectangle, preset("rect"));
        plain.geometry = None;
        assert!(outline(&plain, 100.0, 100.0, 1.0, 1.0).is_none());
        // Sizes no file should have.
        let odd = shape(ShapeKind::Rectangle, preset("star5"));
        assert!(outline(&odd, f32::NAN, 10.0, 1.0, 1.0).is_none());
        assert!(outline(&odd, -5.0, 1.0e30, 1.0, 1.0).is_some());
        assert!(outline(&shape(ShapeKind::Rectangle, preset("noSuchShape")), 10.0, 10.0, 1.0, 1.0).is_none());
    }

    #[test]
    fn handles_and_flips_change_the_outline() {
        let with = |adjust: &[(&str, &str)], flip_h: bool| {
            let adjust = adjust.iter().map(|(n, f)| (n.to_string(), f.to_string())).collect();
            corners(
                &outline(&shape(ShapeKind::Rectangle, ShapeGeometry { adjust, flip_h, ..preset("chevron") }), 200.0, 100.0, 1.0, 1.0).unwrap().parts
                    [0],
            )
        };
        // The notch of a chevron: half its height by default.
        assert!(with(&[], false).contains(&[50.0, 50.0]));
        assert!(with(&[("adj", "val 20000")], false).contains(&[20.0, 50.0]));
        assert!(with(&[("adj", "val 20000")], true).contains(&[180.0, 50.0]), "mirrored left to right");
        // Values that are no numbers, and names that are no handles, change nothing.
        assert_eq!(with(&[("adj", "val x"), ("adj0", "val 1"), ("adj999999999999", "val 1"), ("hf", "val 1")], false), with(&[], false));
    }

    #[test]
    fn a_freeform_fills_its_box() {
        let path = |outline: &str| ShapePath { outline: outline.into(), fill: PathFill::Darken, stroke: false };
        let geometry =
            ShapeGeometry { paths: vec![path("M 0 0 L 100000 50000 Q 100000 100000 0 100000 Z"), path("L 1 1")], ..ShapeGeometry::default() };
        let drawn = outline(&shape(ShapeKind::Rectangle, geometry), 200.0, 100.0, 1.0, 1.0).unwrap();
        assert_eq!(drawn.parts.len(), 1, "a path that begins nowhere is left out");
        assert_eq!(corners(&drawn.parts[0]), [[0.0, 0.0], [200.0, 50.0], [0.0, 100.0]]);
        assert_eq!((drawn.parts[0].paint, drawn.parts[0].stroke), (Paint::Darker(0.4), false));
        assert_eq!(drawn.parts[0].paint.color(Some([100, 200, 0]), None), Some([60, 120, 0]));
        assert_eq!(drawn.text, [0.0, 0.0, 200.0, 100.0]);
    }

    #[test]
    fn a_connector_has_its_heads_and_is_cut_under_them() {
        let ends = Some(("oval".to_string(), "triangle".to_string()));
        let line = ShapeGeometry { line_ends: ends, flip_v: true, ..preset("straightConnector1") };
        let drawn = outline(&shape(ShapeKind::Line, line), 100.0, 0.0, 4.0, 1.0).unwrap();
        let [body, oval, triangle] = drawn.parts.as_slice() else { panic!("{:?}", drawn.parts) };
        assert_eq!(corners(body), [[0.0, 0.0], [88.0, 0.0]], "as far as the base of the triangle");
        assert_eq!((oval.paint, triangle.paint, body.paint, drawn.is_line()), (Paint::Line, Paint::Line, Paint::None, true));
        let mut tip = corners(triangle);
        tip.sort_by(|a, b| b[0].total_cmp(&a[0]));
        assert_eq!((tip[0], tip[1][0], tip[2][0]), ([100.0, 0.0], 88.0, 88.0));
        // An arrow of GridCraft's own has its triangle without being told so.
        let own = ShapeGeometry { flip_h: true, ..preset("line") };
        assert_eq!(outline(&shape(ShapeKind::Arrow, own), 100.0, 50.0, 1.0, 1.0).unwrap().parts.len(), 2);
        // A line shorter than its heads, and one without a length.
        let short = ShapeGeometry { line_ends: Some(("triangle".into(), "stealth".into())), ..preset("line") };
        assert!(outline(&shape(ShapeKind::Line, short.clone()), 3.0, 0.0, 9.0, 1.0).unwrap().parts.len() >= 2);
        assert!(outline(&shape(ShapeKind::Line, short), 0.0, 0.0, 9.0, 1.0).is_some());
    }

    /// Every preset of the catalogue is drawn, whatever its handles say.
    #[test]
    fn every_preset_is_drawn() {
        for preset_info in preset::CATALOG {
            for value in ["val 50000", "val -2000000000", "val 2147483647"] {
                let adjust = (1..=8).map(|i| (format!("adj{i}"), value.to_string())).collect();
                let geometry = ShapeGeometry {
                    adjust,
                    flip_h: true,
                    flip_v: true,
                    line_ends: Some(("arrow".into(), "diamond".into())),
                    ..preset(preset_info.name)
                };
                let kind = ShapeKind::of_preset(preset_info.name).unwrap_or_default();
                let drawn = outline(&shape(kind, geometry), 120.0, 80.0, 2.0, 1.0).unwrap_or_else(|| panic!("{}", preset_info.name));
                assert!(!drawn.parts.is_empty(), "{}", preset_info.name);
            }
        }
    }
}
