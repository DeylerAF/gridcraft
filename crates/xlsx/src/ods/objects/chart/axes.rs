//! How the axes of a chart object stand: what each `chart:axis` and its style say, as the model has it. What a file leaves out is
//! what LibreOffice takes it for: an axis that is not there is hidden, one whose style does not say so has no labels.

use craft_odf::style::Styles;
use craft_xml::El;
use gridcraft_model::{AxisCrosses, AxisLabels, AxisMarks, AxisUnit, ChartAxes, ChartAxis, ChartKind};

use super::{chart_props, either, style_of};

/// How many parts LibreOffice makes of a step between two labels when nobody says it.
const PARTS: f64 = 5.0;

/// The axis of `dimension` in a plot area: the one of the first scale, or that of the `second` one.
pub(super) fn find<'a>(plot: &'a El, dimension: &str, second: bool) -> Option<&'a El> {
    let of_second = |axis: &El| axis.attr("chart:name").is_some_and(|name| name.starts_with("secondary"));
    plot.children("chart:axis").find(|axis| axis.attr("chart:dimension") == Some(dimension) && of_second(axis) == second)
}

/// Whether an axis has lines of the grid at its labels, and whether it has some between them.
pub(super) fn grids(root: &El, axis: &El) -> (bool, bool) {
    let drawn = |grid: &&El| stroke(style_of(root, grid.attr("chart:style-name"))) != Some("none");
    let has = |minor: bool| axis.children("chart:grid").filter(drawn).any(|grid| (grid.attr("chart:class") == Some("minor")) == minor);
    (has(false), has(true))
}

fn stroke(style: Option<&El>) -> Option<&str> {
    style?.child("style:graphic-properties")?.attr("draw:stroke")
}

/// The axes of a chart of `class` whose series are drawn as `kinds`.
pub(super) fn read(root: &El, plot: &El, class: &str, kinds: &[ChartKind]) -> ChartAxes {
    let mut axes = ChartAxes::default();
    // Those of a pie only say which way it goes.
    if matches!(class, "circle" | "ring") {
        return axes;
    }
    let formats = Styles::read(None, Some(root));
    let of = |dimension: &str, second: bool| match find(plot, dimension, second) {
        Some(el) => axis(root, &formats, el, second),
        None => ChartAxis { hidden: true, ..ChartAxis::default() },
    };
    axes.y = of("y", false);
    // The chart itself says whether the values have lines of the grid.
    axes.y.grid = false;
    if plot.children("chart:series").any(|series| series.attr("chart:attached-axis") == Some("secondary-y")) {
        axes.y2 = of("y", true);
    }
    // The direction of the round axis of a radar chart is that of its corners.
    if matches!(class, "radar" | "filled-radar") {
        return axes;
    }
    axes.x = of("x", false);
    // The categories of lines and areas stand on the marks, unless the first mark is half a category before them; those of bars
    // never do.
    let origin = find(plot, "x", false).and_then(|x| chart_props(style_of(root, x.attr("chart:style-name")))?.attr("loext:major-origin"));
    let first_mark = origin.and_then(|at| at.trim().parse::<f64>().ok()).unwrap_or(0.0);
    let flat = |kind: &ChartKind| {
        use ChartKind::*;
        matches!(kind, Line | LineMarkers | LineStacked | LineStacked100 | LineStacked100Markers | Area | AreaStacked | AreaStacked100)
    };
    axes.x.on_marks = !kinds.is_empty() && kinds.iter().all(flat) && first_mark <= 0.0;
    axes
}

/// The step of a logarithmic scale, which a file says as so many powers of ten.
fn power_of_ten(powers: f64) -> Option<f64> {
    let (step, whole) = (10f64.powf(powers), 10f64.powf(powers).round());
    Some(if (step - whole).abs() < whole * 1e-9 { whole } else { step }).filter(|step| step.is_finite())
}

fn axis(root: &El, formats: &Styles, el: &El, second: bool) -> ChartAxis {
    let style = style_of(root, el.attr("chart:style-name"));
    let props = chart_props(style);
    let said = |name: &str| props.and_then(|props| either(props, name));
    let is = |name: &str, unsaid: bool| said(name).map_or(unsaid, |v| v == "true");
    let number = |name: &str| said(name).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite());
    let marks = |of: &str, outside: bool| match (is(&format!("tick-marks-{of}-inner"), false), is(&format!("tick-marks-{of}-outer"), outside)) {
        (true, true) => AxisMarks::Cross,
        (true, false) => AxisMarks::In,
        (false, true) => AxisMarks::Out,
        (false, false) => AxisMarks::None,
    };
    let logarithmic = is("logarithmic", false);
    let step = number("interval-major").filter(|step| *step > 0.0);
    let parts = number("interval-minor-divisor").filter(|parts| *parts >= 1.0 && *parts != PARTS);
    let (grid, minor_grid) = grids(root, el);
    ChartAxis {
        hidden: !is("visible", true),
        line: Some(stroke(style) != Some("none")),
        labels: match said("axis-label-position") {
            _ if !is("display-label", false) => AxisLabels::None,
            Some("outside-start") => AxisLabels::Low,
            Some("outside-end") => AxisLabels::High,
            _ => AxisLabels::NextTo,
        },
        marks: marks("major", true),
        minor_marks: marks("minor", false),
        reversed: is("reverse-direction", false),
        min: number("minimum"),
        max: number("maximum"),
        major: if logarithmic { step.and_then(power_of_ten) } else { step },
        minor: step.zip(parts).filter(|_| !logarithmic).map(|(step, parts)| step / parts),
        log_base: logarithmic.then_some(10.0),
        number_format: style
            .filter(|_| said("link-data-style-to-source") == Some("false"))
            .and_then(|style| formats.data_styles().format_code(style.attr("style:data-style-name")?)),
        unit: said("display-units-built-in-unit").filter(|_| is("display-units", false)).and_then(|name| {
            let (factor, _) = AxisUnit::NAMED.iter().find(|(_, own)| *own == name)?;
            Some(AxisUnit { factor: *factor, label: Some(String::new()) })
        }),
        crosses: match said("axis-position").map(str::trim) {
            Some("start") => AxisCrosses::Min,
            Some("end") => AxisCrosses::Max,
            Some(at) => at.parse::<f64>().ok().filter(|at| at.is_finite() && *at != 0.0).map_or(AxisCrosses::Auto, AxisCrosses::At),
            None if second => AxisCrosses::Max,
            None => AxisCrosses::Auto,
        },
        grid,
        minor_grid,
        on_marks: false,
        label_every: None,
    }
}
