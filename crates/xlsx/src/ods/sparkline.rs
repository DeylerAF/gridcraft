//! Sparklines of ODS files: the `calcext:sparkline-groups` block of a sheet, read as the model's
//! sparklines. LibreOffice writes one `calcext:sparkline-group` for each group, and its members are
//! `calcext:sparkline` elements that name the cell they sit in and the range they plot.
//!
//! The model keeps a group's type, series colour, markers, axes, empty cells and hidden data. Its
//! other settings (line width, the colours of negative, axis, marker and extreme points, the
//! first, last, high and low flags, date axis, right to left) have no place in the model yet: a
//! group that states one is counted in `sparkline_settings` and the setting is left out.

use craft_odf::units;
use craft_xml::El;
use gridcraft_core::CellRef;
use gridcraft_model::{Color, Sparkline, SparklineAxis, SparklineEmpty, SparklineGroup, SparklineKind};

use super::SheetMap;
use super::cell::{Budget, Counts};
use super::formula;
use super::validation::base_cell;
use super::xml::attr;
use crate::IoError;

/// The most sparklines one file keeps, over all sheets; the rest are counted and not read.
pub(super) const MAX_SPARKLINES: u64 = 100_000;

/// The line width LibreOffice states for a group that does not change it.
const DEFAULT_LINE_WIDTH: &str = "0.75pt";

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
    let color = series_colour(el)?;
    let markers = attr(el, "calcext:markers")? == Some("true");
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
                    out.push(Sparkline { cell, source, kind, color, markers, group: Some(group) });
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
    if settings_not_kept(el) {
        counts.sparkline_settings += 1;
    }
    Ok(())
}

/// The series colour: the theme colour LibreOffice names when it has one, else its RGB value; a
/// group with neither has the automatic colour.
fn series_colour(el: &El) -> Result<Color, IoError> {
    if let Some(theme) = el.child("calcext:sparkline-series-complex-color").and_then(|c| c.attr("loext:theme-type")).and_then(theme_index) {
        return Ok(Color::Theme(theme, 0));
    }
    Ok(attr(el, "calcext:color-series")?.and_then(units::rgb).map_or(Color::Auto, Color::Rgb))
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

/// Whether a group states a setting the model does not hold: any colour but the series colour, a
/// line width other than the default, a flag that is on, or a complex colour other than the series'.
fn settings_not_kept(el: &El) -> bool {
    const COLOURS: [&str; 7] = [
        "calcext:color-negative",
        "calcext:color-axis",
        "calcext:color-markers",
        "calcext:color-first",
        "calcext:color-last",
        "calcext:color-high",
        "calcext:color-low",
    ];
    const FLAGS: [&str; 7] =
        ["calcext:negative", "calcext:first", "calcext:last", "calcext:high", "calcext:low", "calcext:date-axis", "calcext:right-to-left"];
    let attr_of = |name: &str| el.attr(name);
    let width = attr_of("calcext:line-width").is_some_and(|w| w != DEFAULT_LINE_WIDTH);
    width
        || COLOURS.iter().any(|name| attr_of(name).is_some())
        || FLAGS.iter().any(|name| attr_of(name) == Some("true"))
        || el.elements().any(|c| c.name.ends_with("-complex-color") && c.name != "calcext:sparkline-series-complex-color")
}
