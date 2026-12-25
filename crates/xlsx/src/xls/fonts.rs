//! The fonts and the colours of an `.xls` by the numbers its records name them with ([MS-XLS] 2.4.122 and 2.4.188). `craft-xls`
//! gives a font only with the cell format that has it, and without four of its effects.

use craft_xls as x;
use gridcraft_model::{Color, Font};

use super::exact;
use super::records::{f64_at, short_string, u16_at, u32_at};
use crate::tables::INDEXED;

const FONT: u16 = 0x0031;
const PALETTE: u16 = 0x0092;

/// The first colour a workbook can change.
const FIRST_OWN_COLOR: usize = 8;
/// No record has this number of a font: the one after the fourth is the sixth.
const NO_FONT: usize = 4;

#[derive(Default)]
pub(super) struct Fonts {
    fonts: Vec<(Font, u16)>,
    palette: Option<Vec<u32>>,
}

impl Fonts {
    pub(super) fn take(&mut self, ty: u16, d: &[u8]) {
        match ty {
            FONT => {
                // One that cannot be read keeps the others in their places.
                let (font, color) = font(d).unwrap_or_default();
                self.fonts.push((font, color));
            }
            PALETTE => {
                let own = d.get(2..).unwrap_or_default().as_chunks::<4>().0.iter().map(|[r, g, b, _]| u32::from_be_bytes([0, *r, *g, *b]));
                let count = usize::from(u16_at(d, 0).unwrap_or(0));
                self.palette = Some(INDEXED.iter().copied().take(FIRST_OWN_COLOR).chain(own.take(count)).collect());
            }
            _ => {}
        }
    }

    /// Gives the fonts their colours, which come later in the file, and says which ones are not in the face for text of the
    /// theme, the only one that can follow it.
    pub(super) fn finish(&mut self, minor_font: &str) {
        let mut fonts = std::mem::take(&mut self.fonts);
        for (font, icv) in &mut fonts {
            font.color = self.color(*icv);
            font.auto_color = font.color == Color::Auto;
            font.minor = font.name != minor_font;
        }
        self.fonts = fonts;
    }

    /// The font other records mean by `number`.
    pub(super) fn get(&self, number: u16) -> Option<&Font> {
        let at = match usize::from(number) {
            NO_FONT => return None,
            n if n > NO_FONT => n - 1,
            n => n,
        };
        self.fonts.get(at).map(|(font, _)| font)
    }

    /// A `CFColor` ([MS-XLS] 2.5.21): its kind, the colour and how much lighter it is.
    pub(super) fn wide_color(&self, d: &[u8], at: usize) -> Option<Color> {
        let (kind, value) = (u32_at(d, at)?, u32_at(d, at + 4)?);
        match u16::try_from(kind).ok()? {
            1 => Some(self.color(u16::try_from(value).ok()?)),
            kind => exact::color(kind, value, f64_at(d, at + 8)?),
        }
    }

    /// The colour other records mean by `icv`; the ones of the system are automatic.
    pub(super) fn color(&self, icv: u16) -> Color {
        let at = usize::from(icv);
        self.palette.as_deref().and_then(|own| own.get(at)).or_else(|| INDEXED.get(at)).map_or(Color::Auto, |&rgb| Color::Rgb(rgb))
    }
}

/// A font and the number of its colour.
fn font(d: &[u8]) -> Option<(Font, u16)> {
    let (height, flags) = (u16_at(d, 0)?, u16_at(d, 2)?);
    let has = |bit: u16| flags & bit != 0;
    let known = x::Font {
        name: d.get(14..).and_then(short_string).map(|name| name.replace('\0', "")).filter(|name| !name.trim().is_empty()),
        size: (height > 0).then(|| (f32::from(height) / 20.0).clamp(1.0, 409.0)),
        bold: u16_at(d, 6)? >= 600,
        italic: has(0x02),
        strike: has(0x08),
        underline: match d.get(10)? {
            0x01 => x::Underline::Single,
            0x02 => x::Underline::Double,
            0x21 => x::Underline::SingleAccounting,
            0x22 => x::Underline::DoubleAccounting,
            _ => x::Underline::None,
        },
        script: match u16_at(d, 8)? {
            1 => x::Script::Superscript,
            2 => x::Script::Subscript,
            _ => x::Script::default(),
        },
        color: x::Color::Auto,
        family: d.get(11).copied(),
        charset: d.get(12).copied(),
    };
    Some((Font { outline: has(0x10), shadow: has(0x20), condense: has(0x40), extend: has(0x80), ..super::font_of(&known) }, u16_at(d, 4)?))
}
