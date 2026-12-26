//! Charts of OpenDocument spreadsheets: one that nobody changed goes back as the file had it, and any other is written with
//! everything the model has of it.

use std::sync::Arc;

use gridcraft_core::{CellRef, Value};
use gridcraft_model::{
    Chart, ChartDataTable, ChartKind, Color, LineDash, PivotTable, Series, Sheet, SparklineEmpty, Theme, Trendline, TrendlineKind, Workbook,
};

use super::ods_objects_tests::{at, chart, data_sheet, namespaces, package, series, workbook};
use crate::{read_ods, write_ods};

/// The bytes of an entry of a package.
fn entry(bytes: &[u8], name: &str) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a ZIP package");
    let mut out = Vec::new();
    zip.by_name(name).ok()?.read_to_end(&mut out).expect("the entry is read");
    Some(out)
}

/// The `content.xml` of the only chart object of a package.
pub(super) fn content_of(bytes: &[u8]) -> String {
    String::from_utf8(entry(bytes, "Object 1/content.xml").expect("the chart has a content")).expect("text")
}

/// The content of a chart object whose styles are `styles` and whose `chart:chart` holds `body`.
pub(super) fn object(class: &str, styles: &str, body: &str) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content{ns} office:version=\"1.3\"><office:automatic-styles>{styles}</office:automatic-styles>\
         <office:body><office:chart><chart:chart svg:width=\"8cm\" svg:height=\"7cm\" chart:class=\"chart:{class}\">{body}</chart:chart></office:chart></office:body>\
         </office:document-content>",
        ns = namespaces()
    )
    .into_bytes()
}

/// A spreadsheet with one sheet of numbers, `Sheet1`, and a chart object in its cell F1.
pub(super) fn file_with(object: Vec<u8>, more: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let number = |n: u32| format!("<table:table-cell office:value-type=\"float\" office:value=\"{n}\"><text:p>{n}</text:p></table:table-cell>");
    let text = |t: &str| format!("<table:table-cell office:value-type=\"string\"><text:p>{t}</text:p></table:table-cell>");
    let frame = "<table:table-cell/><table:table-cell><draw:frame svg:x=\"0.1in\" svg:y=\"0.1in\" svg:width=\"8cm\" svg:height=\"7cm\">\
                 <draw:object xlink:href=\"./Object 7\"/></draw:frame></table:table-cell>";
    let mut rows = format!("<table:table-row>{}{}{}{}{frame}</table:table-row>", text("Month"), text("North"), text("South"), text("West"));
    for (name, at) in [("Jan", 1), ("Feb", 2), ("Mar", 3)] {
        rows.push_str(&format!("<table:table-row>{}{}{}{}</table:table-row>", text(name), number(10 * at), number(20 + at), number(30 - at)));
    }
    let mut parts = vec![("Object 7/content.xml", object)];
    parts.extend(more.iter().cloned());
    package(&format!("<table:table table:name=\"Sheet1\">{rows}</table:table>"), &parts)
}

/// A chart with things no model has: a fill of its wall, the font and the place of its title.
fn decorated() -> Vec<u8> {
    let styles = "<style:style style:name=\"ch1\" style:family=\"chart\"><style:graphic-properties draw:fill=\"solid\" draw:fill-color=\"#ffeecc\"/>\
                  <style:text-properties fo:font-family=\"Gentium\" fo:font-size=\"17pt\"/></style:style>";
    let body = "<chart:title svg:x=\"2cm\" svg:y=\"0.5cm\" chart:style-name=\"ch1\"><text:p>A > B</text:p></chart:title>\
                <chart:legend chart:legend-position=\"end\" svg:x=\"6.5cm\" svg:y=\"3cm\"/>\
                <chart:plot-area svg:x=\"1cm\" svg:y=\"2cm\" svg:width=\"5cm\" svg:height=\"4cm\">\
                <chart:axis chart:dimension=\"x\" chart:name=\"primary-x\"><chart:categories table:cell-range-address=\"Sheet1.A2:Sheet1.A4\"/></chart:axis>\
                <chart:axis chart:dimension=\"y\" chart:name=\"primary-y\"/>\
                <chart:series chart:values-cell-range-address=\"Sheet1.B2:Sheet1.B4\" chart:label-cell-address=\"Sheet1.B1\" chart:class=\"chart:bar\"/>\
                <chart:series chart:values-cell-range-address=\"Sheet1.C2:Sheet1.C4\" chart:label-cell-address=\"Sheet1.C1\" chart:class=\"chart:bar\"/>\
                <chart:wall chart:style-name=\"ch1\"/></chart:plot-area>\
                <table:table table:name=\"local-table\"><table:table-rows><table:table-row><table:table-cell><text:p svg:x=\"1cm\"/></table:table-cell>\
                </table:table-row></table:table-rows></table:table>";
    object("bar", styles, body)
}

fn read(bytes: &[u8]) -> Workbook {
    let (wb, report) = read_ods(bytes).expect("the file reads");
    assert!(report.warnings.is_empty(), "nothing is left out: {:?}", report.warnings);
    wb
}

#[test]
fn a_chart_nobody_changed_is_written_as_the_file_had_it() {
    let picture = vec![7u8; 300];
    let more = [("Object 7/styles.xml", b"<office:document-styles/>".to_vec()), ("Object 7/Pictures/1.png", picture.clone())];
    let bytes = file_with(decorated(), &more);
    let mut wb = read(&bytes);
    let written = write_ods(&wb).expect("written");
    assert_eq!(content_of(&written).as_bytes(), decorated(), "the content is the file's own, byte for byte");
    assert_eq!(entry(&written, "Object 1/styles.xml").as_deref(), Some(b"<office:document-styles/>".as_slice()));
    assert_eq!(entry(&written, "Object 1/Pictures/1.png"), Some(picture), "with the pictures it uses");
    let sheet = String::from_utf8(entry(&written, "content.xml").unwrap()).unwrap();
    assert!(
        sheet.contains("draw:notify-on-update-of-ranges=\"Sheet1.A2:Sheet1.A4 Sheet1.B2:Sheet1.B4 Sheet1.B1 Sheet1.C2:Sheet1.C4 Sheet1.C1\""),
        "the frame names the cells the chart follows"
    );

    // Another place, and other numbers in its cells, are no change of the chart.
    let sheet = wb.sheet_mut(0).unwrap();
    sheet.charts[0].anchor.cell = at("H9");
    sheet.set_value(at("B2"), Value::Number(99.0));
    let moved = write_ods(&wb).expect("written");
    assert_eq!(content_of(&moved).as_bytes(), decorated());
    assert_eq!(read(&moved).sheets[0].charts[0].anchor.cell, at("H9"));

    // Read and written again it is still the same.
    let again = write_ods(&read(&moved)).expect("written");
    assert_eq!(content_of(&again).as_bytes(), decorated());
}

#[test]
fn a_chart_of_another_size_has_its_parts_at_their_places() {
    let mut wb = read(&file_with(decorated(), &[]));
    let anchor = &mut wb.sheet_mut(0).unwrap().charts[0].anchor;
    anchor.width *= 2.0;
    anchor.height *= 0.5;
    let content = content_of(&write_ods(&wb).expect("written"));
    for part in [
        "<chart:chart svg:width=\"16.000cm\" svg:height=\"3.500cm\"",
        "<chart:title svg:x=\"4.000cm\" svg:y=\"0.250cm\" chart:style-name=\"ch1\"><text:p>A > B</text:p>",
        "<chart:plot-area svg:x=\"2.000cm\" svg:y=\"1.000cm\" svg:width=\"10.000cm\" svg:height=\"2.000cm\"",
        "fo:font-size=\"17pt\"",
        // The table of its values has no places.
        "<text:p svg:x=\"1cm\"/>",
    ] {
        assert!(content.contains(part), "{part} is in {content}");
    }
}

#[test]
fn a_chart_that_was_changed_is_written_anew() {
    let mut wb = read(&file_with(decorated(), &[]));
    wb.sheet_mut(0).unwrap().charts[0].title = Some("Another title".into());
    let content = content_of(&write_ods(&wb).expect("written"));
    assert!(content.contains("Another title") && !content.contains("Gentium"), "{content}");
}

#[test]
fn a_chart_of_a_sheet_that_has_another_name_or_is_gone_is_written_anew() {
    // The chart is in a sheet of its own, and shows another one.
    let mut wb = read(&file_with(decorated(), &[]));
    let chart = wb.sheets[0].charts[0].clone();
    let preserved = wb.sheets[0].preserved.clone();
    wb.sheet_mut(0).unwrap().charts.clear();
    wb.sheet_mut(0).unwrap().preserved = None;
    let mut page = Sheet::new("Page");
    page.charts.push(chart);
    page.preserved = preserved;
    wb.sheets.push(Arc::new(page));
    assert_eq!(content_of(&write_ods(&wb).expect("written")).as_bytes(), decorated(), "as long as the cells are where they were");

    let mut renamed = wb.clone();
    renamed.sheet_mut(0).unwrap().name = "Figures".into();
    for series in &mut renamed.sheet_mut(1).unwrap().charts[0].series {
        series.values = series.values.replace("Sheet1", "Figures");
    }
    let content = content_of(&write_ods(&renamed).expect("written"));
    assert!(content.contains("Figures.B2:Figures.B4") && !content.contains("Sheet1.B2"), "{content}");

    wb.sheets.remove(0);
    let content = content_of(&write_ods(&wb).expect("written"));
    assert!(!content.contains("Gentium"), "a chart whose sheet is gone names no cells of it: {content}");
}

#[test]
fn a_chart_of_a_pivottable_is_kept_as_long_as_the_table_is_there() {
    // LibreOffice names the values of such a chart `PT@…`, which are no cells: they are in the table of the chart.
    let object = |table: &str| {
        let body = "<chart:plot-area><chart:axis chart:dimension=\"x\"><chart:categories table:cell-range-address=\"PT@categories\"/></chart:axis>\
                    <chart:axis chart:dimension=\"y\"/>\
                    <chart:series chart:values-cell-range-address=\"PT@data 0\" chart:label-cell-address=\"PT@label 0\" chart:class=\"chart:bar\"/></chart:plot-area>\
                    <table:table table:name=\"local-table\"><table:table-header-rows><table:table-row><table:table-cell/>\
                    <table:table-cell office:value-type=\"string\"><text:p>Total</text:p><draw:g><svg:desc>PT@label 0</svg:desc></draw:g></table:table-cell></table:table-row>\
                    </table:table-header-rows><table:table-rows>\
                    <table:table-row><table:table-cell office:value-type=\"string\"><text:p>Ann</text:p><draw:g><svg:desc>PT@categories</svg:desc></draw:g></table:table-cell>\
                    <table:table-cell office:value-type=\"float\" office:value=\"5\"><text:p>5</text:p><draw:g><svg:desc>PT@data 0</svg:desc></draw:g></table:table-cell></table:table-row>\
                    <table:table-row><table:table-cell office:value-type=\"string\"><text:p>Ben</text:p></table:table-cell>\
                    <table:table-cell office:value-type=\"float\" office:value=\"8\"><text:p>8</text:p></table:table-cell></table:table-row>\
                    </table:table-rows></table:table>";
        let plain = String::from_utf8(object("bar", "", body)).unwrap();
        plain.replace("chart:class=\"chart:bar\">", &format!("chart:class=\"chart:bar\" loext:data-pilot-source=\"{table}\">")).into_bytes()
    };
    let mut wb = read(&file_with(object("Sales"), &[]));
    let chart = &wb.sheets[0].charts[0];
    assert_eq!(chart.series.len(), 1);
    assert_eq!((chart.series[0].name.as_deref(), chart.series[0].categories.as_deref()), (Some("Total"), Some("{\"Ann\",\"Ben\"}")));
    assert_eq!(chart.series[0].values, "{5,8}", "the numbers the file has are shown");

    let written = content_of(&write_ods(&wb).expect("written"));
    assert!(!written.contains("PT@"), "without its table the chart has values of its own: {written}");
    assert!(written.contains("local-table.$B$2:.$B$3") && written.contains("<text:p>Ben</text:p>"), "{written}");
    let back = read(&write_ods(&wb).expect("written"));
    assert_eq!(back.sheets[0].charts[0].series[0].values, "{5,8}", "and they are read back");

    wb.sheet_mut(0).unwrap().pivots.push(PivotTable { name: "Sales".into(), ..Default::default() });
    let written = content_of(&write_ods(&wb).expect("written"));
    assert!(written.contains("loext:data-pilot-source=\"Sales\"") && written.contains("PT@data 0"), "with it, it is the file's own: {written}");
}

/// What a chart is, but for its id, its place and the part it came from.
fn shown(chart: &Chart) -> Chart {
    Chart { id: 0, anchor: Default::default(), ..chart.clone() }
}

/// The file states which axes have a line: the categories have one, and the values of numbers beside numbers and of a round chart.
fn lines_stated(chart: &mut Chart) {
    if matches!(chart.kind, ChartKind::Pie | ChartKind::Doughnut) {
        return;
    }
    if chart.kind != ChartKind::Radar {
        chart.axes.x.line.get_or_insert(true);
    }
    chart.axes.y.line.get_or_insert(matches!(chart.kind, ChartKind::Scatter | ChartKind::Radar));
    if chart.series.iter().any(|series| series.secondary) {
        chart.axes.y2.line.get_or_insert(false);
    }
}

/// `charts` as a file gives them back.
fn back(charts: Vec<Chart>) -> Vec<Chart> {
    let mut sheet = data_sheet("Data");
    sheet.charts = charts;
    let wb = workbook(vec![sheet]);
    let bytes = write_ods(&wb).expect("written");
    read(&bytes).sheets[0].charts.clone()
}

fn plan() -> Series {
    series("Data!$B$1", "Data!$A$2:$A$4", "Data!$B$2:$B$4")
}

fn actual() -> Series {
    series("Data!$C$1", "Data!$A$2:$A$4", "Data!$C$2:$C$4")
}

#[test]
fn the_parts_of_a_chart_read_back_as_written() {
    let red = Color::rgb(0xC0, 0x10, 0x20);
    let mut trends = chart(1, ChartKind::ColumnClustered, "A6", Some("Trends"), vec![plan(), actual()]);
    let trend = |kind| Trendline { kind, ..Trendline::default() };
    trends.series[0].trendlines = vec![
        Trendline { forward: 2.0, backward: 0.5, display_equation: true, display_r_squared: true, ..trend(TrendlineKind::Linear) },
        Trendline { intercept: Some(3.5), color: Some(red), width: Some(2.25), dash: Some(LineDash::LgDash), ..trend(TrendlineKind::Polynomial(3)) },
        Trendline { name: Some("Smoothed & short".into()), dash: Some(LineDash::DashDot), ..trend(TrendlineKind::MovingAverage(2)) },
    ];
    trends.series[1].trendlines = vec![trend(TrendlineKind::Exponential), trend(TrendlineKind::Logarithmic), trend(TrendlineKind::Power)];
    trends.data_table = Some(ChartDataTable { show_keys: true, horizontal_border: false, vertical_border: true, outline: false });
    trends.plotted.hidden = true;
    trends.plotted.blanks = SparklineEmpty::Zero;

    let mut lines = chart(2, ChartKind::Line, "F6", None, vec![plan(), actual()]);
    lines.series[1].smooth = true;
    lines.series[0].points = vec![(1, red)];
    lines.series[1].secondary = true;
    lines.plotted.blanks = SparklineEmpty::Span;
    lines.gridlines = false;

    let mut pie = chart(3, ChartKind::Pie, "K6", None, vec![plan()]);
    pie.first_slice_angle = 40;
    // A slice of a gauge that is not drawn is one too.
    pie.series[0].points = vec![(0, Color::rgb(1, 2, 3)), (1, Color::Auto), (2, red)];
    let mut other_way = pie.clone();
    other_way.plotted.counterclockwise = true;
    // No title at all: without one it shows the name of its series.
    other_way.title = Some(String::new());

    let mut ring = chart(4, ChartKind::Doughnut, "A30", Some("Rings"), vec![plan(), actual()]);
    ring.hole_size = 33;
    ring.plotted.first_in_front = true;
    let mut radar = chart(5, ChartKind::Radar, "F30", Some("Radar"), vec![plan(), actual()]);
    radar.plotted.counterclockwise = true;
    let mut bars = chart(6, ChartKind::BarStacked100, "K30", Some("Bars"), vec![plan(), actual()]);
    bars.series[1].points = vec![(0, red), (2, Color::Auto)];
    let marks = chart(7, ChartKind::Scatter, "A50", Some("Marks"), vec![series("a, b", "Data!$B$2:$B$4", "Data!$C$2:$C$4")]);
    let mut own = chart(8, ChartKind::ColumnClustered, "F50", Some("Own"), vec![plan(), actual()]);
    own.series[0] = series("Mine", "{\"x\",\"y, z\"}", "{1,2.5}");
    own.series[1] = series("Theirs", "{\"x\",\"y, z\"}", "{4,-3}");

    let all = [trends, lines, pie, other_way, ring, radar, bars, marks, own];
    for (read, written) in back(all.to_vec()).iter().zip(&all) {
        let mut written = shown(written);
        for line in written.series.iter_mut().flat_map(|series| &mut series.trendlines) {
            // The file states how a line is drawn, and these are the defaults of the window.
            line.width.get_or_insert(1.5);
            line.dash.get_or_insert(LineDash::SysDot);
        }
        lines_stated(&mut written);
        let mut read = shown(read);
        for (line, was) in read.series.iter_mut().zip(&written.series).flat_map(|(a, b)| a.trendlines.iter_mut().zip(&b.trendlines)) {
            assert!((line.width.unwrap() - was.width.unwrap()).abs() < 0.02, "{:?} is as wide as {:?}", line, was);
            line.width = was.width;
            // A trendline is drawn in the colour of its series, which the file states.
            if was.color.is_none() {
                assert!(line.color.is_some());
                line.color = None;
            }
        }
        assert_eq!(format!("{read:#?}"), format!("{written:#?}"));
    }
}

#[test]
fn prices_read_back_in_the_order_of_the_window() {
    let column = |letter: char| series(&format!("Data!${letter}$1"), "Data!$A$2:$A$4", &format!("Data!${letter}$2:${letter}$4"));
    let three = chart(1, ChartKind::Stock, "A6", Some("High, low, close"), vec![column('B'), column('C'), column('D')]);
    let mut four = three.clone();
    four.series.insert(0, column('E'));
    for (read, written) in back(vec![three.clone(), four.clone()]).iter().zip([three, four]) {
        let mut written = shown(&written);
        lines_stated(&mut written);
        assert_eq!(shown(read), written);
    }
}

/// The series of a chart as LibreOffice's templates make it.
fn made(class: &str, plot: &str, series: &[(&str, &str, &str)]) -> Chart {
    let mut styles = format!("<style:style style:name=\"plot\" style:family=\"chart\"><style:chart-properties{plot}/></style:style>");
    let mut body = String::from(
        "<chart:plot-area chart:style-name=\"plot\"><chart:axis chart:dimension=\"x\"><chart:categories table:cell-range-address=\"Sheet1.A2:Sheet1.A4\"/></chart:axis>\
         <chart:axis chart:dimension=\"y\"/>",
    );
    for (at, (column, style, inside)) in series.iter().enumerate() {
        styles.push_str(&format!("<style:style style:name=\"s{at}\" style:family=\"chart\">{style}</style:style>"));
        body.push_str(&format!(
            "<chart:series chart:style-name=\"s{at}\" chart:values-cell-range-address=\"Sheet1.{column}2:Sheet1.{column}4\" \
             chart:label-cell-address=\"Sheet1.{column}1:Sheet1.{column}1\" chart:class=\"chart:{class}\">{inside}</chart:series>"
        ));
    }
    body.push_str("</chart:plot-area>");
    read(&file_with(object(class, &styles, &body), &[])).sheets[0].charts[0].clone()
}

#[test]
fn the_kinds_libreoffice_makes_are_told_apart() {
    let column = |letter| (letter, "", "");
    let kind = |class, plot| made(class, plot, &[column("B"), column("C")]).kind;
    // Parts of a whole are stated alone.
    assert_eq!(kind("bar", " chart:percentage=\"true\" chart:vertical=\"true\""), ChartKind::BarStacked100);
    assert_eq!(kind("bar", " chart:percentage=\"true\""), ChartKind::ColumnStacked100);
    assert_eq!(kind("area", " chart:percentage=\"true\""), ChartKind::AreaStacked100);

    // A scatter chart has marks alone when its series have no line.
    let marks = "<style:chart-properties chart:symbol-type=\"named-symbol\"/>";
    let no_line = "<style:chart-properties chart:symbol-type=\"named-symbol\"/><style:graphic-properties draw:stroke=\"none\"/>";
    assert_eq!(made("scatter", "", &[("B", no_line, "")]).kind, ChartKind::Scatter);
    assert_eq!(made("scatter", "", &[("B", marks, "")]).kind, ChartKind::ScatterLines);

    // The places of the bubbles of a series that states none are those of the first.
    let places = "<chart:domain table:cell-range-address=\"Sheet1.B2:Sheet1.B4\"/><chart:domain table:cell-range-address=\"Sheet1.C2:Sheet1.C4\"/>";
    let bubbles = made("bubble", "", &[("C", "", places), ("D", "", "")]);
    let place = |at: usize| {
        let series = &bubbles.series[at];
        (series.categories.as_deref(), series.values.as_str(), series.bubble_sizes.as_deref())
    };
    assert_eq!(place(0), (Some("Sheet1!$C$2:$C$4"), "Sheet1!$B$2:$B$4", Some("Sheet1!$C$2:$C$4")));
    assert_eq!(place(1), (Some("Sheet1!$C$2:$C$4"), "Sheet1!$B$2:$B$4", Some("Sheet1!$D$2:$D$4")));

    // Pies go against the clock from the right, unless their axis is turned round.
    let pie = made("circle", " chart:angle-offset=\"90\"", &[column("B")]);
    assert!(pie.plotted.counterclockwise && pie.first_slice_angle == 0);
    assert_eq!(made("circle", " chart:angle-offset=\"30\"", &[column("B")]).first_slice_angle, 60);
}

#[test]
fn a_colour_every_chart_gives_is_no_colour_of_its_own() {
    let theme = Theme::default();
    let hex = |at: usize| {
        let [r, g, b] = theme.series_color(at);
        format!("#{r:02x}{g:02x}{b:02x}")
    };
    let fill = |color: &str| format!("<style:graphic-properties draw:fill-color=\"{color}\"/>");
    let (first, second) = (fill(&hex(0)), fill("#123456"));
    let bars = made("bar", "", &[("B", &first, ""), ("C", &second, "")]);
    assert_eq!(bars.series[0].color, None, "it is what the first series has anyway, and follows the theme");
    assert_eq!(bars.series[1].color, Some(Color::rgb(0x12, 0x34, 0x56)));
}

#[test]
fn rows_of_the_table_of_a_chart_can_be_repeated() {
    let cell = |value: u32| format!("<table:table-cell office:value-type=\"float\" office:value=\"{value}\"/>");
    let body = format!(
        "<chart:plot-area><chart:axis chart:dimension=\"x\"/><chart:axis chart:dimension=\"y\"/>\
         <chart:series chart:values-cell-range-address=\"local-table.$B$2:.$B$5\" chart:class=\"chart:bar\"/></chart:plot-area>\
         <table:table table:name=\"local-table\"><table:table-row/><table:table-row table:number-rows-repeated=\"3\"><table:table-cell/>{}</table:table-row>\
         <table:table-row><table:table-cell/>{}</table:table-row></table:table>",
        cell(1),
        cell(7)
    );
    let wb = read(&file_with(object("bar", "", &body), &[]));
    assert_eq!(wb.sheets[0].charts[0].series[0].values, "{1,1,1,7}");
}

#[test]
fn a_table_that_is_too_large_or_names_too_much_is_not_followed() {
    // A row says it is repeated for ever, and a series refers to more cells than the table has.
    let body = "<chart:plot-area><chart:axis chart:dimension=\"x\"/><chart:axis chart:dimension=\"y\"/>\
                <chart:series chart:values-cell-range-address=\"local-table.$B$2:.$B$1048576\" chart:class=\"chart:bar\"/>\
                <chart:series chart:values-cell-range-address=\"local-table.$A$2:.$A$3\" chart:class=\"chart:bar\"/></chart:plot-area>\
                <table:table table:name=\"local-table\"><table:table-row><table:table-cell table:number-columns-repeated=\"4000000000\"/></table:table-row></table:table>";
    let wb = read(&file_with(object("bar", "", body), &[]));
    assert!(wb.sheets[0].charts[0].series.is_empty(), "{:?}", wb.sheets[0].charts[0].series);
}

#[test]
fn an_empty_cell_of_the_default_style_stays_plain_in_an_xlsx_file_too() {
    let mut wb = Workbook::new();
    let yellow = wb.styles.derive(gridcraft_model::StyleId::DEFAULT, |style| style.fill = gridcraft_model::Fill::solid(Color::rgb(255, 255, 0)));
    let plain = wb.styles.plain();
    let sheet = wb.sheet_mut(0).unwrap();
    sheet.cols.entry(1).or_default().style = Some(yellow);
    sheet.rows.entry(4).or_default().style = Some(yellow);
    sheet.set_style(at("B2"), plain);
    let bytes = crate::write_xlsx(&wb).expect("written");
    let fill = |bytes: &[u8], cell: CellRef| {
        let (wb, _) = crate::read_xlsx(bytes).expect("reads");
        wb.styles.get(wb.sheets[0].style_id(cell)).fill != gridcraft_model::Fill::default()
    };
    assert_eq!([at("B1"), at("B2"), at("A5"), at("A6")].map(|cell| fill(&bytes, cell)), [true, false, true, false]);
}
