//! What a chart part says of its axes is read, and goes back the same in a chart that is written anew.

use gridcraft_model::{AxisCrosses, AxisLabels, AxisMarks, AxisUnit, Chart, ChartAxis, ChartKind, Series, Workbook};

use super::ods_objects_tests::{chart, series};
use crate::chart::{ChartReadBudget, read_chart_with_budget, write_chart};
use crate::chartex::{read_chartex, write_chartex};
use crate::xml::{El, parse};

const NS: &str =
    "xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"";
const VALUES: &str = "<c:val><c:numRef><c:f>Data!$B$2:$B$4</c:f></c:numRef></c:val>";

fn group(name: &str, ids: [u32; 2]) -> String {
    let [cat, val] = ids;
    let kind = if name == "barChart" { "<c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>" } else { "<c:grouping val=\"standard\"/>" };
    format!(
        "<c:{name}>{kind}<c:ser><c:idx val=\"{cat}\"/><c:order val=\"{cat}\"/>{VALUES}</c:ser><c:axId val=\"{cat}\"/><c:axId val=\"{val}\"/></c:{name}>"
    )
}

/// The chart of a part whose plot area holds `plot`, in a file that Excel 2007 wrote last, or a newer one.
fn read_plot(plot: &str, excel_2007: bool) -> Chart {
    let xml = format!("<c:chartSpace {NS}><c:chart><c:plotArea>{plot}</c:plotArea></c:chart></c:chartSpace>");
    let root = parse(xml.as_bytes()).expect("a chart part");
    let mut budget = ChartReadBudget::new();
    budget.excel_2007 = excel_2007;
    read_chart_with_budget(&root, &mut budget).expect("a chart").0
}

/// The chart whose axes, both shown, have `cat` and `val` in them.
fn read(cat: &str, val: &str) -> Chart {
    let shown = "<c:delete val=\"0\"/><c:majorTickMark val=\"none\"/><c:minorTickMark val=\"none\"/>";
    let plot = format!(
        "{}<c:catAx><c:axId val=\"1\"/>{shown}<c:axPos val=\"b\"/><c:crossAx val=\"2\"/>{cat}</c:catAx>\
         <c:valAx><c:axId val=\"2\"/>{shown}<c:axPos val=\"l\"/><c:crossAx val=\"1\"/>{val}</c:valAx>",
        group("barChart", [1, 2])
    );
    read_plot(&plot, false)
}

/// An axis with nothing said of it but that it is there, without marks.
fn plain() -> ChartAxis {
    ChartAxis { line: Some(true), labels: AxisLabels::NextTo, ..ChartAxis::default() }
}

#[test]
fn everything_an_axis_says_is_read() {
    let ch = read(
        "<c:scaling><c:orientation val=\"maxMin\"/></c:scaling><c:majorGridlines/><c:tickLblPos val=\"high\"/><c:crosses val=\"max\"/><c:tickLblSkip val=\"3\"/>",
        "<c:scaling><c:logBase val=\"10\"/><c:orientation val=\"minMax\"/><c:max val=\"1000\"/><c:min val=\"0.1\"/></c:scaling>\
         <c:majorGridlines/><c:minorGridlines/><c:numFmt formatCode=\"#,##0.0\" sourceLinked=\"0\"/><c:tickLblPos val=\"low\"/>\
         <c:spPr><a:ln><a:noFill/></a:ln></c:spPr><c:crossesAt val=\"2.5\"/><c:crossBetween val=\"midCat\"/>\
         <c:majorUnit val=\"100\"/><c:minorUnit val=\"20\"/>\
         <c:dispUnits><c:builtInUnit val=\"thousands\"/><c:dispUnitsLbl/></c:dispUnits>",
    );
    let x = ChartAxis {
        reversed: true,
        grid: true,
        labels: AxisLabels::High,
        crosses: AxisCrosses::Max,
        label_every: Some(3),
        on_marks: true,
        ..plain()
    };
    let y = ChartAxis {
        line: Some(false),
        labels: AxisLabels::Low,
        log_base: Some(10.0),
        min: Some(0.1),
        max: Some(1000.0),
        major: Some(100.0),
        minor: Some(20.0),
        minor_grid: true,
        number_format: Some("#,##0.0".into()),
        unit: Some(AxisUnit { factor: 1000.0, label: Some(String::new()) }),
        crosses: AxisCrosses::At(2.5),
        ..plain()
    };
    assert_eq!((&ch.axes.x, &ch.axes.y), (&x, &y));
    assert!(ch.gridlines, "the chart itself says whether its values have lines");

    let unit = |xml: &str| read("", &format!("<c:dispUnits>{xml}</c:dispUnits>")).axes.y.unit;
    assert_eq!(unit("<c:custUnit val=\"12\"/>"), Some(AxisUnit { factor: 12.0, label: None }));
    let own = "<c:builtInUnit val=\"millions\"/><c:dispUnitsLbl><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:t>of euros</a:t></a:r></a:p></c:rich></c:tx></c:dispUnitsLbl>";
    assert_eq!(unit(own), Some(AxisUnit { factor: 1e6, label: Some("of euros".into()) }));
    assert_eq!((unit("<c:custUnit val=\"0\"/>"), unit("<c:builtInUnit val=\"dozens\"/>")), (None, None));

    // The marks of an axis, a format that is that of the cells, and lines without paint.
    let ch = read(
        "<c:majorGridlines><c:spPr><a:ln><a:noFill/></a:ln></c:spPr></c:majorGridlines>",
        "<c:numFmt formatCode=\"0%\" sourceLinked=\"1\"/><c:majorGridlines><c:spPr><a:ln w=\"9525\"><a:noFill/></a:ln></c:spPr></c:majorGridlines>",
    );
    assert_eq!((ch.axes.x.grid, ch.gridlines, ch.axes.y.number_format), (false, false, None));
}

#[test]
fn an_axis_says_nothing_of_what_it_leaves_out() {
    let plot = format!(
        "{}<c:catAx><c:axId val=\"1\"/></c:catAx><c:valAx><c:axId val=\"2\"/><c:delete/><c:majorTickMark/></c:valAx>",
        group("barChart", [1, 2])
    );
    // What the standard says: it is not shown, and its marks go both ways.
    let axes = read_plot(&plot, false).axes;
    let left_out = ChartAxis { hidden: true, marks: AxisMarks::Cross, minor_marks: AxisMarks::Cross, ..plain() };
    assert_eq!((&axes.x, &axes.y), (&left_out, &left_out));
    // Excel 2007 left out what was usual in it.
    let axes = read_plot(&plot, true).axes;
    assert_eq!(axes.x, ChartAxis { marks: AxisMarks::Out, ..plain() });
    assert_eq!(axes.y, ChartAxis { hidden: true, marks: AxisMarks::Cross, ..plain() });
    // A chart without axes in its file has those of a chart made here.
    let axes = read_plot(&group("barChart", [1, 2]), false).axes;
    assert_eq!(axes, Default::default());
}

#[test]
fn a_step_of_an_axis_of_dates_is_not_a_number_of_its_values() {
    let plot = format!(
        "{}<c:dateAx><c:axId val=\"1\"/><c:delete val=\"0\"/><c:majorUnit val=\"3\"/><c:majorTimeUnit val=\"months\"/></c:dateAx><c:valAx><c:axId val=\"2\"/></c:valAx>",
        group("lineChart", [1, 2])
    );
    assert_eq!(read_plot(&plot, false).axes.x.major, None);
}

#[test]
fn the_first_pair_is_known_when_its_categories_go_backwards() {
    // The values of the first pair are at the right then, where those of the second one usually are.
    let axis = |name: &str, id: u32, cross: u32, more: &str| {
        format!(
            "<c:{name}><c:axId val=\"{id}\"/>{more}<c:crossAx val=\"{cross}\"/><c:title><c:tx><c:rich><a:p><a:r><a:t>Axis {id}</a:t></a:r></a:p></c:rich></c:tx></c:title></c:{name}>"
        )
    };
    let shown = "<c:delete val=\"0\"/>";
    let backwards = "<c:scaling><c:orientation val=\"maxMin\"/></c:scaling>";
    let plot = [
        group("lineChart", [3, 4]),
        group("barChart", [1, 2]),
        axis("catAx", 3, 4, &format!("{backwards}<c:delete val=\"1\"/><c:axPos val=\"b\"/>")),
        axis("valAx", 4, 3, &format!("<c:scaling><c:max val=\"9\"/></c:scaling>{shown}<c:axPos val=\"l\"/><c:crosses val=\"max\"/>")),
        axis("catAx", 1, 2, &format!("{backwards}{shown}<c:axPos val=\"b\"/>")),
        axis("valAx", 2, 1, &format!("<c:scaling><c:max val=\"5\"/></c:scaling>{shown}<c:axPos val=\"r\"/>")),
    ];
    let ch = read_plot(&plot.concat(), false);
    assert_eq!((ch.axes.y.max, ch.axes.y2.max, ch.y_title.as_deref()), (Some(5.0), Some(9.0), Some("Axis 2")));
    assert_eq!((ch.axes.y2.crosses, ch.axes.x.reversed), (AxisCrosses::Max, true));
    // In the order that the series have among all of them: the columns are the first one.
    assert_eq!(ch.series.iter().map(|s| (s.kind.is_some_and(ChartKind::has_bars), s.secondary)).collect::<Vec<_>>(), [(true, false), (false, true)]);
}

/// Columns whose values have no axis in sight, and a line on an axis of its own at the right, with a name.
#[test]
fn a_hidden_first_axis_of_the_values_is_not_the_second_one() {
    let axis = |name: &str, id: u32, cross: u32, more: &str| format!("<c:{name}><c:axId val=\"{id}\"/>{more}<c:crossAx val=\"{cross}\"/></c:{name}>");
    let title = "<c:title><c:tx><c:rich><a:p><a:r><a:t>Share</a:t></a:r></a:p></c:rich></c:tx></c:title>";
    let limits = |max: u32| format!("<c:scaling><c:max val=\"{max}\"/></c:scaling>");
    let plot = [
        group("barChart", [1, 2]),
        group("lineChart", [3, 4]),
        axis("catAx", 1, 2, "<c:delete val=\"0\"/><c:axPos val=\"b\"/>"),
        axis("valAx", 2, 1, &format!("{}<c:delete val=\"1\"/><c:axPos val=\"l\"/>", limits(5))),
        axis("valAx", 4, 3, &format!("{}<c:delete val=\"0\"/><c:axPos val=\"r\"/>{title}<c:crosses val=\"max\"/>", limits(9))),
        axis("catAx", 3, 4, "<c:delete val=\"1\"/><c:axPos val=\"b\"/>"),
    ];
    let first = read_plot(&plot.concat(), false);
    let said = |ch: &Chart| {
        let [y, y2] = [&ch.axes.y, &ch.axes.y2].map(|axis| (axis.hidden, axis.max));
        (y, y2, ch.y_title.clone(), ch.y2_title.clone(), ch.series.iter().map(|s| s.secondary).collect::<Vec<_>>())
    };
    assert_eq!(said(&first), ((true, Some(5.0)), (false, Some(9.0)), None, Some("Share".into()), vec![false, true]));
    assert_eq!(said(&again(&first).1), said(&first), "a save changes nothing of it");
}

/// Two series of columns, the second one on the second axis when `second`.
fn made(second: bool) -> Chart {
    let mut list: Vec<Series> = ["B", "C"].map(|c| series(&format!("Data!${c}$1"), "Data!$A$2:$A$4", &format!("Data!${c}$2:${c}$4"))).into();
    list[1].secondary = second;
    chart(1, ChartKind::ColumnClustered, "A6", Some("A title"), list)
}

fn again(chart: &Chart) -> (El, Chart) {
    let root = parse(write_chart(&Workbook::default(), 0, chart, "Book1").as_bytes()).expect("well-formed");
    let back = read_chart_with_budget(&root, &mut ChartReadBudget::new()).expect("a chart").0;
    (root, back)
}

/// One axis for each thing that one can have besides the usual.
fn each() -> Vec<ChartAxis> {
    let of = |change: &dyn Fn(&mut ChartAxis)| {
        let mut axis = plain();
        change(&mut axis);
        axis
    };
    let unit = |factor, label: Option<&str>| Some(AxisUnit { factor, label: label.map(str::to_string) });
    let mut all = vec![
        of(&|a| a.hidden = true),
        of(&|a| a.line = Some(false)),
        of(&|a| a.reversed = true),
        of(&|a| (a.min, a.max) = (Some(-3.5), Some(12.25))),
        of(&|a| a.min = Some(1e-7)),
        of(&|a| (a.major, a.minor) = (Some(0.25), Some(0.05))),
        of(&|a| (a.log_base, a.min, a.max) = (Some(2.0), Some(0.5), Some(64.0))),
        of(&|a| a.number_format = Some("[$€-407] #,##0;[Red]\"<\"0".into())),
        of(&|a| a.unit = unit(1e5, None)),
        of(&|a| a.unit = unit(1e6, Some(""))),
        of(&|a| a.unit = unit(1e9, Some("Miles de millones & más"))),
        of(&|a| a.unit = unit(12.5, Some(""))),
        of(&|a| a.minor_grid = true),
    ];
    for labels in [AxisLabels::Low, AxisLabels::High, AxisLabels::None] {
        all.push(of(&|a| a.labels = labels));
    }
    for marks in [AxisMarks::In, AxisMarks::Out, AxisMarks::Cross] {
        all.push(of(&|a| a.marks = marks));
        all.push(of(&|a| a.minor_marks = marks));
    }
    for crosses in [AxisCrosses::Min, AxisCrosses::Max, AxisCrosses::At(2.0), AxisCrosses::At(-0.5)] {
        all.push(of(&|a| a.crosses = crosses));
    }
    all
}

#[test]
fn every_axis_reads_back_as_it_was_written() {
    for axis in each() {
        let mut ch = made(true);
        ch.axes.y = axis.clone();
        ch.axes.y2 = ChartAxis { grid: true, ..axis.clone() };
        // Those of categories have no numbers.
        ch.axes.x = ChartAxis { min: None, max: None, major: None, minor: None, log_base: None, unit: None, grid: true, ..axis };
        let (_, back) = again(&ch);
        assert_eq!(back.axes, ch.axes);
        assert_eq!(back.series.iter().map(|s| s.secondary).collect::<Vec<_>>(), [false, true]);
    }
    let mut ch = made(false);
    (ch.axes.x.on_marks, ch.axes.x.label_every, ch.axes.x.line, ch.axes.y.line) = (true, Some(4), Some(true), Some(false));
    assert_eq!(again(&ch).1.axes.x, ch.axes.x);
    // Horizontal bars, points and a radar have theirs too.
    for kind in [ChartKind::BarClustered, ChartKind::Scatter, ChartKind::Radar, ChartKind::Area, ChartKind::Bubble] {
        for axis in each() {
            let mut ch = Chart { kind, ..made(false) };
            ch.series.iter_mut().for_each(|s| s.bubble_sizes = (kind == ChartKind::Bubble).then(|| s.values.clone()));
            ch.axes.y = axis;
            ch.axes.x = ChartAxis { reversed: true, ..plain() };
            assert_eq!(again(&ch).1.axes.y, ch.axes.y, "{kind:?}");
            assert!(again(&ch).1.axes.x.reversed, "{kind:?}");
        }
    }
}

#[test]
fn nothing_a_file_cannot_have_is_written() {
    let mut ch = made(false);
    ch.axes.y = ChartAxis {
        min: Some(9.0),
        max: Some(-9.0),
        major: Some(-1.0),
        minor: Some(f64::NAN),
        log_base: Some(1.0),
        unit: Some(AxisUnit { factor: 0.0, label: None }),
        crosses: AxisCrosses::At(f64::INFINITY),
        ..plain()
    };
    (ch.axes.x.label_every, ch.axes.x.crosses) = (Some(u32::MAX), AxisCrosses::At(f64::NAN));
    let (root, back) = again(&ch);
    assert_eq!(back.axes.y, plain());
    assert_eq!(back.axes.x.label_every, Some(31_999));
    let xml = format!("{root:?}");
    assert!(!xml.contains("NaN") && !xml.contains("inf\""), "{xml}");
}

/// What the schema has in an axis, in its order.
const ORDER: [&str; 29] = [
    "axId",
    "scaling",
    "delete",
    "axPos",
    "majorGridlines",
    "minorGridlines",
    "title",
    "numFmt",
    "majorTickMark",
    "minorTickMark",
    "tickLblPos",
    "spPr",
    "txPr",
    "crossAx",
    "crosses",
    "crossesAt",
    "auto",
    "lblAlgn",
    "lblOffset",
    "tickLblSkip",
    "tickMarkSkip",
    "noMultiLvlLbl",
    "crossBetween",
    "majorUnit",
    "minorUnit",
    "dispUnits",
    "logBase",
    "orientation",
    "extLst",
];

#[test]
fn an_axis_is_written_in_the_order_of_the_schema() {
    let place = |el: &El| ORDER.iter().position(|name| *name == el.name).unwrap_or_else(|| panic!("no {} there", el.name));
    for axis in each() {
        let mut ch = made(true);
        (ch.x_title, ch.y_title) = (Some("Across".into()), Some("Up".into()));
        (ch.axes.x, ch.axes.y, ch.axes.y2) = (ChartAxis { label_every: Some(2), grid: true, ..axis.clone() }, axis.clone(), axis);
        let (root, _) = again(&ch);
        let plot = root.path(&["chart", "plotArea"]).expect("a plot area");
        let axes: Vec<&El> = plot.children.iter().filter(|el| el.name.ends_with("Ax")).collect();
        assert_eq!(axes.len(), 4);
        for axis in axes {
            assert!(axis.children.iter().map(place).is_sorted_by(|a, b| a < b), "{axis:?}");
            let scale: Vec<&str> = axis.child("scaling").expect("a scale").children.iter().map(|el| el.name.as_str()).collect();
            let order = ["logBase", "orientation", "max", "min"];
            assert!(scale.iter().map(|name| order.iter().position(|own| own == name)).is_sorted(), "{scale:?}");
        }
    }
}

#[test]
fn a_stack_of_a_hundred_percent_says_percentages() {
    let codes = |change: &dyn Fn(&mut Chart)| {
        let mut ch = made(true);
        change(&mut ch);
        let (root, back) = again(&ch);
        assert_eq!((back.axes.y.number_format, back.axes.y2.number_format), (ch.axes.y.number_format.clone(), None));
        let plot = root.path(&["chart", "plotArea"]).expect("a plot area");
        let code = |el: &El| el.child("numFmt").and_then(|f| f.attr("formatCode")).map(str::to_string);
        plot.kids("valAx").filter_map(code).collect::<Vec<_>>()
    };
    assert_eq!(codes(&|_| {}), ["General", "General"]);
    assert_eq!(codes(&|ch| ch.kind = ChartKind::ColumnStacked), ["General", "General"]);
    assert_eq!(codes(&|ch| ch.kind = ChartKind::ColumnStacked100), ["0%", "0%"]);
    assert_eq!(codes(&|ch| (ch.kind, ch.axes.y.number_format) = (ChartKind::LineStacked100, Some("0.0".into()))), ["0.0", "0%"]);
    // Only the axis of the stack.
    assert_eq!(codes(&|ch| (ch.kind, ch.series[0].kind) = (ChartKind::Combo, Some(ChartKind::AreaStacked100))), ["0%", "General"]);
}

#[test]
fn an_axis_says_the_side_where_it_stands() {
    let sides = |change: &dyn Fn(&mut Chart)| {
        let mut ch = made(true);
        change(&mut ch);
        let (root, _) = again(&ch);
        let plot = root.path(&["chart", "plotArea"]).expect("a plot area");
        let side = |el: &El| el.child_val("axPos").map(str::to_string);
        plot.children.iter().filter(|el| el.name.ends_with("Ax") && el.child_val("delete") == Some("0")).filter_map(side).collect::<Vec<_>>()
    };
    assert_eq!(sides(&|_| {}), ["b", "l", "r"]);
    assert_eq!(sides(&|ch| ch.axes.x.reversed = true), ["b", "r", "l"]);
    assert_eq!(sides(&|ch| ch.axes.y.reversed = true), ["t", "l", "r"]);
    assert_eq!(sides(&|ch| ch.axes.y.crosses = AxisCrosses::Max), ["b", "r", "r"]);
    assert_eq!(sides(&|ch| (ch.kind, ch.axes.x.reversed) = (ChartKind::BarClustered, true))[..2], ["l", "t"]);
}

#[test]
fn the_kinds_of_2016_keep_what_their_axes_say() {
    let back = |ch: &Chart| {
        let xml = write_chartex(&Workbook::default(), 0, ch, &mut Vec::new());
        read_chartex(&parse(xml.as_bytes()).expect("well-formed")).expect("a chart")
    };
    let mut ch = Chart { kind: ChartKind::Waterfall, ..made(false) };
    ch.series.truncate(1);
    assert_eq!(back(&ch).axes, ch.axes);
    // What such an axis can have: no other end, place or logarithm.
    for axis in each() {
        let named = axis.unit.as_ref().is_none_or(|unit| unit.named().is_some());
        if axis.reversed || axis.log_base.is_some() || axis.crosses != AxisCrosses::Auto || axis.labels == AxisLabels::High || !named {
            continue;
        }
        let labels = if axis.labels == AxisLabels::NextTo { AxisLabels::Low } else { axis.labels };
        ch.axes.y = ChartAxis { labels, ..axis };
        ch.axes.x = ChartAxis { grid: true, line: Some(true), marks: AxisMarks::Out, ..ChartAxis::default() };
        let read = back(&ch);
        assert_eq!(read.axes, ch.axes);
        assert_eq!(read.gridlines, ch.gridlines);
    }
    ch.kind = ChartKind::Pareto;
    (ch.axes.y2.hidden, ch.gridlines) = (true, false);
    let read = back(&ch);
    assert_eq!((read.axes.y2.hidden, read.gridlines), (true, false));
    [ch.x_title, ch.y_title, ch.y2_title] = [None, Some("Count".into()), Some("Part of all".into())];
    let read = back(&ch);
    assert_eq!([read.x_title, read.y_title, read.y2_title], [ch.x_title.clone(), ch.y_title.clone(), ch.y2_title.clone()]);
}
