//! The axes of a chart: what its file, or the person, says of how each one stands. What nobody says is
//! worked out from the numbers when the chart is drawn.

use serde::{Deserialize, Serialize};

use super::ChartKind;

/// Where the labels of an axis are (`c:tickLblPos`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AxisLabels {
    /// At the edge of the plot where the other axis begins, also when this one crosses it further in.
    #[default]
    Low,
    /// Beside the axis, wherever it crosses the other one.
    NextTo,
    /// At the opposite edge of the plot.
    High,
    /// Nowhere.
    None,
}

/// Which way the marks of an axis point (`c:majorTickMark`, `c:minorTickMark`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AxisMarks {
    #[default]
    None,
    /// Into the plot.
    In,
    /// Towards the labels.
    Out,
    /// Both ways.
    Cross,
}

/// Where an axis crosses the other one (`c:crosses`, `c:crossesAt`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum AxisCrosses {
    /// At zero, or at the end of the other axis that is nearest to it; before the first category.
    #[default]
    Auto,
    /// Where the other axis begins.
    Min,
    /// Where the other axis ends.
    Max,
    /// At this value of the other axis, or before the category of this number.
    At(f64),
}

/// How many of the numbers one on the labels of an axis stands for (`c:dispUnits`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AxisUnit {
    pub factor: f64,
    /// What the chart writes beside the axis: nothing, the name of the unit (an empty text) or a text of its own.
    pub label: Option<String>,
}

impl AxisUnit {
    /// The units with a name: how many, and the name in a file (`c:builtInUnit`).
    pub const NAMED: [(f64, &'static str); 9] = [
        (1e2, "hundreds"),
        (1e3, "thousands"),
        (1e4, "tenThousands"),
        (1e5, "hundredThousands"),
        (1e6, "millions"),
        (1e7, "tenMillions"),
        (1e8, "hundredMillions"),
        (1e9, "billions"),
        (1e12, "trillions"),
    ];

    /// The unit's place among the named ones.
    pub fn named(&self) -> Option<usize> {
        Self::NAMED.iter().position(|(factor, _)| *factor == self.factor)
    }
}

/// One axis of a chart. The one of the categories has no numbers of its own: what is said here of values
/// counts for the x values of a scatter chart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChartAxis {
    /// Neither its line nor its labels are drawn.
    pub hidden: bool,
    /// Whether it has a line, when it is not hidden; without a word as its chart has it: the categories do,
    /// the values only in a scatter chart that shows their zero.
    pub line: Option<bool>,
    pub labels: AxisLabels,
    /// The marks at its labels, on its line.
    pub marks: AxisMarks,
    /// The marks between them.
    pub minor_marks: AxisMarks,
    /// From the other end: right to left, or top to bottom.
    pub reversed: bool,
    /// The smallest value it shows.
    pub min: Option<f64>,
    /// The largest value it shows.
    pub max: Option<f64>,
    /// From one label to the next.
    pub major: Option<f64>,
    /// From one small line of the grid to the next.
    pub minor: Option<f64>,
    /// The base of a logarithmic scale.
    pub log_base: Option<f64>,
    /// A number format of its own; without one its labels have the format of the numbers.
    pub number_format: Option<String>,
    pub unit: Option<AxisUnit>,
    /// Where it stands on the other axis.
    pub crosses: AxisCrosses,
    /// Lines of the grid at its labels. Those of the values are [`Chart::gridlines`](super::Chart).
    pub grid: bool,
    /// Lines of the grid between the labels.
    pub minor_grid: bool,
    /// The categories stand on the marks, the first and the last one at the edges of the plot, not between
    /// them (`c:crossBetween`): how Excel draws an area chart.
    pub on_marks: bool,
    /// One category in this many has a label; without it as many as there is room for.
    pub label_every: Option<u32>,
}

impl Default for ChartAxis {
    /// An axis of a chart made here.
    fn default() -> Self {
        ChartAxis {
            hidden: false,
            line: None,
            labels: AxisLabels::Low,
            marks: AxisMarks::None,
            minor_marks: AxisMarks::None,
            reversed: false,
            min: None,
            max: None,
            major: None,
            minor: None,
            log_base: None,
            number_format: None,
            unit: None,
            crosses: AxisCrosses::Auto,
            grid: false,
            minor_grid: false,
            on_marks: false,
            label_every: None,
        }
    }
}

impl ChartAxis {
    /// The largest number a file may give an axis: bigger ones are none.
    const MAX_ABS: f64 = 1e300;

    fn number(value: Option<f64>) -> Option<f64> {
        value.filter(|v| v.is_finite() && v.abs() <= Self::MAX_ABS)
    }

    /// The base of its scale, when that is logarithmic and a file may say it (2 to 1000).
    pub fn log(&self) -> Option<f64> {
        self.log_base.filter(|base| (2.0..=1000.0).contains(base))
    }

    /// The smallest and the largest value that are fixed. Two that leave nothing between them, and those that
    /// a logarithmic scale cannot have, count as none.
    pub fn bounds(&self) -> (Option<f64>, Option<f64>) {
        let usable = |value: Option<f64>| Self::number(value).filter(|v| self.log().is_none() || *v > 0.0);
        match (usable(self.min), usable(self.max)) {
            (Some(min), Some(max)) if min >= max => (None, None),
            bounds => bounds,
        }
    }

    /// The distance between two labels that is fixed.
    pub fn major_step(&self) -> Option<f64> {
        Self::number(self.major).filter(|step| *step > 0.0)
    }

    /// The distance between two small lines that is fixed.
    pub fn minor_step(&self) -> Option<f64> {
        Self::number(self.minor).filter(|step| *step > 0.0)
    }

    /// How many of the numbers one on its labels stands for.
    pub fn factor(&self) -> f64 {
        self.unit.as_ref().map(|unit| unit.factor).filter(|factor| factor.is_finite() && *factor > 0.0).unwrap_or(1.0)
    }

    /// Whether its labels are drawn.
    pub fn labelled(&self) -> bool {
        !self.hidden && self.labels != AxisLabels::None
    }
}

/// The axes of a chart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChartAxes {
    /// The one of the categories, or of the x values.
    pub x: ChartAxis,
    /// The one of the values.
    pub y: ChartAxis,
    /// The one of the values of the series that have one of their own (`Series::secondary`).
    pub y2: ChartAxis,
}

impl ChartAxes {
    /// The axes of a new chart of `kind`: an area goes from one end of its axis to the other, as in Excel.
    pub fn of(kind: ChartKind) -> Self {
        let mut axes = Self::default();
        axes.x.on_marks = matches!(kind, ChartKind::Area | ChartKind::AreaStacked | ChartKind::AreaStacked100);
        axes
    }
}

impl Default for ChartAxes {
    /// The axes of a chart made here: a second scale is on the far side.
    fn default() -> Self {
        let y2 = ChartAxis { labels: AxisLabels::NextTo, crosses: AxisCrosses::Max, ..ChartAxis::default() };
        ChartAxes { x: ChartAxis::default(), y: ChartAxis::default(), y2 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_without_axes_has_those_of_a_chart_made_here() {
        let read: ChartAxes = serde_json::from_str("{}").expect("axes that say nothing");
        assert_eq!(read, ChartAxes::default());
        let read: ChartAxes = serde_json::from_str(r#"{"y": {"max": 5.0}}"#).expect("axes that say one thing");
        assert_eq!((read.y.max, read.y2.crosses), (Some(5.0), AxisCrosses::Max));
    }

    #[test]
    fn only_numbers_that_an_axis_can_have_count() {
        let axis = |min, max, log_base| ChartAxis { min, max, log_base, ..ChartAxis::default() };
        assert_eq!(axis(Some(60.0), Some(300.0), None).bounds(), (Some(60.0), Some(300.0)));
        assert_eq!(axis(Some(300.0), Some(60.0), None).bounds(), (None, None));
        assert_eq!(axis(Some(f64::NAN), Some(f64::INFINITY), None).bounds(), (None, None));
        assert_eq!(axis(Some(0.0), Some(1000.0), Some(10.0)).bounds(), (None, Some(1000.0)), "a logarithm has no zero");
        assert_eq!(axis(Some(0.0), None, Some(1.0)).log(), None);
        let steps = |step| ChartAxis { major: Some(step), minor: Some(step), ..ChartAxis::default() };
        assert_eq!((steps(-1.0).major_step(), steps(0.0).minor_step(), steps(2.0).major_step()), (None, None, Some(2.0)));
        let unit = |factor| ChartAxis { unit: Some(AxisUnit { factor, label: None }), ..ChartAxis::default() };
        assert_eq!((unit(0.0).factor(), unit(f64::NAN).factor(), unit(1e6).factor()), (1.0, 1.0, 1e6));
        assert_eq!(AxisUnit { factor: 1e6, label: None }.named().map(|at| AxisUnit::NAMED[at].1), Some("millions"));
    }
}
