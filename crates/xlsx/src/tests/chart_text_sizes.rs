//! The sizes of a chart's letters that its file says: read from the place each one has in the
//! file, kept when the chart is written again, and left out when the file gives an unusable one.

use gridcraft_model::{AxisText, Chart, ChartText, Workbook};

use crate::chart::{read_chart, write_chart};
use crate::xml::parse;

const NS: &str =
    "xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"";

/// Text properties whose default run is `sz` hundredths of a point.
fn props(sz: &str) -> String {
    format!("<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"{sz}\"/></a:pPr><a:endParaRPr lang=\"en-US\"/></a:p></c:txPr>")
}

/// The sizes of the title and of the labels of an axis.
fn axis(title: Option<f32>, labels: Option<f32>) -> AxisText {
    AxisText { title, labels }
}

/// A line chart with one series, one axis pair and a data table, around `chart` (the children of
/// `c:chart`) and `space` (the text properties of the chart space).
fn line_chart(space: &str, chart: &str) -> String {
    format!(
        "<c:chartSpace {NS}>{space}<c:chart>{chart}<c:plotArea><c:lineChart><c:grouping val=\"standard\"/>\
         <c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:val><c:numRef><c:f>Data!$A$1:$A$5</c:f></c:numRef></c:val>\
         <c:dLbls>{}<c:showVal val=\"1\"/></c:dLbls></c:ser><c:axId val=\"1\"/><c:axId val=\"2\"/></c:lineChart>\
         <c:catAx><c:axId val=\"1\"/><c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"900\"/></a:pPr>\
         <a:r><a:t>Quarter</a:t></a:r></a:p></c:rich></c:tx></c:title>{}</c:catAx>\
         <c:valAx><c:axId val=\"2\"/></c:valAx><c:dTable>{}</c:dTable></c:plotArea>\
         <c:legend><c:legendPos val=\"b\"/>{}</c:legend></c:chart></c:chartSpace>",
        props("800"),
        props("1300"),
        props("1000"),
        props("1400"),
    )
}

fn read(xml: &str) -> Chart {
    let root = parse(xml.as_bytes()).expect("well-formed chart part");
    read_chart(&root).expect("a chart").0
}

#[test]
fn each_part_reads_the_size_of_its_own_place() {
    let title = "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr sz=\"1100\"/><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx></c:title>";
    let ch = read(&line_chart(&props("1600"), title));
    assert_eq!(
        ch.text,
        ChartText {
            chart: Some(16.0),
            title: Some(11.0),
            x: axis(Some(9.0), Some(13.0)),
            y: axis(None, None),
            y2: axis(None, None),
            legend: Some(14.0),
            data_labels: Some(8.0),
            data_table: Some(10.0),
        }
    );
}

#[test]
fn the_title_takes_its_default_run_then_its_text_properties() {
    let paragraph_only = "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"1200\"/></a:pPr><a:r><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx>\
         </c:title>";
    assert_eq!(read(&line_chart("", paragraph_only)).text.title, Some(12.0));
    let by_props =
        format!("<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx>{}</c:title>", props("1250"));
    assert_eq!(read(&line_chart("", &by_props)).text.title, Some(12.5));
}

#[test]
fn a_size_of_the_whole_chart_reaches_every_part_and_the_title_is_one_and_a_fifth_larger() {
    let ch = read(&line_chart(&props("1800"), ""));
    let text = ch.text;
    assert_eq!(text.chart_pt(), Some(18.0));
    assert_eq!(text.axis_pt(text.x), axis(Some(9.0), Some(13.0)), "the letters of the axis say their own sizes");
    assert_eq!(text.legend_pt(), Some(14.0));
    let title = text.title_pt().expect("a title size");
    assert!((title - 21.6).abs() < 1e-3, "{title}");
    let bare = ChartText { chart: Some(18.0), ..ChartText::default() };
    assert_eq!(bare.axis_pt(bare.y2), axis(Some(18.0), Some(18.0)));
    assert_eq!(bare.data_table_pt(), Some(18.0));
    assert_eq!(bare.data_labels_pt(), Some(18.0));
}

#[test]
fn unusable_sizes_are_left_out() {
    let ch = read(&line_chart(&props("0"), ""));
    assert_eq!(ch.text.chart_pt(), None, "a size of 0 is no size");
    let huge = read(&line_chart(&props("99999"), ""));
    assert_eq!(huge.text.chart_pt(), None, "above 400 points");
    assert_eq!(huge.text.axis_pt(huge.text.x).labels, Some(13.0), "the usable size of the axis is still read");
}

#[test]
fn sizes_survive_writing_and_reading_again() {
    let title = "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr sz=\"1100\"/><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx></c:title>";
    let first = read(&line_chart(&props("1600"), title));
    let xml = write_chart(&Workbook::default(), 0, &first, "Book1");
    let again = read(&xml);
    // (An axis that says none is written with the size of the chart, which is the one it has.)
    let shown = |t: &ChartText| (t.axis_pt(t.x), t.axis_pt(t.y), t.axis_pt(t.y2));
    assert_eq!(shown(&again.text), shown(&first.text));
    assert_eq!(first.text.axis_pt(first.text.y).labels, Some(16.0));
    let parts = |t: &ChartText| ChartText { x: axis(None, None), y: axis(None, None), y2: axis(None, None), ..*t };
    assert_eq!(parts(&again.text), parts(&first.text));
}

#[test]
fn a_size_the_model_gives_is_written_and_the_title_follows_the_whole_chart() {
    let mut ch = read(&line_chart("", ""));
    ch.text = ChartText { title: Some(20.0), legend: Some(7.5), ..ChartText::default() };
    let xml = write_chart(&Workbook::default(), 0, &ch, "Book1");
    assert!(xml.contains("sz=\"2000\""), "the title's size is written");
    assert!(xml.contains("sz=\"750\""), "the legend's size is written");
    let back = read(&xml);
    assert_eq!(back.text.title, Some(20.0));
    assert_eq!(back.text.legend, Some(7.5));
}

#[test]
fn a_chartex_chart_keeps_the_sizes_of_its_title_and_labels() {
    let title = "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr sz=\"1100\"/><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx></c:title>";
    let mut ch = read(&line_chart(&props("1600"), title));
    ch.kind = gridcraft_model::ChartKind::Waterfall;
    ch.data_labels = true;
    ch.text = ChartText { chart: Some(16.0), title: Some(20.0), data_labels: Some(11.0), ..ChartText::default() };
    let mut names = Vec::new();
    let xml = crate::chartex::write_chartex(&Workbook::default(), 0, &ch, &mut names);
    let back = crate::chartex::read_chartex(&parse(xml.as_bytes()).expect("well-formed chartex part")).expect("a chartex chart");
    assert_eq!(back.text.chart, Some(16.0));
    assert_eq!(back.text.title, Some(20.0));
    assert_eq!(back.text.data_labels, Some(11.0));

    // A chart that gives no size of its labels writes none, so the file keeps its own.
    ch.text = ChartText::default();
    let xml = crate::chartex::write_chartex(&Workbook::default(), 0, &ch, &mut names);
    let plain = crate::chartex::read_chartex(&parse(xml.as_bytes()).expect("well-formed chartex part")).expect("a chartex chart");
    assert_eq!(plain.text.data_labels, None);
}

/// A waterfall of 2016 whose title run says its size in `a:rPr` (not in `a:defRPr`), as a
/// hand-made file may.
const CHARTEX_RUN_TITLE: &str = "<cx:chartSpace xmlns:cx=\"http://schemas.microsoft.com/office/drawing/2014/chartex\" \
    xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><cx:chartData><cx:data id=\"0\">\
    <cx:numDim type=\"val\"><cx:f>Data!$B$2:$B$5</cx:f></cx:numDim></cx:data></cx:chartData><cx:chart>\
    <cx:title pos=\"t\" align=\"ctr\" overlay=\"0\"><cx:tx><cx:txData><cx:v>Sales</cx:v></cx:txData></cx:tx>\
    <cx:txPr><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr sz=\"2200\"/><a:t>Sales</a:t></a:r></a:p></cx:txPr></cx:title>\
    <cx:plotArea><cx:plotAreaRegion><cx:series layoutId=\"waterfall\"><cx:dataId val=\"0\"/></cx:series></cx:plotAreaRegion>\
    </cx:plotArea></cx:chart></cx:chartSpace>";

#[test]
fn a_chartex_title_takes_the_size_of_its_run() {
    let root = parse(CHARTEX_RUN_TITLE.as_bytes()).expect("well-formed chartex part");
    let back = crate::chartex::read_chartex(&root).expect("a chartex chart");
    assert_eq!(back.text.title, Some(22.0), "the title's run gives its size");
    let both = CHARTEX_RUN_TITLE.replace("<a:p><a:r>", "<a:p><a:pPr><a:defRPr sz=\"1400\"/></a:pPr><a:r>");
    assert_ne!(both, CHARTEX_RUN_TITLE);
    let back = crate::chartex::read_chartex(&parse(both.as_bytes()).expect("well-formed chartex part")).expect("a chartex chart");
    assert_eq!(back.text.title, Some(22.0), "also where the paragraph gives another one");
}

#[test]
fn a_chartex_chart_keeps_the_sizes_of_its_axes_and_legend() {
    let mut ch = read(&line_chart(&props("1600"), ""));
    ch.kind = gridcraft_model::ChartKind::Waterfall;
    let mut names = Vec::new();
    for (kind, x, y, y2) in [
        (gridcraft_model::ChartKind::Waterfall, axis(Some(12.0), Some(13.0)), axis(Some(15.0), None), axis(None, None)),
        (gridcraft_model::ChartKind::Pareto, axis(None, None), axis(None, Some(11.0)), axis(None, Some(8.0))),
    ] {
        ch.kind = kind;
        (ch.x_title, ch.y_title) = (x.title.map(|_| "Across".to_string()), y.title.map(|_| "Upright".to_string()));
        ch.text = ChartText { x, y, y2, legend: Some(14.0), ..ChartText::default() };
        let xml = crate::chartex::write_chartex(&Workbook::default(), 0, &ch, &mut names);
        let back = crate::chartex::read_chartex(&parse(xml.as_bytes()).expect("well-formed chartex part")).expect("a chartex chart");
        let sizes = |t: &ChartText| (t.x, t.y, t.y2, t.legend);
        assert_eq!(sizes(&back.text), sizes(&ch.text), "each axis is written with its own sizes, and only with them");
    }
}

/// A chart of 2007 with columns on the first pair of axes and a line on the second one, whose letters all have sizes of
/// their own.
#[test]
fn each_axis_keeps_its_own_sizes() {
    let title = |sz: &str| {
        format!("<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr sz=\"{sz}\"/><a:t>Title</a:t></a:r></a:p></c:rich></c:tx></c:title>")
    };
    let group = |kind: &str, at: u8, (cat, val): (u8, u8)| {
        format!(
            "<c:{kind}><c:grouping val=\"standard\"/><c:ser><c:idx val=\"{at}\"/><c:order val=\"{at}\"/><c:val><c:numRef><c:f>Data!$A$1:$A$5</c:f>\
             </c:numRef></c:val></c:ser><c:axId val=\"{cat}\"/><c:axId val=\"{val}\"/></c:{kind}>"
        )
    };
    let ax = |name: &str, id: u8, pos: &str, deleted: u8, rest: String| {
        format!("<c:{name}><c:axId val=\"{id}\"/><c:delete val=\"{deleted}\"/><c:axPos val=\"{pos}\"/>{rest}</c:{name}>")
    };
    let xml = [
        format!("<c:chartSpace {NS}><c:chart><c:plotArea>"),
        group("barChart", 0, (1, 2)),
        group("lineChart", 1, (3, 4)),
        ax("catAx", 1, "b", 0, title("1200") + &props("1800")),
        ax("valAx", 2, "l", 0, title("1600") + &props("1000")),
        ax("valAx", 4, "r", 0, title("1100") + &props("2000")),
        ax("catAx", 3, "b", 1, props("700")),
        "</c:plotArea></c:chart></c:chartSpace>".to_string(),
    ]
    .concat();
    let first = read(&xml);
    let own =
        ChartText { x: axis(Some(12.0), Some(18.0)), y: axis(Some(16.0), Some(10.0)), y2: axis(Some(11.0), Some(20.0)), ..ChartText::default() };
    assert_eq!(first.text, own);
    assert!(first.series[1].secondary, "the line is on the second pair");
    let again = read(&write_chart(&Workbook::default(), 0, &first, "Book1"));
    assert_eq!((again.text.x, again.text.y, again.text.y2), (own.x, own.y, own.y2), "a save writes each axis with its own");
}

/// A scatter with two pairs of axes, all four of them value axes: the second vertical one is the last of its pair, in
/// whatever order the file has them.
#[test]
fn the_second_vertical_axis_of_a_scatter_keeps_its_own_size() {
    let group = |at: u8, (x, y): (u8, u8)| {
        format!(
            "<c:scatterChart><c:scatterStyle val=\"lineMarker\"/><c:ser><c:idx val=\"{at}\"/><c:order val=\"{at}\"/><c:yVal><c:numRef>\
             <c:f>Data!$A$1:$A$5</c:f></c:numRef></c:yVal></c:ser><c:axId val=\"{x}\"/><c:axId val=\"{y}\"/></c:scatterChart>"
        )
    };
    let ax =
        |id: u8, pos: &str, sz: &str| format!("<c:valAx><c:axId val=\"{id}\"/><c:delete val=\"0\"/><c:axPos val=\"{pos}\"/>{}</c:valAx>", props(sz));
    let [x, y, top, right] = [ax(1, "b", "1800"), ax(2, "l", "1000"), ax(3, "t", "2000"), ax(4, "r", "1500")];
    for axes in [[&x, &y, &top, &right], [&right, &top, &y, &x]] {
        let axes: String = axes.into_iter().cloned().collect();
        let groups = group(0, (1, 2)) + &group(1, (3, 4));
        let first = read(&format!("<c:chartSpace {NS}><c:chart><c:plotArea>{groups}{axes}</c:plotArea></c:chart></c:chartSpace>"));
        let sizes = |t: &ChartText| [t.x, t.y, t.y2].map(|of| of.labels);
        assert_eq!(sizes(&first.text), [Some(18.0), Some(10.0), Some(15.0)]);
        assert_eq!(sizes(&read(&write_chart(&Workbook::default(), 0, &first, "Book1")).text), sizes(&first.text));
    }
}

#[test]
fn the_labels_of_a_hidden_data_label_part_keep_their_size() {
    // The labels are off, but the file still gives their letters a size: a save keeps it.
    let mut ch = read(&line_chart("", ""));
    ch.data_labels = false;
    ch.text = ChartText { data_labels: Some(25.0), ..ChartText::default() };
    let xml = write_chart(&Workbook::default(), 0, &ch, "Book1");
    let back = read(&xml);
    assert!(!back.data_labels, "the labels stay off");
    assert_eq!(back.text.data_labels, Some(25.0), "the size of the hidden labels is written and read again");
}
