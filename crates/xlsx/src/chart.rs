//! DrawingML charts (`xl/charts/chartN.xml`): reading the common 2-D/3-D chart groups into the
//! model, and writing model charts (with cached series values) from scratch.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use craft_drawingml::chart::{Chart as DmlChart, ChartType, Trendline as DmlTrendline, TrendlineType};
use craft_drawingml::color::SchemeSlot;
use craft_drawingml::style::{ColorBase, ColorRef as DmlColor, Fill as DmlFill};
use gridcraft_core::{CellRef, RangeRef, Value, category_levels};
use gridcraft_formula::Expr;
use gridcraft_model::{
    AxisText, BarSpacing, Chart, ChartAxes, ChartAxis, ChartDataTable, ChartKind, ChartText, Color, LegendPos, LineDash, Plotted, Series,
    SparklineEmpty, Trendline, TrendlineKind, Workbook,
};

use crate::drawing::{dml_color, srgb};
use crate::xml::{El, esc, num};

mod axes;
mod look;
mod sizes;

use axes::{Ax, axis_xml, side};

pub(crate) use axes::{ChartexAx, chartex_axis_xml, read_chartex as read_chartex_axes};
pub(crate) use look::{chartex_letters, chartex_text, chartex_title};
pub(crate) use sizes::{chartex_title_size, props_size};

// ---------------------------------------------------------------- reading

pub(crate) fn to_craft_el(e: &El) -> craft_xml::El {
    let mut out = craft_xml::El::new(e.name.as_str());
    out.attrs = e.attrs.clone();
    for c in &e.children {
        out.children.push(craft_xml::Node::El(to_craft_el(c)));
    }
    if !e.text.is_empty() {
        out.children.push(craft_xml::Node::Text(e.text.clone()));
    }
    out
}

pub(crate) fn map_dml_color(c: &DmlColor) -> Option<Color> {
    match &c.base {
        ColorBase::Rgb { rgb } => Some(Color::Rgb((u32::from(rgb.r) << 16) | (u32::from(rgb.g) << 8) | u32::from(rgb.b))),
        ColorBase::Scheme { slot } => {
            let i = match slot {
                SchemeSlot::Bg1 | SchemeSlot::Lt1 => 0,
                SchemeSlot::Tx1 | SchemeSlot::Dk1 => 1,
                SchemeSlot::Bg2 | SchemeSlot::Lt2 => 2,
                SchemeSlot::Tx2 | SchemeSlot::Dk2 => 3,
                SchemeSlot::Accent1 => 4,
                SchemeSlot::Accent2 => 5,
                SchemeSlot::Accent3 => 6,
                SchemeSlot::Accent4 => 7,
                SchemeSlot::Accent5 => 8,
                SchemeSlot::Accent6 => 9,
                SchemeSlot::Hlink => 10,
                SchemeSlot::FolHlink => 11,
                SchemeSlot::PhClr => return None,
            };
            let changes = c.mods.iter().filter_map(|change| Some((change.xml_name(), change.value()?)));
            Some(Color::Theme(i, crate::drawing::theme_tint(changes)))
        }
        ColorBase::System { last, .. } => Some(Color::Rgb((u32::from(last.r) << 16) | (u32::from(last.g) << 8) | u32::from(last.b))),
        ColorBase::Preset { .. } => None,
    }
}

/// Whether a line group draws markers: the group's `c:marker` is on (or missing) and not every
/// series hides its marker.
fn line_group_markers(g: &El) -> bool {
    let group_markers = g.child_val("marker").is_none_or(|v| v == "1" || v == "true");
    let all_none = g.kids("ser").all(|s| s.path(&["marker", "symbol"]).and_then(|m| m.attr("val")) == Some("none"));
    group_markers && !(all_none && g.kids("ser").next().is_some())
}

fn map_chart_type(k: ChartType, plot: Option<&El>) -> ChartKind {
    let line_groups = || plot.into_iter().flat_map(|p| p.kids("lineChart").chain(p.kids("line3DChart")));
    match k {
        ChartType::Column => ChartKind::ColumnClustered,
        ChartType::StackedColumn => ChartKind::ColumnStacked,
        ChartType::PercentColumn => ChartKind::ColumnStacked100,
        ChartType::Bar => ChartKind::BarClustered,
        ChartType::StackedBar => ChartKind::BarStacked,
        ChartType::PercentBar => ChartKind::BarStacked100,
        ChartType::Line => {
            let markers = line_groups().filter(|g| !matches!(g.child_val("grouping"), Some("stacked" | "percentStacked"))).any(line_group_markers);
            if markers { ChartKind::LineMarkers } else { ChartKind::Line }
        }
        ChartType::LineMarkers => ChartKind::LineMarkers,
        // `percentStacked` and `stacked` line groups both read as stacked lines; the grouping
        // tells them apart.
        ChartType::StackedLine => {
            let pct: Vec<&El> = line_groups().filter(|g| g.child_val("grouping") == Some("percentStacked")).collect();
            if pct.is_empty() {
                ChartKind::LineStacked
            } else if pct.iter().any(|g| line_group_markers(g)) {
                ChartKind::LineStacked100Markers
            } else {
                ChartKind::LineStacked100
            }
        }
        ChartType::Area => ChartKind::Area,
        ChartType::StackedArea => {
            let pct = plot
                .into_iter()
                .flat_map(|p| p.kids("areaChart").chain(p.kids("area3DChart")))
                .any(|g| g.child_val("grouping") == Some("percentStacked"));
            if pct { ChartKind::AreaStacked100 } else { ChartKind::AreaStacked }
        }
        ChartType::Pie => ChartKind::Pie,
        ChartType::Doughnut => ChartKind::Doughnut,
        ChartType::Scatter => {
            let marker_only = plot.and_then(|p| p.child("scatterChart")).is_some_and(|g| {
                let no_lines = g.kids("ser").all(|s| s.path(&["spPr", "ln"]).is_some_and(|l| l.child("noFill").is_some()));
                g.child_val("scatterStyle") == Some("marker") || (no_lines && g.kids("ser").next().is_some())
            });
            if marker_only { ChartKind::Scatter } else { ChartKind::ScatterLines }
        }
        ChartType::Bubble => ChartKind::Bubble,
        ChartType::Radar | ChartType::FilledRadar => ChartKind::Radar,
        ChartType::Stock => ChartKind::Stock,
        ChartType::Combo => ChartKind::Combo,
        _ => ChartKind::ColumnClustered,
    }
}

fn map_trendline(t: &DmlTrendline, el: Option<&El>) -> Trendline {
    let kind = match t.kind {
        TrendlineType::Linear => TrendlineKind::Linear,
        TrendlineType::Exp => TrendlineKind::Exponential,
        TrendlineType::Log => TrendlineKind::Logarithmic,
        TrendlineType::Power => TrendlineKind::Power,
        TrendlineType::Poly => TrendlineKind::Polynomial(t.order.unwrap_or(2).clamp(2, 6) as u8),
        TrendlineType::MovingAvg => TrendlineKind::MovingAverage(t.period.unwrap_or(2).clamp(2, 255)),
    };
    let ln = el.and_then(|e| e.path(&["spPr", "ln"]));
    let forecast = |name: &str, dml: Option<f64>| {
        Trendline::clamp_forecast(el.and_then(|e| e.child(name)).and_then(|c| c.attr_f64("val")).or(dml).unwrap_or(0.0))
    };
    Trendline {
        kind,
        name: t.name.clone(),
        forward: forecast("forward", t.forward),
        backward: forecast("backward", t.backward),
        intercept: t.intercept,
        display_equation: el.and_then(|e| e.child("dispEq")).map_or(t.disp_eq, |c| c.flag("val", true)),
        display_r_squared: el.and_then(|e| e.child("dispRSqr")).map_or(t.disp_r_sqr, |c| c.flag("val", true)),
        // What a file leaves out is a thin black line, not the dotted one a new trendline has.
        color: ln.and_then(|l| l.child("solidFill")).and_then(dml_color).or(Some(Color::Theme(1, 0))),
        width: ln.and_then(|l| l.attr_f64("w")).map(|w| (w / EMU_PER_PT) as f32).filter(|w| w.is_finite() && *w >= 0.0).or(Some(0.75)),
        dash: ln
            .and_then(|l| l.child("prstDash"))
            .and_then(|d| d.attr("val"))
            .and_then(|v| DASHES.iter().find(|(_, n)| *n == v).map(|(d, _)| *d))
            .or(Some(LineDash::Solid)),
    }
}

const MAX_CHART_CACHED_POINTS: usize = 16_777_216;

pub(crate) struct ChartReadBudget {
    remaining: usize,
    pub(crate) exceeded: bool,
    /// Excel 2007 wrote the workbook: what its charts leave out is what was usual in it, not what the standard says.
    pub(crate) excel_2007: bool,
}

impl ChartReadBudget {
    pub(crate) fn new() -> Self {
        Self { remaining: MAX_CHART_CACHED_POINTS, exceeded: false, excel_2007: false }
    }
}

/// Excel's maximum worksheet row count bounds cache expansion while preserving declared trailing gaps.
const MAX_CACHED_POINTS: usize = gridcraft_core::MAX_ROWS as usize;

/// The points of a cache or literal (`c` holds `ptCount`, `pts` the `<c:pt>`s), by index; missing
/// points are `None`. Points without a valid `idx` (schema-invalid, but some writers omit it) go
/// in document order. A missing, unreadable or too small `ptCount` gives way to the points present.
///
/// The workbook-wide budget is checked before allocation. If the requested count would exceed the
/// remaining budget, all present points are retained when they fit; only trailing gaps are
/// clamped. If present points extend past the remaining budget, points beyond that boundary are
/// dropped as well, and the caller is warned.
fn read_points<'a>(c: &El, pts: &'a El, budget: &mut ChartReadBudget) -> Option<Vec<Option<&'a str>>> {
    let at = |i: usize, p: &El| p.attr("idx").and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(i);
    let placed = || pts.kids("pt").enumerate().map(|(i, p)| (at(i, p), p)).filter(|(i, _)| *i < MAX_CACHED_POINTS);
    let highest = placed().map(|(i, _)| i + 1).max().unwrap_or(0);
    let requested =
        c.child_val("ptCount").and_then(|v| v.trim().parse::<usize>().ok()).map(|n| n.min(MAX_CACHED_POINTS).max(highest)).unwrap_or(highest);
    let count = if requested <= budget.remaining {
        requested
    } else {
        budget.exceeded = true;
        if highest <= budget.remaining { highest } else { budget.remaining }
    };
    budget.remaining = budget.remaining.saturating_sub(count);
    if count == 0 {
        return None;
    }
    let mut vals = vec![None; count];
    for (i, p) in placed() {
        if let (Some(slot), Some(v)) = (vals.get_mut(i), p.child("v")) {
            *slot = Some(v.text.as_str());
        }
    }
    Some(vals)
}

/// Points as an array constant. Missing points become `#N/A` (numbers) or `""` (text) so
/// positions line up.
pub(crate) fn literal<S: AsRef<str>>(points: &[Option<S>], numeric: bool) -> String {
    let items: Vec<String> = points
        .iter()
        .map(|v| match (v.as_ref().map(AsRef::as_ref), numeric) {
            (Some(t), true) => t.trim().parse::<f64>().ok().filter(|n| n.is_finite()).map_or_else(|| "#N/A".to_string(), num),
            (None, true) => "#N/A".to_string(),
            (Some(t), false) => format!("\"{}\"", t.replace('"', "\"\"")),
            (None, false) => "\"\"".to_string(),
        })
        .collect();
    format!("{{{}}}", items.join(","))
}

/// The points cached under a PivotChart series reference.
#[derive(Clone, Debug)]
struct CachedPoints {
    points: Vec<Option<String>>,
    numeric: bool,
    /// A `multiLvlStrRef` of more than one level: one column (or row) of cells per level, the
    /// innermost last. The cache holds the innermost level.
    multi_level: bool,
}

/// What a PivotChart series saved with its references, plotted when the referenced cells don't
/// hold it (see [`plot_cached`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct PivotSeriesCache {
    name: Option<String>,
    categories: Option<CachedPoints>,
    values: Option<CachedPoints>,
    /// The values' `numCache` format code.
    number_format: Option<String>,
}

/// `numCache`, `strCache`, or the innermost level of a `multiLvlStrCache`, under `cat` or `val`.
fn cached_points(e: Option<&El>, budget: &mut ChartReadBudget) -> Option<CachedPoints> {
    let e = e?;
    let owned = |p: Vec<Option<&str>>| p.into_iter().map(|v| v.map(str::to_string)).collect();
    if let Some(c) = e.path(&["numRef", "numCache"]) {
        Some(CachedPoints { points: owned(read_points(c, c, budget)?), numeric: true, multi_level: false })
    } else if let Some(c) = e.path(&["strRef", "strCache"]) {
        Some(CachedPoints { points: owned(read_points(c, c, budget)?), numeric: false, multi_level: false })
    } else {
        let c = e.path(&["multiLvlStrRef", "multiLvlStrCache"])?;
        let multi_level = c.kids("lvl").nth(1).is_some();
        Some(CachedPoints { points: owned(read_points(c, c.child("lvl")?, budget)?), numeric: false, multi_level })
    }
}

fn pivot_series_cache(s: &El, budget: &mut ChartReadBudget) -> PivotSeriesCache {
    PivotSeriesCache {
        name: s.path(&["tx", "strRef", "strCache", "pt", "v"]).map(|v| v.text.clone()),
        categories: cached_points(s.child("cat"), budget),
        values: cached_points(s.child("val"), budget),
        number_format: s
            .path(&["val", "numRef", "numCache", "formatCode"])
            .map(|c| c.text.trim())
            .filter(|c| !c.is_empty() && !c.eq_ignore_ascii_case("General"))
            .map(str::to_string),
    }
}

/// Whether a cell shows the cached point: numbers within rounding, text as is. A number cache
/// leaves out cells that hold no number.
fn point_matches(v: &Value, p: Option<&str>, numeric: bool) -> bool {
    match (v, p) {
        (Value::Number(n), Some(t)) => t.trim().parse::<f64>().is_ok_and(|c| c == *n || (c - n).abs() <= 1e-9 * c.abs().max(n.abs())),
        (Value::Number(_), None) => false,
        (_, None) => numeric || v.is_empty(),
        (_, Some(_)) if numeric => false,
        (Value::Text(s), Some(t)) => **s == *t,
        (Value::Bool(b), Some(t)) => t.eq_ignore_ascii_case(if *b { "TRUE" } else { "FALSE" }),
        (Value::Error(e), Some(t)) => e.as_str() == t,
        (Value::Empty, Some(t)) => t.is_empty(),
        (Value::Array(_), Some(_)) => false,
    }
}

/// Whether the cells a series formula refers to (on sheet `home` when unqualified) hold the
/// cached points, one cell per point. Of a multi-level block, the innermost level is compared.
fn live_matches(wb: &Workbook, home: usize, f: &str, p: &CachedPoints) -> bool {
    let Some(refs) = wb.reference_areas(home, f) else { return false };
    let mut areas = Vec::with_capacity(refs.len());
    for (si, range) in refs {
        let Some(sheet) = wb.sheet(si) else { return false };
        areas.push((sheet, range));
    }
    let n = p.points.len();
    if p.multi_level {
        // The last column of a block with a row per point, or the last row of one with a
        // column per point.
        let [(sheet, r)] = areas[..] else { return false };
        let leaf = if r.height() as usize == n {
            RangeRef::new(CellRef::new(r.start.row, r.end.col), r.end)
        } else if r.width() as usize == n {
            RangeRef::new(CellRef::new(r.end.row, r.start.col), r.end)
        } else {
            return false;
        };
        areas = vec![(sheet, leaf)];
    }
    if areas.iter().try_fold(0u64, |t, (_, r)| t.checked_add(r.count())) != Some(n as u64) {
        return false;
    }
    areas.iter().flat_map(|(sheet, r)| r.iter().map(|c| sheet.value(c))).zip(&p.points).all(|(v, pt)| point_matches(&v, pt.as_deref(), p.numeric))
}

/// A PivotChart's `<c:f>` formulas only approximate its PivotTable: often just the table's corner
/// cell, or a block that takes in the grand total row. Excel draws the chart from the PivotTable,
/// and the cached points are what it shows. When the cells a series' categories or values refer
/// to (on sheet `si`) don't hold their cached points, the series plots the cached points (and its
/// cached name) instead; refreshing the PivotTable rebinds the chart to live cells. A live
/// multi-level category block keeps its reference and draws only its innermost level.
pub(crate) fn plot_cached(wb: &Workbook, si: usize, ch: &mut Chart, caches: &[PivotSeriesCache]) {
    for (ser, c) in ch.series.iter_mut().zip(caches) {
        let stale = |f: Option<&str>, p: &&CachedPoints| !f.is_some_and(|f| live_matches(wb, si, f, p));
        let categories = c.categories.as_ref().filter(|p| stale(ser.categories.as_deref(), p)).map(|p| literal(&p.points, p.numeric));
        let values = c.values.as_ref().filter(|p| stale(Some(&ser.values), p)).map(|p| literal(&p.points, p.numeric));
        let name_stale = c.name.as_ref().is_some_and(|name| {
            let cached = CachedPoints { points: vec![Some(name.clone())], numeric: false, multi_level: false };
            !ser.name.as_deref().is_some_and(|f| live_matches(wb, si, f, &cached))
        });
        if categories.is_none() && c.categories.as_ref().is_some_and(|p| p.multi_level) {
            ser.innermost_categories = true;
        }
        if categories.is_none() && values.is_none() && !name_stale {
            continue;
        }
        if categories.is_some() {
            ser.categories = categories;
        }
        if let Some(v) = values {
            ser.values = v;
            ser.number_format.clone_from(&c.number_format);
        }
        if name_stale && let Some(name) = &c.name {
            ser.name = Some(format!("\"{}\"", name.replace('"', "\"\"")));
        }
    }
}

/// [`plot_cached`] for the PivotCharts read from a workbook (by chart id), once every sheet's
/// cells and defined names are in.
pub(crate) fn plot_pivot_caches(wb: &mut Workbook, pending: &[(u32, Vec<PivotSeriesCache>)]) {
    for (id, caches) in pending {
        let at = wb.sheets.iter().enumerate().find_map(|(si, sh)| sh.charts.iter().position(|c| c.id == *id).map(|ci| (si, ci)));
        let Some((si, ci)) = at else { continue };
        let Some(mut ch) = wb.sheet(si).and_then(|sh| sh.charts.get(ci)).cloned() else { continue };
        plot_cached(wb, si, &mut ch, caches);
        if let Some(slot) = wb.sheet_mut(si).and_then(|sh| sh.charts.get_mut(ci)) {
            *slot = ch;
        }
    }
}

fn literal_array(e: Option<&El>, budget: &mut ChartReadBudget) -> Option<String> {
    let e = e?;
    for k in ["numLit", "strLit"] {
        if let Some(l) = e.child(k) {
            return read_points(l, l, budget).map(|p| literal(&p, k == "numLit"));
        }
    }
    None
}

/// A chart reference (`<c:f>`) read from a file → model text. Keep explicit workbook scope.
pub(crate) fn chart_ref_from_file(text: &str) -> String {
    let text = text.trim();
    text.strip_prefix('=').unwrap_or(text).to_string()
}

const DASHES: [(LineDash, &str); 11] = [
    (LineDash::Solid, "solid"),
    (LineDash::Dot, "dot"),
    (LineDash::Dash, "dash"),
    (LineDash::LgDash, "lgDash"),
    (LineDash::DashDot, "dashDot"),
    (LineDash::LgDashDot, "lgDashDot"),
    (LineDash::LgDashDotDot, "lgDashDotDot"),
    (LineDash::SysDash, "sysDash"),
    (LineDash::SysDot, "sysDot"),
    (LineDash::SysDashDot, "sysDashDot"),
    (LineDash::SysDashDotDot, "sysDashDotDot"),
];

const EMU_PER_PT: f64 = 12_700.0;

/// Parses a legacy OOXML `<c:style val="..."/>` index (`1..=48`), trimming surrounding spaces.
fn parse_chart_style(val: &str) -> Option<u32> {
    val.trim().parse::<u32>().ok().filter(|s| (1..=48).contains(s))
}

fn group_kind(g: &El) -> Option<ChartKind> {
    let grouping = g.child_val("grouping").unwrap_or("standard");
    let stacked = grouping == "stacked";
    let pct = grouping == "percentStacked";
    Some(match g.name.as_str() {
        "barChart" | "bar3DChart" => {
            let bar = g.child_val("barDir") == Some("bar");
            match (bar, stacked, pct) {
                (false, true, _) => ChartKind::ColumnStacked,
                (false, _, true) => ChartKind::ColumnStacked100,
                (false, _, _) => ChartKind::ColumnClustered,
                (true, true, _) => ChartKind::BarStacked,
                (true, _, true) => ChartKind::BarStacked100,
                (true, _, _) => ChartKind::BarClustered,
            }
        }
        "lineChart" | "line3DChart" => {
            if stacked {
                ChartKind::LineStacked
            } else {
                // The group's kind is its first series' (each series may differ; see
                // `series_kind_in`).
                let (plain, marked) =
                    if pct { (ChartKind::LineStacked100, ChartKind::LineStacked100Markers) } else { (ChartKind::Line, ChartKind::LineMarkers) };
                match g.kids("ser").next() {
                    Some(first) => series_kind_in(g, marked, first),
                    None if g.child_val("marker").is_some_and(|v| v == "0" || v == "false") => plain,
                    None => marked,
                }
            }
        }
        "pieChart" | "pie3DChart" => ChartKind::Pie,
        "ofPieChart" => ChartKind::Pie,
        "doughnutChart" => ChartKind::Doughnut,
        "areaChart" | "area3DChart" => {
            if pct {
                ChartKind::AreaStacked100
            } else if stacked {
                ChartKind::AreaStacked
            } else {
                ChartKind::Area
            }
        }
        "scatterChart" => match g.kids("ser").next() {
            _ if g.child_val("scatterStyle") == Some("marker") => ChartKind::Scatter,
            Some(first) => series_kind_in(g, ChartKind::ScatterLines, first),
            None => ChartKind::ScatterLines,
        },
        "bubbleChart" => ChartKind::Bubble,
        "radarChart" => ChartKind::Radar,
        "stockChart" => ChartKind::Stock,
        _ => return None,
    })
}

/// The kind series `s` of group `g` (of kind `k`) is drawn as: in a line or 100% stacked line
/// group its own markers (none when it says so), in a scatter group its own lines; otherwise
/// the group's.
fn series_kind_in(g: &El, k: ChartKind, s: &El) -> ChartKind {
    let marked = || {
        let group_markers = g.child_val("marker").is_none_or(|v| v == "1" || v == "true");
        let none = s.path(&["marker", "symbol"]).and_then(|m| m.attr("val")) == Some("none");
        group_markers && !none
    };
    match k {
        ChartKind::Line | ChartKind::LineMarkers if marked() => ChartKind::LineMarkers,
        ChartKind::Line | ChartKind::LineMarkers => ChartKind::Line,
        ChartKind::LineStacked100 | ChartKind::LineStacked100Markers if marked() => ChartKind::LineStacked100Markers,
        ChartKind::LineStacked100 | ChartKind::LineStacked100Markers => ChartKind::LineStacked100,
        ChartKind::Scatter | ChartKind::ScatterLines if g.child_val("scatterStyle") != Some("marker") => {
            if s.path(&["spPr", "ln"]).is_some_and(|l| l.child("noFill").is_some()) { ChartKind::Scatter } else { ChartKind::ScatterLines }
        }
        k => k,
    }
}

fn rich_title(t: &El) -> Option<String> {
    let tx = t.child("tx")?;
    if let Some(rich) = tx.child("rich") {
        let paras: Vec<String> =
            rich.kids("p").map(|p| p.kids("r").filter_map(|r| r.child("t")).map(|t| t.text.as_str()).collect::<String>()).collect();
        let s = paras.join("\n");
        return if s.is_empty() { None } else { Some(s) };
    }
    if let Some(sr) = tx.child("strRef") {
        if let Some(v) = sr.path(&["strCache", "pt", "v"]) {
            return Some(v.text.clone());
        }
        return sr.child("f").map(|f| f.text.trim().to_string());
    }
    None
}

/// The text of an axis title (`c:title`): its rich text or cached reference, else Excel's default.
fn axis_title(t: &El) -> String {
    rich_title(t).unwrap_or_else(|| "Axis Title".into())
}

// Value axes looked at (and looked up) while finding a chart's primary axes, so a test can check
// the work grows with the file, not with its square.
#[cfg(test)]
thread_local! {
    pub(crate) static VAL_AXIS_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) fn from_dml_chart(dc: DmlChart, root: Option<&El>, budget: &mut ChartReadBudget) -> (Chart, Vec<PivotSeriesCache>) {
    let plot = root.and_then(|r| r.path(&["chart", "plotArea"]));
    let groups: Vec<&El> = plot.map(|p| p.children.iter().filter(|g| g.name.ends_with("Chart")).collect()).unwrap_or_default();
    fn ax_ids(g: &El) -> Vec<&str> {
        g.kids("axId").filter_map(|a| a.attr("val")).collect()
    }
    // An empty group draws nothing: the chart's kind and axes come from the groups with series
    // (a chart without series from its first group).
    let kinded: Vec<(&El, ChartKind)> = groups.iter().filter_map(|g| group_kind(g).map(|k| (*g, k))).collect();
    let with_series = kinded.iter().any(|(g, _)| g.child("ser").is_some());
    let drawing: Vec<(&El, ChartKind)> = kinded.iter().copied().filter(|(g, _)| !with_series || g.child("ser").is_some()).collect();
    let first_kind = drawing.first().map_or_else(|| map_chart_type(dc.kind, plot), |(_, k)| *k);
    // The primary axes are the pair whose value axis sits left or bottom (a secondary pair is on
    // the right or top), else the first group's; series on other axes are secondary.
    let backwards: HashSet<&str> = plot
        .into_iter()
        .flat_map(|p| p.children.iter())
        .filter(|a| a.path(&["scaling", "orientation"]).and_then(|o| o.attr("val")) == Some("maxMin"))
        .filter_map(|a| a.child_val("axId"))
        .collect();
    let mut val_sides: HashMap<&str, &str> = HashMap::new();
    for a in plot.into_iter().flat_map(|p| p.kids("valAx")) {
        #[cfg(test)]
        VAL_AXIS_VISITS.with(|n| n.set(n.get().saturating_add(1)));
        if let (Some(id), Some(pos)) = (a.child_val("axId"), a.child_val("axPos")) {
            let backwards = a.child_val("crossAx").is_some_and(|other| backwards.contains(other));
            val_sides.entry(id).or_insert(axes::usual_side(pos, backwards));
        }
    }
    let pairs: Vec<Vec<&str>> = drawing.iter().map(|(g, _)| ax_ids(g)).collect();
    let primary_axes: Vec<&str> = pairs
        .iter()
        .find(|ids| {
            #[cfg(test)]
            VAL_AXIS_VISITS.with(|n| n.set(n.get().saturating_add(1)));
            ids.get(1).is_some_and(|id| matches!(val_sides.get(id).copied(), Some("l" | "b")))
        })
        .or_else(|| pairs.iter().find(|ids| !ids.is_empty()))
        .cloned()
        .unwrap_or_default();
    // The axis titles are the primary pair's (an axis of another pair, or of an empty group, holds
    // another scale's titles), else the first of their kind in the file; a shown axis before a
    // deleted one, but for the values the one of a secondary pair, which is an axis of its own here.
    let primary = |a: &El| a.child_val("axId").is_some_and(|id| primary_axes.contains(&id));
    let shown = |a: &El| !a.child("delete").is_some_and(|c| c.flag("val", true));
    // The value axis of the secondary pair: the last of its group, as the other one of a scatter is a value axis too,
    // along the bottom or the top.
    let secondary = pairs.iter().filter(|ids| !primary_axes.is_empty() && **ids != primary_axes);
    let seconds: HashSet<&str> = secondary.filter_map(|ids| ids.iter().rev().copied().find(|id| val_sides.contains_key(id))).collect();
    let of_second = |a: &El| a.child_val("axId").is_some_and(|id| seconds.contains(id));
    let first_of = |tags: &[&str], pos: &[&str], values: bool| -> Option<&El> {
        let fits = |a: &&El| tags.contains(&a.name.as_str()) && (pos.is_empty() || a.child_val("axPos").is_some_and(|p| pos.contains(&p)));
        let axes = plot.into_iter().flat_map(|p| p.children.iter()).filter(fits);
        let ranked: [&dyn Fn(&El) -> bool; 4] = [&|a| primary(a) && shown(a), &|a| shown(a) && !(values && of_second(a)), &primary, &|_| true];
        ranked.into_iter().find_map(|r| axes.clone().find(|a| r(a)))
    };
    // The primary pair's group says whether its axes are both value axes (a scatter's).
    let primary_kind = drawing.iter().zip(&pairs).find(|(_, ids)| **ids == primary_axes).map_or(first_kind, |((_, k), _)| *k);
    let of_numbers = matches!(primary_kind, ChartKind::Scatter | ChartKind::ScatterLines | ChartKind::Bubble);
    let (x_ax, y_ax) = if of_numbers {
        (first_of(&["valAx"], &["b", "t"], false), first_of(&["valAx"], &["l", "r"], true))
    } else {
        (first_of(&["catAx", "dateAx"], &[], false), first_of(&["valAx"], &[], true))
    };
    let of_second = |a: &&El| of_second(a) && !y_ax.is_some_and(|y| std::ptr::eq(y, *a));
    let of_seconds: Vec<&El> = plot.into_iter().flat_map(|p| p.kids("valAx")).filter(of_second).collect();
    let second = of_seconds.iter().find(|a| shown(a)).or(of_seconds.first()).copied();
    let title_of = |a: Option<&El>| a.and_then(|a| a.child("title")).map(axis_title);
    let axis_titles = if plot.is_some() { (title_of(x_ax), title_of(y_ax)) } else { dc.axis_titles.clone() };
    let second_title = title_of(second);
    // Each series element with its axes and the kind its group draws it as (a line's markers and
    // a scatter's lines are the series' own), in the order the shared reader lists them.
    let ser_els: Vec<(&El, bool, ChartKind)> = groups
        .iter()
        .flat_map(|g| {
            let ids = ax_ids(g);
            let sec = !ids.is_empty() && ids != primary_axes;
            let k = group_kind(g);
            g.kids("ser").map(move |s| (s, sec, k.map_or(first_kind, |k| series_kind_in(g, k, s))))
        })
        .collect();
    let series_labels = dc.series.iter().any(|s| s.data_labels == Some(true));
    let pivot = dc.pivot_source.as_deref().map(strip_book).filter(|n| !n.is_empty()).map(str::to_string);
    // Whether each point has a colour of its own, where the chart says other than its kind has anyway.
    let round = matches!(first_kind, ChartKind::Pie | ChartKind::Doughnut);
    let vary = drawing.first().map(|(g, _)| g.child("varyColors").is_some_and(|c| c.flag("val", true))).filter(|vary| *vary != round);
    let varied = vary.unwrap_or(round) && (round || dc.series.len() == 1);
    let mut of_first = None;
    let series = dc
        .series
        .into_iter()
        .enumerate()
        .map(|(i, s)| {
            let (sel, sec, drawn) = match ser_els.get(i).copied() {
                Some((el, sec, k)) => (Some(el), sec, k),
                None => (None, s.secondary_axis, s.kind.map_or(first_kind, |k| map_chart_type(k, plot))),
            };
            let of_lines = {
                use ChartKind::*;
                matches!(drawn, Line | LineMarkers | LineStacked | LineStacked100 | LineStacked100Markers | Scatter | ScatterLines)
            };
            let filled = !of_lines && drawn != ChartKind::Radar;
            // The line around a shape is not its colour, but where nothing else of it shows.
            let of_line = if filled && s.fill.is_none() { None } else { s.line.as_ref() };
            let color = s
                .fill
                .as_ref()
                .and_then(|f| match f {
                    DmlFill::Solid { color } => map_dml_color(color),
                    _ => None,
                })
                .or_else(|| {
                    of_line.and_then(|l| l.fill.as_ref()).and_then(|f| match f {
                        DmlFill::Solid { color } => map_dml_color(color),
                        _ => None,
                    })
                })
                .or_else(|| {
                    // The dash of a day's closing price has the grey of the lines around it, which is no colour of the series.
                    let mark = sel.and_then(|e| e.path(&["marker", "spPr", "solidFill"])).and_then(dml_color);
                    mark.filter(|c| drawn != ChartKind::Stock || *c != look::STOCK.color())
                });
            let accent = |at: u32| u8::try_from(4 + at).ok().filter(|i| *i < 10).map(|i| Color::Theme(i, 0));
            // A bubble chart states the theme's colours to let a part of them through.
            let color = color.filter(|c| drawn != ChartKind::Bubble || Some(*c) != accent(i as u32 % 6));
            let mut trendline_els = sel
                .into_iter()
                .flat_map(|e| e.kids("trendline").take(16))
                .filter(|e| e.child("trendlineType").and_then(|c| c.attr("val")).and_then(TrendlineType::from_xml).is_some());
            let values_el = sel.and_then(|e| e.child("val").or_else(|| e.child("yVal")));
            // Excel states the colour of every slice; one with the colour it has anyway has none of its own.
            let round = matches!(drawn, ChartKind::Pie | ChartKind::Doughnut);
            // The first one has the colour of the first series, if that has one.
            let of_first = *of_first.get_or_insert(color);
            let first = if round { of_first } else { color };
            let varied = varied && (round || color.is_none());
            let automatic = |at: u32| if varied && (at > 0 || first.is_none()) { accent(at) } else { first };
            let points = sel
                .into_iter()
                .flat_map(|e| e.kids("dPt"))
                .take(MAX_POINTS)
                .filter_map(|point| Some((point.child_val("idx")?.parse().ok()?, point_color(point, filled)?)))
                .filter(|(at, own)| automatic(*at) != Some(*own))
                .collect();
            let series = Series {
                name: s.refs.name.as_deref().map(chart_ref_from_file).or_else(|| (!s.name.is_empty()).then(|| literal_name_from_file(s.name))),
                categories: s
                    .refs
                    .categories
                    .as_deref()
                    .map(chart_ref_from_file)
                    .or_else(|| literal_array(sel.and_then(|e| e.child("cat").or_else(|| e.child("xVal"))), budget)),
                values: s.refs.values.as_deref().map(chart_ref_from_file).or_else(|| literal_array(values_el, budget)).unwrap_or_default(),
                bubble_sizes: s
                    .refs
                    .sizes
                    .as_deref()
                    .map(chart_ref_from_file)
                    .or_else(|| literal_array(sel.and_then(|e| e.child("bubbleSize")), budget)),
                color,
                secondary: sec,
                kind: None,
                quartiles: Default::default(),
                // A line that says nothing of it is a curve, but in a file of Excel 2007.
                smooth: sel.map_or(s.smooth, |e| match e.child("smooth") {
                    Some(own) => own.flag("val", true),
                    None => !budget.excel_2007 && of_lines && drawn != ChartKind::Scatter,
                }),
                trendlines: s.trendlines.iter().map(|t| map_trendline(t, trendline_els.next())).collect(),
                points,
                number_format: values_el
                    .filter(|v| v.child("numRef").is_none())
                    .and_then(|v| v.path(&["numLit", "formatCode"]))
                    .map(|c| c.text.trim())
                    .filter(|c| !c.is_empty() && !c.eq_ignore_ascii_case("General"))
                    .map(str::to_string),
                innermost_categories: false,
                unmarked: drawn == ChartKind::ScatterLines
                    && sel.is_some_and(|e| e.path(&["marker", "symbol"]).and_then(|m| m.attr("val")) == Some("none")),
            };
            // A PivotChart's series keep their cached points, sorted with them below.
            let cache = pivot.is_some().then(|| sel.map(|e| pivot_series_cache(e, budget)).unwrap_or_default());
            (series, drawn, sel, cache)
        })
        .collect::<Vec<_>>();
    // Series in the order the file gives them (`c:order`), whichever group holds them.
    let order = |e: Option<&El>| e.and_then(|s| s.child_val("order")).and_then(|v| v.parse::<u32>().ok());
    let mut series = series;
    if series.iter().all(|(_, _, e, _)| order(*e).is_some()) {
        series.sort_by_key(|(_, _, e, _)| order(*e));
    }
    let mut drawn = Vec::with_capacity(series.len());
    let mut caches = Vec::new();
    let series: Vec<Series> = series
        .into_iter()
        .map(|(s, k, _, cache)| {
            drawn.push(k);
            caches.extend(cache);
            s
        })
        .collect();
    // How wide the bars of each pair of axes are.
    let bars = [false, true].map(|second| {
        let of = drawing
            .iter()
            .zip(&pairs)
            .find(|((g, _), ids)| matches!(g.name.as_str(), "barChart" | "bar3DChart") && (!ids.is_empty() && **ids != primary_axes) == second);
        of.map_or_else(BarSpacing::default, |((g, kind), _)| bar_spacing(g, *kind))
    });
    let legend = match dc.legend.as_deref() {
        None => LegendPos::None,
        Some("b") => LegendPos::Bottom,
        Some("t") => LegendPos::Top,
        Some("l") => LegendPos::Left,
        Some(_) => LegendPos::Right,
    };
    let hole_size =
        if plot.is_some_and(|p| p.child("doughnutChart").is_some()) { (dc.hole_size * 100.0).round().clamp(10.0, 90.0) as u8 } else { 75 };
    // No `<c:title>`: an automatic title (a lone series' name), unless the file deleted it.
    let title = match root.and_then(|r| r.child("chart")) {
        Some(c) => match c.child("title") {
            // One that says how it looks, not what it says, is automatic too.
            Some(t) if t.child("tx").is_none() && series.len() == 1 => None,
            Some(t) => rich_title(t).or(dc.title),
            None if c.child("autoTitleDeleted").is_some_and(|d| d.flag("val", true)) => Some(String::new()),
            None => None,
        },
        None => dc.title,
    };
    let (axes, gridlines) = axes::read([x_ax, y_ax, second], of_numbers, budget.excel_2007);
    let mut ch = Chart {
        id: 0,
        kind: first_kind,
        anchor: Default::default(),
        title,
        series,
        legend,
        data_labels: dc.data_labels || series_labels,
        data_table: dc.data_table.map(|t| ChartDataTable {
            show_keys: t.show_keys,
            horizontal_border: t.horizontal_border,
            vertical_border: t.vertical_border,
            outline: t.outline,
        }),
        gridlines,
        // Excel can wrap the legacy chart style in mc:AlternateContent.
        // The c14 Choice uses different IDs, so read the c:style Fallback.
        style: root
            .and_then(|r| {
                r.child_val("style").and_then(parse_chart_style).or_else(|| {
                    r.kids("AlternateContent")
                        .filter_map(|wrapper| wrapper.child("Fallback"))
                        .find_map(|fallback| fallback.child_val("style").and_then(parse_chart_style))
                })
            })
            .or_else(|| (1..=48).contains(&dc.style).then_some(dc.style))
            .unwrap_or(Chart::DEFAULT_STYLE),
        hole_size,
        first_slice_angle: dc.first_slice_angle,
        x_title: axis_titles.0,
        y_title: axis_titles.1,
        y2_title: second_title,
        source: None,
        by_rows: false,
        pivot,
        plotted: root.and_then(|r| r.child("chart")).map(plotted).unwrap_or_default(),
        text: sizes::chart_text(root, plot, [x_ax, y_ax, second]),
        axes,
        bars,
        vary,
    };
    // Series of one family are one chart; series of other families make a combination chart.
    ch.set_drawn_kinds(&drawn, first_kind);
    (ch, caches)
}

/// How wide the bars of a group of them, of `kind`, are. Excel has the bars of a stack beside each other when the group does not say
/// how much of them lies over each other, but not those with depth, which cannot say it.
fn bar_spacing(group: &El, kind: ChartKind) -> BarSpacing {
    // A strict file has a percent sign after them.
    let number = |name: &str| {
        let own = group.child_val(name)?.trim().trim_end_matches('%').parse::<f64>().ok()?;
        own.is_finite().then(|| own.round() as i64)
    };
    let overlap = if group.name == "bar3DChart" { None } else { number("overlap").or(group.kids("ser").nth(1).map(|_| 0)) };
    BarSpacing::new(number("gapWidth"), overlap, kind)
}

/// Which cells of its data a chart plots. Excel leaves out the elements of what it does by default.
fn plotted(chart: &El) -> Plotted {
    Plotted {
        hidden: chart.child("plotVisOnly").is_some_and(|only| !only.flag("val", true)),
        blanks: match chart.child("dispBlanksAs").map(|blanks| blanks.attr("val").unwrap_or("zero")) {
            Some("zero") => SparklineEmpty::Zero,
            Some("span") => SparklineEmpty::Span,
            _ => SparklineEmpty::Gap,
        },
        ..Plotted::default()
    }
}

/// A chart part, with the cached points of each series when it is a PivotChart (empty otherwise),
#[cfg(test)]
pub(crate) fn read_chart(root: &El) -> Option<(Chart, Vec<PivotSeriesCache>)> {
    let mut budget = ChartReadBudget::new();
    read_chart_with_budget(root, &mut budget)
}

pub(crate) fn read_chart_with_budget(root: &El, budget: &mut ChartReadBudget) -> Option<(Chart, Vec<PivotSeriesCache>)> {
    let craft = to_craft_el(root);
    let dc = craft_drawingml::chart::read::chart_from(&craft)?;
    Some(from_dml_chart(dc, Some(root), budget))
}

// ---------------------------------------------------------------- writing

#[derive(Clone, Copy, PartialEq)]
enum G {
    Bar { bar: bool, grouping: &'static str },
    Line { grouping: &'static str, markers: bool },
    Pie,
    Doughnut,
    Area { grouping: &'static str },
    Scatter { lines: bool },
    Bubble,
    Radar,
    Stock,
}

/// The kind of axes a group is drawn on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Axes {
    /// None: pie and doughnut.
    None,
    /// Categories across, values up: columns, lines, areas, stock, radar.
    Category,
    /// Categories down, values across: horizontal bars.
    Horizontal,
    /// Values both ways: scatter and bubble.
    Values,
}

fn axes_of(g: G) -> Axes {
    match g {
        G::Pie | G::Doughnut => Axes::None,
        G::Bar { bar: true, .. } => Axes::Horizontal,
        G::Scatter { .. } | G::Bubble => Axes::Values,
        _ => Axes::Category,
    }
}

/// Group `g` drawn on axes of kind `family`: itself where it fits, else the nearest group that
/// does (a line-like series as lines, others as columns, bars or scatter).
fn fit_axes(g: G, family: Axes) -> G {
    let own = axes_of(g);
    if own == family || family == Axes::None {
        return g;
    }
    let line_like = matches!(g, G::Line { .. } | G::Area { .. } | G::Radar | G::Scatter { .. });
    match family {
        Axes::None => g,
        Axes::Category if line_like => G::Line { grouping: "standard", markers: false },
        Axes::Category => G::Bar { bar: false, grouping: "clustered" },
        Axes::Horizontal => G::Bar { bar: true, grouping: "clustered" },
        Axes::Values => G::Scatter { lines: true },
    }
}

/// The format of the labels of an axis that takes the one of its numbers: Excel says percentages for stacks of 100 percent, and
/// LibreOffice shows what the file says.
fn linked_format(groups: &[(G, Vec<(usize, &Series)>)]) -> &'static str {
    let percent = |g: &G| match g {
        G::Bar { grouping, .. } | G::Line { grouping, .. } | G::Area { grouping } => *grouping == "percentStacked",
        _ => false,
    };
    if !groups.is_empty() && groups.iter().all(|(g, _)| percent(g)) { "0%" } else { "General" }
}

fn group_for(k: ChartKind) -> G {
    match k {
        ChartKind::ColumnStacked => G::Bar { bar: false, grouping: "stacked" },
        ChartKind::ColumnStacked100 => G::Bar { bar: false, grouping: "percentStacked" },
        ChartKind::BarClustered => G::Bar { bar: true, grouping: "clustered" },
        ChartKind::BarStacked => G::Bar { bar: true, grouping: "stacked" },
        ChartKind::BarStacked100 => G::Bar { bar: true, grouping: "percentStacked" },
        ChartKind::Line => G::Line { grouping: "standard", markers: false },
        ChartKind::LineMarkers => G::Line { grouping: "standard", markers: true },
        ChartKind::LineStacked => G::Line { grouping: "stacked", markers: false },
        ChartKind::LineStacked100 => G::Line { grouping: "percentStacked", markers: false },
        ChartKind::LineStacked100Markers => G::Line { grouping: "percentStacked", markers: true },
        ChartKind::Pie => G::Pie,
        ChartKind::Doughnut => G::Doughnut,
        ChartKind::Area => G::Area { grouping: "standard" },
        ChartKind::AreaStacked => G::Area { grouping: "stacked" },
        ChartKind::AreaStacked100 => G::Area { grouping: "percentStacked" },
        ChartKind::Scatter => G::Scatter { lines: false },
        ChartKind::ScatterLines => G::Scatter { lines: true },
        ChartKind::Bubble => G::Bubble,
        ChartKind::Radar => G::Radar,
        ChartKind::Stock => G::Stock,
        // Combo charts start from clustered columns; chartex kinds have their own part.
        _ => G::Bar { bar: false, grouping: "clustered" },
    }
}

const MAX_CACHE: u64 = 100_000;
/// Most points of a series with a colour of their own.
pub(crate) const MAX_POINTS: usize = 10_000;

/// The sheet and range a single-area reference or reference-valued name points to.
fn ref_target(wb: &Workbook, sheet_idx: usize, f: &str) -> Option<(usize, RangeRef)> {
    let areas = wb.reference_areas(sheet_idx, f)?;
    let [area] = areas.as_slice() else { return None };
    Some(*area)
}

/// Values of a same-workbook reference or reference-valued name, in union/row-major order.
pub(crate) fn ref_values(wb: &Workbook, sheet_idx: usize, f: &str) -> Option<Vec<Value>> {
    let areas = wb.reference_areas(sheet_idx, f)?;
    let mut values = Vec::new();
    for (si, mut range) in areas {
        let sheet = wb.sheet(si)?;
        // Whole columns/rows keep their start so point indices keep matching the reference.
        if let Some(u) = sheet.used_range() {
            if range.is_full_cols() {
                range.end.row = range.end.row.min(u.end.row.max(range.start.row));
            }
            if range.is_full_rows() {
                range.end.col = range.end.col.min(u.end.col.max(range.start.col));
            }
        }
        if range.count() > MAX_CACHE.saturating_sub(values.len() as u64) {
            return None;
        }
        values.extend(range.iter().map(|c| sheet.value(c)));
    }
    Some(values)
}

fn is_ref(f: &str) -> bool {
    matches!(gridcraft_formula::parse(f), Ok(Expr::Ref(_)))
}

/// The items of an array constant (`{1,"a";#N/A,2}`), row-major; nothing for anything else.
fn array_items(f: &str) -> Vec<Expr> {
    match gridcraft_formula::parse(f) {
        Ok(Expr::Array(rows)) => rows.into_iter().flatten().collect(),
        _ => Vec::new(),
    }
}
/// A chart reference for `<c:f>`. Excel needs a name qualified there: with a bare `Name` it
/// draws the whole chart blank, with no repair prompt (observed in Excel for Windows,
/// Microsoft 365). A workbook-scoped name is written `[0]!Name`, as Excel writes it, a
/// sheet-scoped one `Sheet!Name`; an undefined name gets `[0]!`, as the file it came from had.
fn chart_ref_to_file(wb: &Workbook, si: usize, f: &str) -> String {
    let on_sheet = |i: usize, n: &str| wb.sheet(i).map(|sh| format!("{}!{n}", gridcraft_formula::quote_sheet(&sh.name)));
    match wb.name_reference(si, f) {
        Some((Some(i), n, _)) => on_sheet(i, &n).unwrap_or_else(|| crate::fmla::text_to_file(f)),
        Some((None, n, def)) => {
            def.and_then(|d| d.scope).and_then(|i| on_sheet(i, &n)).unwrap_or_else(|| format!("{}{n}", gridcraft_formula::WORKBOOK_NAME_PREFIX))
        }
        None => crate::fmla::text_to_file(f),
    }
}

/// A series name that refers to a defined name (as opposed to literal text that parses as one).
fn is_defined_name(wb: &Workbook, si: usize, f: &str) -> bool {
    wb.name_reference(si, f).is_some_and(|(_, _, d)| d.is_some())
}

/// `fmt` is the format code saved with literal values (`numLit`); references save their cells'.
fn num_data(tag: &str, f: Option<&str>, fmt: Option<&str>, wb: &Workbook, si: usize) -> String {
    let f = f.unwrap_or("").trim();
    if f.is_empty() {
        return format!("<c:{tag}><c:numLit><c:ptCount val=\"0\"/></c:numLit></c:{tag}>");
    }
    if f.starts_with('{') {
        let items = array_items(f);
        let fmt = esc(fmt.unwrap_or("General"));
        let mut s = format!("<c:{tag}><c:numLit><c:formatCode>{fmt}</c:formatCode><c:ptCount val=\"{}\"/>", items.len());
        for (i, e) in items.iter().enumerate() {
            let n = match e {
                Expr::Number(n) => Some(*n),
                Expr::Unary(gridcraft_formula::UnOp::Neg, x) => match **x {
                    Expr::Number(n) => Some(-n),
                    _ => None,
                },
                _ => None,
            };
            // Anything else (`#N/A`, text) is a gap: its index is left out.
            if let Some(n) = n {
                let _ = write!(s, "<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", num(n));
            }
        }
        let _ = write!(s, "</c:numLit></c:{tag}>");
        return s;
    }
    let mut s = format!("<c:{tag}><c:numRef><c:f>{}</c:f>", esc(&chart_ref_to_file(wb, si, f)));
    if let Some(vals) = ref_values(wb, si, f) {
        let _ = write!(s, "<c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"{}\"/>", vals.len());
        for (i, v) in vals.iter().enumerate() {
            if let Value::Number(n) = v {
                let _ = write!(s, "<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", num(*n));
            }
        }
        s.push_str("</c:numCache>");
    }
    let _ = write!(s, "</c:numRef></c:{tag}>");
    s
}

/// Splits the inside of an array constant on `,` and `;` outside double quotes; inside quotes `""` is a literal quote.
/// Unquoted items are trimmed; quoted ones keep the text between the quotes and drop the spaces around them.
pub(crate) fn split_array_items(inner: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut in_quote = false;
    let mut chars = inner.chars().peekable();
    let finish = |cur: &mut String, quoted: &mut bool| {
        let text = std::mem::take(cur);
        let item = if *quoted { text } else { text.trim().to_string() };
        *quoted = false;
        item
    };
    while let Some(c) = chars.next() {
        match c {
            '"' if in_quote && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => {
                if !quoted && cur.trim().is_empty() {
                    cur.clear();
                }
                in_quote = !in_quote;
                quoted = true;
            }
            ',' | ';' if !in_quote => items.push(finish(&mut cur, &mut quoted)),
            c if quoted && !in_quote && c.is_whitespace() => {}
            _ => cur.push(c),
        }
    }
    items.push(finish(&mut cur, &mut quoted));
    items
}

fn str_data(tag: &str, f: &str, wb: &Workbook, si: usize) -> String {
    let f = f.trim();
    if f.starts_with('{') {
        let vals = split_array_items(f.trim_matches(|c| c == '{' || c == '}'));
        let mut s = format!("<c:{tag}><c:strLit><c:ptCount val=\"{}\"/>", vals.len());
        for (i, v) in vals.iter().enumerate() {
            let _ = write!(s, "<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", esc(v));
        }
        let _ = write!(s, "</c:strLit></c:{tag}>");
        return s;
    }
    let mut s = format!("<c:{tag}><c:strRef><c:f>{}</c:f>", esc(&chart_ref_to_file(wb, si, f)));
    if let Some(vals) = ref_values(wb, si, f) {
        let _ = write!(s, "<c:strCache><c:ptCount val=\"{}\"/>", vals.len());
        for (i, v) in vals.iter().enumerate() {
            if !v.is_empty() {
                let _ = write!(s, "<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", esc(&v.display()));
            }
        }
        s.push_str("</c:strCache>");
    }
    let _ = write!(s, "</c:strRef></c:{tag}>");
    s
}

/// Keep a file's literal label distinct from a parenthesized or synthetic chart name.
/// Formula-bearing `c:f`/`cx:f` text never passes through this literal boundary.
pub(crate) fn literal_name_from_file(text: String) -> String {
    let trimmed = text.trim();
    let bare = trimmed.strip_prefix(gridcraft_formula::WORKBOOK_NAME_PREFIX).unwrap_or(trimmed);
    let synthetic = bare.get(0.."_xlchart.".len()).is_some_and(|prefix| prefix.eq_ignore_ascii_case("_xlchart."));
    if synthetic || matches!(gridcraft_formula::parse(trimmed), Ok(Expr::Paren(_))) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text }
}

/// The text of a literal series name: a quoted formula literal (`"Sales ""East"""`) without its
/// quotes and with `""` read as `"`; bare text as is.
pub(crate) fn literal_text(n: &str) -> std::borrow::Cow<'_, str> {
    match n.trim().strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        Some(t) => t.replace("\"\"", "\"").into(),
        None => n.into(),
    }
}

/// `<c:cat>` of a series: a string reference, or a multi-level one (`multiLvlStrRef`) when the
/// category range has more columns than a column of values (or more rows than a row of values:
/// year beside month). Its cache lists the innermost level first, then each outer level with
/// only the cells that start a group, as Excel writes it.
fn cat_data(f: &str, values: &str, wb: &Workbook, si: usize) -> String {
    multi_level_cat(f.trim(), values, wb, si).unwrap_or_else(|| str_data("cat", f, wb, si))
}

fn multi_level_cat(f: &str, values: &str, wb: &Workbook, si: usize) -> Option<String> {
    let (sheet, range) = ref_target(wb, si, f)?;
    let value_range = ref_target(wb, si, values).map(|(_, r)| r);
    let levels = category_levels(&range, value_range.as_ref())?;
    if range.count() > MAX_CACHE {
        return None;
    }
    let sheet = wb.sheet(sheet)?;
    let (w, h) = (range.width() as usize, range.height() as usize);
    let text = |row: usize, col: usize| -> String {
        let v = range.start.offset(row as i64, col as i64).map(|c| sheet.value(c));
        v.filter(|v| !v.is_empty()).map(|v| v.display()).unwrap_or_default()
    };
    // The innermost level (nearest the values), then the outer ones.
    let (n, lvls): (usize, Vec<Vec<String>>) = if levels.by_columns {
        (h, (0..=levels.outer as usize).filter_map(|k| (w - 1).checked_sub(k)).map(|c| (0..h).map(|r| text(r, c)).collect()).collect())
    } else {
        (w, (0..=levels.outer as usize).filter_map(|k| (h - 1).checked_sub(k)).map(|r| (0..w).map(|c| text(r, c)).collect()).collect())
    };
    let mut s = format!("<c:cat><c:multiLvlStrRef><c:f>{}</c:f><c:multiLvlStrCache><c:ptCount val=\"{n}\"/>", esc(&chart_ref_to_file(wb, si, f)));
    for lvl in &lvls {
        s.push_str("<c:lvl>");
        for (i, v) in lvl.iter().enumerate() {
            if !v.is_empty() {
                let _ = write!(s, "<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", esc(v));
            }
        }
        s.push_str("</c:lvl>");
    }
    s.push_str("</c:multiLvlStrCache></c:multiLvlStrRef></c:cat>");
    Some(s)
}

/// The colour a `c:dPt` gives its point: the fill of its shape, or none, when the point is `filled`, and that of its marker or
/// of its line when it is one of a line.
fn point_color(point: &El, filled: bool) -> Option<Color> {
    if filled {
        let none = point.path(&["spPr", "noFill"]).map(|_| Color::Auto);
        return none.or_else(|| point.path(&["spPr", "solidFill"]).and_then(dml_color));
    }
    let paths: [&[&str]; 3] = [&["marker", "spPr", "solidFill"], &["spPr", "solidFill"], &["spPr", "ln", "solidFill"]];
    paths.iter().find_map(|path| point.path(path).and_then(dml_color))
}

/// How many values a series has.
fn value_count(wb: &Workbook, si: usize, values: &str) -> usize {
    let values = values.trim();
    if values.starts_with('{') { array_items(values).len() } else { ref_values(wb, si, values).map_or(0, |values| values.len()) }
}

/// Series `s` in group `g`, drawn as kind `own`: a line or scatter series keeps its own markers
/// or lines within its group.
fn series_xml(s: &Series, idx: usize, g: G, ch: &Chart, own: ChartKind, wb: &Workbook, si: usize) -> String {
    let g = match (g, group_for(own)) {
        (G::Line { grouping, .. }, G::Line { markers, .. }) => G::Line { grouping, markers },
        (G::Scatter { .. }, mine @ G::Scatter { .. }) => mine,
        _ => g,
    };
    let mut x = format!("<c:ser><c:idx val=\"{idx}\"/><c:order val=\"{idx}\"/>");
    if let Some(n) = &s.name {
        if is_ref(n) || is_defined_name(wb, si, n) {
            x.push_str(&str_data("tx", n, wb, si));
        } else {
            let _ = write!(x, "<c:tx><c:v>{}</c:v></c:tx>", esc(&literal_text(n)));
        }
    }
    let color = s.color.as_ref().and_then(|c: &Color| srgb(c, &wb.theme));
    x.push_str(&series_look(g, s, color.as_deref(), ch, idx));
    // The points come after the markers in every kind of series.
    let count = if s.points.is_empty() { 0 } else { value_count(wb, si, &s.values) };
    for (at, color) in s.points.iter().filter(|(at, _)| (*at as usize) < count).take(MAX_POINTS) {
        let edge = if matches!(g, G::Pie | G::Doughnut) { look::edge(true) } else { String::new() };
        let look = match srgb(color, &wb.theme) {
            Some(c) => format!("<c:spPr><a:solidFill>{c}</a:solidFill>{edge}</c:spPr>"),
            None => "<c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr>".to_string(),
        };
        let _ = match g {
            // Where the series has no marks, the colour is the one of the line that leads to the point.
            _ if matches!(g, G::Line { markers: false, .. }) || (g == G::Scatter { lines: true } && s.unmarked) => {
                let fill = srgb(color, &wb.theme).map_or_else(|| "<a:noFill/>".to_string(), |c| format!("<a:solidFill>{c}</a:solidFill>"));
                let width = look::line_width(ch);
                write!(
                    x,
                    "<c:dPt><c:idx val=\"{at}\"/>{NO_MARK}<c:bubble3D val=\"0\"/><c:spPr><a:ln w=\"{width}\" cap=\"rnd\">{fill}<a:round/></a:ln></c:spPr></c:dPt>"
                )
            }
            // A mark has the shape and the size of those of its series.
            G::Line { .. } | G::Scatter { .. } | G::Radar => {
                let mark = match srgb(color, &wb.theme) {
                    Some(c) => look::mark(Some(&c)),
                    None => NO_MARK.to_string(),
                };
                write!(x, "<c:dPt><c:idx val=\"{at}\"/>{mark}<c:bubble3D val=\"0\"/></c:dPt>")
            }
            G::Bar { .. } | G::Bubble => {
                write!(x, "<c:dPt><c:idx val=\"{at}\"/><c:invertIfNegative val=\"0\"/><c:bubble3D val=\"0\"/>{look}</c:dPt>")
            }
            _ => write!(x, "<c:dPt><c:idx val=\"{at}\"/><c:bubble3D val=\"0\"/>{look}</c:dPt>"),
        };
    }
    // Trendlines sit between dLbls and the data in CT_LineSer, CT_BarSer, CT_AreaSer,
    // CT_ScatterSer and CT_BubbleSer; pie and radar series have none.
    if !matches!(g, G::Pie | G::Doughnut | G::Radar) {
        for t in &s.trendlines {
            x.push_str(&trendline_xml(t, color.as_deref(), idx, wb));
        }
    }
    match g {
        G::Scatter { .. } | G::Bubble => {
            if let Some(c) = &s.categories {
                x.push_str(&num_data("xVal", Some(c), None, wb, si));
            }
            x.push_str(&num_data("yVal", Some(&s.values), s.number_format.as_deref(), wb, si));
            if g == G::Bubble {
                x.push_str(&num_data("bubbleSize", s.bubble_sizes.as_deref().or(Some(&s.values)), None, wb, si));
                x.push_str("<c:bubble3D val=\"0\"/>");
            } else {
                let _ = write!(x, "<c:smooth val=\"{}\"/>", s.smooth as u8);
            }
        }
        _ => {
            if let Some(c) = &s.categories {
                x.push_str(&cat_data(c, &s.values, wb, si));
            }
            x.push_str(&num_data("val", Some(&s.values), s.number_format.as_deref(), wb, si));
            if matches!(g, G::Line { .. }) {
                let _ = write!(x, "<c:smooth val=\"{}\"/>", s.smooth as u8);
            }
        }
    }
    x.push_str("</c:ser>");
    x
}

const NO_MARK: &str = "<c:marker><c:symbol val=\"none\"/></c:marker>";

/// How series `idx` of group `g` looks: its fill or its line, in the colour it has of its own if it has one, and its marks.
fn series_look(g: G, s: &Series, color: Option<&str>, ch: &Chart, idx: usize) -> String {
    let own = color.map(|c| format!("<a:solidFill>{c}</a:solidFill>")).unwrap_or_default();
    let line = |width: u32| format!("<c:spPr><a:ln w=\"{width}\" cap=\"rnd\">{own}<a:round/></a:ln></c:spPr>");
    let hidden = "<c:spPr><a:ln w=\"19050\"><a:noFill/></a:ln></c:spPr>";
    match g {
        G::Line { markers, .. } => format!("{}{}", line(look::line_width(ch)), if markers { look::mark(color) } else { NO_MARK.to_string() }),
        G::Scatter { lines: true } => format!("{}{}", line(look::line_width(ch)), if s.unmarked { NO_MARK.to_string() } else { look::mark(color) }),
        G::Scatter { lines: false } => format!("{hidden}{}", look::mark(color)),
        G::Radar => format!("{}{NO_MARK}", line(28_575)),
        // The day's close has a short dash of its own where no body shows it.
        G::Stock if ch.series.len() == 3 && idx == 2 => format!("{hidden}{}", look::dash()),
        G::Stock => format!("{hidden}{NO_MARK}"),
        G::Pie | G::Doughnut => format!("<c:spPr>{own}{}</c:spPr>", look::edge(true)),
        G::Bubble => format!("<c:spPr>{}{}</c:spPr><c:invertIfNegative val=\"0\"/>", look::see_through(color, idx), look::edge(false)),
        G::Bar { .. } => {
            let fill = if own.is_empty() { own } else { format!("<c:spPr>{own}</c:spPr>") };
            format!("{fill}<c:invertIfNegative val=\"0\"/>")
        }
        G::Area { .. } if own.is_empty() => own,
        G::Area { .. } => format!("<c:spPr>{own}</c:spPr>"),
    }
}

/// `<c:trendline>` with children in schema order: name, spPr, trendlineType, order, period,
/// forward, backward, intercept, dispRSqr, dispEq, trendlineLbl. What `t` leaves to the chart is said as it is
/// drawn, in the colour of its series, the `idx`th of the chart: `own`, or the one the theme gives it.
fn trendline_xml(t: &Trendline, own: Option<&str>, idx: usize, wb: &Workbook) -> String {
    let mut x = String::from("<c:trendline>");
    if let Some(n) = &t.name {
        let _ = write!(x, "<c:name>{}</c:name>", esc(n));
    }
    let color = t.color.as_ref().and_then(|c| srgb(c, &wb.theme)).or_else(|| own.map(str::to_string));
    let color = color.unwrap_or_else(|| format!("<a:schemeClr val=\"accent{}\"/>", idx % 6 + 1));
    // ST_LineWidth: 0..=20116800 EMU.
    let width = (f64::from(t.width.filter(|w| w.is_finite()).unwrap_or(1.5)) * EMU_PER_PT).round().clamp(0.0, 20_116_800.0) as i64;
    let dash = t.dash.unwrap_or(LineDash::SysDot);
    let dash = DASHES.iter().find(|(k, _)| *k == dash).map_or("sysDot", |d| d.1);
    let _ = write!(x, "<c:spPr><a:ln w=\"{width}\" cap=\"rnd\"><a:solidFill>{color}</a:solidFill><a:prstDash val=\"{dash}\"/></a:ln></c:spPr>");
    let ty = match t.kind {
        TrendlineKind::Linear => "linear",
        TrendlineKind::Exponential => "exp",
        TrendlineKind::Logarithmic => "log",
        TrendlineKind::Polynomial(_) => "poly",
        TrendlineKind::Power => "power",
        TrendlineKind::MovingAverage(_) => "movingAvg",
    };
    let _ = write!(x, "<c:trendlineType val=\"{ty}\"/>");
    match t.kind {
        TrendlineKind::Polynomial(o) => {
            let _ = write!(x, "<c:order val=\"{}\"/>", o.clamp(2, 6));
        }
        TrendlineKind::MovingAverage(p) => {
            let _ = write!(x, "<c:period val=\"{}\"/>", p.clamp(2, 255));
        }
        _ => {}
    }
    for (tag, v) in [("forward", t.forward), ("backward", t.backward)] {
        if v.is_finite() && v > 0.0 {
            let _ = write!(x, "<c:{tag} val=\"{}\"/>", num(v));
        }
    }
    if let Some(i) = t.intercept.filter(|i| i.is_finite()) {
        let _ = write!(x, "<c:intercept val=\"{}\"/>", num(i));
    }
    let _ = write!(x, "<c:dispRSqr val=\"{}\"/><c:dispEq val=\"{}\"/>", t.display_r_squared as u8, t.display_equation as u8);
    if t.display_r_squared || t.display_equation {
        x.push_str("<c:trendlineLbl><c:numFmt formatCode=\"General\" sourceLinked=\"0\"/></c:trendlineLbl>");
    }
    x.push_str("</c:trendline>");
    x
}

/// The labels of a point. Off, they keep the letters of `size` only when the file gave them one (`sized`),
/// so that a save does not lose the size of labels that are hidden now and shown again later.
fn dlbls(show: bool, g: G, size: u32, sized: bool) -> String {
    format!(
        "<c:dLbls>{}<c:showLegendKey val=\"0\"/><c:showVal val=\"{}\"/><c:showCatName val=\"0\"/><c:showSerName val=\"0\"/><c:showPercent val=\"0\"/><c:showBubbleSize val=\"0\"/></c:dLbls>",
        if show || sized { look::labels(g, size) } else { String::new() },
        show as u8
    )
}

/// Group `g` of `series`, each drawn as its kind in `kinds` (by series index).
fn group_xml(g: G, series: &[(usize, &Series)], kinds: &[ChartKind], ch: &Chart, axes: (u32, u32), wb: &Workbook, si: usize) -> String {
    let sers: String =
        series.iter().map(|(i, s)| series_xml(s, *i, g, ch, kinds.get(*i).copied().unwrap_or(ChartKind::ColumnClustered), wb, si)).collect();
    let dl = dlbls(ch.data_labels, g, Letters::of(ch).data_labels, ChartText::clean(ch.text.data_labels).is_some());
    let ax = format!("<c:axId val=\"{}\"/><c:axId val=\"{}\"/>", axes.0, axes.1);
    let vary = u8::from(ch.vary.unwrap_or(matches!(g, G::Pie | G::Doughnut)));
    match g {
        G::Bar { bar, grouping } => {
            let kind = if grouping == "clustered" { ChartKind::ColumnClustered } else { ChartKind::ColumnStacked };
            // The pair of axes that the second one of the values belongs to has the higher numbers.
            let spacing = ch.bars[usize::from(axes.0 > 2)];
            let (gap, overlap) = (spacing.gap(kind), spacing.overlap(kind));
            let overlap = if overlap == 0 && grouping == "clustered" { String::new() } else { format!("<c:overlap val=\"{overlap}\"/>") };
            format!(
                "<c:barChart><c:barDir val=\"{}\"/><c:grouping val=\"{grouping}\"/><c:varyColors val=\"{vary}\"/>{sers}{dl}<c:gapWidth val=\"{gap}\"/>{overlap}{ax}</c:barChart>",
                if bar { "bar" } else { "col" }
            )
        }
        // Each series states its own markers; an empty group's say whether the chart has them.
        G::Line { grouping, markers } => format!(
            "<c:lineChart><c:grouping val=\"{grouping}\"/><c:varyColors val=\"{vary}\"/>{sers}{dl}<c:marker val=\"{}\"/>{ax}</c:lineChart>",
            u8::from(markers || !series.is_empty())
        ),
        G::Pie => {
            format!("<c:pieChart><c:varyColors val=\"{vary}\"/>{sers}{dl}<c:firstSliceAng val=\"{}\"/></c:pieChart>", ch.first_slice_angle % 360)
        }
        G::Doughnut => format!(
            "<c:doughnutChart><c:varyColors val=\"{vary}\"/>{sers}{dl}<c:firstSliceAng val=\"{}\"/><c:holeSize val=\"{}\"/></c:doughnutChart>",
            ch.first_slice_angle % 360,
            ch.hole_size.clamp(10, 90)
        ),
        G::Area { grouping } => format!("<c:areaChart><c:grouping val=\"{grouping}\"/><c:varyColors val=\"{vary}\"/>{sers}{dl}{ax}</c:areaChart>"),
        // Each series states its own lines; an empty group's style says whether the chart has them.
        G::Scatter { lines } => {
            let style = if lines || !series.is_empty() { "lineMarker" } else { "marker" };
            format!("<c:scatterChart><c:scatterStyle val=\"{style}\"/><c:varyColors val=\"{vary}\"/>{sers}{dl}{ax}</c:scatterChart>")
        }
        G::Bubble => {
            format!(
                "<c:bubbleChart><c:varyColors val=\"{vary}\"/>{sers}{dl}<c:bubbleScale val=\"100\"/><c:showNegBubbles val=\"0\"/>{ax}</c:bubbleChart>"
            )
        }
        G::Radar => format!("<c:radarChart><c:radarStyle val=\"marker\"/><c:varyColors val=\"{vary}\"/>{sers}{dl}{ax}</c:radarChart>"),
        G::Stock => format!(
            "<c:stockChart>{sers}{dl}<c:hiLowLines>{}</c:hiLowLines>{}{ax}</c:stockChart>",
            look::line_as_wide(look::STOCK, 15_875),
            if series.len() == 4 { look::up_down_bars() } else { String::new() }
        ),
    }
}

/// The title `t` in letters of `size`, read upwards when it stands beside an axis (`upright`).
fn title_xml(t: &str, size: u32, upright: bool) -> String {
    format!("<c:title>{}<c:overlay val=\"0\"/></c:title>", rich_xml(t, size, upright))
}

/// The text `t` of a title, or of the unit of an axis.
fn rich_xml(t: &str, size: u32, upright: bool) -> String {
    let turn = if upright { " rot=\"-5400000\" vert=\"horz\"" } else { "" };
    let mut s = format!("<c:tx><c:rich><a:bodyPr{turn}/><a:lstStyle/>");
    let (all, run) = (look::letters("defRPr", size, look::TEXT), look::letters("rPr", size, look::TEXT));
    for line in t.split('\n') {
        let _ = write!(s, "<a:p><a:pPr>{all}</a:pPr><a:r>{run}<a:t>{}</a:t></a:r></a:p>", esc(line));
    }
    s.push_str("</c:rich></c:tx>");
    s
}

/// The letter sizes of a chart in hundredths of a point: the ones its model says, else the sizes
/// this writer always used.
#[derive(Clone, Copy)]
pub(crate) struct Letters {
    pub(crate) chart: u32,
    pub(crate) title: u32,
    pub(crate) x: AxisLetters,
    pub(crate) y: AxisLetters,
    pub(crate) y2: AxisLetters,
    pub(crate) legend: u32,
    pub(crate) data_labels: u32,
    pub(crate) data_table: u32,
}

/// The sizes of the title and of the labels of an axis.
#[derive(Clone, Copy)]
pub(crate) struct AxisLetters {
    pub(crate) title: u32,
    pub(crate) labels: u32,
}

impl Letters {
    /// The size of letters that say none, in hundredths of a point: the labels of the points of the kinds of 2016.
    pub(crate) const DEFAULT_LABELS: u32 = look::LETTERS;

    /// The sizes of `ch`'s letters in hundredths of a point; those of the kinds of 2016 are the same.
    pub(crate) fn of(ch: &Chart) -> Self {
        let t = &ch.text;
        let axis = |axis: AxisText| {
            let own = t.axis_pt(axis);
            AxisLetters { title: look::hundredths(own.title, look::AXIS_TITLE), labels: look::hundredths(own.labels, look::LETTERS) }
        };
        Letters {
            chart: look::hundredths(t.chart_pt(), look::LETTERS),
            title: look::hundredths(t.title_pt(), look::TITLE),
            x: axis(t.x),
            y: axis(t.y),
            y2: axis(t.y2),
            legend: look::hundredths(t.legend_pt(), look::LETTERS),
            data_labels: look::hundredths(t.data_labels_pt(), look::LETTERS),
            data_table: look::hundredths(t.data_table_pt(), look::LETTERS),
        }
    }
}

/// A PivotChart link without the workbook in brackets: `[Book.xlsx]Sheet2!PT` → `Sheet2!PT`.
fn strip_book(link: &str) -> &str {
    link.strip_prefix('[').and_then(|r| r.split_once(']')).map_or(link, |(_, rest)| rest)
}

/// Chart part XML for a model chart on sheet `si`.
pub fn write_chart(wb: &Workbook, si: usize, ch: &Chart, book_name: &str) -> String {
    let mut s = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><c:roundedCorners val=\"0\"/>",
    );
    if (1..=48).contains(&ch.style) {
        let _ = write!(s, "<c:style val=\"{}\"/>", ch.style);
    }
    // A PivotChart names its PivotTable behind the workbook in brackets (`[Book.xlsx]Sheet2!PivotTable1`);
    // without the brackets Excel shows an ordinary chart.
    if let Some(link) = ch.pivot.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
        let link = strip_book(link);
        let _ = write!(s, "<c:pivotSource><c:name>[{}]{}</c:name><c:fmtId val=\"0\"/></c:pivotSource>", esc(book_name), esc(link));
    }
    s.push_str("<c:chart>");
    let letters = Letters::of(ch);
    // `None` is the automatic title; an empty title is one that was turned off.
    match &ch.title {
        Some(t) if !t.is_empty() => {
            s.push_str(&title_xml(t, letters.title, false));
            s.push_str("<c:autoTitleDeleted val=\"0\"/>");
        }
        Some(_) => s.push_str("<c:autoTitleDeleted val=\"1\"/>"),
        None => {
            // The name of a lone series.
            if ch.series.len() == 1 {
                let _ = write!(s, "<c:title><c:overlay val=\"0\"/>{}</c:title>", look::automatic_title(letters.title));
            }
            s.push_str("<c:autoTitleDeleted val=\"0\"/>");
        }
    }
    s.push_str("<c:plotArea><c:layout/>");
    let all: Vec<(usize, &Series)> = ch.series.iter().enumerate().collect();
    // A stock chart is one group of its 3 or 4 series (high-low-close, open-high-low-close);
    // other charts get one group per kind their series are drawn as, on each axis, in the order
    // they first appear (a line's markers and a scatter's lines are the series' own).
    let stock = ch.kind == ChartKind::Stock;
    let kinds = ch.series_kinds();
    let group_of = |i: usize| match group_for(kinds.get(i).copied().unwrap_or(ChartKind::ColumnClustered)) {
        G::Line { grouping, .. } => G::Line { grouping, markers: false },
        G::Scatter { .. } => G::Scatter { lines: true },
        g => g,
    };
    // A chart without axes (a pie or doughnut chart) has no secondary axes either: its series
    // are all one group. (A combination chart's pies are drawn as columns, on axes.)
    let has_axes = (0..all.len()).any(|i| axes_of(group_of(i)) != Axes::None);
    let groups = |secondary: bool| {
        let mut out: Vec<(G, Vec<(usize, &Series)>)> = Vec::new();
        for &(i, x) in all.iter().filter(|(_, x)| stock || (x.secondary && has_axes) == secondary) {
            let g = group_of(i);
            match out.iter_mut().find(|(k, _)| *k == g) {
                Some((_, members)) => members.push((i, x)),
                None => out.push((g, vec![(i, x)])),
            }
        }
        // The groups on one pair of axes share its kind of axes; one that can't (a pie beside
        // columns, a scatter beside lines) is drawn in the nearest group that can.
        // A combination chart is drawn on category axes (its series' kinds say how).
        let family = if ch.kind == ChartKind::Combo {
            Axes::Category
        } else {
            out.iter().map(|(g, _)| axes_of(*g)).find(|a| *a != Axes::None).unwrap_or(Axes::None)
        };
        // A stock group holds 3 or 4 series (high-low-close, open-high-low-close); others are
        // lines, which join a line group already there rather than setting its grouping.
        let (out, stock_lines): (Vec<_>, Vec<_>) = out.into_iter().partition(|(g, m)| *g != G::Stock || (3..=4).contains(&m.len()));
        let stock_lines = stock_lines.into_iter().map(|(_, m)| (G::Line { grouping: "standard", markers: false }, m));
        // One group per type on a pair of axes (as Excel keeps them; `Chart::series_kind` gives
        // the series of one type one grouping). Groups that fit the axes come first, so a group
        // moved onto them joins one of its type there rather than setting its grouping.
        let (fits, moved): (Vec<_>, Vec<_>) = out.into_iter().partition(|(g, _)| fit_axes(*g, family) == *g);
        let mut fitted: Vec<(G, Vec<(usize, &Series)>)> = Vec::new();
        let moved = moved.into_iter().chain(stock_lines).map(|(g, m)| (fit_axes(g, family), m));
        for (g, members) in fits.into_iter().chain(moved) {
            match fitted.iter_mut().find(|(k, _)| std::mem::discriminant(k) == std::mem::discriminant(&g)) {
                Some((_, m)) => m.extend(members),
                None => fitted.push((g, members)),
            }
        }
        // Each group's series in their own order.
        for (_, members) in &mut fitted {
            members.sort_by_key(|(i, _)| *i);
        }
        fitted
    };
    let (mut primary, mut sec) = if stock { (groups(false), Vec::new()) } else { (groups(false), groups(true)) };
    // With every series on the secondary axis, that axis is the only one.
    if primary.is_empty() {
        std::mem::swap(&mut primary, &mut sec);
    }
    // A chart without series still has a group of its kind, or it would not be read back (a
    // stock group must hold series, so an empty stock chart has a line group).
    if primary.is_empty() {
        let g = match group_for(ch.kind) {
            G::Stock => G::Line { grouping: "standard", markers: false },
            g => g,
        };
        primary.push((g, Vec::new()));
    }
    for (g, members) in &primary {
        s.push_str(&group_xml(*g, members, &kinds, ch, (1, 2), wb, si));
    }
    for (g, members) in &sec {
        s.push_str(&group_xml(*g, members, &kinds, ch, (3, 4), wb, si));
    }
    let family = |gs: &[(G, Vec<(usize, &Series)>)]| gs.iter().map(|(g, _)| axes_of(*g)).find(|a| *a != Axes::None).unwrap_or(Axes::None);
    let primary_axes = family(&primary);
    // The primary axes, placed by their kind.
    let ChartAxes { x, y, y2 } = &ch.axes;
    let (cat, cat_pos, val_pos) = match primary_axes {
        Axes::None => (true, "", ""),
        Axes::Values => (false, "b", "l"),
        Axes::Horizontal => (true, "l", "b"),
        Axes::Category => (true, "b", "l"),
    };
    if primary_axes != Axes::None {
        s.push_str(&axis_xml(&Ax {
            letters: letters.x,
            cat,
            id: 1,
            cross: 2,
            pos: side(cat_pos, x, y),
            axis: x,
            grid: x.grid,
            title: ch.x_title.as_deref(),
            line: Some(look::AXIS),
            on_marks: false,
            format: "General",
        }));
        s.push_str(&axis_xml(&Ax {
            letters: letters.y,
            cat: false,
            id: 2,
            cross: 1,
            pos: side(val_pos, y, x),
            axis: y,
            grid: ch.gridlines,
            title: ch.y_title.as_deref(),
            // That of a scatter chart is where x is nothing; those of a radar chart are its spokes.
            line: match ch.kind {
                ChartKind::Radar => Some(look::GRID),
                _ => (primary_axes == Axes::Values).then_some(look::AXIS),
            },
            on_marks: x.on_marks,
            format: linked_format(&primary),
        }));
    }
    // The secondary axes: their categories (or x values) hidden, in the order of the others, and their values on the far side.
    let (cat, cat_pos, val_pos) = match family(&sec) {
        Axes::None => (true, "", ""),
        Axes::Values => (false, "b", "l"),
        Axes::Horizontal => (true, "l", "b"),
        Axes::Category => (true, "b", "l"),
    };
    if !cat_pos.is_empty() {
        let hidden = ChartAxis { hidden: true, line: Some(false), reversed: x.reversed, ..ChartAxis::default() };
        s.push_str(&axis_xml(&Ax {
            letters: letters.x,
            cat,
            id: 3,
            cross: 4,
            pos: side(cat_pos, &hidden, y2),
            axis: &hidden,
            grid: false,
            title: None,
            line: None,
            on_marks: false,
            format: "General",
        }));
        s.push_str(&axis_xml(&Ax {
            letters: letters.y2,
            cat: false,
            id: 4,
            cross: 3,
            pos: side(val_pos, y2, &hidden),
            axis: y2,
            grid: y2.grid,
            title: ch.y2_title.as_deref(),
            line: None,
            on_marks: x.on_marks,
            format: linked_format(&sec),
        }));
    }
    if let Some(t) = &ch.data_table {
        let _ = write!(
            s,
            "<c:dTable><c:showHorzBorder val=\"{}\"/><c:showVertBorder val=\"{}\"/><c:showOutline val=\"{}\"/><c:showKeys val=\"{}\"/>{}{}</c:dTable>",
            u8::from(t.horizontal_border),
            u8::from(t.vertical_border),
            u8::from(t.outline),
            u8::from(t.show_keys),
            look::line(look::AXIS),
            look::text(letters.data_table)
        );
    }
    s.push_str(look::PLAIN);
    s.push_str("</c:plotArea>");
    let pos = match ch.legend {
        LegendPos::None => None,
        LegendPos::Bottom => Some("b"),
        LegendPos::Top => Some("t"),
        LegendPos::Left => Some("l"),
        LegendPos::Right => Some("r"),
    };
    if let Some(p) = pos {
        let _ = write!(s, "<c:legend><c:legendPos val=\"{p}\"/><c:overlay val=\"0\"/>{}{}</c:legend>", look::PLAIN, look::text(letters.legend));
    }
    let blanks = match ch.plotted.blanks {
        SparklineEmpty::Gap => "gap",
        SparklineEmpty::Zero => "zero",
        SparklineEmpty::Span => "span",
    };
    let _ = write!(
        s,
        "<c:plotVisOnly val=\"{}\"/><c:dispBlanksAs val=\"{blanks}\"/></c:chart>{}</c:chartSpace>",
        u8::from(!ch.plotted.hidden),
        look::chart_space(letters.chart)
    );
    s
}
