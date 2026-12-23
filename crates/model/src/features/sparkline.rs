//! Small charts in a cell, and what their groups say of them.

use std::sync::Arc;

use gridcraft_core::CellRef;
use serde::{Deserialize, Serialize};

use crate::style::Color;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SparklineKind {
    #[default]
    Line,
    Column,
    WinLoss,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sparkline {
    pub cell: CellRef,
    pub source: String,
    pub kind: SparklineKind,
    pub color: Color,
    pub markers: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<SparklineGroup>,
    /// What else is told of its look; `None` is [`SparklineLook::plain`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Arc<SparklineLook>>,
}

impl Sparkline {
    /// A sparkline as it is made: alone, with the look of its kind.
    pub fn new(cell: CellRef, source: impl Into<String>, kind: SparklineKind, color: Color) -> Sparkline {
        Sparkline { cell, source: source.into(), kind, color, markers: false, group: None, look: None }
    }

    /// Its look, told or not.
    pub fn looks(&self) -> SparklineLook {
        self.look.as_deref().cloned().unwrap_or_else(|| SparklineLook::plain(self.kind))
    }

    /// Gives it `look`, which is not told where it is the one its kind has anyway.
    pub fn set_look(&mut self, look: SparklineLook) {
        self.look = look.told(self.kind);
    }

    /// Whether both are drawn the same way, whatever their cells and their groups.
    pub fn looks_like(&self, other: &Sparkline) -> bool {
        (self.kind, self.color, self.markers) == (other.kind, other.color, other.markers) && self.looks() == other.looks()
    }

    /// How an empty cell of its data is shown: a group that does not say it shows a zero, as in Excel.
    pub fn empty(&self) -> SparklineEmpty {
        self.group.map_or(SparklineEmpty::Gap, |group| group.empty.unwrap_or(SparklineEmpty::Zero))
    }

    /// Whether the cells of hidden rows and columns are plotted too.
    pub fn shows_hidden(&self) -> bool {
        self.group.is_some_and(|group| group.display_hidden == Some(true))
    }
}

/// Saved settings for one XLSX sparkline group (MS-XLSX CT_SparklineGroup).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SparklineGroup {
    /// Sheet-local identity. Two groups can have identical settings but different scales.
    pub id: usize,
    pub minimum: Option<SparklineAxis>,
    pub maximum: Option<SparklineAxis>,
    pub empty: Option<SparklineEmpty>,
    pub display_hidden: Option<bool>,
}

impl SparklineGroup {
    /// The settings a sparkline without a group has.
    pub fn alone(id: usize) -> SparklineGroup {
        SparklineGroup { id, minimum: None, maximum: None, empty: Some(SparklineEmpty::Gap), display_hidden: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum SparklineAxis {
    Individual,
    Group,
    /// An explicit custom axis can omit its manual bound in XLSX.
    Custom(Option<f64>),
}

/// How an empty cell is plotted, in a sparkline or in a chart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SparklineEmpty {
    /// As nothing: a line stops before it and goes on after it.
    #[default]
    Gap,
    Zero,
    /// As nothing, and a line goes straight from the value before it to the one after it.
    Span,
}

/// How a sparkline is drawn besides its kind, its colour and whether its points are marked (the rest
/// of CT_SparklineGroup). It is the same for all the sparklines of a group.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SparklineLook {
    /// Width of the line in points.
    pub weight: f64,
    /// The points that have a colour of their own: the highest and the lowest ones, the ends, and the
    /// ones below zero.
    pub high: bool,
    pub low: bool,
    pub first: bool,
    pub last: bool,
    pub negative: bool,
    /// Whether the axis is drawn, where zero is between the ends of the scale.
    pub axis: bool,
    /// Whether the first value is at the right.
    pub right_to_left: bool,
    /// The cells with the day of each value, which is then where its day is.
    pub dates: Option<String>,
    pub colors: SparklineColors,
}

/// Colours of what a [`SparklineLook`] sets off. `None` is the one it has where nothing is said: red
/// for the points, black for the axis and the colour of the line for the markers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SparklineColors {
    pub high: Option<Color>,
    pub low: Option<Color>,
    pub first: Option<Color>,
    pub last: Option<Color>,
    pub negative: Option<Color>,
    pub axis: Option<Color>,
    pub markers: Option<Color>,
}

impl SparklineColors {
    /// The colour of a sparkline whose own one is the automatic one.
    pub const SERIES: Color = Color::Rgb(0x37_6092);
    /// The one of a point that is set off in none that is told.
    pub const SET_OFF: Color = Color::Rgb(0xD0_0000);
    /// The one of the axis.
    pub const AXIS: Color = Color::Rgb(0);
}

impl Default for SparklineLook {
    fn default() -> SparklineLook {
        SparklineLook {
            weight: SparklineLook::WEIGHT,
            high: false,
            low: false,
            first: false,
            last: false,
            negative: false,
            axis: false,
            right_to_left: false,
            dates: None,
            colors: SparklineColors::default(),
        }
    }
}

impl SparklineLook {
    /// Points a line is wide where nothing is said.
    pub const WEIGHT: f64 = 0.75;
    /// The widest line a file can ask for, in points.
    pub const MAX_WEIGHT: f64 = 1584.0;

    /// The look of a sparkline that does not tell it: columns below zero are red.
    pub fn plain(kind: SparklineKind) -> SparklineLook {
        match kind {
            SparklineKind::Line => SparklineLook::default(),
            SparklineKind::Column | SparklineKind::WinLoss => SparklineLook {
                negative: true,
                colors: SparklineColors { negative: Some(Color::Rgb(0xD6_4F45)), ..SparklineColors::default() },
                ..SparklineLook::default()
            },
        }
    }

    /// What is kept of the look in a sparkline of `kind`: nothing when it is the plain one.
    pub fn told(self, kind: SparklineKind) -> Option<Arc<SparklineLook>> {
        (self != SparklineLook::plain(kind)).then(|| Arc::new(self))
    }

    /// The width of the line, between the ones that can be drawn.
    pub fn line_weight(&self) -> f64 {
        if self.weight.is_finite() { self.weight.clamp(0.0, SparklineLook::MAX_WEIGHT) } else { SparklineLook::WEIGHT }
    }
}
