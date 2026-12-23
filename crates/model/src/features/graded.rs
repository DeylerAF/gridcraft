//! What Excel 2010 added to data bars and icon sets.

use serde::{Deserialize, Serialize};

use crate::style::Color;

/// Where the data bars of values below zero go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BarAxis {
    /// To the other side of zero, which is where it falls between the two ends of the rule.
    #[default]
    Automatic,
    /// To the other side of zero, which is in the middle of the cell.
    Middle,
    /// The same way as the others.
    None,
}

/// The side of the cell data bars grow from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BarDirection {
    /// The one the sheet starts at.
    #[default]
    Context,
    LeftToRight,
    RightToLeft,
}

/// How a data bar looks, besides its colour and whether it fades. A rule without one is a data bar of
/// Excel 2007 ([`BarLook::OLD`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarLook {
    /// The lower end is the least value, or zero where no value is below it.
    pub auto_min: bool,
    /// The upper end is the greatest value, or zero where no value is above it.
    pub auto_max: bool,
    /// Lengths of the shortest and of the longest bar, in hundredths of the cell.
    pub min_length: u8,
    pub max_length: u8,
    pub border: Option<Color>,
    /// Fill and border of the bars of values below zero, where they are not those of the others.
    pub negative_fill: Option<Color>,
    pub negative_border: Option<Color>,
    pub axis: BarAxis,
    pub axis_color: Option<Color>,
    pub direction: BarDirection,
}

impl Default for BarLook {
    /// A new data bar of Excel 2010 and later: from zero, over the whole cell, red below zero.
    fn default() -> BarLook {
        BarLook {
            auto_min: true,
            auto_max: true,
            min_length: 0,
            max_length: 100,
            border: None,
            negative_fill: Some(Color::Rgb(0xFF0000)),
            negative_border: None,
            axis: BarAxis::Automatic,
            axis_color: Some(Color::Rgb(0)),
            direction: BarDirection::Context,
        }
    }
}

impl BarLook {
    /// A data bar of Excel 2007: from a tenth of the cell to nine, all in one colour and one way.
    pub const OLD: BarLook = BarLook {
        auto_min: false,
        auto_max: false,
        min_length: 10,
        max_length: 90,
        border: None,
        negative_fill: None,
        negative_border: None,
        axis: BarAxis::None,
        axis_color: None,
        direction: BarDirection::Context,
    };

    /// Can a rule of Excel 2007, which has the lengths alone, say all of this look?
    pub fn is_old(&self) -> bool {
        BarLook { min_length: BarLook::OLD.min_length, max_length: BarLook::OLD.max_length, ..self.clone() } == BarLook::OLD
    }
}

/// What the name and the thresholds of an icon set do not say.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IconLook {
    /// For each threshold, whether a value has to be above it: reaching it is enough for the others.
    pub above: Vec<bool>,
    /// The icon of each step from the lowest, where they are chosen one by one: the set it is from and its place
    /// there, from the lowest. A step may have none.
    pub icons: Vec<Option<(String, u8)>>,
}
