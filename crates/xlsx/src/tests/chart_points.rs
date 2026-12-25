//! Points of a chart with a colour of their own, and the shades of the theme's colours a chart or a shape can have.

use gridcraft_model::{Chart, ChartKind, Color, Series, Workbook};

use super::ods_objects_tests::{chart, data_sheet, series, workbook};
use super::package_check::{parts_of, with_part};
use crate::drawing::theme_tint;
use crate::{read_xlsx, write_xlsx};

fn one(kind: ChartKind) -> Chart {
    chart(1, kind, "A6", Some("Points"), vec![series("Plan", "Data!$A$2:$A$4", "Data!$B$2:$B$4")])
}

fn book(charts: Vec<Chart>) -> Workbook {
    let mut sheet = data_sheet("Data");
    sheet.charts = charts;
    workbook(vec![sheet])
}

fn points(bytes: &[u8]) -> Vec<Vec<(u32, Color)>> {
    let (wb, _) = read_xlsx(bytes).expect("reads");
    wb.sheets[0].charts.iter().map(|chart| chart.series[0].points.clone()).collect()
}

/// The chart part of a workbook with one chart.
fn part(bytes: &[u8]) -> String {
    let (_, data) = parts_of(bytes).into_iter().find(|(name, _)| name.starts_with("xl/charts/chart")).expect("a chart part");
    String::from_utf8(data).expect("text")
}

#[test]
fn the_colour_of_one_point_is_kept_in_every_kind_of_chart() {
    let red = Color::rgb(0xC0, 0x10, 0x20);
    let kinds = [
        ChartKind::ColumnClustered,
        ChartKind::BarStacked,
        ChartKind::Pie,
        ChartKind::Doughnut,
        ChartKind::Line,
        ChartKind::LineMarkers,
        ChartKind::Scatter,
        ChartKind::ScatterLines,
        ChartKind::Radar,
        ChartKind::Area,
        ChartKind::Bubble,
    ];
    let charts = kinds
        .map(|kind| Chart { series: vec![Series { points: vec![(0, red), (2, Color::rgb(1, 2, 3))], ..one(kind).series.remove(0) }], ..one(kind) });
    let bytes = write_xlsx(&book(charts.to_vec())).expect("written");
    for (kind, points) in kinds.iter().zip(points(&bytes)) {
        assert_eq!(points, [(0, red), (2, Color::rgb(1, 2, 3))], "{kind:?}");
    }
}

#[test]
fn a_point_of_a_line_has_a_mark_only_where_its_series_has_them() {
    let point = |kind: ChartKind| {
        let unmarked = kind == ChartKind::ScatterLines;
        let series = Series { points: vec![(1, Color::rgb(1, 2, 3))], unmarked, ..one(kind).series.remove(0) };
        let line = Chart { series: vec![series], ..one(kind) };
        let part = part(&write_xlsx(&book(vec![line])).expect("written"));
        let (_, point) = part.split_once("<c:dPt>").expect("a point");
        point.split("</c:dPt>").next().unwrap_or_default().to_string()
    };
    for kind in [ChartKind::Line, ChartKind::ScatterLines] {
        let point = point(kind);
        assert!(
            point.contains("<c:symbol val=\"none\"/>")
                && point.contains("<c:spPr><a:ln w=\"28575\" cap=\"rnd\"><a:solidFill><a:srgbClr val=\"010203\"/>"),
            "{point}"
        );
    }
    let mark = point(ChartKind::LineMarkers);
    let (mark, line) = mark.split_once("</c:marker>").expect("a mark");
    assert!(mark.contains("<c:spPr><a:solidFill><a:srgbClr val=\"010203\"/>") && !line.contains("<a:ln"), "{mark}{line}");
}

#[test]
fn the_outline_of_a_column_is_not_its_colour() {
    let bytes = write_xlsx(&book(vec![one(ChartKind::ColumnClustered)])).expect("written");
    let outline = "<c:dPt><c:idx val=\"1\"/><c:spPr><a:ln><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></a:ln></c:spPr></c:dPt>";
    let chart = part(&bytes).replacen("<c:invertIfNegative val=\"0\"/>", &format!("<c:invertIfNegative val=\"0\"/>{outline}"), 1);
    assert!(chart.contains(outline));
    assert!(points(&with_part(&bytes, "xl/charts/chart1.xml", chart.as_bytes()))[0].is_empty());
}

#[test]
fn a_slice_that_is_not_drawn_is_kept() {
    let mut gauge = one(ChartKind::Doughnut);
    gauge.series[0].points = vec![(2, Color::Auto)];
    let bytes = write_xlsx(&book(vec![gauge])).expect("written");
    assert!(part(&bytes).contains("<c:dPt><c:idx val=\"2\"/><c:bubble3D val=\"0\"/><c:spPr><a:noFill/>"), "{}", part(&bytes));
    assert_eq!(points(&bytes), [[(2, Color::Auto)]]);
}

#[test]
fn slices_in_the_colours_they_have_anyway_have_none_of_their_own() {
    // Excel states the colour of every slice of a pie it makes.
    let slice = |at: usize, color: &str| {
        format!("<c:dPt><c:idx val=\"{at}\"/><c:bubble3D val=\"0\"/><c:spPr><a:solidFill>{color}</a:solidFill></c:spPr></c:dPt>")
    };
    let accents: String = (0..3).map(|at| slice(at, &format!("<a:schemeClr val=\"accent{}\"/>", at + 1))).collect();
    let plain = write_xlsx(&book(vec![one(ChartKind::Pie)])).expect("written");
    let with = |more: &str| {
        let before = part(&plain);
        let cat = before.find("<c:cat>").expect("the categories");
        let (head, tail) = before.split_at(cat);
        // The points are before the labels.
        let at = head.rfind("<c:dLbls>").unwrap_or(cat);
        let changed = format!("{}{more}{}{tail}", &head[..at], &head[at..]);
        with_part(&plain, "xl/charts/chart1.xml", changed.as_bytes())
    };
    assert!(points(&with(&accents))[0].is_empty());
    let lighter = slice(1, "<a:schemeClr val=\"accent2\"><a:lumMod val=\"60000\"/><a:lumOff val=\"40000\"/></a:schemeClr>");
    assert_eq!(points(&with(&lighter)), [[(1, Color::Theme(5, 400))]]);
}

#[test]
fn the_changes_of_a_theme_colour_are_its_tint() {
    let tint = |changes: &[(&str, i32)]| theme_tint(changes.iter().copied());
    // The five shades under each colour of Excel's colour picker.
    assert_eq!(tint(&[("lumMod", 20_000), ("lumOff", 80_000)]), 800);
    assert_eq!(tint(&[("lumMod", 40_000), ("lumOff", 60_000)]), 600);
    assert_eq!(tint(&[("lumMod", 60_000), ("lumOff", 40_000)]), 400);
    assert_eq!(tint(&[("lumMod", 75_000)]), -250);
    assert_eq!(tint(&[("lumMod", 50_000)]), -500);
    assert_eq!(tint(&[]), 0);
    // The palettes of a chart in one colour: darker and lighter, and nearer to black or white with the change.
    let shades = [30_000, 60_000, 90_000].map(|value| tint(&[("shade", value)]));
    assert!(shades[0] < shades[1] && shades[1] < shades[2] && shades[2] < 0, "{shades:?}");
    let tints = [30_000, 60_000, 90_000].map(|value| tint(&[("tint", value)]));
    assert!(tints[0] > tints[1] && tints[1] > tints[2] && tints[2] > 0, "{tints:?}");
    // What a drawing states otherwise (how opaque it is) is no shade, and no number is out of range.
    assert_eq!(tint(&[("alpha", 40_000), ("satMod", 200_000)]), 0);
    assert_eq!(tint(&[("lumOff", i32::MAX)]), 1000);
    assert_eq!(tint(&[("lumMod", i32::MIN)]), -1000);
}
