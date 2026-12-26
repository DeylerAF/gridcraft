//! `chart.setAxis`: how an axis of a chart stands, what Excel asks for in Format Axis.

use gridcraft_model::{AxisCrosses, AxisLabels, AxisMarks, AxisUnit, Chart, ChartAxis, ChartKind};
use gridcraft_numfmt::NumberFormat;

use super::chart::with_chart;
use super::{Json, Result, Session, bad, bool_param, str_param};

const CMD: &str = "chart.setAxis";
const LABELS: [(&str, AxisLabels); 4] =
    [("low", AxisLabels::Low), ("nextTo", AxisLabels::NextTo), ("high", AxisLabels::High), ("none", AxisLabels::None)];
const MARKS: [(&str, AxisMarks); 4] = [("none", AxisMarks::None), ("in", AxisMarks::In), ("out", AxisMarks::Out), ("cross", AxisMarks::Cross)];
const CROSSES: [(&str, AxisCrosses); 3] = [("auto", AxisCrosses::Auto), ("min", AxisCrosses::Min), ("max", AxisCrosses::Max)];

/// The number under `key`: none where nothing is said of it, and `Some(None)` where `null` takes away the one there is.
fn number(p: &Json, key: &str) -> Result<Option<Option<f64>>> {
    match p.get(key) {
        None => Ok(None),
        Some(Json::Null) => Ok(Some(None)),
        Some(value) => match value.as_f64().filter(|value| value.abs() <= ChartAxis::MAX_ABS) {
            Some(value) => Ok(Some(Some(value))),
            None => Err(bad(CMD, format!("`{key}` must be a number of at most 1E+300, or null for the automatic one"))),
        },
    }
}

/// The step under `key`, which is above zero.
fn step(p: &Json, key: &str) -> Result<Option<Option<f64>>> {
    match number(p, key)? {
        Some(Some(value)) if value <= 0.0 => Err(bad(CMD, format!("`{key}` must be above zero"))),
        value => Ok(value),
    }
}

fn named<T: Copy>(name: &str, key: &str, names: &[(&str, T)]) -> Result<T> {
    names.iter().find(|(known, _)| *known == name).map(|(_, value)| *value).ok_or_else(|| {
        let names: Vec<&str> = names.iter().map(|(known, _)| *known).collect();
        bad(CMD, format!("`{key}` must be one of {}", names.join(", ")))
    })
}

/// How its line, its marks and its labels look.
fn look(axis: &mut ChartAxis, p: &Json) -> Result<()> {
    if let Some(shown) = bool_param(p, "shown") {
        axis.hidden = !shown;
    }
    if let Some(line) = p.get("line") {
        axis.line = line.as_bool();
    }
    if let Some(name) = str_param(p, "labels") {
        axis.labels = named(name, "labels", &LABELS)?;
    }
    if let Some(name) = str_param(p, "marks") {
        axis.marks = named(name, "marks", &MARKS)?;
    }
    if let Some(name) = str_param(p, "minorMarks") {
        axis.minor_marks = named(name, "minorMarks", &MARKS)?;
    }
    if let Some(format) = p.get("numberFormat") {
        axis.number_format = format.as_str().filter(|format| !format.trim().is_empty()).map(str::to_string);
        if axis.number_format.as_deref().is_some_and(|code| !NumberFormat::is_valid(code)) {
            return Err(bad(CMD, crate::cmd::format::NO_CODE));
        }
    }
    if let Some(every) = p.get("labelEvery") {
        axis.label_every = match every {
            Json::Null => None,
            every => match every.as_u64().and_then(|every| u32::try_from(every).ok()).filter(|every| *every > 0) {
                Some(every) => Some(every),
                None => return Err(bad(CMD, "`labelEvery` must be a count, or null for as many as there is room for")),
            },
        };
    }
    unit(axis, p)
}

/// The factor of a unit by its name or its number; none for no unit.
fn factor(wanted: &Json) -> Result<Option<f64>> {
    let found = match wanted {
        Json::Null => return Ok(None),
        Json::String(name) if name == "none" => return Ok(None),
        Json::String(name) => AxisUnit::NAMED.iter().find(|(_, known)| known == name).map(|(factor, _)| *factor),
        wanted => wanted.as_f64().filter(|factor| *factor > 0.0 && *factor <= ChartAxis::MAX_ABS),
    };
    found.map(Some).ok_or_else(|| {
        let names = AxisUnit::NAMED.map(|(_, name)| name).join(", ");
        bad(CMD, format!("`unit` must be none, {names} or a number above zero"))
    })
}

/// How many of the numbers one on its labels stands for, and what is written of it.
fn unit(axis: &mut ChartAxis, p: &Json) -> Result<()> {
    if let Some(wanted) = p.get("unit") {
        let factor = factor(wanted)?;
        // Its name is beside the axis until something else is said.
        let label = axis.unit.take().map_or(Some(String::new()), |unit| unit.label);
        axis.unit = factor.map(|factor| AxisUnit { factor, label });
    }
    let Some(label) = p.get("unitLabel") else { return Ok(()) };
    let label = match label {
        Json::String(text) => Some(text.trim().to_string()),
        label => label.as_bool().unwrap_or(false).then(String::new),
    };
    match (&mut axis.unit, label) {
        (Some(unit), label) => unit.label = label,
        (None, None) => {}
        (None, Some(_)) => return Err(bad(CMD, "`unitLabel` needs a `unit`")),
    }
    Ok(())
}

/// Which values it shows, and in which steps.
fn scale(axis: &mut ChartAxis, p: &Json) -> Result<()> {
    if let Some(base) = number(p, "logBase")? {
        axis.log_base = base;
        if base.is_some() && axis.log().is_none() {
            return Err(bad(CMD, "`logBase` must be from 2 to 1000"));
        }
    }
    for (key, bound) in [("min", &mut axis.min), ("max", &mut axis.max)] {
        *bound = number(p, key)?.unwrap_or(*bound);
    }
    for (key, value) in [("major", &mut axis.major), ("minor", &mut axis.minor)] {
        *value = step(p, key)?.unwrap_or(*value);
    }
    if axis.log().is_some() {
        for (key, bound) in [("min", &mut axis.min), ("max", &mut axis.max)] {
            if bound.is_some_and(|bound| bound <= 0.0) {
                // One that was there before the logarithm goes back to the automatic one.
                if p.get(key).is_some() {
                    return Err(bad(CMD, format!("`{key}` must be above zero on a logarithmic axis")));
                }
                *bound = None;
            }
        }
    }
    match (axis.min, axis.max) {
        (Some(min), Some(max)) if min >= max => Err(bad(CMD, "`min` must be below `max`")),
        _ => Ok(()),
    }
}

/// Where it stands, which way it goes, and the lines of the grid.
fn place(axis: &mut ChartAxis, p: &Json) -> Result<()> {
    axis.reversed = bool_param(p, "reversed").unwrap_or(axis.reversed);
    axis.on_marks = bool_param(p, "onMarks").unwrap_or(axis.on_marks);
    axis.minor_grid = bool_param(p, "minorGrid").unwrap_or(axis.minor_grid);
    axis.grid = bool_param(p, "grid").unwrap_or(axis.grid);
    axis.crosses = match p.get("crosses") {
        None => axis.crosses,
        Some(Json::String(name)) => named(name, "crosses", &CROSSES)?,
        Some(at) => match at.as_f64().filter(|at| at.abs() <= ChartAxis::MAX_ABS) {
            Some(at) => AxisCrosses::At(at),
            None => return Err(bad(CMD, "`crosses` must be auto, min, max or a value of the other axis")),
        },
    };
    Ok(())
}

fn has_axes(chart: &Chart) -> bool {
    use ChartKind::{Doughnut, Funnel, Pie, Sunburst, Treemap};
    !matches!(chart.kind, Pie | Doughnut | Treemap | Sunburst | Funnel)
}

/// Refuses what an axis cannot have: one of values has no categories to put on its marks or to leave out, and one of categories
/// has no scale.
fn fits(chart: &Chart, which: &str, p: &Json) -> Result<()> {
    let of_values = which != "x" || matches!(chart.kind, ChartKind::Scatter | ChartKind::ScatterLines | ChartKind::Bubble);
    let (others, kind): (&[&str], _) = if of_values {
        (&["onMarks", "labelEvery"], "values, not categories")
    } else {
        (&["min", "max", "major", "minor", "logBase", "unit", "unitLabel"], "categories, not values")
    };
    let nothing = |value: &Json| matches!(value, Json::Null | Json::Bool(false)) || value.as_str() == Some("none");
    match others.iter().find(|key| p.get(**key).is_some_and(|value| !nothing(value))) {
        Some(key) => Err(bad(CMD, format!("this axis has {kind}: no `{key}`"))),
        None => Ok(()),
    }
}

pub(super) fn set_axis(s: &mut Session, p: &Json) -> Result<Json> {
    let which = str_param(p, "axis").unwrap_or("y").to_string();
    with_chart(s, p, |chart| {
        if !has_axes(chart) {
            return Err(bad(CMD, "this chart has no axes"));
        }
        let of = match which.as_str() {
            "x" => &chart.axes.x,
            "y" => &chart.axes.y,
            "y2" if chart.series.iter().any(|series| series.secondary) => &chart.axes.y2,
            "y2" => return Err(bad(CMD, "no series of this chart is on the second axis")),
            _ => return Err(bad(CMD, "`axis` must be x, y or y2")),
        };
        fits(chart, &which, p)?;
        // Changed as a whole or not at all.
        let mut axis = of.clone();
        look(&mut axis, p)?;
        scale(&mut axis, p)?;
        place(&mut axis, p)?;
        match which.as_str() {
            "x" => chart.axes.x = axis,
            "y2" => chart.axes.y2 = axis,
            _ => {
                chart.gridlines = bool_param(p, "grid").unwrap_or(chart.gridlines);
                chart.axes.y = ChartAxis { grid: false, ..axis };
            }
        }
        Ok(())
    })
}
