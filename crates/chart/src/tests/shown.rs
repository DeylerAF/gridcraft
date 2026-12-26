//! What charts and sparklines plot of their cells, and the looks of sparklines.

use std::sync::Arc;

use gridcraft_core::{CellRef, Value};
use gridcraft_model::{
    Chart, ChartKind, Color, Plotted, Series, Sparkline, SparklineAxis, SparklineColors, SparklineEmpty, SparklineGroup, SparklineKind,
    SparklineLook, Workbook,
};

use super::super::*;
use super::{assert_sane, chart};

fn at(cell: &str) -> CellRef {
    CellRef::parse(cell).unwrap()
}

/// A list of months with a year beside each first one, and two columns of amounts.
fn book() -> Workbook {
    let mut wb = Workbook::new();
    let sh = wb.sheet_mut(0).unwrap();
    for (row, (year, month, sold, back)) in
        [("2025", "Nov", 10.0, 1.0), ("", "Dec", 20.0, 2.0), ("2026", "Jan", 30.0, 3.0), ("", "Feb", 40.0, 4.0), ("", "Mar", 50.0, 5.0)]
            .into_iter()
            .enumerate()
    {
        let row = row as u32;
        if !year.is_empty() {
            sh.set_value(CellRef::new(row, 0), Value::text(year));
        }
        sh.set_value(CellRef::new(row, 1), Value::text(month));
        sh.set_value(CellRef::new(row, 2), Value::Number(sold));
        sh.set_value(CellRef::new(row, 3), Value::Number(back));
    }
    wb
}

fn hide(wb: &mut Workbook, rows: &[u32], cols: &[u32]) {
    let sh = wb.sheet_mut(0).unwrap();
    rows.iter().for_each(|row| sh.rows.entry(*row).or_default().hidden = true);
    cols.iter().for_each(|col| sh.cols.entry(*col).or_default().hidden = true);
}

fn columns(labels: &str) -> Chart {
    let series = ["C1:C5", "D1:D5"].map(|values| Series { values: values.into(), categories: Some(labels.into()), ..Default::default() });
    Chart { series: series.into(), ..chart(ChartKind::ColumnClustered) }
}

fn plotted(wb: &Workbook, chart: &Chart) -> (Vec<String>, Vec<Vec<Option<f64>>>) {
    let data = resolve(wb, 0, chart);
    (data.categories, data.series.into_iter().map(|s| s.values).collect())
}

#[test]
fn a_chart_leaves_out_the_hidden_rows_unless_it_is_told_to_show_them() {
    let mut wb = book();
    let mut chart = columns("B1:B5");
    let whole = plotted(&wb, &chart);
    assert_eq!(whole.0, ["Nov", "Dec", "Jan", "Feb", "Mar"]);
    hide(&mut wb, &[1, 3], &[]);
    let (labels, values) = plotted(&wb, &chart);
    assert_eq!(labels, ["Nov", "Jan", "Mar"], "the labels go with their values");
    assert_eq!(values, [[Some(10.0), Some(30.0), Some(50.0)], [Some(1.0), Some(3.0), Some(5.0)]]);
    chart.plotted.hidden = true;
    assert_eq!(plotted(&wb, &chart), whole);
}

#[test]
fn a_series_in_a_hidden_column_is_not_in_the_chart_and_the_others_keep_their_colours() {
    let mut wb = book();
    let chart = columns("B1:B5");
    let color = resolve(&wb, 0, &chart).series[1].color;
    hide(&mut wb, &[], &[2]);
    let data = resolve(&wb, 0, &chart);
    assert_eq!(data.series.len(), 1);
    assert_eq!((data.series[0].values[0], data.series[0].color), (Some(1.0), color));
    // its name is still one of the chart's, where a program lists them
    let names = crate::series_names(&wb, 0, &chart);
    assert_eq!((names.len(), &names[1]), (2, &data.series[0].name));
    // with the column of the labels hidden the values are numbered
    hide(&mut wb, &[], &[1]);
    assert_eq!(resolve(&wb, 0, &chart).categories, ["1", "2", "3", "4", "5"]);
    // and with everything hidden nothing is drawn of them
    hide(&mut wb, &[], &[3]);
    assert!(resolve(&wb, 0, &chart).series.is_empty());
}

#[test]
fn the_name_of_a_group_goes_to_its_first_shown_label() {
    let mut wb = book();
    let chart = columns("A1:B5");
    let levels = |wb: &Workbook| {
        let data = resolve(wb, 0, &chart);
        (data.categories, data.category_levels)
    };
    assert_eq!(levels(&wb).1, [["2025", "", "2026", "", ""]]);
    hide(&mut wb, &[0, 2, 3], &[]);
    assert_eq!(levels(&wb), (vec!["Dec".into(), "Mar".into()], vec![vec!["2025".into(), "2026".into()]]));
    // a group with nothing shown gives its name to nobody
    hide(&mut wb, &[1], &[]);
    assert_eq!(levels(&wb), (vec!["Mar".into()], vec![vec!["2026".into()]]));
    // a hidden column of names is no level
    let mut wb = book();
    hide(&mut wb, &[4], &[0]);
    assert_eq!(levels(&wb), (["Nov", "Dec", "Jan", "Feb"].map(String::from).to_vec(), vec![]));
    // the names in the last column: the outer ones are the labels
    let mut wb = book();
    hide(&mut wb, &[], &[1]);
    assert_eq!(levels(&wb), (["2025", "", "2026", "", ""].map(String::from).to_vec(), vec![]));
}

#[test]
fn whole_columns_and_several_areas_are_read_without_their_hidden_rows() {
    let mut wb = book();
    hide(&mut wb, &[1], &[]);
    let of = |values: &str, labels: &str| {
        let series = vec![Series { values: values.into(), categories: Some(labels.into()), ..Default::default() }];
        plotted(&wb, &Chart { series, ..chart(ChartKind::Line) })
    };
    let shown = [Some(10.0), Some(30.0), Some(40.0), Some(50.0)];
    assert_eq!(of("C:C", "B:B"), (["Nov", "Jan", "Feb", "Mar"].map(String::from).to_vec(), vec![shown.to_vec()]));
    assert_eq!(of("(C1:C2,D4:D5)", "B1:B3").1, [[Some(10.0), Some(4.0), Some(5.0)]]);
    // a formula has no rows
    assert_eq!(of("C1:C5*1", "B1:B5").1[0].len(), 5);
}

#[test]
fn empty_cells_are_gaps_zeros_or_gone_over() {
    let mut wb = book();
    wb.sheet_mut(0).unwrap().set_value(at("C3"), Value::Empty);
    let with = |blanks, kind| Chart {
        series: vec![Series { values: "C1:C5".into(), ..Default::default() }],
        plotted: Plotted { hidden: false, blanks, ..Plotted::default() },
        title: None,
        data_labels: false,
        x_title: None,
        y_title: None,
        y2_title: None,
        gridlines: false,
        legend: LegendPos::None,
        ..chart(kind)
    };
    let lines = |blanks, kind| {
        let chart = with(blanks, kind);
        let data = resolve(&wb, 0, &chart);
        let color = data.series[0].color;
        let prims = render(&chart, &data, 300.0, 200.0, &ApproxMeasure);
        let lines = prims.iter().filter_map(|prim| match prim {
            Prim::Line { pts, color: of, .. } if *of == color => Some(pts.len()),
            _ => None,
        });
        (data.series[0].values[2], lines.collect::<Vec<_>>())
    };
    for kind in [ChartKind::Line, ChartKind::ScatterLines] {
        assert_eq!(lines(SparklineEmpty::Gap, kind), (None, vec![2, 2]), "{kind:?}");
        assert_eq!(lines(SparklineEmpty::Zero, kind), (Some(0.0), vec![5]), "{kind:?}");
        assert_eq!(lines(SparklineEmpty::Span, kind), (None, vec![4]), "{kind:?}");
    }
    // round and back to the first one
    assert_eq!(lines(SparklineEmpty::Gap, ChartKind::Radar), (None, vec![2, 3]));
    assert_eq!(lines(SparklineEmpty::Span, ChartKind::Radar), (None, vec![5]));
}

fn spark(kind: SparklineKind, source: &str, change: impl FnOnce(&mut SparklineLook)) -> Sparkline {
    let mut sp = Sparkline::new(at("F1"), source, kind, Color::Rgb(0x0000FF));
    let mut look = SparklineLook::default();
    change(&mut look);
    sp.set_look(look);
    sp
}

fn draw(wb: &Workbook, sp: &Sparkline) -> Vec<Prim> {
    let data = resolve_sparkline(wb, 0, sp, &mut SparklineScales::default());
    let prims = draw_sparkline(sp, &data, &wb.theme, (60.0, 20.0), 1.0, false);
    assert_sane(&prims, 60.0, 20.0);
    prims
}

fn bars(prims: &[Prim]) -> Vec<([f32; 4], [u8; 3])> {
    let bar = |prim: &Prim| match prim {
        Prim::Rect { x, y, w, h, fill: Some([r, g, b, _]), .. } => Some(([*x, *y, *w, *h], [*r, *g, *b])),
        _ => None,
    };
    prims.iter().filter_map(bar).collect()
}

const BLUE: [u8; 3] = [0, 0, 0xFF];

#[test]
fn the_columns_of_a_sparkline_start_at_its_least_value_or_at_the_end_it_is_given() {
    let wb = book();
    let mut sp = spark(SparklineKind::Column, "C1:C5", |_| {});
    let heights = |sp: &Sparkline| bars(&draw(&wb, sp)).iter().map(|(bar, _)| (bar[3] * 100.0).round() / 100.0).collect::<Vec<_>>();
    // from 10 to 50 over 16 pixels: the least one is just seen
    assert_eq!(heights(&sp), [1.0, 4.0, 8.0, 12.0, 16.0]);
    let group = SparklineGroup { minimum: Some(SparklineAxis::Custom(Some(0.0))), ..SparklineGroup::alone(1) };
    sp.group = Some(group);
    assert_eq!(heights(&sp), [3.2, 6.4, 9.6, 12.8, 16.0]);
    // past an end given by hand they are cut
    sp.group = Some(SparklineGroup { maximum: Some(SparklineAxis::Custom(Some(25.0))), ..group });
    assert_eq!(heights(&sp), [6.4, 12.8, 16.0, 16.0, 16.0]);
}

#[test]
fn the_sparklines_of_a_group_can_have_one_scale() {
    let mut wb = book();
    let one = SparklineGroup { minimum: Some(SparklineAxis::Group), maximum: Some(SparklineAxis::Group), ..SparklineGroup::alone(3) };
    let of = |source: &str| Sparkline { group: Some(one), ..spark(SparklineKind::Column, source, |_| {}) };
    let alone = spark(SparklineKind::Column, "C5", |_| {});
    let (first, second) = (of("C1:C2"), of("D1:D2"));
    wb.sheet_mut(0).unwrap().sparklines = vec![first.clone(), second.clone(), alone.clone()];
    let mut scales = SparklineScales::default();
    let ends = |sp: &Sparkline, scales: &mut SparklineScales| {
        let data = resolve_sparkline(&wb, 0, sp, scales);
        (data.minimum, data.maximum)
    };
    assert_eq!(ends(&first, &mut scales), (Some(1.0), Some(20.0)));
    assert_eq!(ends(&second, &mut scales), (Some(1.0), Some(20.0)));
    assert_eq!(ends(&alone, &mut scales), (None, None));
}

#[test]
fn points_are_set_off_in_the_order_of_what_they_are() {
    let mut wb = book();
    for (cell, value) in [("C1", -10.0), ("C2", 5.0), ("C3", -20.0), ("C4", 30.0), ("C5", 7.0)] {
        wb.sheet_mut(0).unwrap().set_value(at(cell), Value::Number(value));
    }
    let own = |rgb| Some(Color::Rgb(rgb));
    let colors = SparklineColors { high: own(1), low: own(2), first: own(3), last: own(4), negative: own(5), axis: own(6), markers: own(7) };
    let all = |kind| {
        spark(kind, "C1:C5", |look| {
            *look = SparklineLook { high: true, low: true, first: true, last: true, negative: true, axis: true, colors, ..SparklineLook::default() };
        })
    };
    let prims = draw(&wb, &all(SparklineKind::Column));
    assert!(matches!(&prims[0], Prim::Line { color: [0, 0, 6, 0xFF], .. }), "the axis goes under the columns");
    let mut found = bars(&prims);
    found.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    let colors: Vec<[u8; 3]> = found.iter().map(|(_, color)| *color).collect();
    assert_eq!(colors, [[0, 0, 3], BLUE, [0, 0, 2], [0, 0, 1], [0, 0, 4]]);
    // below zero they hang from it
    let zero = found[1].0[1] + found[1].0[3];
    assert_eq!((found[0].0[1], found[2].0[1]), (zero, zero));
    // on a line they are dots, over the ones of the others
    let mut line = all(SparklineKind::Line);
    line.markers = true;
    let dots: Vec<[u8; 3]> = draw(&wb, &line)
        .iter()
        .filter_map(|prim| match prim {
            Prim::Circle { fill: Some([r, g, b, _]), .. } => Some([*r, *g, *b]),
            _ => None,
        })
        .collect();
    assert_eq!(dots, [[0, 0, 7], [0, 0, 3], [0, 0, 2], [0, 0, 1], [0, 0, 4]]);
    // wins and losses are as high as each other, and only what is asked for is red
    let plain = Sparkline::new(at("F1"), "C1:C5", SparklineKind::WinLoss, Color::Rgb(0x0000FF));
    let found = bars(&draw(&wb, &plain));
    assert_eq!(found.iter().filter(|(_, color)| *color == [0xD6, 0x4F, 0x45]).count(), 2, "{found:?}");
    assert!(found.iter().all(|(bar, _)| (bar[3] - 8.0).abs() < 0.01));
    let same = spark(SparklineKind::WinLoss, "C1:C5", |_| {});
    assert!(bars(&draw(&wb, &same)).iter().all(|(_, color)| *color == BLUE));
}

#[test]
fn a_line_is_as_wide_as_told_and_goes_over_gaps_or_not() {
    let mut wb = book();
    wb.sheet_mut(0).unwrap().set_value(at("C3"), Value::Empty);
    let lines = |sp: &Sparkline| {
        let line = |prim: &Prim| match prim {
            Prim::Line { pts, width, .. } => Some((pts.clone(), *width)),
            _ => None,
        };
        draw(&wb, sp).iter().filter_map(line).collect::<Vec<_>>()
    };
    let mut sp = spark(SparklineKind::Line, "C1:C5", |look| look.weight = 2.25);
    let found = lines(&sp);
    assert_eq!(found.iter().map(|(pts, width)| (pts.len(), *width)).collect::<Vec<_>>(), [(2, 3.0), (2, 3.0)]);
    sp.group = Some(SparklineGroup { empty: Some(SparklineEmpty::Span), ..SparklineGroup::alone(0) });
    assert_eq!(lines(&sp)[0].0.len(), 4);
    // a group that says nothing of them has zeros there
    sp.group = Some(SparklineGroup { empty: None, ..SparklineGroup::alone(0) });
    let zero = lines(&sp);
    assert_eq!(zero[0].0.len(), 5);
    assert_eq!(zero[0].0[2][1], 18.0, "zero is the least one");
    // from the right
    let right = spark(SparklineKind::Line, "C1:C2", |look| look.right_to_left = true);
    let pts = &lines(&right)[0].0;
    assert!(pts[0][0] > pts[1][0] && pts[0][1] > pts[1][1], "{pts:?}");
}

#[test]
fn a_line_past_the_end_it_is_given_is_cut_there() {
    let wb = book();
    let mut sp = spark(SparklineKind::Line, "C1:C5", |_| {});
    let end = |to: f64| Some(SparklineAxis::Custom(Some(to)));
    sp.group = Some(SparklineGroup { minimum: end(15.0), maximum: end(45.0), ..SparklineGroup::alone(0) });
    let prims = draw(&wb, &sp);
    let [Prim::Line { pts, .. }] = prims.as_slice() else { panic!("{prims:?}") };
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01;
    // it comes in half way between the first two points and goes out half way between the last two
    assert!(near(pts[0], [2.0 + 7.0, 18.0]) && near(pts[pts.len() - 1], [58.0 - 7.0, 2.0]), "{pts:?}");
}

#[test]
fn a_date_axis_puts_each_value_on_its_day() {
    let mut wb = book();
    let sh = wb.sheet_mut(0).unwrap();
    // not in order, and one without a day
    for (cell, day) in [("E1", 108.0), ("E2", 101.0), ("E3", 100.0), ("E4", 104.0)] {
        sh.set_value(at(cell), Value::Number(day));
    }
    let of = |kind| spark(kind, "C1:C5", |look| look.dates = Some("E1:E5".into()));
    let data = resolve_sparkline(&wb, 0, &of(SparklineKind::Line), &mut SparklineScales::default());
    assert_eq!(data.days.as_deref(), Some([100.0, 101.0, 104.0, 108.0].as_slice()));
    assert_eq!(data.values, [Some(30.0), Some(20.0), Some(40.0), Some(10.0)]);
    // nine days: a column on four of them
    let found = bars(&draw(&wb, &of(SparklineKind::Column)));
    let slot = 56.0 / 9.0;
    let days: Vec<f32> = found.iter().map(|(bar, _)| ((bar[0] - 2.0 - slot * 0.1) / slot).round()).collect();
    assert_eq!(days, [0.0, 1.0, 4.0, 8.0]);
    // a hidden row takes its day with it
    hide(&mut wb, &[2], &[]);
    let data = resolve_sparkline(&wb, 0, &of(SparklineKind::Line), &mut SparklineScales::default());
    assert_eq!(data.days.as_deref(), Some([101.0, 104.0, 108.0].as_slice()));
}

#[test]
fn a_sparkline_leaves_out_hidden_cells_unless_its_group_shows_them() {
    let mut wb = book();
    hide(&mut wb, &[0, 4], &[]);
    let mut sp = spark(SparklineKind::Line, "C1:C5", |_| {});
    let values = |sp: &Sparkline| resolve_sparkline(&wb, 0, sp, &mut SparklineScales::default()).values;
    assert_eq!(values(&sp), [Some(20.0), Some(30.0), Some(40.0)]);
    sp.group = Some(SparklineGroup { display_hidden: Some(true), ..SparklineGroup::alone(0) });
    assert_eq!(values(&sp).len(), 5);
}

#[test]
fn sparklines_of_anything_are_drawn_inside_their_cell() {
    let mut wb = book();
    let sh = wb.sheet_mut(0).unwrap();
    for (row, value) in [1e308, -1e308, f64::MAX, 0.0, -0.0, 5e-324].into_iter().enumerate() {
        sh.set_value(CellRef::new(row as u32, 6), Value::Number(value));
        sh.set_value(CellRef::new(row as u32, 7), Value::Number(value));
    }
    for row in 0..9000 {
        sh.set_value(CellRef::new(row, 9), Value::Number(f64::from(row % 97) - 40.0));
    }
    let ends = [None, Some(SparklineAxis::Custom(None)), Some(SparklineAxis::Custom(Some(1e300))), Some(SparklineAxis::Custom(Some(-3.0)))];
    for kind in [SparklineKind::Line, SparklineKind::Column, SparklineKind::WinLoss] {
        for source in ["G1:G6", "A1:D5", "Z1", "G4", "#REF!", "NoName", "J1:J9000"] {
            for (minimum, maximum) in ends.iter().flat_map(|lo| ends.iter().map(move |hi| (*lo, *hi))) {
                for empty in [None, Some(SparklineEmpty::Span)] {
                    let mut sp = spark(kind, source, |look| {
                        *look =
                            SparklineLook { weight: f64::NAN, high: true, low: true, axis: true, right_to_left: true, ..SparklineLook::default() };
                        look.dates = source.starts_with('G').then(|| "H1:H6".to_string());
                    });
                    sp.markers = true;
                    sp.group = Some(SparklineGroup { id: 0, minimum, maximum, empty, display_hidden: None });
                    let data = resolve_sparkline(&wb, 0, &sp, &mut SparklineScales::default());
                    for (size, zoom) in [((60.0, 20.0), 1.0), ((1.0, 1.0), 4.0), ((3.0, 900.0), 0.1), ((f32::NAN, 9.0), 1.0), ((9.0, 9.0), 0.0)] {
                        let prims = draw_sparkline(&sp, &data, &wb.theme, size, zoom, false);
                        if size.0.is_finite() {
                            assert_sane(&prims, size.0, size.1);
                            assert!(prims.len() < 20_000, "{}", prims.len());
                        } else {
                            assert!(prims.is_empty());
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_look_that_is_the_plain_one_is_not_told() {
    for kind in [SparklineKind::Line, SparklineKind::Column, SparklineKind::WinLoss] {
        assert_eq!(SparklineLook::plain(kind).told(kind), None);
        let wide = SparklineLook { weight: 3.0, ..SparklineLook::plain(kind) };
        assert_eq!(wide.clone().told(kind), Some(Arc::new(wide)));
    }
}
