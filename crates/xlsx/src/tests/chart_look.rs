//! A chart made here says in its file how it looks, so that Excel draws it as it is drawn here.

use gridcraft_model::{Chart, ChartDataTable, ChartKind, Color, LegendPos, Series, Workbook};

use super::ods_objects_tests::{chart, data_sheet, series, workbook};
use super::package_check::parts_of;
use crate::xml::{El, parse};
use crate::{read_xlsx, write_xlsx};

const KINDS: [ChartKind; 20] = [
    ChartKind::ColumnClustered,
    ChartKind::ColumnStacked,
    ChartKind::ColumnStacked100,
    ChartKind::BarClustered,
    ChartKind::BarStacked,
    ChartKind::BarStacked100,
    ChartKind::Line,
    ChartKind::LineMarkers,
    ChartKind::LineStacked,
    ChartKind::LineStacked100,
    ChartKind::Area,
    ChartKind::AreaStacked,
    ChartKind::AreaStacked100,
    ChartKind::Pie,
    ChartKind::Doughnut,
    ChartKind::Scatter,
    ChartKind::ScatterLines,
    ChartKind::Radar,
    ChartKind::Bubble,
    ChartKind::Stock,
];

fn full(kind: ChartKind) -> Chart {
    let columns = if kind == ChartKind::Stock { &["B", "C", "D"][..] } else { &["B", "C"] };
    let mut list: Vec<Series> = columns.iter().map(|c| series(&format!("Data!${c}$1"), "Data!$A$2:$A$4", &format!("Data!${c}$2:${c}$4"))).collect();
    if kind == ChartKind::Bubble {
        list.iter_mut().for_each(|s| s.bubble_sizes = Some(s.values.clone()));
    }
    Chart {
        data_labels: true,
        x_title: Some("Across".into()),
        y_title: Some("Up".into()),
        y2_title: None,
        legend: LegendPos::Bottom,
        data_table: Some(ChartDataTable::default()),
        ..chart(1, kind, "A6", Some("A title"), list)
    }
}

fn book(chart: Chart) -> Workbook {
    let mut sheet = data_sheet("Data");
    sheet.charts = vec![chart];
    workbook(vec![sheet])
}

fn written(chart: Chart) -> (El, Chart) {
    let bytes = write_xlsx(&book(chart)).expect("written");
    let (_, data) = parts_of(&bytes).into_iter().find(|(name, _)| name.starts_with("xl/charts/chart")).expect("a chart part");
    let (back, _) = read_xlsx(&bytes).expect("reads");
    (parse(&data).expect("xml"), back.sheets[0].charts[0].clone())
}

/// Every element `name` at or below `el`.
fn all<'a>(el: &'a El, name: &str, out: &mut Vec<&'a El>) {
    if el.name == name {
        out.push(el);
    }
    for kid in &el.children {
        all(kid, name, out);
    }
}

fn found<'a>(el: &'a El, name: &str) -> Vec<&'a El> {
    let mut out = Vec::new();
    all(el, name, &mut out);
    out
}

/// Where a label may stand in each kind of chart (ISO/IEC 29500-1, 21.2.2.48): Excel takes a file with another place for a damaged one.
fn places(group: &str, grouping: Option<&str>) -> &'static [&'static str] {
    match (group, grouping) {
        ("barChart", Some("clustered")) => &["ctr", "inBase", "inEnd", "outEnd"],
        ("barChart", _) => &["ctr", "inBase", "inEnd"],
        ("lineChart" | "scatterChart" | "bubbleChart", _) => &["b", "ctr", "l", "r", "t"],
        ("pieChart", _) => &["bestFit", "ctr", "inEnd", "outEnd"],
        _ => &[],
    }
}

#[test]
fn every_kind_of_chart_reads_back_as_it_was_written() {
    for kind in KINDS {
        // The lines and bodies of a stock chart are those of its days: its series have no colours.
        for own in [None, (kind != ChartKind::Stock).then(|| Color::rgb(0x12, 0x80, 0x40))] {
            let mut chart = full(kind);
            chart.series.iter_mut().for_each(|s| s.color = own);
            let (_, back) = written(chart.clone());
            assert_eq!(back.kind, kind);
            assert_eq!(back.series, chart.series, "{kind:?} {own:?}");
            assert_eq!(
                (back.title, back.x_title, back.y_title),
                if matches!(kind, ChartKind::Pie | ChartKind::Doughnut) {
                    (chart.title, None, None)
                } else {
                    (chart.title, chart.x_title, chart.y_title)
                },
                "{kind:?}"
            );
        }
    }
}

#[test]
fn labels_stand_where_their_kind_of_chart_lets_them() {
    for kind in KINDS {
        let (space, _) = written(full(kind));
        let plot = space.path(&["chart", "plotArea"]).expect("a plot area");
        let mut labels = 0;
        for group in plot.children.iter().filter(|e| e.name.ends_with("Chart")) {
            let grouping = group.child_val("grouping");
            for place in found(group, "dLblPos") {
                labels += 1;
                let place = place.attr("val").expect("a place");
                assert!(places(&group.name, grouping).contains(&place), "{kind:?}: {place}");
            }
        }
        assert_eq!(labels > 0, !places_of(kind).is_empty(), "{kind:?}");
    }
}

fn places_of(kind: ChartKind) -> &'static [&'static str] {
    use ChartKind::*;
    match kind {
        Area | AreaStacked | AreaStacked100 | Doughnut | Radar | Stock => &[],
        _ => &["some"],
    }
}

#[test]
fn a_chart_says_how_its_text_and_its_lines_look() {
    for kind in KINDS {
        let (space, _) = written(full(kind));
        // The chart's own letters and frame, for whatever says nothing about its own.
        for part in ["spPr", "txPr"] {
            assert!(space.child(part).is_some(), "{kind:?}: {part}");
        }
        for name in ["majorGridlines", "catAx", "valAx", "legend", "plotArea", "dTable", "hiLowLines"] {
            for el in found(&space, name) {
                assert!(el.child("spPr").is_some(), "{kind:?}: {name}");
            }
        }
        for title in found(&space, "title") {
            let sizes = found(title, "defRPr");
            assert!(!sizes.is_empty() && sizes.iter().all(|e| e.attr("sz").is_some() && e.attr("b") == Some("0")), "{kind:?}");
        }
    }
}

#[test]
fn the_title_of_an_upright_axis_is_read_upwards() {
    let turned = |kind: ChartKind| -> Vec<(String, bool)> {
        let (space, _) = written(full(kind));
        let plot = space.path(&["chart", "plotArea"]).expect("a plot area");
        plot.children
            .iter()
            .filter(|e| e.name.ends_with("Ax"))
            .filter_map(|axis| {
                let body = found(axis.child("title")?, "bodyPr").first()?.attr("rot").is_some();
                Some((axis.child_val("axPos")?.to_string(), body))
            })
            .collect()
    };
    for kind in [ChartKind::ColumnClustered, ChartKind::BarClustered, ChartKind::Scatter] {
        let axes = turned(kind);
        assert_eq!(axes.len(), 2, "{kind:?}");
        for (side, upright) in axes {
            assert_eq!(upright, matches!(side.as_str(), "l" | "r"), "{kind:?}: {side}");
        }
    }
}

#[test]
fn a_line_through_points_has_marks_or_none() {
    for unmarked in [false, true] {
        let mut chart = full(ChartKind::ScatterLines);
        chart.series.iter_mut().for_each(|s| s.unmarked = unmarked);
        let (space, back) = written(chart);
        assert!(back.series.iter().all(|s| s.unmarked == unmarked));
        for ser in found(&space, "ser") {
            let symbol = ser.path(&["marker", "symbol"]).and_then(|m| m.attr("val"));
            assert_eq!(symbol == Some("none"), unmarked);
        }
    }
}

#[test]
fn the_line_around_a_column_is_not_its_colour() {
    let look = |fill: &str| {
        let bytes = write_xlsx(&book(full(ChartKind::ColumnClustered))).expect("written");
        let (name, data) = parts_of(&bytes).into_iter().find(|(name, _)| name.starts_with("xl/charts/chart")).expect("a chart part");
        let outline = format!("<c:spPr>{fill}<a:ln w=\"9525\"><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></a:ln></c:spPr>");
        let part = String::from_utf8(data).expect("text");
        let part = part.replacen("<c:invertIfNegative val=\"0\"/>", &format!("{outline}<c:invertIfNegative val=\"0\"/>"), 1);
        assert!(part.contains(&outline));
        let (back, _) = read_xlsx(&super::package_check::with_part(&bytes, &name, part.as_bytes())).expect("reads");
        back.sheets[0].charts[0].series[0].color
    };
    assert_eq!(look(""), None);
    // Of a hollow one the line is all that shows.
    assert_eq!(look("<a:noFill/>"), Some(Color::rgb(0xFF, 0, 0)));
}

#[test]
fn a_title_that_is_the_name_of_the_series_stays_automatic() {
    for kind in [ChartKind::ColumnClustered, ChartKind::Pie] {
        let mut chart = full(kind);
        chart.title = None;
        chart.series.truncate(1);
        let (space, back) = written(chart.clone());
        assert!(space.path(&["chart", "title", "txPr"]).is_some() && space.path(&["chart", "title", "tx"]).is_none(), "{kind:?}");
        assert_eq!(back.title, None);
        // One that was turned off stays so.
        chart.title = Some(String::new());
        let (space, back) = written(chart);
        assert!(space.path(&["chart", "title"]).is_none());
        assert_eq!(back.title.as_deref(), Some(""));
    }
}
