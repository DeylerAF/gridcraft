//! The sizes of a chart's letters: the ones its model gives are drawn, the layout makes room for
//! them, and a chart that gives none is drawn as it always was.

use super::*;
use crate::render::PT;
use gridcraft_model::{AxisText, ChartText};

/// A clustered column chart with a legend under it and no data table.
fn column(text: ChartText) -> Chart {
    let mut c = chart(ChartKind::ColumnClustered);
    c.legend = LegendPos::Bottom;
    c.data_labels = false;
    c.data_table = None;
    c.text = text;
    c
}

/// The size of the labels of an axis alone.
fn labels(size: f32) -> AxisText {
    AxisText { labels: Some(size), ..AxisText::default() }
}

/// The sizes, in points, of the letters whose text is one of `wanted`, each once.
fn sizes_of(prims: &[Prim], wanted: impl Fn(&str) -> bool) -> Vec<f32> {
    let found = prims.iter().filter_map(|p| match p {
        Prim::Text { text, size, .. } if wanted(text) => Some((size / PT * 100.0).round() / 100.0),
        _ => None,
    });
    let mut sizes: Vec<f32> = found.collect();
    sizes.dedup();
    sizes
}

/// The height of the tallest column of the first series.
fn tallest_column(prims: &[Prim], color: Rgba) -> f32 {
    prims
        .iter()
        .filter_map(|p| match p {
            Prim::Rect { h, fill: Some(f), .. } if *f == color => Some(*h),
            _ => None,
        })
        .fold(0.0, f32::max)
}

#[test]
fn category_labels_are_drawn_at_the_size_the_model_gives() {
    let d = sample(ChartKind::ColumnClustered);
    let p = render(&column(ChartText { x: labels(20.0), ..ChartText::default() }), &d, 600.0, 400.0, &ApproxMeasure);
    assert_sane(&p, 600.0, 400.0);
    // The categories are "Q1" to "Q6"; the title and the axis title start with a Q too, and keep their own sizes.
    let sizes: Vec<f32> = p
        .iter()
        .filter_map(|p| match p {
            Prim::Text { text, size, .. } if text.len() == 2 && text.starts_with('Q') => Some(*size),
            _ => None,
        })
        .collect();
    assert_eq!(sizes.len(), 6, "every category is labelled");
    assert!(sizes.iter().all(|s| (s - 20.0 * PT).abs() < 1e-3), "{sizes:?}");
}

#[test]
fn data_labels_are_drawn_at_their_own_size() {
    let d = sample(ChartKind::ColumnClustered);
    let mut c = column(ChartText { data_labels: Some(25.0), ..ChartText::default() });
    c.data_labels = true;
    let p = render(&c, &d, 600.0, 400.0, &ApproxMeasure);
    // The values are "$" amounts too, as the ticks of the value axis are: the values have 25 points,
    // the ticks the size of the axis labels, 9 points.
    let (values, ticks): (Vec<f32>, Vec<f32>) = p
        .iter()
        .filter_map(|p| match p {
            Prim::Text { text, size, .. } if text.contains('$') => Some(*size),
            _ => None,
        })
        .partition(|s| (s - 25.0 * PT).abs() < 1e-3);
    assert!(values.len() >= 6, "the values are labelled: {values:?}");
    assert!(!ticks.is_empty() && ticks.iter().all(|s| (s - 9.0 * PT).abs() < 1e-3), "the ticks keep their size: {ticks:?}");
}

#[test]
fn each_axis_is_drawn_with_its_own_sizes() {
    let category = |text: &str| text.len() == 2 && text.starts_with('Q');
    let value = |text: &str| text.contains('$');
    let text = ChartText {
        x: AxisText { title: Some(12.0), labels: Some(18.0) },
        y: AxisText { title: Some(16.0), labels: Some(10.0) },
        y2: labels(22.0),
        ..ChartText::default()
    };
    for kind in [ChartKind::ColumnClustered, ChartKind::BarClustered, ChartKind::Radar] {
        let mut c = column(text);
        c.kind = kind;
        c.x_title = Some("Across".to_string());
        c.y_title = Some("Upright".to_string());
        let mut d = sample(kind);
        let p = render(&c, &d, 700.0, 500.0, &ApproxMeasure);
        assert_sane(&p, 700.0, 500.0);
        assert_eq!(sizes_of(&p, category), [18.0], "{kind:?}");
        assert_eq!(sizes_of(&p, value), [if kind == ChartKind::Radar { 9.0 } else { 10.0 }], "{kind:?}");
        if kind == ChartKind::Radar {
            continue;
        }
        assert_eq!((sizes_of(&p, |text| text == "Across"), sizes_of(&p, |text| text == "Upright")), (vec![12.0], vec![16.0]), "{kind:?}");
        if kind == ChartKind::ColumnClustered {
            d.series[1].secondary = true;
            let p = render(&c, &d, 700.0, 500.0, &ApproxMeasure);
            assert_sane(&p, 700.0, 500.0);
            assert_eq!(sizes_of(&p, value), [10.0, 22.0], "the values of the second scale have theirs");
        }
    }
}

#[test]
fn bigger_letters_make_the_plot_smaller() {
    let d = sample(ChartKind::ColumnClustered);
    let colour = d.series[0].color;
    let small = render(&column(ChartText::default()), &d, 600.0, 400.0, &ApproxMeasure);
    let axis = AxisText { title: Some(30.0), labels: Some(30.0) };
    let big = ChartText { title: Some(30.0), x: axis, y: axis, legend: Some(30.0), ..ChartText::default() };
    let large = render(&column(big), &d, 600.0, 400.0, &ApproxMeasure);
    assert_sane(&large, 600.0, 400.0);
    let (before, after) = (tallest_column(&small, colour), tallest_column(&large, colour));
    assert!(after > 0.0 && after < before, "columns {before} then {after}");
}

#[test]
fn a_chart_that_gives_no_sizes_is_drawn_as_before() {
    let d = sample(ChartKind::ColumnClustered);
    let mut plain = column(ChartText::default());
    plain.data_labels = true;
    let mut same = plain.clone();
    same.text = ChartText {
        title: Some(14.0),
        x: AxisText { title: Some(10.0), labels: Some(9.0) },
        y: AxisText { title: Some(10.0), labels: Some(9.0) },
        legend: Some(9.0),
        data_labels: Some(9.0),
        ..ChartText::default()
    };
    let a = render(&plain, &d, 600.0, 400.0, &ApproxMeasure);
    let b = render(&same, &d, 600.0, 400.0, &ApproxMeasure);
    let dump = |p: &[Prim]| p.iter().map(|p| format!("{p:?}")).collect::<Vec<_>>();
    assert_eq!(dump(&a), dump(&b), "the sizes the drawing always used come out the same");
}

#[test]
fn unusable_sizes_are_no_sizes_and_never_break_the_drawing() {
    let d = sample(ChartKind::ColumnClustered);
    let plain = render(&column(ChartText::default()), &d, 300.0, 200.0, &ApproxMeasure);
    let nan = render(&column(ChartText { x: labels(f32::NAN), legend: Some(-5.0), ..ChartText::default() }), &d, 300.0, 200.0, &ApproxMeasure);
    let dump = |p: &[Prim]| p.iter().map(|p| format!("{p:?}")).collect::<Vec<_>>();
    assert_eq!(dump(&plain), dump(&nan), "a size that is not a size is no size");
}

#[test]
fn huge_sizes_in_small_charts_stay_inside_the_box() {
    let d = sample(ChartKind::ColumnClustered);
    let huge = ChartText { chart: Some(400.0), title: Some(1.0e9), x: labels(399.0), ..ChartText::default() };
    for (w, h) in [(60.0, 40.0), (120.0, 90.0), (300.0, 200.0)] {
        let mut c = column(huge);
        c.data_labels = true;
        let p = render(&c, &d, w, h, &ApproxMeasure);
        assert_sane(&p, w, h);
    }
}

#[test]
fn the_largest_size_a_file_may_give_is_drawn_at_its_size() {
    // 400 points is the largest size a file may give; the layout makes room for it, so the drawing must not
    // shrink it to a smaller cap.
    let d = sample(ChartKind::ColumnClustered);
    let mut c = column(ChartText { title: Some(ChartText::MAX_PT), ..ChartText::default() });
    c.title = Some("Rev".to_string());
    let p = render(&c, &d, 2400.0, 1600.0, &ApproxMeasure);
    assert_sane(&p, 2400.0, 1600.0);
    let title: Vec<f32> = p
        .iter()
        .filter_map(|p| match p {
            Prim::Text { text, size, .. } if text == "Rev" => Some(*size),
            _ => None,
        })
        .collect();
    assert_eq!(title.len(), 1, "the title is drawn once");
    assert!((title[0] - ChartText::MAX_PT * PT).abs() < 1e-3, "{title:?}");
}

#[test]
fn the_value_of_a_tree_map_is_below_its_name() {
    let d = sample(ChartKind::Treemap);
    for (names, data_labels) in [(9.0, 9.0), (24.0, 8.0), (8.0, 24.0)] {
        let mut c = chart(ChartKind::Treemap);
        c.data_labels = true;
        c.text = ChartText { chart: Some(names), data_labels: Some(data_labels), ..ChartText::default() };
        let p = render(&c, &d, 900.0, 600.0, &ApproxMeasure);
        assert_sane(&p, 900.0, 600.0);
        let at = |starts: &dyn Fn(&str) -> bool| -> Vec<(f32, f32, f32)> {
            let texts = p.iter().filter_map(|p| match p {
                Prim::Text { x, y, text, size, .. } if starts(text) => Some((*x, *y, *size)),
                _ => None,
            });
            texts.collect()
        };
        let names = at(&|text| text.len() == 2 && text.starts_with('Q'));
        let values = at(&|text| text.starts_with('$'));
        assert!(!values.is_empty() && names.len() >= values.len(), "{names:?} {values:?}");
        for (x, y, _) in values {
            let above = names.iter().filter(|(name_x, name_y, _)| *name_x == x && *name_y < y).max_by(|a, b| a.1.total_cmp(&b.1));
            let (_, name_y, size) = above.unwrap_or_else(|| panic!("a value without a name: {names:?}"));
            assert!((y - name_y - size * 1.4).abs() < 0.01, "{size} {data_labels}: {name_y}, {y}");
        }
    }
}
