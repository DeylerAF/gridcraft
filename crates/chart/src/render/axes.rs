//! The axes of a chart: where each one and its labels are, the lines of the grid, and the plot that they leave.

use gridcraft_core::Region;
use gridcraft_model::{AxisCrosses, AxisLabels, AxisMarks, AxisUnit, ChartAxis};

use super::frame::{Bx, CatAxis, Labels, ValAxis, level_groups};
use super::{AXIS, Chart, Ctx, GRID, HAIRLINE, HAlign, MINOR_GRID, PI, Prim, Scale, TEXT, VAlign};

/// How long the marks of an axis are, on each side of its line.
const MARK: f32 = 4.0;
/// The same for those between its labels.
const MINOR_MARK: f32 = 2.5;

// ---------------------------------------------------------------- the categories

/// Where the categories of a chart are along their axis.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cats {
    /// The end of the axis where the first one is.
    start: f32,
    /// From there to its other end, less than nothing when that is at the left or above.
    extent: f32,
    /// From one category to the next.
    step: f32,
    /// How many of these the axis has.
    steps: f64,
    /// How far from the start the first category is, in steps.
    first: f32,
}

impl Cats {
    /// `on_marks`: the first category stands at the start and the last one at the end, not in the middle of a place.
    fn new((start, extent): (f32, f32), slots: usize, on_marks: bool) -> Self {
        let on_marks = on_marks && slots > 1;
        let steps = if on_marks { slots - 1 } else { slots.max(1) };
        Cats { start, extent, step: extent / steps as f32, steps: steps as f64, first: if on_marks { 0.0 } else { 0.5 } }
    }
    /// The middle of category `j`.
    pub(super) fn center(&self, j: usize) -> f32 {
        self.start + (j as f32 + self.first) * self.step
    }
    /// How wide the place of a category is.
    pub(super) fn width(&self) -> f32 {
        self.step.abs()
    }
    /// Whether they go to the left, or up.
    pub(super) fn backward(&self) -> bool {
        self.step < 0.0
    }
    /// The edge between the places of the categories `j - 1` and `j`.
    pub(super) fn edge(&self, j: usize) -> f32 {
        self.start + j as f32 * self.step
    }
    /// Where the number `x` of a category is as a share of the axis; the first one has the number 1.
    pub(super) fn share(&self, x: f64) -> f64 {
        (x - 1.0 + f64::from(self.first)) / self.steps
    }
    /// The numbers at both ends of the axis.
    pub(super) fn window(&self) -> (f64, f64) {
        let from = 1.0 - f64::from(self.first);
        (from, from + self.steps)
    }
    /// The place of a share of the axis.
    pub(super) fn at(&self, share: f32) -> f32 {
        self.start + share * self.extent
    }
}

// ---------------------------------------------------------------- where an axis stands

/// Where an axis and its labels are across the other axis: 0 is its left end, or the lower one, and 1 the other.
#[derive(Clone, Copy, Debug)]
struct Stand {
    /// The axis itself.
    line: f32,
    /// Its outer side is the right one, or the upper one.
    far: bool,
    /// Its labels, and whether they go to the right of there, or above; none for an axis without labels.
    labels: Option<(f32, bool)>,
    /// How far its marks reach from it on its outer side.
    marks: f32,
}

impl Stand {
    /// `line` is where the axis crosses the other one, which may begin at the far end.
    fn of(axis: &ChartAxis, line: f32, reversed: bool) -> Self {
        let far = (axis.crosses == AxisCrosses::Max) != reversed;
        let edge = |high: bool| (if high { 1.0 } else { 0.0 }, high);
        let labels = axis.labelled().then(|| match axis.labels {
            AxisLabels::NextTo => (line, far),
            AxisLabels::High => edge(!reversed),
            AxisLabels::Low | AxisLabels::None => edge(reversed),
        });
        let out = |marks: AxisMarks, length: f32| if matches!(marks, AxisMarks::Out | AxisMarks::Cross) { length } else { 0.0 };
        let marks = if has_line(axis) { out(axis.marks, MARK).max(out(axis.minor_marks, MINOR_MARK)) } else { 0.0 };
        Stand { line, far, labels, marks }
    }
    /// Whether its labels stand in the plot, among what it shows.
    fn inside(&self) -> bool {
        self.labels.is_some_and(|(at, _)| at > 0.0 && at < 1.0)
    }
    /// How far its labels are from where they stand, besides the usual: they are not written over the marks.
    fn clear(&self) -> f32 {
        if self.labels == Some((self.line, self.far)) { self.marks } else { 0.0 }
    }
    /// The room its labels need outside of the plot, before it and after it, when they take `size` and the plot
    /// is about `across` wide.
    fn room(&self, size: f32, across: f32) -> (f32, f32) {
        match self.labels {
            Some((at, false)) => ((size - at * across).max(0.0), 0.0),
            Some((at, true)) => (0.0, (size - (1.0 - at) * across).max(0.0)),
            None => (0.0, 0.0),
        }
    }
    /// Where its labels begin above or below the plot's height that is theirs.
    fn below(&self, plot: Bx, gap: f32) -> Option<(f32, VAlign)> {
        let (at, far) = self.labels?;
        let (y, gap) = (plot.bottom() - at * plot.h, gap + self.clear());
        Some(if far { (y - gap, VAlign::Bottom) } else { (y + gap, VAlign::Top) })
    }
    /// The same at the left or the right.
    fn beside(&self, plot: Bx, gap: f32) -> Option<(f32, HAlign)> {
        let (at, far) = self.labels?;
        let (x, gap) = (plot.x + at * plot.w, gap + self.clear());
        Some(if far { (x + gap, HAlign::Left) } else { (x - gap, HAlign::Right) })
    }
}

/// Whether the labels of an axis, and its name with them, are at the right of the plot, or above it.
pub(super) fn is_far(axis: &ChartAxis, other: &ChartAxis) -> bool {
    match axis.labels {
        AxisLabels::Low => other.reversed,
        AxisLabels::High => !other.reversed,
        AxisLabels::NextTo | AxisLabels::None => (axis.crosses == AxisCrosses::Max) != other.reversed,
    }
}

/// Whether an axis of the categories has a line; the values of a chart have one when their file says so.
fn has_line(axis: &ChartAxis) -> bool {
    !axis.hidden && axis.line != Some(false)
}

/// Where an axis crosses the one of `slots` categories.
fn on_categories(crosses: AxisCrosses, slots: usize, reversed: bool) -> f32 {
    let at = match crosses {
        AxisCrosses::Auto | AxisCrosses::Min => 0.0,
        AxisCrosses::Max => 1.0,
        // before the category of this number
        AxisCrosses::At(n) if n.is_finite() => (((n - 1.0) / slots.max(1) as f64) as f32).clamp(0.0, 1.0),
        AxisCrosses::At(_) => 0.0,
    };
    if reversed { 1.0 - at } else { at }
}

/// Where an axis crosses the one of these numbers.
fn on_scale(crosses: AxisCrosses, scale: &Scale) -> f32 {
    scale.frac(scale.crossing(crosses)).clamp(0.0, 1.0)
}

// ---------------------------------------------------------------- the unit

/// What the units with a name are called, by the language of the region that the numbers of a chart are written in: hundreds,
/// thousands, millions, and thousands and millions of millions.
const UNIT_NAMES: [(&str, [&str; 5]); 14] = [
    ("en", ["Hundreds", "Thousands", "Millions", "Billions", "Trillions"]),
    ("es", ["Cientos", "Miles", "Millones", "Miles de millones", "Billones"]),
    ("de", ["Hunderte", "Tausende", "Millionen", "Milliarden", "Billionen"]),
    ("fr", ["Centaines", "Milliers", "Millions", "Milliards", "Billions"]),
    ("it", ["Centinaia", "Migliaia", "Milioni", "Miliardi", "Bilioni"]),
    ("nl", ["Honderden", "Duizenden", "Miljoenen", "Miljarden", "Biljoenen"]),
    ("pt-PT", ["Centenas", "Milhares", "Milhões", "Mil milhões", "Biliões"]),
    ("pt", ["Centenas", "Milhares", "Milhões", "Bilhões", "Trilhões"]),
    ("ru", ["Сотни", "Тысячи", "Миллионы", "Миллиарды", "Триллионы"]),
    ("cs", ["Stovky", "Tisíce", "Miliony", "Miliardy", "Biliony"]),
    ("ja", ["百", "千", "百万", "十億", "兆"]),
    ("ko", ["백", "천", "백만", "십억", "조"]),
    ("zh-TW", ["百", "千", "百萬", "十億", "兆"]),
    ("zh", ["百", "千", "百万", "十亿", "兆"]),
];

/// What a chart writes beside an axis whose numbers are so many times as big as its labels say.
fn unit_text(unit: Option<&AxisUnit>, region: &Region) -> Option<String> {
    let unit = unit?;
    let own = unit.label.as_deref()?.trim();
    if !own.is_empty() {
        return Some(own.to_string());
    }
    let place = match unit.named().map(|at| AxisUnit::NAMED[at].1) {
        Some("hundreds") => 0,
        Some("thousands") => 1,
        Some("millions") => 2,
        Some("billions") => 3,
        Some("trillions") => 4,
        _ => return Some(format!("x {}", gridcraft_core::number_to_text(unit.factor))),
    };
    let names = UNIT_NAMES.iter().find(|(language, _)| region.tag.starts_with(language)).or(UNIT_NAMES.first());
    names.map(|(_, names)| names[place].to_string())
}

// ---------------------------------------------------------------- the frame

/// Draws the grid and the axes of a chart; returns the box of its plot and where its categories are in it. With
/// `horizontal` the categories go up and the values to the right.
pub(super) fn frame(ctx: &mut Ctx, area: Bx, chart: &Chart, cat: CatAxis, y: &ValAxis, y2: Option<&ValAxis>, horizontal: bool) -> (Bx, Cats) {
    if horizontal { lying(ctx, area, chart, cat, y) } else { upright(ctx, area, chart, cat, y, y2) }
}

/// The widest of the labels of an axis of numbers.
fn widest(ctx: &Ctx, labels: &[(f64, String)], size: f32) -> f32 {
    labels.iter().map(|(_, t)| ctx.tw(t, size)).fold(0.0f32, f32::max)
}

/// Half of the label at an end of an axis of numbers that lies: that much of it is past the plot.
fn half_of_end(ctx: &Ctx, labels: &[(f64, String)], last: bool, size: f32, across: f32) -> f32 {
    let label = if last { labels.last() } else { labels.first() };
    label.map_or(0.0, |(_, t)| ctx.tw(t, size) / 2.0).min(across * 0.2)
}

/// An axis of values that go up.
struct Rising<'a> {
    axis: &'a ValAxis<'a>,
    stand: Stand,
    labels: Vec<(f64, String)>,
    /// How large the letters of its labels are.
    size: f32,
}

impl Rising<'_> {
    /// The room its labels need at both sides of the plot, when they take no more than this share of the chart.
    fn room(&self, ctx: &Ctx, area: Bx, most: f32) -> (f32, f32) {
        let size = (widest(ctx, &self.labels, self.size) + 6.0 + self.stand.clear()).min(area.w * most);
        self.stand.room(size, area.w)
    }
    /// Half of a label: the one at the top stands that much above the plot, and the one at the beginning below it.
    fn half(&self) -> f32 {
        if self.stand.labels.is_some() { self.size * 1.4 * 0.5 } else { 0.0 }
    }
    /// The name of its unit, and whether that is at the right of the chart.
    fn unit(&self, region: &Region) -> Option<(String, bool)> {
        let text = unit_text(self.axis.axis.unit.as_ref(), region).filter(|_| !self.axis.axis.hidden)?;
        Some((text, self.stand.labels.map_or(self.stand.far, |(_, far)| far)))
    }
    fn height(&self, plot: Bx, v: f64) -> f32 {
        plot.bottom() - self.axis.scale.frac(v) * plot.h
    }
    /// The small lines of its grid.
    fn small_grid(&self, ctx: &mut Ctx, plot: Bx) {
        if self.axis.axis.minor_grid {
            for v in self.axis.scale.minor_ticks(self.axis.axis.minor_step()) {
                ctx.hline(plot.x, plot.right(), self.height(plot, v), MINOR_GRID, HAIRLINE);
            }
        }
    }
    /// Its labels, and a line of the grid at each number of its scale.
    fn values(&self, ctx: &mut Ctx, plot: Bx, grid: bool) {
        let place = self.stand.beside(plot, 4.0);
        let every = every_row(&self.axis.scale, self.labels.len(), self.size, plot.h, self.axis.axis);
        for (i, (v, t)) in self.labels.iter().enumerate() {
            let y = self.height(plot, *v);
            if grid {
                ctx.hline(plot.x, plot.right(), y, GRID, HAIRLINE);
            }
            if let Some((x, align)) = place.filter(|_| i % every == 0) {
                ctx.text(x, y, t, self.size, TEXT, (align, VAlign::Middle));
            }
        }
    }
    /// Its line and its marks; `usual` is whether it has a line when nobody says so.
    fn line(&self, ctx: &mut Ctx, plot: Bx, usual: bool) {
        let axis = self.axis.axis;
        if axis.hidden || !axis.line.unwrap_or(usual) {
            return;
        }
        let x = plot.x + self.stand.line * plot.w;
        ctx.vline(x, plot.y, plot.bottom(), AXIS, HAIRLINE);
        let to = |values: Vec<f64>| values.into_iter().map(|v| self.height(plot, v)).collect::<Vec<f32>>();
        let (major, minor) = (to(self.axis.scale.ticks()), to(self.axis.scale.minor_ticks(axis.minor_step())));
        let out = if self.stand.far { 1.0 } else { -1.0 };
        for (at, (inner, outer)) in reaches((axis.marks, &major), (axis.minor_marks, &minor)) {
            ctx.hline(x - inner * out, x + outer * out, at, AXIS, HAIRLINE);
        }
    }
}

/// The axis under a chart whose values go up: of its categories, or of its x values.
struct Under<'a> {
    axis: &'a ChartAxis,
    cat: CatAxis<'a>,
    stand: Stand,
    /// The numbers of an axis of x values.
    labels: Vec<(f64, String)>,
    size: f32,
}

impl Under<'_> {
    /// The room it needs above the plot, and below it.
    fn room(&self, area: Bx) -> (f32, f32) {
        let levels = match &self.cat {
            CatAxis::Labels { outer, .. } => outer.len() as f32,
            _ => 0.0,
        };
        let (under, over) = self.stand.room(4.0 + self.stand.clear() + self.size * 1.4 * (levels + 1.0), area.h);
        (over, under)
    }
    /// The room at a side where no axis stands: half of its label that is at that end.
    fn end(&self, ctx: &Ctx, area: Bx, last: bool) -> f32 {
        if self.labels.is_empty() || self.stand.labels.is_none() {
            return 4.0;
        }
        half_of_end(ctx, &self.labels, last != self.axis.reversed, self.size, area.w)
    }
    /// The lines of its grid.
    fn grid(&self, ctx: &mut Ctx, plot: Bx, cats: &Cats) {
        let (major, minor) = grid_across(self.axis, &self.cat, cats, plot);
        for (places, color) in [(minor, MINOR_GRID), (major, GRID)] {
            for at in places {
                ctx.vline(at, plot.y, plot.bottom(), color, HAIRLINE);
            }
        }
    }
    /// Its line, its marks and its labels.
    fn draw(&self, ctx: &mut Ctx, plot: Bx, cats: &Cats) {
        let y = plot.bottom() - self.stand.line * plot.h;
        if has_line(self.axis) {
            ctx.hline(plot.x, plot.right(), y, AXIS, HAIRLINE);
            let (major, minor) = marks_across(self.axis, &self.cat, cats, plot);
            let up = if self.stand.far { -1.0 } else { 1.0 };
            for (at, (inner, outer)) in reaches((self.axis.marks, &major), (self.axis.minor_marks, &minor)) {
                ctx.vline(at, y - inner * up, y + outer * up, AXIS, HAIRLINE);
            }
        }
        let place = self.stand.below(plot, 3.0);
        match &self.cat {
            CatAxis::Table(..) => {}
            CatAxis::Labels { labels, outer, .. } => labels_under(ctx, self.axis, (labels, outer), cats, place),
            CatAxis::Numeric(axis) => {
                let slot = plot.w / self.labels.len().max(1) as f32;
                let k = (((widest(ctx, &self.labels, self.size) + 6.0) / slot.max(1e-3)).ceil() as usize).max(1);
                if let Some((y, align)) = place {
                    for (v, t) in self.labels.iter().step_by(k) {
                        ctx.text(plot.x + axis.scale.frac(*v) * plot.w, y, t, self.size, TEXT, (HAlign::Center, align));
                    }
                }
            }
        }
    }
}

/// The name of a unit to be written beside an axis that goes up: its text, the size of its letters and where its top is.
type UnitName = (String, f32, f32);

/// The plot that the axes of a chart whose values go up leave, and the names of their units.
fn plot_beside(ctx: &Ctx, area: Bx, under: &Under, first: &Rising, second: Option<&Rising>) -> (Bx, Vec<UnitName>) {
    let (before, after) = first.room(ctx, area, 0.4);
    let (before2, after2) = second.map_or((0.0, 0.0), |second| second.room(ctx, area, 0.3));
    let outside = |side: f32, last: bool| if side > 0.0 { side } else { under.end(ctx, area, last) };
    let (mut left, mut right) = (outside(before.max(before2), false), outside(after.max(after2), true));
    if let CatAxis::Table(_, stub) = &under.cat {
        left = left.max(*stub);
    }
    let mut names = Vec::new();
    for axis in [Some(first), second].into_iter().flatten() {
        let Some((text, at_right)) = axis.unit(ctx.region) else { continue };
        let row = axis.size * 1.4 + 2.0;
        names.push((text, axis.size, if at_right { area.right() - row } else { area.x }));
        if at_right { right += row } else { left += row }
    }
    let (over, below) = under.room(area);
    let half = second.map_or(0.0, Rising::half).max(first.half());
    let ends = if half > 0.0 { half } else { 4.0 };
    let (top, below) = (ends.max(over), if below > 0.0 { below } else { ends });
    (Bx { x: area.x + left, y: area.y + top, w: area.w - left - right, h: area.h - top - below }, names)
}

/// The frame of a chart whose values go up.
fn upright(ctx: &mut Ctx, area: Bx, chart: &Chart, cat: CatAxis, y: &ValAxis, y2: Option<&ValAxis>) -> (Bx, Cats) {
    let x = &chart.axes.x;
    let slots = cat.slots();
    let crossed = |crosses: AxisCrosses| match &cat {
        CatAxis::Numeric(axis) => on_scale(crosses, &axis.scale),
        _ => on_categories(crosses, slots, x.reversed),
    };
    let stand = |axis: &ValAxis| Stand::of(axis.axis, crossed(axis.axis.crosses), x.reversed);
    let first = Rising { axis: y, stand: stand(y), labels: y.labels(), size: ctx.sz.y.labels };
    let second = y2.map(|axis| Rising { axis, stand: stand(axis), labels: axis.labels(), size: ctx.sz.y2.labels });
    let labels = match &cat {
        CatAxis::Numeric(axis) => axis.labels(),
        _ => Vec::new(),
    };
    let on_marks = matches!(cat, CatAxis::Labels { on_marks: true, .. });
    // The line of the values: a scatter chart made here has one where its x is zero.
    let zero = matches!(&cat, CatAxis::Numeric(axis) if axis.scale.min <= 0.0 && axis.scale.max >= 0.0);
    let under = Under { axis: x, cat, stand: Stand::of(x, on_scale(x.crosses, &y.scale), y.scale.reversed), labels, size: ctx.sz.x.labels };

    let (plot, names) = plot_beside(ctx, area, &under, &first, second.as_ref());
    let cats = Cats::new(if x.reversed { (plot.right(), -plot.w) } else { (plot.x, plot.w) }, slots, on_marks);
    if !plot.ok() {
        return (plot, cats);
    }
    let from = ctx.out.len();
    let values = [Some(&first), second.as_ref()];
    values.into_iter().flatten().for_each(|axis| axis.small_grid(ctx, plot));
    if let Some(second) = second.as_ref().filter(|second| second.axis.axis.grid) {
        for v in second.axis.scale.ticks() {
            ctx.hline(plot.x, plot.right(), second.height(plot, v), GRID, HAIRLINE);
        }
    }
    under.grid(ctx, plot, &cats);
    first.values(ctx, plot, chart.gridlines);
    if let Some(second) = &second {
        second.values(ctx, plot, false);
    }
    under.draw(ctx, plot, &cats);
    first.line(ctx, plot, zero);
    if let Some(second) = &second {
        second.line(ctx, plot, false);
    }
    if under.stand.inside() || values.into_iter().flatten().any(|axis| axis.stand.inside()) {
        ctx.lift(from);
    }
    for (text, size, at) in names {
        let text = ctx.fit(&text, size, plot.h);
        let half = ctx.tw(&text, size) / 2.0;
        ctx.turned(at, plot.y + half, &text, size);
    }
    (plot, cats)
}

/// The frame of a chart whose values go to the right.
fn lying(ctx: &mut Ctx, area: Bx, chart: &Chart, cat: CatAxis, y: &ValAxis) -> (Bx, Cats) {
    let x = &chart.axes.x;
    let (ls, ys) = (ctx.sz.x.labels, ctx.sz.y.labels);
    let yh = ys * 1.4;
    let (labels, outer, stub, on_marks): (Labels, &[&[String]], f32, bool) = match cat {
        CatAxis::Labels { labels, outer, on_marks } => (labels, outer, 0.0, on_marks),
        CatAxis::Table(labels, stub) => (labels, &[], stub, false),
        CatAxis::Numeric(..) => (Labels::List(&[]), &[], 0.0, false),
    };
    let n = labels.len().max(1);
    let ylabels = y.labels();
    let stands = Stand::of(y.axis, on_categories(y.axis.crosses, n, x.reversed), x.reversed);
    let beside = Stand::of(x, on_scale(x.crosses, &y.scale), y.scale.reversed);

    let lw = (labels.widest(ctx, ls) + 6.0).min(area.w * 0.35);
    // Outer levels stand in columns outside of the labels, each as wide as its longest name.
    let level_w: Vec<f32> =
        outer.iter().map(|l| (l.iter().take(2000).map(|t| ctx.tw(t, ls)).fold(0.0f32, f32::max) + 6.0).min(area.w * 0.15)).collect();
    let (left, right) = beside.room(lw + level_w.iter().sum::<f32>() + beside.clear(), area.w);
    let end = |last: bool| if stands.labels.is_some() { half_of_end(ctx, &ylabels, last != y.scale.reversed, ys, area.w) + 2.0 } else { 2.0 };
    let left = if left > 0.0 { left } else { end(false) }.max(stub);
    let right = right.max(end(true));
    let unit = unit_text(y.axis.unit.as_ref(), ctx.region).filter(|_| !y.axis.hidden);
    let row = if unit.is_some() { yh } else { 0.0 };
    let (under, over) = stands.room(yh + 4.0 + stands.clear() + row, area.h);
    let (top, under) = (over.max(2.0), under.max(2.0));
    let plot = Bx { x: area.x + left, y: area.y + top, w: area.w - left - right, h: area.h - top - under };
    let cats = Cats::new(if x.reversed { (plot.y, plot.h) } else { (plot.bottom(), -plot.h) }, n, on_marks);
    if !plot.ok() {
        return (plot, cats);
    }

    let from = ctx.out.len();
    let across = |v: f64| plot.x + y.scale.frac(v) * plot.w;
    if y.axis.minor_grid {
        for v in y.scale.minor_ticks(y.axis.minor_step()) {
            ctx.vline(across(v), plot.y, plot.bottom(), MINOR_GRID, HAIRLINE);
        }
    }
    if x.grid {
        for at in edges(&cats) {
            ctx.hline(plot.x, plot.right(), at, GRID, HAIRLINE);
        }
    }
    let vw = widest(ctx, &ylabels, ys);
    let slot = plot.w / ylabels.len().max(1) as f32;
    let k = (((vw + 6.0) / slot.max(1e-3)).ceil() as usize).max(1);
    let place = stands.below(plot, 3.0);
    for (i, (v, t)) in ylabels.iter().enumerate() {
        let xx = across(*v);
        if chart.gridlines {
            ctx.vline(xx, plot.y, plot.bottom(), GRID, HAIRLINE);
        }
        if let Some((yy, align)) = place.filter(|_| i % k == 0) {
            ctx.text(xx, yy, t, ys, TEXT, (HAlign::Center, align));
        }
    }
    let x0 = plot.x + beside.line * plot.w;
    if has_line(x) {
        ctx.vline(x0, plot.y, plot.bottom(), AXIS, HAIRLINE);
        let (major, minor) = marks_of_categories(x, &cats, n);
        let out = if beside.far { 1.0 } else { -1.0 };
        for (at, (inner, outer)) in reaches((x.marks, &major), (x.minor_marks, &minor)) {
            ctx.hline(x0 - inner * out, x0 + outer * out, at, AXIS, HAIRLINE);
        }
    }
    if let Some(place) = beside.beside(plot, 4.0) {
        labels_beside(ctx, x, (&labels, outer), &cats, place, (lw, &level_w));
    }
    if !y.axis.hidden && y.axis.line == Some(true) {
        let y0 = plot.bottom() - stands.line * plot.h;
        ctx.hline(plot.x, plot.right(), y0, AXIS, HAIRLINE);
        let to = |values: Vec<f64>| values.into_iter().map(across).collect::<Vec<f32>>();
        let (major, minor) = (to(y.scale.ticks()), to(y.scale.minor_ticks(y.axis.minor_step())));
        let up = if stands.far { -1.0 } else { 1.0 };
        for (at, (inner, outer)) in reaches((y.axis.marks, &major), (y.axis.minor_marks, &minor)) {
            ctx.vline(at, y0 - inner * up, y0 + outer * up, AXIS, HAIRLINE);
        }
    }
    if stands.inside() || beside.inside() {
        ctx.lift(from);
    }
    if let (Some(unit), Some((yy, align))) = (unit, stands.below(plot, 3.0 + yh)) {
        ctx.text(plot.right(), yy, &unit, ys, TEXT, (HAlign::Right, align));
    }
    (plot, cats)
}

/// Every how many labels of an axis that goes up one is drawn: all of them, unless the axis has more than the
/// numbers of the chart would give it and they do not fit.
fn every_row(scale: &Scale, labels: usize, size: f32, height: f32, axis: &ChartAxis) -> usize {
    if axis.major_step().is_none() && axis.bounds() == (None, None) && scale.log.is_none() {
        return 1;
    }
    let row = height / labels.saturating_sub(1).max(1) as f32;
    ((size * 1.1 / row.max(1e-3)).ceil() as usize).clamp(1, labels.max(1))
}

/// Where a chart that goes up has lines of the grid of its categories, or of its x values, and small ones.
fn grid_across(x: &ChartAxis, cat: &CatAxis, cats: &Cats, plot: Bx) -> (Vec<f32>, Vec<f32>) {
    let to = |scale: &Scale, values: Vec<f64>| values.into_iter().map(|v| plot.x + scale.frac(v) * plot.w).collect();
    match cat {
        CatAxis::Numeric(ValAxis { scale, .. }) => (
            if x.grid { to(scale, scale.ticks()) } else { Vec::new() },
            if x.minor_grid { to(scale, scale.minor_ticks(x.minor_step())) } else { Vec::new() },
        ),
        _ => (if x.grid { edges(cats) } else { Vec::new() }, Vec::new()),
    }
}

/// The edges between the categories, those at both ends too; none when they are closer than a line is wide.
fn edges(cats: &Cats) -> Vec<f32> {
    if cats.width() < 2.0 * HAIRLINE { Vec::new() } else { (0..=cats.steps as usize).map(|j| cats.edge(j)).collect() }
}

/// The places of the marks of an axis of categories, and of those between them.
fn marks_of_categories(x: &ChartAxis, cats: &Cats, slots: usize) -> (Vec<f32>, Vec<f32>) {
    let major = if x.marks == AxisMarks::None { Vec::new() } else { edges(cats) };
    let minor = if x.minor_marks == AxisMarks::None || cats.width() < 4.0 * HAIRLINE {
        Vec::new()
    } else {
        (0..slots).map(|j| cats.edge(j) + (cats.edge(j + 1) - cats.edge(j)) / 2.0).collect()
    };
    (major, minor)
}

/// The same for the axis under a chart that goes up, which may be one of numbers.
fn marks_across(x: &ChartAxis, cat: &CatAxis, cats: &Cats, plot: Bx) -> (Vec<f32>, Vec<f32>) {
    let CatAxis::Numeric(axis) = cat else { return marks_of_categories(x, cats, cat.slots()) };
    let to = |values: Vec<f64>| values.into_iter().map(|v| plot.x + axis.scale.frac(v) * plot.w).collect();
    (to(axis.scale.ticks()), to(axis.scale.minor_ticks(x.minor_step())))
}

/// The marks of an axis: where each one is along it, and how far it reaches to the inside and to the outside.
fn reaches<'a>(major: (AxisMarks, &'a [f32]), minor: (AxisMarks, &'a [f32])) -> impl Iterator<Item = (f32, (f32, f32))> + 'a {
    [(major, MARK), (minor, MINOR_MARK)].into_iter().flat_map(|((marks, places), length)| {
        let reach = match marks {
            AxisMarks::None => None,
            AxisMarks::In => Some((length, 0.0)),
            AxisMarks::Out => Some((0.0, length)),
            AxisMarks::Cross => Some((length, length)),
        };
        reach.into_iter().flat_map(|reach| places.iter().map(move |at| (*at, reach)))
    })
}

/// The labels of the categories under a chart that goes up, or above it, and the names of their groups.
fn labels_under(ctx: &mut Ctx, x: &ChartAxis, (labels, outer): (&Labels, &[&[String]]), cats: &Cats, place: Option<(f32, VAlign)>) {
    let Some((y, align)) = place else { return };
    let ls = ctx.sz.x.labels;
    let lh = ls * 1.4;
    let n = labels.len().max(1);
    let cw = cats.width();
    let k = match x.label_every {
        Some(every) => every as usize,
        None => ((labels.widest(ctx, ls) + 6.0) / cw.max(1e-3)).ceil() as usize,
    };
    let k = k.clamp(1, n);
    for j in (0..labels.len()).step_by(k) {
        let t = ctx.fit(&labels.get(j), ls, cw * k as f32 - 2.0);
        ctx.text(cats.center(j), y, &t, ls, TEXT, (HAlign::Center, align));
    }
    // Outer levels, one row each outside of the labels: a group's name centred over its
    // categories, and a separator at each group boundary through the rows.
    let out = if align == VAlign::Bottom { -1.0 } else { 1.0 };
    let edge = y - 3.0 * out;
    for (i, level) in outer.iter().enumerate() {
        let row = y + lh * (i as f32 + 1.0) * out;
        let end = row + (lh - 2.0) * out;
        for (first, last) in level_groups(level, n) {
            let (x0, x1) = (cats.edge(first), cats.edge(last));
            if let Some(t) = level.get(first).filter(|t| !t.is_empty()) {
                let t = ctx.fit(t, ls, (x1 - x0).abs() - 2.0);
                ctx.text((x0 + x1) / 2.0, row, &t, ls, TEXT, (HAlign::Center, align));
            }
            if first > 0 {
                ctx.vline(x0, edge.min(end), edge.max(end), AXIS, HAIRLINE);
            }
        }
        ctx.vline(cats.at(1.0), edge.min(end), edge.max(end), AXIS, HAIRLINE);
    }
}

/// The labels of the categories at the left of a chart that lies, or at its right, and the names of their groups.
fn labels_beside(
    ctx: &mut Ctx,
    x: &ChartAxis,
    (labels, outer): (&Labels, &[&[String]]),
    cats: &Cats,
    (at, align): (f32, HAlign),
    (lw, level_w): (f32, &[f32]),
) {
    let ls = ctx.sz.x.labels;
    let n = labels.len().max(1);
    let k = x.label_every.map_or_else(|| (ls * 1.4 / cats.width().max(1e-3)).ceil() as usize, |every| every as usize).clamp(1, n);
    for j in (0..labels.len()).step_by(k) {
        let t = ctx.fit(&labels.get(j), ls, lw - 6.0);
        ctx.text(at, cats.center(j), &t, ls, TEXT, (align, VAlign::Middle));
    }
    // Outer levels: a group's name centred beside its categories, separators at the
    // boundaries running to the axis.
    let out = if align == HAlign::Left { 1.0 } else { -1.0 };
    let edge = at - 4.0 * out;
    let mut from = edge + lw * out;
    for (level, w) in outer.iter().zip(level_w) {
        let to = from + w * out;
        for (first, last) in level_groups(level, n) {
            let (y0, y1) = (cats.edge(last), cats.edge(first));
            if let Some(t) = level.get(first).filter(|t| !t.is_empty()) {
                let t = ctx.fit(t, ls, w - 4.0);
                ctx.text((from + to) / 2.0, (y0 + y1) / 2.0, &t, ls, TEXT, (HAlign::Center, VAlign::Middle));
            }
            if first > 0 {
                ctx.hline(to.min(edge), to.max(edge), y1, AXIS, HAIRLINE);
            }
        }
        ctx.hline(to.min(edge), to.max(edge), cats.at(1.0), AXIS, HAIRLINE);
        from = to;
    }
}

impl Ctx<'_> {
    /// Draws the texts that were written since `from` over what comes after them.
    fn lift(&mut self, from: usize) {
        let drawn = self.out.split_off(from.min(self.out.len()));
        let (texts, rest): (Vec<Prim>, Vec<Prim>) = drawn.into_iter().partition(|prim| matches!(prim, Prim::Text { .. }));
        self.out.extend(rest);
        self.over.extend(texts);
    }
    /// Text that goes up, centred at `y`, with its top at `x`.
    pub(super) fn turned(&mut self, x: f32, y: f32, text: &str, size: f32) {
        if !text.is_empty() {
            let (align, valign, rotation) = (HAlign::Center, VAlign::Top, -PI / 2.0);
            self.out.push(Prim::Text { x, y, text: text.to_string(), size, color: TEXT, bold: false, align, valign, rotation });
        }
    }
}
