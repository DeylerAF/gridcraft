//! The axes of a chart are drawn as its model says: their ends and steps, which way they go, where they and their labels stand,
//! what the labels say, and their lines, marks and grids.

use super::*;
use crate::axis::Extent;
use gridcraft_model::{AxisCrosses, AxisLabels, AxisMarks, AxisUnit, ChartAxis};

const W: f32 = 600.0;
const H: f32 = 400.0;
const BLUE: Rgba = [20, 96, 130, 255];
const ORANGE: Rgba = [200, 80, 40, 255];

/// A chart of `kind` with nothing around its plot, its axes changed by `change`.
fn bare(kind: ChartKind, change: impl FnOnce(&mut Chart)) -> Chart {
    let mut c = chart(kind);
    (c.title, c.x_title, c.y_title) = (Some(String::new()), None, None);
    (c.legend, c.data_labels) = (LegendPos::None, false);
    change(&mut c);
    c
}

/// One series of these values in the categories a, b, c…
fn data(kind: ChartKind, values: &[f64]) -> ChartData {
    let mut one = series("One", values, BLUE, kind);
    one.number_format = "General".into();
    ChartData { category_levels: vec![], palette: vec![], categories: ('a'..='z').take(values.len()).map(String::from).collect(), series: vec![one] }
}

fn drawn(chart: &Chart, data: &ChartData) -> Vec<Prim> {
    let prims = render(chart, data, W, H, &ApproxMeasure);
    assert_sane(&prims, W, H);
    prims
}

/// Where a text is.
fn at(prims: &[Prim], wanted: &str) -> (f32, f32) {
    let place = prims.iter().find_map(|p| match p {
        Prim::Text { text, x, y, .. } if text == wanted => Some((*x, *y)),
        _ => None,
    });
    place.unwrap_or_else(|| panic!("no «{wanted}» among {:?}", texts(prims)))
}

/// The bars of a colour, as x, y, width and height.
fn bars(prims: &[Prim], color: Rgba) -> Vec<[f32; 4]> {
    prims
        .iter()
        .filter_map(|p| match p {
            Prim::Rect { x, y, w, h, fill: Some(fill), .. } if *fill == color => Some([*x, *y, *w, *h]),
            _ => None,
        })
        .collect()
}

/// The straight lines of a colour: whether each goes across, where it is, and from where to where.
fn rules(prims: &[Prim], wanted: Rgba) -> Vec<(bool, f32, f32, f32)> {
    let of = |p: &Prim| match p {
        Prim::Line { pts, color, .. } if *color == wanted && pts.len() == 2 => {
            let ([x0, y0], [x1, y1]) = (pts[0], pts[1]);
            Some(if y0 == y1 { (true, y0, x0.min(x1), x0.max(x1)) } else { (false, x0, y0.min(y1), y0.max(y1)) })
        }
        _ => None,
    };
    prims.iter().filter_map(of).collect()
}

const AXIS: Rgba = [0xBF, 0xBF, 0xBF, 0xFF];
const GRID: Rgba = [0xD9, 0xD9, 0xD9, 0xFF];
const MINOR_GRID: Rgba = [0xF2, 0xF2, 0xF2, 0xFF];

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.6
}

#[test]
fn an_axis_shows_the_values_between_its_ends_in_its_own_steps() {
    let numbers = data(ChartKind::ColumnClustered, &[120.0, 20.0, 400.0]);
    let c = bare(ChartKind::ColumnClustered, |c| {
        c.axes.y = ChartAxis { min: Some(60.0), max: Some(300.0), major: Some(80.0), ..ChartAxis::default() };
    });
    let p = drawn(&c, &numbers);
    let labels: Vec<&str> = texts(&p).into_iter().filter(|t| t.parse::<f64>().is_ok()).collect();
    assert_eq!(labels, ["60", "140", "220", "300"]);
    let (bottom, top) = (at(&p, "60").1, at(&p, "300").1);
    let bars = bars(&p, BLUE);
    // The value below the axis has no bar, and the one past it ends where the axis does.
    assert_eq!(bars.len(), 2, "{bars:?}");
    assert!(near(bars[0][3], (bottom - top) * 60.0 / 240.0), "{bars:?}");
    assert!(near(bars[1][1], top) && near(bars[1][1] + bars[1][3], bottom), "{bars:?}");

    // One end fixed: the other one comes from the numbers.
    let c = bare(ChartKind::ColumnClustered, |c| c.axes.y.min = Some(-100.0));
    let p = drawn(&c, &numbers);
    assert!(texts(&p).contains(&"-100") && !texts(&p).contains(&"-200") && at(&p, "400").1 < at(&p, "-100").1);
}

#[test]
fn ends_that_leave_nothing_between_them_are_worked_out_from_the_numbers() {
    let numbers = data(ChartKind::ColumnClustered, &[120.0, 210.0]);
    let usual = texts(&drawn(&bare(ChartKind::ColumnClustered, |_| {}), &numbers)).join(" ");
    for (min, max, major) in [(300.0, 60.0, 0.0), (f64::NAN, f64::INFINITY, -5.0), (5.0, 5.0, f64::NAN)] {
        let c = bare(ChartKind::ColumnClustered, |c| {
            c.axes.y = ChartAxis { min: Some(min), max: Some(max), major: Some(major), ..ChartAxis::default() };
        });
        assert_eq!(texts(&drawn(&c, &numbers)).join(" "), usual);
    }
    // A step so small that thousands of labels would be needed has one in so many.
    let c = bare(ChartKind::ColumnClustered, |c| c.axes.y.major = Some(0.001));
    let count = texts(&drawn(&c, &numbers)).len();
    assert!((3..=60).contains(&count), "{count}");
}

#[test]
fn a_step_that_needs_too_many_labels_has_them_at_round_values() {
    let ticks = |lo, hi, axis: ChartAxis| Extent::between(lo, hi).scale(true, &axis).ticks();
    let step = |major| ChartAxis { major: Some(major), ..ChartAxis::default() };
    // Ends from the numbers, and steps of next to nothing: halves.
    let tiny = ticks(-3.0, 10.0, step(1e-10));
    assert!((20..=52).contains(&tiny.len()) && tiny.contains(&0.0), "{tiny:?}");
    assert!(tiny.iter().all(|v| (v * 2.0 - (v * 2.0).round()).abs() < 1e-6), "{tiny:?}");
    // Between two ends that are fixed they begin at the first one.
    let ends = |min, major| ChartAxis { min: Some(min), max: Some(5000.0), ..step(major) };
    assert_eq!(ticks(0.0, 4000.0, ends(0.0, 0.3)), (0..=33).map(|n| f64::from(n) * 150.0).collect::<Vec<_>>());
    assert_eq!(ticks(0.0, 4000.0, ends(7.0, 1.0))[..3], [7.0, 107.0, 207.0]);
    // As many as an axis can have are all there.
    assert_eq!(ticks(0.0, 4000.0, ends(0.0, 100.0)).len(), 51);
    let powers = ChartAxis { log_base: Some(10.0), min: Some(1e-200), max: Some(1e200), ..ChartAxis::default() };
    let powers = ticks(0.0, 1e100, powers);
    assert!(powers.len() == 41 && powers.iter().any(|v| (v - 1.0).abs() < 1e-6), "{powers:?}");
    // One that no number of steps makes usable leaves the axis its automatic ones.
    assert_eq!(ticks(0.0, 4e299, ChartAxis { min: Some(0.0), max: Some(1e300), ..step(1e-299) }).len(), 6);
    let p = drawn(&bare(ChartKind::ColumnClustered, |c| c.axes.y = step(1e-10)), &data(ChartKind::ColumnClustered, &[1.0, 5.0, -3.0, 10.0]));
    assert!(texts(&p).iter().all(|t| t.len() <= 4), "{:?}", texts(&p));
}

#[test]
fn a_reversed_axis_goes_the_other_way() {
    let numbers = |kind| data(kind, &[120.0, 180.0, 90.0]);
    let upright = drawn(&bare(ChartKind::ColumnClustered, |c| c.axes.y.reversed = true), &numbers(ChartKind::ColumnClustered));
    // The values go down, so the columns hang from the axis, which is at the top with its categories.
    assert!(at(&upright, "0").1 < at(&upright, "200").1);
    assert!(at(&upright, "a").1 < at(&upright, "0").1 + 1.0);
    let hanging = bars(&upright, BLUE);
    assert!(hanging.iter().all(|bar| near(bar[1], at(&upright, "0").1)), "{hanging:?}");

    let across = drawn(&bare(ChartKind::ColumnClustered, |c| c.axes.x.reversed = true), &numbers(ChartKind::ColumnClustered));
    assert!(at(&across, "a").0 > at(&across, "b").0 && at(&across, "b").0 > at(&across, "c").0);
    // The values stand where the first category is.
    assert!(at(&across, "0").0 > at(&across, "a").0);

    // How Excel is told to list the categories of horizontal bars from the top.
    let lying = drawn(&bare(ChartKind::BarClustered, |c| c.axes.x.reversed = true), &numbers(ChartKind::BarClustered));
    assert!(at(&lying, "a").1 < at(&lying, "b").1 && at(&lying, "b").1 < at(&lying, "c").1);
    assert!(at(&lying, "0").1 < at(&lying, "a").1, "the values are above the first one");
    let usual = drawn(&bare(ChartKind::BarClustered, |_| {}), &numbers(ChartKind::BarClustered));
    assert!(at(&usual, "a").1 > at(&usual, "c").1 && at(&usual, "0").1 > at(&usual, "a").1);
}

#[test]
fn a_logarithmic_axis_has_its_powers_at_the_same_distances() {
    let c = bare(ChartKind::ColumnClustered, |c| c.axes.y.log_base = Some(10.0));
    let p = drawn(&c, &data(ChartKind::ColumnClustered, &[1.0, 12.0, 150.0, 9000.0]));
    let rows: Vec<f32> = ["1", "10", "100", "1000", "10000"].iter().map(|text| at(&p, text).1).collect();
    let step = rows[0] - rows[1];
    assert!(step > 10.0 && rows.windows(2).all(|w| near(w[0] - w[1], step)), "{rows:?}");
    let bars = bars(&p, BLUE);
    // 1 is where the axis begins; 150 is a little over two powers high.
    assert_eq!(bars.len(), 3);
    assert!(near(bars[1][3], step * 150f32.log10()), "{bars:?}");
    // With numbers below one it begins at the power under the smallest.
    let p = drawn(&c, &data(ChartKind::ColumnClustered, &[0.02, 5.0]));
    assert!(texts(&p).contains(&"0.01") && !texts(&p).contains(&"0.001"), "{:?}", texts(&p));
    // Numbers that a logarithm has no place for are not drawn, and nothing breaks.
    drawn(&c, &data(ChartKind::Line, &[-5.0, 0.0, 10.0]));
    drawn(&c, &data(ChartKind::ColumnClustered, &[-5.0, 0.0]));
    // Its x is one too, of a chart with numbers there.
    let c = bare(ChartKind::Scatter, |c| c.axes.x.log_base = Some(10.0));
    let mut points = data(ChartKind::Scatter, &[0.2, 0.3, 0.45, 0.8]);
    points.series[0].x = Some([1.0, 10.0, 100.0, 1000.0].map(Some).into());
    let p = drawn(&c, &points);
    let columns: Vec<f32> = ["1", "10", "100", "1000"].iter().map(|text| at(&p, text).0).collect();
    assert!(columns.windows(3).all(|w| near(w[1] - w[0], w[2] - w[1])), "{columns:?}");
}

#[test]
fn a_hidden_axis_leaves_its_room_to_the_plot() {
    let numbers = data(ChartKind::ColumnClustered, &[120.0, 180.0]);
    let usual = drawn(&bare(ChartKind::ColumnClustered, |_| {}), &numbers);
    let hidden = drawn(&bare(ChartKind::ColumnClustered, |c| (c.axes.x.hidden, c.axes.y.hidden) = (true, true)), &numbers);
    assert!(texts(&hidden).is_empty(), "{:?}", texts(&hidden));
    assert!(rules(&hidden, AXIS).is_empty() && !rules(&usual, AXIS).is_empty());
    assert_eq!(rules(&hidden, GRID).len(), rules(&usual, GRID).len(), "the grid is not a part of the axis");
    let height = |prims: &[Prim]| bars(prims, BLUE)[1][3];
    assert!(height(&hidden) > height(&usual) + 5.0);
    // Without labels only: the line stays.
    let c = bare(ChartKind::ColumnClustered, |c| (c.axes.x.labels, c.axes.y.labels) = (AxisLabels::None, AxisLabels::None));
    let p = drawn(&c, &numbers);
    assert!(texts(&p).is_empty() && rules(&p, AXIS).len() == rules(&usual, AXIS).len());
}

#[test]
fn an_axis_and_its_labels_stand_where_they_are_told() {
    let numbers = data(ChartKind::ColumnClustered, &[120.0, 180.0, 90.0]);
    let place = |change: &dyn Fn(&mut Chart)| {
        let p = drawn(&bare(ChartKind::ColumnClustered, change), &numbers);
        let bar = bars(&p, BLUE)[0];
        (at(&p, "50").0 > bar[0], at(&p, "a").1 < at(&p, "150").1)
    };
    assert_eq!(place(&|_| {}), (false, false));
    assert_eq!(place(&|c| c.axes.y.labels = AxisLabels::High), (true, false));
    assert_eq!(place(&|c| c.axes.x.labels = AxisLabels::High), (false, true));
    let next_to = |crosses| ChartAxis { labels: AxisLabels::NextTo, crosses, ..ChartAxis::default() };
    assert_eq!(place(&|c| c.axes.y = next_to(AxisCrosses::Max)), (true, false));
    assert_eq!(place(&|c| c.axes.y = next_to(AxisCrosses::Min)), (false, false));
    assert_eq!(place(&|c| c.axes.x = next_to(AxisCrosses::Max)), (false, true));
    // An axis that crosses in the middle has bars on both sides of it, and labels beside it.
    let c = bare(ChartKind::ColumnClustered, |c| c.axes.x = next_to(AxisCrosses::At(100.0)));
    let p = drawn(&c, &numbers);
    let line = at(&p, "100").1;
    let bars = bars(&p, BLUE);
    assert!(near(bars[0][1] + bars[0][3], line) && near(bars[2][1], line), "{bars:?}");
    assert!(at(&p, "a").1 > line && at(&p, "a").1 < at(&p, "50").1);
    // The texts over the bars come after them.
    let last_bar = p.iter().rposition(|prim| matches!(prim, Prim::Rect { fill: Some(fill), .. } if *fill == BLUE)).unwrap();
    let first_label = p.iter().position(|prim| matches!(prim, Prim::Text { text, .. } if text == "a")).unwrap();
    assert!(first_label > last_bar);
    // Before the third category.
    let c = bare(ChartKind::ColumnClustered, |c| c.axes.y = next_to(AxisCrosses::At(3.0)));
    let p = drawn(&c, &numbers);
    assert!(at(&p, "50").0 > at(&p, "b").0 && at(&p, "50").0 < at(&p, "c").0);
}

#[test]
fn labels_say_the_numbers_as_their_axis_wants_them() {
    let numbers = data(ChartKind::ColumnClustered, &[1_200_000.0, 2_100_000.0]);
    let unit = |label: Option<&str>, factor| Some(AxisUnit { factor, label: label.map(str::to_string) });
    let of = |axis: ChartAxis| {
        let p = drawn(&bare(ChartKind::ColumnClustered, |c| c.axes.y = axis.clone()), &numbers);
        texts(&p).into_iter().map(str::to_string).collect::<Vec<_>>()
    };
    let has = |axis: ChartAxis, wanted: &[&str]| {
        let found = of(axis);
        wanted.iter().all(|text| found.iter().any(|t| t == text)) || panic!("{found:?}")
    };
    assert!(has(ChartAxis::default(), &["500000", "2000000"]));
    assert!(has(ChartAxis { unit: unit(Some(""), 1e6), ..ChartAxis::default() }, &["0.5", "2.0", "Millions"]));
    assert!(!of(ChartAxis { unit: unit(None, 1e6), ..ChartAxis::default() }).iter().any(|text| text == "Millions"));
    assert!(has(ChartAxis { unit: unit(Some("of dollars"), 1e5), ..ChartAxis::default() }, &["20", "of dollars"]));
    assert!(has(ChartAxis { unit: unit(Some(""), 1e5), ..ChartAxis::default() }, &["x 100000"]));
    let format = Some("$#,##0.0,,\"M\"".to_string());
    assert!(has(ChartAxis { number_format: format, ..ChartAxis::default() }, &["$0.5M", "$2.0M"]));
}

#[test]
fn a_unit_is_named_in_the_language_of_the_region() {
    let numbers = data(ChartKind::ColumnClustered, &[1_200_000.0, 2_100_000.0]);
    let named = |tag: &str, factor: f64| {
        let chart = bare(ChartKind::ColumnClustered, |c| c.axes.y.unit = Some(AxisUnit { factor, label: Some(String::new()) }));
        let region = gridcraft_core::region::find(tag).unwrap();
        let prims = crate::render_with_labels(&chart, &numbers, W, H, &ApproxMeasure, &crate::ChartLabels::of(region));
        // The name is the one text without a figure, besides the names of the categories.
        texts(&prims).into_iter().find(|text| text.chars().count() > 1 && !text.contains(|c: char| c.is_ascii_digit())).map(str::to_string)
    };
    for (tag, name) in
        [("en-GB", "Millions"), ("es-CR", "Millones"), ("de-AT", "Millionen"), ("pt-PT", "Milhões"), ("zh-TW", "百萬"), ("zh-CN", "百万")]
    {
        assert_eq!(named(tag, 1e6).as_deref(), Some(name), "{tag}");
    }
    assert_eq!([named("pt-PT", 1e9), named("pt-BR", 1e9)].map(Option::unwrap), ["Mil milhões", "Bilhões"]);
}

#[test]
fn an_axis_has_its_marks_and_the_grid_its_lines() {
    let numbers = data(ChartKind::ColumnClustered, &[120.0, 180.0, 90.0]);
    let marked = |x: AxisMarks, y: AxisMarks| {
        let c = bare(ChartKind::ColumnClustered, |c| {
            (c.axes.x.marks, c.axes.y.marks, c.axes.y.line) = (x, y, Some(true));
        });
        rules(&drawn(&c, &numbers), AXIS)
    };
    assert_eq!(marked(AxisMarks::None, AxisMarks::None).len(), 2, "the line of each axis");
    // Three categories have four edges, and the values from 0 to 200 five labels.
    assert_eq!((marked(AxisMarks::Out, AxisMarks::None).len(), marked(AxisMarks::None, AxisMarks::Out).len()), (6, 7));
    let long = |marks| {
        let lines = marked(marks, AxisMarks::None);
        let line = lines.iter().find(|(across, ..)| *across).unwrap().1;
        let mark = lines.iter().filter(|(across, _, from, to)| !across && to - from < 20.0).map(|(.., from, to)| (line - from, to - line)).next();
        mark.unwrap()
    };
    let (up, down) = long(AxisMarks::Out);
    assert!(near(up, 0.0) && down > 2.0);
    let (up, down) = long(AxisMarks::In);
    assert!(up > 2.0 && near(down, 0.0));
    let (up, down) = long(AxisMarks::Cross);
    assert!(up > 2.0 && near(up, down));

    let grid = |change: &dyn Fn(&mut Chart), color| {
        let lines = rules(&drawn(&bare(ChartKind::ColumnClustered, change), &numbers), color);
        (lines.iter().filter(|(across, ..)| *across).count(), lines.iter().filter(|(across, ..)| !across).count())
    };
    assert_eq!(grid(&|_| {}, GRID), (5, 0));
    assert_eq!(grid(&|c| (c.gridlines, c.axes.x.grid) = (false, true), GRID), (0, 4));
    assert_eq!(grid(&|c| (c.axes.y.minor_grid, c.axes.y.minor) = (true, Some(25.0)), MINOR_GRID), (4, 0));
    // As many as a million small lines are none.
    assert_eq!(grid(&|c| (c.axes.y.minor_grid, c.axes.y.minor) = (true, Some(1e-6)), MINOR_GRID), (0, 0));
}

#[test]
fn categories_stand_on_the_marks_or_between_them() {
    let numbers = data(ChartKind::Area, &[120.0, 180.0, 90.0]);
    let ends = |on_marks| {
        let c = bare(ChartKind::Area, |c| (c.axes.x.on_marks, c.axes.y.line) = (on_marks, Some(true)));
        let p = drawn(&c, &numbers);
        (at(&p, "a").0 - rules(&p, AXIS).iter().find(|(across, ..)| !across).unwrap().1, at(&p, "b").0 - at(&p, "a").0)
    };
    let (first, step) = ends(true);
    assert!(near(first, 0.0), "{first}");
    let (first, narrow) = ends(false);
    assert!(near(first, narrow / 2.0) && narrow < step);
    // Columns are always between them.
    let c = bare(ChartKind::ColumnClustered, |c| (c.axes.x.on_marks, c.axes.y.line) = (true, Some(true)));
    let p = drawn(&c, &data(ChartKind::ColumnClustered, &[1.0, 2.0]));
    assert!(at(&p, "a").0 > rules(&p, AXIS).iter().find(|(across, ..)| !across).unwrap().1 + 20.0);
}

#[test]
fn one_category_in_so_many_has_a_label() {
    let numbers = data(ChartKind::ColumnClustered, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    for kind in [ChartKind::ColumnClustered, ChartKind::BarClustered] {
        let p = drawn(&bare(kind, |c| c.axes.x.label_every = Some(3)), &numbers);
        let letters: Vec<&str> = texts(&p).into_iter().filter(|t| t.chars().all(|c| c.is_ascii_lowercase())).collect();
        assert_eq!(letters, ["a", "d"], "{kind:?}");
    }
    // One that a file has wrong does no harm.
    drawn(&bare(ChartKind::ColumnClustered, |c| c.axes.x.label_every = Some(0)), &numbers);
    drawn(&bare(ChartKind::ColumnClustered, |c| c.axes.x.label_every = Some(u32::MAX)), &numbers);
}

#[test]
fn the_name_of_an_axis_is_beside_that_axis() {
    let named = |kind, change: &dyn Fn(&mut Chart)| {
        let c = bare(kind, |c| {
            (c.x_title, c.y_title) = (Some("Months".into()), Some("Money".into()));
            change(c);
        });
        let p = drawn(&c, &data(kind, &[120.0, 180.0]));
        (at(&p, "Months"), at(&p, "Money"), at(&p, "a"), at(&p, "100"))
    };
    let (months, money, a, hundred) = named(ChartKind::ColumnClustered, &|_| {});
    assert!(months.1 > a.1 && money.0 < hundred.0);
    let (months, money, a, hundred) = named(ChartKind::BarClustered, &|_| {});
    assert!(months.0 < a.0 && money.1 > hundred.1, "the categories of horizontal bars are at the left");
    // On the other side with the axis.
    let (months, money, a, hundred) = named(ChartKind::ColumnClustered, &|c| {
        (c.axes.x.labels, c.axes.y.labels) = (AxisLabels::High, AxisLabels::High);
    });
    assert!(months.1 < a.1 && money.0 > hundred.0);
}

/// Columns, and a line on the second axis.
fn two_scales() -> ChartData {
    let mut numbers = data(ChartKind::ColumnClustered, &[120.0, 180.0]);
    let mut rate = series("Rate", &[0.2, 0.35], ORANGE, ChartKind::Line);
    (rate.secondary, rate.number_format) = (true, "0.00".into());
    numbers.series.push(rate);
    numbers
}

#[test]
fn the_second_axis_has_a_name_at_its_side() {
    let named = |numbers: &ChartData, change: &dyn Fn(&mut Chart)| {
        let c = bare(ChartKind::Combo, |c| {
            (c.y_title, c.y2_title) = (Some("Money".into()), Some("Share".into()));
            change(c);
        });
        drawn(&c, numbers)
    };
    let p = named(&two_scales(), &|_| {});
    assert!(at(&p, "Money").0 < at(&p, "100").0 && at(&p, "Share").0 > at(&p, "0.30").0);
    // Both at one side: each has room of its own.
    let p = named(&two_scales(), &|c| c.axes.x.reversed = true);
    assert!(at(&p, "Money").0 > at(&p, "100").0 && at(&p, "Share").0 < at(&p, "0.30").0);
    let p = named(&two_scales(), &|c| c.axes.y2.crosses = AxisCrosses::Min);
    assert!(at(&p, "Money").0 + 5.0 < at(&p, "Share").0 && at(&p, "Share").0 < at(&p, "100").0.min(at(&p, "0.30").0));
    // Without a series on it there is no such axis, and nothing is written of it.
    let p = named(&data(ChartKind::ColumnClustered, &[120.0, 180.0]), &|_| {});
    assert!(!texts(&p).contains(&"Share"));
}

#[test]
fn the_second_scale_has_an_axis_of_its_own() {
    let numbers = two_scales();
    let drawn = |change: &dyn Fn(&mut ChartAxis)| {
        let p = drawn(&bare(ChartKind::Combo, |c| change(&mut c.axes.y2)), &numbers);
        texts(&p).into_iter().map(|text| (text.to_string(), at(&p, text).0)).collect::<Vec<_>>()
    };
    let on_right = |labels: &[(String, f32)]| labels.iter().filter(|(_, x)| *x > W / 2.0).map(|(text, _)| text.clone()).collect::<Vec<_>>();
    let usual = on_right(&drawn(&|_| {}));
    assert_eq!((usual[0].as_str(), usual[usual.len() - 1].as_str(), usual.len()), ("0.00", "b", 10), "{usual:?}");
    let own = drawn(&|axis| (axis.max, axis.major, axis.number_format) = (Some(1.0), Some(0.5), Some("0%".into())));
    assert_eq!(on_right(&own), ["0%", "50%", "100%", "b"]);
    assert_eq!(on_right(&drawn(&|axis| axis.hidden = true)), ["b"]);
}

#[test]
fn a_chart_with_nothing_said_of_its_axes_is_the_one_it_was() {
    // What the axes of a chart made here say is what has always been drawn: grey lines at the labels, a line under the columns,
    // none beside them.
    let p = drawn(&bare(ChartKind::ColumnClustered, |_| {}), &data(ChartKind::ColumnClustered, &[120.0, 210.0]));
    assert_eq!(texts(&p), ["0", "50", "100", "150", "200", "250", "a", "b"]);
    let lines = rules(&p, AXIS);
    assert_eq!((lines.len(), lines[0].0), (1, true));
}

#[test]
fn no_axis_breaks_a_chart_of_any_kind() {
    let odd = [
        ChartAxis { hidden: true, reversed: true, ..ChartAxis::default() },
        ChartAxis { min: Some(1e290), max: Some(-1e290), major: Some(1e-290), minor: Some(1e-300), minor_grid: true, ..ChartAxis::default() },
        ChartAxis { log_base: Some(2.0), min: Some(-1.0), max: Some(1e200), grid: true, minor_grid: true, ..ChartAxis::default() },
        ChartAxis { log_base: Some(1e9), unit: Some(AxisUnit { factor: 1e-300, label: Some(String::new()) }), ..ChartAxis::default() },
        ChartAxis {
            crosses: AxisCrosses::At(f64::NAN),
            labels: AxisLabels::NextTo,
            marks: AxisMarks::Cross,
            minor_marks: AxisMarks::Cross,
            line: Some(true),
            ..ChartAxis::default()
        },
        ChartAxis {
            crosses: AxisCrosses::At(-1e300),
            reversed: true,
            labels: AxisLabels::High,
            marks: AxisMarks::Out,
            on_marks: true,
            label_every: Some(2),
            number_format: Some("[>5]\"x\";;;@".into()),
            ..ChartAxis::default()
        },
    ];
    for kind in ALL_KINDS {
        let numbers = sample(kind);
        for axis in &odd {
            for (w, h) in [(W, H), (90.0, 60.0), (4000.0, 30.0)] {
                let mut c = chart(kind);
                (c.axes.x, c.axes.y, c.axes.y2) = (axis.clone(), axis.clone(), axis.clone());
                assert_sane(&render(&c, &numbers, w, h, &ApproxMeasure), w, h);
                c.axes.x = ChartAxis::default();
                assert_sane(&render(&c, &numbers, w, h, &ApproxMeasure), w, h);
            }
        }
    }
}
