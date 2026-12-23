//! Charts as the file holds them: an object folder of the package (`Object N`), whose `content.xml`
//! has the chart's plot, its series and axes, and a cached table of the values the series show, and
//! a frame in the cell of the chart that points to it. The series refer to the sheet's own cells, so
//! the chart follows them. The kinds the file has no class for are written as the nearest class and
//! named in the warnings; treemap, sunburst and box-and-whisker charts are left out.

use craft_xml::esc_attr;
use gridcraft_core::{CellRef, RangeRef, Value, split_sheet};
use gridcraft_model::{Anchor, Chart, ChartKind, Color, LegendPos, SparklineEmpty, Workbook};

use super::Ctx;
use super::text::inline_text;

/// Most cells one chart's cached table holds; the rest of a longer range is left out of the cache.
const MAX_CACHED: usize = 100_000;

/// The frame of `chart` in its cell, and its object folder in the package. A chart the file cannot
/// hold is left out (an empty string) and named in the losses.
pub(super) fn frame(ctx: &mut Ctx, chart: &Chart) -> String {
    let kinds = series_kinds(chart);
    if kinds.iter().any(|k| unwritten(*k)) {
        ctx.losses.features.insert("treemap, sunburst and box-and-whisker charts");
        return String::new();
    }
    if kinds.iter().any(|k| approximated(*k)) {
        ctx.losses.features.insert("histogram, Pareto, waterfall, funnel and stock charts (written as the nearest kind)");
    }
    let (content, notify) = content_xml(ctx.wb, chart, &kinds);
    ctx.parts.charts.push(content);
    let index = ctx.parts.charts.len();
    format!(
        "<draw:frame draw:name=\"Chart {id}\"{place}><draw:object draw:notify-on-update-of-ranges=\"{notify}\" xlink:href=\"./Object {index}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/></draw:frame>",
        id = chart.id,
        place = placement(&chart.anchor),
        notify = esc_attr(&notify.join(" ")),
    )
}

/// The kind each series is drawn as: the chart's kind, or the kinds of a combination.
fn series_kinds(chart: &Chart) -> Vec<ChartKind> {
    if chart.kind == ChartKind::Combo { chart.series_kinds() } else { vec![chart.kind; chart.series.len()] }
}

/// Whether the file cannot hold a kind at all.
fn unwritten(kind: ChartKind) -> bool {
    matches!(kind, ChartKind::Treemap | ChartKind::Sunburst | ChartKind::BoxWhisker)
}

/// Whether the file writes a kind as a nearby kind.
fn approximated(kind: ChartKind) -> bool {
    matches!(kind, ChartKind::Histogram | ChartKind::Pareto | ChartKind::Waterfall | ChartKind::Funnel | ChartKind::Stock)
}

/// The position and size of a chart frame, relative to its cell, in inches.
fn placement(anchor: &Anchor) -> String {
    let inch = |px: f32| format!("{:.4}in", f64::from(px) / 96.0);
    format!(
        " svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"",
        inch(anchor.dx),
        inch(anchor.dy),
        inch(anchor.width),
        inch(anchor.height)
    )
}

/// How a chart kind is written: the class of its series, and the flags of its plot area and series.
#[derive(Clone, Copy)]
struct Family {
    class: &'static str,
    stacked: bool,
    percent: bool,
    vertical: bool,
    /// The symbol of a series: `none` for lines without markers, `automatic` with them.
    symbol: Option<&'static str>,
}

/// How the file draws a kind. A kind the file has no class for is drawn as the nearest one.
fn family(kind: ChartKind) -> Family {
    use ChartKind::*;
    let f = |class, stacked, percent, vertical, symbol| Family { class, stacked, percent, vertical, symbol };
    match kind {
        ColumnClustered | Histogram | Pareto | Waterfall | Combo | Treemap | Sunburst | BoxWhisker => f("bar", false, false, false, None),
        ColumnStacked => f("bar", true, false, false, None),
        ColumnStacked100 => f("bar", true, true, false, None),
        BarClustered | Funnel => f("bar", false, false, true, None),
        BarStacked => f("bar", true, false, true, None),
        BarStacked100 => f("bar", true, true, true, None),
        Line => f("line", false, false, false, Some("none")),
        LineMarkers | Stock => f("line", false, false, false, Some("automatic")),
        LineStacked => f("line", true, false, false, Some("none")),
        LineStacked100 => f("line", true, true, false, Some("none")),
        LineStacked100Markers => f("line", true, true, false, Some("automatic")),
        Pie | Doughnut => f("circle", false, false, false, None),
        Area => f("area", false, false, false, None),
        AreaStacked => f("area", true, false, false, None),
        AreaStacked100 => f("area", true, true, false, None),
        Scatter => f("scatter", false, false, false, Some("automatic")),
        ScatterLines => f("scatter", false, false, false, Some("none")),
        Bubble => f("bubble", false, false, false, None),
        Radar => f("radar", false, false, false, Some("automatic")),
    }
}

/// The `content.xml` of a chart object, and the ranges its frame is told to watch.
fn content_xml(wb: &Workbook, chart: &Chart, kinds: &[ChartKind]) -> (String, Vec<String>) {
    let plot = family(kinds.first().copied().unwrap_or(chart.kind));
    let ring = chart.kind == ChartKind::Doughnut;
    let chart_class = if ring { "ring" } else { plot.class };
    let scatter_like = matches!(plot.class, "scatter" | "bubble");

    // The categories of the x axis: the first series' categories, for the kinds that share them.
    let categories = if scatter_like { None } else { chart.series.iter().find_map(|s| s.categories.as_deref()) };
    let mut notify: Vec<String> = Vec::new();
    let mut auto = String::new();
    let mut series_xml = String::new();
    let mut table = Table::default();
    table.push_column(categories.map(|c| values_of(wb, c)).unwrap_or_default());
    let mut secondary = false;
    for (i, series) in chart.series.iter().enumerate() {
        let family = family(kinds.get(i).copied().unwrap_or(chart.kind));
        let class = if ring { "circle" } else { family.class };
        let style = format!("s{i}");
        let mut props = String::new();
        if let Some(symbol) = family.symbol {
            props.push_str(&format!(" chart:symbol-type=\"{symbol}\""));
        }
        if chart.data_labels {
            props.push_str(" chart:data-label-number=\"value\"");
        }
        let mut graphic = String::new();
        if let Some(Color::Rgb(rgb)) = series.color {
            let hex = format!("#{rgb:06x}");
            if matches!(class, "line" | "scatter" | "radar") {
                graphic.push_str(&format!(" svg:stroke-color=\"{hex}\""));
            }
            graphic.push_str(&format!(" draw:fill-color=\"{hex}\""));
        }
        auto.push_str(&format!(
            "<style:style style:name=\"{style}\" style:family=\"chart\"><style:chart-properties{props}/><style:graphic-properties{graphic}/></style:style>"
        ));
        // A bubble's values are its sizes, and its domains are its y values, then its x values; a
        // scatter's domain is its x values.
        let (values_ref, domains) = if family.class == "bubble" {
            let mut d = domain(&series.values);
            if let Some(x) = series.categories.as_deref() {
                d.push_str(&domain(x));
            }
            (series.bubble_sizes.as_deref().unwrap_or(&series.values), d)
        } else if family.class == "scatter" {
            (series.values.as_str(), series.categories.as_deref().map(domain).unwrap_or_default())
        } else {
            (series.values.as_str(), String::new())
        };
        let values_odf = odf_range(values_ref).unwrap_or_default();
        if !values_odf.is_empty() {
            notify.push(values_odf.clone());
        }
        let name = match series.name.as_deref() {
            Some(n) if n.contains('!') => odf_range(n).map(|r| format!(" chart:label-cell-address=\"{}\"", esc_attr(&r))).unwrap_or_default(),
            Some(n) => format!(" loext:label-string=\"{}\"", esc_attr(&format!("\"{n}\""))),
            None => String::new(),
        };
        let attached = if series.secondary {
            secondary = true;
            " chart:attached-axis=\"secondary-y\""
        } else {
            ""
        };
        series_xml.push_str(&format!(
            "<chart:series chart:style-name=\"{style}\" chart:class=\"chart:{class}\" chart:values-cell-range-address=\"{}\"{name}{attached}>{domains}</chart:series>",
            esc_attr(&values_odf),
        ));
        table.push_column(values_of(wb, values_ref));
    }
    let blanks = match chart.plotted.blanks {
        SparklineEmpty::Gap => "leave-gap",
        SparklineEmpty::Zero => "use-zero",
        SparklineEmpty::Span => "ignore",
    };
    let plot_props = format!(
        " chart:include-hidden-cells=\"{}\" chart:treat-empty-cells=\"{blanks}\"{}{}{}",
        chart.plotted.hidden,
        if plot.stacked { " chart:stacked=\"true\"" } else { "" },
        if plot.percent { " chart:percentage=\"true\"" } else { "" },
        if plot.vertical { " chart:vertical=\"true\"" } else { "" },
    );
    let category_ref =
        categories.and_then(odf_range).map(|r| format!("<chart:categories table:cell-range-address=\"{}\"/>", esc_attr(&r))).unwrap_or_default();
    let grid = if chart.gridlines { "<chart:grid chart:class=\"major\"/>" } else { "" };
    let mut axes = format!(
        "<chart:axis chart:dimension=\"x\" chart:name=\"primary-x\">{}{category_ref}</chart:axis>\
         <chart:axis chart:dimension=\"y\" chart:name=\"primary-y\">{}{grid}</chart:axis>",
        title_xml(chart.x_title.as_deref()),
        title_xml(chart.y_title.as_deref()),
    );
    if secondary {
        axes.push_str("<chart:axis chart:dimension=\"y\" chart:name=\"secondary-y\"/>");
    }
    let legend = match chart.legend {
        LegendPos::None => String::new(),
        LegendPos::Bottom => "<chart:legend chart:legend-position=\"bottom\"/>".into(),
        LegendPos::Top => "<chart:legend chart:legend-position=\"top\"/>".into(),
        LegendPos::Left => "<chart:legend chart:legend-position=\"start\"/>".into(),
        LegendPos::Right => "<chart:legend chart:legend-position=\"end\"/>".into(),
    };
    let size = format!("svg:width=\"{:.4}in\" svg:height=\"{:.4}in\"", f64::from(chart.anchor.width) / 96.0, f64::from(chart.anchor.height) / 96.0);
    if let Some(r) = categories.and_then(odf_range) {
        notify.push(r);
    }
    let content = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content{ns} office:version=\"1.3\">\
         <office:automatic-styles><style:style style:name=\"p\" style:family=\"chart\"><style:chart-properties{plot_props}/></style:style>{auto}</office:automatic-styles>\
         <office:body><office:chart><chart:chart {size} xlink:href=\"..\" xlink:type=\"simple\" chart:class=\"chart:{chart_class}\">{title}{legend}\
         <chart:plot-area chart:style-name=\"p\">{axes}{series_xml}</chart:plot-area>\
         {table}</chart:chart></office:chart></office:body></office:document-content>",
        ns = namespaces(),
        title = title_xml(chart.title.as_deref()),
        table = table.xml(),
    );
    (content, notify)
}

/// The `chart:title` of a chart or an axis, or nothing when it has none.
fn title_xml(text: Option<&str>) -> String {
    match text {
        Some(t) if !t.is_empty() => format!("<chart:title><text:p>{}</text:p></chart:title>", inline_text(t)),
        _ => String::new(),
    }
}

/// A `chart:domain` element for a series' x or y values, referring to `formula`'s range.
fn domain(formula: &str) -> String {
    odf_range(formula).map(|r| format!("<chart:domain table:cell-range-address=\"{}\"/>", esc_attr(&r))).unwrap_or_default()
}

/// The namespace declarations every chart part carries.
fn namespaces() -> String {
    craft_odf::NAMESPACES.iter().map(|(prefix, uri)| format!(" xmlns:{prefix}=\"{uri}\"")).collect()
}

/// A formula reference (`Sales!$B$2:$B$4`) in ODF form (`Sales.B2:Sales.B4`), with the sheet name
/// quoted when it needs it. `None` for text that is not a range on a sheet.
fn odf_range(formula: &str) -> Option<String> {
    let (sheet, body) = split_sheet(formula);
    let sheet = sheet?;
    let range = RangeRef::parse(body)?;
    let name = if gridcraft_core::sheet_needs_quotes(&sheet) { format!("'{}'", sheet.replace('\'', "''")) } else { sheet };
    let (a, b) = (range.start.a1(), range.end.a1());
    Some(if a == b { format!("{name}.{a}") } else { format!("{name}.{a}:{name}.{b}") })
}

/// The values of a formula's range, row by row, up to [`MAX_CACHED`] cells. A missing sheet or
/// range gives no values.
fn values_of(wb: &Workbook, formula: &str) -> Vec<Value> {
    let (sheet, body) = split_sheet(formula);
    let Some(sheet) = sheet.and_then(|name| wb.sheets.iter().find(|s| s.name == name)) else { return Vec::new() };
    let Some(range) = RangeRef::parse(body) else { return Vec::new() };
    let mut out = Vec::new();
    for row in range.start.row..=range.end.row {
        for col in range.start.col..=range.end.col {
            if out.len() >= MAX_CACHED {
                return out;
            }
            out.push(sheet.cells.get(CellRef::new(row, col)).map(|c| c.value.clone()).unwrap_or(Value::Empty));
        }
    }
    out
}

/// The cached table of a chart: one column per list of values, the first one the categories.
#[derive(Default)]
struct Table {
    columns: Vec<Vec<Value>>,
}

impl Table {
    fn push_column(&mut self, values: Vec<Value>) {
        self.columns.push(values);
    }

    /// The `table:table` of the cache, named `local-table` as LibreOffice names it.
    fn xml(&self) -> String {
        let rows = self.columns.iter().map(Vec::len).max().unwrap_or(0);
        let mut body = String::new();
        for r in 0..rows {
            body.push_str("<table:table-row>");
            for column in &self.columns {
                body.push_str(&cached(column.get(r)));
            }
            body.push_str("</table:table-row>");
        }
        let columns = "<table:table-column/>".repeat(self.columns.len());
        format!(
            "<table:table table:name=\"local-table\"><table:table-columns>{columns}</table:table-columns><table:table-rows>{body}</table:table-rows></table:table>"
        )
    }
}

/// One cached cell: its value and type, as the chart's table holds them.
fn cached(value: Option<&Value>) -> String {
    match value {
        Some(Value::Number(n)) if n.is_finite() => {
            format!("<table:table-cell office:value-type=\"float\" office:value=\"{n}\"><text:p>{n}</text:p></table:table-cell>")
        }
        Some(Value::Text(t)) => format!("<table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>", inline_text(t)),
        Some(Value::Bool(b)) => {
            let word = if *b { "TRUE" } else { "FALSE" };
            format!("<table:table-cell office:value-type=\"boolean\" office:boolean-value=\"{b}\"><text:p>{word}</text:p></table:table-cell>")
        }
        _ => "<table:table-cell/>".into(),
    }
}
