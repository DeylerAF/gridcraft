//! A sparkline as its group says it is plotted and drawn: from its cells, on the scale its group has,
//! in the look it was given.

use std::collections::HashMap;

use gridcraft_model::{Color, Sheet, Sparkline, SparklineAxis, SparklineColors, SparklineEmpty, SparklineKind, SparklineLook, Theme, Workbook};

use crate::render::{MAX_MARKERS, MIN_BAR_PX, finalize};
use crate::resolve::{MAX_POINTS, shown};
use crate::{Prim, Rgba};

/// Pixels in a point.
const PX: f32 = 96.0 / 72.0;

/// The values of a sparkline as they are plotted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SparklineData {
    /// One for each point; `None` is a gap.
    pub values: Vec<Option<f64>>,
    /// The day of each point, in order, where its group has a date axis.
    pub days: Option<Vec<f64>>,
    /// The ends of the scale its group sets; the values' own ones where it sets none.
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
}

/// The least and the greatest value of the groups of sparklines that share their scale, by sheet and
/// group. They are worked out once: start again when the workbook changes.
#[derive(Debug, Default)]
pub struct SparklineScales(HashMap<(usize, usize), Option<(f64, f64)>>);

impl SparklineScales {
    fn of(&mut self, wb: &Workbook, index: usize, sheet: &Sheet, group: usize) -> Option<(f64, f64)> {
        *self.0.entry((index, group)).or_insert_with(|| {
            let members = sheet.sparklines.iter().filter(|sp| sp.group.is_some_and(|g| g.id == group));
            members.filter_map(|sp| ends(&plotted(wb, index, sp).0)).reduce(|(lo, hi), (least, most)| (lo.min(least), hi.max(most)))
        })
    }
}

/// The least and the greatest of the values.
fn ends(values: &[Option<f64>]) -> Option<(f64, f64)> {
    values.iter().flatten().fold(None, |ends, v| Some(ends.map_or((*v, *v), |(lo, hi): (f64, f64)| (lo.min(*v), hi.max(*v)))))
}

/// The points of a sparkline, and their days where it has a date axis: then without the ones that have
/// no day, in the order of the days.
fn plotted(wb: &Workbook, sheet: usize, sp: &Sparkline) -> (Vec<Option<f64>>, Option<Vec<f64>>) {
    let far = |v: Option<f64>| v.map(|v| v.clamp(-1e300, 1e300));
    let Some(dates) = sp.look.as_ref().and_then(|look| look.dates.as_deref()) else {
        let points = shown::points(wb, sheet, &sp.source, MAX_POINTS, sp.shows_hidden(), sp.empty());
        return (points.unwrap_or_default().into_iter().map(far).collect(), None);
    };
    let points = shown::dated_points(wb, sheet, (&sp.source, dates), MAX_POINTS, sp.shows_hidden(), sp.empty());
    let mut points: Vec<(f64, Option<f64>)> = points.into_iter().filter_map(|(day, value)| Some((far(day)?, far(value)))).collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (days, values) = points.into_iter().unzip();
    (values, Some(days))
}

/// The values of sparkline `sp` of sheet `sheet`, on the scale its group has.
pub fn resolve_sparkline(wb: &Workbook, sheet: usize, sp: &Sparkline, scales: &mut SparklineScales) -> SparklineData {
    let (values, days) = plotted(wb, sheet, sp);
    let mut end = |axis: Option<SparklineAxis>, of: fn((f64, f64)) -> f64| match axis {
        Some(SparklineAxis::Custom(end)) => end.filter(|end| end.is_finite()),
        Some(SparklineAxis::Group) => sp.group.and_then(|group| scales.of(wb, sheet, wb.sheet(sheet)?, group.id)).map(of),
        Some(SparklineAxis::Individual) | None => None,
    };
    let minimum = end(sp.group.and_then(|group| group.minimum), |ends| ends.0);
    let maximum = end(sp.group.and_then(|group| group.maximum), |ends| ends.1);
    SparklineData { values, days, minimum, maximum }
}

/// Draws a sparkline into a `w`×`h` box at the origin, in pixels, where `zoom` is how many of them
/// one of 96 to the inch is. With `each_bar` the narrowest columns are not put together, for a
/// drawing that can be enlarged.
pub fn draw_sparkline(sp: &Sparkline, data: &SparklineData, theme: &Theme, (w, h): (f32, f32), zoom: f32, each_bar: bool) -> Vec<Prim> {
    if !(w.is_finite() && h.is_finite() && zoom.is_finite()) || w < 1.0 || h < 1.0 || w > 1e6 || h > 1e6 || zoom <= 0.0 {
        return vec![];
    }
    let Some((least, most)) = ends(&data.values) else { return vec![] };
    let look = sp.looks();
    let rgba = |color: Color| color.resolve(theme).map(|[r, g, b]| [r, g, b, 0xFF]);
    let color = rgba(sp.color).or_else(|| rgba(SparklineColors::SERIES)).unwrap_or([0, 0, 0, 0xFF]);
    let weight = (look.line_weight() as f32 * PX * zoom).min(h);
    let dot = ((h * 0.08).clamp(1.0, 3.0)).max(weight * 1.25);
    let line = sp.kind == SparklineKind::Line;
    let dotted = line && (sp.markers || data.values.len() == 1 || look.high || look.low || look.first || look.last || look.negative);
    let pad = (h * 0.1).clamp(0.5, 2.0).max(if dotted { dot } else { 0.0 }).min(h * 0.25).min(w * 0.25);
    let ends = match sp.kind {
        SparklineKind::WinLoss => (-1.0, 1.0),
        _ => {
            let (lo, hi) = (data.minimum.unwrap_or(least), data.maximum.unwrap_or(most));
            // an end set by hand can be past the other one: that one gives way
            if lo <= hi {
                (lo, hi)
            } else if data.minimum.is_some() {
                (lo, lo)
            } else {
                (hi, hi)
            }
        }
    };
    let plot = Plot {
        kind: sp.kind,
        ends,
        left: pad,
        top: pad,
        width: (w - 2.0 * pad).max(0.5),
        height: (h - 2.0 * pad).max(0.5),
        slots: Slots::of(data),
        backwards: look.right_to_left.then_some(w),
        zoom,
    };
    let marks = Marks::new(&look, &data.values, (least, most), &rgba);
    let mut out = Vec::new();
    if look.axis && ends.0 < 0.0 && ends.1 > 0.0 {
        let y = plot.y(0.0);
        let own = look.colors.axis.unwrap_or(SparklineColors::AXIS);
        let color = rgba(own).unwrap_or([0, 0, 0, 0xFF]);
        out.push(Prim::Line { pts: vec![[pad, y], [w - pad, y]], color, width: zoom.clamp(0.75, 4.0), dash: false });
    }
    if line {
        plot.line(&data.values, sp.empty() == SparklineEmpty::Span, (color, weight), &mut out);
        let own = look.colors.markers.and_then(rgba).unwrap_or(color);
        let each = (sp.markers || data.values.len() == 1).then_some(if sp.markers { own } else { color });
        plot.dots(&data.values, each, &marks, dot, &mut out);
    } else {
        plot.bars(&data.values, color, &marks, each_bar, &mut out);
    }
    finalize(out, w, h)
}

/// The colour of the points that have one of their own.
struct Marks {
    first: Option<(usize, Rgba)>,
    last: Option<(usize, Rgba)>,
    high: Option<(f64, Rgba)>,
    low: Option<(f64, Rgba)>,
    negative: Option<Rgba>,
}

impl Marks {
    fn new(look: &SparklineLook, values: &[Option<f64>], (least, most): (f64, f64), rgba: &dyn Fn(Color) -> Option<Rgba>) -> Marks {
        let own = |on: bool, color: Option<Color>| if on { color.and_then(rgba).or_else(|| rgba(SparklineColors::SET_OFF)) } else { None };
        let colors = &look.colors;
        Marks {
            first: values.iter().position(Option::is_some).zip(own(look.first, colors.first)),
            last: values.iter().rposition(Option::is_some).zip(own(look.last, colors.last)),
            high: own(look.high, colors.high).map(|color| (most, color)),
            low: own(look.low, colors.low).map(|color| (least, color)),
            negative: own(look.negative, colors.negative),
        }
    }

    /// The one of the point at `index`: where it is several of them, the highest and the lowest go
    /// before the ends, and these before the ones below zero.
    fn of(&self, index: usize, value: f64) -> Option<Rgba> {
        let is = |mark: Option<(f64, Rgba)>| mark.filter(|(at, _)| *at == value).map(|(_, color)| color);
        let at = |mark: Option<(usize, Rgba)>| mark.filter(|(at, _)| *at == index).map(|(_, color)| color);
        is(self.high).or_else(|| is(self.low)).or_else(|| at(self.first)).or_else(|| at(self.last)).or(self.negative.filter(|_| value < 0.0))
    }
}

/// Where the points go along the plot, as parts of its width.
enum Slots<'a> {
    /// One after the other.
    Each(usize),
    /// By their days, of which there are `units` from the first to the last one, each as long as the
    /// shortest time between two of them.
    Days { days: &'a [f64], first: f64, unit: f64, units: f64 },
}

impl<'a> Slots<'a> {
    /// A day is not narrower than this part of the plot.
    const MAX_UNITS: f64 = 100_000.0;

    fn of(data: &'a SparklineData) -> Slots<'a> {
        let Some(days) = data.days.as_deref() else { return Slots::Each(data.values.len()) };
        let (first, last) = (days.first().copied().unwrap_or_default(), days.last().copied().unwrap_or_default());
        let steps = days.windows(2).filter_map(|pair| Some(pair.last()? - pair.first()?)).filter(|step| *step > 0.0);
        let shortest = steps.fold(f64::INFINITY, f64::min);
        let span = last - first;
        let unit = if shortest.is_finite() { shortest.max(span / Slots::MAX_UNITS) } else { 1.0 };
        Slots::Days { days, first, unit, units: span / unit }
    }

    /// How many columns there is room for.
    fn count(&self) -> f64 {
        match self {
            Slots::Each(count) => (*count).max(1) as f64,
            Slots::Days { units, .. } => units + 1.0,
        }
    }

    /// The place of a point, counted in columns.
    fn place(&self, index: usize) -> f64 {
        match self {
            Slots::Each(_) => index as f64,
            Slots::Days { days, first, unit, .. } => (days.get(index).copied().unwrap_or(*first) - first) / unit,
        }
    }
}

struct Plot<'a> {
    kind: SparklineKind,
    ends: (f64, f64),
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    slots: Slots<'a>,
    /// The width of the box where the first point is at the right.
    backwards: Option<f32>,
    zoom: f32,
}

impl Plot<'_> {
    /// Where a value is; the ones past the ends of the scale are past the ends of the plot too.
    fn y(&self, value: f64) -> f32 {
        let (lo, hi) = self.ends;
        let part = if hi > lo { ((value - lo) / (hi - lo)).clamp(-1e6, 1e6) as f32 } else { 0.5 };
        self.top + self.height - part * self.height
    }

    /// The middle of a point of a line, which goes from one end of the plot to the other.
    fn x(&self, index: usize) -> f32 {
        let last = self.slots.count() - 1.0;
        let part = if last > 0.0 { (self.slots.place(index) / last) as f32 } else { 0.5 };
        self.turned(self.left + part * self.width, 0.0)
    }

    /// The left side of something `wide` that starts at `x`, seen from the end the points start at.
    fn turned(&self, x: f32, wide: f32) -> f32 {
        self.backwards.map_or(x, |w| w - x - wide)
    }

    /// The line through the values, broken at the gaps unless it goes across them.
    fn line(&self, values: &[Option<f64>], across: bool, (color, width): (Rgba, f32), out: &mut Vec<Prim>) {
        let points = values.iter().enumerate().map(|(index, value)| value.map(|value| (index, value)));
        let runs: Vec<Vec<(usize, f64)>> = if across {
            vec![points.flatten().collect()]
        } else {
            points.collect::<Vec<_>>().split(Option::is_none).map(|run| run.iter().flatten().copied().collect()).collect()
        };
        for run in runs.into_iter().filter(|run| run.len() > 1) {
            let points = thinned(&run, |index| self.x(index), |value| self.y(value));
            for pts in within(points, self.top, self.top + self.height) {
                out.push(Prim::Line { pts, color, width, dash: false });
            }
        }
    }

    /// The dots on a line: on every point in the colour `each`, and on the ones that are set off.
    fn dots(&self, values: &[Option<f64>], each: Option<Rgba>, marks: &Marks, r: f32, out: &mut Vec<Prim>) {
        let step = (values.len() / 500).max(1);
        let (mut plain, mut set_off) = (Vec::new(), Vec::new());
        let mut last = None;
        for (index, value) in values.iter().enumerate().filter_map(|(index, value)| Some((index, (*value)?))) {
            if value < self.ends.0 || value > self.ends.1 {
                continue;
            }
            let at = [self.x(index), self.y(value)];
            let dot = |fill| Prim::Circle { cx: at[0], cy: at[1], r, fill: Some(fill), stroke: None };
            if let Some(color) = marks.of(index, value) {
                // the ones on one pixel are one
                let place = Some((at[0].round() as i32, at[1].round() as i32, color));
                if place != last && set_off.len() < MAX_MARKERS {
                    set_off.push(dot(color));
                    last = place;
                }
            } else if let Some(color) = each.filter(|_| index % step == 0) {
                plain.push(dot(color));
            }
        }
        out.append(&mut plain);
        out.append(&mut set_off);
    }

    /// The columns from zero, or from the end of the scale that is nearest to it.
    fn bars(&self, values: &[Option<f64>], color: Rgba, marks: &Marks, each_bar: bool, out: &mut Vec<Prim>) {
        let slot = self.width / self.slots.count() as f32;
        let wide = (slot * 0.8).max(MIN_BAR_PX);
        let (lo, hi) = self.ends;
        let win = self.kind == SparklineKind::WinLoss;
        let zero = 0.0_f64.clamp(lo, hi);
        // values that are all the same fill the plot, on their side of zero
        let flat = hi <= lo;
        let base = match flat {
            true if lo >= 0.0 => self.top + self.height,
            true => self.top,
            false => self.y(zero),
        };
        // the least one can be seen too
        let least = self.zoom.max(0.5).min(self.height * 0.25);
        let (mut plain, mut set_off): (Bars, Bars) = Default::default();
        for (index, value) in values.iter().enumerate().filter_map(|(index, value)| Some((index, (*value)?))) {
            if win && value == 0.0 {
                continue;
            }
            let shown = if win { value.signum() } else { value.clamp(lo, hi) };
            let below = shown < zero || (shown == zero && hi <= 0.0 && lo < 0.0);
            let high = match flat {
                true if value == 0.0 => least,
                true => self.height,
                false => (self.y(shown) - base).abs().max(least),
            };
            let x = self.turned(self.left + self.slots.place(index) as f32 * slot + (slot - wide) / 2.0, wide);
            let bar = [x, if below { base } else { base - high }, wide, high];
            match marks.of(index, value) {
                Some(own) => set_off.push(own, bar),
                None => plain.push(color, bar),
            }
        }
        let merge = !each_bar && slot <= MIN_BAR_PX;
        plain.draw(merge, out);
        set_off.draw(merge, out);
    }
}

/// Columns, each with its colour.
#[derive(Default)]
struct Bars(Vec<(Rgba, [f32; 4])>);

impl Bars {
    fn push(&mut self, color: Rgba, bar: [f32; 4]) {
        self.0.push((color, bar));
    }

    /// With `merge` the ones of a colour that start on one pixel are one, as high as the highest.
    fn draw(self, merge: bool, out: &mut Vec<Prim>) {
        let mut open: Vec<(Rgba, [f32; 4])> = Vec::new();
        let rect = |(color, [x, y, w, h]): (Rgba, [f32; 4])| Prim::Rect { x, y, w, h, fill: Some(color), stroke: None, radius: 0.0 };
        if !merge {
            out.extend(self.0.into_iter().map(rect));
            return;
        }
        for (color, bar) in self.0 {
            match open.iter_mut().find(|(of, _)| *of == color) {
                Some((_, wide)) if wide[0].floor() == bar[0].floor() && bar[0] <= wide[0] + wide[2] + 1e-3 && wide[0] <= bar[0] + bar[2] + 1e-3 => {
                    let (left, right) = (wide[0].min(bar[0]), (wide[0] + wide[2]).max(bar[0] + bar[2]));
                    let (top, bottom) = (wide[1].min(bar[1]), (wide[1] + wide[3]).max(bar[1] + bar[3]));
                    *wide = [left, top, right - left, bottom - top];
                }
                Some(last) => out.push(rect(std::mem::replace(last, (color, bar)))),
                None => open.push((color, bar)),
            }
        }
        out.extend(open.into_iter().map(rect));
    }
}

/// The points of a line on the plot. Of a very long one only the first, the lowest, the highest and the
/// last of each column of pixels, so that a single spike still shows.
fn thinned(run: &[(usize, f64)], x: impl Fn(usize) -> f32, y: impl Fn(f64) -> f32) -> Vec<[f32; 2]> {
    const MOST: usize = 4000;
    if run.len() <= MOST {
        return run.iter().map(|(index, value)| [x(*index), y(*value)]).collect();
    }
    let mut pts = Vec::new();
    for column in run.chunk_by(|a, b| x(a.0).floor() == x(b.0).floor()) {
        let value = |at: &usize| column.get(*at).map_or(0.0, |(_, value)| *value);
        let lowest = (0..column.len()).min_by(|a, b| value(a).total_cmp(&value(b))).unwrap_or_default();
        let highest = (0..column.len()).max_by(|a, b| value(a).total_cmp(&value(b))).unwrap_or_default();
        let mut kept = [0, lowest, highest, column.len() - 1];
        kept.sort_unstable();
        let mut last = None;
        for at in kept {
            if last != Some(at)
                && let Some((index, value)) = column.get(at)
            {
                pts.push([x(*index), y(*value)]);
            }
            last = Some(at);
        }
    }
    pts
}

/// The parts of a line between two heights.
fn within(pts: Vec<[f32; 2]>, top: f32, bottom: f32) -> Vec<Vec<[f32; 2]>> {
    let slack = 1e-3;
    if pts.iter().all(|p| p[1] >= top - slack && p[1] <= bottom + slack) {
        return vec![pts];
    }
    let mut parts: Vec<Vec<[f32; 2]>> = vec![Vec::new()];
    for pair in pts.windows(2) {
        let [from, to] = pair else { continue };
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        // the part of the way at which the line comes in, and the one at which it goes out
        let (mut enter, mut leave) = (0.0_f32, 1.0_f32);
        if dy == 0.0 {
            if from[1] < top || from[1] > bottom {
                continue;
            }
        } else {
            let (a, b) = ((top - from[1]) / dy, (bottom - from[1]) / dy);
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
        }
        if enter > leave {
            continue;
        }
        let at = |part: f32| [from[0] + dx * part, from[1] + dy * part];
        let (start, end) = (at(enter), at(leave));
        match parts.last_mut() {
            Some(part) if part.last().is_some_and(|last| enter == 0.0 && *last == *from) => part.push(end),
            Some(part) if part.is_empty() => part.extend([start, end]),
            _ => parts.push(vec![start, end]),
        }
    }
    parts.retain(|part| part.len() > 1);
    parts
}
