use std::collections::HashMap;

use super::axes::frame;
use super::frame::{Bx, CatAxis, Labels, ValAxis, on, value_range};
use super::legend::{cat_label, paint, pareto_line_color, point_color};
use super::lines::{decimate, draw_runs, joined};
use super::{
    AXIS, Chart, ChartData, ChartKind, Ctx, DOWN, Extent, Fmt, GRID, HAIRLINE, HAlign, MAX_LABELS, MAX_LINE_PTS, MAX_MARKERS, MAX_SERIES, MAX_WEDGES,
    NO_FILL, Prim, QuartileMethod, Rgba, STOCK, Scale, SeriesData, SparklineEmpty, TAU, TEXT, UP, VAlign, WHITE, clean,
};

// ---------------------------------------------------------------- per-pixel merging

/// Shapes of one style merged within one pixel column (or row): the first shape's own geometry,
/// drawn unchanged when nothing joined it, and the extent of all of them along the category axis
/// (`a0..=a1`, the shapes' start positions) and across it (`lo..hi`).
#[derive(Clone, Copy)]
struct Run {
    first: [f32; 4],
    a0: f32,
    a1: f32,
    lo: f32,
    hi: f32,
    /// More than one shape was merged.
    merged: bool,
}

impl Run {
    /// A rectangle `len` long along the category axis: the first one as it was, or the merged
    /// extent. `horizontal` runs the category axis down the chart (a funnel's rows).
    fn rect(&self, ctx: &mut Ctx, len: f32, horizontal: bool, fill: Rgba, stroke: Option<(Rgba, f32)>) {
        let [x, y, w, h] = self.first;
        if !self.merged {
            ctx.rect(x, y, w, h, fill, stroke);
        } else if horizontal {
            ctx.rect(self.lo, self.a0, self.hi - self.lo, self.a1 - self.a0 + len, fill, stroke);
        } else {
            ctx.rect(self.a0, self.lo, self.a1 - self.a0 + len, self.hi - self.lo, fill, stroke);
        }
    }
}

/// Per-pixel merging for charts that draw one shape per category and style (a colour, a candle
/// body, a close tick). With `merge` off (categories at least a pixel apart) every shape is drawn
/// at once, exactly as given. With it on, a shape in the current pixel column joins a run of its
/// style whose span across the axis it touches (and joins the runs it bridges), or starts a new one (a disjoint shape would be
/// joined by a filled gap); the runs are drawn when the column changes, and every data label
/// only after the last run, so no merged run, of any column, covers a label.
struct PixelRuns<const N: usize> {
    merge: bool,
    /// Physical pixels per chart unit: the pixel columns are `1 / scale` units wide.
    scale: f32,
    column: f32,
    runs: [Vec<Run>; N],
    labels: Vec<(f32, f32, String, VAlign)>,
}

#[cfg(test)]
thread_local! {
    /// Turns per-pixel merging off, so tests can compare merged output with the shapes it replaces.
    pub(crate) static UNMERGED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl<const N: usize> PixelRuns<N> {
    fn new(ctx: &Ctx, spacing: f32) -> Self {
        let scale = Some(ctx.m.pixels_per_unit()).filter(|s| s.is_finite() && *s > 0.0).unwrap_or(1.0);
        let merge = spacing * scale < 1.0 && ctx.m.merge_subpixel_marks();
        #[cfg(test)]
        let merge = merge && !UNMERGED.with(std::cell::Cell::get);
        PixelRuns { merge, scale, column: f32::NAN, runs: std::array::from_fn(|_| Vec::new()), labels: Vec::new() }
    }
    /// Moves on to the category at `pos` along the axis; a new pixel column draws its runs.
    fn at(&mut self, ctx: &mut Ctx, pos: f32, draw: &impl Fn(&mut Ctx, usize, &Run)) {
        let column = (pos * self.scale).floor();
        if self.merge && column != self.column {
            self.flush_runs(ctx, draw);
            self.column = column;
        }
    }
    /// Adds a shape of `style` starting at `a` along the axis and spanning `lo..hi` across it;
    /// `first` is the shape's own geometry for `draw`.
    fn add(&mut self, ctx: &mut Ctx, style: usize, first: [f32; 4], (a, lo, hi): (f32, f32, f32), draw: &impl Fn(&mut Ctx, usize, &Run)) {
        let run = Run { first, a0: a, a1: a, lo, hi, merged: false };
        if !self.merge {
            draw(ctx, style, &run);
            return;
        }
        let Some(runs) = self.runs.get_mut(style) else { return };
        // The runs of a style are disjoint and sorted across the axis: the ones the shape touches
        // are found by bisection, and a shape that bridges several joins them into one.
        let idx = runs.partition_point(|r| r.hi < lo);
        let touched = runs.get(idx..).map_or(0, |rest| rest.iter().take_while(|r| r.lo <= hi).count());
        if touched == 0 {
            runs.insert(idx, run);
            return;
        }
        let mut joined = Run { merged: true, ..run };
        for r in runs.drain(idx..idx + touched) {
            joined.a0 = joined.a0.min(r.a0);
            joined.a1 = joined.a1.max(r.a1);
            joined.lo = joined.lo.min(r.lo);
            joined.hi = joined.hi.max(r.hi);
        }
        runs.insert(idx, joined);
    }
    /// A data label centred at `x`, `y`: drawn at once, or with merging on kept until `finish`,
    /// after every run.
    fn label(&mut self, ctx: &mut Ctx, (x, y): (f32, f32), text: String, valign: VAlign) {
        if self.merge {
            self.labels.push((x, y, text, valign));
        } else {
            ctx.text(x, y, &text, ctx.sz.data_labels, TEXT, (HAlign::Center, valign));
        }
    }
    /// Draws the pending runs of the current pixel column.
    fn flush_runs(&mut self, ctx: &mut Ctx, draw: &impl Fn(&mut Ctx, usize, &Run)) {
        for (style, runs) in self.runs.iter_mut().enumerate() {
            for r in runs.drain(..) {
                draw(ctx, style, &r);
            }
        }
    }
    /// Draws the last column's runs, then every kept label.
    fn finish(&mut self, ctx: &mut Ctx, draw: &impl Fn(&mut Ctx, usize, &Run)) {
        self.flush_runs(ctx, draw);
        for (x, y, t, valign) in self.labels.drain(..) {
            ctx.text(x, y, &t, ctx.sz.data_labels, TEXT, (HAlign::Center, valign));
        }
    }
}

// ---------------------------------------------------------------- histogram

/// Histogram bins for `vals`: right-inclusive labels and counts, as Excel's histogram and the
/// numeric-only form of a Pareto chart use.
fn histogram_bins(vals: &[f64], f: &Fmt) -> Option<(Vec<String>, Vec<usize>)> {
    let (lo, hi) = value_range(vals.iter().copied())?;
    let n = vals.len();
    let span = hi - lo;
    let mut bins = ((n as f64).sqrt().ceil() as usize).clamp(1, 100);
    if !(span.is_finite() && span > 0.0) {
        bins = 1;
    }
    let width = if bins == 1 && span.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) { 1.0 } else { span / bins as f64 };
    // Upper edge of each bin, exactly as shown in the labels below. Bins are right-inclusive (the first is closed on both sides), so a value
    // equal to an edge belongs to the bin that ends there.
    let edges: Vec<f64> = (0..bins).map(|b| if b + 1 == bins { hi.max(lo + b as f64 * width) } else { lo + (b + 1) as f64 * width }).collect();
    let mut counts = vec![0usize; bins];
    for v in vals {
        let b = edges.partition_point(|e| e < v).min(bins - 1);
        if let Some(c) = counts.get_mut(b) {
            *c += 1;
        }
    }
    let labels: Vec<String> = (0..bins)
        .map(|b| {
            let a = lo + b as f64 * width;
            let e = edges.get(b).copied().unwrap_or(a);
            let open = if b == 0 { '[' } else { '(' };
            format!("{open}{}{} {}]", f.format(a, Some(width / 10.0)), f.region.list_separator, f.format(e, Some(width / 10.0)))
        })
        .collect();
    Some((labels, counts))
}

pub(super) fn histogram(ctx: &mut Ctx, chart: &Chart, data: &ChartData, area: Bx) {
    let Some(s) = data.series.first() else { return };
    let vals: Vec<f64> = s.values.iter().flatten().copied().collect();
    let f = Fmt::new(&s.number_format, ctx.region);
    let Some((labels, counts)) = histogram_bins(&vals, &f) else { return };
    let bins = counts.len();
    let maxc = counts.iter().copied().max().unwrap_or(0) as f64;
    let axis = &chart.axes.y;
    let ys = Extent::between(0.0, maxc).scale(true, axis);
    let fc = Fmt::of(axis, "General", ctx.region);
    let (plot, _) = frame(ctx, area, chart, CatAxis::of(Labels::List(&labels)), &ValAxis { scale: ys, fmt: &fc, axis }, None, false);
    if !plot.ok() {
        return;
    }
    let cw = plot.w / bins as f32;
    let bw = cw * chart.bars[0].alone(ChartKind::Histogram);
    for (b, c) in counts.iter().enumerate() {
        let top = plot.bottom() - ys.within(*c as f64) * plot.h;
        let x = plot.x + b as f32 * cw;
        ctx.rect(x + (cw - bw) / 2.0, top, bw, plot.bottom() - top, s.color, Some((WHITE, 0.75)));
        if chart.data_labels {
            ctx.text(x + cw / 2.0, top - 2.0, &c.to_string(), ctx.sz.data_labels, TEXT, (HAlign::Center, VAlign::Bottom));
        }
    }
}

// ---------------------------------------------------------------- pareto

/// Sorted columns and a cumulative-percentage line on a secondary 0–100% axis.
pub(super) fn pareto(ctx: &mut Ctx, chart: &Chart, data: &ChartData, area: Bx) {
    let Some(s) = data.series.first() else { return };
    let f = Fmt::new(&s.number_format, ctx.region);
    // With no category range Excel charts a Pareto's numbers in histogram bins (the Pareto page:
    // "If you select two columns of numbers ... Excel charts your data in bins").
    let binned = chart.series.first().is_some_and(|x| x.categories.is_none());
    let (labels, vals): (Vec<String>, Vec<f64>) = if binned {
        let raw: Vec<f64> = s.values.iter().flatten().copied().collect();
        let Some((labels, counts)) = histogram_bins(&raw, &f) else { return };
        let mut items: Vec<(String, f64)> = labels.into_iter().zip(counts.into_iter().map(|c| c as f64)).collect();
        items.sort_by(|a, b| b.1.total_cmp(&a.1));
        items.into_iter().unzip()
    } else {
        let n = data.categories.len().max(s.values.len());
        if n == 0 {
            return;
        }
        // Excel groups equal categories and sums their values before sorting (the Pareto doc's
        // "groups the same categories and sums the corresponding numbers").
        let mut groups: Vec<(String, f64)> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for j in 0..n {
            let label = cat_label(data, j);
            let v = s.values.get(j).copied().flatten().unwrap_or(0.0);
            match index.get(label.as_ref()) {
                Some(&i) => {
                    if let Some(g) = groups.get_mut(i) {
                        g.1 += v;
                    }
                }
                None => {
                    let label = label.into_owned();
                    index.insert(label.clone(), groups.len());
                    groups.push((label, v));
                }
            }
        }
        // Largest first; a stable sort keeps first-appearance order for equal sums.
        groups.sort_by(|a, b| b.1.total_cmp(&a.1));
        groups.into_iter().unzip()
    };
    let n = labels.len();
    if n == 0 {
        return;
    }
    let hi = vals.iter().copied().fold(0.0f64, f64::max);
    let lo = vals.iter().copied().fold(0.0f64, f64::min);
    let (first, second) = (&chart.axes.y, &chart.axes.y2);
    let ys = Extent::between(lo, hi).scale(true, first);
    let pct = Fmt::of(second, "0%", ctx.region);
    let code = if binned { "General" } else { s.number_format.as_str() };
    let (value_fmt, axis_fmt) = (Fmt::new(code, ctx.region), Fmt::of(first, code, ctx.region));
    // A cumulative percentage axis is fixed at 0–100%: Excel shows it that way, and the line
    // below maps each cumulative share straight onto the plot height.
    let shares = ValAxis { scale: Scale::even(0.0, 1.0, 0.2), fmt: &pct, axis: second };
    let values = ValAxis { scale: ys, fmt: &axis_fmt, axis: first };
    let (plot, _) = frame(ctx, area, chart, CatAxis::of(Labels::List(&labels)), &values, Some(&shares), false);
    if !plot.ok() {
        return;
    }
    let total: f64 = vals.iter().copied().sum();
    // A cumulative percentage is only meaningful when every category is nonnegative. The binned
    // path counts values, so its counts always are.
    let cumulative = total.is_finite() && total != 0.0 && (binned || vals.iter().all(|v| *v >= 0.0));
    let cw = plot.w / n as f32;
    // The columns touch, with a light line between them, unless the chart says otherwise.
    let bw = (cw * chart.bars[0].alone(ChartKind::Pareto)).max(1.0);
    let edge = (cw >= 3.0).then_some((WHITE, 0.75));
    let y0 = plot.bottom() - ys.within(0.0) * plot.h;
    let mut pts = Vec::with_capacity(n);
    let mut cum = 0.0;
    // Columns closer than a pixel are merged per pixel column (every one touches the zero line, rising from it or hanging below it).
    let mut runs = PixelRuns::<1>::new(ctx, cw);
    let draw = |ctx: &mut Ctx, _: usize, r: &Run| r.rect(ctx, bw, false, s.color, edge);
    for (j, v) in vals.iter().enumerate() {
        let x = plot.x + (j as f32 + 0.5) * cw;
        let yv = plot.bottom() - ys.within(*v) * plot.h;
        let (left, top, h) = (x - bw / 2.0, yv.min(y0), (y0 - yv).abs().max(0.5));
        runs.at(ctx, x, &draw);
        runs.add(ctx, 0, [left, top, bw, h], (left, top, top + h), &draw);
        if chart.data_labels && n <= MAX_LABELS {
            let t = value_fmt.format(*v, None);
            if *v >= 0.0 {
                runs.label(ctx, (x, yv.min(y0) - 2.0), t, VAlign::Bottom);
            } else {
                runs.label(ctx, (x, yv.max(y0) + 2.0), t, VAlign::Top);
            }
        }
        if cumulative {
            cum += *v;
            let frac = (cum / total).clamp(0.0, 1.0) as f32;
            pts.push([x, plot.bottom() - frac * plot.h]);
        }
    }
    runs.finish(ctx, &draw);
    if pts.len() >= 2 {
        ctx.line(decimate(pts, MAX_LINE_PTS), pareto_line_color(data), 2.25);
    }
}

// ---------------------------------------------------------------- waterfall

pub(super) fn waterfall(ctx: &mut Ctx, chart: &Chart, data: &ChartData, area: Bx) {
    let Some(s) = data.series.first() else { return };
    let cats = data.categories.len().max(s.values.len());
    if cats == 0 {
        return;
    }
    // The last category is the total when its name says so; otherwise a "Total" column is added.
    let last_total = cat_label(data, cats - 1).to_lowercase().contains("total");
    let ncat = if last_total { cats } else { cats + 1 };
    let labels = Labels::Cats { data, cats, slots: ncat, tail: "Total" };
    let vals: Vec<f64> = (0..ncat).map(|j| s.values.get(j).filter(|_| j < cats).copied().flatten().unwrap_or(0.0)).collect();
    let mut bars = Vec::with_capacity(ncat);
    let mut cum = 0.0f64;
    for (j, v) in vals.iter().enumerate() {
        if j + 1 == ncat {
            let total = if last_total && j + 1 == ncat && *v != 0.0 { *v } else { cum };
            bars.push((0.0, total, 0u8));
            cum = total;
        } else {
            let top = clean(cum + v);
            bars.push((cum, top, if *v >= 0.0 { 1 } else { 2 }));
            cum = top;
        }
    }
    let (lo, hi) = value_range(bars.iter().flat_map(|(b, t, _)| [*b, *t])).unwrap_or((0.0, 0.0));
    let axis = &chart.axes.y;
    let ys = Extent::between(lo, hi).scale(true, axis);
    let f = Fmt::new(&s.number_format, ctx.region);
    let own = Fmt::of(axis, &s.number_format, ctx.region);
    let (plot, _) = frame(ctx, area, chart, CatAxis::of(labels), &ValAxis { scale: ys, fmt: &own, axis }, None, false);
    if !plot.ok() {
        return;
    }
    let cw = plot.w / ncat as f32;
    let bw = cw * chart.bars[0].alone(ChartKind::Waterfall);
    let vy = |v: f64| plot.bottom() - ys.within(v) * plot.h;
    let color = |kind: usize| match kind {
        1 => UP,
        2 => DOWN,
        _ => s.color,
    };
    // On screen at subpixel spacing, merge each colour (total, up, down) per pixel column.
    // The merged extents approximate the source bars. Down can paint over Up
    // where the extents overlap within a column, regardless of source order.
    let mut runs = PixelRuns::<3>::new(ctx, cw);
    let draw = |ctx: &mut Ctx, kind: usize, r: &Run| r.rect(ctx, bw, false, color(kind), None);
    for (j, (b, t, kind)) in bars.iter().enumerate() {
        let x = plot.x + (j as f32 + 0.5) * cw - bw / 2.0;
        let (yb, yt) = (vy(*b), vy(*t));
        let (top, h) = (yb.min(yt), (yb - yt).abs().max(0.5));
        runs.at(ctx, x + bw / 2.0, &draw);
        runs.add(ctx, usize::from(*kind), [x, top, bw, h], (x, top, top + h), &draw);
        // Keep the connector spacing independent of mark merging.
        if j + 1 < bars.len() && ncat <= 500 && cw >= 1.0 {
            ctx.out.push(Prim::Line { pts: vec![[x + bw, yt], [x + cw, yt]], color: AXIS, width: HAIRLINE, dash: true });
        }
        if chart.data_labels && ncat <= MAX_LABELS {
            let v = if *kind == 0 { *t } else { t - b };
            runs.label(ctx, (x + bw / 2.0, yb.min(yt) - 2.0), f.format(v, None), VAlign::Bottom);
        }
    }
    runs.finish(ctx, &draw);
}

// ---------------------------------------------------------------- funnel

pub(super) fn funnel(ctx: &mut Ctx, chart: &Chart, data: &ChartData, area: Bx) {
    let Some(s) = data.series.first() else { return };
    let n = data.categories.len().max(s.values.len());
    if n == 0 {
        return;
    }
    let vals: Vec<f64> = (0..n).map(|j| s.values.get(j).copied().flatten().unwrap_or(0.0).abs()).collect();
    let max = vals.iter().copied().fold(0.0f64, f64::max);
    if max.is_nan() || max <= 0.0 {
        return;
    }
    let lw = ((0..n.min(2000)).map(|j| ctx.tw(&cat_label(data, j), ctx.sz.x.labels)).fold(0.0f32, f32::max) + 8.0).min(area.w * 0.35);
    let plot = Bx { x: area.x + lw, w: area.w - lw, ..area };
    if !plot.ok() {
        return;
    }
    let slot = plot.h / n as f32;
    let bh = slot * chart.bars[0].alone(ChartKind::Funnel);
    let f = Fmt::new(&s.number_format, ctx.region);
    let show = slot >= ctx.sz.x.labels * 0.9;
    // Rows closer than a pixel are merged per pixel row: the bars are centred, so the widest covers the rest.
    let mut runs = PixelRuns::<1>::new(ctx, slot);
    let draw = |ctx: &mut Ctx, _: usize, r: &Run| r.rect(ctx, bh, true, s.color, None);
    for (j, v) in vals.iter().enumerate() {
        let bw = (*v / max) as f32 * plot.w;
        let x = plot.x + (plot.w - bw) / 2.0;
        let y = plot.y + j as f32 * slot + (slot - bh) / 2.0;
        runs.at(ctx, y, &draw);
        if bw > 0.0 {
            runs.add(ctx, 0, [x, y, bw, bh], (y, x, x + bw), &draw);
        }
        if show {
            let yc = y + bh / 2.0;
            if chart.data_labels {
                let t = f.format(s.values.get(j).copied().flatten().unwrap_or(0.0), None);
                let color = if ctx.tw(&t, ctx.sz.data_labels) + 4.0 <= bw { on(s.color) } else { TEXT };
                ctx.text(plot.cx(), yc, &t, ctx.sz.data_labels, color, (HAlign::Center, VAlign::Middle));
            }
            let l = ctx.fit(&cat_label(data, j), ctx.sz.x.labels, lw - 8.0);
            ctx.text(plot.x - 6.0, yc, &l, ctx.sz.x.labels, TEXT, (HAlign::Right, VAlign::Middle));
        }
    }
    runs.finish(ctx, &draw);
}

// ---------------------------------------------------------------- pie, doughnut, sunburst

const MIN_SLICE_SWEEP: f32 = 1e-4;

/// At most `cap` of the largest values, in category order. When a ring has more categories than
/// its share of the wedge budget allows, the big slices survive rather than the first ones.
fn largest_slices(vals: &[f64], cap: usize) -> Vec<(usize, f64)> {
    let mut idx: Vec<usize> = (0..vals.len()).collect();
    if idx.len() > cap {
        // Partition descends by value, so the first `cap` entries are the largest ones.
        idx.select_nth_unstable_by(cap - 1, |a, b| vals[*b].total_cmp(&vals[*a]));
        idx.truncate(cap);
        idx.sort_unstable();
    }
    idx.into_iter().map(|j| (j, vals[j])).collect()
}

/// One ring's geometry and separator stroke: the slices of a ring differ only in angle and colour.
struct Ring {
    cx: f32,
    cy: f32,
    outer: f32,
    inner: f32,
    stroke: Option<(Rgba, f32)>,
}

/// A wedge of `ring`, split at 12 o'clock when it crosses the end of the circle.
fn wedge(ctx: &mut Ctx, ring: &Ring, a0: f32, sweep: f32, fill: Rgba) {
    if fill == NO_FILL {
        return;
    }
    let Ring { cx, cy, outer, inner, stroke } = *ring;
    // A slice that starts past 12 o'clock still has to be split against 12 o'clock, not against
    // its unwrapped start: otherwise the half after TAU is drawn from 0 over its neighbours.
    let a0 = a0.rem_euclid(TAU);
    let a1 = a0 + sweep;
    if a1 <= TAU {
        ctx.out.push(Prim::Wedge { cx, cy, r_outer: outer, r_inner: inner, a0, a1, fill, stroke });
        return;
    }
    // The halves are filled without a stroke: each would outline its own radial edge at 12
    // o'clock, painting the white separator straight through the slice.
    ctx.out.push(Prim::Wedge { cx, cy, r_outer: outer, r_inner: inner, a0, a1: TAU, fill, stroke: None });
    ctx.out.push(Prim::Wedge { cx, cy, r_outer: outer, r_inner: inner, a0: 0.0, a1: a1 - TAU, fill, stroke: None });
    if let Some((color, width)) = stroke {
        // One outline for the whole slice: the outer and inner arcs run through 12 o'clock, and
        // the two radial edges at the slice's own start and end close the path.
        let arc = |r: f32, from: f32, to: f32| -> Vec<[f32; 2]> {
            let steps = ((r.abs() * (to - from).abs() / 2.0).ceil() as usize).clamp(4, 512);
            let at = |a: f32| [cx + r * a.sin(), cy - r * a.cos()];
            (0..=steps).map(|k| at(from + (to - from) * k as f32 / steps as f32)).collect()
        };
        let mut pts = arc(outer, a0, a1);
        if inner > 0.0 {
            pts.extend(arc(inner, a1, a0));
        } else {
            pts.push([cx, cy]);
        }
        let start = pts[0];
        pts.push(start);
        ctx.out.push(Prim::Line { pts, color, width, dash: false });
    }
}

pub(super) fn pie(ctx: &mut Ctx, chart: &Chart, data: &ChartData, area: Bx, inner: f32, names: bool) {
    let Some(s) = data.series.first() else { return };
    let vals: Vec<f64> = s.values.iter().map(|v| v.map(f64::abs).unwrap_or(0.0)).collect();
    let total: f64 = vals.iter().sum();
    if !(total.is_finite() && total > 0.0) {
        return;
    }
    let (cx, cy) = (area.cx(), area.cy());
    let r = area.w.min(area.h) / 2.0 * 0.92;
    if r < 2.0 {
        return;
    }
    let ri = r * inner;
    let ring = Ring { cx, cy, outer: r, inner: ri, stroke: Some((WHITE, 1.5)) };
    let f = Fmt::new(&s.number_format, ctx.region);
    let tau = std::f64::consts::TAU;
    let start = f64::from(chart.first_slice_angle % 360) * tau / 360.0;
    // Where a slice from `a` on starts in a chart that goes the other way round.
    let turned = |a: f64, sweep: f64| if chart.plotted.counterclockwise { 2.0 * start - a - sweep } else { a };
    let mut a = start;
    let min_sweep = f64::from(MIN_SLICE_SWEEP);
    let mut labels = Vec::new();
    // Slices too thin to draw alone (1e-4 radians or less) are drawn together, up to a pixel of
    // arc at a time, in the colour of the largest one: start angle, sweep, largest slice, its value.
    // Such a group gets no separator: a white outline wider than the group would hide its fill.
    let mut thin: Option<(f64, f64, usize, f64)> = None;
    let thin_ring = Ring { stroke: None, ..ring };
    let draw_thin = |ctx: &mut Ctx, t: Option<(f64, f64, usize, f64)>| {
        // Even a small angle can span a pixel at a large radius.
        if let Some((a0, sweep, j, _)) = t
            && (sweep > min_sweep || sweep * f64::from(r) >= 1.0)
        {
            wedge(ctx, &thin_ring, turned(a0, sweep) as f32, sweep as f32, point_color(chart, data, j));
        }
    };
    for (j, v) in vals.iter().enumerate() {
        let sweep = *v / total * tau;
        if sweep <= min_sweep {
            if sweep > 0.0 {
                let t = thin.get_or_insert((a, 0.0, j, *v));
                t.1 += sweep;
                if *v > t.3 {
                    (t.2, t.3) = (j, *v);
                }
                if t.1 * f64::from(r) >= 1.0 {
                    draw_thin(ctx, thin.take());
                }
            }
        } else {
            draw_thin(ctx, thin.take());
            let fill = point_color(chart, data, j);
            wedge(ctx, &ring, turned(a, sweep) as f32, sweep as f32, fill);
            if (chart.data_labels || names) && vals.len() <= MAX_LABELS {
                let t = if names { cat_label(data, j).into_owned() } else { f.format(s.values.get(j).copied().flatten().unwrap_or(0.0), None) };
                let mid = (turned(a, sweep) + sweep / 2.0) as f32;
                let rr = if ri > 0.0 { (r + ri) / 2.0 } else { r * 0.65 };
                let room = sweep as f32 * rr;
                if ctx.tw(&t, ctx.sz.data_labels) <= room.max(r - ri) && room >= ctx.sz.data_labels {
                    labels.push((cx + rr * mid.sin(), cy - rr * mid.cos(), t, on(fill)));
                }
            }
        }
        a += sweep;
    }
    draw_thin(ctx, thin);
    for (x, y, t, c) in labels {
        ctx.text(x, y, &t, ctx.sz.data_labels, c, (HAlign::Center, VAlign::Middle));
    }
}

/// Excel's doughnut: every series is one concentric ring, the first series innermost (measured in
/// Excel: ring outer radii ≈0.83, 0.92 and 1.0 of the plot radius for series 1, 2 and 3). The hole
/// size and first slice angle come from the chart; each ring is scaled to its own total.
pub(super) fn doughnut(ctx: &mut Ctx, chart: &Chart, data: &ChartData, area: Bx) {
    let nser = data.series.len().min(MAX_SERIES);
    if nser == 0 {
        return;
    }
    let (cx, cy) = (area.cx(), area.cy());
    let r = area.w.min(area.h) / 2.0 * 0.92;
    if r < 2.0 {
        return;
    }
    let hole = f32::from(chart.hole_size.clamp(10, 90)) / 100.0;
    let ri = r * hole;
    let thick = (r - ri) / nser as f32;
    // A ring thinner than a pixel would vanish. Rather than suppressing the whole chart when there
    // are more series than the annulus has pixels, keep the outer rings at one pixel each and drop
    // the innermost series that no longer fit: Excel's order makes the first series the innermost,
    // so the outermost rings are the ones worth keeping.
    let band = thick.max(1.0);
    let start = (chart.first_slice_angle % 360) as f32 * TAU / 360.0;
    let turned = |a: f32, sweep: f32| if chart.plotted.counterclockwise { 2.0 * start - a - sweep } else { a };
    // Only rings with a pixel of band are drawn, and the wedge budget is shared across them in
    // drawing order: the innermost ring (the first series) gets its slices first, and the outer
    // rings are capped instead of the series × category product growing without bound.
    let rings: Vec<(&SeriesData, f32, f32)> = data
        .series
        .iter()
        .take(nser)
        .enumerate()
        .filter_map(|(si, s)| {
            let si = if chart.plotted.first_in_front { nser - 1 - si } else { si };
            let outer = (r - (nser - 1 - si) as f32 * band).min(r);
            let inner = (r - (nser - si) as f32 * band).max(ri);
            (outer - inner >= 1.0).then_some((s, outer, inner))
        })
        .collect();
    let mut budget = MAX_WEDGES;
    let mut labels = Vec::new();
    for (k, (s, outer, inner)) in rings.iter().enumerate() {
        // The white separator is 1.5 units wide, wider than a one-pixel band: on a thin ring it
        // would paint over the fill of this ring and its neighbour, so such rings keep only fill.
        let stroke = if outer - inner > 1.0 { Some((WHITE, 1.5)) } else { None };
        let ring = Ring { cx, cy, outer: *outer, inner: *inner, stroke };
        let vals: Vec<f64> = s.values.iter().map(|v| v.map(f64::abs).unwrap_or(0.0)).collect();
        let cap = (budget / (rings.len() - k)).max(1);
        let slices = largest_slices(&vals, cap);
        let total: f64 = slices.iter().map(|(_, v)| *v).sum();
        if !(total.is_finite() && total > 0.0) {
            continue;
        }
        let n = slices.len();
        budget = budget.saturating_sub(n);
        let f = Fmt::new(&s.number_format, ctx.region);
        let mut a = start;
        for (j, v) in slices {
            let sweep = (v / total) as f32 * TAU;
            if sweep > MIN_SLICE_SWEEP {
                let fill = paint(chart, data, s, j);
                wedge(ctx, &ring, turned(a, sweep), sweep, fill);
                if chart.data_labels && n <= MAX_LABELS {
                    let t = f.format(s.values.get(j).copied().flatten().unwrap_or(0.0), None);
                    let mid = turned(a, sweep) + sweep / 2.0;
                    let rr = (outer + inner) / 2.0;
                    if ctx.tw(&t, ctx.sz.data_labels) <= (sweep * rr).max(outer - inner) && sweep * rr >= ctx.sz.data_labels {
                        labels.push((cx + rr * mid.sin(), cy - rr * mid.cos(), t, on(fill)));
                    }
                }
            }
            a += sweep;
        }
    }
    for (x, y, t, c) in labels {
        ctx.text(x, y, &t, ctx.sz.data_labels, c, (HAlign::Center, VAlign::Middle));
    }
}

// ---------------------------------------------------------------- treemap

/// Worst aspect ratio of a row with the given area sum, smallest and largest item, laid along `side`.
fn worst(s: f64, mn: f64, mx: f64, side: f64) -> f64 {
    if s <= 0.0 || side <= 0.0 {
        return f64::INFINITY;
    }
    let s2 = s * s;
    let w2 = side * side;
    (w2 * mx / s2).max(s2 / (w2 * mn))
}

/// Squarified treemap layout of (index, value) items, sorted descending, into `r`; each block
/// comes back with its index and value.
pub(super) fn squarify(items: &[(usize, f64)], r: Bx) -> Vec<(usize, f64, Bx)> {
    let total: f64 = items.iter().map(|i| i.1).sum();
    let area = (r.w as f64) * (r.h as f64);
    if !(total > 0.0 && area > 0.0) {
        return vec![];
    }
    let scale = area / total;
    let mut out = Vec::with_capacity(items.len());
    let mut rem = r;
    let mut row: Vec<(usize, f64, f64)> = Vec::new();
    let (mut sum, mut mn, mut mx) = (0.0f64, f64::INFINITY, 0.0f64);
    let mut i = 0;
    let layout = |row: &[(usize, f64, f64)], rem: &mut Bx, out: &mut Vec<(usize, f64, Bx)>| {
        let s: f64 = row.iter().map(|x| x.1).sum();
        if s <= 0.0 {
            return;
        }
        if rem.w >= rem.h {
            let cw = (s / rem.h.max(1e-6) as f64) as f32;
            let mut y = rem.y;
            for (j, a, v) in row {
                let h = (*a / cw.max(1e-6) as f64) as f32;
                out.push((*j, *v, Bx { x: rem.x, y, w: cw, h }));
                y += h;
            }
            rem.x += cw;
            rem.w = (rem.w - cw).max(0.0);
        } else {
            let rh = (s / rem.w.max(1e-6) as f64) as f32;
            let mut x = rem.x;
            for (j, a, v) in row {
                let w = (*a / rh.max(1e-6) as f64) as f32;
                out.push((*j, *v, Bx { x, y: rem.y, w, h: rh }));
                x += w;
            }
            rem.y += rh;
            rem.h = (rem.h - rh).max(0.0);
        }
    };
    while let Some(&(j, v)) = items.get(i) {
        let a = v * scale;
        let side = rem.w.min(rem.h) as f64;
        // Sum, smallest and largest item of the open row, kept incrementally (same fold order as
        // summing the row afresh, so the numbers are bit-identical).
        let with = (sum + a, mn.min(a), mx.max(a));
        if row.is_empty() || worst(with.0, with.1, with.2, side) <= worst(sum, mn, mx, side) {
            row.push((j, a, v));
            (sum, mn, mx) = with;
            i += 1;
        } else {
            layout(&row, &mut rem, &mut out);
            row.clear();
            (sum, mn, mx) = (0.0, f64::INFINITY, 0.0);
        }
    }
    if !row.is_empty() {
        layout(&row, &mut rem, &mut out);
    }
    out
}

pub(super) fn treemap(ctx: &mut Ctx, chart: &Chart, data: &ChartData, area: Bx) {
    let Some(s) = data.series.first() else { return };
    let mut items: Vec<(usize, f64)> =
        s.values.iter().take(MAX_MARKERS).enumerate().filter_map(|(j, v)| v.filter(|v| *v > 0.0).map(|v| (j, v))).collect();
    items.sort_by(|a, b| b.1.total_cmp(&a.1));
    let f = Fmt::new(&s.number_format, ctx.region);
    for (j, v, b) in squarify(&items, area) {
        let fill = point_color(chart, data, j);
        ctx.rect(b.x, b.y, b.w, b.h, fill, Some((WHITE, 1.5)));
        if b.w > 24.0 && b.h > ctx.sz.rest * 1.6 {
            let name = ctx.fit(&cat_label(data, j), ctx.sz.rest, b.w - 8.0);
            ctx.text(b.x + 4.0, b.y + 4.0, &name, ctx.sz.rest, on(fill), (HAlign::Left, VAlign::Top));
            if chart.data_labels && b.h > (ctx.sz.rest + ctx.sz.data_labels) * 1.6 {
                let t = ctx.fit(&f.format(v, None), ctx.sz.data_labels, b.w - 8.0);
                ctx.text(b.x + 4.0, b.y + 4.0 + ctx.sz.rest * 1.4, &t, ctx.sz.data_labels, on(fill), (HAlign::Left, VAlign::Top));
            }
        }
    }
}

// ---------------------------------------------------------------- radar

pub(super) fn radar(ctx: &mut Ctx, chart: &Chart, data: &ChartData, area: Bx) {
    let ncat = data.categories.len().max(data.series.iter().map(|s| s.values.len()).max().unwrap_or(0)).min(1000);
    if ncat == 0 {
        return;
    }
    let labels: Vec<String> = (0..ncat).map(|j| cat_label(data, j).into_owned()).collect();
    let lw = labels.iter().map(|t| ctx.tw(t, ctx.sz.x.labels)).fold(0.0f32, f32::max).min(area.w * 0.2);
    let r = ((area.w - 2.0 * (lw + 8.0)).min(area.h - 2.0 * (ctx.sz.x.labels * 1.4 + 6.0)) / 2.0).max(0.0);
    if r < 5.0 {
        return;
    }
    let (cx, cy) = (area.cx(), area.cy());
    let axis = &chart.axes.y;
    let sc = Extent::of(data.series.iter().flat_map(|s| s.values.iter().flatten().copied())).unwrap_or_default().scale(true, axis);
    let f = Fmt::of(axis, data.series.first().map(|s| s.number_format.as_str()).unwrap_or("General"), ctx.region);
    let round = if chart.plotted.counterclockwise { -TAU } else { TAU };
    let ang = |j: usize| j as f32 / ncat as f32 * round;
    let pt = |a: f32, rr: f32| [cx + rr * a.sin(), cy - rr * a.cos()];
    let ticks = ValAxis { scale: sc, fmt: &f, axis }.labels();
    let spacing = r / ticks.len().saturating_sub(1).max(1) as f32;
    let every = ((ctx.sz.y.labels * 1.3 / spacing.max(1e-3)).ceil() as usize).max(1);
    for (ti, (t, text)) in ticks.iter().enumerate() {
        let rr = sc.frac(*t) * r;
        if rr > 0.5 && chart.gridlines {
            let mut ring: Vec<[f32; 2]> = (0..ncat).map(|j| pt(ang(j), rr)).collect();
            if ncat < 3 {
                ring = (0..=48).map(|k| pt(k as f32 / 48.0 * TAU, rr)).collect();
            } else if let Some(p) = ring.first().copied() {
                ring.push(p);
            }
            ctx.line(ring, GRID, HAIRLINE);
        }
        if ti % every == 0 && axis.labelled() {
            ctx.text(cx - 3.0, cy - rr, text, ctx.sz.y.labels * 0.9, TEXT, (HAlign::Right, VAlign::Middle));
        }
    }
    let step = ncat.div_ceil(72).max(1);
    for j in (0..ncat).step_by(step) {
        let a = ang(j);
        ctx.line(vec![[cx, cy], pt(a, r)], GRID, HAIRLINE);
        let p = pt(a, r + 6.0);
        let (sa, ca) = (a.sin(), a.cos());
        let align = if sa > 0.1 {
            HAlign::Left
        } else if sa < -0.1 {
            HAlign::Right
        } else {
            HAlign::Center
        };
        let valign = if ca > 0.1 {
            VAlign::Bottom
        } else if ca < -0.1 {
            VAlign::Top
        } else {
            VAlign::Middle
        };
        if chart.axes.x.labelled() {
            let t = ctx.fit(labels.get(j).map(String::as_str).unwrap_or(""), ctx.sz.x.labels, lw.max(20.0));
            ctx.text(p[0], p[1], &t, ctx.sz.x.labels, TEXT, (align, valign));
        }
    }
    for s in &data.series {
        let pts: Vec<Option<[f32; 2]>> =
            (0..ncat).map(|j| s.values.get(j).copied().flatten().map(|value| pt(ang(j), sc.within(value) * r))).collect();
        let mut ring = joined(&pts, chart.plotted.blanks == SparklineEmpty::Span).into_owned();
        // from the last one back to the first one
        ring.extend(ring.first().copied());
        draw_runs(ctx, &ring, s.color, 2.25, (None, false));
    }
}

// ---------------------------------------------------------------- box & whisker

fn quantile(sorted: &[f64], q: f64, method: QuartileMethod) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return 0.0;
    }
    // Clamp exclusive ranks for short samples so one or two points remain drawable.
    let pos = match method {
        QuartileMethod::Inclusive => q * (n - 1) as f64,
        QuartileMethod::Exclusive => (q * (n as f64 + 1.0) - 1.0).clamp(0.0, (n - 1) as f64),
    };
    let i = pos.floor() as usize;
    let frac = pos - i as f64;
    let a = sorted.get(i).copied().unwrap_or(0.0);
    let b = sorted.get(i + 1).copied().unwrap_or(a);
    a + (b - a) * frac
}

pub(super) fn box_whisker(ctx: &mut Ctx, chart: &Chart, data: &ChartData, area: Bx) {
    let labels: Vec<String> = data.series.iter().map(|s| s.name.clone()).collect();
    let Some(numbers) = Extent::of(data.series.iter().flat_map(|s| s.values.iter().flatten().copied())) else { return };
    let axis = &chart.axes.y;
    let ys = numbers.scale(false, axis);
    let f = Fmt::of(axis, data.series.first().map(|s| s.number_format.as_str()).unwrap_or("General"), ctx.region);
    let (plot, _) = frame(ctx, area, chart, CatAxis::of(Labels::List(&labels)), &ValAxis { scale: ys, fmt: &f, axis }, None, false);
    if !plot.ok() {
        return;
    }
    let n = data.series.len().max(1);
    let cw = plot.w / n as f32;
    let bw = (cw * chart.bars[0].gap.map_or(0.4, |_| chart.bars[0].alone(ChartKind::BoxWhisker))).min(80.0);
    let vy = |v: f64| plot.bottom() - ys.within(v) * plot.h;
    for (i, s) in data.series.iter().enumerate() {
        let mut v: Vec<f64> = s.values.iter().flatten().copied().collect();
        if v.is_empty() {
            continue;
        }
        v.sort_by(f64::total_cmp);
        let method = chart.series.get(i).map(|s| s.quartiles).unwrap_or_default();
        let (q1, med, q3) = (quantile(&v, 0.25, method), quantile(&v, 0.5, method), quantile(&v, 0.75, method));
        let iqr = q3 - q1;
        let (flo, fhi) = (q1 - 1.5 * iqr, q3 + 1.5 * iqr);
        let wlo = v.iter().copied().find(|x| *x >= flo).unwrap_or(q1);
        let whi = v.iter().rev().copied().find(|x| *x <= fhi).unwrap_or(q3);
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        let c = plot.x + (i as f32 + 0.5) * cw;
        ctx.vline(c, vy(whi), vy(q3), s.color, 1.25);
        ctx.vline(c, vy(q1), vy(wlo), s.color, 1.25);
        ctx.hline(c - bw / 4.0, c + bw / 4.0, vy(whi), s.color, 1.25);
        ctx.hline(c - bw / 4.0, c + bw / 4.0, vy(wlo), s.color, 1.25);
        let (yt, yb) = (vy(q3), vy(q1));
        ctx.rect(c - bw / 2.0, yt, bw, (yb - yt).max(0.5), s.color, None);
        ctx.hline(c - bw / 2.0, c + bw / 2.0, vy(med), WHITE, 1.5);
        let (mx, my, d) = (c, vy(mean), 3.0);
        ctx.line(vec![[mx - d, my - d], [mx + d, my + d]], WHITE, 1.25);
        ctx.line(vec![[mx - d, my + d], [mx + d, my - d]], WHITE, 1.25);
        for o in v.iter().filter(|x| **x < flo || **x > fhi).take(MAX_MARKERS) {
            ctx.out.push(Prim::Circle { cx: c, cy: vy(*o), r: 2.5, fill: None, stroke: Some((s.color, 1.0)) });
        }
    }
}

// ---------------------------------------------------------------- stock

pub(super) fn stock(ctx: &mut Ctx, chart: &Chart, data: &ChartData, area: Bx) {
    let ncat = data.categories.len().max(data.series.iter().map(|s| s.values.len()).max().unwrap_or(0));
    if ncat == 0 {
        return;
    }
    let labels = Labels::cats(data, ncat);
    let Some(numbers) = Extent::of(data.series.iter().flat_map(|s| s.values.iter().flatten().copied())) else { return };
    let axis = &chart.axes.y;
    let ys = numbers.scale(false, axis);
    let f = Fmt::of(axis, data.series.first().map(|s| s.number_format.as_str()).unwrap_or("General"), ctx.region);
    let (plot, cats) = frame(ctx, area, chart, CatAxis::of(labels), &ValAxis { scale: ys, fmt: &f, axis }, None, false);
    if !plot.ok() {
        return;
    }
    let ser = |k: usize| data.series.get(k);
    let (open, high, low, close) = match data.series.len() {
        0 => return,
        1 => (None, None, None, ser(0)),
        2 => (None, ser(0), ser(1), None),
        3 => (None, ser(0), ser(1), ser(2)),
        _ => (ser(0), ser(1), ser(2), ser(3)),
    };
    let get = |s: Option<&SeriesData>, j: usize| s.and_then(|s| s.values.get(j).copied().flatten());
    let cw = plot.w / ncat as f32;
    let tick = (cw * 0.25).max(1.0);
    let vy = |v: f64| plot.bottom() - ys.within(v) * plot.h;
    let bw = (cw * 0.5).max(1.0);
    // Shapes of categories closer than a pixel are merged per pixel column, each kind apart: the
    // high-low line, rising and falling bodies, close ticks and close dots. Such bodies are a
    // pixel wide, so their outline covers the fill and a merged body is drawn solid.
    const HIGH_LOW: usize = 0;
    const RISE: usize = 1;
    const FALL: usize = 2;
    const TICK: usize = 3;
    const DOT: usize = 4;
    let mut runs = PixelRuns::<5>::new(ctx, cw);
    let draw = |ctx: &mut Ctx, style: usize, r: &Run| {
        let [x, y, w, _] = r.first;
        match style {
            HIGH_LOW if r.merged => ctx.rect(r.a0 - 0.625, r.lo, r.a1 - r.a0 + 1.25, r.hi - r.lo, STOCK, None),
            HIGH_LOW => ctx.vline(x, y, w, STOCK, 1.25),
            RISE if !r.merged => r.rect(ctx, bw, false, WHITE, Some((STOCK, 1.0))),
            RISE | FALL => r.rect(ctx, bw, false, STOCK, Some((STOCK, 1.0))),
            TICK if r.merged => ctx.rect(r.a0, r.lo, r.a1 - r.a0 + tick, r.hi - r.lo, STOCK, None),
            TICK => ctx.hline(x, y, w, STOCK, 1.25),
            _ if r.merged => ctx.out.push(Prim::Rect {
                x: r.a0 - 2.5,
                y: r.lo,
                w: r.a1 - r.a0 + 5.0,
                h: r.hi - r.lo,
                fill: Some(STOCK),
                stroke: None,
                radius: 2.5,
            }),
            _ => ctx.out.push(Prim::Circle { cx: x, cy: y, r: 2.5, fill: Some(STOCK), stroke: None }),
        }
    };
    for j in 0..ncat {
        let c = cats.center(j);
        runs.at(ctx, c, &draw);
        if let (Some(h), Some(l)) = (get(high, j), get(low, j)) {
            let (yh, yl) = (vy(h), vy(l));
            runs.add(ctx, HIGH_LOW, [c, yh, yl, 0.0], (c, yh.min(yl), yh.max(yl)), &draw);
        }
        match (get(open, j), get(close, j)) {
            (Some(o), Some(cl)) => {
                let (yo, yc) = (vy(o), vy(cl));
                let (x, top, h) = (c - bw / 2.0, yo.min(yc), (yo - yc).abs().max(0.75));
                runs.add(ctx, if cl >= o { RISE } else { FALL }, [x, top, bw, h], (x, top, top + h), &draw);
            }
            (None, Some(cl)) => {
                let y = vy(cl);
                if high.is_some() {
                    runs.add(ctx, TICK, [c, c + tick, y, 0.0], (c, y - 0.625, y + 0.625), &draw);
                } else {
                    runs.add(ctx, DOT, [c, y, 0.0, 0.0], (c, y - 2.5, y + 2.5), &draw);
                }
            }
            _ => {}
        }
    }
    runs.finish(ctx, &draw);
}

#[cfg(test)]
mod quartile_tests {
    use super::*;

    #[test]
    fn box_whisker_default_quartiles_are_exclusive() {
        let values = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        assert_eq!(quantile(&values, 0.25, QuartileMethod::default()), 1.75);
        assert_eq!(quantile(&values, 0.5, QuartileMethod::default()), 3.5);
        assert_eq!(quantile(&values, 0.75, QuartileMethod::default()), 5.25);
    }

    #[test]
    fn quartile_methods_and_short_samples() {
        for (values, exclusive, inclusive) in [
            (vec![1., 2., 3.], (1., 3.), (1.5, 2.5)),
            (vec![1., 2., 3., 4.], (1.25, 3.75), (1.75, 3.25)),
            (vec![1., 2., 3., 4., 5.], (1.5, 4.5), (2., 4.)),
            (vec![1., 2., 3., 4., 5., 6., 7.], (2., 6.), (2.5, 5.5)),
            (vec![1., 1., 2., 3., 5., 8.], (1., 5.75), (1.25, 4.5)),
            (vec![1., 2.], (1., 2.), (1.25, 1.75)),
            (vec![1.], (1., 1.), (1., 1.)),
            (vec![], (0., 0.), (0., 0.)),
        ] {
            for (method, expected) in [(QuartileMethod::Exclusive, exclusive), (QuartileMethod::Inclusive, inclusive)] {
                assert_eq!((quantile(&values, 0.25, method), quantile(&values, 0.75, method)), expected);
            }
        }
    }
}
