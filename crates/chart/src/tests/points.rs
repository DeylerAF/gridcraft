//! Points with a colour of their own, points that are not drawn, and charts that go the other way round.

use std::f32::consts::TAU;

use gridcraft_core::{CellRef, Value};
use gridcraft_model::{Chart, ChartKind, Color, LegendPos, Series, Workbook};

use super::super::*;
use super::{assert_sane, chart};

const RED: Color = Color::Rgb(0xC01020);
const RED_RGBA: Rgba = [0xC0, 0x10, 0x20, 0xFF];

/// Names in A, and three columns of numbers beside them.
fn book() -> Workbook {
    let mut wb = Workbook::new();
    let sheet = wb.sheet_mut(0).unwrap();
    for (row, name) in (0u32..).zip(["Ann", "Ben", "Cyd", "Dov"]) {
        sheet.set_value(CellRef::new(row, 0), Value::text(name));
        for col in 1..4u32 {
            sheet.set_value(CellRef::new(row, col), Value::Number(f64::from(10 * (row + 1) + col)));
        }
    }
    wb
}

fn series(column: char) -> Series {
    Series { name: Some(format!("Series {column}")), categories: Some("A1:A4".into()), values: format!("{column}1:{column}4"), ..Default::default() }
}

fn plain(kind: ChartKind, series: Vec<Series>) -> Chart {
    Chart { series, title: None, legend: LegendPos::None, data_labels: false, x_title: None, y_title: None, ..chart(kind) }
}

fn drawn(wb: &Workbook, chart: &Chart) -> Vec<Prim> {
    let data = resolve(wb, 0, chart);
    let prims = render(chart, &data, 400.0, 300.0, &ApproxMeasure);
    assert_sane(&prims, 400.0, 300.0);
    prims
}

/// The slices, as (inner radius, from, to, colour) in the order they are drawn.
fn wedges(prims: &[Prim]) -> Vec<(f32, f32, f32, Rgba)> {
    let wedge = |prim: &Prim| match prim {
        Prim::Wedge { r_inner, a0, a1, fill, .. } => Some((*r_inner, *a0, *a1, *fill)),
        _ => None,
    };
    prims.iter().filter_map(wedge).collect()
}

fn fills(prims: &[Prim]) -> Vec<Rgba> {
    let fill = |prim: &Prim| match prim {
        Prim::Rect { fill: Some(fill), .. } => Some(*fill),
        _ => None,
    };
    prims.iter().filter_map(fill).collect()
}

#[test]
fn a_point_is_drawn_in_the_colour_of_its_own() {
    let wb = book();
    for kind in [ChartKind::ColumnClustered, ChartKind::BarClustered, ChartKind::ColumnStacked] {
        let mut bars = plain(kind, vec![series('B')]);
        let before = fills(&drawn(&wb, &bars));
        bars.series[0].points = vec![(2, RED)];
        let after = fills(&drawn(&wb, &bars));
        let other: Vec<usize> = (0..before.len()).filter(|at| before[*at] != after[*at]).collect();
        assert_eq!((before.len(), other.len()), (after.len(), 1), "{kind:?}: one column has another colour");
        assert_eq!(after[other[0]], RED_RGBA);
    }
    for kind in [ChartKind::LineMarkers, ChartKind::Scatter] {
        let mut marks = plain(kind, vec![series('B')]);
        marks.series[0].points = vec![(1, RED)];
        let red = drawn(&wb, &marks).iter().filter(|prim| matches!(prim, Prim::Circle { fill: Some(fill), .. } if *fill == RED_RGBA)).count();
        assert_eq!(red, 1, "{kind:?}");
    }
    // The slices of every ring have the colours of their places, or their own.
    let mut rings = plain(ChartKind::Doughnut, vec![series('B'), series('C')]);
    rings.series[1].points = vec![(0, RED), (3, RED)];
    let mut colors: Vec<Rgba> = wedges(&drawn(&wb, &rings)).into_iter().map(|(.., fill)| fill).collect();
    // A slice that ends past the top is drawn in two parts.
    colors.dedup();
    let palette = resolve(&wb, 0, &rings).palette;
    assert_eq!(colors, [palette[0], palette[1], palette[2], palette[3], RED_RGBA, palette[1], palette[2], RED_RGBA]);
}

#[test]
fn a_point_keeps_its_colour_when_a_filter_hides_others() {
    let mut wb = book();
    let mut bars = plain(ChartKind::ColumnClustered, vec![series('B')]);
    bars.series[0].points = vec![(1, Color::rgb(0, 0, 1)), (3, RED)];
    let points = |wb: &Workbook, chart: &Chart| resolve(wb, 0, chart).series[0].points.clone();
    assert_eq!(points(&wb, &bars), [(1, [0, 0, 1, 0xFF]), (3, RED_RGBA)]);
    wb.sheet_mut(0).unwrap().rows.entry(1).or_default().hidden = true;
    assert_eq!(points(&wb, &bars), [(2, RED_RGBA)], "the last of four is the last of three, and a hidden one is not there");
    bars.plotted.hidden = true;
    assert_eq!(points(&wb, &bars).len(), 2);
    // Several areas, one of them along a row.
    bars.plotted.hidden = false;
    bars.series[0].values = "(B1:B4,B4:D4)".into();
    bars.series[0].points = vec![(0, RED), (1, RED), (3, RED), (4, RED), (6, RED), (7, RED)];
    wb.sheet_mut(0).unwrap().cols.entry(2).or_default().hidden = true;
    let at: Vec<usize> = points(&wb, &bars).into_iter().map(|(at, _)| at).collect();
    assert_eq!(at, [0, 2, 3, 4]);
}

#[test]
fn a_point_without_a_fill_is_not_drawn() {
    let wb = book();
    // A gauge: the lower half of a ring is there, and is not seen.
    let mut gauge = plain(ChartKind::Doughnut, vec![series('B')]);
    let all = wedges(&drawn(&wb, &gauge));
    gauge.series[0].points = vec![(3, Color::Auto)];
    assert_eq!(wedges(&drawn(&wb, &gauge)), all[..all.len() - 1]);
    let mut bars = plain(ChartKind::ColumnClustered, vec![series('B')]);
    let all = fills(&drawn(&wb, &bars)).len();
    bars.series[0].points = vec![(0, Color::Auto), (1, Color::Auto)];
    assert_eq!(fills(&drawn(&wb, &bars)).len(), all - 2);
    let mut bubbles = plain(ChartKind::Bubble, vec![Series { bubble_sizes: Some("C1:C4".into()), ..series('B') }]);
    let circles = |chart: &Chart| drawn(&wb, chart).iter().filter(|prim| matches!(prim, Prim::Circle { .. })).count();
    let all = circles(&bubbles);
    bubbles.series[0].points = vec![(1, Color::Auto)];
    assert_eq!(circles(&bubbles), all - 1);
    // What it says is still there, in letters that are read on the chart.
    bars.data_labels = true;
    bars.kind = ChartKind::ColumnStacked;
    let labels: Vec<(String, Rgba)> = drawn(&wb, &bars)
        .into_iter()
        .filter_map(|prim| match prim {
            Prim::Text { text, color, .. } if text == "11" => Some((text, color)),
            _ => None,
        })
        .collect();
    assert!(matches!(labels.as_slice(), [(_, [dark, ..])] if *dark < 0x80), "{labels:?}");
}

#[test]
fn a_round_chart_goes_the_other_way_round() {
    let wb = book();
    for (kind, first) in [(ChartKind::Pie, 0), (ChartKind::Pie, 90), (ChartKind::Doughnut, 200)] {
        let mut pie = plain(kind, vec![series('B')]);
        pie.first_slice_angle = first;
        let forth = wedges(&drawn(&wb, &pie));
        pie.plotted.counterclockwise = true;
        let back = wedges(&drawn(&wb, &pie));
        let start = f32::from(first) * TAU / 360.0;
        let sizes = |all: &[(f32, f32, f32, Rgba)]| {
            let mut sizes: Vec<(Rgba, f32)> = Vec::new();
            for (_, a0, a1, fill) in all {
                match sizes.last_mut().filter(|(last, _)| last == fill) {
                    Some((_, size)) => *size += a1 - a0,
                    None => sizes.push((*fill, a1 - a0)),
                }
            }
            sizes
        };
        for ((fill, size), (other, as_large)) in sizes(&forth).into_iter().zip(sizes(&back)) {
            assert!(fill == other && (size - as_large).abs() < 1e-3, "{kind:?} from {first}: the same slices in the same order");
        }
        // The first slice ends where it started before, and the last one starts there.
        let touches = |(_, a0, a1, _): &(f32, f32, f32, Rgba), at: f32| {
            [a0, a1].iter().any(|a| ((*a - at).rem_euclid(TAU)).min((at - *a).rem_euclid(TAU)) < 1e-3)
        };
        assert!(touches(&back[0], start) && touches(back.last().unwrap(), start), "{kind:?} from {first}: {back:?}");
        assert_ne!(forth[0], back[0]);
    }
    // In a radar chart the second spoke is on the other side.
    let mut radar = plain(ChartKind::Radar, vec![series('B')]);
    let label = |chart: &Chart, name: &str| {
        drawn(&wb, chart).into_iter().find_map(|prim| match prim {
            Prim::Text { x, text, .. } if text == name => Some(x),
            _ => None,
        })
    };
    let (ben, dov) = (label(&radar, "Ben").unwrap(), label(&radar, "Dov").unwrap());
    radar.plotted.counterclockwise = true;
    assert!(ben > dov && label(&radar, "Ben").unwrap() < label(&radar, "Dov").unwrap());
}

#[test]
fn the_first_series_is_in_front_or_around_the_others_when_the_chart_says_so() {
    let wb = book();
    let mut rings = plain(ChartKind::Doughnut, vec![series('B'), series('C')]);
    let inside = |chart: &Chart| {
        let all = wedges(&drawn(&wb, chart));
        (all[0].0, all.last().unwrap().0)
    };
    let (first, last) = inside(&rings);
    assert!(first < last, "the first ring is the inner one");
    rings.plotted.first_in_front = true;
    assert_eq!(inside(&rings), (last, first));

    let mut areas = plain(ChartKind::Area, vec![series('B'), series('C'), series('D')]);
    let order = |chart: &Chart| -> Vec<Rgba> {
        let area = |prim: Prim| match prim {
            Prim::Polygon { fill, .. } => Some(fill),
            _ => None,
        };
        drawn(&wb, chart).into_iter().filter_map(area).collect()
    };
    let mut colors = order(&areas);
    assert_eq!(colors.len(), 3);
    areas.plotted.first_in_front = true;
    colors.reverse();
    assert_eq!(order(&areas), colors);
}
