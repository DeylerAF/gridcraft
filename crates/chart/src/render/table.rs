//! The chart data table uses the same primitives as the plot, including in print/PDF output.

use super::axes::Cats;
use super::frame::{Bx, CatAxis, Labels, level_groups};
use super::legend::{Swatch, cat_label, draw_swatch};
use super::{AXIS, Chart, ChartData, ChartKind, Ctx, Fmt, HAIRLINE, HAlign, TEXT, VAlign};

pub(super) struct Layout {
    top: f32,
    row_height: f32,
    headers: usize,
    stub: f32,
    columns: usize,
}

pub(super) fn category_axis<'a>(layout: &Option<Layout>, labels: Labels<'a>, outer: &'a [&'a [String]], on_marks: bool) -> CatAxis<'a> {
    match layout {
        Some(t) => CatAxis::Table(labels, t.stub),
        None => CatAxis::Labels { labels, outer, on_marks },
    }
}

/// Reserve at most half the available height. A table that cannot fit is explicitly labelled
/// instead of dropping rows or allocating a series × point-sized matrix.
pub(super) fn reserve(ctx: &mut Ctx, chart: &Chart, data: &ChartData, mut area: Bx, columns: usize) -> (Bx, Option<Layout>) {
    if chart.data_table.is_none() || !chart.supports_data_table() {
        return (area, None);
    }
    let headers = data.category_levels.len() + 1;
    let rows = headers + data.series.len();
    let row_height = ctx.sz.data_table * 1.4 + 4.0;
    let height = row_height * rows as f32;
    let key_width = if chart.data_table.as_ref().is_some_and(|t| t.show_keys) { 22.0 } else { 0.0 };
    let names = data.series.iter().take(32).map(|s| ctx.tw(&s.name, ctx.sz.data_table)).fold(0.0f32, f32::max);
    let stub = (names + key_width + 10.0).clamp(24.0, (area.w * 0.3).max(24.0));
    if columns == 0 || columns > 128 || data.series.len() > 32 || height > area.h * 0.5 || (area.w * 0.6) / (columns as f32) < 18.0 {
        let message = ctx.fit("Data table needs more space", ctx.sz.data_table, area.w);
        ctx.text(area.cx(), area.bottom(), &message, ctx.sz.data_table, TEXT, (HAlign::Center, VAlign::Bottom));
        area.h -= row_height;
        return (area, None);
    }
    area.h -= height;
    (area, Some(Layout { top: area.bottom(), row_height, headers, stub, columns }))
}

pub(super) fn draw(ctx: &mut Ctx, chart: &Chart, data: &ChartData, (plot, cats): (Bx, &Cats), layout: Option<&Layout>) {
    let Some(layout) = layout else { return };
    let Some(settings) = &chart.data_table else { return };
    let x0 = plot.x - layout.stub;
    let top = layout.top;
    let rows = layout.headers + data.series.len();
    let bottom = top + layout.row_height * rows as f32;
    let cw = plot.w / layout.columns as f32;
    // Outermost category level first, then the individual categories.
    for (i, level) in data.category_levels.iter().rev().enumerate() {
        for (first, end) in level_groups(level, layout.columns) {
            let text = level.get(first).map(String::as_str).unwrap_or("");
            let text = ctx.fit(text, ctx.sz.data_table, (end - first) as f32 * cw - 4.0);
            let x = (cats.edge(first) + cats.edge(end)) / 2.0;
            ctx.text(x, top + (i as f32 + 0.5) * layout.row_height, &text, ctx.sz.data_table, TEXT, (HAlign::Center, VAlign::Middle));
        }
    }
    let header_y = top + (layout.headers as f32 - 0.5) * layout.row_height;
    let n = data.categories.len().max(data.series.iter().map(|s| s.values.len()).max().unwrap_or(0));
    for j in 0..layout.columns {
        let text = if j < n { cat_label(data, j) } else { "".into() };
        let text = ctx.fit(&text, ctx.sz.data_table, cw - 4.0);
        ctx.text(cats.center(j), header_y, &text, ctx.sz.data_table, TEXT, (HAlign::Center, VAlign::Middle));
    }
    for (i, series) in data.series.iter().enumerate() {
        let y = top + (layout.headers as f32 + i as f32 + 0.5) * layout.row_height;
        let name_x = if settings.show_keys { x0 + 25.0 } else { x0 + 4.0 };
        if settings.show_keys {
            let swatch = match series.kind {
                ChartKind::Line | ChartKind::LineStacked | ChartKind::LineStacked100 => Swatch::Line,
                ChartKind::LineMarkers | ChartKind::LineStacked100Markers => Swatch::LineMarker,
                _ => Swatch::Box,
            };
            draw_swatch(ctx, swatch, x0 + 4.0, y, 7.0, series.color);
        }
        let name = ctx.fit(&series.name, ctx.sz.data_table, plot.x - name_x - 4.0);
        ctx.text(name_x, y, &name, ctx.sz.data_table, TEXT, (HAlign::Left, VAlign::Middle));
        let fmt = Fmt::new(&series.number_format, ctx.region);
        for j in 0..layout.columns {
            let value = series.values.get(j).copied().flatten().map(|v| fmt.format(v, None)).unwrap_or_default();
            let text = ctx.fit(&value, ctx.sz.data_table, cw - 4.0);
            ctx.text(cats.center(j), y, &text, ctx.sz.data_table, TEXT, (HAlign::Center, VAlign::Middle));
        }
    }
    if settings.horizontal_border {
        for row in 1..rows {
            ctx.hline(x0, plot.right(), top + row as f32 * layout.row_height, AXIS, HAIRLINE);
        }
    }
    if settings.vertical_border {
        ctx.vline(plot.x, top, bottom, AXIS, HAIRLINE);
        // The outer headers span groups; category dividers begin at the innermost header.
        for j in 1..layout.columns {
            ctx.vline(plot.x + j as f32 * cw, top + (layout.headers - 1) as f32 * layout.row_height, bottom, AXIS, HAIRLINE);
        }
    }
    if settings.outline {
        ctx.hline(x0, plot.right(), top, AXIS, HAIRLINE);
        ctx.hline(x0, plot.right(), bottom, AXIS, HAIRLINE);
        ctx.vline(x0, top, bottom, AXIS, HAIRLINE);
        ctx.vline(plot.right(), top, bottom, AXIS, HAIRLINE);
    }
}
