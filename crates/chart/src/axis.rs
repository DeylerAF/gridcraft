//! Value-axis scaling ("nice numbers") and label formatting.

use gridcraft_core::region::EN_US;
use gridcraft_core::{DateSystem, Region, Value, number_to_text};
use gridcraft_model::{AxisCrosses, ChartAxis};
use gridcraft_numfmt::{NumberFormat, format_value_in};

/// Largest magnitude we plot; bigger values are clamped so ranges stay finite.
pub(crate) const MAX_ABS: f64 = 1e300;

/// An axis scale: `min..=max` with a label every `step`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub min: f64,
    pub max: f64,
    /// From one label to the next: the distance, or on a logarithmic scale how many times as much.
    pub step: f64,
    /// The base of a logarithmic scale.
    pub log: Option<f64>,
    /// The smallest value is at the far end.
    pub reversed: bool,
}

impl Scale {
    /// Most steps from one end of an axis to the other. Its ends at round values may add one at each side.
    const MAX_STEPS: f64 = 50.0;
    const MAX_TICKS: f64 = Self::MAX_STEPS + 2.0;
    /// Most small lines of a grid.
    const MAX_MINOR: usize = 500;

    /// An even scale from `min` to `max`.
    pub fn even(min: f64, max: f64, step: f64) -> Self {
        Scale { min, max, step, log: None, reversed: false }
    }

    /// Tick values from `min` to `max` (at most 53); none is past `max`.
    pub fn ticks(&self) -> Vec<f64> {
        let span = self.max - self.min;
        if !(span.is_finite() && self.step.is_finite() && self.step > 0.0 && span > 0.0) {
            return vec![self.min];
        }
        if self.log.is_some() {
            return self.powers();
        }
        let n = (span / self.step + 1e-6).floor();
        let every = (n / Self::MAX_TICKS).ceil().max(1.0);
        let n = (n / every).floor() as i64;
        (0..=n)
            .map(|i| {
                let v = self.min + i as f64 * every * self.step;
                // Snap away accumulated float error, but only onto a multiple of the step that is
                // really that close: a `min` off the step grid must keep its own ticks.
                let snapped = (v / self.step).round() * self.step;
                let v = if (snapped - v).abs() < self.step * 1e-9 { snapped } else { v };
                if v.abs() < self.step * 1e-9 { 0.0 } else { v }
            })
            .collect()
    }

    /// The labels of a logarithmic scale: each one `step` times the one before it.
    fn powers(&self) -> Vec<f64> {
        if !(self.min > 0.0 && self.step > 1.0) {
            return vec![self.min];
        }
        let n = ((self.max.ln() - self.min.ln()) / self.step.ln() + 1e-6).floor();
        let every = (n / Self::MAX_TICKS).ceil().max(1.0);
        let times = self.step.powf(every);
        let n = (n / every).floor() as usize;
        std::iter::successors(Some(self.min), |v| Some(v * times)).take(n + 1).filter(|v| v.is_finite()).collect()
    }

    /// The values between the labels that have a small line: every `minor`, else five of them to a step, or on
    /// a logarithmic scale the whole numbers of times the label before them. None when there would be too many.
    pub(crate) fn minor_ticks(&self, minor: Option<f64>) -> Vec<f64> {
        let ticks = self.ticks();
        let between: Vec<f64> = match self.log {
            Some(_) if self.step <= 100.0 => (2..self.step.ceil() as i64).map(|k| k as f64).collect(),
            Some(_) => return Vec::new(),
            None => {
                let minor = minor.unwrap_or(self.step / 5.0);
                let n = (self.step / minor - 1e-6).floor();
                if !(1.0..Self::MAX_MINOR as f64).contains(&n) {
                    return Vec::new();
                }
                (1..=n as i64).map(|k| k as f64 * minor).collect()
            }
        };
        let values = ticks.iter().flat_map(|tick| between.iter().map(move |k| if self.log.is_some() { tick * k } else { tick + k }));
        let values: Vec<f64> = values.filter(|v| *v < self.max).take(Self::MAX_MINOR + 1).collect();
        if values.len() > Self::MAX_MINOR { Vec::new() } else { values }
    }

    /// What tells a label how many decimals it needs.
    pub(crate) fn precision(&self) -> Option<f64> {
        self.log.is_none().then_some(self.step)
    }

    /// Where `v` is along the axis: 0 at its beginning and 1 at its end, less or more outside of it. A
    /// logarithmic scale has no place for what is not above zero: that is at its smallest value.
    pub(crate) fn place(&self, v: f64) -> f64 {
        let at = match self.log {
            Some(_) if v > 0.0 => (v.ln() - self.min.ln()) / (self.max.ln() - self.min.ln()),
            Some(_) => 0.0,
            None => (v - self.min) / (self.max - self.min),
        };
        if self.reversed { 1.0 - at } else { at }
    }

    /// Position of `v` along the axis, 0 at `min`, 1 at `max`, or the other way round (clamped to a sane band).
    pub fn frac(&self, v: f64) -> f32 {
        let span = self.max - self.min;
        if !(span.is_finite() && span > 0.0 && v.is_finite()) {
            return 0.0;
        }
        self.place(v).clamp(-1e3, 1e3) as f32
    }

    /// The same, for what is drawn from one value to another: it ends where the axis ends.
    pub(crate) fn within(&self, v: f64) -> f32 {
        self.frac(v).clamp(0.0, 1.0)
    }

    /// The value where another axis crosses this one.
    pub(crate) fn crossing(&self, crosses: AxisCrosses) -> f64 {
        match crosses {
            AxisCrosses::Auto => 0f64.max(self.min).min(self.max),
            AxisCrosses::Min => self.min,
            AxisCrosses::Max => self.max,
            AxisCrosses::At(v) if v.is_finite() => v.max(self.min).min(self.max),
            AxisCrosses::At(_) => self.min,
        }
    }
}

/// The numbers that a chart shows along one of its axes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Extent {
    pub lo: f64,
    pub hi: f64,
    /// The smallest one above zero, where a logarithmic scale can begin.
    pub positive: Option<f64>,
}

impl Extent {
    pub fn of(values: impl Iterator<Item = f64>) -> Option<Self> {
        values.fold(None, |sofar: Option<Extent>, v| {
            let positive = Some(v).filter(|v| *v > 0.0);
            let Some(e) = sofar else { return Some(Extent { lo: v, hi: v, positive }) };
            let positive = match (e.positive, positive) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            Some(Extent { lo: e.lo.min(v), hi: e.hi.max(v), positive })
        })
    }

    /// Between two numbers.
    pub fn between(lo: f64, hi: f64) -> Self {
        Extent { lo, hi, positive: [lo, hi].into_iter().filter(|v| *v > 0.0).reduce(f64::min) }
    }

    /// The scale of an axis that shows these numbers: what the axis fixes stays, the rest is worked out from them.
    pub fn scale(&self, force_zero: bool, axis: &ChartAxis) -> Scale {
        self.scale_like(nice_scale(self.lo, self.hi, force_zero), force_zero, axis)
    }

    /// The same, for an axis that is `auto` when nothing is fixed.
    pub fn scale_like(&self, auto: Scale, force_zero: bool, axis: &ChartAxis) -> Scale {
        let fixed = (axis.bounds(), axis.major_step());
        let scale = match axis.log() {
            Some(base) => self.logarithmic(base, axis),
            None if fixed == ((None, None), None) => auto,
            None => self.fixed(auto, force_zero, axis),
        };
        Scale { reversed: axis.reversed, ..scale }
    }

    fn fixed(&self, auto: Scale, force_zero: bool, axis: &ChartAxis) -> Scale {
        let (min, max) = axis.bounds();
        let (lo, hi) = automatic_ends(self.lo, self.hi, force_zero);
        let (mut from, mut to) = (min.unwrap_or(lo.max(auto.min)), max.unwrap_or(hi.min(auto.max)));
        if from >= to {
            // every number is outside of what is fixed
            let room = from.abs().max(to.abs()).max(1.0);
            if min.is_some() { to = from + room } else { from = to - room }
        }
        let own = axis.major_step().and_then(|step| apart((to - from) / step).map(|times| step * times));
        let step = own.unwrap_or_else(|| nice_step(from, to));
        let round = |end: f64| Some(clean(end * step)).filter(|v| (v / step).is_finite());
        let min = min.or_else(|| round((from / step + 1e-9).floor())).unwrap_or(from);
        let max = max.or_else(|| round((to / step - 1e-9).ceil())).unwrap_or(to);
        if min < max { Scale::even(min, max, step) } else { Scale::even(from, to, step) }
    }

    fn logarithmic(&self, base: f64, axis: &ChartAxis) -> Scale {
        let (min, max) = axis.bounds();
        let power = |v: f64, up: bool| {
            let n = v.ln() / base.ln();
            base.powf(if up { (n - 1e-9).ceil() } else { (n + 1e-9).floor() })
        };
        let smallest = self.positive.unwrap_or(1.0);
        let mut min = min.unwrap_or_else(|| if smallest >= 1.0 { 1.0 } else { power(smallest, false) });
        let mut max_auto = power(self.hi.max(smallest), true);
        if max_auto <= min {
            max_auto = min * base;
        }
        let max = max.unwrap_or(max_auto);
        if max <= min {
            min = max / base;
        }
        let step = axis.major_step().filter(|step| *step > 1.0).unwrap_or(base);
        let apart = apart((max.ln() - min.ln()) / step.ln()).unwrap_or(1.0);
        Scale { log: Some(base), ..Scale::even(min, max, step.powf(apart)) }
    }
}

/// How many of its `steps` an axis has from one label to the next: one, else as many as leave few enough labels, and a round number
/// of them, so that the labels are at round values. None when no number of them would do.
fn apart(steps: f64) -> Option<f64> {
    let needed = steps / Scale::MAX_STEPS;
    if needed <= 1.0 {
        return Some(1.0);
    }
    let power = 10f64.powf(needed.log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|times| times * power).find(|apart| *apart >= needed).filter(|apart| apart.is_finite())
}

pub(crate) fn clean(v: f64) -> f64 {
    if v.is_finite() { v.clamp(-MAX_ABS, MAX_ABS) } else { 0.0 }
}

/// The ends of an axis that shows `lo..=hi`, before they are rounded to its labels: with zero, when it has to be
/// there or is close to the numbers, and with a little room past the numbers, so that the largest one does not
/// touch the frame. Both are the same when the numbers say nothing.
fn automatic_ends(lo: f64, hi: f64, force_zero: bool) -> (f64, f64) {
    let (mut lo, mut hi) = (clean(lo), clean(hi));
    if lo > hi {
        std::mem::swap(&mut lo, &mut hi);
    }
    if force_zero || (lo > 0.0 && lo < hi * 5.0 / 6.0) || lo == hi {
        lo = lo.min(0.0);
    }
    if force_zero || (hi < 0.0 && hi > lo * 5.0 / 6.0) || lo == hi {
        hi = hi.max(0.0);
    }
    let range = hi - lo;
    if hi > 0.0 {
        hi += range * 0.05;
    }
    if lo < 0.0 {
        lo -= range * 0.05;
    }
    (lo, hi)
}

/// The smallest step of 1, 2 or 5 × 10ⁿ that needs at most eight of them for `lo..=hi`.
fn nice_step(lo: f64, hi: f64) -> f64 {
    let range = hi - lo;
    let e = (range / 8.0).log10().floor();
    for k in [e - 1.0, e, e + 1.0, e + 2.0] {
        let p = 10f64.powf(k);
        for m in [1.0, 2.0, 5.0] {
            let s = m * p;
            if !(s.is_finite() && s > 0.0) {
                continue;
            }
            let intervals = (hi / s - 1e-9).ceil() - (lo / s + 1e-9).floor();
            if intervals <= 8.0 {
                return s;
            }
        }
    }
    range
}

/// Picks a "nice" scale (steps of 1, 2 or 5 × 10ⁿ, 4–9 gridlines) covering `lo..=hi`.
///
/// `force_zero` always includes 0 (columns, bars, areas). Otherwise 0 is still included when the
/// data sits reasonably close to it (min below 5/6 of max), like common spreadsheet behaviour.
/// A little headroom is added past the data so the extreme value doesn't touch the frame.
pub fn nice_scale(lo: f64, hi: f64, force_zero: bool) -> Scale {
    let (lo, hi) = automatic_ends(lo, hi, force_zero);
    let range = hi - lo;
    // both zero, or too far apart
    if !range.is_finite() || range <= 0.0 {
        return Scale::even(0.0, 1.0, 0.2);
    }
    let step = nice_step(lo, hi);
    let mut min = (lo / step + 1e-9).floor() * step;
    let mut max = (hi / step - 1e-9).ceil() * step;
    if min.abs() < step * 1e-9 {
        min = 0.0;
    }
    if max.abs() < step * 1e-9 {
        max = 0.0;
    }
    if !(min.is_finite() && max.is_finite()) || max <= min {
        return Scale::even(lo, hi, range);
    }
    Scale::even(min, max, step)
}

/// A number format prepared once and reused for many labels.
pub(crate) struct Fmt {
    general: bool,
    fmt: NumberFormat,
    pub region: &'static Region,
}

impl Fmt {
    /// The format of the labels of an axis: its own, else `code`.
    pub fn of(axis: &ChartAxis, code: &str, region: &'static Region) -> Fmt {
        Fmt::new(axis.number_format.as_deref().unwrap_or(code), region)
    }
    pub fn new(code: &str, region: &'static Region) -> Fmt {
        let t = code.trim();
        let general = t.is_empty() || t.eq_ignore_ascii_case("general");
        Fmt { general, fmt: NumberFormat::parse_cached(if general { "General" } else { t }), region }
    }
    /// Formats `v`; `step` (axis labels) fixes the decimals for General.
    pub fn format(&self, v: f64, step: Option<f64>) -> String {
        let mut v = clean(v);
        if let Some(s) = step
            && s > 0.0
            && (v / s).abs() < 1e-9
        {
            v = 0.0;
        }
        if self.general {
            return regional(general_text(v, step), self.region);
        }
        let mut t = format_value_in(&Value::Number(v), &self.fmt, DateSystem::D1900, self.region).text;
        if t.chars().count() > 40 {
            t = t.chars().take(40).collect();
        }
        t
    }
}

/// Digits with the decimal mark of the region.
pub(crate) fn regional(text: String, region: &Region) -> String {
    if region.decimal == '.' { text } else { text.replace('.', &region.decimal.to_string()) }
}

fn general_text(v: f64, step: Option<f64>) -> String {
    if v == 0.0 {
        return "0".into();
    }
    match step {
        Some(s) if s.is_finite() && s > 0.0 && v.abs() < 1e11 && v.abs() >= 1e-9 => {
            // A step worked out as a little less than 1 is 1.
            let d = (-(s.log10() + 1e-9).floor()).clamp(0.0, 10.0) as usize;
            let t = format!("{:.*}", d, v);
            if t.trim_start_matches('-').chars().all(|c| c == '0' || c == '.') { "0".into() } else { t }
        }
        _ => number_to_text(v),
    }
}

/// Formats a number with a format code (General shows up to the precision implied by `step`).
pub fn format_number(v: f64, code: &str, step: Option<f64>) -> String {
    Fmt::new(code, &EN_US).format(v, step)
}
