//! What the shapes of an `.xls` look like ([MS-ODRAW] 2.3): the kind of each one, its fill, its line, its text and, when it is
//! a freeform, its outline.

use gridcraft_model::{Anchor, Color, PathFill, Shape, ShapeFormat, ShapeGeometry, ShapeKind, ShapePath, ShapeTextAlign, ShapeTextAnchor};

use super::fonts::Fonts;
use super::records::{i16_at, i32_at, u16_at, u32_at};

/// The numbers of the properties.
const ROTATION: u16 = 0x0004;
const LETTERS: u16 = 0x00C0;
const LETTERS_SIZE: u16 = 0x00C3;
const LETTERS_FONT: u16 = 0x00C5;
const LETTERS_FLAGS: u16 = 0x00FF;
const PICTURE: u16 = 0x0104;
/// The box of the outline of a freeform: left, top, right and bottom.
const OUTLINE_BOX: [u16; 4] = [0x0140, 0x0141, 0x0142, 0x0143];
const OUTLINE_KIND: u16 = 0x0144;
const POINTS: u16 = 0x0145;
const STEPS: u16 = 0x0146;
const ADJUST: [u16; 2] = [0x0147, 0x0148];
const FILL_COLOR: u16 = 0x0181;
const FILL_FLAGS: u16 = 0x01BF;
const LINE_COLOR: u16 = 0x01C0;
const LINE_WIDTH: u16 = 0x01CB;
/// The arrow heads at the start and at the end of a line.
const LINE_ENDS: [u16; 2] = [0x01D0, 0x01D1];
const LINE_FLAGS: u16 = 0x01FF;
const DESCRIPTION: u16 = 0x0381;
const SHAPE_FLAGS: u16 = 0x03BF;

const DELETED: u32 = 0x0008;
const FLIPPED_ACROSS: u32 = 0x0040;
const FLIPPED_DOWN: u32 = 0x0080;

/// The side of the box in which the shapes give their adjustments and, unless they say otherwise, their outlines.
const SIDE: f64 = 21_600.0;
const EMU_PER_PT: f64 = 12_700.0;
/// The points of a freeform, and the characters of a text, that are read at most.
const MAX_POINTS: usize = 8192;
const MAX_TEXT: usize = 32_767;

const BLACK: Color = Color::Rgb(0x000000);
const WHITE: Color = Color::Rgb(0xFFFFFF);

const TRAPEZOID: u16 = 8;
const TEXT_BOX: u16 = 202;

/// The shapes by their numbers (2.4.24), with the names DrawingML has for them. The first one is a freeform, and the trapezoid is
/// one here: DrawingML has only the one that is wide below. The ones made of letters are not here.
fn preset(kind: u16) -> Option<&'static str> {
    const FROM_1: [&str; 23] = [
        "rect",
        "roundRect",
        "ellipse",
        "diamond",
        "triangle",
        "rtTriangle",
        "parallelogram",
        "",
        "hexagon",
        "octagon",
        "plus",
        "star5",
        "rightArrow",
        "rightArrow",
        "homePlate",
        "cube",
        "wedgeRoundRectCallout",
        "star16",
        "arc",
        "line",
        "plaque",
        "can",
        "donut",
    ];
    const FROM_32: [&str; 104] = [
        "straightConnector1",
        "bentConnector2",
        "bentConnector3",
        "bentConnector4",
        "bentConnector5",
        "curvedConnector2",
        "curvedConnector3",
        "curvedConnector4",
        "curvedConnector5",
        "callout1",
        "callout2",
        "callout3",
        "accentCallout1",
        "accentCallout2",
        "accentCallout3",
        "borderCallout1",
        "borderCallout2",
        "borderCallout3",
        "accentBorderCallout1",
        "accentBorderCallout2",
        "accentBorderCallout3",
        "ribbon",
        "ribbon2",
        "chevron",
        "pentagon",
        "noSmoking",
        "star8",
        "star16",
        "star32",
        "wedgeRectCallout",
        "wedgeRoundRectCallout",
        "wedgeEllipseCallout",
        "wave",
        "foldedCorner",
        "leftArrow",
        "downArrow",
        "upArrow",
        "leftRightArrow",
        "upDownArrow",
        "irregularSeal1",
        "irregularSeal2",
        "lightningBolt",
        "heart",
        "rect",
        "quadArrow",
        "leftArrowCallout",
        "rightArrowCallout",
        "upArrowCallout",
        "downArrowCallout",
        "leftRightArrowCallout",
        "upDownArrowCallout",
        "quadArrowCallout",
        "bevel",
        "leftBracket",
        "rightBracket",
        "leftBrace",
        "rightBrace",
        "leftUpArrow",
        "bentUpArrow",
        "bentArrow",
        "star24",
        "stripedRightArrow",
        "notchedRightArrow",
        "blockArc",
        "smileyFace",
        "verticalScroll",
        "horizontalScroll",
        "circularArrow",
        "circularArrow",
        "uturnArrow",
        "curvedRightArrow",
        "curvedLeftArrow",
        "curvedUpArrow",
        "curvedDownArrow",
        "cloudCallout",
        "ellipseRibbon",
        "ellipseRibbon2",
        "flowChartProcess",
        "flowChartDecision",
        "flowChartInputOutput",
        "flowChartPredefinedProcess",
        "flowChartInternalStorage",
        "flowChartDocument",
        "flowChartMultidocument",
        "flowChartTerminator",
        "flowChartPreparation",
        "flowChartManualInput",
        "flowChartManualOperation",
        "flowChartConnector",
        "flowChartPunchedCard",
        "flowChartPunchedTape",
        "flowChartSummingJunction",
        "flowChartOr",
        "flowChartCollate",
        "flowChartSort",
        "flowChartExtract",
        "flowChartMerge",
        "flowChartOfflineStorage",
        "flowChartOnlineStorage",
        "flowChartMagneticTape",
        "flowChartMagneticDisk",
        "flowChartMagneticDrum",
        "flowChartDisplay",
        "flowChartDelay",
    ];
    const FROM_176: [&str; 25] = [
        "flowChartAlternateProcess",
        "flowChartOffpageConnector",
        "callout1",
        "accentCallout1",
        "borderCallout1",
        "accentBorderCallout1",
        "leftRightUpArrow",
        "sun",
        "moon",
        "bracketPair",
        "bracePair",
        "star4",
        "doubleWave",
        "actionButtonBlank",
        "actionButtonHome",
        "actionButtonHelp",
        "actionButtonInformation",
        "actionButtonForwardNext",
        "actionButtonBackPrevious",
        "actionButtonEnd",
        "actionButtonBeginning",
        "actionButtonReturn",
        "actionButtonDocument",
        "actionButtonSound",
        "actionButtonMovie",
    ];
    let at = |first: u16, names: &[&'static str]| names.get(usize::from(kind - first)).copied().filter(|name| !name.is_empty());
    match kind {
        0 => None,
        1..32 => at(1, &FROM_1),
        32..176 => at(32, &FROM_32),
        TEXT_BOX => Some("rect"),
        _ => at(176, &FROM_176),
    }
}

/// One property: a number, and for a long one also its bytes.
struct Property<'a> {
    id: u16,
    value: u32,
    long: &'a [u8],
}

/// What a drawing says of the look of one shape.
#[derive(Default)]
pub(super) struct Look<'a> {
    kind: u16,
    flags: u32,
    properties: Vec<Property<'a>>,
}

impl<'a> Look<'a> {
    /// The kind of the shape and what follows it: its number, which is of no use here, and its flags.
    pub(super) fn head(&mut self, kind: u16, d: &[u8]) {
        self.kind = kind;
        self.flags = u32_at(d, 4).unwrap_or(0);
    }

    /// One table of properties: six bytes for each, then the bytes of the long ones, in the same order.
    pub(super) fn table(&mut self, count: u16, d: &'a [u8]) {
        let mut end = 6 * usize::from(count);
        for entry in 0..usize::from(count) {
            let Some((id, value)) = u16_at(d, 6 * entry).zip(u32_at(d, 6 * entry + 2)) else { return };
            let mut long = &[][..];
            if id & 0x8000 != 0 {
                let start = end;
                end = start.saturating_add(usize::try_from(value).unwrap_or(usize::MAX)).min(d.len());
                long = d.get(start..end).unwrap_or_default();
            }
            self.properties.push(Property { id: id & 0x3FFF, value, long });
        }
    }

    fn number(&self, id: u16) -> Option<u32> {
        self.properties.iter().find(|property| property.id == id).map(|property| property.value)
    }

    /// A number with a sign.
    fn signed(&self, id: u16) -> Option<f64> {
        self.number(id).map(|value| f64::from(value.cast_signed()))
    }

    /// One of the sixteen flags of a property. The bit sixteen places up tells whether this table says it.
    fn flag(&self, id: u16, bit: u32, usual: bool) -> bool {
        let says = |property: &&Property<'_>| property.id == id && property.value >> (bit + 16) & 1 != 0;
        self.properties.iter().find(says).map_or(usual, |property| property.value >> bit & 1 != 0)
    }

    fn long(&self, id: u16) -> &'a [u8] {
        self.properties.iter().find(|property| property.id == id).map_or(&[], |property| property.long)
    }

    fn text(&self, id: u16) -> String {
        let units = self.long(id).as_chunks().0.iter().map(|unit| u16::from_le_bytes(*unit)).take_while(|&unit| unit != 0);
        String::from_utf16_lossy(&units.take(MAX_TEXT).collect::<Vec<_>>())
    }

    /// The items of a list and the size of each.
    fn list(&self, id: u16) -> Option<(usize, &'a [u8])> {
        let d = self.long(id);
        let size = match u16_at(d, 4)? {
            // Two halves of two bytes.
            0xFFF0 => 4,
            size => usize::from(size),
        };
        let items = d.get(6..)?;
        Some((size, items.get(..size * usize::from(u16_at(d, 0)?)).unwrap_or(items)))
    }

    /// Whether the shape is there to be seen.
    pub(super) fn is_shown(&self) -> bool {
        self.flags & DELETED == 0 && !self.flag(SHAPE_FLAGS, 1, false)
    }

    /// The number of the picture in the shape.
    pub(super) fn picture(&self) -> Option<u32> {
        self.number(PICTURE).filter(|&number| number > 0)
    }

    /// What the shape says of itself to who does not see it.
    pub(super) fn description(&self) -> String {
        self.text(DESCRIPTION)
    }

    /// The degrees the shape is turned, clockwise.
    pub(super) fn rotation(&self) -> f64 {
        (self.signed(ROTATION).unwrap_or(0.0) / 65_536.0).rem_euclid(360.0)
    }

    /// The shape, unless it is of a kind that is not known.
    pub(super) fn shape(&self, id: u32, anchor: Anchor, text: Option<&Text>, fonts: &Fonts) -> Option<Shape> {
        let mut shape = Shape {
            id,
            kind: ShapeKind::Rectangle,
            anchor,
            fill: Color::Auto,
            line: Color::Auto,
            text: String::new(),
            format: ShapeFormat::default(),
            rotation: self.rotation() as f32,
            geometry: None,
            math: Default::default(),
        };
        if matches!(self.kind, 24..=31 | 136..=175) {
            self.letters(&mut shape, fonts);
            return (!shape.text.is_empty()).then_some(shape);
        }
        let [starts, ends] = LINE_ENDS.map(|end| self.line_end(end));
        let mut preset = preset(self.kind).unwrap_or_default();
        let paths = if preset.is_empty() { vec![self.outline()?] } else { Vec::new() };
        let is_line = matches!(preset, "line" | "straightConnector1");
        shape.kind = match ShapeKind::of_preset(preset) {
            _ if self.kind == TEXT_BOX => ShapeKind::TextBox,
            Some(ShapeKind::Line) if (starts, ends) != ("none", "none") => ShapeKind::Arrow,
            kind => kind.unwrap_or_default(),
        };
        if is_line && shape.kind == ShapeKind::Line {
            // A line without heads is the same as either.
            preset = "line";
        }

        let line = self.line(fonts);
        shape.format.no_fill = is_line || !self.flag(FILL_FLAGS, 4, true);
        shape.format.no_line = line.is_none();
        if !shape.format.no_fill {
            shape.fill = color(self.number(FILL_COLOR), fonts, WHITE);
        }
        if let Some((color, width)) = line {
            shape.line = color;
            shape.format.line_width_pt = Some(width);
        }
        if let Some(text) = text {
            text.write(&mut shape, fonts);
        }

        let (flip_h, flip_v) = (self.flags & FLIPPED_ACROSS != 0, self.flags & FLIPPED_DOWN != 0);
        let line_ends = ((starts, ends) != shape.kind.line_ends(preset)).then(|| (starts.to_string(), ends.to_string()));
        let adjust = self.adjust(preset);
        if shape.kind.preset() != preset || flip_h || flip_v || !adjust.is_empty() || line_ends.is_some() {
            shape.geometry = Some(ShapeGeometry { preset: preset.into(), paths, adjust, flip_h, flip_v, line_ends });
        }
        Some(shape)
    }

    /// The colour of the line around the shape and its width in points, when it has one.
    fn line(&self, fonts: &Fonts) -> Option<(Color, f64)> {
        let width = self.signed(LINE_WIDTH).map_or(0.75, |emu| (emu / EMU_PER_PT).clamp(0.0, 1584.0));
        self.flag(LINE_FLAGS, 3, true).then(|| (color(self.number(LINE_COLOR), fonts, BLACK), width))
    }

    fn line_end(&self, id: u16) -> &'static str {
        match self.number(id) {
            Some(1) => "triangle",
            Some(2) => "stealth",
            Some(3) => "diamond",
            Some(4) => "oval",
            Some(5) => "arrow",
            _ => "none",
        }
    }

    /// What the person changed in the form of a shape: how round the corners are, and where a callout points to.
    fn adjust(&self, preset: &str) -> Vec<(String, String)> {
        let [first, second] = ADJUST.map(|id| self.signed(id));
        let part = |value: f64| format!("val {}", (value / SIDE * 100_000.0).round());
        match preset {
            "roundRect" => first.map(|corner| ("adj".into(), part(corner.clamp(0.0, SIDE / 2.0)))).into_iter().collect(),
            "wedgeRectCallout" | "wedgeRoundRectCallout" | "wedgeEllipseCallout" | "cloudCallout" if first.or(second).is_some() => {
                let from_center = |value: Option<f64>, usual: f64| part(value.unwrap_or(usual) - SIDE / 2.0);
                vec![("adj1".into(), from_center(first, 1350.0)), ("adj2".into(), from_center(second, 25_920.0))]
            }
            _ => Vec::new(),
        }
    }

    /// Letters as large as their shape: their text is among the properties.
    fn letters(&self, shape: &mut Shape, fonts: &Fonts) {
        shape.kind = ShapeKind::WordArt;
        shape.text = self.text(LETTERS);
        shape.format = ShapeFormat {
            no_fill: true,
            no_line: true,
            font: Some(self.text(LETTERS_FONT)).filter(|name| !name.is_empty()),
            font_size: Some(self.signed(LETTERS_SIZE).map_or(36.0, |size| (size / 65_536.0).clamp(1.0, 409.0)) as f32),
            bold: self.flag(LETTERS_FLAGS, 5, false),
            italic: self.flag(LETTERS_FLAGS, 4, false),
            text_color: self.flag(FILL_FLAGS, 4, true).then(|| color(self.number(FILL_COLOR), fonts, WHITE)),
            text_outline: self.line(fonts).map(|(color, width)| (color, width as f32)),
            ..ShapeFormat::default()
        };
    }

    /// The outline of a freeform: the points, and the steps that go through them.
    fn outline(&self) -> Option<ShapePath> {
        let [left, top, right, bottom] = OUTLINE_BOX.map(|side| self.signed(side));
        let (left, top) = (left.unwrap_or(0.0), top.unwrap_or(0.0));
        let (width, height) = ((right.unwrap_or(SIDE) - left).max(1.0), (bottom.unwrap_or(SIDE) - top).max(1.0));
        let mut path = Path::default();
        if self.kind == TRAPEZOID {
            let inset = self.signed(ADJUST[0]).unwrap_or(SIDE / 4.0).clamp(0.0, SIDE / 2.0) / SIDE;
            for (step, x, y) in [('M', 0.0, 0.0), ('L', inset, 1.0), ('L', 1.0 - inset, 1.0), ('L', 1.0, 0.0)] {
                path.go(step, &[(x, y)]);
            }
            path.go('Z', &[]);
            return path.finish();
        }
        if self.kind != 0 {
            return None;
        }
        let (size, points) = self.list(POINTS)?;
        let point = |d: &[u8]| match size {
            4 => Some((f64::from(i16_at(d, 0)?), f64::from(i16_at(d, 2)?))),
            8 => Some((f64::from(i32_at(d, 0)?), f64::from(i32_at(d, 4)?))),
            _ => None,
        };
        let points = points.chunks_exact(size.max(1)).take(MAX_POINTS).map_while(point).map(|(x, y)| ((x - left) / width, (y - top) / height));
        let steps = self.list(STEPS).filter(|(size, steps)| *size == 2 && !steps.is_empty()).map(|(_, steps)| steps);
        path.follow(points, steps, self.number(OUTLINE_KIND).unwrap_or(1));
        path.finish()
    }
}

/// An outline on its way.
#[derive(Default)]
struct Path(String);

impl Path {
    /// One more step, to points given as parts of the box.
    fn go(&mut self, step: char, points: &[(f64, f64)]) {
        if !self.0.is_empty() {
            self.0.push(' ');
        }
        self.0.push(step);
        for at in points.iter().flat_map(|(x, y)| [x, y]) {
            self.0.push(' ');
            self.0.push_str(&(at * ShapePath::BOX).clamp(-1.0e9, 1.0e9).round().to_string());
        }
    }

    fn finish(self) -> Option<ShapePath> {
        self.0.starts_with('M').then_some(ShapePath { outline: self.0, fill: PathFill::Normal, stroke: true })
    }

    /// Goes through the points. Each step says how many of them it takes; without steps, `kind` says how they are joined.
    fn follow(&mut self, mut points: impl Iterator<Item = (f64, f64)>, steps: Option<&[u8]>, kind: u32) {
        let Some(steps) = steps else {
            let Some(first) = points.next() else { return };
            self.go('M', &[first]);
            let curves = matches!(kind, 2 | 3);
            while self.next(&mut points, curves) {}
            if matches!(kind, 1 | 3) {
                self.go('Z', &[]);
            }
            return;
        };
        for step in steps.as_chunks().0.iter().map(|step| u16::from_le_bytes(*step)) {
            let count = step & 0x1FFF;
            match step >> 13 {
                kind @ (0 | 1) => {
                    for _ in 0..count.max(1) {
                        if !self.next(&mut points, kind == 1) {
                            return;
                        }
                    }
                }
                2 => match points.next() {
                    Some(point) => self.go('M', &[point]),
                    None => return,
                },
                3 => self.go('Z', &[]),
                5 => {
                    // One of the special steps, with its own number of points.
                    let last = points.by_ref().take(usize::from(count & 0xFF)).last();
                    match (count >> 8, last) {
                        // Parts of an ellipse and flat curves end at their last point.
                        (0x07..=0x09, Some(last)) => self.go('L', &[last]),
                        // How the person drew it.
                        (0x00 | 0x0A..=0x16, _) => {}
                        // Arcs, which end where no point says.
                        _ => return,
                    }
                }
                _ => return,
            }
        }
    }

    /// A line to the next point, or a curve through the next three. `false` when there are none left.
    fn next(&mut self, points: &mut impl Iterator<Item = (f64, f64)>, curve: bool) -> bool {
        let next: Vec<_> = points.take(if curve { 3 } else { 1 }).collect();
        match (curve, next.len()) {
            (true, 3) => self.go('C', &next),
            (false, 1) => self.go('L', &next),
            _ => return false,
        }
        true
    }
}

/// A colour of a drawing, or the number of one of the workbook; `usual` is the one of a shape that says none, or one of the system.
fn color(value: Option<u32>, fonts: &Fonts, usual: Color) -> Color {
    let Some(value) = value else { return usual };
    let [red, green, blue, kind] = value.to_le_bytes();
    if kind & 0x08 != 0 {
        return match (fonts.color(u16::from(red)), red) {
            // The two colours of a window.
            (Color::Auto, 0x40) => BLACK,
            (Color::Auto, 0x41) => WHITE,
            (Color::Auto, _) => usual,
            (own, _) => own,
        };
    }
    if kind & 0x11 != 0 { usual } else { Color::rgb(red, green, blue) }
}

/// The text in a shape: a `TxO` record ([MS-XLS] 2.4.329) and the ones it goes on in.
pub(super) struct Text {
    flags: u16,
    /// How many characters are still to come.
    left: usize,
    units: Vec<u16>,
    /// The number of the font of its first part.
    font: Option<u16>,
}

impl Text {
    pub(super) fn new(d: &[u8]) -> Text {
        Text { flags: u16_at(d, 0).unwrap_or(0), left: u16_at(d, 10).map_or(0, usize::from).min(MAX_TEXT), units: Vec::new(), font: None }
    }

    /// The next record: more characters, or where each font starts.
    pub(super) fn go_on(&mut self, d: &[u8]) {
        if self.left == 0 {
            self.font = self.font.or_else(|| u16_at(d, 2));
            return;
        }
        let Some((flags, characters)) = d.split_first() else { return };
        let before = self.units.len();
        if flags & 1 != 0 {
            self.units.extend(characters.as_chunks().0.iter().take(self.left).map(|unit| u16::from_le_bytes(*unit)));
        } else {
            self.units.extend(characters.iter().take(self.left).map(|&unit| u16::from(unit)));
        }
        self.left -= self.units.len() - before;
    }

    fn write(&self, shape: &mut Shape, fonts: &Fonts) {
        if self.units.is_empty() {
            return;
        }
        shape.text = String::from_utf16_lossy(&self.units);
        let format = &mut shape.format;
        format.align = Some(match (self.flags >> 1) & 7 {
            2 | 7 => ShapeTextAlign::Center,
            3 => ShapeTextAlign::Right,
            _ => ShapeTextAlign::Left,
        });
        format.anchor = Some(match (self.flags >> 4) & 7 {
            2 | 7 => ShapeTextAnchor::Middle,
            3 => ShapeTextAnchor::Bottom,
            _ => ShapeTextAnchor::Top,
        });
        if let Some(font) = self.font.and_then(|number| fonts.get(number)) {
            format.font = Some(font.name.clone());
            format.font_size = Some(font.size);
            format.bold = font.bold;
            format.italic = font.italic;
            format.text_color = Some(font.color).filter(|color| *color != Color::Auto);
        }
    }
}
