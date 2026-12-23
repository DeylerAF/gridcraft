//! Sparklines written to ODS: the `calcext:sparkline-groups` block of a sheet, the way LibreOffice
//! writes it, read back by the reader in the parent module. A sparkline whose data is one range of
//! cells (on this sheet or another) is written; one that plots a formula, or a range across sheets,
//! is left out and named in the losses, and so are the dates of a group with a date axis.

use std::collections::BTreeMap;

use craft_xml::esc_attr;
use gridcraft_core::CellRef;
use gridcraft_formula::{Expr, RefKind, Reference, SheetSel};
use gridcraft_model::{Color, Sheet, Sparkline, SparklineAxis, SparklineColors, SparklineEmpty, SparklineKind, Theme, Workbook};

use super::Ctx;
use super::formula::push_sheet;

/// The `calcext:sparkline-groups` of a sheet, or nothing when it has no sparkline the file can hold.
/// Members of one group share its settings, which are written with the group's first member.
pub(super) fn sheet_block(ctx: &mut Ctx, sheet: &Sheet) -> String {
    if sheet.sparklines.is_empty() {
        return String::new();
    }
    let mut groups: BTreeMap<usize, Vec<&Sparkline>> = BTreeMap::new();
    for member in &sheet.sparklines {
        if let Some(settings) = member.group {
            groups.entry(settings.id).or_default().push(member);
        }
    }
    // A group is written where its first member occurs, and a sparkline without a group is a group of its own.
    let mut out = String::new();
    for member in &sheet.sparklines {
        match member.group {
            Some(settings) => {
                if let Some(members) = groups.remove(&settings.id) {
                    out.push_str(&group(ctx, sheet, member, &members));
                }
            }
            None => out.push_str(&group(ctx, sheet, member, &[member])),
        }
    }
    if out.is_empty() { String::new() } else { format!("<calcext:sparkline-groups>{out}</calcext:sparkline-groups>") }
}

/// One `calcext:sparkline-group` with its members, or nothing when none of its members can be written.
fn group(ctx: &mut Ctx, sheet: &Sheet, first: &Sparkline, members: &[&Sparkline]) -> String {
    let mut plotted = String::new();
    for member in members {
        match data_range(ctx.wb, sheet, &member.source) {
            Some(range) => plotted.push_str(&format!(
                "<calcext:sparkline calcext:cell-address=\"{}.{}\" calcext:data-range=\"{}\"/>",
                esc_attr(&push_sheet_name(&sheet.name)),
                member.cell.a1(),
                esc_attr(&range)
            )),
            None => {
                ctx.losses.features.insert("sparklines whose data is not one range of cells");
            }
        }
    }
    if plotted.is_empty() {
        return String::new();
    }
    let kind = match first.kind {
        SparklineKind::Line => "line",
        SparklineKind::Column => "column",
        SparklineKind::WinLoss => "stacked",
    };
    // LibreOffice writes one identifier for every group, and so does the reader's file (it is not read back).
    let look = first.looks();
    let mut attrs =
        format!(" calcext:id=\"{{00000000-0000-0000-0000-000000000000}}\" calcext:type=\"{kind}\" calcext:line-width=\"{}pt\"", look.line_weight());
    if look.dates.is_some() {
        ctx.losses.features.insert("date axes of sparklines");
    }
    let empty = match first.group {
        Some(settings) => settings.empty.map(empty_name),
        // A group without settings is written as the XLSX writer writes one: empty cells are gaps.
        None => Some("gap"),
    };
    if let Some(empty) = empty {
        attrs.push_str(&format!(" calcext:display-empty-cells-as=\"{empty}\""));
    }
    if let Some(settings) = first.group {
        attrs.push_str(&axis_attrs("min", settings.minimum));
        attrs.push_str(&axis_attrs("max", settings.maximum));
        if let Some(hidden) = settings.display_hidden {
            attrs.push_str(&format!(" calcext:display-hidden=\"{hidden}\""));
        }
    }
    let flags = [
        ("markers", first.markers),
        ("high", look.high),
        ("low", look.low),
        ("first", look.first),
        ("last", look.last),
        ("negative", look.negative),
        ("display-x-axis", look.axis),
        ("right-to-left", look.right_to_left),
    ];
    for (name, _) in flags.into_iter().filter(|(_, on)| *on) {
        attrs.push_str(&format!(" calcext:{name}=\"true\""));
    }
    let mut complex = String::new();
    for (part, color) in colours(first, &look.colors) {
        let (stated, named) = colour(part, &color, &ctx.wb.theme);
        attrs.push_str(&stated);
        complex.push_str(&named);
    }
    format!("<calcext:sparkline-group{attrs}>{complex}<calcext:sparklines>{plotted}</calcext:sparklines></calcext:sparkline-group>")
}

/// The colours of a group in LibreOffice's order, all of them: where one is left out LibreOffice takes
/// the one of the group before. One that is not told is the one it is drawn in here.
fn colours(first: &Sparkline, colors: &SparklineColors) -> [(&'static str, Color); 8] {
    let series = if first.color == Color::Auto { SparklineColors::SERIES } else { first.color };
    let set_off = |told: Option<Color>| told.unwrap_or(SparklineColors::SET_OFF);
    [
        ("series", series),
        ("negative", set_off(colors.negative)),
        ("axis", colors.axis.unwrap_or(SparklineColors::AXIS)),
        ("markers", colors.markers.unwrap_or(series)),
        ("first", set_off(colors.first)),
        ("last", set_off(colors.last)),
        ("high", set_off(colors.high)),
        ("low", set_off(colors.low)),
    ]
}

/// One colour of a group: its RGB value as an attribute, and the colour of the theme it is as a child.
fn colour(part: &str, color: &Color, theme: &Theme) -> (String, String) {
    let Some(hex) = color.hex(theme) else { return Default::default() };
    let stated = format!(" calcext:color-{part}=\"{}\"", hex.to_ascii_lowercase());
    let Color::Theme(index, tint) = *color else { return (stated, String::new()) };
    let Some(name) = theme_name(index) else { return (stated, String::new()) };
    // a part of its own light, and where it is lighter the rest up to white
    let tint = i32::from(tint.clamp(-1000, 1000)) * 10;
    let change = |kind: &str, value: i32| format!("<loext:transformation loext:type=\"{kind}\" loext:value=\"{value}\"/>");
    let changes = match tint {
        0 => String::new(),
        ..0 => change("lummod", 10_000 + tint),
        _ => change("lummod", 10_000 - tint) + &change("lumoff", tint),
    };
    let named = format!("<calcext:sparkline-{part}-complex-color loext:theme-type=\"{name}\" loext:color-type=\"theme\"");
    (stated, if changes.is_empty() { named + "/>" } else { format!("{named}>{changes}</calcext:sparkline-{part}-complex-color>") })
}

/// The `min` or `max` axis attributes: the axis type, and the fixed value of a custom axis when it has one.
fn axis_attrs(side: &str, axis: Option<SparklineAxis>) -> String {
    match axis {
        None => String::new(),
        Some(SparklineAxis::Individual) => format!(" calcext:{side}-axis-type=\"individual\""),
        Some(SparklineAxis::Group) => format!(" calcext:{side}-axis-type=\"group\""),
        Some(SparklineAxis::Custom(value)) => {
            let mut out = format!(" calcext:{side}-axis-type=\"custom\"");
            if let Some(v) = value.filter(|v| v.is_finite()) {
                out.push_str(&format!(" calcext:manual-{side}=\"{v}\""));
            }
            out
        }
    }
}

/// The name LibreOffice gives an empty-cell display.
fn empty_name(empty: SparklineEmpty) -> &'static str {
    match empty {
        SparklineEmpty::Gap => "gap",
        SparklineEmpty::Zero => "zero",
        SparklineEmpty::Span => "span",
    }
}

/// The theme colour name of a model theme index (the reader's `theme_index`), when there is one.
fn theme_name(index: u8) -> Option<&'static str> {
    Some(match index {
        0 => "lt1",
        1 => "dk1",
        2 => "lt2",
        3 => "dk2",
        4 => "accent1",
        5 => "accent2",
        6 => "accent3",
        7 => "accent4",
        8 => "accent5",
        9 => "accent6",
        10 => "hlink",
        11 => "folHlink",
        _ => return None,
    })
}

/// A sheet name as a cell address of the document names it: a bare word, or quoted.
fn push_sheet_name(name: &str) -> String {
    let mut out = String::new();
    push_sheet(&mut out, name);
    out
}

/// The data of a sparkline in the document's spelling (`Sheet.A1:Sheet.E1`), when its source is one
/// range of cells on a sheet of the workbook. A source written without a sheet plots the sparkline's
/// own sheet. `None` for a formula, a range across sheets, or a sheet the workbook does not have.
fn data_range(wb: &Workbook, sheet: &Sheet, source: &str) -> Option<String> {
    let expr = gridcraft_formula::parse(source.trim().trim_start_matches('=')).ok()?;
    let Expr::Ref(Reference { sheet: which, kind }) = expr else { return None };
    let name = match which {
        SheetSel::Current => sheet.name.as_str(),
        SheetSel::Named(name) => wb.sheets.iter().find(|s| s.name.eq_ignore_ascii_case(&name))?.name.as_str(),
        SheetSel::Span(..) => return None,
    };
    let at = push_sheet_name(name);
    match kind {
        RefKind::Cell(a) => Some(format!("{at}.{}", CellRef::new(a.row, a.col).a1())),
        RefKind::Range(a, b) => Some(format!("{at}.{}:{at}.{}", CellRef::new(a.row, a.col).a1(), CellRef::new(b.row, b.col).a1())),
        RefKind::Rows(..) | RefKind::Cols(..) => None,
    }
}
