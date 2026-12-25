//! Cell styles (font, fill, borders, alignment, number format, protection), interned per
//! workbook.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct StyleId(pub u32);

impl StyleId {
    pub const DEFAULT: StyleId = StyleId(0);
}

/// A colour: explicit RGB, a theme slot with tint, or automatic (black text / no fill).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Color {
    #[default]
    Auto,
    /// 0xRRGGBB
    Rgb(u32),
    /// Theme index (0 = Background 1 / lt1, 1 = Text 1 / dk1, 2 = lt2, 3 = dk2, 4–9 = Accent 1–6,
    /// 10 hyperlink, 11 followed) and tint in thousandths (-1000..=1000).
    Theme(u8, i16),
}

impl Color {
    pub fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color::Rgb(((r as u32) << 16) | ((g as u32) << 8) | b as u32)
    }
    pub fn from_hex(s: &str) -> Option<Color> {
        let h = s.trim().trim_start_matches('#');
        let h = if h.len() == 8 { h.get(2..)? } else { h };
        if h.len() != 6 {
            return None;
        }
        u32::from_str_radix(h, 16).ok().map(Color::Rgb)
    }
    /// Resolved RGB, `None` for automatic.
    pub fn resolve(&self, theme: &Theme) -> Option<[u8; 3]> {
        match *self {
            Color::Auto => None,
            Color::Rgb(v) => Some([(v >> 16) as u8, (v >> 8) as u8, v as u8]),
            Color::Theme(i, tint) => {
                let base = theme.colors.get(i as usize).copied().unwrap_or(0);
                Some(apply_tint([(base >> 16) as u8, (base >> 8) as u8, base as u8], tint as f64 / 1000.0))
            }
        }
    }
    pub fn hex(&self, theme: &Theme) -> Option<String> {
        self.resolve(theme).map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}"))
    }
}

/// Tint as in ECMA-376: lighten towards white (positive) or darken (negative) in HSL luminance.
pub fn apply_tint(rgb: [u8; 3], tint: f64) -> [u8; 3] {
    if tint == 0.0 {
        return rgb;
    }
    let (h, s, l) = rgb_to_hsl(rgb);
    let l = if tint < 0.0 { l * (1.0 + tint) } else { l * (1.0 - tint) + tint };
    hsl_to_rgb(h, s, l.clamp(0.0, 1.0))
}

fn rgb_to_hsl([r, g, b]: [u8; 3]) -> (f64, f64, f64) {
    let (r, g, b) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if max == min {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> [u8; 3] {
    if s == 0.0 {
        let v = (l * 255.0).round() as u8;
        return [v, v, v];
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hue = |mut t: f64| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    [(hue(h + 1.0 / 3.0) * 255.0).round() as u8, (hue(h) * 255.0).round() as u8, (hue(h - 1.0 / 3.0) * 255.0).round() as u8]
}

/// Workbook theme: 12 colours and the heading/body fonts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    /// lt1, dk1, lt2, dk2, accent1..6, hlink, folHlink (0xRRGGBB).
    pub colors: [u32; 12],
    pub major_font: String,
    pub minor_font: String,
    /// The heading font's East Asian typeface (`<a:ea>`); empty when the file did not set one.
    #[serde(default)]
    pub major_font_ea: String,
    /// The body font's East Asian typeface (`<a:ea>`); empty when the file did not set one.
    #[serde(default)]
    pub minor_font_ea: String,
    /// The heading font's complex-script typeface (`<a:cs>`); empty when the file did not set one.
    #[serde(default)]
    pub major_font_cs: String,
    /// The body font's complex-script typeface (`<a:cs>`); empty when the file did not set one.
    #[serde(default)]
    pub minor_font_cs: String,
    /// The heading font's per-script typefaces (`<a:font script="Arab" typeface="…"/>`), as
    /// (script, typeface) in file order.
    #[serde(default)]
    pub major_font_scripts: Vec<(String, String)>,
    /// The body font's per-script typefaces, as (script, typeface) in file order.
    #[serde(default)]
    pub minor_font_scripts: Vec<(String, String)>,
    /// The file's own format scheme (`<a:fmtScheme>` as XML, with the `a:` prefix and the namespace
    /// declarations its prefixes need): the fill, line and effect styles that shapes refer to by
    /// index (`fillRef`, `lnRef`, `effectRef`). A save writes it back, so untouched shapes keep their
    /// styles; empty when the file had none. A picture fill is saved as a colour fill in its place,
    /// because the picture is not kept.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub format_scheme: String,
}

impl Theme {
    /// The tints of the colours beyond the six accents: lighter, darker, lighter still…
    const SERIES_TINTS: [f64; 6] = [0.0, 0.4, -0.25, 0.6, -0.5, 0.2];
    /// [`Self::series_color`] repeats after this many colours: six accents × the tints.
    pub const SERIES_COLORS: usize = 6 * Self::SERIES_TINTS.len();

    /// The colour of the `i`-th series of a chart, or of the `i`-th slice of a pie, that states none: the accents 1 to 6,
    /// then tinted variations of them.
    pub fn series_color(&self, i: usize) -> [u8; 3] {
        let base = self.colors.get(4 + i % 6).copied().unwrap_or(0x156082);
        let tint = Self::SERIES_TINTS.get((i / 6) % Self::SERIES_TINTS.len()).copied().unwrap_or(0.0);
        apply_tint([(base >> 16) as u8, (base >> 8) as u8, base as u8], tint)
    }
}

impl Default for Theme {
    /// GridCraft's own default theme ("Craft"): original palette. The East Asian and
    /// complex-script typefaces stay empty: the file did not set one.
    fn default() -> Self {
        Theme {
            name: "Craft".into(),
            colors: [0xFFFFFF, 0x000000, 0xE8E8E8, 0x0E2841, 0x156082, 0xE97132, 0x196B24, 0x0F9ED5, 0xA02B93, 0x4EA72E, 0x467886, 0x96607D],
            major_font: crate::DEFAULT_FONT.into(),
            minor_font: crate::DEFAULT_FONT.into(),
            major_font_ea: String::new(),
            minor_font_ea: String::new(),
            major_font_cs: String::new(),
            minor_font_cs: String::new(),
            major_font_scripts: Vec::new(),
            minor_font_scripts: Vec::new(),
            format_scheme: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Underline {
    #[default]
    None,
    Single,
    Double,
    SingleAccounting,
    DoubleAccounting,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VertAlign {
    #[default]
    Baseline,
    Superscript,
    Subscript,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Font {
    pub name: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: Underline,
    pub strike: bool,
    pub color: Color,
    pub vert: VertAlign,
    /// Windows character set the font was chosen for (178 = Arabic); kept so Excel substitutes a font for the same script.
    #[serde(default)]
    pub charset: Option<u8>,
    /// Font family class (1 roman, 2 swiss, 3 modern…); `None` is swiss, the default.
    #[serde(default)]
    pub family: Option<u8>,
    /// The font follows the theme's body font (`<scheme val="minor"/>`) while its face is the
    /// theme's minor font. Fonts derived from it (bold, a colour, a size) keep the link.
    #[serde(default = "default_minor")]
    pub minor: bool,
    /// Outlined (hollow) letters: an XLSX `<outline/>`. Kept and saved; GridCraft does not
    /// draw it yet (the letters render solid). Always serialized, so a whole style sent back
    /// through `home.formatCells` (the Format Cells dialog) clears it.
    #[serde(default)]
    pub outline: bool,
    /// XLSX font effects (this one, `condense` and `extend`) kept through open and save;
    /// rendering is not implemented yet. Unlike `outline`, plain serde leaves them out when off,
    /// and `home.formatCells` leaves an omitted key unchanged: a caller that sends a whole style
    /// to clear them must serialize it with the engine's `format_cells_style_json`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shadow: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub condense: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub extend: bool,
    /// While `color` is [`Color::Auto`]: the file gives the font no colour, so a save gives it none either. Without this an
    /// automatic colour is written as the theme's text colour, as Excel does in a new workbook; LibreOffice shows a font
    /// without a colour light on a dark fill, and one in the text colour as it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_color: bool,
}

fn default_minor() -> bool {
    true
}

impl Eq for Font {}
impl Hash for Font {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.name.hash(h);
        self.size.to_bits().hash(h);
        (self.bold, self.italic, self.underline, self.strike, self.color, self.vert, self.charset, self.family, self.minor, self.outline).hash(h);
        (self.shadow, self.condense, self.extend, self.auto_color).hash(h);
    }
}

impl Default for Font {
    fn default() -> Self {
        Font {
            name: crate::DEFAULT_FONT.into(),
            size: crate::DEFAULT_FONT_SIZE,
            bold: false,
            italic: false,
            underline: Underline::None,
            strike: false,
            color: Color::Auto,
            vert: VertAlign::Baseline,
            charset: None,
            family: None,
            minor: true,
            outline: false,
            shadow: false,
            condense: false,
            extend: false,
            auto_color: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PatternType {
    #[default]
    None,
    Solid,
    Gray50,
    Gray75,
    Gray25,
    Gray125,
    Gray0625,
    DarkHorizontal,
    DarkVertical,
    DarkDown,
    DarkUp,
    DarkGrid,
    DarkTrellis,
    LightHorizontal,
    LightVertical,
    LightDown,
    LightUp,
    LightGrid,
    LightTrellis,
}

impl PatternType {
    /// How much of a cell the pattern covers with its own colour; the background has the rest.
    pub fn share(self) -> f32 {
        match self {
            PatternType::None => 0.0,
            PatternType::Gray0625 => 0.0625,
            PatternType::Gray125 => 0.125,
            PatternType::Gray25 | PatternType::LightHorizontal | PatternType::LightVertical | PatternType::LightDown | PatternType::LightUp => 0.25,
            PatternType::LightTrellis => 0.375,
            PatternType::LightGrid => 0.4375,
            PatternType::Gray50
            | PatternType::DarkHorizontal
            | PatternType::DarkVertical
            | PatternType::DarkDown
            | PatternType::DarkUp
            | PatternType::DarkGrid => 0.5,
            PatternType::Gray75 | PatternType::DarkTrellis => 0.75,
            PatternType::Solid => 1.0,
        }
    }
}

/// Positions of gradient stops and the insets of a path gradient: 1/100 000 of the cell's width or height.
pub const GRADIENT_FRACTION_SCALE: u32 = 100_000;
/// Linear gradient directions: 1/1000 of a degree, so a full turn is 360 000.
pub const GRADIENT_ANGLE_SCALE: u32 = 1_000;
const FULL_TURN: u32 = 360 * GRADIENT_ANGLE_SCALE;
/// Most stops a gradient keeps; a file may name more, and the rest are dropped.
pub const MAX_GRADIENT_STOPS: usize = 256;
/// The colour an automatic gradient stop shows: the window's white.
const AUTOMATIC_WHITE: [u8; 3] = [255, 255, 255];

/// A gradient fill (SpreadsheetML `gradientFill`): colour stops along a linear direction or from
/// an inner rectangle outwards. Positions and angles are integers, so a fill can be hashed and
/// compared; [`GradientFill::new`] keeps the stops sorted by position.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "GradientWire", into = "GradientWire")]
pub struct GradientFill {
    pub kind: GradientKind,
    pub stops: Vec<GradientStop>,
}

/// The direction or shape of a gradient.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GradientKind {
    /// Direction in 1/1000 of a degree, `0..360 000`: 0 runs left to right, 90 000 top to bottom.
    Linear { degree: u32 },
    /// Insets of the inner rectangle from the left, right, top and bottom edges, in
    /// 1/100 000 of the cell. All 0 is the whole cell; all 0.5 is its centre.
    Path { left: u32, right: u32, top: u32, bottom: u32 },
}

/// One colour of a gradient, at a position along it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GradientStop {
    /// Where the colour sits along the gradient, in 1/100 000 (`0..=100 000`).
    pub position: u32,
    pub color: Color,
}

/// Rounds a fraction to 1/100 000, clamped to `0..=1` (a value that is not finite is 0).
fn to_fraction(v: f64) -> u32 {
    if !v.is_finite() {
        return 0;
    }
    (v.clamp(0.0, 1.0) * f64::from(GRADIENT_FRACTION_SCALE)).round() as u32
}

/// Rounds degrees to 1/1000 of a degree, wrapped into one turn (a value that is not finite is 0).
fn to_angle(degrees: f64) -> u32 {
    if !degrees.is_finite() {
        return 0;
    }
    (degrees * f64::from(GRADIENT_ANGLE_SCALE)).round().rem_euclid(f64::from(FULL_TURN)) as u32
}

impl GradientStop {
    /// A stop at `position` (`0..=1`, clamped).
    pub fn new(position: f64, color: Color) -> GradientStop {
        GradientStop { position: to_fraction(position), color }
    }
    pub fn position_f64(&self) -> f64 {
        f64::from(self.position) / f64::from(GRADIENT_FRACTION_SCALE)
    }
}

impl GradientKind {
    /// A linear direction in degrees (0 = left to right, 90 = top to bottom), wrapped into a turn.
    pub fn linear(degrees: f64) -> GradientKind {
        GradientKind::Linear { degree: to_angle(degrees) }
    }
    /// A path gradient from its insets `[left, right, top, bottom]`, each a fraction of the cell.
    pub fn path(insets: [f64; 4]) -> GradientKind {
        let [left, right, top, bottom] = insets.map(to_fraction);
        GradientKind::Path { left, right, top, bottom }
    }
    /// The direction of a linear gradient in degrees; `None` for a path gradient.
    pub fn degrees(&self) -> Option<f64> {
        match *self {
            GradientKind::Linear { degree } => Some(f64::from(degree) / f64::from(GRADIENT_ANGLE_SCALE)),
            GradientKind::Path { .. } => None,
        }
    }
    /// The insets `[left, right, top, bottom]` of a path gradient; `None` for a linear one.
    pub fn insets(&self) -> Option<[f64; 4]> {
        match *self {
            GradientKind::Path { left, right, top, bottom } => {
                Some([left, right, top, bottom].map(|v| f64::from(v) / f64::from(GRADIENT_FRACTION_SCALE)))
            }
            GradientKind::Linear { .. } => None,
        }
    }
    /// The inner rectangle of a path gradient as its edges `[x0, x1, y0, y1]`, each a fraction of the
    /// cell (`0..=1`), as print takes it: a pair of insets that cross collapses to their middle.
    /// `None` for a linear gradient.
    pub fn inner_rect(&self) -> Option<[f64; 4]> {
        let [left, right, top, bottom] = self.insets()?;
        let ((x0, x1), (y0, y1)) = (inner_span(left, 1.0 - right), inner_span(top, 1.0 - bottom));
        Some([x0, x1, y0, y1])
    }
}

impl GradientFill {
    /// A gradient of `kind` through `stops`, sorted by position and then cut to [`MAX_GRADIENT_STOPS`],
    /// so the cut drops the highest positions whatever order the stops came in.
    pub fn new(kind: GradientKind, mut stops: Vec<GradientStop>) -> GradientFill {
        stops.sort_by_key(|s| s.position);
        stops.truncate(MAX_GRADIENT_STOPS);
        GradientFill { kind, stops }
    }

    /// The colour of the first stop: the solid colour a program that knows no gradients shows.
    pub fn first_color(&self) -> Color {
        self.stops.first().map_or(Color::Auto, |s| s.color)
    }

    /// The mean of the colours the gradient has over a cell, taken at the points of a grid.
    pub fn mean(&self, theme: &Theme) -> Option<[u8; 3]> {
        const SIDE: u32 = 8;
        let stops = self.resolved_stops(theme);
        let at = |i: u32| (f64::from(i) + 0.5) / f64::from(SIDE);
        let points = (0..SIDE * SIDE).filter_map(|i| self.color_in(&stops, at(i % SIDE), at(i / SIDE), 1.0, 1.0));
        let (sum, count) = points.fold(([0u32; 3], 0u32), |(sum, count), c| ([0, 1, 2].map(|i| sum[i] + u32::from(c[i])), count + 1));
        (count > 0).then(|| sum.map(|all| ((all + count / 2) / count) as u8))
    }

    /// The stops with their colours resolved to RGB, in order. An automatic colour is the window's
    /// white, in the grid, in print and in a copy alike.
    pub fn resolved_stops(&self, theme: &Theme) -> Vec<(f64, [u8; 3])> {
        self.stops.iter().map(|s| (s.position_f64(), s.color.resolve(theme).unwrap_or(AUTOMATIC_WHITE))).collect()
    }

    /// Where the point `(x, y)` of a cell `width` by `height` lies along the gradient, `0..=1`.
    /// A linear gradient runs corner to corner: the corner that comes first along its direction
    /// is 0 and the opposite one is 1. A path gradient is 0 inside the inner rectangle and 1 at the
    /// cell's edges, with rectangular bands between them.
    pub fn position_at(&self, x: f64, y: f64, width: f64, height: f64) -> f64 {
        match self.kind {
            GradientKind::Linear { degree } => {
                let angle = (f64::from(degree) / f64::from(GRADIENT_ANGLE_SCALE)).to_radians();
                let (dx, dy) = (angle.cos(), angle.sin());
                // Half the extent of the cell along the direction: the corners sit at +-half.
                let extent = width * dx.abs() + height * dy.abs();
                if extent <= 0.0 || !extent.is_finite() {
                    return 0.5;
                }
                let along = (x - width / 2.0) * dx + (y - height / 2.0) * dy;
                (0.5 + along / extent).clamp(0.0, 1.0)
            }
            GradientKind::Path { .. } => {
                let [left, right, top, bottom] = self.kind.insets().unwrap_or([0.0; 4]);
                let (x0, x1) = inner_span(left * width, (1.0 - right) * width);
                let (y0, y1) = inner_span(top * height, (1.0 - bottom) * height);
                outside_share(x, x0, x1, width).max(outside_share(y, y0, y1, height))
            }
        }
    }

    /// The colour at the point `(x, y)` of a cell `width` by `height`, or `None` when no stop has
    /// an RGB colour. Positions before the first stop take its colour, and those after the last
    /// take the last one's; in between the colours are blended linearly.
    pub fn color_at(&self, theme: &Theme, x: f64, y: f64, width: f64, height: f64) -> Option<[u8; 3]> {
        self.color_in(&self.resolved_stops(theme), x, y, width, height)
    }

    /// [`GradientFill::color_at`] with the stops already resolved by [`GradientFill::resolved_stops`],
    /// for the many points of one cell: the stops are resolved once rather than at every point.
    pub fn color_in(&self, stops: &[(f64, [u8; 3])], x: f64, y: f64, width: f64, height: f64) -> Option<[u8; 3]> {
        blend_stops(stops, self.position_at(x, y, width, height))
    }
}

/// The inner span `lo..hi` of an edge; an inset pair that crosses collapses to its middle.
fn inner_span(lo: f64, hi: f64) -> (f64, f64) {
    if lo <= hi { (lo, hi) } else { ((lo + hi) / 2.0, (lo + hi) / 2.0) }
}

/// How far `p` lies outside the inner span `lo..hi` of an edge `size` long: 0 inside it, 1 at the
/// edge of the cell.
fn outside_share(p: f64, lo: f64, hi: f64, size: f64) -> f64 {
    if p < lo {
        share(lo - p, lo)
    } else if p > hi {
        share(p - hi, size - hi)
    } else {
        0.0
    }
}

/// `part / whole` clamped to `0..=1`; with no room at all (`whole <= 0`) the edge is reached.
fn share(part: f64, whole: f64) -> f64 {
    if whole > 0.0 { (part / whole).clamp(0.0, 1.0) } else { 1.0 }
}

/// The colour at `t` between the stops (sorted by position), blending the two around it.
fn blend_stops(stops: &[(f64, [u8; 3])], t: f64) -> Option<[u8; 3]> {
    let mut before: Option<(f64, [u8; 3])> = None;
    let mut after: Option<(f64, [u8; 3])> = None;
    for &(p, c) in stops {
        if p <= t && before.is_none_or(|(bp, _)| p >= bp) {
            before = Some((p, c));
        }
        if p >= t && after.is_none_or(|(ap, _)| p <= ap) {
            after = Some((p, c));
        }
    }
    match (before, after) {
        (None, None) => None,
        (None, Some((_, c))) | (Some((_, c)), None) => Some(c),
        (Some((bp, bc)), Some((ap, ac))) => {
            if ap <= bp {
                return Some(bc);
            }
            let f = (t - bp) / (ap - bp);
            let mix = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * f).round().clamp(0.0, 255.0) as u8;
            Some([mix(bc[0], ac[0]), mix(bc[1], ac[1]), mix(bc[2], ac[2])])
        }
    }
}

/// The JSON form of a gradient: `{"type": "linear", "degree": 90, "stops": [{"position": 0,
/// "color": …}, …]}`, or `{"type": "path", "left": 0.5, "right": 0.5, "top": 0.5, "bottom": 0.5,
/// …}`. Fractions and degrees are plain numbers; a missing one reads as 0.
#[derive(Serialize, Deserialize)]
struct GradientWire {
    #[serde(rename = "type", default)]
    kind: WireKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    degree: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    left: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    right: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    top: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bottom: Option<f64>,
    #[serde(default)]
    stops: Vec<StopWire>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum WireKind {
    #[default]
    Linear,
    Path,
}

#[derive(Serialize, Deserialize)]
struct StopWire {
    position: f64,
    color: Color,
}

impl From<GradientWire> for GradientFill {
    fn from(w: GradientWire) -> GradientFill {
        let kind = match w.kind {
            WireKind::Linear => GradientKind::linear(w.degree.unwrap_or(0.0)),
            WireKind::Path => GradientKind::path([w.left, w.right, w.top, w.bottom].map(|v| v.unwrap_or(0.0))),
        };
        GradientFill::new(kind, w.stops.into_iter().map(|s| GradientStop::new(s.position, s.color)).collect())
    }
}

impl From<GradientFill> for GradientWire {
    fn from(g: GradientFill) -> GradientWire {
        let mut w = GradientWire {
            kind: WireKind::Linear,
            degree: None,
            left: None,
            right: None,
            top: None,
            bottom: None,
            stops: g.stops.iter().map(|s| StopWire { position: s.position_f64(), color: s.color }).collect(),
        };
        if let Some(degrees) = g.kind.degrees() {
            w.degree = Some(degrees);
        }
        if let Some([left, right, top, bottom]) = g.kind.insets() {
            w.kind = WireKind::Path;
            (w.left, w.right, w.top, w.bottom) = (Some(left), Some(right), Some(top), Some(bottom));
        }
        w
    }
}

/// A cell's fill. A gradient fill (`gradient` set) keeps `pattern` `Solid` and `fg` at the first
/// stop's colour, so a program that knows no gradients still shows one colour.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Fill {
    pub pattern: PatternType,
    /// Pattern foreground (the solid colour for `Solid`, the first stop's for a gradient).
    pub fg: Color,
    pub bg: Color,
    /// The gradient, when the fill is one; absent (and not written) for solid and pattern fills.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gradient: Option<Arc<GradientFill>>,
}

impl Fill {
    pub fn solid(c: Color) -> Fill {
        Fill { pattern: PatternType::Solid, fg: c, bg: Color::Auto, gradient: None }
    }
    /// A gradient fill: `fg` is the first stop's colour and `bg` automatic.
    pub fn gradient(g: GradientFill) -> Fill {
        Fill { pattern: PatternType::Solid, fg: g.first_color(), bg: Color::Auto, gradient: Some(Arc::new(g)) }
    }

    /// The one colour that stands for the fill where neither a pattern nor a gradient can be drawn: what the eye mixes
    /// its colours to. `None` for a cell without a fill, and for a plain one in the automatic colour.
    pub fn mixed(&self, theme: &Theme) -> Option<[u8; 3]> {
        match (self.pattern, self.gradient.as_deref().filter(|g| g.stops.len() > 1)) {
            (PatternType::None, _) => None,
            (PatternType::Solid, Some(gradient)) => gradient.mean(theme),
            (PatternType::Solid, None) => self.fg.resolve(theme),
            (pattern, _) => {
                let (fg, bg) = (self.fg.resolve(theme).unwrap_or([0; 3]), self.bg.resolve(theme).unwrap_or(AUTOMATIC_WHITE));
                let share = pattern.share();
                Some([0, 1, 2].map(|i| (f32::from(fg[i]) * share + f32::from(bg[i]) * (1.0 - share)).round() as u8))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BorderStyle {
    #[default]
    None,
    Thin,
    Medium,
    Thick,
    Dashed,
    Dotted,
    Double,
    Hair,
    MediumDashed,
    DashDot,
    MediumDashDot,
    DashDotDot,
    MediumDashDotDot,
    SlantDashDot,
}

impl BorderStyle {
    pub fn width(&self) -> f32 {
        match self {
            BorderStyle::None => 0.0,
            BorderStyle::Hair | BorderStyle::Thin | BorderStyle::Dashed | BorderStyle::Dotted | BorderStyle::DashDot | BorderStyle::DashDotDot => 1.0,
            BorderStyle::Medium
            | BorderStyle::MediumDashed
            | BorderStyle::MediumDashDot
            | BorderStyle::MediumDashDotDot
            | BorderStyle::SlantDashDot => 2.0,
            BorderStyle::Thick | BorderStyle::Double => 3.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BorderLine {
    pub style: BorderStyle,
    pub color: Color,
}

impl BorderLine {
    pub fn thin() -> BorderLine {
        BorderLine { style: BorderStyle::Thin, color: Color::Auto }
    }
    pub fn is_none(&self) -> bool {
        self.style == BorderStyle::None
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Borders {
    pub left: BorderLine,
    pub right: BorderLine,
    pub top: BorderLine,
    pub bottom: BorderLine,
    pub diag_down: BorderLine,
    pub diag_up: BorderLine,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HAlign {
    #[default]
    General,
    Left,
    Center,
    Right,
    Fill,
    Justify,
    CenterAcross,
    Distributed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VAlign {
    Top,
    Center,
    #[default]
    Bottom,
    Justify,
    Distributed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReadingOrder {
    #[default]
    Context,
    LeftToRight,
    RightToLeft,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Alignment {
    pub h: HAlign,
    pub v: VAlign,
    pub wrap: bool,
    pub shrink: bool,
    pub indent: u8,
    /// Degrees -90..=90, or 255 for vertical stacked text.
    pub rotation: i16,
    /// Unspecified inherits in differential styles and uses context for ordinary cells.
    #[serde(default)]
    pub reading_order: Option<ReadingOrder>,
    /// Space between the cell's edges and its text, left, right, top, bottom, in hundredths
    /// of a point; `None` where the file stated none (the application's own). An OpenDocument
    /// cell's padding; Excel has none. Drawn on the side the text stands at, see [`Alignment::more_room`].
    #[serde(default, skip_serializing_if = "Alignment::no_padding")]
    pub padding: [Option<u16>; 4],
    /// The cell stays upright while its text is turned (`style:rotation-align="none"`). Elsewhere, as in Excel, its
    /// borders and its fill lean with the text; neither is drawn that way here, but the file keeps which one it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub upright: bool,
}

impl Alignment {
    fn no_padding(p: &[Option<u16>; 4]) -> bool {
        p.iter().all(Option::is_none)
    }

    /// Whether a text goes on in another line where its cell ends: when the cell says so, and by itself in one that spreads
    /// its text over its width or its height.
    pub fn wraps(&self) -> bool {
        self.wrap || matches!(self.h, HAlign::Justify | HAlign::Distributed) || matches!(self.v, VAlign::Justify | VAlign::Distributed)
    }

    /// The room above the first of `lines` lines and what is added between two of them, when `spare` is the height of a cell
    /// they leave free: a cell that spreads its text puts the first line at its top and the last at its bottom, and has a
    /// single line at the top (justified) or in the middle (distributed).
    pub fn spread(&self, lines: usize, spare: f32) -> (f32, f32) {
        match self.v {
            VAlign::Top => (0.0, 0.0),
            VAlign::Bottom => (spare, 0.0),
            VAlign::Center => (spare / 2.0, 0.0),
            VAlign::Justify | VAlign::Distributed if lines > 1 => (0.0, spare.max(0.0) / (lines - 1) as f32),
            VAlign::Justify => (0.0, 0.0),
            VAlign::Distributed => (spare / 2.0, 0.0),
        }
    }

    /// The side of a turned text whose alignment follows its value: the one its end is at when it goes down to the right,
    /// or straight up, and the one it starts at otherwise.
    pub fn turned_side(&self) -> HAlign {
        if matches!(self.rotation, 90 | -89..=-1) { HAlign::Right } else { HAlign::Left }
    }

    /// The room the file asks for at the left of the text, or at its right, beyond the `own` one a program leaves there
    /// by itself; both in pixels.
    pub fn more_room(&self, at_right: bool, own: f32) -> f32 {
        let stated = self.padding[usize::from(at_right)].map_or(0.0, |p| f32::from(p) / 75.0);
        (stated - own).max(0.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Protection {
    pub locked: bool,
    pub hidden: bool,
}

impl Default for Protection {
    fn default() -> Self {
        Protection { locked: true, hidden: false }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Style {
    pub font: Font,
    pub fill: Fill,
    pub borders: Borders,
    pub align: Alignment,
    /// Number format code and, for locale-dependent XLSX built-ins, its original file ID.
    #[serde(flatten)]
    pub num_fmt: NumFmt,
    pub protection: Protection,
    /// The text of the cell was typed behind an apostrophe, which is no part of it: `'01` stays a text when somebody edits it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quote_prefix: bool,
    /// Differential formats only.
    #[serde(default)]
    pub dxf_stated: DxfStated,
}

/// The parts a differential format states at a value its `Style` can't tell from unset: a dxf's
/// default parts are unset, so a bold turned off, a face, a size or a protection that matches the
/// defaults would otherwise read as nothing. The values are the style's own; this records that
/// the format states them, and only where they match the defaults, so a format built in the app
/// and the same format read back from a file stay equal.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DxfStated {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    /// Outlined letters turned off (`<outline val="0"/>`). Defaulted so JSON saved before it opens.
    #[serde(default)]
    pub outline: bool,
    /// The corresponding font effect explicitly stated off, rather than absent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shadow: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub condense: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub extend: bool,
    pub underline: bool,
    pub size: bool,
    pub name: bool,
    /// `<scheme val>`: the theme font the face follows (`major`, `minor` or `none`).
    pub scheme: Option<String>,
    pub protection: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NumFmt {
    // Keep the existing string field in serialized styles.
    #[serde(rename = "num_fmt")]
    code: Arc<str>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "locale_builtin_id")]
    xlsx_builtin_num_fmt: Option<u8>,
}

/// Reads the kept XLSX ID, refusing one outside the locale-dependent set (5–8, 27–44, 50–58).
fn locale_builtin_id<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u8>, D::Error> {
    let id = Option::<u8>::deserialize(d)?;
    match id {
        Some(id) if !NumFmt::is_locale_xlsx_builtin(id) => {
            Err(serde::de::Error::custom(format!("xlsx_builtin_num_fmt must be a locale-dependent XLSX ID (5–8, 27–44 or 50–58), not {id}")))
        }
        _ => Ok(id),
    }
}

impl Default for NumFmt {
    fn default() -> Self {
        Self::new("General")
    }
}

impl NumFmt {
    pub fn new(s: &str) -> NumFmt {
        NumFmt { code: Arc::from(s), xlsx_builtin_num_fmt: None }
    }

    pub fn as_str(&self) -> &str {
        &self.code
    }

    /// The shared display code used by equivalent file formats.
    pub fn shared_code(&self) -> &Arc<str> {
        &self.code
    }

    /// The built-in formats that differ from one locale to another: the currencies 5–8, the numbers and accounting formats
    /// 37–44, and the East Asian dates 27–36 and 50–58. The first two have the code of the United States here.
    fn is_locale_xlsx_builtin(id: u8) -> bool {
        matches!(id, 5..=8 | 27..=44 | 50..=58)
    }

    /// Keep the file's implied locale-dependent format independently of its display fallback.
    pub fn with_xlsx_builtin_id(mut self, id: u32) -> Self {
        self.xlsx_builtin_num_fmt = u8::try_from(id).ok().filter(|&id| Self::is_locale_xlsx_builtin(id));
        self
    }

    pub fn xlsx_builtin_id(&self) -> Option<u32> {
        self.xlsx_builtin_num_fmt.filter(|&id| Self::is_locale_xlsx_builtin(id)).map(u32::from)
    }

    /// Whether this is ordinary General. An explicit XLSX format may also display as General.
    pub fn is_general(&self) -> bool {
        self.as_str() == "General" && self.xlsx_builtin_id().is_none()
    }
}

/// Interned styles. Index 0 is the default (Normal) style.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StyleTable {
    styles: Vec<Style>,
    #[serde(skip)]
    index: HashMap<Style, StyleId>,
}

impl Default for StyleTable {
    fn default() -> Self {
        let d = Style::default();
        let mut index = HashMap::new();
        index.insert(d.clone(), StyleId::DEFAULT);
        StyleTable { styles: vec![d], index }
    }
}

impl StyleTable {
    /// A table whose default (Normal) style is `normal`, such as a file's own Normal font.
    pub fn with_default(normal: Style) -> Self {
        let mut index = HashMap::new();
        index.insert(normal.clone(), StyleId::DEFAULT);
        StyleTable { styles: vec![normal], index }
    }
    pub fn get(&self, id: StyleId) -> &Style {
        self.styles.get(id.0 as usize).or_else(|| self.styles.first()).unwrap_or(&DEFAULT_STYLE)
    }
    pub fn intern(&mut self, s: Style) -> StyleId {
        if self.index.is_empty() && !self.styles.is_empty() {
            self.rebuild_index();
        }
        if let Some(id) = self.index.get(&s) {
            return *id;
        }
        let id = StyleId(self.styles.len() as u32);
        self.index.insert(s.clone(), id);
        self.styles.push(s);
        id
    }
    /// The style `id` changed by `f`, interned.
    pub fn derive(&mut self, id: StyleId, f: impl FnOnce(&mut Style)) -> StyleId {
        let mut s = self.get(id).clone();
        f(&mut s);
        self.intern(s)
    }
    /// The default style under an id of its own, for an empty cell that is plain in a row or a column with a format:
    /// the sheet keeps no empty cell in the default style, and such a cell would show the format of its line. The two
    /// differ in the reading order alone, which follows the text both when it says so and when it says nothing.
    pub fn plain(&mut self) -> StyleId {
        self.derive(StyleId::DEFAULT, |s| {
            s.align.reading_order = match s.align.reading_order {
                Some(ReadingOrder::Context) => None,
                _ => Some(ReadingOrder::Context),
            }
        })
    }
    /// The id a cell takes to look like `id` where its row and column give `inherited`: `id` itself, or
    /// [`plain`](Self::plain) for the default style, which an empty cell cannot keep.
    pub fn over(&mut self, id: StyleId, inherited: StyleId) -> StyleId {
        if id == StyleId::DEFAULT && inherited != StyleId::DEFAULT { self.plain() } else { id }
    }
    pub fn len(&self) -> usize {
        self.styles.len()
    }
    pub fn is_empty(&self) -> bool {
        self.styles.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = (StyleId, &Style)> {
        self.styles.iter().enumerate().map(|(i, s)| (StyleId(i as u32), s))
    }
    pub fn rebuild_index(&mut self) {
        self.index = self.styles.iter().enumerate().map(|(i, s)| (s.clone(), StyleId(i as u32))).collect();
    }
}

static DEFAULT_STYLE: std::sync::LazyLock<Style> = std::sync::LazyLock::new(Style::default);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_builtin_number_formats_keep_the_style_json_code_and_distinct_identity() {
        let plain = Style::default();
        let mut json = serde_json::to_value(&plain).unwrap();
        assert_eq!(json["num_fmt"], "General");
        assert!(json.get("xlsx_builtin_num_fmt").is_none());
        assert_eq!(serde_json::from_value::<Style>(json.clone()).unwrap(), plain);

        json["xlsx_builtin_num_fmt"] = 58.into();
        let stored: Style = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(serde_json::to_value(&stored).unwrap(), json);
        assert_eq!(stored.num_fmt.as_str(), "General");
        assert!(!stored.num_fmt.is_general());
        let mut styles = StyleTable::default();
        let id = styles.intern(stored.clone());
        assert_ne!(id, StyleId::DEFAULT);
        assert_ne!(id, styles.derive(id, |s| s.num_fmt = NumFmt::default().with_xlsx_builtin_id(27)));
        assert_eq!(styles.derive(id, |s| s.num_fmt = NumFmt::new("General")), StyleId::DEFAULT);

        // An ID outside the locale-dependent set is refused rather than stored and echoed.
        for bad in [14, 0, 4, 9, 26, 45, 49, 59, 164] {
            json["xlsx_builtin_num_fmt"] = bad.into();
            assert!(serde_json::from_value::<Style>(json.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn reading_order_defaults_for_older_json_and_distinguishes_styles() {
        let align: Alignment = serde_json::from_str(r#"{"h":"General","v":"Bottom","wrap":false,"shrink":false,"indent":0,"rotation":0}"#).unwrap();
        assert_eq!(align.reading_order, None);
        let mut styles = StyleTable::default();
        let context = styles.derive(StyleId::DEFAULT, |s| s.align.reading_order = Some(ReadingOrder::Context));
        let ltr = styles.derive(StyleId::DEFAULT, |s| s.align.reading_order = Some(ReadingOrder::LeftToRight));
        let rtl = styles.derive(StyleId::DEFAULT, |s| s.align.reading_order = Some(ReadingOrder::RightToLeft));
        assert_ne!(ltr, rtl);
        assert_ne!(context, StyleId::DEFAULT);
        assert_ne!(context, ltr);
        assert_ne!(context, rtl);
        assert_ne!(ltr, StyleId::DEFAULT);
        assert_ne!(rtl, StyleId::DEFAULT);
        assert_eq!(styles.derive(ltr, |s| s.align.reading_order = Some(ReadingOrder::RightToLeft)), rtl);
        assert_eq!(styles.derive(rtl, |s| s.align.reading_order = Some(ReadingOrder::Context)), context);
        assert_eq!(styles.derive(context, |s| s.align.reading_order = None), StyleId::DEFAULT);
    }

    #[test]
    fn interning() {
        let mut t = StyleTable::default();
        let bold = t.derive(StyleId::DEFAULT, |s| s.font.bold = true);
        assert_ne!(bold, StyleId::DEFAULT);
        assert_eq!(t.derive(StyleId::DEFAULT, |s| s.font.bold = true), bold);
        assert_eq!(t.derive(bold, |s| s.font.bold = false), StyleId::DEFAULT);
        assert_eq!(t.len(), 2);
        assert!(!t.get(StyleId(999)).font.bold);
    }

    /// Font effects distinguish interned styles and survive native JSON.
    #[test]
    fn font_effects_make_distinct_styles() -> Result<(), Box<dyn std::error::Error>> {
        use serde_json::Value::Bool;

        type Effect = (&'static str, fn(&mut Font, bool), fn(&mut DxfStated));
        let effects: [Effect; 4] = [
            ("outline", |f, on| f.outline = on, |d| d.outline = true),
            ("shadow", |f, on| f.shadow = on, |d| d.shadow = true),
            ("condense", |f, on| f.condense = on, |d| d.condense = true),
            ("extend", |f, on| f.extend = on, |d| d.extend = true),
        ];
        for (name, set, state_off) in effects {
            let mut t = StyleTable::default();
            let effect = t.derive(StyleId::DEFAULT, |s| set(&mut s.font, true));
            assert_ne!(effect, StyleId::DEFAULT, "{name}");
            let mut font = Font::default();
            set(&mut font, true);
            assert_ne!(font, Font::default(), "{name}");
            assert_eq!(t.derive(effect, |s| set(&mut s.font, false)), StyleId::DEFAULT, "{name}");

            let off_value = Bool(false);
            let default_flag = (name == "outline").then_some(&off_value);
            let mut default_font = serde_json::to_value(Font::default())?;
            let mut default_presence = serde_json::to_value(DxfStated::default())?;
            assert_eq!(default_font.get(name), default_flag, "{name}");
            assert_eq!(default_presence.get(name), default_flag, "{name}");
            default_font.as_object_mut().ok_or("font object")?.remove(name);
            default_presence.as_object_mut().ok_or("differential presence object")?.remove(name);
            assert_eq!(serde_json::from_value::<Font>(default_font.clone())?, Font::default(), "{name}");
            assert_eq!(serde_json::from_value::<DxfStated>(default_presence.clone())?, DxfStated::default(), "{name}");
            default_font.as_object_mut().ok_or("font object")?.insert(name.into(), Bool(false));
            default_presence.as_object_mut().ok_or("differential presence object")?.insert(name.into(), Bool(false));
            assert_eq!(serde_json::from_value::<Font>(default_font)?, Font::default(), "{name}");
            assert_eq!(serde_json::from_value::<DxfStated>(default_presence)?, DxfStated::default(), "{name}");

            let on = serde_json::to_value(&font)?;
            assert_eq!(on.get(name), Some(&Bool(true)), "{name}");
            assert_eq!(serde_json::from_value::<Font>(on)?, font, "{name}");

            // Differential off is represented by a false value and a true presence flag.
            let mut off = Style::default();
            state_off(&mut off.dxf_stated);
            let saved_off = serde_json::to_value(&off)?;
            assert_eq!(saved_off["font"].get(name), default_flag, "{name}");
            assert_eq!(saved_off["dxf_stated"].get(name), Some(&Bool(true)), "{name}");
            assert_eq!(serde_json::from_value::<Style>(saved_off)?, off, "{name}");
        }
        Ok(())
    }

    #[test]
    fn padding_keeps_styles_apart_and_survives_json() -> Result<(), Box<dyn std::error::Error>> {
        let mut t = StyleTable::default();
        let padded = t.derive(StyleId::DEFAULT, |s| s.align.padding = [Some(10), None, Some(0), Some(65535)]);
        let other = t.derive(StyleId::DEFAULT, |s| s.align.padding = [Some(10), None, Some(0), Some(1)]);
        assert_ne!(padded, StyleId::DEFAULT);
        assert_ne!(padded, other);
        assert_eq!(t.derive(StyleId::DEFAULT, |s| s.align.padding = [Some(10), None, Some(0), Some(65535)]), padded);
        assert_eq!(t.derive(padded, |s| s.align.padding = [None; 4]), StyleId::DEFAULT);

        let style = t.get(padded).clone();
        let json = serde_json::to_string(&style)?;
        assert!(json.contains("padding"), "{json}");
        assert_eq!(serde_json::from_str::<Style>(&json)?, style);

        // No padding: nothing written, and JSON written before the field existed still reads.
        let plain = serde_json::to_string(&Alignment::default())?;
        assert!(!plain.contains("padding"), "{plain}");
        assert_eq!(serde_json::from_str::<Alignment>(&plain)?, Alignment::default());
        Ok(())
    }

    #[test]
    fn a_theme_saved_before_per_script_fonts_still_opens() -> Result<(), Box<dyn std::error::Error>> {
        let mut json = serde_json::to_value(Theme::default())?;
        let fields = json.as_object_mut().ok_or("none")?;
        assert!(fields.remove("major_font_scripts").is_some() && fields.remove("minor_font_scripts").is_some());
        assert_eq!(serde_json::from_value::<Theme>(json)?, Theme::default());
        Ok(())
    }

    #[test]
    fn colors() -> Result<(), Box<dyn std::error::Error>> {
        let th = Theme::default();
        assert_eq!(Color::from_hex("#FF0000").ok_or("none")?.resolve(&th), Some([255, 0, 0]));
        assert_eq!(Color::from_hex("FF00FF00").ok_or("none")?.resolve(&th), Some([0, 255, 0]));
        assert_eq!(Color::Theme(0, -500).resolve(&th), Some([128, 128, 128]));
        assert_eq!(Color::Theme(1, 500).resolve(&th), Some([128, 128, 128]));
        assert_eq!(Color::Auto.resolve(&th), None);
        Ok(())
    }

    fn black_to_white(kind: GradientKind) -> GradientFill {
        GradientFill::new(kind, vec![GradientStop::new(0.0, Color::rgb(0, 0, 0)), GradientStop::new(1.0, Color::rgb(255, 255, 255))])
    }

    #[test]
    fn gradient_fractions_and_angles_are_integers_with_f64_accessors() {
        let stop = GradientStop::new(0.333_33, Color::Auto);
        assert_eq!(stop.position, 33_333);
        assert!((stop.position_f64() - 0.33333).abs() < 1e-12);
        assert_eq!(GradientStop::new(1.7, Color::Auto).position, 100_000);
        assert_eq!(GradientStop::new(-2.0, Color::Auto).position, 0);
        assert_eq!(GradientStop::new(f64::NAN, Color::Auto).position, 0);
        assert_eq!(GradientKind::linear(450.0), GradientKind::Linear { degree: 90_000 });
        assert_eq!(GradientKind::linear(-90.0), GradientKind::Linear { degree: 270_000 });
        assert_eq!(GradientKind::linear(45.5).degrees(), Some(45.5));
        assert_eq!(GradientKind::linear(45.5).insets(), None);
        assert_eq!(GradientKind::path([0.5; 4]).insets(), Some([0.5; 4]));
        assert_eq!(GradientKind::path([0.5; 4]).degrees(), None);
    }

    #[test]
    fn gradient_fills_compare_by_value_and_keep_the_first_stop_as_the_solid_colour() {
        let a = black_to_white(GradientKind::linear(90.0));
        let same = GradientFill::new(GradientKind::linear(90.0), a.stops.iter().rev().copied().collect());
        assert_eq!(a, same, "stops are kept sorted by position");
        assert_ne!(a, black_to_white(GradientKind::linear(45.0)));
        let fill = Fill::gradient(a.clone());
        assert_eq!(fill.pattern, PatternType::Solid);
        assert_eq!(fill.fg, Color::rgb(0, 0, 0));
        assert_eq!(fill.bg, Color::Auto);
        assert_eq!(fill, Fill::gradient(same));
        let mut styles = StyleTable::default();
        let with = styles.derive(StyleId::DEFAULT, |s| s.fill = fill.clone());
        assert_ne!(with, StyleId::DEFAULT);
        assert_eq!(styles.derive(with, |s| s.fill = Fill::default()), StyleId::DEFAULT, "no fill drops the gradient");
        assert_ne!(styles.derive(with, |s| s.fill = Fill::solid(Color::rgb(0, 0, 0))), with, "a plain colour replaces it");
        // A gradient keeps at most MAX_GRADIENT_STOPS stops.
        let many = GradientFill::new(GradientKind::linear(0.0), vec![GradientStop::new(0.5, Color::Auto); MAX_GRADIENT_STOPS + 9]);
        assert_eq!(many.stops.len(), MAX_GRADIENT_STOPS);
    }

    #[test]
    fn the_stop_cap_keeps_the_lowest_positions_whatever_the_input_order() {
        // Given from the last position down, the first stop at position 0 must survive the cap.
        let descending: Vec<GradientStop> = (0..=300u32).rev().map(|i| GradientStop::new(f64::from(i) / 300.0, Color::Rgb(i))).collect();
        let g = GradientFill::new(GradientKind::linear(0.0), descending);
        assert_eq!(g.stops.len(), MAX_GRADIENT_STOPS);
        assert_eq!((g.stops[0].position, g.first_color()), (0, Color::Rgb(0)));
        assert_eq!(g.stops.last().map(|s| s.position), Some(GradientStop::new(255.0 / 300.0, Color::Auto).position));
    }

    #[test]
    fn an_automatic_stop_is_the_window_white_in_every_colour_read() {
        let th = Theme::default();
        let g =
            GradientFill::new(GradientKind::linear(0.0), vec![GradientStop::new(0.0, Color::Auto), GradientStop::new(1.0, Color::rgb(0, 0, 255))]);
        assert_eq!(g.first_color(), Color::Auto);
        assert_eq!(g.resolved_stops(&th), vec![(0.0, [255, 255, 255]), (1.0, [0, 0, 255])]);
        assert_eq!(g.color_at(&th, 0.0, 5.0, 10.0, 10.0), Some([255, 255, 255]));
    }

    #[test]
    fn color_at_runs_along_the_direction_from_corner_to_corner() {
        let th = Theme::default();
        let (w, h) = (100.0, 40.0);
        let across = black_to_white(GradientKind::linear(0.0));
        assert_eq!(across.color_at(&th, 0.0, 20.0, w, h), Some([0, 0, 0]));
        assert_eq!(across.color_at(&th, 100.0, 0.0, w, h), Some([255, 255, 255]));
        assert_eq!(across.color_at(&th, 50.0, 7.0, w, h), Some([128, 128, 128]), "the middle is the blend");
        let down = black_to_white(GradientKind::linear(90.0));
        assert_eq!(down.color_at(&th, 3.0, 0.0, w, h), Some([0, 0, 0]));
        assert_eq!(down.color_at(&th, 3.0, 40.0, w, h), Some([255, 255, 255]));
        // Excel's 45 degrees: the top-left and bottom-right corners are the two ends.
        let diagonal = black_to_white(GradientKind::linear(45.0));
        assert_eq!(diagonal.color_at(&th, 0.0, 0.0, w, h), Some([0, 0, 0]));
        assert_eq!(diagonal.color_at(&th, w, h, w, h), Some([255, 255, 255]));
        assert_eq!(diagonal.color_at(&th, w / 2.0, h / 2.0, w, h), Some([128, 128, 128]));
        // Stops outside 0..1 of the blend take the nearest end's colour.
        let three = GradientFill::new(
            GradientKind::linear(0.0),
            vec![
                GradientStop::new(0.25, Color::rgb(255, 0, 0)),
                GradientStop::new(0.5, Color::rgb(0, 255, 0)),
                GradientStop::new(1.0, Color::rgb(0, 0, 255)),
            ],
        );
        assert_eq!(three.color_at(&th, 0.0, 0.0, w, h), Some([255, 0, 0]));
        assert_eq!(three.color_at(&th, 50.0, 0.0, w, h), Some([0, 255, 0]));
        assert_eq!(three.color_at(&th, 75.0, 0.0, w, h), Some([0, 128, 128]));
    }

    #[test]
    fn color_at_of_a_path_gradient_is_the_first_stop_in_the_inner_rectangle() {
        let th = Theme::default();
        let centred = black_to_white(GradientKind::path([0.5; 4]));
        assert_eq!(centred.color_at(&th, 50.0, 20.0, 100.0, 40.0), Some([0, 0, 0]));
        assert_eq!(centred.color_at(&th, 0.0, 0.0, 100.0, 40.0), Some([255, 255, 255]));
        assert_eq!(centred.color_at(&th, 0.0, 20.0, 100.0, 40.0), Some([255, 255, 255]));
        assert_eq!(centred.color_at(&th, 25.0, 20.0, 100.0, 40.0), Some([128, 128, 128]));
        // Insets of 0.25 leave a rectangle that fills the middle half of the cell.
        let box_ = black_to_white(GradientKind::path([0.25; 4]));
        assert_eq!(box_.color_at(&th, 30.0, 12.0, 100.0, 40.0), Some([0, 0, 0]));
        assert_eq!(box_.color_at(&th, 10.0, 20.0, 100.0, 40.0), Some([153, 153, 153]), "15 of the 25 units to the edge");
    }

    #[test]
    fn inner_rect_is_the_cell_for_zero_insets_and_collapses_crossing_insets() {
        assert_eq!(GradientKind::path([0.0; 4]).inner_rect(), Some([0.0, 1.0, 0.0, 1.0]));
        assert_eq!(GradientKind::path([0.25; 4]).inner_rect(), Some([0.25, 0.75, 0.25, 0.75]));
        assert_eq!(GradientKind::path([0.5; 4]).inner_rect(), Some([0.5, 0.5, 0.5, 0.5]));
        // Left and right insets that cross leave the middle of the width, as print places them.
        assert_eq!(GradientKind::path([0.75, 0.75, 0.0, 0.0]).inner_rect(), Some([0.5, 0.5, 0.0, 1.0]));
        assert_eq!(GradientKind::linear(90.0).inner_rect(), None);
    }

    #[test]
    fn color_in_with_resolved_stops_is_color_at() {
        let th = Theme::default();
        let g = GradientFill::new(
            GradientKind::linear(45.0),
            vec![
                GradientStop::new(0.0, Color::rgb(255, 0, 0)),
                GradientStop::new(0.4, Color::rgb(0, 255, 0)),
                GradientStop::new(1.0, Color::rgb(0, 0, 255)),
            ],
        );
        let stops = g.resolved_stops(&th);
        for (x, y) in [(0.0, 0.0), (7.5, 3.0), (48.0, 15.0), (20.0, 20.0)] {
            assert_eq!(g.color_in(&stops, x, y, 48.0, 15.0), g.color_at(&th, x, y, 48.0, 15.0), "at ({x}, {y})");
        }
    }

    #[test]
    fn an_automatic_stop_is_white_and_a_gradient_of_only_automatic_stops_is_white_too() {
        let th = Theme::default();
        let half =
            GradientFill::new(GradientKind::linear(0.0), vec![GradientStop::new(0.0, Color::Auto), GradientStop::new(1.0, Color::rgb(0, 0, 255))]);
        assert_eq!(half.resolved_stops(&th), vec![(0.0, [255, 255, 255]), (1.0, [0, 0, 255])]);
        assert_eq!(half.color_at(&th, 0.0, 0.0, 10.0, 10.0), Some([255, 255, 255]));
        let none = GradientFill::new(GradientKind::linear(0.0), vec![GradientStop::new(0.0, Color::Auto)]);
        assert_eq!(none.color_at(&th, 0.0, 0.0, 10.0, 10.0), Some([255, 255, 255]));
    }

    #[test]
    fn gradient_json_uses_fractions_and_degrees_and_round_trips() -> Result<(), Box<dyn std::error::Error>> {
        let linear = GradientFill::new(
            GradientKind::linear(45.5),
            vec![GradientStop::new(0.25, Color::Rgb(0xFF0000)), GradientStop::new(0.0, Color::Theme(4, 0))],
        );
        let json = serde_json::to_value(&linear)?;
        assert_eq!(json["type"], "linear");
        assert_eq!(json["degree"], 45.5);
        assert_eq!(json["stops"][0]["position"], 0.0);
        assert!(json.get("left").is_none());
        assert_eq!(serde_json::from_value::<GradientFill>(json)?, linear);

        let path = GradientFill::new(GradientKind::path([0.5; 4]), vec![GradientStop::new(0.0, Color::Auto)]);
        let json = serde_json::to_value(&path)?;
        assert_eq!(json["type"], "path");
        assert_eq!(json["left"], 0.5);
        assert!(json.get("degree").is_none());
        assert_eq!(serde_json::from_value::<GradientFill>(json)?, path);

        // A missing direction or inset reads as 0, the schema default; a missing type is linear.
        let bare: GradientFill = serde_json::from_str(r#"{"stops":[]}"#)?;
        assert_eq!(bare, GradientFill::new(GradientKind::Linear { degree: 0 }, vec![]));
        assert!(serde_json::from_str::<GradientFill>(r#"{"type":"radial","stops":[]}"#).is_err());

        // A fill without a gradient writes no gradient key, and an older one still reads.
        assert!(serde_json::to_value(Fill::solid(Color::Auto))?.get("gradient").is_none());
        let fill = Fill::gradient(linear.clone());
        let back: Fill = serde_json::from_value(serde_json::to_value(&fill)?)?;
        assert_eq!(back, fill);
        Ok(())
    }

    #[test]
    fn theme_json_keeps_ea_and_cs_and_reads_old_json() -> Result<(), Box<dyn std::error::Error>> {
        // JSON written before the ea/cs fields existed still deserializes (`serde(default)`).
        let mut old = serde_json::to_value(Theme::default())?;
        let obj = old.as_object_mut().ok_or("none")?;
        for key in ["major_font_ea", "minor_font_ea", "major_font_cs", "minor_font_cs"] {
            assert!(obj.remove(key).is_some(), "the default theme serializes {key}");
        }
        assert_eq!(serde_json::from_value::<Theme>(old)?, Theme::default());

        // Set fields serialize and come back.
        let t = Theme {
            major_font_ea: "游ゴシック".into(),
            minor_font_ea: "ＭＳ Ｐゴシック".into(),
            major_font_cs: "Arial".into(),
            minor_font_cs: "Times New Roman".into(),
            ..Theme::default()
        };
        let json = serde_json::to_string(&t)?;
        assert!(json.contains("major_font_ea") && json.contains("游ゴシック"), "{json}");
        assert_eq!(serde_json::from_str::<Theme>(&json)?, t);
        Ok(())
    }
}
