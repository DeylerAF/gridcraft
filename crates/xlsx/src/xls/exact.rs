//! What Excel 2007 and later write in an `.xls` beside its old records, for themselves ([MS-XLS] 2.4.326 and 2.4.355): the theme of
//! the workbook, and of each cell format the exact colours, the link of its font to the theme and an indent beyond 15. The old
//! records hold the nearest of 56 colours instead, for older programs. What `craft-xls` leaves out of the old ones is read here
//! too: the apostrophe before a text and the direction of its lines.

use std::collections::HashMap;

use gridcraft_model::style::{GradientFill, GradientKind, GradientStop, MAX_GRADIENT_STOPS};
use gridcraft_model::{BorderStyle, Color, Fill, PatternType, ReadingOrder, Style, Theme};

use super::fonts::Fonts;
use super::records::{Records, f64_at, i16_at, long_string, u16_at, u32_at};

const XF: u16 = 0x00E0;
const CONTINUE: u16 = 0x003C;
const STYLE: u16 = 0x0293;
const XF_CRC: u16 = 0x087C;
const XF_EXT: u16 = 0x087D;
const CONTINUE_FRT: u16 = 0x087F;
const THEME: u16 = 0x0896;

/// The bytes before the data of the records Excel 2007 added.
pub(super) const FRT_HEADER: usize = 12;
/// The bytes before the properties of an `XFExt`, and of the part of a differential format that is made like one.
const XF_EXT_HEADER: usize = FRT_HEADER + 6;
/// The formats Excel allows in a file: more of them are not read.
const MAX_FORMATS: usize = 65_536;
/// The largest indent of a cell.
const MAX_INDENT: u16 = 250;
/// The largest theme part that is read.
const MAX_THEME: u64 = 16 << 20;
const THEME_PART: &str = "theme/theme/theme1.xml";

#[derive(Default)]
pub(super) struct Exact {
    theme: Option<Theme>,
    /// One for each `XF` record, in the order of the file.
    formats: Vec<Format>,
    /// The format of the Normal style.
    normal: Option<usize>,
    /// The formats of the person's own styles, by their name in lower case.
    named: HashMap<String, usize>,
}

#[derive(Default)]
struct Format {
    /// The number of its font.
    font: u16,
    quote_prefix: bool,
    reading_order: Option<ReadingOrder>,
    extras: Vec<Extra>,
}

/// One property of a format that its old record holds roughly or not at all.
pub(super) enum Extra {
    Color(Place, Color),
    Gradient(GradientFill),
    /// The font is the theme's one for text.
    BodyFont(bool),
    Indent(u8),
}

#[derive(Clone, Copy)]
pub(super) enum Place {
    /// The colour in front of a fill, and the one behind it.
    Fill,
    Pattern,
    Top,
    Bottom,
    Left,
    Right,
    Diagonal,
    Text,
}

impl Exact {
    pub(super) fn read(stream: &[u8]) -> Exact {
        let mut exact = Exact::default();
        let mut extras: Vec<(usize, Vec<Extra>)> = Vec::new();
        let (mut crc, mut said) = (0, None);
        let mut theme: Option<Vec<u8>> = None;
        let mut in_theme = false;
        for (ty, d) in Records::of(stream, 0) {
            match ty {
                XF => {
                    crc = checksum(crc, d);
                    if exact.formats.len() < MAX_FORMATS {
                        exact.formats.push(format(d));
                    }
                }
                XF_CRC => said = u16_at(d, FRT_HEADER + 2).zip(u32_at(d, FRT_HEADER + 4)),
                XF_EXT if extras.len() < MAX_FORMATS => {
                    if let Some(at) = u16_at(d, FRT_HEADER + 2) {
                        extras.push((usize::from(at), extensions(d.get(XF_EXT_HEADER..).unwrap_or_default())));
                    }
                }
                STYLE => exact.style(d),
                THEME => theme = Some(d.get(FRT_HEADER + 4..).unwrap_or_default().to_vec()),
                CONTINUE | CONTINUE_FRT if in_theme => {
                    let more = d.get(if ty == CONTINUE { 0 } else { FRT_HEADER }..).unwrap_or_default();
                    theme.get_or_insert_default().extend_from_slice(more);
                }
                _ => {}
            }
            in_theme = ty == THEME || (in_theme && matches!(ty, CONTINUE | CONTINUE_FRT));
        }
        // An older program that changed the formats left what it does not know as it was: the checksum tells that it no longer
        // belongs to them.
        if said.is_some_and(|(count, sum)| usize::from(count) == exact.formats.len() && sum == crc) {
            if theme.is_none() && !extras.is_empty() {
                theme = Some(Vec::new());
            }
            for (at, list) in extras {
                if let Some(format) = exact.formats.get_mut(at) {
                    format.extras = list;
                }
            }
        }
        // Without a part of its own it is the one Excel 2007 has for new workbooks.
        exact.theme = theme.map(|package| own_theme(&package).unwrap_or_else(first_theme));
        exact
    }

    /// The theme the colours and the fonts follow, when the file has one.
    pub(super) fn theme(&self) -> Option<&Theme> {
        self.theme.as_ref()
    }

    fn style(&mut self, d: &[u8]) {
        let Some(word) = u16_at(d, 0) else { return };
        let format = usize::from(word & 0x0FFF);
        if word & 0x8000 != 0 {
            // The first of the built-in styles is Normal.
            if d.get(2) == Some(&0) {
                self.normal = self.normal.or(Some(format));
            }
        } else if let Some(name) = d.get(2..).and_then(long_string)
            && self.named.len() < MAX_FORMATS
        {
            self.named.entry(name.replace('\0', "").to_ascii_lowercase()).or_insert(format);
        }
    }

    /// The format of the Normal style, which the cells without one have: the first one, unless the file says otherwise.
    pub(super) fn normal(&self) -> usize {
        self.normal.unwrap_or(0)
    }

    /// Completes the look of the style with this name.
    pub(super) fn complete_named(&self, name: &str, fonts: &Fonts, style: &mut Style) {
        if let Some(&at) = self.named.get(&name.to_ascii_lowercase()) {
            self.complete(at, fonts, style);
        }
    }

    /// Completes the look that the old record of the format `at` gives.
    pub(super) fn complete(&self, at: usize, fonts: &Fonts, style: &mut Style) {
        let Some(format) = self.formats.get(at) else { return };
        if let Some(font) = fonts.get(format.font) {
            style.font = font.clone();
        }
        style.quote_prefix = format.quote_prefix;
        style.align.reading_order = format.reading_order;
        for extra in &format.extras {
            extra.give(style, false);
        }
    }
}

impl Extra {
    /// Gives a look this property. In a differential one the colour of a plain fill is the one behind it.
    pub(super) fn give(&self, style: &mut Style, differential: bool) {
        match self {
            Extra::Color(place, color) => paint(style, *place, *color, differential),
            Extra::Gradient(gradient) => style.fill = Fill::gradient(gradient.clone()),
            Extra::BodyFont(follows) => style.font.minor |= *follows && !differential,
            Extra::Indent(indent) => style.align.indent = *indent,
        }
    }
}

/// Gives one part of a look its exact colour. A part it does not have gets none.
fn paint(style: &mut Style, place: Place, color: Color, differential: bool) {
    let line = |line: &mut gridcraft_model::BorderLine| {
        if line.style != BorderStyle::None {
            line.color = color;
        }
    };
    let plain = style.fill.pattern == PatternType::Solid;
    match place {
        Place::Fill | Place::Pattern if style.fill.pattern == PatternType::None => {}
        Place::Fill if !(plain && differential) => style.fill.fg = color,
        Place::Pattern if plain && differential => style.fill.fg = color,
        Place::Pattern if !plain => style.fill.bg = color,
        Place::Fill | Place::Pattern => {}
        Place::Top => line(&mut style.borders.top),
        Place::Bottom => line(&mut style.borders.bottom),
        Place::Left => line(&mut style.borders.left),
        Place::Right => line(&mut style.borders.right),
        Place::Diagonal => {
            line(&mut style.borders.diag_down);
            line(&mut style.borders.diag_up);
        }
        Place::Text => {
            style.font.color = color;
            style.font.auto_color = color == Color::Auto && !differential;
        }
    }
}

/// What `craft-xls` leaves out of an `XF` record.
fn format(d: &[u8]) -> Format {
    Format {
        font: u16_at(d, 0).unwrap_or(0),
        quote_prefix: u16_at(d, 4).is_some_and(|flags| flags & 0x0008 != 0),
        reading_order: match d.get(8).map_or(0, |b| b >> 6) {
            1 => Some(ReadingOrder::LeftToRight),
            2 => Some(ReadingOrder::RightToLeft),
            _ => None,
        },
        extras: Vec::new(),
    }
}

/// A list of properties: their number, then each with its size. One that ends too soon ends the list.
pub(super) fn extensions(d: &[u8]) -> Vec<Extra> {
    let mut list = Vec::new();
    let mut at = 2;
    for _ in 0..u16_at(d, 0).unwrap_or(0) {
        let Some((kind, size)) = u16_at(d, at).zip(u16_at(d, at + 2).map(usize::from)) else { break };
        let Some(data) = d.get(at + 4..at + size.max(4)) else { break };
        list.extend(extension(kind, data));
        at += size.max(4);
    }
    list
}

fn extension(kind: u16, d: &[u8]) -> Option<Extra> {
    let place = match kind {
        0x0004 => Place::Fill,
        0x0005 => Place::Pattern,
        0x0006 => return gradient(d).map(Extra::Gradient),
        0x0007 => Place::Top,
        0x0008 => Place::Bottom,
        0x0009 => Place::Left,
        0x000A => Place::Right,
        0x000B => Place::Diagonal,
        0x000D => Place::Text,
        0x000E => return d.first().map(|scheme| Extra::BodyFont(*scheme == 2)),
        0x000F => return u16_at(d, 0).map(|indent| Extra::Indent(indent.min(MAX_INDENT) as u8)),
        _ => return None,
    };
    let tint = f64::from(i16_at(d, 2)?) / f64::from(i16::MAX);
    color(u16_at(d, 0)?, u32_at(d, 4)?, tint).map(|color| Extra::Color(place, color))
}

/// A colour of its kind. One of the palette is `None`: the old record has the same one.
pub(super) fn color(kind: u16, value: u32, tint: f64) -> Option<Color> {
    let [red, green, blue, _] = value.to_le_bytes();
    match kind {
        0 => Some(Color::Auto),
        2 => Some(Color::rgb(red, green, blue)),
        // The two light and the two dark ones are numbered as in SpreadsheetML: the files of Excel have the light one first,
        // whatever the table of 2.5.49 says.
        3 if value < 12 => Some(Color::Theme(red, (tint * 1000.0).round().clamp(-1000.0, 1000.0) as i16)),
        _ => None,
    }
}

/// An `XFExtGradient`: the kind, the angle or the inner rectangle, and the colours on the way.
fn gradient(d: &[u8]) -> Option<GradientFill> {
    let number = |at: usize| f64_at(d, at).unwrap_or(0.0);
    let kind =
        if u32_at(d, 0)? == 0 { GradientKind::linear(number(4)) } else { GradientKind::path([number(12), number(20), number(28), number(36)]) };
    let count = usize::try_from(u32_at(d, 44)?).ok()?.min(MAX_GRADIENT_STOPS);
    let stop = |at: usize| {
        let color = color(u16_at(d, at)?, u32_at(d, at + 2)?, f64_at(d, at + 14)?)?;
        Some(GradientStop::new(f64_at(d, at + 6)?, color))
    };
    let stops: Vec<GradientStop> = (0..count).filter_map(|i| stop(48 + 22 * i)).collect();
    (stops.len() > 1).then(|| GradientFill::new(kind, stops))
}

/// The theme in the package of a `Theme` record.
fn own_theme(package: &[u8]) -> Option<Theme> {
    let source = crate::package::part_of(package, THEME_PART, MAX_THEME)?;
    let mut theme = crate::theme::read_theme(&crate::xml::parse(&source).ok()?);
    theme.format_scheme = crate::theme::format_scheme(&source).xml;
    Some(theme)
}

/// The theme of the new workbooks of Excel 2007 and 2010: what a `Theme` record without a package names.
fn first_theme() -> Theme {
    Theme {
        name: "Office Theme".into(),
        colors: [0xFFFFFF, 0x000000, 0xEEECE1, 0x1F497D, 0x4F81BD, 0xC0504D, 0x9BBB59, 0x8064A2, 0x4BACC6, 0xF79646, 0x0000FF, 0x800080],
        major_font: "Cambria".into(),
        minor_font: "Calibri".into(),
        ..Theme::default()
    }
}

/// The checksum of the data of the `XF` records ([MS-OSHARED] 2.4.3), one record after another.
fn checksum(sum: u32, d: &[u8]) -> u32 {
    d.iter().fold(sum, |sum, &byte| {
        let step = (0..8).fold(((sum >> 24) ^ u32::from(byte)) << 24, |v, _| if v & 0x8000_0000 != 0 { (v << 1) ^ 0xAF } else { v << 1 });
        (sum << 8) ^ step
    })
}
