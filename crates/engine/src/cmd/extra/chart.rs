use super::{
    CellRef, Chart, Color, EngineError, Json, LegendPos, RangeRef, Result, Session, Trendline, TrendlineKind, bad, bool_param, cell_param_on, edit,
    f64_param, json, split_sheet, str_param, u32_param,
};
use crate::cmd::insert::chart_kind;
use gridcraft_model::ChartKind;

fn find_chart(s: &Session, p: &Json) -> Result<(usize, usize)> {
    let d = s.doc()?;
    let si = d.wb.active_sheet();
    let sh = d.wb.sheet(si).ok_or(EngineError::NoDocument)?;
    let idx = match u32_param(p, "chart") {
        Some(id) => sh.charts.iter().position(|c| c.id == id),
        None => sh.charts.len().checked_sub(1),
    };
    idx.map(|i| (si, i)).ok_or_else(|| bad("chart", "no chart on this sheet"))
}

pub(super) fn with_chart(s: &mut Session, p: &Json, f: impl FnOnce(&mut Chart) -> Result<()>) -> Result<Json> {
    let (si, ci) = find_chart(s, p)?;
    crate::cmd::refuse_locked_objects(s, si)?;
    edit(s, |cx| {
        let c = cx.sheet_mut(si)?.charts.get_mut(ci).ok_or_else(|| bad("chart", "no such chart"))?;
        f(c)?;
        Ok(json!({"chart": c.id}))
    })
}

pub(super) fn add_element(s: &mut Session, p: &Json) -> Result<Json> {
    let el = str_param(p, "element").unwrap_or("title").to_string();
    let on = bool_param(p, "on").unwrap_or(true);
    let pos = str_param(p, "position").map(str::to_string);
    let replace = bool_param(p, "replace").unwrap_or(false);
    with_chart(s, p, |c| {
        match el.as_str() {
            "title" => c.title = if on { c.title.clone().filter(|t| !t.is_empty()).or(Some("Chart Title".into())) } else { Some(String::new()) },
            "legend" => {
                c.legend = if !on {
                    LegendPos::None
                } else {
                    match pos.as_deref() {
                        Some("top") => LegendPos::Top,
                        Some("left") => LegendPos::Left,
                        Some("right") => LegendPos::Right,
                        _ => LegendPos::Bottom,
                    }
                }
            }
            "dataLabels" => c.data_labels = on,
            "dataTable" => crate::cmd::insert::update_data_table(c, p, Some(on))?,
            "gridlines" => c.gridlines = on,
            "axisTitles" => name_axes(c, on),
            "smooth" => {
                for s in &mut c.series {
                    s.smooth = on;
                }
            }
            "trendline" => {
                let only = u32_param(p, "series").map(|i| i as usize);
                if only.is_some_and(|i| i >= c.series.len()) {
                    return Err(bad("chart.addElement", "no such series"));
                }
                let targets: Vec<usize> = (0..c.series.len()).filter(|i| only.is_none_or(|o| o == *i)).collect();
                if !on {
                    for i in targets {
                        if let Some(se) = c.series.get_mut(i) {
                            se.trendlines.clear();
                        }
                    }
                    return Ok(());
                }
                let t = trendline_param(p)?;
                // Every series' kind in one pass: a combo series' kind looks back for its group's
                // first series, so asking per series is quadratic in a chart with many.
                let kinds = c.series_kinds();
                let eligible: Vec<usize> =
                    targets.into_iter().filter(|i| kinds.get(*i).is_some_and(|k| gridcraft_chart::supports_trendline(*k))).collect();
                if eligible.is_empty() {
                    return Err(bad("chart.addElement", "trendlines need a 2-D column, bar, line, area, scatter or bubble series"));
                }
                for i in eligible {
                    let Some(se) = c.series.get_mut(i) else { continue };
                    let there = if replace { std::mem::take(&mut se.trendlines).into_iter().next() } else { None };
                    se.trendlines.push(there.map_or_else(|| t.clone(), |old| like(&t, old)));
                }
            }
            other => return Err(bad("chart.addElement", format!("unknown element `{other}`"))),
        }
        Ok(())
    })
}

/// Gives each axis a name where it has none, the second one of the values when there are series on it; or takes their names away.
fn name_axes(c: &mut Chart, on: bool) {
    let second = c.series.iter().any(|series| series.secondary);
    for (name, on) in [(&mut c.x_title, on), (&mut c.y_title, on), (&mut c.y2_title, on && second)] {
        *name = on.then(|| name.take().unwrap_or_else(|| "Axis Title".into()));
    }
}

/// The trendline `new` in the place of `old`: it keeps its name, its line and, while it is of the same kind, its intercept.
fn like(new: &Trendline, old: Trendline) -> Trendline {
    let same = std::mem::discriminant(&new.kind) == std::mem::discriminant(&old.kind);
    Trendline { name: old.name, color: old.color, width: old.width, dash: old.dash, intercept: old.intercept.filter(|_| same), ..new.clone() }
}

/// The trendline described by `chart.addElement`'s trendline parameters (Excel's Add Chart
/// Element ▸ Trendline choices, plus the Format Trendline options).
fn trendline_param(p: &Json) -> Result<Trendline> {
    let num = |k: &str| Trendline::clamp_forecast(f64_param(p, k).unwrap_or(0.0));
    let mut t = Trendline {
        forward: num("forward"),
        backward: num("backward"),
        display_equation: bool_param(p, "displayEquation").unwrap_or(false),
        display_r_squared: bool_param(p, "displayRSquared").unwrap_or(false),
        ..Trendline::default()
    };
    t.kind = match str_param(p, "type").unwrap_or("linear") {
        "linear" => TrendlineKind::Linear,
        // Excel's Linear Forecast: a linear trendline projected two periods ahead.
        "linearForecast" => {
            if t.forward == 0.0 {
                t.forward = 2.0;
            }
            TrendlineKind::Linear
        }
        "exponential" => TrendlineKind::Exponential,
        "logarithmic" => TrendlineKind::Logarithmic,
        "power" => TrendlineKind::Power,
        "polynomial" => TrendlineKind::Polynomial(u32_param(p, "order").unwrap_or(2).clamp(2, 6) as u8),
        "movingAverage" => TrendlineKind::MovingAverage(u32_param(p, "period").unwrap_or(2).clamp(2, 255)),
        other => return Err(bad("chart.addElement", format!("unknown trendline type `{other}`"))),
    };
    Ok(t)
}

pub(super) fn quick_layout(s: &mut Session, p: &Json) -> Result<Json> {
    let n = u32_param(p, "layout").unwrap_or(1);
    with_chart(s, p, |c| {
        let (legend, labels, grid, axes) = match n {
            2 => (LegendPos::Top, true, false, false),
            3 => (LegendPos::Bottom, false, true, false),
            4 => (LegendPos::Bottom, true, false, false),
            5 => (LegendPos::None, false, true, true),
            6 => (LegendPos::Right, false, true, true),
            _ => (LegendPos::Right, false, true, false),
        };
        c.legend = legend;
        c.data_labels = labels;
        c.gridlines = grid;
        name_axes(c, axes);
        Ok(())
    })
}

/// How many slices of a pie a palette gives a colour.
const MAX_SLICES: usize = 64;

pub(super) fn change_colors(s: &mut Session, p: &Json) -> Result<Json> {
    let explicit: Option<Vec<Color>> =
        p.get("colors").and_then(Json::as_array).map(|a| a.iter().filter_map(|c| c.as_str().and_then(Color::from_hex)).collect());
    let palette = str_param(p, "palette").unwrap_or("colorful").to_string();
    let color = |i: usize| match &explicit {
        Some(cols) if !cols.is_empty() => cols.get(i % cols.len()).copied(),
        _ => match palette.as_str() {
            "monochrome" => Some(Color::Theme(4, (-400 + (i as i16 * 200)).clamp(-800, 800))),
            p if p.starts_with("accent") => {
                let k: u8 = p.trim_start_matches("accent").parse().unwrap_or(1);
                Some(Color::Theme(3 + k.clamp(1, 6), (-500 + i as i16 * 250).clamp(-800, 800)))
            }
            _ => None,
        },
    };
    with_chart(s, p, |c| {
        // The colours of a pie are those of its slices.
        let round = matches!(c.kind, ChartKind::Pie | ChartKind::Doughnut);
        for (i, se) in c.series.iter_mut().enumerate() {
            se.color = color(if round { 0 } else { i });
            se.points = if round { (0..MAX_SLICES).filter_map(|at| Some((at as u32, color(at)?))).collect() } else { Vec::new() };
        }
        Ok(())
    })
}

pub(super) fn select_data(s: &mut Session, p: &Json) -> Result<Json> {
    let d = s.doc()?;
    // A new data range rebuilds the series, as in Excel's Select Data › Chart data range.
    let rebuilt = match str_param(p, "range") {
        Some(range) => {
            let range = range.trim_start_matches('=');
            let (sheet_name, body) = split_sheet(range);
            let src_si = match sheet_name {
                Some(n) => d.wb.sheet_index(&n).ok_or_else(|| bad("chart.selectData", "no such sheet"))?,
                None => d.wb.active_sheet(),
            };
            let r = RangeRef::parse(body).ok_or_else(|| bad("chart.selectData", "not a range"))?;
            if r.count() > 1_000_000 {
                return Err(bad("chart.selectData", "range too large for a chart"));
            }
            let src = d.wb.sheet(src_si).ok_or(EngineError::NoDocument)?;
            let by_rows = bool_param(p, "byRows").unwrap_or(r.width() > r.height() + 1);
            let series = crate::cmd::insert::series_from_range(src, r, by_rows);
            Some((series, format!("{}!{}", gridcraft_formula::quote_sheet(&src.name), r.a1()), by_rows))
        }
        None => None,
    };
    // Horizontal (Category) Axis Labels › Edit: one labels range for every series ("" clears).
    let categories = match str_param(p, "categories") {
        None => None,
        Some(t) if t.trim().trim_start_matches('=').is_empty() => Some(None),
        Some(t) => {
            let t = t.trim().trim_start_matches('=');
            let (sheet_name, body) = split_sheet(t);
            let si = match sheet_name {
                Some(n) => d.wb.sheet_index(&n).ok_or_else(|| bad("chart.selectData", "no such sheet"))?,
                None => d.wb.active_sheet(),
            };
            let r = RangeRef::parse(body).ok_or_else(|| bad("chart.selectData", "`categories` is not a range"))?;
            let name = d.wb.sheet(si).map(|sh| sh.name.clone()).ok_or(EngineError::NoDocument)?;
            let abs = |c: CellRef| format!("${}${}", gridcraft_core::col_to_letters(c.col), c.row + 1);
            Some(Some(format!("{}!{}:{}", gridcraft_formula::quote_sheet(&name), abs(r.start), abs(r.end))))
        }
    };
    let mut remove: Vec<usize> = p
        .get("removeSeries")
        .and_then(Json::as_array)
        .map(|a| a.iter().filter_map(Json::as_u64).filter_map(|i| usize::try_from(i).ok()).collect())
        .unwrap_or_default();
    remove.sort_unstable();
    remove.dedup();
    if rebuilt.is_none() && categories.is_none() && remove.is_empty() {
        return Err(bad("chart.selectData", "missing `range`, `categories` or `removeSeries`"));
    }
    with_chart(s, p, move |c| {
        if let Some((series, source, by_rows)) = rebuilt {
            c.series = series;
            crate::cmd::insert::scatter_x_from_first(c.kind, &mut c.series);
            c.source = Some(source);
            c.by_rows = by_rows;
        }
        for i in remove.iter().rev() {
            if *i < c.series.len() && c.series.len() > 1 {
                c.series.remove(*i);
            }
        }
        if let Some(cats) = categories {
            for se in &mut c.series {
                se.categories = cats.clone();
            }
        }
        Ok(())
    })
}

/// Changes one scatter series without rebuilding the chart's data block.
pub(super) fn set_scatter_series_x(s: &mut Session, p: &Json) -> Result<Json> {
    use crate::chart_data::{MAX_CELLS, block};
    use gridcraft_model::ChartKind::{Scatter, ScatterLines};

    const CMD: &str = "chart.setScatterSeriesX";
    if let Some(chart_id) = p.get("chart")
        && chart_id.as_u64().and_then(|id| u32::try_from(id).ok()).is_none()
    {
        return Err(bad(CMD, "invalid chart id"));
    }
    let index = p.get("series").and_then(Json::as_u64).and_then(|i| usize::try_from(i).ok()).ok_or_else(|| bad(CMD, "invalid series index"))?;
    let text = str_param(p, "xRange").ok_or_else(|| bad(CMD, "missing xRange"))?;
    let (sheet, chart_index) = find_chart(s, p)?;
    let doc = s.doc()?;
    let chart = doc.wb.sheet(sheet).and_then(|sh| sh.charts.get(chart_index)).ok_or_else(|| bad(CMD, "no such chart"))?;
    let series = chart.series.get(index).ok_or_else(|| bad(CMD, "no such series"))?;
    if chart.pivot.is_some() || !matches!(chart.kind, Scatter | ScatterLines) || !matches!(chart.series_kind(index), Scatter | ScatterLines) {
        return Err(bad(CMD, "the series must belong to a scatter chart linked to worksheet cells"));
    }

    let is_line = |r: RangeRef| r.width() == 1 || r.height() == 1;
    let (_, y) =
        block(&doc.wb, sheet, &series.values).filter(|(_, r)| is_line(*r)).ok_or_else(|| bad(CMD, "the Y values must be a local row or column"))?;
    let (x_sheet, x) = block(&doc.wb, sheet, text).filter(|(_, r)| is_line(*r)).ok_or_else(|| bad(CMD, "xRange must be a local row or column"))?;
    if x.count() > MAX_CELLS || x.count() != y.count() {
        return Err(bad(CMD, "xRange must have one cell per Y value and at most 1,000,000 cells"));
    }
    if series.categories.as_deref().and_then(|old| block(&doc.wb, sheet, old)) == Some((x_sheet, x)) {
        return Ok(json!({"chart": chart.id}));
    }

    let name = &doc.wb.sheet(x_sheet).ok_or(EngineError::NoDocument)?.name;
    let absolute = |c: CellRef| format!("${}${}", gridcraft_core::col_to_letters(c.col), c.row + 1);
    let reference = format!("{}!{}:{}", gridcraft_formula::quote_sheet(name), absolute(x.start), absolute(x.end));
    with_chart(s, p, move |c| {
        c.series.get_mut(index).ok_or_else(|| bad(CMD, "no such series"))?.categories = Some(reference);
        // The original rectangular source no longer describes all the chart inputs.
        c.source = None;
        Ok(())
    })
}

/// Points the chart's series at another block of cells on their sheet, keeping each series'
/// formatting, as dragging a corner of the selected chart's values outline does (#4389).
pub(super) fn set_values_range(s: &mut Session, p: &Json) -> Result<Json> {
    use crate::chart_data::{ValuesError, chart_data, with_values};
    let text = str_param(p, "range").ok_or_else(|| bad("chart.setValuesRange", "missing `range`"))?;
    let (si, ci) = find_chart(s, p)?;
    let d = s.doc()?;
    let chart = d.wb.sheet(si).and_then(|sh| sh.charts.get(ci)).ok_or_else(|| bad("chart", "no such chart"))?;
    let Some(data) = chart_data(&d.wb, si, chart) else {
        return Err(bad("chart.setValuesRange", "the chart's series are not one block of cells"));
    };
    let (sheet_name, body) = split_sheet(text.trim().trim_start_matches('='));
    if let Some(n) = sheet_name
        && d.wb.sheet_index(&n) != Some(data.sheet)
    {
        return Err(bad("chart.setValuesRange", "the range must be on the sheet the chart's data is on"));
    }
    let to = RangeRef::parse(body).ok_or_else(|| bad("chart.setValuesRange", "not a range"))?;
    let new = with_values(&d.wb, si, chart, to).map_err(|e| match e {
        ValuesError::NotABlock => bad("chart.setValuesRange", "the chart's series are not one block of cells"),
        ValuesError::TooLarge => bad("chart.setValuesRange", "range too large for a chart"),
    })?;
    let values = format!("{}!{}", gridcraft_formula::quote_sheet(d.wb.sheet(data.sheet).map_or("", |sh| sh.name.as_str())), to.a1());
    with_chart(s, p, move |c| {
        c.series = new.series;
        c.source = new.source;
        c.by_rows = new.by_rows;
        Ok(())
    })
    .map(|r| json!({"chart": r["chart"], "values": values}))
}

pub(super) fn move_chart(s: &mut Session, p: &Json) -> Result<Json> {
    let (si, ci) = find_chart(s, p)?;
    let target = match p.get("sheet").and_then(Json::as_str) {
        Some(n) => Some(s.doc()?.wb.sheet_index(n).ok_or_else(|| bad("chart.move", "no such sheet"))?),
        None => None,
    };
    let at = cell_param_on(s, p, "at", target.unwrap_or(si))?;
    for sheet in [si, target.unwrap_or(si)] {
        crate::cmd::refuse_locked_objects(s, sheet)?;
    }
    edit(s, |cx| {
        let mut chart = cx.sheet_mut(si)?.charts.remove(ci);
        if let Some(a) = at {
            chart.anchor.cell = a;
        }
        let dest = target.unwrap_or(si);
        cx.sheet_mut(dest)?.charts.push(chart);
        Ok(Json::Null)
    })
}

/// Whether a series can be on a second axis of the values: one that stands upright over the categories.
fn second_axis_allowed(chart: &Chart, index: usize) -> bool {
    index < chart.series.len() && (chart.kind == ChartKind::Combo || chart.kind.combines()) && chart.series_kind(index).combines()
}

pub(super) fn format_series(s: &mut Session, p: &Json) -> Result<Json> {
    let refused = |why: &str| bad("chart.formatSelection", why);
    let idx = u32_param(p, "series").unwrap_or(0) as usize;
    let color = match p.get("color") {
        None => None,
        Some(Json::Null) => Some(None),
        Some(color) => match crate::cmd::format::color_param(Some(color)) {
            Some(color) => Some(Some(color).filter(|color| *color != Color::Auto)),
            None => return Err(refused("`color` must be a hex colour, {theme, tint} or null")),
        },
    };
    let (secondary, smooth) = (bool_param(p, "secondary"), bool_param(p, "smooth"));
    let mixed = "only columns, lines and areas can be in one chart";
    let kind = match str_param(p, "type") {
        None => None,
        Some(name @ ("column" | "line" | "area")) => Some(chart_kind(name, str_param(p, "subtype").unwrap_or(""))),
        Some(_) => return Err(refused(mixed)),
    };
    with_chart(s, p, |c| {
        if idx >= c.series.len() {
            return Err(refused("no such series"));
        }
        if secondary == Some(true) {
            if !second_axis_allowed(c, idx) {
                return Err(refused("this series cannot have a second axis"));
            }
            if !c.series.iter().enumerate().any(|(i, series)| i != idx && !series.secondary) {
                return Err(refused("one series stays on the first axis"));
            }
        }
        if let Some(se) = c.series.get_mut(idx) {
            // Without a word on anything the series takes its automatic colour.
            if color.is_some() || (secondary, smooth, kind) == (None, None, None) {
                se.color = color.flatten();
                se.points.clear();
            }
            se.secondary = secondary.unwrap_or(se.secondary);
            se.smooth = smooth.unwrap_or(se.smooth);
        }
        if kind.is_some_and(|kind| !c.draw_series_as(idx, kind)) {
            return Err(refused(mixed));
        }
        Ok(())
    })
}
