//! How wide the bars of a chart part are, whether they lie over each other, and whether each point has a colour of its own.

use gridcraft_model::{BarSpacing, Chart, ChartKind, Color, Series, Workbook};

use super::ods_objects_tests::{chart, series};
use crate::chart::{read_chart, write_chart};
use crate::chartex::{read_chartex, write_chartex};
use crate::xml::{El, parse};

const VALUES: &str = "<c:val><c:numRef><c:f>Data!$B$2:$B$4</c:f></c:numRef></c:val>";
const AXES: &str = "<c:catAx><c:axId val=\"1\"/><c:axPos val=\"b\"/></c:catAx><c:valAx><c:axId val=\"2\"/><c:axPos val=\"l\"/></c:valAx>\
                    <c:catAx><c:axId val=\"3\"/><c:axPos val=\"b\"/></c:catAx><c:valAx><c:axId val=\"4\"/><c:axPos val=\"r\"/></c:valAx>";

fn read(plot: &str) -> Chart {
    let xml = format!(
        "<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">\
         <c:chart><c:plotArea>{plot}</c:plotArea></c:chart></c:chartSpace>"
    );
    read_chart(&parse(xml.as_bytes()).expect("a chart part")).expect("a chart").0
}

/// A group of columns with so many series and `more` after them, on the axes 1 and 2, or 3 and 4.
fn columns(name: &str, grouping: &str, count: usize, more: &str, second: bool) -> String {
    let sers: String = (0..count).map(|i| format!("<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/>{VALUES}</c:ser>")).collect();
    let ids = if second { [3, 4] } else { [1, 2] };
    format!(
        "<c:{name}><c:barDir val=\"col\"/><c:grouping val=\"{grouping}\"/>{sers}{more}<c:axId val=\"{}\"/><c:axId val=\"{}\"/></c:{name}>",
        ids[0], ids[1]
    )
}

#[test]
fn a_group_of_bars_says_its_gap_and_its_overlap() {
    let of = |name: &str, grouping: &str, count: usize, more: &str| read(&(columns(name, grouping, count, more, false) + AXES)).bars[0];
    let spacing = |gap, overlap| BarSpacing { gap, overlap };
    assert_eq!(of("barChart", "clustered", 2, "<c:gapWidth val=\"219\"/><c:overlap val=\"-27\"/>"), spacing(Some(219), Some(-27)));
    // The usual ones are not said.
    assert_eq!(of("barChart", "clustered", 2, ""), BarSpacing::default());
    assert_eq!(of("barChart", "clustered", 2, "<c:gapWidth val=\"150\"/><c:overlap val=\"0\"/>"), BarSpacing::default());
    assert_eq!(of("barChart", "stacked", 2, "<c:overlap val=\"100\"/>"), BarSpacing::default());
    // The bars of a stack stand beside each other where the file does not say how much of them lies over the others.
    assert_eq!(of("barChart", "stacked", 2, "<c:gapWidth val=\"50\"/>"), spacing(Some(50), Some(0)));
    assert_eq!(of("barChart", "percentStacked", 1, ""), BarSpacing::default());
    assert_eq!(of("bar3DChart", "stacked", 2, "<c:gapWidth val=\"80\"/>"), spacing(Some(80), None));
    // As a strict file says them, and past what they can be.
    assert_eq!(of("barChart", "clustered", 2, "<c:gapWidth val=\"75%\"/><c:overlap val=\"25%\"/>"), spacing(Some(75), Some(25)));
    assert_eq!(of("barChart", "clustered", 2, "<c:gapWidth val=\"9000\"/><c:overlap val=\"-900\"/>"), spacing(Some(500), Some(-100)));
    assert_eq!(of("barChart", "clustered", 2, "<c:gapWidth val=\"wide\"/>"), BarSpacing::default());
}

#[test]
fn the_bars_of_the_second_axis_have_a_gap_of_their_own() {
    let plot = columns("barChart", "clustered", 1, "<c:gapWidth val=\"40\"/>", false)
        + &columns("barChart", "clustered", 1, "<c:gapWidth val=\"400\"/>", true)
        + AXES;
    let ch = read(&plot);
    assert_eq!(ch.bars.map(|bars| bars.gap), [Some(40), Some(400)]);
    // As they are written too, also when the first group in the file is that of the second axis.
    let (_, back) = again(&ch);
    assert_eq!(back.bars, ch.bars);
    let plot = columns("barChart", "clustered", 1, "<c:gapWidth val=\"400\"/>", true)
        + &columns("barChart", "clustered", 1, "<c:gapWidth val=\"40\"/>", false)
        + AXES;
    assert_eq!(read(&plot).bars, ch.bars);
}

fn made(kind: ChartKind, count: usize) -> Chart {
    let columns = ["B", "C"].into_iter().take(count);
    let list: Vec<Series> = columns.map(|c| series(&format!("Data!${c}$1"), "Data!$A$2:$A$4", &format!("Data!${c}$2:${c}$4"))).collect();
    chart(1, kind, "A6", Some("A title"), list)
}

fn again(chart: &Chart) -> (El, Chart) {
    let root = parse(write_chart(&Workbook::default(), 0, chart, "Book1").as_bytes()).expect("well-formed");
    let back = read_chart(&root).expect("a chart").0;
    (root, back)
}

#[test]
fn bars_read_back_as_they_were_written() {
    use ChartKind::*;
    for kind in [ColumnClustered, ColumnStacked, ColumnStacked100, BarClustered, BarStacked, BarStacked100] {
        for (gap, overlap) in [(None, None), (Some(0), Some(0)), (Some(500), Some(-100)), (Some(30), Some(100)), (Some(219), Some(-27))] {
            let mut ch = made(kind, 2);
            ch.bars[0] = BarSpacing::new(gap, overlap, kind);
            assert_eq!(again(&ch).1.bars, ch.bars, "{kind:?} {gap:?} {overlap:?}");
        }
    }
    for kind in [Histogram, Pareto, Waterfall, Funnel, BoxWhisker] {
        for gap in [None, Some(0), Some(37), Some(500)] {
            let mut ch = made(kind, 1);
            ch.bars[0] = BarSpacing::new(gap, None, kind);
            let xml = write_chartex(&Workbook::default(), 0, &ch, &mut Vec::new());
            let back = read_chartex(&parse(xml.as_bytes()).expect("well-formed")).expect("a chart");
            assert_eq!(back.bars, ch.bars, "{kind:?} {gap:?}");
        }
    }
}

#[test]
fn a_chart_says_whether_its_points_vary() {
    use ChartKind::*;
    let vary = |ch: &Chart| {
        let (root, back) = again(ch);
        let plot = root.path(&["chart", "plotArea"]).expect("a plot area");
        let own = plot.children.iter().find_map(|group| group.child_val("varyColors")).map(str::to_string);
        (own.expect("said"), back.vary)
    };
    for kind in [ColumnClustered, BarClustered, Line, Area, Scatter, Bubble, Radar, Pie, Doughnut] {
        let round = matches!(kind, Pie | Doughnut);
        let mut ch = made(kind, 1);
        ch.series[0].bubble_sizes = (kind == Bubble).then(|| ch.series[0].values.clone());
        assert_eq!(vary(&ch), (u8::from(round).to_string(), None), "{kind:?}");
        ch.vary = Some(!round);
        assert_eq!(vary(&ch), (u8::from(!round).to_string(), Some(!round)), "{kind:?}");
    }
    // The standard has them vary where a file is silent of a word on it only with the element there.
    let own =
        |more: &str| read(&(format!("<c:barChart>{more}<c:ser>{VALUES}</c:ser><c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>") + AXES)).vary;
    assert_eq!((own(""), own("<c:varyColors/>"), own("<c:varyColors val=\"0\"/>")), (None, Some(true), None));
}

#[test]
fn the_colours_that_points_have_anyway_are_not_their_own() {
    let point = |at: usize, fill: &str| format!("<c:dPt><c:idx val=\"{at}\"/><c:spPr><a:solidFill>{fill}</a:solidFill></c:spPr></c:dPt>");
    let accent = |n: usize| format!("<a:schemeClr val=\"accent{n}\"/>");
    let columns = |vary: u8, fill: &str, points: &str| {
        let look = if fill.is_empty() { String::new() } else { format!("<c:spPr><a:solidFill>{fill}</a:solidFill></c:spPr>") };
        let group = format!(
            "<c:barChart><c:barDir val=\"col\"/><c:varyColors val=\"{vary}\"/><c:ser><c:idx val=\"0\"/><c:order val=\"0\"/>{look}{points}{VALUES}</c:ser>\
             <c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>"
        );
        read(&(group + AXES)).series.remove(0)
    };
    let three = point(0, &accent(1)) + &point(1, &accent(2)) + &point(2, "<a:srgbClr val=\"FF0000\"/>");
    let varied = columns(1, "", &three);
    assert_eq!(varied.points.iter().map(|(at, _)| *at).collect::<Vec<_>>(), [2], "{:?}", varied.points);
    let plain = columns(0, "", &three);
    assert_eq!(plain.points.iter().map(|(at, _)| *at).collect::<Vec<_>>(), [0, 1, 2]);
    // A series with a colour has that one in every point, so the others are said.
    let own = columns(1, "<a:srgbClr val=\"00B050\"/>", &(point(1, &accent(2)) + &point(2, "<a:srgbClr val=\"00B050\"/>")));
    assert_eq!((own.color, own.points.iter().map(|(at, _)| *at).collect::<Vec<_>>()), (Some(Color::rgb(0, 0xB0, 0x50)), vec![1]));
}
