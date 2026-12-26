//! Chart frames: the `office:chart` of a chart object, read into the model. The series are read
//! from the references the object holds, and the chart's kind from the class each series is drawn
//! as. The sheets hold the values the chart shows; only a chart that has no cells to show (one with
//! data of its own, or the chart of a PivotTable) takes them from the table of the object ([`Local`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use craft_xml::El;
use gridcraft_core::{CellRef, RangeRef, col_to_letters};
use gridcraft_model::{
    BarSpacing, Chart, ChartDataTable, ChartKind, Color, LegendPos, LineDash, Plotted, PreservedPart, Series, SparklineEmpty, Theme, Trendline,
    TrendlineKind, preserved,
};

mod axes;

use super::super::xml::displayed_text;
use super::super::{SheetMap, parse_part};
use super::Body;

/// How a line is dashed, and the name this writer gives it: the dots of one length and those of the other (how many, and how
/// long in hundredths of the line's width), and the room between two of them.
type Dash = (LineDash, &'static str, [u32; 2], [u32; 2], u32);

/// The dashes a line can have.
pub(in crate::ods) const DASHES: [Dash; 10] = [
    (LineDash::Dot, "Dot", [1, 100], [0, 0], 300),
    (LineDash::Dash, "Dash", [1, 400], [0, 0], 300),
    (LineDash::LgDash, "Long dash", [1, 800], [0, 0], 300),
    (LineDash::DashDot, "Dash dot", [1, 400], [1, 100], 300),
    (LineDash::LgDashDot, "Long dash dot", [1, 800], [1, 100], 300),
    (LineDash::LgDashDotDot, "Long dash two dots", [1, 800], [2, 100], 300),
    (LineDash::SysDash, "Short dash", [1, 300], [0, 0], 100),
    (LineDash::SysDot, "Short dot", [1, 100], [0, 0], 100),
    (LineDash::SysDashDot, "Short dash dot", [1, 300], [1, 100], 100),
    (LineDash::SysDashDotDot, "Short dash two dots", [1, 300], [2, 100], 100),
];

/// Most cells read from the tables of the chart objects of one chart.
const MAX_LOCAL: usize = 1_000_000;

/// The chart of a `draw:frame` holding a `draw:object`, which names its folder in the package.
pub(super) fn body(frame: &El) -> Option<Body> {
    let object = frame.child("draw:object")?;
    let href = object.attr("xlink:href")?.to_string();
    Some(Body::Chart { href })
}

/// A chart read from an object of the package.
pub(super) struct Loaded {
    pub(super) chart: Chart,
    /// The PivotTable whose report the chart shows, by its name.
    pub(super) pivot: Option<String>,
    /// The folder of the object, and its `content.xml`.
    pub(super) folder: String,
    pub(super) content: Vec<u8>,
}

/// The chart in the object folder `href` (`./Object 1`): its `content.xml` read into a chart whose
/// anchor and id the caller sets. `None` when the folder holds no chart the reader reads.
pub(super) fn load(package: &mut craft_odf::Package<'_>, href: &str, map: &SheetMap, theme: &Theme) -> Option<Loaded> {
    let folder = href.strip_prefix("./").unwrap_or(href).trim_end_matches('/');
    if folder.starts_with('/') || folder.split('/').any(|part| part == "..") {
        return None;
    }
    let content = package.read(&format!("{folder}/content.xml")).ok().flatten()?;
    let root = parse_part(&content).ok()?;
    let (chart, pivot) = read(&root, map, theme)?;
    Some(Loaded { chart, pivot, folder: folder.to_string(), content })
}

/// The files of the chart objects as the package has them. A chart that nobody changes is written back with them, so what
/// the model does not hold (fills, fonts, the places of its parts) stays as it was.
pub(super) struct Originals {
    names: BTreeSet<String>,
    media: BTreeMap<String, String>,
    /// How many bytes and files are still kept, over all charts of the workbook.
    bytes: usize,
    parts: usize,
}

impl Originals {
    pub(super) fn of(package: &mut craft_odf::Package<'_>) -> Originals {
        Originals {
            media: package.manifest().entries.into_iter().map(|entry| (entry.path, entry.media_type)).collect(),
            names: package.names().map(str::to_string).collect(),
            bytes: preserved::MAX_PRESERVED_BYTES,
            parts: preserved::MAX_PRESERVED_PARTS,
        }
    }

    /// Every file of the object `loaded` was read from, or `None` when one cannot be read or there is no room for them.
    pub(super) fn keep(&mut self, package: &mut craft_odf::Package<'_>, loaded: &Loaded) -> Option<Vec<PreservedPart>> {
        let folder = format!("{}/", loaded.folder);
        let content = format!("{folder}content.xml");
        let mut parts = Vec::new();
        for name in self.names.range(folder.clone()..).take_while(|name| name.starts_with(&folder)) {
            let data = if *name == content { loaded.content.clone() } else { package.read(name).ok().flatten()? };
            self.parts = self.parts.checked_sub(1)?;
            self.bytes = self.bytes.checked_sub(data.len()).filter(|_| data.len() <= preserved::MAX_PRESERVED_PART_BYTES)?;
            let content_type = self.media.get(name).cloned().unwrap_or_default();
            parts.push(PreservedPart { name: name.clone(), content_type, data: data.into(), ..Default::default() });
        }
        Some(parts)
    }
}

/// The table a chart object carries with what it shows, which LibreOffice names `local-table`. Each column of numbers, and
/// each name of one, says where it was filled from.
#[derive(Default)]
struct Local<'a> {
    rows: Vec<Vec<&'a El>>,
    /// The first cell of what was filled from an address.
    filled: HashMap<String, (usize, usize)>,
    /// How many cells are still read from it: many series can name the same ones.
    left: std::cell::Cell<usize>,
}

impl<'a> Local<'a> {
    fn of(chart: &'a El) -> Local<'a> {
        let mut out = Local { left: MAX_LOCAL.into(), ..Local::default() };
        let mut room = MAX_LOCAL;
        for row in chart.children("table:table").flat_map(|table| table.find_all("table:table-row")) {
            let copies = row.attr_u32("table:number-rows-repeated").unwrap_or(1).max(1) as usize;
            let mut cells = Vec::new();
            for cell in row.children("table:table-cell") {
                let repeat = cell.attr_u32("table:number-columns-repeated").unwrap_or(1) as usize;
                let Some(rest) = repeat.checked_mul(copies).and_then(|cells| room.checked_sub(cells)) else { return out };
                room = rest;
                if let Some(from) = cell.child("draw:g").and_then(|g| g.child("svg:desc")) {
                    out.filled.entry(from.text().trim().to_string()).or_insert((out.rows.len(), cells.len()));
                }
                cells.extend(std::iter::repeat_n(cell, repeat));
            }
            // (a row takes room even when it has no cells)
            let Some(rest) = room.checked_sub(copies) else { return out };
            room = rest;
            out.rows.extend(std::iter::repeat_n(cells, copies));
        }
        out
    }

    /// The cells `address` names: cells of the table itself (`local-table.$B$2:.$B$5`), or the ones that were filled from it.
    /// A name of a series is in the first row, and the values and the categories are the rest of their column.
    fn cells(&self, address: &str) -> Option<Vec<&'a El>> {
        let range = match address.strip_prefix("local-table.") {
            Some(own) => {
                let (first, last) = own.split_once(':').unwrap_or((own, own));
                let last = last.strip_prefix("local-table.").or_else(|| last.strip_prefix('.')).unwrap_or(last);
                RangeRef::new(CellRef::parse(first)?, CellRef::parse(last)?)
            }
            None => {
                let (row, col) = *self.filled.get(address)?;
                let last = if row == 0 { 0 } else { self.rows.len().saturating_sub(1) };
                RangeRef::new(CellRef::new(row as u32, col as u32), CellRef::new(last as u32, col as u32))
            }
        };
        let count = usize::try_from(range.count()).ok()?;
        self.left.set(self.left.get().checked_sub(count)?);
        range.iter().map(|at| self.rows.get(at.row as usize)?.get(at.col as usize).copied()).collect()
    }

    /// What `address` names as an array of values (`{52,60,21}`), numbers when there is nothing else.
    fn array(&self, address: &str) -> Option<String> {
        let cells = self.cells(address)?;
        let number = |cell: &&El| cell.attr("office:value-type").is_some_and(|kind| kind != "string");
        let numeric = cells.iter().any(number) && cells.iter().all(|cell| number(cell) || cell_text(cell).is_empty());
        let points: Vec<Option<String>> =
            cells.iter().map(|cell| if numeric { cell.attr("office:value").map(str::to_string) } else { Some(cell_text(cell)) }).collect();
        Some(crate::chart::literal(&points, numeric))
    }

    /// The text of the first cell `address` names.
    fn text(&self, address: &str) -> Option<String> {
        Some(cell_text(self.cells(address)?.first()?))
    }
}

fn cell_text(cell: &El) -> String {
    cell.child("text:p").map(El::deep_text).unwrap_or_default()
}

/// Whether `address` names cells of the workbook: a sheet it has, and not the chart's own table.
fn in_the_workbook(address: &str, map: &SheetMap) -> bool {
    sheet_of(address).is_some_and(|sheet| map.final_name(&sheet).is_some())
}

/// The sheet of the first cell `address` names, as the file calls it.
pub(in crate::ods) fn sheet_of(address: &str) -> Option<String> {
    split_cell(address.split(':').next().unwrap_or(address)).map(|(sheet, _)| sheet).filter(|sheet| !sheet.is_empty())
}

/// The cells `address` names as a formula, or else the values the object itself has for it.
fn source(address: &str, map: &SheetMap, local: &Local<'_>) -> Option<String> {
    let parts = addresses(address);
    if parts.iter().all(|part| in_the_workbook(part, map)) {
        let parts: Vec<String> = parts.iter().map(|part| odf_formula(part, map)).collect::<Option<_>>()?;
        return if let [one] = parts.as_slice() { Some(one.clone()) } else { Some(format!("({})", parts.join(","))) };
    }
    local.array(address).or_else(|| if address.starts_with("local-table.") { None } else { odf_formula(address, map) })
}

/// The ranges of a list of them, which are parted by spaces that are in no quoted name.
pub(in crate::ods) fn addresses(list: &str) -> Vec<&str> {
    let mut quoted = false;
    let parts = list.split(move |c: char| {
        quoted ^= c == '\'';
        c == ' ' && !quoted
    });
    let parts: Vec<&str> = parts.filter(|part| !part.is_empty()).collect();
    if parts.is_empty() { vec![list] } else { parts }
}

/// The flags of a plot area's style, which tell how its series are drawn.
#[derive(Default)]
struct Flags {
    stacked: bool,
    percentage: bool,
    vertical: bool,
}

/// The chart in the object's `content.xml` tree and the name of its PivotTable, or `None` when its class is not one the
/// reader knows.
fn read(root: &El, map: &SheetMap, theme: &Theme) -> Option<(Chart, Option<String>)> {
    let chart = root.child("office:body")?.child("office:chart")?.child("chart:chart")?;
    let chart_class = class_of(chart.attr("chart:class")?)?.to_string();
    let plot = chart.child("chart:plot-area")?;
    let flags = plot_flags(root, plot.attr("chart:style-name"));
    let plot_props = chart_props(style_of(root, plot.attr("chart:style-name")));
    let local = Local::of(chart);
    let [x_axis, y_axis] = ["x", "y"].map(|dimension| axes::find(plot, dimension, false));
    let categories =
        x_axis.and_then(|a| a.child("chart:categories")).and_then(|c| c.attr("table:cell-range-address")).and_then(|r| source(r, map, &local));
    let ring = chart_class == "ring";

    let mut series: Vec<Series> = Vec::new();
    let mut drawn = Vec::new();
    let mut labels = false;
    // The name a chart of one series shows.
    let mut only = None;
    for el in plot.children("chart:series") {
        let class = el.attr("chart:class").and_then(class_of).unwrap_or(&chart_class).to_string();
        let style = style_of(root, el.attr("chart:style-name"));
        labels |= chart_props(style).is_some_and(|p| p.attr("chart:data-label-number").is_some_and(|v| v != "none"));
        let Some(values) = el.attr("chart:values-cell-range-address").and_then(|r| source(r, map, &local)) else {
            continue;
        };
        let domains: Vec<String> =
            el.children("chart:domain").filter_map(|d| d.attr("table:cell-range-address")).filter_map(|r| source(r, map, &local)).collect();
        let label = el.attr("chart:label-cell-address").filter(|label| !label.is_empty());
        let name = match (label, el.attr("loext:label-string")) {
            (Some(label), _) if in_the_workbook(label, map) => odf_formula(label, map),
            (Some(label), _) => local.text(label).filter(|text| !text.is_empty()).map(crate::chart::literal_name_from_file),
            (None, Some(text)) => Some(text.trim_matches('"').to_string()),
            (None, None) => None,
        };
        only = label.and_then(|label| local.text(label)).or_else(|| name.clone());
        let (series_categories, bubble_sizes, series_values) = match chart_class.as_str() {
            // The values of a bubble are its sizes. A series that states no places, here and in a scatter chart, has the ones of
            // the first.
            "bubble" => {
                let first = series.first();
                let across = domains.get(1).cloned().or_else(|| first?.categories.clone());
                (across, Some(values.clone()), domains.first().cloned().or_else(|| Some(first?.values.clone())).unwrap_or_default())
            }
            "scatter" => (domains.first().cloned().or_else(|| series.first()?.categories.clone()), None, values.clone()),
            _ => (categories.clone(), None, values.clone()),
        };
        let is_line = matches!(class.as_str(), "line" | "scatter" | "radar");
        let color = if is_line {
            el_color(style, "svg:stroke-color").or_else(|| el_color(style, "draw:fill-color"))
        } else {
            el_color(style, "draw:fill-color").or_else(|| el_color(style, "svg:stroke-color"))
        };
        // The colour a series without one of its own has here is no colour of its own.
        let automatic = theme.series_color(series.len());
        let color = color.filter(|color| color.resolve(theme) != Some(automatic));
        // The first slice of a pie has the colour of the first series, if that has one, and the points of any other kind have
        // that of their own.
        let round = class == "circle";
        let first = if round { series.first().map_or(color, |first| first.color) } else { color }.and_then(|color| color.resolve(theme));
        let point = |at: u32| match first {
            Some(color) if !round || at == 0 => color,
            _ if round => theme.series_color(at as usize),
            _ => automatic,
        };
        let kind = drawn_kind(&class, &flags, style, ring)?;
        drawn.push(kind);
        series.push(Series {
            name,
            categories: series_categories,
            values: series_values,
            bubble_sizes,
            color,
            // Without an axis of its own it goes by the first one.
            secondary: el.attr("chart:attached-axis") == Some("secondary-y") && axes::find(plot, "y", true).is_some(),
            smooth: is_line
                && kind != ChartKind::Radar
                && curved(chart_props(style).filter(|own| own.attr("chart:interpolation").is_some()).or(plot_props)),
            trendlines: el.children("chart:regression-curve").filter_map(|curve| trendline(root, curve)).collect(),
            points: points(root, el, !is_line, point),
            ..Default::default()
        });
    }
    // The file has the lowest price before the highest one.
    if chart_class == "stock" && drawn.iter().all(|kind| *kind == ChartKind::Stock) {
        match series.len() {
            3 => series.swap(0, 1),
            4 => series.swap(1, 2),
            _ => {}
        }
    }
    let empty = drawn_kind(&chart_class, &flags, None, ring).unwrap_or(ChartKind::ColumnClustered);
    let reversed = |axis: Option<&El>| {
        let props = chart_props(style_of(root, axis.and_then(|axis| axis.attr("chart:style-name"))));
        props.and_then(|props| props.attr("chart:reverse-direction")) == Some("true")
    };
    let mut plotted = plotted(plot_props);
    plotted.counterclockwise = match chart_class.as_str() {
        "circle" | "ring" => !reversed(y_axis),
        "radar" | "filled-radar" => !reversed(x_axis),
        _ => false,
    };
    plotted.first_in_front = (ring && reversed(x_axis)) || drawn.contains(&ChartKind::Area);
    // LibreOffice makes each ring as wide as the hole. A chart without one gets Excel's when it is made a ring.
    let hole_size = if ring { (100 / (series.len() as u32 + 1)).max(10) as u8 } else { 75 };
    let mut out = Chart {
        id: 0,
        kind: empty,
        anchor: Default::default(),
        // A chart of one series that has no title of its own shows the series' name, here and in Excel. A file says so with
        // that name as its title, and that there is none with no title.
        title: match title_of(chart) {
            Some(title) if series.len() == 1 && only.as_deref() == Some(title.as_str()) => None,
            None if series.len() == 1 => Some(String::new()),
            title => title,
        },
        series,
        legend: legend_of(chart),
        data_labels: labels,
        data_table: chart.child("loext:data-table").or_else(|| chart.child("chart:data-table")).map(|table| data_table(root, table)),
        gridlines: y_axis.is_some_and(|axis| axes::grids(root, axis).0),
        style: Chart::DEFAULT_STYLE,
        hole_size,
        first_slice_angle: first_slice(plot_props),
        x_title: x_axis.and_then(title_of),
        y_title: y_axis.and_then(title_of),
        y2_title: axes::find(plot, "y", true).and_then(title_of),
        source: None,
        by_rows: false,
        pivot: None,
        plotted,
        text: Default::default(),
        axes: axes::read(root, plot, &chart_class, &drawn),
        bars: [y_axis, axes::find(plot, "y", true)].map(|axis| bar_spacing(root, axis, &drawn)),
        vary: None,
    };
    out.set_drawn_kinds(&drawn, empty);
    Some((out, chart.attr("loext:data-pilot-source").filter(|name| !name.is_empty()).map(str::to_string)))
}

/// The points of a series that have another colour than `automatic`, which is the one they have when they state none, and
/// those of a series of `filled` shapes that have none at all.
fn points(root: &El, series: &El, filled: bool, automatic: impl Fn(u32) -> [u8; 3]) -> Vec<(u32, Color)> {
    let mut out = Vec::new();
    let mut at = 0u32;
    for point in series.children("chart:data-point") {
        let next = at.saturating_add(point.attr_u32("chart:repeated").unwrap_or(1));
        let style = style_of(root, point.attr("chart:style-name"));
        let empty = filled && style.and_then(|style| style.child("style:graphic-properties")?.attr("draw:fill")) == Some("none");
        let own = if empty { Some(Color::Auto) } else { el_color(style, "draw:fill-color").or_else(|| el_color(style, "svg:stroke-color")) };
        if let Some(own) = own {
            let room = crate::chart::MAX_POINTS - out.len();
            let differs = |at: &u32| {
                let [r, g, b] = automatic(*at);
                own != Color::rgb(r, g, b)
            };
            out.extend((at..next).take(room).filter(differs).map(|at| (at, own)));
        }
        at = next;
    }
    out
}

/// Whether a style draws its lines as curves.
fn curved(props: Option<&El>) -> bool {
    props.and_then(|props| props.attr("chart:interpolation")).is_some_and(|how| matches!(how, "cubic-spline" | "b-spline"))
}

/// Where the first slice of a pie starts, clockwise from the top: the file counts the other way round, from the right.
fn first_slice(props: Option<&El>) -> u16 {
    let turned = props.and_then(|props| props.attr("chart:angle-offset")).and_then(|v| v.trim().trim_end_matches("deg").parse::<f64>().ok());
    turned.filter(|v| v.is_finite()).map_or(0, |v| (90.0 - v).rem_euclid(360.0).round() as u16 % 360)
}

/// An attribute LibreOffice writes as its own until the standard has it.
fn either<'a>(props: &'a El, name: &str) -> Option<&'a str> {
    props.attr(&format!("chart:{name}")).or_else(|| props.attr(&format!("loext:{name}")))
}

/// What the table under a chart shows.
fn data_table(root: &El, table: &El) -> ChartDataTable {
    let props = chart_props(style_of(root, table.attr("chart:style-name")));
    let shows = |name: &str| props.and_then(|props| either(props, name)) == Some("true");
    ChartDataTable {
        show_keys: shows("show-keys"),
        horizontal_border: shows("show-horizontal-border"),
        vertical_border: shows("show-vertical-border"),
        outline: shows("show-outline"),
    }
}

/// A trendline of a series: the kind and the look are in its style, and what is written beside it in its equation.
fn trendline(root: &El, curve: &El) -> Option<Trendline> {
    let style = style_of(root, curve.attr("chart:style-name"));
    let props = chart_props(style)?;
    let number = |name: &str| either(props, name).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite());
    let kind = match either(props, "regression-type")? {
        "linear" => TrendlineKind::Linear,
        "exponential" => TrendlineKind::Exponential,
        "logarithmic" => TrendlineKind::Logarithmic,
        "power" => TrendlineKind::Power,
        "polynomial" => TrendlineKind::Polynomial(number("regression-max-degree").map_or(2, |v| v.clamp(2.0, 6.0) as u8)),
        "moving-average" => TrendlineKind::MovingAverage(number("regression-period").map_or(2, |v| v.clamp(2.0, 255.0) as u32)),
        _ => return None,
    };
    let graphic = style.and_then(|style| style.child("style:graphic-properties"));
    let equation = curve.child("chart:equation");
    let shows = |name: &str| equation.and_then(|equation| equation.attr(name)) == Some("true");
    Some(Trendline {
        kind,
        name: either(props, "regression-name").filter(|name| !name.is_empty()).map(str::to_string),
        forward: Trendline::clamp_forecast(number("regression-extrapolate-forward").unwrap_or(0.0)),
        backward: Trendline::clamp_forecast(number("regression-extrapolate-backward").unwrap_or(0.0)),
        intercept: number("regression-intercept-value").filter(|_| either(props, "regression-force-intercept") == Some("true")),
        display_equation: shows("chart:display-equation"),
        display_r_squared: shows("chart:display-r-square"),
        color: el_color(style, "svg:stroke-color"),
        width: graphic.and_then(|g| g.attr("svg:stroke-width")).and_then(craft_odf::units::length_pt).filter(|w| *w > 0.0).map(|w| w as f32),
        dash: graphic.and_then(|g| match g.attr("draw:stroke")? {
            // Names of a style have no spaces: LibreOffice writes `Long_20_dash`.
            "dash" => {
                let name = g.attr("draw:stroke-dash").unwrap_or_default().replace("_20_", " ");
                Some(DASHES.iter().find(|(_, known, ..)| *known == name).map_or(LineDash::Dash, |(dash, ..)| *dash))
            }
            _ => None,
        }),
    })
}

/// The class name without its `chart:` prefix, when it has one.
fn class_of(class: &str) -> Option<&str> {
    class.strip_prefix("chart:")
}

/// The kind a series is drawn as, from its class, the plot area's flags and its style: the symbol at its points, and whether
/// there is a line between them. `None` for a class the model does not hold.
fn drawn_kind(class: &str, flags: &Flags, style: Option<&El>, ring: bool) -> Option<ChartKind> {
    use ChartKind::*;
    let symbol = chart_props(style).and_then(|props| props.attr("chart:symbol-type"));
    let markers = symbol.is_some_and(|s| s != "none");
    let line = style.and_then(|style| style.child("style:graphic-properties")).and_then(|props| props.attr("draw:stroke")) != Some("none");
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
        "scatter" if line => ScatterLines,
        "scatter" => Scatter,
        "bubble" => Bubble,
        "radar" | "filled-radar" => Radar,
        "stock" => Stock,
        _ => return None,
    };
    Some(kind)
}

/// How wide the bars on an axis of the values are: the style of the axis says it. In LibreOffice the bars of a stack always stand
/// on each other, so only a file that says otherwise of them has them apart.
fn bar_spacing(root: &El, axis: Option<&El>, drawn: &[ChartKind]) -> BarSpacing {
    let Some(axis) = axis else { return BarSpacing::default() };
    let props = chart_props(style_of(root, axis.attr("chart:style-name")));
    let number = |name: &str| props?.attr(name)?.trim().trim_end_matches('%').parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| n.round() as i64);
    let stacked = drawn.iter().copied().find(|kind| BarSpacing::default().overlap(*kind) != 0);
    BarSpacing::new(Some(number("chart:gap-width").unwrap_or(100)), number("chart:overlap"), stacked.unwrap_or(ChartKind::ColumnClustered))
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
        side_by_side: prop("chart:group-bars-per-axis") == Some("false"),
        ..Plotted::default()
    }
}

/// The flags of the style the plot area names.
fn plot_flags(root: &El, name: Option<&str>) -> Flags {
    let props = chart_props(style_of(root, name));
    let flag = |key: &str| props.and_then(|p| p.attr(key)) == Some("true");
    // Parts of a whole are always on top of each other, and LibreOffice states that alone.
    let percentage = flag("chart:percentage");
    Flags { stacked: percentage || flag("chart:stacked"), percentage, vertical: flag("chart:vertical") }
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
