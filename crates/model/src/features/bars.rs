//! How wide the bars of a chart are, and how the bars of one category stand beside each other.

use serde::{Deserialize, Serialize};

use super::ChartKind;

/// The width of the bars on one axis of the values, and what lies between them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarSpacing {
    /// The room between the bars of two categories, as a percentage of the width of a bar (0 to 500). None is the usual one of the
    /// kind of the bars.
    pub gap: Option<u16>,
    /// How much of a bar lies over the one before it, as a percentage of its width, or, below zero, the room between them (−100 to
    /// 100). None is the usual one: bars side by side touch, and stacked ones stand on each other.
    pub overlap: Option<i8>,
}

impl BarSpacing {
    pub const MAX_GAP: u16 = 500;
    pub const MAX_OVERLAP: i8 = 100;

    /// The spacing of bars of `kind` with nothing said of what they have anyway.
    pub fn new(gap: Option<i64>, overlap: Option<i64>, kind: ChartKind) -> Self {
        let most = i64::from(Self::MAX_OVERLAP);
        let gap = gap.map(|gap| gap.clamp(0, i64::from(Self::MAX_GAP)) as u16);
        let overlap = overlap.map(|overlap| overlap.clamp(-most, most) as i8);
        let usual = Self::default();
        Self { gap: gap.filter(|gap| *gap != usual.gap(kind)), overlap: overlap.filter(|overlap| *overlap != usual.overlap(kind)) }
    }

    /// The gap of bars of `kind`, as a percentage of their width.
    pub fn gap(&self, kind: ChartKind) -> u16 {
        let usual = match kind {
            ChartKind::Histogram | ChartKind::Pareto => 0,
            ChartKind::Funnel => 6,
            ChartKind::Waterfall => 50,
            ChartKind::BoxWhisker => 100,
            _ => 150,
        };
        self.gap.unwrap_or(usual).min(Self::MAX_GAP)
    }

    /// The overlap of bars of `kind`, as a percentage of their width.
    pub fn overlap(&self, kind: ChartKind) -> i8 {
        use ChartKind::*;
        let stacked = matches!(kind, ColumnStacked | ColumnStacked100 | BarStacked | BarStacked100);
        let usual = if stacked { Self::MAX_OVERLAP } else { 0 };
        self.overlap.unwrap_or(usual).clamp(-Self::MAX_OVERLAP, Self::MAX_OVERLAP)
    }

    /// The part of its place that a single bar of `kind` takes.
    pub fn alone(&self, kind: ChartKind) -> f32 {
        1.0 / (1.0 + f32::from(self.gap(kind)) / 100.0)
    }
}

impl ChartKind {
    /// Whether its series are bars, one for each category or for each group of numbers.
    pub fn has_bars(self) -> bool {
        use ChartKind::*;
        matches!(
            self,
            ColumnClustered
                | ColumnStacked
                | ColumnStacked100
                | BarClustered
                | BarStacked
                | BarStacked100
                | Histogram
                | Pareto
                | Waterfall
                | Funnel
                | BoxWhisker
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_not_usual_is_kept() {
        assert_eq!(BarSpacing::new(Some(150), Some(0), ChartKind::ColumnClustered), BarSpacing::default());
        assert_eq!(BarSpacing::new(Some(150), Some(100), ChartKind::BarStacked), BarSpacing::default());
        let own = BarSpacing::new(Some(219), Some(-27), ChartKind::ColumnClustered);
        assert_eq!((own.gap, own.overlap), (Some(219), Some(-27)));
        // The bars of a stack beside each other, and those of a cluster in one place.
        assert_eq!(BarSpacing::new(None, Some(0), ChartKind::ColumnStacked).overlap, Some(0));
        assert_eq!(BarSpacing::new(None, Some(100), ChartKind::ColumnClustered).overlap, Some(100));
    }

    #[test]
    fn a_spacing_stays_within_what_a_file_can_say() {
        let far = BarSpacing::new(Some(i64::MAX), Some(i64::MIN), ChartKind::ColumnClustered);
        assert_eq!((far.gap(ChartKind::ColumnClustered), far.overlap(ChartKind::ColumnClustered)), (500, -100));
        let none = BarSpacing { gap: Some(u16::MAX), overlap: Some(i8::MIN) };
        assert_eq!((none.gap(ChartKind::BarClustered), none.overlap(ChartKind::BarClustered)), (500, -100));
        assert_eq!(BarSpacing::new(Some(-3), None, ChartKind::ColumnClustered).gap, Some(0));
    }

    #[test]
    fn a_bar_alone_takes_what_its_gap_leaves() {
        let alone = |gap, kind| BarSpacing { gap, overlap: None }.alone(kind);
        assert_eq!((alone(Some(0), ChartKind::ColumnClustered), alone(Some(100), ChartKind::ColumnClustered)), (1.0, 0.5));
        assert_eq!((alone(None, ChartKind::Histogram), alone(None, ChartKind::BoxWhisker)), (1.0, 0.5));
        assert!((alone(None, ChartKind::ColumnClustered) - 0.4).abs() < 1e-6);
    }
}
