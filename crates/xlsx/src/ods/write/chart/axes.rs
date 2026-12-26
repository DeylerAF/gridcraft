//! The axes of a chart object: where each one stands, what its labels, its marks and its scale are, its name and its grid. The file
//! has no base of a logarithm but ten and only the units with a name.

use craft_xml::esc_attr;
use gridcraft_model::{AxisCrosses, AxisLabels, AxisMarks, AxisUnit, Chart, ChartAxes, ChartAxis, ChartKind};

use super::{AXIS, Family, GRID, MINOR_GRID, Styles, styles_line};
use crate::ods::write::Losses;

/// What the axes of a chart are written with.
pub(super) struct Plot<'a> {
    pub(super) family: Family,
    /// The class of the chart, and the kinds of its series.
    pub(super) class: &'a str,
    pub(super) kinds: &'a [ChartKind],
    /// The properties of the labels.
    pub(super) label: &'a str,
    /// The cells of the categories.
    pub(super) categories: &'a str,
}

/// One of the axes to write.
struct One<'a> {
    axis: &'a ChartAxis,
    reversed: bool,
    /// More properties of its style.
    more: String,
    /// Whether it has a line when the model does not say it.
    line: bool,
    /// Whether it has lines of the grid at its labels.
    grid: bool,
}

/// The axes of a chart with their names and its grid.
pub(super) fn axes(styles: &mut Styles, chart: &Chart, plot: &Plot, losses: &mut Losses) -> String {
    let Plot { family, class, label, .. } = *plot;
    // Names that run up and down: those of the values, and in a chart of bars those of the categories.
    let (across, up) = if family.vertical { (90, 0) } else { (0, 90) };
    let x_title = styles.title(chart.x_title.as_deref(), 10, super::TEXT, across);
    let y_title = styles.title(chart.y_title.as_deref(), 10, super::TEXT, up);
    // Round charts go against the clock unless the axis they go along is reversed, and the first ring is the inner one unless
    // the other axis is.
    let made_here = ChartAxes::default();
    let clockwise = !chart.plotted.counterclockwise;
    let (all, x_reversed, y_reversed) = match class {
        "circle" => (&made_here, false, clockwise),
        "ring" => (&made_here, chart.plotted.first_in_front, clockwise),
        "radar" => (&chart.axes, clockwise, chart.axes.y.reversed),
        _ => (&chart.axes, chart.axes.x.reversed, chart.axes.y.reversed),
    };
    let numbers = matches!(class, "scatter" | "bubble");
    let bars = plot.kinds.iter().any(|kind| super::family(*kind).class == "bar");
    let between = matches!(class, "line" | "area") && !bars && !all.x.on_marks;
    let more = " text:line-break=\"true\" chart:label-arrangement=\"side-by-side\"";
    let x = One {
        axis: &all.x,
        reversed: x_reversed,
        more: format!("{more}{}", if between { " loext:major-origin=\"0.5\"" } else { "" }),
        line: true,
        grid: all.x.grid,
    };
    let kind = if family.stacked { ChartKind::ColumnStacked } else { ChartKind::ColumnClustered };
    let [first, second] = chart.bars.map(|bars| match (bars.gap(kind), bars.overlap(kind)) {
        (gap, 0) if !family.stacked => format!(" chart:gap-width=\"{gap}\""),
        (gap, overlap) => format!(" chart:gap-width=\"{gap}\" chart:overlap=\"{overlap}\""),
    });
    let y = One { axis: &all.y, reversed: y_reversed, more: first, line: numbers || class == "radar", grid: chart.gridlines };
    let categories = match plot.categories {
        "" => String::new(),
        cells => format!("<chart:categories table:cell-range-address=\"{}\"/>", esc_attr(cells)),
    };
    let mut xml = one(styles, "x", "primary-x", &x, label, &format!("{x_title}{categories}"), losses);
    xml.push_str(&one(styles, "y", "primary-y", &y, label, &y_title, losses));
    if chart.series.iter().any(|series| series.secondary) {
        let second = One { axis: &all.y2, reversed: all.y2.reversed, more: second, line: false, grid: all.y2.grid };
        let name = styles.title(chart.y2_title.as_deref(), 10, super::TEXT, up);
        xml.push_str(&one(styles, "y", "secondary-y", &second, label, &name, losses));
    }
    xml
}

fn one(styles: &mut Styles, dimension: &str, name: &str, one: &One, label: &str, inside: &str, losses: &mut Losses) -> String {
    let axis = one.axis;
    let line = if axis.line.unwrap_or(one.line) { styles_line(AXIS) } else { " draw:stroke=\"none\"".to_string() };
    let numbers = axis.number_format.as_deref().map(|code| styles.numbers.attr(code, losses));
    let props = format!("{}{} chart:link-data-style-to-source=\"{}\"", props(axis, one.reversed, losses), one.more, numbers.is_none());
    let style = styles.numbered(&props, &line, label, numbers.as_deref().unwrap_or_default());
    let mut grid = String::new();
    for (drawn, class, color) in [(one.grid, "major", GRID), (axis.minor_grid, "minor", MINOR_GRID)] {
        if drawn {
            grid.push_str(&format!("<chart:grid{} chart:class=\"{class}\"/>", styles.add("", &styles_line(color), "")));
        }
    }
    format!("<chart:axis chart:dimension=\"{dimension}\" chart:name=\"{name}\"{style}>{inside}{grid}</chart:axis>")
}

/// The properties of an axis: its scale, its labels and marks, and where it stands on the other one.
fn props(axis: &ChartAxis, reversed: bool, losses: &mut Losses) -> String {
    let mut xml = String::new();
    let mut say = |name: &str, value: &dyn std::fmt::Display| xml.push_str(&format!(" {name}=\"{value}\""));
    if axis.hidden {
        say("chart:visible", &false);
    }
    say("chart:display-label", &(axis.labels != AxisLabels::None));
    let log = axis.log();
    say("chart:logarithmic", &log.is_some());
    let (min, max) = axis.bounds();
    for (name, end) in [("chart:minimum", min), ("chart:maximum", max)] {
        if let Some(end) = end {
            say(name, &end);
        }
    }
    let step = match log {
        None => axis.major_step(),
        // So many powers of ten. One of another base has its labels at the powers of that.
        Some(base) => axis.major_step().filter(|step| *step > 1.0).or(Some(base).filter(|base| *base != 10.0)).map(f64::log10),
    };
    if let Some(step) = step {
        say("chart:interval-major", &step);
    }
    if log.is_some_and(|base| base != 10.0) {
        losses.features.insert("the bases of logarithmic axes (written as those of base 10)");
    }
    if let Some(minor) = axis.minor_step().filter(|_| log.is_none()) {
        // The file says how many of them are in the distance between two labels.
        let parts = step.map_or(0.0, |step| step / minor);
        let whole = parts.round().min(MAX_PARTS);
        if whole >= 1.0 {
            say("chart:interval-minor-divisor", &whole);
        }
        if whole < 1.0 || (parts / whole - 1.0).abs() > 1e-6 {
            losses.features.insert("small steps of chart axes that are not a whole part of the large ones");
        }
    }
    say("chart:reverse-direction", &reversed);
    for (marks, inner, outer) in [
        (axis.marks, "chart:tick-marks-major-inner", "chart:tick-marks-major-outer"),
        (axis.minor_marks, "chart:tick-marks-minor-inner", "chart:tick-marks-minor-outer"),
    ] {
        say(inner, &matches!(marks, AxisMarks::In | AxisMarks::Cross));
        say(outer, &matches!(marks, AxisMarks::Out | AxisMarks::Cross));
    }
    match axis.crosses {
        AxisCrosses::Min => say("chart:axis-position", &"start"),
        AxisCrosses::Max => say("chart:axis-position", &"end"),
        AxisCrosses::At(at) if at.is_finite() => say("chart:axis-position", &at),
        AxisCrosses::Auto | AxisCrosses::At(_) => say("chart:axis-position", &0),
    }
    match axis.labels {
        AxisLabels::Low => say("chart:axis-label-position", &"outside-start"),
        AxisLabels::High => say("chart:axis-label-position", &"outside-end"),
        AxisLabels::NextTo => say("chart:axis-label-position", &"near-axis"),
        AxisLabels::None => {}
    }
    if let Some(unit) = &axis.unit {
        match unit.named() {
            Some(at) => {
                say("loext:display-units", &true);
                say("loext:display-units-built-in-unit", &AxisUnit::NAMED[at].1);
            }
            None => {
                losses.features.insert("units of chart axes that have no name");
            }
        }
    }
    xml
}

/// The most parts of a step that are written.
const MAX_PARTS: f64 = 1000.0;
