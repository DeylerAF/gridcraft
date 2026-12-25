//! The styles of tables that every workbook has, as Excel draws them. Each group of seven is one
//! look, in the colour of the letters and in the six accents.

use gridcraft_model::{BorderLine, BorderStyle, Color, Fill};

use super::Part::{FirstColumn, FirstColumnStripe, FirstRowStripe, HeaderRow, LastColumn, TotalRow, WholeTable};
use super::{Part, PartLook, StyleLook};

pub(super) const BLACK: Color = Color::Theme(1, 0);
pub(super) const WHITE: Color = Color::Theme(0, 0);

/// The families of styles of tables, with how many each has.
const FAMILIES: [(&str, u32); 3] = [("Light", 21), ("Medium", 28), ("Dark", 11)];

/// The names of the styles of tables, as a gallery lists them.
pub fn gallery() -> Vec<String> {
    FAMILIES.iter().flat_map(|(family, count)| (1..=*count).map(move |n| format!("TableStyle{family}{n}"))).collect()
}

/// The accent of a style, or none in the first of each seven.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Ink(Option<u8>);

impl Ink {
    pub(super) fn of(n: u32) -> Ink {
        Ink(u8::try_from((n - 1) % 7).ok().filter(|k| *k > 0).map(|k| 3 + k))
    }
    /// Whether it is that of a style without an accent.
    pub(super) fn is_plain(self) -> bool {
        self.0.is_none()
    }
    /// The accent itself, or the colour of the letters.
    pub(super) fn full(self) -> Color {
        self.tint(0, BLACK)
    }
    /// A tint of the accent, or `plain` where there is none.
    pub(super) fn tint(self, tint: i16, plain: Color) -> Color {
        self.0.map_or(plain, |accent| Color::Theme(accent, tint))
    }
    /// The two tones of a stripe or a body, and the tone of a thin line.
    pub(super) fn pale(self) -> Color {
        self.tint(800, Color::Theme(0, -150))
    }
    fn soft(self) -> Color {
        self.tint(600, Color::Theme(0, -350))
    }
    fn rule(self) -> Color {
        self.tint(400, BLACK)
    }
}

pub(super) type Parts = Vec<(Part, PartLook)>;

pub(super) fn line(style: BorderStyle, color: Color) -> BorderLine {
    BorderLine { style, color }
}
pub(super) fn thin(color: Color) -> BorderLine {
    line(BorderStyle::Thin, color)
}

/// A part in a fill, in letters of a colour, and in bold ones.
pub(super) fn filled(color: Color) -> PartLook {
    PartLook { fill: Some(Fill::solid(color)), ..Default::default() }
}
pub(super) fn lettered(color: Color) -> PartLook {
    PartLook { font: Some(color), ..Default::default() }
}
pub(super) fn bold(color: Color) -> PartLook {
    PartLook { bold: Some(true), ..lettered(color) }
}
/// Bold letters in the first colour over the second.
pub(super) fn plate(letters: Color, fill: Color) -> PartLook {
    PartLook { fill: Some(Fill::solid(fill)), ..bold(letters) }
}

/// The lines around a part, and those between its rows and columns.
pub(super) fn framed(look: PartLook, frame: BorderLine, inner_h: BorderLine, inner_v: BorderLine) -> PartLook {
    PartLook { top: frame, bottom: frame, left: frame, right: frame, inner_h, inner_v, ..look }
}

pub(super) const NONE: BorderLine = BorderLine { style: BorderStyle::None, color: Color::Auto };

/// Stripes of rows and of columns in the same fill.
fn striped(color: Color) -> Parts {
    vec![(FirstColumnStripe, filled(color)), (FirstRowStripe, filled(color))]
}

/// The first and the last column in the same look.
fn ends(look: &PartLook) -> Parts {
    vec![(FirstColumn, look.clone()), (LastColumn, look.clone())]
}

/// The family and the number in the name of a style, `rest` being what follows its first word.
pub(super) fn numbered(rest: &str, families: &[(&'static str, u32)]) -> Option<(&'static str, u32)> {
    families.iter().find_map(|(family, count)| {
        let n = rest.strip_prefix(family)?.parse::<u32>().ok()?;
        (1..=*count).contains(&n).then_some((*family, n))
    })
}

/// The style of tables with this name, which must be one of the gallery's.
pub(super) fn table(name: &str) -> Option<StyleLook> {
    let (family, n) = numbered(name.strip_prefix("TableStyle")?, &FAMILIES)?;
    let ink = Ink::of(n);
    let parts = match (family, (n - 1) / 7) {
        ("Light", 0) => light_ruled(ink),
        ("Light", 1) => light_framed(ink),
        ("Light", _) => light_grid(ink),
        ("Medium", 0) => medium_framed(ink),
        ("Medium", 1) => medium_tiled(ink),
        ("Medium", 2) => medium_ruled(ink),
        ("Medium", _) => medium_grid(ink),
        ("Dark", 0) => dark_full(ink),
        _ => dark_paired(n),
    };
    Some(StyleLook::new(parts))
}

/// Light 1 to 7: a line above and below, and stripes.
fn light_ruled(ink: Ink) -> Parts {
    let (text, rule) = (ink.tint(-250, BLACK), thin(ink.full()));
    let mut parts = striped(ink.pale());
    parts.extend(ends(&bold(text)));
    parts.extend([
        (WholeTable, PartLook { top: rule, bottom: rule, ..lettered(text) }),
        (HeaderRow, PartLook { bottom: rule, ..bold(text) }),
        (TotalRow, PartLook { top: rule, ..bold(text) }),
    ]);
    parts
}

/// Light 8 to 14: a frame, a filled header, and lines for stripes.
fn light_framed(ink: Ink) -> Parts {
    let rule = thin(ink.full());
    let mut parts = ends(&bold(BLACK));
    parts.extend([
        (WholeTable, framed(lettered(BLACK), rule, NONE, NONE)),
        (FirstRowStripe, PartLook { top: rule, bottom: rule, ..Default::default() }),
        (FirstColumnStripe, PartLook { left: rule, right: rule, ..Default::default() }),
        (HeaderRow, plate(WHITE, ink.full())),
        (TotalRow, PartLook { top: line(BorderStyle::Double, ink.full()), ..bold(BLACK) }),
    ]);
    parts
}

/// Light 15 to 21: every line, and stripes.
fn light_grid(ink: Ink) -> Parts {
    let rule = thin(ink.full());
    let mut parts = striped(ink.pale());
    parts.extend(ends(&bold(BLACK)));
    parts.extend([
        (WholeTable, framed(lettered(BLACK), rule, rule, rule)),
        (HeaderRow, PartLook { bottom: line(BorderStyle::Medium, ink.full()), ..bold(BLACK) }),
        (TotalRow, PartLook { top: line(BorderStyle::Double, ink.full()), ..bold(BLACK) }),
    ]);
    parts
}

/// Medium 1 to 7: a frame, lines between the rows, a filled header and stripes.
fn medium_framed(ink: Ink) -> Parts {
    let rule = thin(ink.rule());
    let mut parts = striped(ink.pale());
    parts.extend(ends(&bold(BLACK)));
    parts.extend([
        (WholeTable, framed(lettered(BLACK), rule, rule, NONE)),
        (HeaderRow, plate(WHITE, ink.full())),
        (TotalRow, PartLook { top: line(BorderStyle::Double, ink.full()), ..bold(BLACK) }),
    ]);
    parts
}

/// Medium 8 to 14: tiles with white lines between them.
fn medium_tiled(ink: Ink) -> Parts {
    let (gap, wide) = (thin(WHITE), line(BorderStyle::Thick, WHITE));
    let plate = plate(WHITE, ink.full());
    let mut parts = striped(ink.soft());
    parts.extend(ends(&plate));
    parts.extend([
        (WholeTable, PartLook { inner_h: gap, inner_v: gap, font: Some(BLACK), ..filled(ink.pale()) }),
        (HeaderRow, PartLook { bottom: wide, ..plate.clone() }),
        (TotalRow, PartLook { top: wide, ..plate }),
    ]);
    parts
}

/// Medium 15 to 21: black lines above and below, and grey stripes.
fn medium_ruled(ink: Ink) -> Parts {
    let (edge, plate) = (line(BorderStyle::Medium, BLACK), plate(WHITE, ink.full()));
    let body = lettered(BLACK);
    let body = if ink.is_plain() { framed(body, thin(BLACK), thin(BLACK), thin(BLACK)) } else { body };
    let mut parts = striped(Color::Theme(0, -150));
    parts.extend(ends(&plate));
    parts.extend([
        (WholeTable, PartLook { top: edge, bottom: edge, ..body }),
        (HeaderRow, PartLook { bottom: edge, ..plate }),
        (TotalRow, PartLook { top: line(BorderStyle::Double, BLACK), ..Default::default() }),
    ]);
    parts
}

/// Medium 22 to 28: a filled body with every line.
fn medium_grid(ink: Ink) -> Parts {
    let rule = thin(ink.rule());
    let mut parts = striped(ink.soft());
    parts.extend(ends(&bold(BLACK)));
    parts.extend([
        (WholeTable, PartLook { fill: Some(Fill::solid(ink.pale())), ..framed(lettered(BLACK), rule, rule, rule) }),
        (HeaderRow, bold(BLACK)),
        (TotalRow, PartLook { top: line(BorderStyle::Medium, ink.full()), ..bold(BLACK) }),
    ]);
    parts
}

/// Dark 1 to 7: white letters over the accent, darker in the stripes.
fn dark_full(ink: Ink) -> Parts {
    let edge = line(BorderStyle::Medium, WHITE);
    let deep = ink.tint(-250, Color::Theme(1, 250));
    let mut parts = striped(deep);
    parts.extend([
        (WholeTable, PartLook { font: Some(WHITE), ..filled(ink.tint(0, Color::Theme(1, 450))) }),
        (FirstColumn, PartLook { right: edge, ..plate(WHITE, deep) }),
        (LastColumn, PartLook { left: edge, ..plate(WHITE, deep) }),
        (HeaderRow, PartLook { bottom: edge, ..plate(WHITE, BLACK) }),
        (TotalRow, PartLook { top: edge, ..plate(WHITE, ink.tint(-500, Color::Theme(1, 150))) }),
    ]);
    parts
}

/// Dark 8 to 11: a header in one accent over a body in the one before it; Dark 8 is in greys.
fn dark_paired(n: u32) -> Parts {
    let pair = u8::try_from(n).ok().and_then(|n| n.checked_sub(9));
    let (head, body) = (Ink(pair.map(|k| 5 + 2 * k)), Ink(pair.map(|k| 4 + 2 * k)));
    let mut parts = striped(body.soft());
    parts.extend(ends(&bold(BLACK)));
    parts.extend([
        (WholeTable, PartLook { font: Some(BLACK), ..filled(body.pale()) }),
        (HeaderRow, PartLook { font: Some(WHITE), ..filled(head.full()) }),
        (TotalRow, PartLook { top: line(BorderStyle::Double, BLACK), ..bold(BLACK) }),
    ]);
    parts
}
