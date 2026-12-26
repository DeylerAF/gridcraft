//! How the axes of a chart stand, in its file (`c:catAx`, `c:dateAx`, `c:valAx`; `cx:axis` in the kinds of 2016): read into the
//! model's [`ChartAxes`], and written as the model has them.

use std::fmt::Write as _;

use gridcraft_model::{AxisCrosses, AxisLabels, AxisMarks, AxisUnit, ChartAxes, ChartAxis};

use super::{AxisLetters, look, rich_xml, title_xml};
use crate::chartex::{GREY, MINOR_GREY};
use crate::xml::{El, esc, esc_attr, num};

// ---------------------------------------------------------------- reading

/// Marks as a file names them.
const MARKS: [(AxisMarks, &str); 4] = [(AxisMarks::None, "none"), (AxisMarks::In, "in"), (AxisMarks::Out, "out"), (AxisMarks::Cross, "cross")];
/// The places of the labels as a file names them.
const LABELS: [(AxisLabels, &str); 4] =
    [(AxisLabels::Low, "low"), (AxisLabels::NextTo, "nextTo"), (AxisLabels::High, "high"), (AxisLabels::None, "none")];

/// The thing that a file names `name`.
fn named<T: Copy>(names: &[(T, &str)], name: &str) -> Option<T> {
    names.iter().find(|(_, own)| *own == name).map(|(thing, _)| *thing)
}

/// The name of `thing` in a file.
fn name_of<T: PartialEq>(names: &[(T, &'static str)], thing: &T) -> &'static str {
    names.iter().find(|(own, _)| own == thing).map_or("none", |(_, name)| name)
}

/// Whether the line of an axis, or of its grid, is there: one without paint (`a:noFill`) is not.
fn painted(el: &El) -> bool {
    el.path(&["spPr", "ln"]).is_none_or(|line| line.child("noFill").is_none())
}

fn grid(axis: &El, name: &str) -> bool {
    axis.child(name).is_some_and(painted)
}

/// A number format of the axis itself; one that is linked to the cells is theirs.
fn own_format(axis: &El) -> Option<String> {
    let format = axis.child("numFmt").filter(|f| !f.flag("sourceLinked", false))?;
    format.attr("formatCode").filter(|code| !code.trim().is_empty()).map(str::to_string)
}

/// An axis of a chart part. What it leaves out is what the standard says of it: it is hidden, and its marks go both ways. Excel 2007
/// left out what was usual in it, an axis that is shown with its marks outside, and the later ones still read its files so.
fn axis(el: &El, excel_2007: bool) -> ChartAxis {
    let scaling = el.child("scaling");
    let number = |of: Option<&El>, name: &str| of.and_then(|of| of.child(name)).and_then(|v| v.attr_f64("val"));
    let marks = |name: &str, unsaid: AxisMarks| match el.child(name) {
        None => unsaid,
        Some(marks) => marks.attr("val").and_then(|v| named(&MARKS, v)).unwrap_or(AxisMarks::Cross),
    };
    let crosses = match number(Some(el), "crossesAt") {
        Some(at) => AxisCrosses::At(at),
        None => match el.child_val("crosses") {
            Some("max") => AxisCrosses::Max,
            Some("min") => AxisCrosses::Min,
            _ => AxisCrosses::Auto,
        },
    };
    // The steps of an axis of dates are in days, months or years, which the model does not have.
    let steps = Some(el).filter(|el| el.name == "valAx");
    ChartAxis {
        hidden: el.child("delete").map_or(!excel_2007, |delete| delete.flag("val", true)),
        line: Some(painted(el)),
        labels: el.child_val("tickLblPos").and_then(|place| named(&LABELS, place)).unwrap_or(AxisLabels::NextTo),
        marks: marks("majorTickMark", if excel_2007 { AxisMarks::Out } else { AxisMarks::Cross }),
        minor_marks: marks("minorTickMark", if excel_2007 { AxisMarks::None } else { AxisMarks::Cross }),
        reversed: scaling.and_then(|s| s.child_val("orientation")) == Some("maxMin"),
        min: number(scaling, "min"),
        max: number(scaling, "max"),
        major: number(steps, "majorUnit"),
        minor: number(steps, "minorUnit"),
        log_base: number(scaling, "logBase"),
        number_format: own_format(el),
        unit: el.child("dispUnits").and_then(unit),
        crosses,
        grid: grid(el, "majorGridlines"),
        minor_grid: grid(el, "minorGridlines"),
        on_marks: false,
        label_every: el.child("tickLblSkip").and_then(|skip| skip.attr_u32("val")).filter(|every| *every > 0),
    }
}

/// The unit of an axis (`c:dispUnits`).
fn unit(el: &El) -> Option<AxisUnit> {
    let own = el.child("custUnit").and_then(|unit| unit.attr_f64("val"));
    let factor = own.or_else(|| {
        let name = el.child_val("builtInUnit")?;
        AxisUnit::NAMED.iter().find(|(_, own)| *own == name).map(|(factor, _)| *factor)
    });
    let label = el.child("dispUnitsLbl").map(|label| super::rich_title(label).unwrap_or_default());
    Some(AxisUnit { factor: factor.filter(|factor| *factor > 0.0)?, label })
}

/// The axes of a chart part, those of its first pair and the values of the second one, and whether its values have lines of the
/// grid, which the chart itself says. `numbers`: both of the first pair are axes of numbers, as those of a scatter chart.
/// `excel_2007`: that program wrote the file.
pub(super) fn read([x, y, y2]: [Option<&El>; 3], numbers: bool, excel_2007: bool) -> (ChartAxes, bool) {
    let or = |el: Option<&El>, made_here: ChartAxis| el.map_or(made_here, |el| axis(el, excel_2007));
    let made_here = ChartAxes::default();
    let mut axes = ChartAxes { x: or(x, made_here.x), y: or(y, made_here.y), y2: or(y2, made_here.y2) };
    // The axis of the values says how the categories stand to it.
    axes.x.on_marks = !numbers && y.and_then(|y| y.child_val("crossBetween")) == Some("midCat");
    let grid = std::mem::take(&mut axes.y.grid);
    (axes, grid)
}

/// The axes of a chart of the kinds of 2016 (`cx:plotArea`): the categories, the values, and the percentages of a Pareto chart, whose
/// ends are always the same; and whether its values have lines of the grid.
pub(crate) fn read_chartex(plot: Option<&El>) -> (ChartAxes, bool) {
    let of = |scaling: &str, nth: usize| plot.and_then(|p| p.kids("axis").filter(|a| a.child(scaling).is_some()).nth(nth));
    let made_here = ChartAxes::default();
    let or = |el: Option<&El>, made_here: ChartAxis| el.map_or(made_here, chartex_axis);
    let mut axes = ChartAxes { x: or(of("catScaling", 0), made_here.x), y: or(of("valScaling", 0), made_here.y), y2: made_here.y2 };
    if let Some(second) = of("valScaling", 1) {
        axes.y2.hidden = second.flag("hidden", false);
        axes.y2.labels = if second.child("tickLabels").is_some() { axes.y2.labels } else { AxisLabels::None };
    }
    let grid = std::mem::take(&mut axes.y.grid);
    (axes, grid)
}

/// An axis of a chart of the kinds of 2016 (`cx:axis`). What it leaves out it does not have.
fn chartex_axis(el: &El) -> ChartAxis {
    let scaling = el.child("valScaling");
    let number = |name: &str| scaling.and_then(|s| s.attr_f64(name));
    let marks = |name: &str| el.child(name).map_or(AxisMarks::None, |m| m.attr("type").and_then(|v| named(&MARKS, v)).unwrap_or(AxisMarks::Cross));
    ChartAxis {
        hidden: el.flag("hidden", false),
        line: el.path(&["spPr", "ln"]).map(|line| line.child("noFill").is_none()),
        labels: if el.child("tickLabels").is_some() { AxisLabels::Low } else { AxisLabels::None },
        marks: marks("majorTickMarks"),
        minor_marks: marks("minorTickMarks"),
        min: number("min"),
        max: number("max"),
        major: number("majorUnit"),
        minor: number("minorUnit"),
        number_format: own_format(el),
        unit: el.child("units").and_then(|units| {
            let name = units.attr("unit")?;
            let factor = AxisUnit::NAMED.iter().find(|(_, own)| *own == name).map(|(factor, _)| *factor)?;
            let text = |label: &El| label.path(&["tx", "txData", "v"]).map(|v| v.text.clone()).or_else(|| super::rich_title(label));
            Some(AxisUnit { factor, label: units.child("unitsLabel").map(|label| text(label).unwrap_or_default()) })
        }),
        grid: grid(el, "majorGridlines"),
        minor_grid: grid(el, "minorGridlines"),
        ..ChartAxis::default()
    }
}

/// The side of the plot where the values of a pair stand when their categories go in the usual order: a file says the side where they
/// are, which is the other one when the categories go backwards.
pub(super) fn usual_side(side: &str, backwards: bool) -> &str {
    match (side, backwards) {
        ("l", true) => "r",
        ("r", true) => "l",
        ("t", true) => "b",
        ("b", true) => "t",
        _ => side,
    }
}

// ---------------------------------------------------------------- writing

/// The most categories that Excel leaves without a label between two that have one.
const MAX_SKIP: u32 = 31_999;

/// An axis to write.
pub(super) struct Ax<'a> {
    pub(super) letters: AxisLetters,
    pub(super) cat: bool,
    pub(super) id: u32,
    pub(super) cross: u32,
    /// The side where it stands: `l`, `r`, `b` or `t`.
    pub(super) pos: &'a str,
    pub(super) axis: &'a ChartAxis,
    pub(super) grid: bool,
    pub(super) title: Option<&'a str>,
    /// The grey of its line when the model leaves it to the kind of chart; without one it has none.
    pub(super) line: Option<look::Grey>,
    /// The categories stand on the marks of this axis of values.
    pub(super) on_marks: bool,
    /// The number format of its labels while they have that of the numbers.
    pub(super) format: &'a str,
}

/// The side where `axis` stands, `near` or the one across from it, when it crosses `other`.
pub(super) fn side(near: &'static str, axis: &ChartAxis, other: &ChartAxis) -> &'static str {
    usual_side(near, (axis.crosses == AxisCrosses::Max) != other.reversed)
}

fn val(xml: &mut String, name: &str, value: &str) {
    let _ = write!(xml, "<c:{name} val=\"{}\"/>", esc_attr(value));
}

/// The scale of an axis: its base, its order and its ends, those that a file may say.
fn scaling_xml(axis: &ChartAxis) -> String {
    let mut s = String::from("<c:scaling>");
    if let Some(base) = axis.log() {
        val(&mut s, "logBase", &num(base));
    }
    val(&mut s, "orientation", if axis.reversed { "maxMin" } else { "minMax" });
    let (min, max) = axis.bounds();
    for (name, end) in [("max", max), ("min", min)] {
        if let Some(end) = end {
            val(&mut s, name, &num(end));
        }
    }
    s.push_str("</c:scaling>");
    s
}

fn unit_xml(unit: &AxisUnit, size: u32, upright: bool) -> String {
    let mut s = String::from("<c:dispUnits>");
    match unit.named() {
        Some(at) => val(&mut s, "builtInUnit", AxisUnit::NAMED[at].1),
        None => val(&mut s, "custUnit", &num(unit.factor)),
    }
    match unit.label.as_deref() {
        None => {}
        Some("") => {
            let _ = write!(s, "<c:dispUnitsLbl><c:layout/>{}{}</c:dispUnitsLbl>", look::PLAIN, look::text(size));
        }
        Some(own) => {
            let _ = write!(s, "<c:dispUnitsLbl><c:layout/>{}</c:dispUnitsLbl>", rich_xml(own, size, upright));
        }
    }
    s.push_str("</c:dispUnits>");
    s
}

/// Lines of the grid, `name`: those between the labels are lighter.
fn grid_xml(name: &str, grey: look::Grey) -> String {
    format!("<c:{name}>{}</c:{name}>", look::line(grey).replace("<a:noFill/><a:ln", "<a:ln"))
}

pub(super) fn axis_xml(a: &Ax<'_>) -> String {
    let axis = a.axis;
    let upright = matches!(a.pos, "l" | "r");
    let mut s = format!("<c:{}>", if a.cat { "catAx" } else { "valAx" });
    val(&mut s, "axId", &a.id.to_string());
    s.push_str(&scaling_xml(axis));
    val(&mut s, "delete", if axis.hidden { "1" } else { "0" });
    val(&mut s, "axPos", a.pos);
    if a.grid {
        s.push_str(&grid_xml("majorGridlines", look::GRID));
    }
    if axis.minor_grid {
        s.push_str(&grid_xml("minorGridlines", look::MINOR_GRID));
    }
    if let Some(t) = a.title {
        s.push_str(&title_xml(t, a.letters.title, upright));
    }
    let own = axis.number_format.as_deref();
    let _ = write!(s, "<c:numFmt formatCode=\"{}\" sourceLinked=\"{}\"/>", esc_attr(own.unwrap_or(a.format)), u8::from(own.is_none()));
    val(&mut s, "majorTickMark", name_of(&MARKS, &axis.marks));
    val(&mut s, "minorTickMark", name_of(&MARKS, &axis.minor_marks));
    val(&mut s, "tickLblPos", name_of(&LABELS, &axis.labels));
    let line = match axis.line {
        Some(true) => a.line.or(Some(look::AXIS)),
        Some(false) => None,
        None => a.line,
    };
    s.push_str(&line.map_or_else(|| look::PLAIN.to_string(), look::line));
    s.push_str(&look::text(a.letters.labels));
    val(&mut s, "crossAx", &a.cross.to_string());
    match axis.crosses {
        AxisCrosses::At(at) if at.is_finite() => val(&mut s, "crossesAt", &num(at)),
        AxisCrosses::Min => val(&mut s, "crosses", "min"),
        AxisCrosses::Max => val(&mut s, "crosses", "max"),
        AxisCrosses::Auto | AxisCrosses::At(_) => val(&mut s, "crosses", "autoZero"),
    }
    if a.cat {
        s.push_str("<c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/>");
        if let Some(every) = axis.label_every.filter(|every| *every > 0) {
            val(&mut s, "tickLblSkip", &every.min(MAX_SKIP).to_string());
        }
        s.push_str("<c:noMultiLvlLbl val=\"0\"/></c:catAx>");
    } else {
        val(&mut s, "crossBetween", if a.on_marks { "midCat" } else { "between" });
        for (name, step) in [("majorUnit", axis.major_step()), ("minorUnit", axis.minor_step())] {
            if let Some(step) = step {
                val(&mut s, name, &num(step));
            }
        }
        if let Some(unit) = axis.unit.as_ref().filter(|unit| unit.factor.is_finite() && unit.factor > 0.0) {
            s.push_str(&unit_xml(unit, a.letters.labels, upright));
        }
        s.push_str("</c:valAx>");
    }
    s
}

/// An axis of a chart of the kinds of 2016 to write.
pub(crate) struct ChartexAx<'a> {
    pub(crate) id: u32,
    /// The room between the categories; an axis of values has none.
    pub(crate) gap: Option<&'a str>,
    pub(crate) axis: &'a ChartAxis,
    pub(crate) grid: bool,
    /// Its title, and how its labels look, as they are written.
    pub(crate) title: &'a str,
    pub(crate) letters: &'a str,
}

/// The scale of an axis of values, with the ends and the steps that a file may say.
fn chartex_scaling_xml(axis: &ChartAxis) -> String {
    let (min, max) = axis.bounds();
    let mut s = String::from("<cx:valScaling");
    for (name, value) in [("max", max), ("min", min), ("majorUnit", axis.major_step()), ("minorUnit", axis.minor_step())] {
        if let Some(value) = value {
            let _ = write!(s, " {name}=\"{}\"", num(value));
        }
    }
    s.push_str("/>");
    s
}

pub(crate) fn chartex_axis_xml(a: &ChartexAx<'_>) -> String {
    let axis = a.axis;
    let mut s = format!("<cx:axis id=\"{}\"{}>", a.id, if axis.hidden { " hidden=\"1\"" } else { "" });
    match a.gap {
        Some(gap) => {
            let _ = write!(s, "<cx:catScaling gapWidth=\"{}\"/>", esc_attr(gap));
        }
        None => s.push_str(&chartex_scaling_xml(axis)),
    }
    s.push_str(a.title);
    // Only the units with a name have one here.
    if let Some((unit, at)) = axis.unit.as_ref().and_then(|unit| Some((unit, unit.named()?))) {
        let label = match unit.label.as_deref() {
            None => String::new(),
            Some("") => "<cx:unitsLabel/>".into(),
            Some(own) => format!("<cx:unitsLabel><cx:tx><cx:txData><cx:v>{}</cx:v></cx:txData></cx:tx></cx:unitsLabel>", esc(own)),
        };
        let _ = write!(s, "<cx:units unit=\"{}\">{label}</cx:units>", AxisUnit::NAMED[at].1);
    }
    for (shown, name, grey) in [(a.grid, "majorGridlines", GREY), (axis.minor_grid, "minorGridlines", MINOR_GREY)] {
        if shown {
            let _ = write!(s, "<cx:{name}><cx:spPr><a:ln w=\"9525\"><a:solidFill>{grey}</a:solidFill></a:ln></cx:spPr></cx:{name}>");
        }
    }
    for (marks, name) in [(axis.marks, "majorTickMarks"), (axis.minor_marks, "minorTickMarks")] {
        if marks != AxisMarks::None {
            let _ = write!(s, "<cx:{name} type=\"{}\"/>", name_of(&MARKS, &marks));
        }
    }
    if axis.labels != AxisLabels::None {
        s.push_str("<cx:tickLabels/>");
    }
    if let Some(format) = axis.number_format.as_deref() {
        let _ = write!(s, "<cx:numFmt formatCode=\"{}\" sourceLinked=\"0\"/>", esc_attr(format));
    }
    match axis.line {
        None => {}
        Some(true) => {
            let _ = write!(s, "<cx:spPr><a:ln w=\"9525\"><a:solidFill>{GREY}</a:solidFill></a:ln></cx:spPr>");
        }
        Some(false) => s.push_str("<cx:spPr><a:ln><a:noFill/></a:ln></cx:spPr>"),
    }
    s.push_str(a.letters);
    s.push_str("</cx:axis>");
    s
}
