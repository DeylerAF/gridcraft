//! How wide the bars of a chart are, how they stand beside each other, and the colours of its points.

use super::*;
use gridcraft_model::BarSpacing;

const W: f32 = 600.0;
const H: f32 = 400.0;
const BLUE: Rgba = [20, 96, 130, 255];
const ORANGE: Rgba = [200, 80, 40, 255];
const GREEN: Rgba = [25, 107, 36, 255];

/// A chart of `kind` with nothing around its plot, and the drawn bars of two series in it: where each begins along the
/// categories, and how wide it is.
fn two(kind: ChartKind, change: impl FnOnce(&mut Chart, &mut ChartData)) -> [Vec<(f32, f32)>; 2] {
    let mut c = chart(kind);
    (c.title, c.x_title, c.y_title) = (Some(String::new()), None, None);
    (c.legend, c.data_labels) = (LegendPos::None, false);
    let mut data = ChartData {
        category_levels: vec![],
        palette: vec![],
        categories: vec!["a".into(), "b".into()],
        series: vec![series("One", &[120.0, 180.0], BLUE, kind), series("Two", &[80.0, 130.0], ORANGE, kind)],
    };
    change(&mut c, &mut data);
    let prims = render(&c, &data, W, H, &ApproxMeasure);
    assert_sane(&prims, W, H);
    let lying = matches!(kind, ChartKind::BarClustered | ChartKind::BarStacked | ChartKind::BarStacked100);
    [BLUE, ORANGE].map(|color| {
        let bars = prims.iter().filter_map(|p| match p {
            Prim::Rect { x, y, w, h, fill: Some(fill), .. } if *fill == color => Some(if lying { (*y, *h) } else { (*x, *w) }),
            _ => None,
        });
        bars.collect()
    })
}

fn spacing(gap: u16, overlap: i8) -> BarSpacing {
    BarSpacing { gap: Some(gap), overlap: Some(overlap) }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

#[test]
fn the_gap_is_the_room_between_two_categories_in_widths_of_a_bar() {
    for kind in [ChartKind::ColumnClustered, ChartKind::BarClustered] {
        for gap in [0u16, 50, 150, 219, 500] {
            let [one, other] = two(kind, |c, _| c.bars[0].gap = Some(gap));
            let place = (one[1].0 - one[0].0).abs();
            let width = place / (2.0 + f32::from(gap) / 100.0);
            assert!(near(one[0].1, width) && near(other[0].1, width), "{kind:?} {gap}: {one:?}");
            // They touch each other.
            assert!(near((other[0].0 - one[0].0).abs(), width), "{kind:?} {gap}: {one:?} {other:?}");
        }
        let (usual, said) = (two(kind, |_, _| {}), two(kind, |c, _| c.bars[0].gap = Some(150)));
        assert_eq!(usual, said);
    }
}

#[test]
fn bars_lie_over_each_other_or_apart_as_they_are_told() {
    for (overlap, step, whole) in [(0i8, 1.0, 2.0), (50, 0.5, 1.5), (100, 0.0, 1.0), (-100, 2.0, 3.0), (-27, 1.27, 2.27)] {
        let [one, other] = two(ChartKind::ColumnClustered, |c, _| c.bars[0] = spacing(100, overlap));
        let width = (one[1].0 - one[0].0) / (whole + 1.0);
        assert!(near(one[0].1, width), "{overlap}: {one:?}");
        assert!(near(other[0].0 - one[0].0, step * width), "{overlap}: {one:?} {other:?}");
    }
}

#[test]
fn the_bars_of_a_stack_stand_on_each_other_unless_they_do_not_overlap() {
    for kind in [ChartKind::ColumnStacked, ChartKind::BarStacked100] {
        let [one, other] = two(kind, |c, _| c.bars[0].gap = Some(50));
        assert!(near(one[0].0, other[0].0) && near(one[0].1, (one[1].0 - one[0].0).abs() / 1.5), "{kind:?}: {one:?} {other:?}");
        let [one, other] = two(kind, |c, _| c.bars[0] = spacing(50, 0));
        assert!(near((other[0].0 - one[0].0).abs(), one[0].1), "{kind:?}: beside each other {one:?} {other:?}");
    }
}

#[test]
fn the_bars_of_the_second_axis_are_in_front_with_a_gap_of_their_own() {
    let on_second = |c: &mut Chart, data: &mut ChartData| {
        data.series[1].secondary = true;
        c.bars = [spacing(50, 0), spacing(300, 0)];
    };
    let [one, other] = two(ChartKind::ColumnClustered, on_second);
    let place = one[1].0 - one[0].0;
    assert!(near(one[0].1, place / 1.5) && near(other[0].1, place / 4.0), "{one:?} {other:?}");
    assert!(near(one[0].0 + one[0].1 / 2.0, other[0].0 + other[0].1 / 2.0), "both in the middle of their category");
    // As LibreOffice can have them.
    let [one, other] = two(ChartKind::ColumnClustered, |c, data| {
        on_second(c, data);
        c.plotted.side_by_side = true;
    });
    assert!(near(other[0].0 - one[0].0, one[0].1) && near(other[0].1, one[0].1), "{one:?} {other:?}");
}

#[test]
fn a_gap_no_file_can_have_does_no_harm() {
    for (gap, overlap) in [(u16::MAX, i8::MIN), (0, i8::MAX)] {
        for kind in ALL_KINDS {
            let mut c = chart(kind);
            c.bars = [spacing(gap, overlap); 2];
            for data in [sample(kind), ChartData { series: vec![], ..sample(kind) }] {
                assert_sane(&render(&c, &data, W, H, &ApproxMeasure), W, H);
            }
        }
    }
}

#[test]
fn the_kinds_of_2016_follow_their_gap() {
    let widest = |kind, gap: Option<u16>| {
        let mut c = chart(kind);
        (c.title, c.x_title, c.y_title) = (Some(String::new()), None, None);
        (c.legend, c.data_labels, c.gridlines) = (LegendPos::None, false, false);
        c.bars[0].gap = gap;
        let mut one = series("One", &[10.0, 20.0, 30.0, 40.0, 50.0, 60.0], BLUE, kind);
        one.number_format = "General".into();
        let categories = ('a'..='f').map(String::from).collect();
        let data = ChartData { category_levels: vec![], palette: vec![], categories, series: vec![one] };
        let prims = render(&c, &data, W, H, &ApproxMeasure);
        let size = |p: &Prim| match p {
            Prim::Rect { w, h, x, .. } if *x > 0.0 => Some(if kind == ChartKind::Funnel { *h } else { *w }),
            _ => None,
        };
        prims.iter().filter_map(size).fold(0.0, f32::max)
    };
    for (kind, usual) in [(ChartKind::Histogram, 0), (ChartKind::Pareto, 0), (ChartKind::Waterfall, 50), (ChartKind::Funnel, 6)] {
        assert!(near(widest(kind, None), widest(kind, Some(usual))), "{kind:?}");
        let (narrow, wide) = (widest(kind, Some(400)), widest(kind, Some(0)));
        assert!(near(narrow, wide / 5.0), "{kind:?}: {narrow} {wide}");
    }
}

/// The colours of the legend's marks and what it says of each, with a legend at the right.
fn legend(prims: &[Prim], names: &[&str]) -> Vec<(Rgba, String)> {
    let mut found = Vec::new();
    let mut last = None;
    for prim in prims {
        match prim {
            Prim::Rect { fill: Some(fill), w, h, .. } if near(*w, *h) => last = Some(*fill),
            Prim::Text { text, .. } if names.contains(&text.as_str()) => found.extend(last.take().map(|color| (color, text.clone()))),
            _ => {}
        }
    }
    found
}

fn varied(kind: ChartKind, vary: Option<bool>, series_count: usize) -> (Vec<Rgba>, Vec<(Rgba, String)>) {
    let mut c = chart(kind);
    (c.title, c.data_labels, c.vary, c.legend) = (Some(String::new()), false, vary, LegendPos::Right);
    let all = [series("One", &[120.0, 180.0, 90.0], BLUE, kind), series("Two", &[80.0, 130.0, 70.0], ORANGE, kind)];
    c.series = all.iter().take(series_count).map(|_| Series::default()).collect();
    let data = ChartData {
        category_levels: vec![],
        palette: vec![BLUE, ORANGE, GREEN],
        categories: ["Jan", "Feb", "Mar"].map(String::from).into(),
        series: all.into_iter().take(series_count).collect(),
    };
    let prims = render(&c, &data, W, H, &ApproxMeasure);
    let marks = legend(&prims, &["Jan", "Feb", "Mar", "One", "Two"]);
    let shapes = prims.iter().filter_map(|p| match p {
        Prim::Rect { fill: Some(fill), w, h, .. } if !near(*w, *h) && *fill != [255; 4] => Some(*fill),
        Prim::Wedge { fill, .. } => Some(*fill),
        _ => None,
    });
    (shapes.collect(), marks)
}

#[test]
fn every_point_has_a_colour_when_the_chart_varies_them() {
    let by_category = |colors: [Rgba; 3]| -> Vec<(Rgba, String)> { colors.into_iter().zip(["Jan", "Feb", "Mar"].map(String::from)).collect() };
    let three = [BLUE, ORANGE, GREEN];
    assert_eq!(varied(ChartKind::ColumnClustered, None, 1), (vec![BLUE; 3], vec![(BLUE, "One".into())]));
    assert_eq!(varied(ChartKind::ColumnClustered, Some(true), 1), (three.into(), by_category(three)));
    assert_eq!(varied(ChartKind::BarClustered, Some(true), 1), (three.into(), by_category(three)));
    // Two series keep their own.
    let (bars, marks) = varied(ChartKind::ColumnClustered, Some(true), 2);
    assert_eq!((bars.iter().filter(|color| **color == BLUE).count(), marks.len()), (3, 2));
    assert_eq!(marks[1].1, "Two");
    // The slices of a pie have one each unless it says otherwise; its legend names them all the same.
    assert_eq!(varied(ChartKind::Pie, None, 1), (three.into(), by_category(three)));
    assert_eq!(varied(ChartKind::Pie, Some(false), 1), (vec![BLUE; 3], by_category([BLUE; 3])));
    // Rings of one colour each have the names of the series.
    let (_, marks) = varied(ChartKind::Doughnut, Some(false), 2);
    assert_eq!(marks, [(BLUE, "One".into()), (ORANGE, "Two".into())]);
}

#[test]
fn the_line_of_a_varied_series_has_the_colour_of_the_point_it_goes_to() {
    let mut c = chart(ChartKind::LineMarkers);
    (c.vary, c.legend, c.series) = (Some(true), LegendPos::None, vec![Series::default()]);
    let data = ChartData {
        category_levels: vec![],
        palette: vec![BLUE, ORANGE, GREEN],
        categories: ["Jan", "Feb", "Mar"].map(String::from).into(),
        series: vec![series("One", &[120.0, 180.0, 90.0], BLUE, ChartKind::LineMarkers)],
    };
    let prims = render(&c, &data, W, H, &ApproxMeasure);
    let parts = [BLUE, ORANGE, GREEN].map(|color| lines_of(&prims, color).len());
    assert_eq!(parts, [0, 1, 1]);
    let marks = prims.iter().filter_map(|p| match p {
        Prim::Circle { fill, .. } => *fill,
        _ => None,
    });
    assert_eq!(marks.collect::<Vec<_>>(), [BLUE, ORANGE, GREEN]);
}
