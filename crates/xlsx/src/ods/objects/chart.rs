//! Chart frames: the `office:chart` of a chart object, read into the model. The series are read
//! from the references the object holds, and the chart's kind from the class each series is drawn
//! as. The object's cached table is not read: the sheets hold the values the chart shows.

use craft_xml::El;
use gridcraft_core::{CellRef, RangeRef, col_to_letters};
use gridcraft_model::{Chart, ChartKind, Color, LegendPos, Plotted, Series, SparklineEmpty};

use super::super::xml::displayed_text;
use super::super::{SheetMap, parse_part};
use super::Body;

/// The chart of a `draw:frame` holding a `draw:object`, which names its folder in the package.
pub(super) fn body(frame: &El) -> Option<Body> {
    let object = frame.child("draw:object")?;
    let href = object.attr("xlink:href")?.to_string();
    Some(Body::Chart { href })
}

/// The chart in the object folder `href` (`./Object 1`): its `content.xml` read into a chart whose
/// anchor and id the caller sets. `None` when the folder holds no chart the reader reads.
pub(super) fn load(package: &mut craft_odf::Package<'_>, href: &str, map: &SheetMap) -> Option<Chart> {
    let folder = href.strip_prefix("./").unwrap_or(href);
    if folder.starts_with('/') || folder.split('/').any(|part| part == "..") {
        return None;
    }
    let bytes = package.read(&format!("{folder}/content.xml")).ok().flatten()?;
    let root = parse_part(&bytes).ok()?;
    read(&root, map)
}

/// The flags of a plot area's style, which tell how its series are drawn.
#[derive(Default)]
struct Flags {
    stacked: bool,
    percentage: bool,
    vertical: bool,
}

/// The chart in the object's `content.xml` tree, or `None` when its class is not one the reader knows.
fn read(root: &El, map: &SheetMap) -> Option<Chart> {
    let chart = root.child("office:body")?.child("office:chart")?.child("chart:chart")?;
    let chart_class = class_of(chart.attr("chart:class")?)?.to_string();
    let plot = chart.child("chart:plot-area")?;
    let flags = plot_flags(root, plot.attr("chart:style-name"));
    let axes: Vec<&El> = plot.children("chart:axis").collect();
    let x_axis = axes.iter().copied().find(|a| a.attr("chart:dimension") == Some("x"));
    let y_axis = axes.iter().copied().find(|a| a.attr("chart:dimension") == Some("y") && a.attr("chart:name") != Some("secondary-y"));
    let categories =
        x_axis.and_then(|a| a.child("chart:categories")).and_then(|c| c.attr("table:cell-range-address")).and_then(|r| odf_formula(r, map));
    let ring = chart_class == "ring";

    let mut series = Vec::new();
    let mut drawn = Vec::new();
    let mut labels = false;
    for el in plot.children("chart:series") {
        let class = el.attr("chart:class").and_then(class_of).unwrap_or(&chart_class).to_string();
        let style = style_of(root, el.attr("chart:style-name"));
        let symbol = chart_props(style).and_then(|p| p.attr("chart:symbol-type")).map(str::to_string);
        labels |= chart_props(style).is_some_and(|p| p.attr("chart:data-label-number").is_some_and(|v| v != "none"));
        let Some(values) = el.attr("chart:values-cell-range-address").and_then(|r| odf_formula(r, map)) else {
            continue;
        };
        let domains: Vec<String> =
            el.children("chart:domain").filter_map(|d| d.attr("table:cell-range-address")).filter_map(|r| odf_formula(r, map)).collect();
        let name = match (el.attr("chart:label-cell-address").and_then(|r| odf_formula(r, map)), el.attr("loext:label-string")) {
            (Some(cell), _) => Some(cell),
            (None, Some(text)) => Some(text.trim_matches('"').to_string()),
            (None, None) => None,
        };
        let (series_categories, bubble_sizes, series_values) = match chart_class.as_str() {
            "bubble" => (domains.get(1).cloned(), Some(values.clone()), domains.first().cloned().unwrap_or_default()),
            "scatter" => (domains.first().cloned(), None, values.clone()),
            _ => (categories.clone(), None, values.clone()),
        };
        let is_line = matches!(class.as_str(), "line" | "scatter" | "radar");
        let color = if is_line {
            el_color(style, "svg:stroke-color").or_else(|| el_color(style, "draw:fill-color"))
        } else {
            el_color(style, "draw:fill-color").or_else(|| el_color(style, "svg:stroke-color"))
        };
        drawn.push(drawn_kind(&class, &flags, symbol.as_deref(), ring)?);
        series.push(Series {
            name,
            categories: series_categories,
            values: series_values,
            bubble_sizes,
            color,
            secondary: el.attr("chart:attached-axis") == Some("secondary-y"),
            ..Default::default()
        });
    }
    let empty = drawn_kind(&chart_class, &flags, None, ring).unwrap_or(ChartKind::ColumnClustered);
    let mut out = Chart {
        id: 0,
        kind: empty,
        anchor: Default::default(),
        title: title_of(chart),
        series,
        legend: legend_of(chart),
        data_labels: labels,
        data_table: None,
        gridlines: y_axis.is_some_and(|a| a.child("chart:grid").is_some()),
        style: Chart::DEFAULT_STYLE,
        hole_size: 50,
        first_slice_angle: 0,
        x_title: x_axis.and_then(title_of),
        y_title: y_axis.and_then(title_of),
        source: None,
        by_rows: false,
        pivot: None,
        plotted: plotted(chart_props(style_of(root, plot.attr("chart:style-name")))),
    };
    out.set_drawn_kinds(&drawn, empty);
    Some(out)
}

/// The class name without its `chart:` prefix, when it has one.
fn class_of(class: &str) -> Option<&str> {
    class.strip_prefix("chart:")
}

/// The kind a series is drawn as, from its class, the plot area's flags and its symbol. `None` for a
/// class the model does not hold.
fn drawn_kind(class: &str, flags: &Flags, symbol: Option<&str>, ring: bool) -> Option<ChartKind> {
    use ChartKind::*;
    let markers = symbol.is_some_and(|s| s != "none");
    let kind = match class {
        "bar" => match (flags.vertical, flags.stacked, flags.percentage) {
            (false, false, _) => ColumnClustered,
            (false, true, false) => ColumnStacked,
            (false, true, true) => ColumnStacked100,
            (true, false, _) => BarClustered,
            (true, true, false) => BarStacked,
            (true, true, true) => BarStacked100,
        },
        "line" => match (flags.stacked, flags.percentage, markers) {
            (false, _, false) => Line,
            (false, _, true) => LineMarkers,
            (true, false, _) => LineStacked,
            (true, true, false) => LineStacked100,
            (true, true, true) => LineStacked100Markers,
        },
        "area" => match (flags.stacked, flags.percentage) {
            (false, _) => Area,
            (true, false) => AreaStacked,
            (true, true) => AreaStacked100,
        },
        "circle" if ring => Doughnut,
        "circle" => Pie,
        "scatter" if symbol == Some("none") => ScatterLines,
        "scatter" => Scatter,
        "bubble" => Bubble,
        "radar" => Radar,
        _ => return None,
    };
    Some(kind)
}

/// Which cells of its data a chart plots: the style of its plot area says it. LibreOffice leaves out
/// that the hidden ones are, and writes that they are not.
fn plotted(props: Option<&El>) -> Plotted {
    let prop = |name: &str| props.and_then(|props| props.attr(name));
    Plotted {
        hidden: prop("chart:include-hidden-cells") != Some("false"),
        blanks: match prop("chart:treat-empty-cells") {
            Some("use-zero") => SparklineEmpty::Zero,
            Some("ignore") => SparklineEmpty::Span,
            _ => SparklineEmpty::Gap,
        },
    }
}

/// The flags of the style the plot area names.
fn plot_flags(root: &El, name: Option<&str>) -> Flags {
    let props = chart_props(style_of(root, name));
    let flag = |key: &str| props.and_then(|p| p.attr(key)) == Some("true");
    Flags { stacked: flag("chart:stacked"), percentage: flag("chart:percentage"), vertical: flag("chart:vertical") }
}

/// The automatic style `name` of the object (its `style:style`), when it has one.
fn style_of<'a>(root: &'a El, name: Option<&str>) -> Option<&'a El> {
    let name = name?;
    root.child("office:automatic-styles")?.children("style:style").find(|s| s.attr("style:name") == Some(name))
}

/// The `style:chart-properties` of a style.
fn chart_props(style: Option<&El>) -> Option<&El> {
    style?.child("style:chart-properties")
}

/// A colour attribute of a style's graphic properties, as an RGB colour.
fn el_color(style: Option<&El>, attr: &str) -> Option<Color> {
    let value = style?.child("style:graphic-properties")?.attr(attr)?;
    craft_odf::units::rgb(value).map(Color::Rgb)
}

/// The title of a chart or axis: its `chart:title` text, when it is not empty.
fn title_of(el: &El) -> Option<String> {
    let title = el.child("chart:title")?;
    let (text, _) = displayed_text(title, super::super::MAX_CELL_TEXT).ok()?;
    (!text.is_empty()).then_some(text)
}

/// The legend's position, or `None` when the chart has no legend.
fn legend_of(chart: &El) -> LegendPos {
    let Some(legend) = chart.child("chart:legend") else { return LegendPos::None };
    match legend.attr("chart:legend-position") {
        Some("top") | Some("top-start") | Some("top-end") => LegendPos::Top,
        Some("start") | Some("bottom-start") => LegendPos::Left,
        Some("end") | Some("bottom-end") => LegendPos::Right,
        _ => LegendPos::Bottom,
    }
}

/// A chart reference in ODF form (`Sales.A2:Sales.A4`, with the sheet name quoted when it needs it)
/// as the formula text the model keeps (`Sales!$A$2:$A$4`), with the workbook's name for the sheet.
fn odf_formula(text: &str, map: &SheetMap) -> Option<String> {
    let (first, second) = match text.split_once(':') {
        Some((a, b)) => (a, Some(b)),
        None => (text, None),
    };
    let (sheet, start) = split_cell(first)?;
    let end = match second {
        None => start,
        Some(b) => match split_cell(b) {
            Some((other, cell)) if other.is_empty() || other == sheet => cell,
            Some(_) => return None,
            None => CellRef::parse(b)?,
        },
    };
    let name = map.final_name(&sheet).map(str::to_string).unwrap_or(sheet);
    let range = RangeRef::new(start, end);
    Some(format!("{}!{}", gridcraft_core::quote_sheet(&name), absolute(&range)))
}

/// A cell of an ODF reference (`Sales.B2`, or `'Sales West'.B2`) as its sheet name and cell. A cell
/// with no sheet name gives an empty name.
fn split_cell(text: &str) -> Option<(String, CellRef)> {
    match text.rsplit_once('.') {
        Some((sheet, cell)) => Some((unquote(sheet), CellRef::parse(cell)?)),
        None => Some((String::new(), CellRef::parse(text)?)),
    }
}

/// A sheet name as ODF writes it: between single quotes, with each quote doubled, when quoted.
fn unquote(name: &str) -> String {
    let name = name.strip_prefix('$').unwrap_or(name);
    match name.strip_prefix('\'').and_then(|n| n.strip_suffix('\'')) {
        Some(inner) => inner.replace("''", "'"),
        None => name.to_string(),
    }
}

/// A range as absolute A1 references, `$B$2:$B$4` (or `$B$2` for one cell).
fn absolute(range: &RangeRef) -> String {
    let cell = |c: CellRef| format!("${}${}", col_to_letters(c.col), c.row + 1);
    if range.start == range.end { cell(range.start) } else { format!("{}:{}", cell(range.start), cell(range.end)) }
}
