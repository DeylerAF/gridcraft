//! Charts as the file holds them: an object folder of the package (`Object N`), whose `content.xml`
//! has the chart's plot, its series and axes, and a table of the values the series show, and
//! a frame in the cell of the chart that points to it. The series refer to the sheet's own cells, so
//! the chart follows them. A chart read from a file of this kind that nobody changed is written as it was
//! there; any other gets the look it has in the window. The kinds the file has no class for are written as the nearest class and
//! named in the warnings; treemap, sunburst and box-and-whisker charts are left out.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use craft_xml::esc_attr;
use gridcraft_core::{RangeRef, Value, col_to_letters};
use gridcraft_model::{
    Anchor, Chart, ChartDataTable, ChartKind, LegendPos, LineDash, Series, Sheet, SparklineEmpty, StyleId, Trendline, TrendlineKind, Workbook,
};

use super::Ctx;
use super::text::inline_text;
use crate::ods::objects::{DASHES, addresses, sheet_of};

/// Most cells one column of a chart's own table holds; the rest of a longer range is left out of it.
const MAX_CACHED: usize = 100_000;
/// Most slices of a pie that are given a colour of their own.
const MAX_SLICES: usize = 1_000;

/// The colours of a chart that states none, as the window draws them.
const TEXT: &str = "#595959";
const TITLE: &str = "#262626";
const GRID: &str = "#d9d9d9";
const AXIS: &str = "#bfbfbf";
const PRICES: &str = "#404040";

/// The files of an object folder: the path of each in the folder, its media type and its bytes.
pub(super) type ObjectFiles = Vec<(String, String, Arc<[u8]>)>;

/// The frame of `chart` in its cell, and its object folder in the package. A chart the file cannot
/// hold is left out (an empty string) and named in the losses.
pub(super) fn frame(ctx: &mut Ctx, sheet: &Sheet, chart: &Chart) -> String {
    let (files, notify) = match kept(ctx.wb, sheet, chart) {
        Some(kept) => kept,
        None => {
            let kinds = series_kinds(chart);
            if kinds.iter().any(|k| unwritten(*k)) {
                ctx.losses.features.insert("treemap, sunburst and box-and-whisker charts");
                return String::new();
            }
            if kinds.iter().any(|k| approximated(*k)) || (chart.kind == ChartKind::Stock && !of_prices(chart)) {
                ctx.losses.features.insert("histogram, Pareto, waterfall, funnel and stock charts (written as the nearest kind)");
            }
            drawn(ctx.wb, ctx.sheet, chart, &kinds)
        }
    };
    ctx.parts.charts.push(files);
    let index = ctx.parts.charts.len();
    // Without a style LibreOffice gives the frame a border.
    let style = ctx.autos.style("graphic", "", "", "<style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\"/>");
    format!(
        "<draw:frame draw:name=\"Chart {id}\" draw:style-name=\"{style}\"{place}><draw:object draw:notify-on-update-of-ranges=\"{notify}\" xlink:href=\"./Object {index}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/></draw:frame>",
        id = chart.id,
        place = placement(&chart.anchor),
        notify = esc_attr(&notify.join(" ")),
    )
}

/// The files of a chart that nobody changed since it was read, and the ranges it shows. One that was given another size
/// has its parts at the same places of the new one. `None` when the chart was changed, or shows a sheet or a PivotTable that
/// is gone.
fn kept(wb: &Workbook, sheet: &Sheet, chart: &Chart) -> Option<(ObjectFiles, Vec<String>)> {
    let kept = sheet.preserved.as_deref()?.charts.iter().find(|kept| kept.id == chart.id && kept.is_open_document())?;
    let before = kept.chart.anchor;
    if (Chart { id: 0, anchor: before, ..chart.clone() }) != kept.chart {
        return None;
    }
    let content = &kept.parts.iter().find(|part| part.name == kept.part)?.data;
    let root = crate::ods::parse_part(content).ok()?;
    let object = root.child("office:body")?.child("office:chart")?.child("chart:chart")?;
    if let Some(pivot) = object.attr("loext:data-pilot-source").filter(|name| !name.is_empty())
        && !wb.sheets.iter().any(|sheet| sheet.pivots.iter().any(|table| table.name == pivot))
    {
        return None;
    }
    let mut notify = Vec::new();
    for el in object.descendants() {
        for name in ["table:cell-range-address", "chart:values-cell-range-address", "chart:label-cell-address"] {
            if el.name != "chart:plot-area"
                && let Some(range) = el.attr(name).filter(|range| !range.is_empty())
            {
                notify.push(range.to_string());
            }
        }
    }
    let there = |range: &str| {
        // A cell of another file (`'file:///…'#$Sheet1.A1`) and one of the chart's own table are in no sheet of this one.
        range.contains('#')
            || range.starts_with("local-table.")
            || sheet_of(range).is_none_or(|name| wb.sheets.iter().any(|sheet| sheet.name == name))
    };
    if !notify.iter().flat_map(|ranges| addresses(ranges)).all(there) {
        return None;
    }
    let (wider, higher) = (f64::from(chart.anchor.width / before.width), f64::from(chart.anchor.height / before.height));
    let same = |factor: f64| !factor.is_finite() || (factor - 1.0).abs() < 0.002;
    let folder = kept.part.strip_suffix("content.xml")?;
    let mut files = ObjectFiles::new();
    for part in &kept.parts {
        let path = part.name.strip_prefix(folder)?.to_string();
        let data = if part.name == kept.part && !(same(wider) && same(higher)) {
            resized(std::str::from_utf8(content).ok()?, wider, higher).into_bytes().into()
        } else {
            Arc::clone(&part.data)
        };
        let media = if part.content_type.is_empty() && path.ends_with(".xml") { "text/xml".to_string() } else { part.content_type.clone() };
        files.push((path, media, data));
    }
    Some((files, notify))
}

/// The `content.xml` of a chart with each of its parts where it is in a chart `wider` times as wide and `higher` times as high.
fn resized(xml: &str, wider: f64, higher: f64) -> String {
    let mut out = String::with_capacity(xml.len() + 64);
    let mut rest = xml;
    while let Some((before, tag)) = rest.find('<').and_then(|at| rest.split_at_checked(at)) {
        out.push_str(before);
        // The table of the values and what is drawn on the chart come after its parts.
        if tag.starts_with("<table:table ") {
            rest = tag;
            break;
        }
        let (tag, after) = tag.split_at_checked(tag_end(tag)).unwrap_or((tag, ""));
        if tag.starts_with("<chart:") || tag.starts_with("<chartooo:") {
            out.push_str(&scaled(tag, wider, higher));
        } else {
            out.push_str(tag);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Where the tag `text` starts with ends: a `>` in the value of an attribute does not end it.
fn tag_end(text: &str) -> usize {
    let named = text.as_bytes().get(1).is_some_and(u8::is_ascii_alphabetic);
    let mut quote = None;
    for (at, c) in text.bytes().enumerate() {
        match (c, quote) {
            (b'>', None) => return at + 1,
            (b'"' | b'\'', None) if named => quote = Some(c),
            (c, Some(open)) if c == open => quote = None,
            _ => {}
        }
    }
    text.len()
}

fn scaled(tag: &str, wider: f64, higher: f64) -> String {
    let mut tag = tag.to_string();
    for (name, factor) in [(" svg:x=\"", wider), (" svg:y=\"", higher), (" svg:width=\"", wider), (" svg:height=\"", higher)] {
        let Some(from) = tag.find(name).map(|at| at + name.len()) else { continue };
        let Some(value) = tag.get(from..).and_then(|rest| rest.split('"').next()) else { continue };
        let number = value.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let Ok(size) = number.parse::<f64>() else { continue };
        let new = format!("{:.3}{}", size * factor, value.get(number.len()..).unwrap_or_default());
        tag.replace_range(from..from + value.len(), &new);
    }
    tag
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
    matches!(kind, ChartKind::Histogram | ChartKind::Pareto | ChartKind::Waterfall | ChartKind::Funnel)
}

/// Whether the series of a stock chart are the prices the file knows: the highest, the lowest and the last one, and the first
/// one before them.
fn of_prices(chart: &Chart) -> bool {
    chart.kind == ChartKind::Stock && matches!(chart.series.len(), 3 | 4)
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

/// The styles of a chart, one for each look.
struct Styles {
    xml: String,
    known: HashMap<String, String>,
    /// The properties of the font of its texts.
    font: String,
    /// The dashes its lines have, which are defined in the object's `styles.xml`.
    dashes: BTreeSet<&'static str>,
}

impl Styles {
    fn new(font: &str) -> Styles {
        let font = if font.is_empty() { String::new() } else { format!(" fo:font-family=\"{}\"", esc_attr(font)) };
        Styles { xml: String::new(), known: HashMap::new(), font, dashes: BTreeSet::new() }
    }

    /// The attribute that gives an element the style with these properties.
    fn add(&mut self, chart: &str, graphic: &str, text: &str) -> String {
        let mut body = String::new();
        if !chart.is_empty() {
            body.push_str(&format!("<style:chart-properties{chart}/>"));
        }
        if !graphic.is_empty() {
            body.push_str(&format!("<style:graphic-properties{graphic}/>"));
        }
        body.push_str(text);
        let name = match self.known.get(&body) {
            Some(name) => name.clone(),
            None => {
                let name = format!("ch{}", self.known.len() + 1);
                // The number format of the cells is used; a style of an axis has to name one all the same.
                let numbers = if chart.contains("chart:link-data-style-to-source") { " style:data-style-name=\"N0\"" } else { "" };
                self.xml.push_str(&format!("<style:style style:name=\"{name}\" style:family=\"chart\"{numbers}>{body}</style:style>"));
                self.known.insert(body, name.clone());
                name
            }
        };
        format!(" chart:style-name=\"{name}\"")
    }

    /// The properties of a text of `size` points.
    fn text(&self, size: u32, color: &str) -> String {
        format!(
            "<style:text-properties fo:color=\"{color}\"{font} fo:font-size=\"{size}pt\" style:font-size-asian=\"{size}pt\" style:font-size-complex=\"{size}pt\"/>",
            font = self.font
        )
    }

    /// A title turned by `angle` degrees, or nothing when there is none.
    fn title(&mut self, text: Option<&str>, size: u32, color: &str, angle: u32) -> String {
        let Some(title) = text.filter(|title| !title.is_empty()) else { return String::new() };
        let text = self.text(size, color);
        let style = self.add(&format!(" chart:auto-position=\"true\" style:rotation-angle=\"{angle}\""), "", &text);
        format!("<chart:title{style}><text:p>{}</text:p></chart:title>", inline_text(title))
    }

    /// The properties of a line of `width` points.
    fn line(&mut self, width: f32, color: &str, dash: Option<LineDash>) -> String {
        let dash = match dash.and_then(|dash| DASHES.iter().find(|(known, ..)| *known == dash)) {
            Some((_, name, ..)) => {
                self.dashes.insert(name);
                format!("\"dash\" draw:stroke-dash=\"{}\"", name.replace(' ', "_20_"))
            }
            None => "\"solid\"".to_string(),
        };
        format!(" draw:stroke={dash} svg:stroke-width=\"{:.3}cm\" svg:stroke-color=\"{color}\"", width * 2.54 / 72.0)
    }

    /// The object's `styles.xml`: the dashes.
    fn file(&self) -> String {
        let mut dashes = String::new();
        for (_, name, one, other, room) in DASHES.iter().filter(|(_, name, ..)| self.dashes.contains(name)) {
            let dots = |which: u32, [count, length]: [u32; 2]| match count {
                0 => String::new(),
                _ => format!(" draw:dots{which}=\"{count}\" draw:dots{which}-length=\"{length}%\""),
            };
            dashes.push_str(&format!(
                "<draw:stroke-dash draw:name=\"{}\" draw:display-name=\"{name}\" draw:style=\"rect\"{}{} draw:distance=\"{room}%\"/>",
                name.replace(' ', "_20_"),
                dots(1, *one),
                dots(2, *other)
            ));
        }
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-styles{ns} office:version=\"1.3\"><office:styles>{dashes}</office:styles></office:document-styles>",
            ns = super::namespaces()
        )
    }
}

/// What a chart shows, as the table of its object holds it: the categories, then a column for each list of values.
struct Data<'a> {
    wb: &'a Workbook,
    sheet: usize,
    /// Whether the values are the chart's own: it has no cells to show, and refers to the table itself.
    own: bool,
    columns: Vec<Column>,
    notify: Vec<String>,
}

#[derive(Default)]
struct Column {
    name: String,
    /// The cells the name and the values come from.
    name_from: String,
    from: String,
    values: Vec<Value>,
}

impl Data<'_> {
    /// Adds a column with what `formula` refers to, and gives the address the chart has for it. Text that reads as a number is
    /// one when `numeric`.
    fn column(&mut self, formula: &str, numeric: bool) -> String {
        let formula = formula.trim();
        let from = self.address(formula).unwrap_or_default();
        let mut values = if formula.starts_with('{') {
            let items = crate::chart::split_array_items(formula.trim_matches(|c| c == '{' || c == '}'));
            let value = |item: String| match item.parse::<f64>() {
                Ok(n) if numeric => Value::Number(n),
                _ if numeric => Value::Empty,
                _ => Value::Text(item.into()),
            };
            items.into_iter().map(value).collect()
        } else {
            crate::chart::ref_values(self.wb, self.sheet, formula).unwrap_or_default()
        };
        values.truncate(MAX_CACHED);
        let own = own_cells(self.columns.len(), values.len());
        if !from.is_empty() {
            self.notify.push(from.clone());
        }
        self.columns.push(Column { from: from.clone(), values, ..Column::default() });
        if self.own { own } else { from }
    }

    /// Names the last column, and gives the attribute that names its series.
    fn name(&mut self, name: Option<&str>) -> String {
        let Some(name) = name else { return String::new() };
        let from = if name.contains('!') { self.address(name) } else { None };
        let text = match &from {
            Some(_) => crate::chart::ref_values(self.wb, self.sheet, name).and_then(|v| Some(v.first()?.display())).unwrap_or_default(),
            None => crate::chart::literal_text(name).into_owned(),
        };
        let at = self.columns.len().saturating_sub(1);
        let attribute = match (&from, self.own) {
            (_, true) => format!(" chart:label-cell-address=\"local-table.${}$1\"", col_to_letters(at as u32)),
            (Some(from), false) => format!(" chart:label-cell-address=\"{}\"", esc_attr(from)),
            (None, false) => format!(" loext:label-string=\"{}\"", esc_attr(&format!("\"{text}\""))),
        };
        if let Some(from) = &from {
            self.notify.push(from.clone());
        }
        if let Some(column) = self.columns.last_mut() {
            column.name = text;
            column.name_from = from.unwrap_or_default();
        }
        attribute
    }

    /// The cells a formula refers to (`Sales!$B$2:$B$4`) as the file names them (`Sales.B2:Sales.B4`), one range after the
    /// other. `None` for a formula that refers to none.
    fn address(&self, formula: &str) -> Option<String> {
        let areas = self.wb.reference_areas(self.sheet, formula)?;
        let area = |(sheet, range): &(usize, RangeRef)| {
            let name = &self.wb.sheet(*sheet)?.name;
            let name = if gridcraft_core::sheet_needs_quotes(name) { format!("'{}'", name.replace('\'', "''")) } else { name.clone() };
            let (first, last) = (range.start.a1(), range.end.a1());
            Some(if first == last { format!("{name}.{first}") } else { format!("{name}.{first}:{name}.{last}") })
        };
        Some(areas.iter().map(area).collect::<Option<Vec<_>>>()?.join(" "))
    }

    /// The table, named as LibreOffice names it, with the cells each part was filled from.
    fn table(&self) -> String {
        let from = |address: &str| {
            if address.is_empty() { String::new() } else { format!("<draw:g><svg:desc>{}</svg:desc></draw:g>", craft_xml::esc(address)) }
        };
        let row = |cells: String| format!("<table:table-row>{cells}</table:table-row>");
        let names = self.columns.iter().enumerate().map(|(at, column)| match at {
            0 => cached(None, ""),
            _ => cached(Some(&Value::Text(column.name.as_str().into())), &from(&column.name_from)),
        });
        let height = self.columns.iter().map(|column| column.values.len()).max().unwrap_or(0);
        let values = (0..height).map(|at| {
            let start = |column: &Column| if at == 0 { from(&column.from) } else { String::new() };
            row(self.columns.iter().map(|column| cached(column.values.get(at), &start(column))).collect())
        });
        format!(
            "<table:table table:name=\"local-table\"><table:table-header-columns><table:table-column/></table:table-header-columns>\
             <table:table-columns>{columns}</table:table-columns><table:table-header-rows>{names}</table:table-header-rows>\
             <table:table-rows>{values}</table:table-rows></table:table>",
            columns = "<table:table-column/>".repeat(self.columns.len().saturating_sub(1)),
            names = row(names.collect()),
            values = values.collect::<String>(),
        )
    }
}

/// `count` cells of the column `at` of the chart's own table, below its name.
fn own_cells(at: usize, count: usize) -> String {
    let column = col_to_letters(at as u32);
    if count == 0 { String::new() } else { format!("local-table.${column}$2:.${column}${}", count + 1) }
}

/// The files of a chart written from the model, and the ranges it shows.
fn drawn(wb: &Workbook, sheet: usize, chart: &Chart, kinds: &[ChartKind]) -> (ObjectFiles, Vec<String>) {
    let plot = family(kinds.first().copied().unwrap_or(chart.kind));
    let ring = chart.kind == ChartKind::Doughnut;
    let prices = of_prices(chart);
    let class = if ring {
        "ring"
    } else if prices {
        "stock"
    } else {
        plot.class
    };
    let round = matches!(plot.class, "circle");
    let own = chart.series.iter().any(|series| series.values.trim_start().starts_with('{'));
    let mut styles = Styles::new(&wb.styles.get(StyleId::DEFAULT).font.name);
    let mut data = Data { wb, sheet, own, columns: Vec::new(), notify: Vec::new() };
    let label = styles.text(9, TEXT);

    // The categories of the x axis are the first series', for the kinds that share them.
    let by_place = matches!(plot.class, "scatter" | "bubble");
    let categories = if by_place { None } else { chart.series.iter().find_map(|s| s.categories.as_deref()) };
    let categories = data.column(categories.unwrap_or_default(), false);

    let curves = chart.series.iter().any(|series| series.smooth);
    // The file has the lowest price before the highest one.
    let mut order: Vec<usize> = (0..chart.series.len()).collect();
    if prices {
        let high = chart.series.len() - 3;
        order.swap(high, high + 1);
    }
    let mut series_xml = String::new();
    for (at, series) in order.into_iter().filter_map(|at| Some((at, chart.series.get(at)?))) {
        let family = family(kinds.get(at).copied().unwrap_or(chart.kind));
        let class = if ring { "circle" } else { family.class };
        let class_is_bar = class == "bar";
        let lines = matches!(class, "line" | "scatter" | "radar");
        let own_color = series.color.and_then(|color| color.resolve(&wb.theme));
        let rgb = own_color.unwrap_or_else(|| wb.theme.series_color(at));
        let color = hex(rgb);
        let mut props = String::new();
        if let Some(symbol) = family.symbol {
            props.push_str(&format!(" chart:symbol-type=\"{symbol}\""));
            if symbol != "none" {
                props.push_str(" chart:symbol-width=\"0.176cm\" chart:symbol-height=\"0.176cm\"");
            }
        }
        // LibreOffice draws all the lines of a chart as curves or none; which ones are is only for a reader of this file.
        if lines && !series.smooth && curves {
            props.push_str(" chart:interpolation=\"linear\"");
        }
        props.push_str(" chart:link-data-style-to-source=\"true\"");
        if chart.data_labels {
            props.push_str(" chart:data-label-number=\"value\"");
        }
        let graphic = match class {
            // The colours of the slices are theirs.
            "circle" if own_color.is_none() => String::new(),
            // A scatter chart without lines has the marks alone.
            "scatter" if family.symbol != Some("none") => {
                format!(" draw:stroke=\"none\" svg:stroke-color=\"{color}\" draw:fill=\"solid\" draw:fill-color=\"{color}\"")
            }
            _ if lines => format!("{} draw:fill=\"solid\" draw:fill-color=\"{color}\"", styles.line(1.5, &color, None)),
            _ => format!(" draw:stroke=\"none\" draw:fill=\"solid\" draw:fill-color=\"{color}\""),
        };
        let on_bars = styles.text(9, if family.stacked && class_is_bar { readable_on(rgb) } else { TEXT });
        let style = if prices { String::new() } else { styles.add(&props, &graphic, &on_bars) };
        // The values of a bubble are its sizes, and its domains are its y values and then its x values; the
        // domain of a scatter series is its x values.
        let mut domains = String::new();
        let mut domain = |data: &mut Data, formula: &str| {
            let address = data.column(formula, true);
            domains.push_str(&format!("<chart:domain table:cell-range-address=\"{}\"/>", esc_attr(&address)));
        };
        if family.class == "bubble" {
            domain(&mut data, &series.values);
        }
        if by_place && let Some(x) = series.categories.as_deref() {
            domain(&mut data, x);
        }
        let values = if family.class == "bubble" { series.bubble_sizes.as_deref().unwrap_or(&series.values) } else { &series.values };
        let address = data.column(values, true);
        let count = data.columns.last().map_or(0, |column| column.values.len());
        let name = data.name(series.name.as_deref());
        let class = if prices { String::new() } else { format!(" chart:class=\"chart:{class}\"") };
        let axis = if series.secondary { " chart:attached-axis=\"secondary-y\"" } else { " chart:attached-axis=\"primary-y\"" };
        let trends: String = series.trendlines.iter().map(|line| trendline(&mut styles, line, &color, wb)).collect();
        let shape = if round {
            Shape::Slices
        } else if lines {
            Shape::Marks
        } else {
            Shape::Filled { labels_inside: family.stacked && class_is_bar }
        };
        let points = points(&mut styles, wb, series, &Points { count, shape, labels: chart.data_labels, own_color });
        series_xml.push_str(&format!(
            "<chart:series{style}{class} chart:values-cell-range-address=\"{}\"{name}{axis}>{domains}{trends}{points}</chart:series>",
            esc_attr(&address)
        ));
    }
    if prices {
        let line = styles.line(1.0, PRICES, None);
        let gain = styles.add("", &format!("{line} draw:fill=\"solid\" draw:fill-color=\"#ffffff\""), "");
        let loss = styles.add("", &format!("{line} draw:fill=\"solid\" draw:fill-color=\"{PRICES}\""), "");
        let range = styles.add("", &line, "");
        series_xml.push_str(&format!("<chart:stock-gain-marker{gain}/><chart:stock-loss-marker{loss}/><chart:stock-range-line{range}/>"));
    }

    let area = styles.add("", &format!("{} draw:fill=\"solid\" draw:fill-color=\"#ffffff\"", styles_line(GRID)), "");
    // A chart of one series that states no title has its name.
    let name = data.columns.last().map(|column| column.name.as_str()).filter(|_| chart.series.len() == 1);
    let title = styles.title(chart.title.as_deref().or(name), 14, TITLE, 0);
    let axes = axes(&mut styles, chart, &plot, class, &label, &categories);
    let plot_style = styles.add(&plot_props(chart, &plot, curves, prices), "", "");
    let wall = styles.add("", " draw:stroke=\"none\" draw:fill=\"none\"", "");
    let floor = styles.add("", " draw:stroke=\"none\" draw:fill-color=\"#d9d9d9\"", "");
    let legend = legend(&mut styles, chart.legend, &label);
    let table = chart.data_table.as_ref().map(|table| data_table(&mut styles, table, &label)).unwrap_or_default();
    let content = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content{ns} office:version=\"1.3\">\
         <office:automatic-styles><number:number-style style:name=\"N0\"><number:number number:min-integer-digits=\"1\"/></number:number-style>{autos}</office:automatic-styles>\
         <office:body><office:chart><chart:chart{size} xlink:href=\"{from}\" xlink:type=\"simple\" chart:class=\"chart:{class}\"{area}>{title}{legend}{table}\
         <chart:plot-area{plot_style}>{axes}{series_xml}<chart:wall{wall}/><chart:floor{floor}/></chart:plot-area>\
         {values}</chart:chart></office:chart></office:body></office:document-content>",
        ns = super::namespaces(),
        autos = styles.xml,
        size = format_args!(
            " svg:width=\"{:.4}in\" svg:height=\"{:.4}in\"",
            f64::from(chart.anchor.width) / 96.0,
            f64::from(chart.anchor.height) / 96.0
        ),
        // The values come from the sheet the chart is in, or from the chart itself.
        from = if own { "." } else { ".." },
        values = data.table(),
    );
    let xml = "text/xml".to_string();
    let files = vec![
        ("content.xml".to_string(), xml.clone(), content.into_bytes().into()),
        ("styles.xml".to_string(), xml, styles.file().into_bytes().into()),
    ];
    (files, data.notify)
}

/// What the points of a series are drawn as.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// The slices of a pie or of a ring.
    Slices,
    /// The marks of a line.
    Marks,
    /// Bars, bubbles and areas, with the labels of the bars inside them or not.
    Filled { labels_inside: bool },
}

/// What the points of a series have in common.
struct Points {
    count: usize,
    shape: Shape,
    labels: bool,
    /// The colour the series states.
    own_color: Option<[u8; 3]>,
}

/// The points of a series: every slice of a round chart, and in the others those with a colour of their own.
fn points(styles: &mut Styles, wb: &Workbook, series: &Series, of: &Points) -> String {
    // `None` is a point that is not drawn.
    let own: BTreeMap<usize, Option<[u8; 3]>> =
        series.points.iter().map(|(at, color)| (*at as usize, color.resolve(&wb.theme))).filter(|(at, _)| *at < of.count).collect();
    let mut point = |color: Option<[u8; 3]>, line: &str, label_on: bool| {
        let fill = match color {
            Some(color) => format!("{line} draw:fill=\"solid\" draw:fill-color=\"{}\"", hex(color)),
            None => " draw:stroke=\"none\" draw:fill=\"none\"".to_string(),
        };
        let label = if of.labels && label_on { styles.text(9, color.map_or(TEXT, readable_on)) } else { String::new() };
        format!("<chart:data-point{}/>", styles.add("", &fill, &label))
    };
    if of.shape == Shape::Slices {
        let border = " draw:stroke=\"solid\" svg:stroke-width=\"0.053cm\" svg:stroke-color=\"#ffffff\"";
        // The first slice has the colour of the series, if that has one.
        let automatic = |at: usize| of.own_color.filter(|_| at == 0).unwrap_or_else(|| wb.theme.series_color(at));
        return (0..of.count.min(MAX_SLICES)).map(|at| point(own.get(&at).copied().unwrap_or_else(|| Some(automatic(at))), border, true)).collect();
    }
    let plain = |points: usize| if points == 0 { String::new() } else { format!("<chart:data-point chart:repeated=\"{points}\"/>") };
    let mut xml = String::new();
    let mut from = 0;
    for (at, color) in own {
        let line = match (of.shape, color) {
            (Shape::Marks, Some(color)) => format!(" svg:stroke-color=\"{}\"", hex(color)),
            _ => String::new(),
        };
        xml.push_str(&plain(at - from));
        xml.push_str(&point(color, &line, of.shape == Shape::Filled { labels_inside: true }));
        from = at + 1;
    }
    xml + &plain(of.count - from)
}

/// The axes of a chart with their names and its grid.
fn axes(styles: &mut Styles, chart: &Chart, plot: &Family, class: &str, label: &str, categories: &str) -> String {
    // Names that run up and down: those of the values, and in a chart of bars those of the categories.
    let (across, up) = if plot.vertical { (90, 0) } else { (0, 90) };
    let x_title = styles.title(chart.x_title.as_deref(), 10, TEXT, across);
    let y_title = styles.title(chart.y_title.as_deref(), 10, TEXT, up);
    // Round charts go against the clock unless the axis they go along is reversed, and the first ring is the inner one unless
    // the other axis is.
    let clockwise = !chart.plotted.counterclockwise;
    let (x_reversed, y_reversed) = match class {
        "circle" => (false, clockwise),
        "ring" => (chart.plotted.first_in_front, clockwise),
        "radar" => (clockwise, false),
        _ => (false, false),
    };
    let axis = |reversed: bool| {
        format!(
            " chart:display-label=\"true\" chart:logarithmic=\"false\" chart:reverse-direction=\"{reversed}\" chart:link-data-style-to-source=\"true\""
        )
    };
    let (x_props, y_props) = (axis(x_reversed), axis(y_reversed));
    let x_style = styles.add(&format!("{x_props} text:line-break=\"true\" chart:label-arrangement=\"side-by-side\""), &styles_line(AXIS), label);
    let overlap = if plot.stacked { " chart:overlap=\"100\"" } else { "" };
    let y_line = if class == "radar" { styles_line(AXIS) } else { " draw:stroke=\"none\"".to_string() };
    let y_style = styles.add(&format!("{y_props} chart:gap-width=\"150\"{overlap}"), &y_line, label);
    let grid = if chart.gridlines { format!("<chart:grid{} chart:class=\"major\"/>", styles.add("", &styles_line(GRID), "")) } else { String::new() };
    let categories =
        if categories.is_empty() { String::new() } else { format!("<chart:categories table:cell-range-address=\"{}\"/>", esc_attr(categories)) };
    let mut axes = format!(
        "<chart:axis chart:dimension=\"x\" chart:name=\"primary-x\"{x_style}>{x_title}{categories}</chart:axis>\
         <chart:axis chart:dimension=\"y\" chart:name=\"primary-y\"{y_style}>{y_title}{grid}</chart:axis>"
    );
    if chart.series.iter().any(|series| series.secondary) {
        axes.push_str(&format!("<chart:axis chart:dimension=\"y\" chart:name=\"secondary-y\"{y_style}/>"));
    }
    axes
}

/// The properties of the plot area: how the series are put together, and what empty and hidden cells are.
fn plot_props(chart: &Chart, plot: &Family, curves: bool, prices: bool) -> String {
    let blanks = match chart.plotted.blanks {
        SparklineEmpty::Gap => "leave-gap",
        SparklineEmpty::Zero => "use-zero",
        SparklineEmpty::Span => "ignore",
    };
    let mut props = format!(
        " chart:include-hidden-cells=\"{}\" chart:treat-empty-cells=\"{blanks}\" chart:auto-position=\"true\" chart:auto-size=\"true\"",
        chart.plotted.hidden
    );
    for (is, prop) in [
        (plot.stacked, " chart:stacked=\"true\""),
        (plot.percent, " chart:percentage=\"true\""),
        (plot.vertical, " chart:vertical=\"true\""),
        (curves, " chart:interpolation=\"cubic-spline\""),
        (prices && chart.series.len() == 4, " chart:japanese-candle-stick=\"true\""),
    ] {
        if is {
            props.push_str(prop);
        }
    }
    if plot.class == "circle" {
        props.push_str(&format!(" chart:angle-offset=\"{}\"", (450 - u32::from(chart.first_slice_angle % 360)) % 360));
    }
    props
}

/// The properties of the thin lines of a chart: its border, its axes and its grid.
fn styles_line(color: &str) -> String {
    format!(" draw:stroke=\"solid\" svg:stroke-width=\"0.026cm\" svg:stroke-color=\"{color}\"")
}

/// The colour of a text that is read on `fill`.
fn readable_on([r, g, b]: [u8; 3]) -> &'static str {
    let light = 0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b);
    if light < 150.0 { "#ffffff" } else { TITLE }
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn legend(styles: &mut Styles, at: LegendPos, label: &str) -> String {
    let (at, runs) = match at {
        LegendPos::None => return String::new(),
        LegendPos::Bottom => ("bottom", "wide"),
        LegendPos::Top => ("top", "wide"),
        LegendPos::Left => ("start", "high"),
        LegendPos::Right => ("end", "high"),
    };
    let style = styles.add(" chart:auto-position=\"true\"", " draw:stroke=\"none\" draw:fill=\"none\"", label);
    format!("<chart:legend chart:legend-position=\"{at}\" style:legend-expansion=\"{runs}\"{style}/>")
}

/// The table with the values under the chart, which only LibreOffice has an element for.
fn data_table(styles: &mut Styles, table: &ChartDataTable, label: &str) -> String {
    let props = format!(
        " loext:show-horizontal-border=\"{}\" loext:show-vertical-border=\"{}\" loext:show-outline=\"{}\" loext:show-keys=\"{}\"",
        table.horizontal_border, table.vertical_border, table.outline, table.show_keys
    );
    format!("<loext:data-table{}/>", styles.add(&props, &styles_line(GRID), label))
}

/// A trendline of a series drawn in `color`.
fn trendline(styles: &mut Styles, line: &Trendline, color: &str, wb: &Workbook) -> String {
    let (kind, more) = match line.kind {
        TrendlineKind::Linear => ("linear", String::new()),
        TrendlineKind::Exponential => ("exponential", String::new()),
        TrendlineKind::Logarithmic => ("logarithmic", String::new()),
        TrendlineKind::Power => ("power", String::new()),
        TrendlineKind::Polynomial(degree) => ("polynomial", format!(" chart:regression-max-degree=\"{degree}\"")),
        TrendlineKind::MovingAverage(period) => ("moving-average", format!(" chart:regression-period=\"{period}\"")),
    };
    let mut props = format!(" chart:regression-type=\"{kind}\"{more}");
    if let Some(name) = &line.name {
        props.push_str(&format!(" chart:regression-name=\"{}\"", esc_attr(name)));
    }
    if line.forward > 0.0 {
        props.push_str(&format!(" loext:regression-extrapolate-forward=\"{}\"", line.forward));
    }
    if line.backward > 0.0 {
        props.push_str(&format!(" loext:regression-extrapolate-backward=\"{}\"", line.backward));
    }
    if let Some(at) = line.intercept.filter(|at| at.is_finite()) {
        props.push_str(&format!(" chart:regression-force-intercept=\"true\" chart:regression-intercept-value=\"{at}\""));
    }
    let color = line.color.and_then(|color| color.resolve(&wb.theme)).map_or_else(|| color.to_string(), hex);
    // One that states no dash is drawn with the short dots of Excel.
    let graphic = styles.line(line.width.filter(|w| w.is_finite()).unwrap_or(1.5), &color, Some(line.dash.unwrap_or(LineDash::SysDot)));
    let style = styles.add(&props, &graphic, "");
    let equation = if line.display_equation || line.display_r_squared {
        let text = styles.text(9, TEXT);
        let style = styles.add("", "", &text);
        format!("<chart:equation chart:display-equation=\"{}\" chart:display-r-square=\"{}\"{style}/>", line.display_equation, line.display_r_squared)
    } else {
        String::new()
    };
    format!("<chart:regression-curve{style}>{equation}</chart:regression-curve>")
}

/// One cell of the chart's table: its value and type, and the cells it was filled from.
fn cached(value: Option<&Value>, from: &str) -> String {
    match value {
        Some(Value::Number(n)) if n.is_finite() => {
            format!("<table:table-cell office:value-type=\"float\" office:value=\"{n}\"><text:p>{n}</text:p>{from}</table:table-cell>")
        }
        Some(Value::Text(t)) => {
            format!("<table:table-cell office:value-type=\"string\"><text:p>{}</text:p>{from}</table:table-cell>", inline_text(t))
        }
        Some(Value::Bool(b)) => {
            let word = if *b { "TRUE" } else { "FALSE" };
            format!("<table:table-cell office:value-type=\"boolean\" office:boolean-value=\"{b}\"><text:p>{word}</text:p>{from}</table:table-cell>")
        }
        _ => format!("<table:table-cell><text:p/>{from}</table:table-cell>"),
    }
}
