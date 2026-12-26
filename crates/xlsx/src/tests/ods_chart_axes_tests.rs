//! The axes and the bars of a chart in an OpenDocument spreadsheet: read as LibreOffice takes them, and written so that it, and this
//! program, draw them as they were.

use gridcraft_model::{AxisCrosses, AxisLabels, AxisMarks, AxisUnit, BarSpacing, Chart, ChartAxis, ChartKind, Color, Series, Workbook};

use super::ods_chart_tests::{content_of, file_with, object};
use super::ods_objects_tests::{chart, data_sheet, series, workbook};
use crate::{read_ods, write_ods, write_ods_report};

/// The chart of a file whose first axes have these properties, `more` in their elements, and one series in `class`.
fn read(class: &str, [x, y]: [&str; 2], [in_x, in_y]: [&str; 2]) -> Chart {
    let style = |name: &str, props: &str| {
        let (props, line) = props.split_once('|').unwrap_or((props, ""));
        format!(
            "<style:style style:name=\"{name}\" style:family=\"chart\" style:data-style-name=\"N7\"><style:chart-properties {props}/>\
             <style:graphic-properties {line}/></style:style>"
        )
    };
    let format = "<number:percentage-style style:name=\"N7\"><number:number number:decimal-places=\"1\" number:min-decimal-places=\"1\" number:min-integer-digits=\"1\"/>\
                  <number:text>%</number:text></number:percentage-style>";
    let body = format!(
        "<chart:plot-area>\
         <chart:axis chart:dimension=\"x\" chart:name=\"primary-x\" chart:style-name=\"x\">{in_x}<chart:categories table:cell-range-address=\"Sheet1.A2:Sheet1.A4\"/></chart:axis>\
         <chart:axis chart:dimension=\"y\" chart:name=\"primary-y\" chart:style-name=\"y\">{in_y}</chart:axis>\
         <chart:series chart:values-cell-range-address=\"Sheet1.B2:Sheet1.B4\" chart:class=\"chart:{class}\"/></chart:plot-area>"
    );
    let styles = format!("{format}{}{}", style("x", x), style("y", y));
    read_ods(&file_with(object(class, &styles, &body), &[])).expect("read").0.sheets[0].charts[0].clone()
}

/// An axis with nothing said of it but that it is there, with its labels, without marks.
fn plain() -> ChartAxis {
    ChartAxis { line: Some(true), labels: AxisLabels::NextTo, ..ChartAxis::default() }
}

const LABELS: &str = "chart:display-label=\"true\" chart:tick-marks-major-outer=\"false\"";

#[test]
fn everything_an_axis_says_is_read() {
    let ch = read(
        "bar",
        [
            &format!(
                "{LABELS} chart:reverse-direction=\"true\" chart:axis-position=\"end\" chart:axis-label-position=\"outside-end\"|draw:stroke=\"none\""
            ),
            &format!(
                "{LABELS} chart:minimum=\"-2\" chart:maximum=\"40.5\" chart:interval-major=\"10\" chart:interval-minor-divisor=\"4\" \
                 chart:tick-marks-major-inner=\"true\" chart:tick-marks-minor-inner=\"true\" chart:tick-marks-minor-outer=\"true\" \
                 chart:axis-position=\"2\" chart:axis-label-position=\"outside-start\" chart:link-data-style-to-source=\"false\" \
                 loext:display-units=\"true\" loext:display-units-built-in-unit=\"thousands\" chart:gap-width=\"60\" chart:overlap=\"-20\""
            ),
        ],
        ["<chart:grid chart:class=\"major\"/>", "<chart:grid chart:class=\"minor\"/>"],
    );
    let x = ChartAxis { line: Some(false), reversed: true, crosses: AxisCrosses::Max, labels: AxisLabels::High, grid: true, ..plain() };
    let y = ChartAxis {
        min: Some(-2.0),
        max: Some(40.5),
        major: Some(10.0),
        minor: Some(2.5),
        marks: AxisMarks::In,
        minor_marks: AxisMarks::Cross,
        crosses: AxisCrosses::At(2.0),
        labels: AxisLabels::Low,
        number_format: Some("0.0%".into()),
        unit: Some(AxisUnit { factor: 1000.0, label: Some(String::new()) }),
        minor_grid: true,
        ..plain()
    };
    assert_eq!((&ch.axes.x, &ch.axes.y), (&x, &y));
    assert_eq!((ch.gridlines, ch.bars[0]), (false, BarSpacing { gap: Some(60), overlap: Some(-20) }));

    // The steps of a logarithmic scale are powers of ten.
    let logarithmic = |step: &str| read("line", [LABELS, &format!("{LABELS} chart:logarithmic=\"true\"{step}")], ["", ""]).axes.y;
    assert_eq!((logarithmic("").log_base, logarithmic("").major), (Some(10.0), None));
    assert_eq!(logarithmic(" chart:interval-major=\"2\"").major, Some(100.0));
}

#[test]
fn an_axis_is_what_libreoffice_takes_it_for_when_its_file_is_silent() {
    let ch = read("bar", ["", ""], ["", ""]);
    let silent = ChartAxis { labels: AxisLabels::None, marks: AxisMarks::Out, ..plain() };
    assert_eq!((&ch.axes.x, &ch.axes.y), (&silent, &silent));
    // The bars of LibreOffice are wider than those of Excel.
    assert_eq!(ch.bars[0].gap(ChartKind::ColumnClustered), 100);
    // The format of the cells is theirs, unless the axis has one of its own.
    assert_eq!(ch.axes.y.number_format, None);
    // An axis that is not there is not shown.
    let body = "<chart:plot-area><chart:axis chart:dimension=\"y\" chart:name=\"primary-y\"/>\
                <chart:series chart:values-cell-range-address=\"Sheet1.B2:Sheet1.B4\" chart:class=\"chart:bar\"/></chart:plot-area>";
    let ch = read_ods(&file_with(object("bar", "", body), &[])).expect("read").0.sheets[0].charts[0].clone();
    assert!(ch.axes.x.hidden && !ch.axes.y.hidden);
    let ch = read("bar", ["chart:visible=\"false\"", ""], ["", ""]);
    assert!(ch.axes.x.hidden && !ch.axes.y.hidden);
}

#[test]
fn categories_of_lines_stand_on_the_marks_unless_the_first_one_is_before_them() {
    let on_marks = |class: &str, more: &str| read(class, [&format!("{LABELS}{more}"), LABELS], ["", ""]).axes.x.on_marks;
    assert!(on_marks("line", "") && on_marks("area", ""));
    assert!(!on_marks("line", " loext:major-origin=\"0.5\"") && !on_marks("bar", ""));
}

/// Two series of `kind`, the second one on the second axis when `second`.
fn made(kind: ChartKind, second: bool) -> Chart {
    let mut list: Vec<Series> = ["B", "C"].map(|c| series(&format!("Data!${c}$1"), "Data!$A$2:$A$4", &format!("Data!${c}$2:${c}$4"))).into();
    list[1].secondary = second;
    chart(1, kind, "A6", Some("A title"), list)
}

fn with(chart: &Chart) -> Workbook {
    let mut sheet = data_sheet("Data");
    sheet.charts = vec![chart.clone()];
    workbook(vec![sheet])
}

fn back(chart: &Chart) -> Chart {
    read_ods(&write_ods(&with(chart)).expect("written")).expect("read").0.sheets[0].charts[0].clone()
}

/// One axis for each thing that one can have there besides the usual.
fn each() -> Vec<ChartAxis> {
    let of = |change: &dyn Fn(&mut ChartAxis)| {
        let mut axis = plain();
        change(&mut axis);
        axis
    };
    let mut all = vec![
        of(&|a| a.hidden = true),
        of(&|a| a.line = Some(false)),
        of(&|a| a.reversed = true),
        of(&|a| (a.min, a.max) = (Some(-3.5), Some(12.25))),
        of(&|a| (a.major, a.minor) = (Some(8.0), Some(2.0))),
        of(&|a| (a.log_base, a.min, a.major) = (Some(10.0), Some(0.01), Some(100.0))),
        of(&|a| a.number_format = Some("0.00%".into())),
        of(&|a| a.number_format = Some("#,##0.0\" kg\"".into())),
        of(&|a| a.unit = Some(AxisUnit { factor: 1e6, label: Some(String::new()) })),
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
        let mut ch = made(ChartKind::ColumnClustered, true);
        ch.axes.y = axis.clone();
        ch.axes.y2 = ChartAxis { grid: true, ..axis.clone() };
        ch.axes.x = ChartAxis { min: None, max: None, major: None, minor: None, log_base: None, number_format: None, unit: None, grid: true, ..axis };
        assert_eq!(back(&ch).axes, ch.axes);
    }
    for kind in [ChartKind::BarClustered, ChartKind::Scatter, ChartKind::Area, ChartKind::Radar] {
        for axis in each() {
            let mut ch = made(kind, false);
            (ch.axes.x.reversed, ch.axes.y) = (kind != ChartKind::Radar, axis);
            let read = back(&ch).axes;
            assert_eq!((read.y, read.x.reversed), (ch.axes.y, ch.axes.x.reversed), "{kind:?}");
        }
    }
    for on_marks in [false, true] {
        let mut ch = made(ChartKind::Line, false);
        ch.axes.x.on_marks = on_marks;
        assert_eq!(back(&ch).axes.x.on_marks, on_marks);
    }
}

#[test]
fn each_axis_has_its_own_name() {
    let mut ch = made(ChartKind::ColumnClustered, true);
    let names = ["Months", "Money", "Share & more"].map(|name| Some(name.to_string()));
    [ch.x_title, ch.y_title, ch.y2_title] = names.clone();
    let read = back(&ch);
    assert_eq!([read.x_title, read.y_title, read.y2_title], names);
    ch.y_title = None;
    let read = back(&ch);
    assert_eq!((read.y_title, read.y2_title.as_deref()), (None, Some("Share & more")));
    // There is no such axis without a series on it.
    ch.series[1].secondary = false;
    assert_eq!(back(&ch).y2_title, None);
}

#[test]
fn what_a_file_cannot_say_of_an_axis_is_told() {
    let report = |change: &dyn Fn(&mut ChartAxis)| {
        let mut ch = made(ChartKind::ColumnClustered, false);
        change(&mut ch.axes.y);
        write_ods_report(&with(&ch), &|_, _| String::new()).expect("written").1.join("; ")
    };
    assert_eq!(report(&|_| {}), "");
    assert!(report(&|a| a.log_base = Some(2.0)).contains("logarithmic axes"));
    assert!(report(&|a| a.unit = Some(AxisUnit { factor: 12.0, label: None })).contains("units of chart axes"));
    let steps = |major, minor| report(&|a| (a.major, a.minor) = (major, Some(minor)));
    assert_eq!((steps(Some(10.0), 2.5), steps(Some(0.3), 0.1), steps(Some(1000.0), 1.0)), Default::default());
    for (major, minor) in [(Some(10.0), 4.0), (Some(10.0), 40.0), (Some(1e6), 1.0), (None, 4.0)] {
        assert!(steps(major, minor).contains("small steps of chart axes"), "{major:?} {minor}");
    }
    // The labels of another base stay at its powers.
    let mut ch = made(ChartKind::ColumnClustered, false);
    ch.axes.y.log_base = Some(100.0);
    let read = back(&ch).axes.y;
    assert_eq!((read.log_base, read.major), (Some(10.0), Some(100.0)));
}

#[test]
fn bars_read_back_as_they_were_written() {
    use ChartKind::*;
    for kind in [ColumnClustered, BarClustered, ColumnStacked, BarStacked100] {
        for (gap, overlap) in [(None, None), (Some(0), Some(-100)), (Some(500), Some(100)), (Some(219), Some(-27)), (Some(100), Some(0))] {
            let mut ch = made(kind, false);
            ch.bars[0] = BarSpacing::new(gap, overlap, kind);
            assert_eq!(back(&ch).bars[0], ch.bars[0], "{kind:?} {gap:?} {overlap:?}");
        }
    }
    // Each axis has its own, and they can stand beside each other.
    let mut ch = made(ColumnClustered, true);
    ch.bars = [BarSpacing::new(Some(20), None, ColumnClustered), BarSpacing::new(Some(300), Some(50), ColumnClustered)];
    let read = back(&ch);
    assert_eq!((read.bars, read.plotted.side_by_side), (ch.bars, false));
    ch.plotted.side_by_side = true;
    assert!(back(&ch).plotted.side_by_side);
}

#[test]
fn a_chart_whose_points_vary_has_each_colour_in_its_file() {
    let mut ch = made(ChartKind::ColumnClustered, false);
    ch.series.truncate(1);
    ch.vary = Some(true);
    let theme = &with(&ch).theme;
    let rgb = |color: &Color| color.resolve(theme).expect("a colour");
    // The first one has the colour of the series, which is no colour of its own.
    let points = back(&ch).series[0].points.clone();
    assert_eq!(points.iter().map(|(at, color)| (*at, rgb(color))).collect::<Vec<_>>(), [1, 2].map(|at| (at as u32, theme.series_color(at))));
    // A pie whose slices do not vary has them all in the colour of its series.
    let mut ch = made(ChartKind::Pie, false);
    ch.series.truncate(1);
    (ch.vary, ch.series[0].color) = (Some(false), Some(Color::rgb(0, 0x80, 0x40)));
    let xml = content_of(&write_ods(&with(&ch)).expect("written"));
    assert_eq!(xml.matches("<chart:data-point").count(), 3, "{xml}");
    assert!(back(&ch).series[0].points.iter().all(|(_, color)| rgb(color) == [0, 0x80, 0x40]), "{:?}", back(&ch).series[0].points);
}
