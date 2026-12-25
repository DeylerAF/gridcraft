//! The styles of PivotTables that every workbook has, as Excel draws them: twelve looks, each in
//! greys and in the six accents.

use gridcraft_model::{BorderLine, BorderStyle, Color};

use super::Part::{
    FilterLabels, FilterValues, FirstColumn, FirstColumnStripe, FirstColumnSubheading, FirstHeaderCell, FirstRowStripe, FirstRowSubheading,
    FirstSubtotalColumn, FirstSubtotalRow, GrandTotalRow, HeaderRow, SecondColumnStripe, SecondColumnSubheading, SecondRowStripe,
    SecondRowSubheading, SecondSubtotalRow, ThirdColumnSubheading, ThirdRowSubheading, WholeTable,
};
use super::styles::{BLACK, Ink, NONE, Parts, WHITE, bold, filled, framed, lettered, line, numbered, plate, thin};
use super::{PartLook, StyleLook};

const FAMILIES: [(&str, u32); 3] = [("Light", 28), ("Medium", 28), ("Dark", 28)];

/// The grey between the letters and the page that is `tint` thousandths darker than the page.
const fn grey(tint: i16) -> Color {
    Color::Theme(0, -tint)
}
/// The one grey that is told from the letters: a middle one.
const DIM: Color = Color::Theme(1, 550);
const COAL: Color = Color::Theme(1, 250);

fn medium(color: Color) -> BorderLine {
    line(BorderStyle::Medium, color)
}
/// A line above and one below.
fn ruled(look: PartLook, rule: BorderLine) -> PartLook {
    PartLook { top: rule, bottom: rule, ..look }
}
/// A line at the left and one at the right.
fn railed(look: PartLook, rail: BorderLine) -> PartLook {
    PartLook { left: rail, right: rail, ..look }
}
/// The report filters: their names and their values in the same look.
fn filters(look: &PartLook) -> Parts {
    vec![(FilterLabels, look.clone()), (FilterValues, look.clone())]
}

/// The style of PivotTables with this name.
pub(super) fn report(name: &str) -> Option<StyleLook> {
    let (family, n) = numbered(name.strip_prefix("PivotStyle")?, &FAMILIES)?;
    let ink = Ink::of(n);
    let parts = match (family, (n - 1) / 7) {
        ("Light", 0) => light_ruled(ink),
        ("Light", 1) => light_boxed(ink),
        ("Light", 2) => light_banded(ink),
        ("Light", _) => light_railed(ink),
        ("Medium", 0) => medium_ruled(ink),
        ("Medium", 1) => medium_banded(ink),
        ("Medium", 2) => medium_railed(ink),
        ("Medium", _) => medium_tiled(ink),
        ("Dark", 0) => dark_banded(ink),
        ("Dark", 1) => dark_boxed(ink),
        ("Dark", 2) => dark_full(ink),
        _ => dark_tiled(ink),
    };
    Some(StyleLook::new(parts))
}

/// Light 1 to 7: a pale line under each row, stronger ones around the headers and the grand total.
fn light_ruled(ink: Ink) -> Parts {
    let full = ink.tint(0, grey(500));
    let (rule, pale, soft) = (thin(full), thin(ink.pale()), thin(ink.tint(600, grey(350))));
    // As it is: the inner items of the one in the first accent are not bold.
    let second = PartLook { bold: (ink != Ink::of(2)).then_some(true), ..lettered(full) };
    let mut parts = filters(&PartLook { inner_h: rule, ..ruled(PartLook::default(), rule) });
    parts.extend([
        (WholeTable, PartLook { inner_h: pale, ..Default::default() }),
        (FirstColumnStripe, PartLook { inner_h: soft, ..railed(filled(ink.pale()), soft) }),
        (FirstRowStripe, ruled(filled(ink.pale()), soft)),
        (HeaderRow, ruled(bold(BLACK), rule)),
        (FirstSubtotalRow, bold(BLACK)),
        (SecondSubtotalRow, second.clone()),
        (FirstRowSubheading, bold(BLACK)),
        (SecondRowSubheading, second),
        (GrandTotalRow, ruled(plate(BLACK, WHITE), rule)),
    ]);
    parts
}

/// Light 8 to 14: a box around the headers and one around the grand total.
fn light_boxed(ink: Ink) -> Parts {
    let full = ink.tint(0, grey(500));
    let (text, edge, soft) = (ink.tint(-250, BLACK), medium(full), thin(ink.tint(600, grey(350))));
    let over = PartLook { top: thin(ink.tint(800, grey(350))), ..Default::default() };
    let mut parts = filters(&lettered(text));
    parts.extend([
        (WholeTable, PartLook { inner_h: thin(ink.pale()), ..lettered(text) }),
        (FirstColumnStripe, railed(PartLook::default(), thin(ink.tint(0, DIM)))),
        (FirstRowStripe, framed(PartLook::default(), soft, NONE, NONE)),
        (FirstColumn, PartLook { right: thin(full), ..Default::default() }),
        (HeaderRow, framed(bold(BLACK), edge, thin(WHITE), NONE)),
        (FirstSubtotalRow, ruled(plate(BLACK, ink.pale()), soft)),
        (SecondSubtotalRow, bold(BLACK)),
        (SecondColumnSubheading, over.clone()),
        (ThirdColumnSubheading, if ink.is_plain() { PartLook::default() } else { over }),
        (FirstRowSubheading, plate(BLACK, ink.pale())),
        (SecondRowSubheading, bold(BLACK)),
        (GrandTotalRow, framed(bold(BLACK), edge, NONE, NONE)),
    ]);
    parts
}

/// Light 15 to 21: the headers and the grand total in a pale fill, and grey stripes.
fn light_banded(ink: Ink) -> Parts {
    let (rule, full) = (thin(ink.tint(400, grey(350))), thin(ink.tint(0, grey(500))));
    let band = plate(BLACK, ink.pale());
    let mut parts = filters(&PartLook { bottom: rule, inner_h: rule, ..filled(ink.pale()) });
    parts.extend([
        (FirstColumnStripe, railed(filled(grey(150)), thin(grey(250)))),
        (FirstRowStripe, filled(grey(150))),
        (HeaderRow, PartLook { bottom: rule, ..band.clone() }),
        (FirstSubtotalColumn, filled(grey(150))),
        (FirstSubtotalRow, ruled(bold(BLACK), full)),
        (SecondSubtotalRow, bold(BLACK)),
        (FirstRowSubheading, PartLook { bottom: rule, ..bold(BLACK) }),
        (SecondRowSubheading, bold(BLACK)),
        (GrandTotalRow, PartLook { top: rule, ..band }),
    ]);
    parts
}

/// Light 22 to 28: a line at each side of every column.
fn light_railed(ink: Ink) -> Parts {
    let (text, rail) = (ink.tint(-250, BLACK), thin(ink.tint(0, grey(500))));
    // Only the one in greys has bold letters.
    let strong = PartLook { bold: ink.is_plain().then_some(true), ..Default::default() };
    let boxed = framed(lettered(text), rail, rail, rail);
    vec![
        (WholeTable, framed(lettered(text), rail, NONE, rail)),
        (FilterLabels, PartLook { bold: strong.bold, ..boxed.clone() }),
        (FilterValues, boxed),
        (FirstColumnStripe, filled(ink.pale())),
        (FirstRowStripe, ruled(filled(ink.pale()), thin(grey(500)))),
        (FirstColumn, strong.clone()),
        (HeaderRow, ruled(strong.clone(), rail)),
        (FirstSubtotalColumn, railed(strong.clone(), if ink.is_plain() { thin(grey(350)) } else { NONE })),
        (FirstSubtotalRow, strong.clone()),
        (SecondSubtotalRow, strong.clone()),
        (GrandTotalRow, PartLook { top: rail, ..strong }),
    ]
}

/// Medium 1 to 7: filled headers and outer items, a pale line under each row.
fn medium_ruled(ink: Ink) -> Parts {
    let deep = ink.tint(-250, grey(500));
    let (rule, pale, head) = (thin(deep), thin(ink.pale()), ink.tint(400, grey(350)));
    let outer = PartLook { font: Some(WHITE), ..filled(head) };
    // The one in greys has a pale line between the rows of an item and none under the inner ones.
    let (between, under) = if ink.is_plain() { (pale, NONE) } else { (thin(head), thin(ink.full())) };
    let mut parts = filters(&PartLook { inner_h: pale, ..ruled(PartLook::default(), pale) });
    parts.extend([
        (WholeTable, PartLook { inner_h: pale, ..Default::default() }),
        (FirstColumnStripe, railed(PartLook::default(), rule)),
        (FirstRowStripe, ruled(PartLook::default(), rule)),
        (HeaderRow, PartLook { font: Some(WHITE), inner_h: rule, ..filled(deep) }),
        (FirstHeaderCell, bold(WHITE)),
        (FirstSubtotalRow, PartLook { bold: Some(true), ..outer.clone() }),
        (SecondSubtotalRow, plate(BLACK, grey(150))),
        (FirstColumnSubheading, PartLook { bottom: thin(ink.tint(600, grey(150))), ..Default::default() }),
        (FirstRowSubheading, PartLook { inner_h: between, bottom: pale, ..outer }),
        (SecondRowSubheading, PartLook { bottom: under, ..filled(ink.pale()) }),
        (GrandTotalRow, PartLook { top: line(BorderStyle::Double, deep), ..bold(BLACK) }),
    ]);
    parts
}

/// Medium 8 to 14: filled headers, pale outer items, and a box around each subtotal column.
fn medium_banded(ink: Ink) -> Parts {
    let (soft, edge) = (ink.tint(600, grey(250)), medium(ink.tint(-250, grey(500))));
    let rail = if ink.is_plain() { medium(grey(150)) } else { thin(ink.tint(400, grey(350))) };
    let mut parts = filters(&filled(ink.pale()));
    parts.extend([
        (FirstColumnStripe, railed(PartLook::default(), rail)),
        (FirstRowStripe, ruled(PartLook::default(), thin(ink.tint(400, grey(250))))),
        (HeaderRow, PartLook { top: edge, ..plate(WHITE, ink.tint(0, grey(500))) }),
        (FirstSubtotalColumn, framed(bold(BLACK), medium(soft), NONE, NONE)),
        (FirstSubtotalRow, plate(BLACK, soft)),
        (SecondSubtotalRow, bold(BLACK)),
        (FirstRowSubheading, plate(BLACK, ink.pale())),
        (SecondRowSubheading, bold(BLACK)),
        (GrandTotalRow, PartLook { top: thin(ink.tint(-250, BLACK)), bottom: edge, ..bold(BLACK) }),
    ]);
    parts
}

/// Medium 15 to 21: a pale body between black headers and a black grand total.
fn medium_railed(ink: Ink) -> Parts {
    let (body, rail) = (ink.tint(800, grey(50)), thin(ink.tint(600, grey(150))));
    let (soft, strong) = (ink.tint(600, grey(250)), thin(ink.tint(400, grey(350))));
    // The stripes of the one in greys are filled.
    let stripe = if ink.is_plain() { filled(grey(150)) } else { PartLook::default() };
    let black = PartLook { font: Some(WHITE), ..filled(BLACK) };
    let mut parts = filters(&framed(filled(body), rail, thin(BLACK), rail));
    parts.iter_mut().for_each(|(_, look)| *look = ruled(look.clone(), thin(BLACK)));
    if ink.is_plain() {
        parts.push((FirstColumnStripe, railed(stripe.clone(), thin(soft))));
    }
    parts.extend([
        (WholeTable, PartLook { inner_v: rail, ..railed(filled(body), rail) }),
        (FirstRowStripe, ruled(stripe, thin(soft))),
        (HeaderRow, black.clone()),
        (FirstSubtotalColumn, PartLook { font: Some(BLACK), top: strong, ..railed(filled(soft), strong) }),
        (FirstSubtotalRow, PartLook { bottom: thin(soft), ..bold(BLACK) }),
        (SecondSubtotalRow, bold(grey(500))),
        (FirstRowSubheading, bold(BLACK)),
        (SecondRowSubheading, bold(grey(500))),
        (ThirdRowSubheading, bold(BLACK)),
        (GrandTotalRow, black),
    ]);
    parts
}

/// Medium 22 to 28: a pale body with white lines between its columns, and stronger labels.
fn medium_tiled(ink: Ink) -> Parts {
    let (text, soft) = (ink.tint(-250, grey(500)), ink.tint(600, grey(250)));
    let labels = PartLook { bold: Some(true), ..filled(soft) };
    vec![
        (WholeTable, PartLook { font: Some(text), inner_v: thin(WHITE), ..filled(ink.pale()) }),
        (FilterLabels, plate(text, soft)),
        (FilterValues, PartLook { font: Some(text), ..filled(ink.pale()) }),
        (SecondColumnStripe, filled(soft)),
        (SecondRowStripe, filled(soft)),
        (FirstColumn, labels),
        (HeaderRow, PartLook { bold: Some(true), bottom: thin(WHITE), ..Default::default() }),
        (FirstSubtotalRow, bold(BLACK)),
        (SecondSubtotalRow, bold(BLACK)),
        (FirstRowSubheading, bold(BLACK)),
        (GrandTotalRow, PartLook { bold: Some(true), ..Default::default() }),
    ]
}

/// Dark 1 to 7: a filled body between dark headers and a dark grand total.
fn dark_banded(ink: Ink) -> Parts {
    let dark = ink.tint(-500, grey(500));
    let (pale, soft) = (thin(ink.pale()), ink.tint(400, grey(350)));
    let head = plate(WHITE, dark);
    let under = if ink.is_plain() { NONE } else { thin(ink.full()) };
    vec![
        (WholeTable, PartLook { inner_h: pale, ..filled(ink.tint(600, grey(250))) }),
        (FilterLabels, head.clone()),
        (FilterValues, PartLook { font: Some(WHITE), ..filled(dark) }),
        (SecondColumnStripe, railed(PartLook::default(), pale)),
        (SecondRowStripe, filled(soft)),
        (HeaderRow, PartLook { inner_h: thin(dark), bottom: under, ..head.clone() }),
        (FirstSubtotalRow, PartLook { bottom: if ink.is_plain() { thin(soft) } else { NONE }, ..bold(BLACK) }),
        (FirstRowSubheading, ruled(plate(BLACK, ink.pale()), thin(soft))),
        (SecondRowSubheading, bold(BLACK)),
        (GrandTotalRow, head),
    ]
}

/// Dark 8 to 14: a pale body in a box, between black headers and a black grand total.
fn dark_boxed(ink: Ink) -> Parts {
    let (edge, soft, head) = (medium(grey(500)), ink.tint(600, grey(250)), plate(WHITE, COAL));
    let over = PartLook { top: medium(ink.tint(800, grey(250))), ..Default::default() };
    let mut parts = filters(&framed(filled(ink.pale()), edge, edge, edge));
    parts.extend([
        (WholeTable, framed(filled(ink.pale()), edge, NONE, NONE)),
        (FirstColumnStripe, railed(PartLook::default(), thin(ink.tint(400, DIM)))),
        (SecondRowStripe, ruled(PartLook::default(), thin(soft))),
        (HeaderRow, head.clone()),
        (FirstSubtotalRow, plate(BLACK, soft)),
        (SecondColumnSubheading, over.clone()),
        (ThirdColumnSubheading, over),
        (FirstRowSubheading, PartLook { bottom: medium(ink.pale()), ..plate(BLACK, soft) }),
        (SecondRowSubheading, bold(BLACK)),
        (GrandTotalRow, head),
    ]);
    parts
}

/// Dark 15 to 21: a full body between black headers and a black grand total.
fn dark_full(ink: Ink) -> Parts {
    let (body, text, deep) = (ink.tint(0, DIM), ink.tint(800, grey(150)), ink.tint(-250, grey(500)));
    let (rail, head) = (thin(ink.tint(400, grey(350))), plate(WHITE, BLACK));
    // As it is: the line under the outer items of the one in greys is of the first accent.
    let under = if ink.is_plain() { thin(Color::Theme(4, 800)) } else { NONE };
    vec![
        (WholeTable, PartLook { font: Some(text), ..filled(body) }),
        (FilterLabels, plate(WHITE, body)),
        (FilterValues, PartLook { font: Some(text), ..filled(body) }),
        (FirstColumnStripe, railed(PartLook::default(), thin(ink.tint(400, grey(250))))),
        (FirstRowStripe, ruled(PartLook::default(), rail)),
        (HeaderRow, head.clone()),
        (FirstSubtotalColumn, framed(filled(deep), rail, NONE, NONE)),
        (FirstSubtotalRow, bold(WHITE)),
        (FirstColumnSubheading, PartLook { bottom: rail, ..Default::default() }),
        (FirstRowSubheading, PartLook { bottom: under, ..plate(WHITE, deep) }),
        (SecondRowSubheading, bold(WHITE)),
        (GrandTotalRow, head),
    ]
}

/// Dark 22 to 28: a full body with white lines between its columns, and darker labels.
fn dark_tiled(ink: Ink) -> Parts {
    let (body, text, deep) = (ink.tint(0, grey(500)), ink.tint(800, grey(150)), ink.tint(-250, grey(500)));
    let (stripe, edge) = (filled(ink.tint(400, DIM)), medium(WHITE));
    vec![
        (WholeTable, PartLook { font: Some(text), inner_v: thin(WHITE), ..filled(body) }),
        (FilterLabels, PartLook { font: Some(text), ..filled(deep) }),
        (FilterValues, PartLook { font: Some(text), ..filled(body) }),
        (SecondColumnStripe, stripe.clone()),
        (SecondRowStripe, stripe),
        (FirstColumn, filled(deep)),
        (HeaderRow, PartLook { bottom: edge, ..filled(deep) }),
        (FirstHeaderCell, bold(WHITE)),
        (FirstSubtotalRow, PartLook { bold: ink.is_plain().then_some(true), ..Default::default() }),
        (SecondSubtotalRow, bold(if ink.is_plain() { BLACK } else { WHITE })),
        (FirstRowSubheading, bold(WHITE)),
        (SecondRowSubheading, bold(WHITE)),
        (GrandTotalRow, PartLook { top: edge, ..bold(WHITE) }),
    ]
}
