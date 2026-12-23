//! Sparklines of ODS files: the `calcext:sparkline-groups` block of a sheet, read as the model's
//! sparklines. LibreOffice writes one `calcext:sparkline-group` for each group, and its members are
//! `calcext:sparkline` elements that name the cell they sit in and the range they plot.
//!
//! The one setting that is left out is the date axis: the file says that a group has one, but not
//! where its dates are. Such a group is counted in `sparkline_settings`.

use craft_odf::units;
use craft_xml::El;
use gridcraft_core::CellRef;
use gridcraft_model::{Color, Sparkline, SparklineAxis, SparklineColors, SparklineEmpty, SparklineGroup, SparklineKind, SparklineLook, Theme};

use super::SheetMap;
use super::cell::{Budget, Counts};
use super::formula;
use super::validation::base_cell;
use super::xml::attr;
use crate::IoError;

/// The most sparklines one file keeps, over all sheets; the rest are counted and not read.
pub(super) const MAX_SPARKLINES: u64 = 100_000;

/// Reads the sparkline groups of one `calcext:sparkline-groups` element into `out`, the sheet's
/// sparklines so far. A member that cannot be read is counted in `counts.unread_sparklines`.
pub(super) fn read_block(el: &El, out: &mut Vec<Sparkline>, sheets: &SheetMap, budget: &mut Budget, counts: &mut Counts) -> Result<(), IoError> {
    for group in el.elements() {
        if group.name == "calcext:sparkline-group" {
            read_group(group, out, sheets, budget, counts)?;
        } else {
            counts.unread_sparklines += 1;
        }
    }
    Ok(())
}

/// One `calcext:sparkline-group`: its settings, and each of its members as a sparkline. A group whose
/// one member keeps the default settings is a sparkline without a group, as the XLSX reader reads it.
fn read_group(el: &El, out: &mut Vec<Sparkline>, sheets: &SheetMap, budget: &mut Budget, counts: &mut Counts) -> Result<(), IoError> {
    let kind = match attr(el, "calcext:type")? {
        Some("column") => SparklineKind::Column,
        Some("stacked") => SparklineKind::WinLoss,
        _ => SparklineKind::Line,
    };
    let theme = Theme::default();
    let color = colour(el, "series", &theme)?.unwrap_or(Color::Auto);
    let markers = is_on(el, "calcext:markers")?;
    let look = look(el, &theme, (markers, color))?.told(kind);
    let minimum = axis(el, "calcext:min-axis-type", "calcext:manual-min")?;
    let maximum = axis(el, "calcext:max-axis-type", "calcext:manual-max")?;
    let empty = match attr(el, "calcext:display-empty-cells-as")? {
        Some("gap") => Some(SparklineEmpty::Gap),
        Some("zero") => Some(SparklineEmpty::Zero),
        Some("span") => Some(SparklineEmpty::Span),
        _ => None,
    };
    let display_hidden = match attr(el, "calcext:display-hidden")? {
        Some("true") => Some(true),
        Some("false") => Some(false),
        _ => None,
    };
    let start = out.len();
    let mut members = 0;
    for block in el.elements().filter(|e| e.name == "calcext:sparklines") {
        for member in block.elements() {
            let read = match member.name.as_str() {
                "calcext:sparkline" => member_of(member, sheets)?,
                _ => None,
            };
            match read {
                Some((cell, source)) if budget.sparklines < MAX_SPARKLINES => {
                    budget.sparklines += 1;
                    members += 1;
                    let group = SparklineGroup { id: start, minimum, maximum, empty, display_hidden };
                    out.push(Sparkline { cell, source, kind, color, markers, group: Some(group), look: look.clone() });
                }
                _ => counts.unread_sparklines += 1,
            }
        }
    }
    if members == 0 {
        return Ok(());
    }
    if members == 1
        && minimum.is_none()
        && maximum.is_none()
        && empty == Some(SparklineEmpty::Gap)
        && display_hidden.is_none()
        && let Some(only) = out.get_mut(start)
    {
        only.group = None;
    }
    if is_on(el, "calcext:date-axis")? {
        counts.sparkline_settings += 1;
    }
    Ok(())
}

fn is_on(el: &El, name: &str) -> Result<bool, IoError> {
    Ok(attr(el, name)? == Some("true"))
}

/// How a group draws its members besides its type, the colour of its series and its markers.
fn look(el: &El, theme: &Theme, (markers, series): (bool, Color)) -> Result<SparklineLook, IoError> {
    let weight = attr(el, "calcext:line-width")?.and_then(units::length_pt).filter(|pt| (0.0..=SparklineLook::MAX_WEIGHT).contains(pt));
    let mut look = SparklineLook {
        weight: weight.unwrap_or(SparklineLook::WEIGHT),
        high: is_on(el, "calcext:high")?,
        low: is_on(el, "calcext:low")?,
        first: is_on(el, "calcext:first")?,
        last: is_on(el, "calcext:last")?,
        negative: is_on(el, "calcext:negative")?,
        axis: is_on(el, "calcext:display-x-axis")?,
        right_to_left: is_on(el, "calcext:right-to-left")?,
        dates: None,
        colors: SparklineColors::default(),
    };
    // the file has all the colours: of what is not shown only one that says something is taken
    let told = |part: &str, on: bool, untold: Color| -> Result<Option<Color>, IoError> {
        Ok(colour(el, part, theme)?.filter(|color| on || *color != untold))
    };
    look.colors = SparklineColors {
        high: told("high", look.high, SparklineColors::SET_OFF)?,
        low: told("low", look.low, SparklineColors::SET_OFF)?,
        first: told("first", look.first, SparklineColors::SET_OFF)?,
        last: told("last", look.last, SparklineColors::SET_OFF)?,
        negative: told("negative", look.negative, SparklineColors::SET_OFF)?,
        axis: told("axis", look.axis, SparklineColors::AXIS)?,
        markers: told("markers", markers, if series == Color::Auto { SparklineColors::SERIES } else { series })?,
    };
    Ok(look)
}

/// The colour of `part` of a group. LibreOffice writes its RGB value, and beside it the colour of the
/// theme it is, which is taken where it looks the same in the theme the workbook will have. (It
/// writes white for one whose theme it did not find.)
fn colour(el: &El, part: &str, theme: &Theme) -> Result<Option<Color>, IoError> {
    let stated = attr(el, &format!("calcext:color-{part}"))?.and_then(units::rgb);
    let named = el.child(&format!("calcext:sparkline-{part}-complex-color")).and_then(theme_colour).filter(|named| {
        let near = |rgb: u32| {
            let [r, g, b] = named.resolve(theme).unwrap_or_default();
            [(r, 16), (g, 8), (b, 0)].iter().all(|(level, shift)| level.abs_diff((rgb >> shift) as u8) <= 2)
        };
        stated.is_none_or(|rgb| rgb == 0xFF_FFFF || near(rgb))
    });
    Ok(named.or(stated.map(Color::Rgb)))
}

/// The colour of a theme that a complex colour names, lighter or darker as its transformations say.
fn theme_colour(el: &El) -> Option<Color> {
    let index = theme_index(el.attr("loext:theme-type")?)?;
    let (mut scale, mut offset) = (10_000, 0);
    for change in el.children("loext:transformation") {
        let value = change.attr("loext:value")?.parse::<i16>().ok().filter(|value| (0..=10_000).contains(value))?;
        match change.attr("loext:type")? {
            "lummod" => scale = value,
            "lumoff" => offset = value,
            _ => return None,
        }
    }
    // darker is a part of its own light, and lighter is that and the rest up to white
    let tint = if offset == 0 { scale - 10_000 } else { offset };
    (offset == 0 || scale + offset == 10_000).then_some(Color::Theme(index, tint / 10))
}

/// The model's theme index of a theme colour name (`accent1` is 4, as the model counts them).
fn theme_index(name: &str) -> Option<u8> {
    Some(match name {
        "lt1" => 0,
        "dk1" => 1,
        "lt2" => 2,
        "dk2" => 3,
        "accent1" => 4,
        "accent2" => 5,
        "accent3" => 6,
        "accent4" => 7,
        "accent5" => 8,
        "accent6" => 9,
        "hlink" => 10,
        "folHlink" => 11,
        _ => return None,
    })
}

/// A minimum or maximum axis: automatic per sparkline, shared by the group, or a fixed value. A fixed
/// value that is not a finite number is left out, and the axis is then fixed without one.
fn axis(el: &El, kind: &str, manual: &str) -> Result<Option<SparklineAxis>, IoError> {
    Ok(match attr(el, kind)? {
        Some("individual") => Some(SparklineAxis::Individual),
        Some("group") => Some(SparklineAxis::Group),
        Some("custom") => Some(SparklineAxis::Custom(attr(el, manual)?.and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite()))),
        _ => None,
    })
}

/// One member's cell and its data as the model's source text, which is the range in the engine's
/// spelling. `None` when the cell is not a cell or the data is not one range of cells.
fn member_of(el: &El, sheets: &SheetMap) -> Result<Option<(CellRef, String)>, IoError> {
    let Some(cell) = attr(el, "calcext:cell-address")?.and_then(base_cell) else { return Ok(None) };
    let Some(data) = attr(el, "calcext:data-range")? else { return Ok(None) };
    let Ok(expr) = formula::translate(&format!("of:=[{data}]"), sheets) else { return Ok(None) };
    if !matches!(expr, gridcraft_formula::Expr::Ref(_)) {
        return Ok(None);
    }
    Ok(Some((cell, gridcraft_formula::print(&expr))))
}
