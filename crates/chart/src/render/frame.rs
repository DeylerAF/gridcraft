use std::borrow::Cow;

use super::axes::is_far;
use super::legend::cat_label;
use super::{Chart, ChartData, Ctx, DARK_TEXT, Fmt, HAlign, NO_FILL, Rgba, Scale, TEXT, VAlign, WHITE};
use gridcraft_model::{ChartAxes, ChartAxis};

#[derive(Clone, Copy, Debug)]
pub(super) struct Bx {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
}

impl Bx {
    pub(super) fn right(&self) -> f32 {
        self.x + self.w
    }
    pub(super) fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub(super) fn ok(&self) -> bool {
        self.w.is_finite() && self.h.is_finite() && self.w > 4.0 && self.h > 4.0
    }
    pub(super) fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub(super) fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    /// Whether a point is in it, or as good as on its edge.
    pub(super) fn holds(&self, [x, y]: [f32; 2]) -> bool {
        (self.x - 0.5..=self.right() + 0.5).contains(&x) && (self.y - 0.5..=self.bottom() + 0.5).contains(&y)
    }
}

/// Text colour readable on `fill`; what has none is as light as the chart.
pub(super) fn on(fill: Rgba) -> Rgba {
    if fill == NO_FILL {
        return DARK_TEXT;
    }
    let l = 0.299 * fill[0] as f32 + 0.587 * fill[1] as f32 + 0.114 * fill[2] as f32;
    if l < 150.0 { WHITE } else { DARK_TEXT }
}

pub(super) fn chart_title(chart: &Chart, data: &ChartData) -> Option<String> {
    match &chart.title {
        Some(t) => Some(t.trim().to_string()).filter(|t| !t.is_empty()),
        None if data.series.len() == 1 => data.series.first().map(|s| s.name.clone()).filter(|t| !t.is_empty()),
        None => None,
    }
}

/// Writes the names of the axes, each beside its own, and returns the room that they leave. `lying`: the values go to the right,
/// so their axis is the one below. `second`: some of the series have an axis of their own.
pub(super) fn axis_titles(ctx: &mut Ctx, chart: &Chart, mut area: Bx, lying: bool, second: bool) -> Bx {
    let ChartAxes { x, y, y2 } = &chart.axes;
    let names = [
        (chart.x_title.as_deref(), ctx.sz.x.title, is_far(x, y), lying),
        (chart.y_title.as_deref(), ctx.sz.y.title, is_far(y, x), !lying),
        (chart.y2_title.as_deref().filter(|_| second), ctx.sz.y2.title, is_far(y2, x), !lying),
    ];
    let row = |size: f32| size * 1.4 + 2.0;
    let written = |beside: bool| {
        let own = names.into_iter().filter(move |name| name.3 == beside);
        own.filter_map(|(name, size, far, _)| Some((name.map(str::trim).filter(|t| !t.is_empty())?, size, far)))
    };
    for (name, size, above) in written(false) {
        let t = ctx.fit(name, size, area.w);
        let (at, align) = if above { (area.y, VAlign::Top) } else { (area.bottom(), VAlign::Bottom) };
        ctx.text(area.cx(), at, &t, size, TEXT, (HAlign::Center, align));
        area.h -= row(size);
        area.y += if above { row(size) } else { 0.0 };
    }
    for (name, size, right) in written(true) {
        let t = ctx.fit(name, size, area.h);
        ctx.turned(if right { area.right() - row(size) } else { area.x }, area.cy(), &t, size);
        area.w -= row(size);
        area.x += if right { 0.0 } else { row(size) };
    }
    area
}

// ---------------------------------------------------------------- axes frame

/// The labels of a category axis, one per slot. Only the labels the axis measures or draws are
/// built, so a long series does not format or copy a label for every category.
#[derive(Clone, Copy)]
pub(super) enum Labels<'a> {
    /// A list of labels (histogram bins, sorted Pareto categories, box-and-whisker series).
    List(&'a [String]),
    /// `slots` slots: `data`'s category labels for the first `cats`, then `tail` (empty after a
    /// trendline forecast, "Total" for a waterfall's added total column).
    Cats { data: &'a ChartData, cats: usize, slots: usize, tail: &'a str },
}

impl<'a> Labels<'a> {
    /// The first `n` category labels of `data`.
    pub(super) fn cats(data: &'a ChartData, n: usize) -> Self {
        Labels::Cats { data, cats: n, slots: n, tail: "" }
    }
    pub(super) fn len(&self) -> usize {
        match self {
            Labels::List(l) => l.len(),
            Labels::Cats { slots, .. } => *slots,
        }
    }
    /// Label of slot `j`.
    pub(super) fn get(&self, j: usize) -> Cow<'a, str> {
        match *self {
            Labels::List(l) => Cow::Borrowed(l.get(j).map_or("", String::as_str)),
            Labels::Cats { data, cats, tail, .. } => {
                if j < cats {
                    cat_label(data, j)
                } else {
                    Cow::Borrowed(tail)
                }
            }
        }
    }
    /// Widest of the first 2,000 labels at `size`.
    pub(super) fn widest(&self, ctx: &Ctx, size: f32) -> f32 {
        (0..self.len().min(2000)).map(|j| ctx.tw(&self.get(j), size)).fold(0.0f32, f32::max)
    }
}

pub(super) enum CatAxis<'a> {
    /// Category labels and, for a multi-level axis, the outer levels (nearest the labels first;
    /// one entry per category, non-empty where a group starts; a missing entry counts as empty).
    /// With `on_marks` the first category stands at one end of the axis and the last one at the other.
    Labels {
        labels: Labels<'a>,
        outer: &'a [&'a [String]],
        on_marks: bool,
    },
    /// A data table supplies the labels below a vertical chart. Its stub must clear the plot.
    Table(Labels<'a>, f32),
    Numeric(ValAxis<'a>),
}

impl<'a> CatAxis<'a> {
    /// These labels, each one in the middle of its place.
    pub(super) fn of(labels: Labels<'a>) -> Self {
        CatAxis::Labels { labels, outer: &[], on_marks: false }
    }
    /// How many places for a category the axis has.
    pub(super) fn slots(&self) -> usize {
        match self {
            CatAxis::Labels { labels, .. } | CatAxis::Table(labels, _) => labels.len().max(1),
            CatAxis::Numeric(_) => 1,
        }
    }
}

/// Groups of an outer category level: `(first, end)` index pairs, a group starting at every
/// non-empty entry (and at the first category).
pub(super) fn level_groups(level: &[String], n: usize) -> Vec<(usize, usize)> {
    let mut starts: Vec<usize> = (0..n).filter(|&j| j == 0 || level.get(j).is_some_and(|t| !t.is_empty())).collect();
    starts.push(n);
    starts.windows(2).filter_map(|w| Some((*w.first()?, *w.get(1)?))).collect()
}

/// An axis of numbers.
pub(super) struct ValAxis<'a> {
    pub(super) scale: Scale,
    pub(super) fmt: &'a Fmt,
    pub(super) axis: &'a ChartAxis,
}

impl ValAxis<'_> {
    /// Its labels, each with the number where it stands.
    pub(super) fn labels(&self) -> Vec<(f64, String)> {
        let factor = self.axis.factor();
        let step = self.scale.precision().map(|step| step / factor);
        self.scale.ticks().into_iter().map(|v| (v, self.fmt.format(v / factor, step))).collect()
    }
}

pub(super) fn value_range(it: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    it.fold(None, |acc, v| match acc {
        None => Some((v, v)),
        Some((a, b)) => Some((a.min(v), b.max(v))),
    })
}
