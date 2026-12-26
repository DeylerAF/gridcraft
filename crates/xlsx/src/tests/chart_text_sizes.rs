//! The sizes of a chart's letters that its file says: read from the place each one has in the
//! file, kept when the chart is written again, and left out when the file gives an unusable one.

use gridcraft_model::{Chart, ChartText, Workbook};

use crate::chart::{read_chart, write_chart};
use crate::xml::parse;

const NS: &str =
    "xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"";

/// Text properties whose default run is `sz` hundredths of a point.
fn props(sz: &str) -> String {
    format!("<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"{sz}\"/></a:pPr><a:endParaRPr lang=\"en-US\"/></a:p></c:txPr>")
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
            axis_titles: Some(9.0),
            labels: Some(13.0),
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
    assert_eq!(text.labels_pt(), Some(13.0), "the axis labels say their own size");
    assert_eq!(text.legend_pt(), Some(14.0));
    let title = text.title_pt().expect("a title size");
    assert!((title - 21.6).abs() < 1e-3, "{title}");
    let bare = ChartText { chart: Some(18.0), ..ChartText::default() };
    assert_eq!(bare.labels_pt(), Some(18.0));
    assert_eq!(bare.data_table_pt(), Some(18.0));
    assert_eq!(bare.data_labels_pt(), Some(18.0));
}

#[test]
fn unusable_sizes_are_left_out() {
    let ch = read(&line_chart(&props("0"), ""));
    assert_eq!(ch.text.chart_pt(), None, "a size of 0 is no size");
    let huge = read(&line_chart(&props("99999"), ""));
    assert_eq!(huge.text.chart_pt(), None, "above 400 points");
    assert_eq!(huge.text.labels_pt(), Some(13.0), "the usable size of the axes is still read");
}

#[test]
fn sizes_survive_writing_and_reading_again() {
    let title = "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr sz=\"1100\"/><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx></c:title>";
    let first = read(&line_chart(&props("1600"), title));
    let xml = write_chart(&Workbook::default(), 0, &first, "Book1");
    let again = read(&xml);
    assert_eq!(again.text, first.text);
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
}

#[test]
fn a_chartex_chart_keeps_the_sizes_of_its_axes_and_legend() {
    let mut ch = read(&line_chart(&props("1600"), ""));
    ch.kind = gridcraft_model::ChartKind::Waterfall;
    ch.text = ChartText { labels: Some(13.0), legend: Some(14.0), ..ChartText::default() };
    let mut names = Vec::new();
    let xml = crate::chartex::write_chartex(&Workbook::default(), 0, &ch, &mut names);
    let back = crate::chartex::read_chartex(&parse(xml.as_bytes()).expect("well-formed chartex part")).expect("a chartex chart");
    assert_eq!(back.text.labels, Some(13.0), "the axes' labels are written and read again");
    assert_eq!(back.text.legend, Some(14.0), "the legend is written and read again");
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
