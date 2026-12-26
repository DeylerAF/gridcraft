//! `chart.setAxis`, the width and the colours of a chart's bars in `chart.set`, and the second axis and the curve of a series in
//! `chart.formatSelection`.

use gridcraft_model::{AxisCrosses, AxisLabels, AxisMarks, AxisUnit, BarSpacing, Chart, ChartAxis, ChartKind, Color};
use serde_json::{Value as Json, json};

use super::s;
use crate::Session;

/// A chart of `kind` with two series of three values.
fn charted(kind: Json) -> Session {
    let mut s = s();
    let values = json!([["", "North", "South"], ["Q1", 10, 15], ["Q2", 20, 25], ["Q3", 30, 35]]);
    s.execute("range.setValues", json!({"range": "A1", "values": values})).unwrap();
    let mut made = json!({"range": "A1:C4"});
    made.as_object_mut().unwrap().extend(kind.as_object().unwrap().clone());
    s.execute("insert.chart", made).unwrap();
    s
}

fn chart(s: &Session) -> Chart {
    s.doc().unwrap().wb.active().unwrap().charts[0].clone()
}

fn set(s: &mut Session, axis: &str, change: Json) -> ChartAxis {
    let mut p = json!({"axis": axis});
    p.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
    s.execute("chart.setAxis", p).unwrap();
    let axes = chart(s).axes;
    match axis {
        "x" => axes.x,
        "y2" => axes.y2,
        _ => axes.y,
    }
}

#[test]
fn an_axis_takes_what_it_is_told_and_keeps_the_rest() {
    let mut s = charted(json!({"type": "column"}));
    let before = chart(&s);
    let y = set(&mut s, "y", json!({"min": -5, "max": 50.5, "major": 10, "minor": 2, "numberFormat": "0.0", "unit": "thousands", "unitLabel": "k"}));
    let unit = Some(AxisUnit { factor: 1000.0, label: Some("k".into()) });
    let wanted = ChartAxis {
        min: Some(-5.0),
        max: Some(50.5),
        major: Some(10.0),
        minor: Some(2.0),
        number_format: Some("0.0".into()),
        unit: unit.clone(),
        ..ChartAxis::default()
    };
    assert_eq!(y, wanted);
    let y = set(&mut s, "y", json!({"reversed": true, "marks": "out", "minorMarks": "cross", "labels": "nextTo", "line": true, "minorGrid": true}));
    let wanted = ChartAxis {
        reversed: true,
        marks: AxisMarks::Out,
        minor_marks: AxisMarks::Cross,
        labels: AxisLabels::NextTo,
        line: Some(true),
        minor_grid: true,
        ..wanted
    };
    assert_eq!(y, wanted);
    // And back to the automatic ones.
    let nothing = json!({"min": null, "max": null, "major": null, "minor": null, "numberFormat": null, "unit": null, "line": null});
    let y = set(&mut s, "y", nothing);
    assert_eq!(y, ChartAxis { min: None, max: None, major: None, minor: None, number_format: None, unit: None, line: None, ..wanted });
    let x = set(&mut s, "x", json!({"shown": false, "crosses": "max", "onMarks": true, "labelEvery": 2, "grid": true}));
    assert_eq!(x, ChartAxis { hidden: true, crosses: AxisCrosses::Max, on_marks: true, label_every: Some(2), grid: true, ..ChartAxis::default() });
    assert_eq!(set(&mut s, "x", json!({"crosses": 12.5})).crosses, AxisCrosses::At(12.5));
    // Each change is one step back.
    for _ in 0..5 {
        s.execute("edit.undo", json!({})).unwrap();
    }
    assert_eq!(chart(&s), before);
}

#[test]
fn the_grid_of_the_values_is_the_one_of_the_chart() {
    let mut s = charted(json!({"type": "column"}));
    assert!(chart(&s).gridlines);
    assert!(!set(&mut s, "y", json!({"grid": false})).grid && !chart(&s).gridlines);
    assert!(!set(&mut s, "y", json!({"max": 40})).grid && !chart(&s).gridlines);
    assert!(!set(&mut s, "y", json!({"grid": true})).grid && chart(&s).gridlines);
}

#[test]
fn a_logarithmic_axis_has_no_end_at_or_below_zero() {
    let mut s = charted(json!({"type": "line"}));
    set(&mut s, "y", json!({"min": 0, "max": 100}));
    let y = set(&mut s, "y", json!({"logBase": 10}));
    assert_eq!((y.log_base, y.min, y.max), (Some(10.0), None, Some(100.0)), "the old end goes, the good one stays");
    assert!(s.execute("chart.setAxis", json!({"min": 0})).is_err());
    assert_eq!(set(&mut s, "y", json!({"logBase": null, "min": 0})).min, Some(0.0));
}

#[test]
fn what_no_axis_can_have_changes_nothing() {
    let mut s = charted(json!({"type": "column"}));
    set(&mut s, "y", json!({"min": 5, "max": 60, "unit": "millions"}));
    let before = chart(&s);
    let steps = s.execute("history.list", json!({})).unwrap();
    for wrong in [
        json!({"min": 60}),
        json!({"min": 70, "max": 70}),
        json!({"max": "high"}),
        json!({"major": 0}),
        json!({"minor": -2}),
        json!({"logBase": 1}),
        json!({"logBase": 5000}),
        json!({"labels": "above"}),
        json!({"marks": "long"}),
        json!({"minorMarks": "none ", "max": 80}),
        json!({"unit": "dozens"}),
        json!({"unit": -1}),
        json!({"unit": 0}),
        json!({"crosses": "middle"}),
        json!({"crosses": true}),
        json!({"labelEvery": 0}),
        json!({"labelEvery": 1.5}),
        json!({"axis": "z", "max": 80}),
        json!({"axis": "y2", "max": 80}),
        // More than a file can say.
        json!({"min": -1e301}),
        json!({"max": 1e301}),
        json!({"major": 1e305}),
        json!({"crosses": 1e308}),
        json!({"unit": 1e301}),
        json!({"numberFormat": "0.0\"open"}),
        // The names of the categories have no scale, and values are not one after another.
        json!({"axis": "x", "min": 1}),
        json!({"axis": "x", "logBase": 10}),
        json!({"axis": "x", "unit": "thousands"}),
        json!({"axis": "y", "onMarks": true}),
        json!({"axis": "y", "labelEvery": 2}),
    ] {
        assert!(s.execute("chart.setAxis", wrong.clone()).is_err(), "{wrong}");
        assert_eq!(chart(&s), before, "{wrong}");
    }
    assert_eq!(s.execute("history.list", json!({})).unwrap(), steps);
    // Nothing of what it cannot have is no wrong word.
    s.execute("chart.setAxis", json!({"axis": "x", "min": null, "unit": "none", "unitLabel": false})).unwrap();
    s.execute("chart.setAxis", json!({"axis": "y", "onMarks": false, "labelEvery": null})).unwrap();
    assert_eq!(chart(&s), before);
    for kind in ["pie", "doughnut", "treemap", "sunburst", "funnel"] {
        let mut s = charted(json!({"type": kind}));
        assert!(s.execute("chart.setAxis", json!({"shown": false})).is_err(), "{kind}");
    }
    // The axis across a scatter chart is one of values too.
    let mut s = charted(json!({"type": "scatter"}));
    assert_eq!(set(&mut s, "x", json!({"min": 1, "max": 5})).max, Some(5.0));
    assert!(s.execute("chart.setAxis", json!({"axis": "x", "onMarks": true})).is_err());
}

#[test]
fn a_unit_has_its_name_beside_the_axis_unless_told_otherwise() {
    let mut s = charted(json!({"type": "column"}));
    let mut unit = |change: Json| set(&mut s, "y", change).unit.map(|unit| (unit.factor, unit.label));
    assert_eq!(unit(json!({"unit": "millions"})), Some((1e6, Some(String::new()))));
    assert_eq!(unit(json!({"unitLabel": false})), Some((1e6, None)));
    assert_eq!(unit(json!({"unit": 12})), Some((12.0, None)), "another unit keeps that");
    assert_eq!(unit(json!({"unitLabel": " dozens "})), Some((12.0, Some("dozens".into()))));
    assert_eq!(unit(json!({"unitLabel": true})), Some((12.0, Some(String::new()))));
    assert_eq!(unit(json!({"unit": "none", "unitLabel": false})), None);
    assert!(s.execute("chart.setAxis", json!({"unitLabel": "of nothing"})).is_err());
    let error = s.execute("chart.setAxis", json!({"unit": "dozens"})).unwrap_err().to_string();
    assert!(error.contains("trillions or a number above zero"), "{error}");
}

#[test]
fn a_series_goes_to_the_second_axis_and_back() {
    let mut s = charted(json!({"type": "column"}));
    s.execute("chart.formatSelection", json!({"series": 1, "color": "#C00000"})).unwrap();
    s.execute("chart.formatSelection", json!({"series": 1, "secondary": true})).unwrap();
    let c = chart(&s);
    assert_eq!((c.series[0].secondary, c.series[1].secondary), (false, true));
    assert_eq!(c.series[1].color, Some(Color::rgb(0xC0, 0, 0)), "it keeps its colour");
    assert_eq!(set(&mut s, "y2", json!({"max": 90, "grid": true})), ChartAxis { max: Some(90.0), grid: true, ..c.axes.y2 });
    // One has to stay on the first one.
    assert!(s.execute("chart.formatSelection", json!({"series": 0, "secondary": true})).is_err());
    for change in [json!({"secondary": true}), json!({"color": "#C00000"}), json!({"smooth": true}), json!({})] {
        let mut missing = json!({"series": 2});
        missing.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        let error = s.execute("chart.formatSelection", missing).unwrap_err().to_string();
        assert!(error.contains("no such series"), "{error}");
    }
    s.execute("chart.formatSelection", json!({"series": 1, "secondary": false})).unwrap();
    assert!(chart(&s).series.iter().all(|series| !series.secondary));
    // Without a word on either the series gets its automatic colour, as before.
    s.execute("chart.formatSelection", json!({"series": 1})).unwrap();
    assert_eq!(chart(&s).series[1].color, None);
    for kind in ["bar", "pie", "scatter", "radar", "histogram"] {
        let mut s = charted(json!({"type": kind}));
        assert!(s.execute("chart.formatSelection", json!({"series": 1, "secondary": true})).is_err(), "{kind}");
    }
}

#[test]
fn a_series_takes_a_colour_of_the_theme_and_its_automatic_one() {
    let mut s = charted(json!({"type": "line"}));
    let mut color = |change: Json| {
        let done = s.execute("chart.formatSelection", change).is_ok();
        (done, chart(&s).series[1].color)
    };
    assert_eq!(color(json!({"series": 1, "color": {"theme": 5, "tint": -0.25}})), (true, Some(Color::Theme(5, -250))));
    assert_eq!(color(json!({"series": 1, "smooth": true})), (true, Some(Color::Theme(5, -250))));
    assert_eq!(color(json!({"series": 1, "color": "blue-ish"})), (false, Some(Color::Theme(5, -250))));
    assert_eq!(color(json!({"series": 1, "smooth": false, "color": null})), (true, None));
    assert_eq!(color(json!({"series": 1, "color": "00FF00"})), (true, Some(Color::rgb(0, 0xFF, 0))));
    assert_eq!(color(json!({"series": 1, "smooth": false, "color": "none"})), (true, None));
}

#[test]
fn one_series_is_drawn_in_another_way_than_the_rest() {
    let mut s = charted(json!({"type": "column", "subtype": "stacked"}));
    let kinds = |s: &Session| {
        let c = chart(s);
        (c.kind, c.series_kinds())
    };
    let mut drawn = |change: Json| {
        s.execute("chart.formatSelection", change).unwrap();
        kinds(&s)
    };
    use ChartKind::*;
    assert_eq!(drawn(json!({"series": 1, "type": "line", "subtype": "markers", "secondary": true})), (Combo, vec![ColumnStacked, LineMarkers]));
    assert_eq!(drawn(json!({"series": 1, "type": "area"})), (Combo, vec![ColumnStacked, Area]));
    // On an axis of its own its bars stand as they are told, and beside the others as those do.
    assert_eq!(drawn(json!({"series": 1, "type": "column"})), (Combo, vec![ColumnStacked, ColumnClustered]));
    assert_eq!(drawn(json!({"series": 1, "type": "column", "secondary": false})), (ColumnStacked, vec![ColumnStacked, ColumnStacked]));
    // The first one too.
    assert_eq!(drawn(json!({"series": 0, "type": "line"})), (Combo, vec![Line, ColumnStacked]));
    assert_eq!(drawn(json!({"series": 1, "type": "line"})), (Line, vec![Line, Line]));
    assert!(chart(&s).series.iter().all(|series| series.kind.is_none() && series.color.is_none()));
    let before = chart(&s);
    for wrong in [
        json!({"series": 0, "type": "pie"}),
        json!({"series": 0, "type": "bar"}),
        json!({"series": 0, "type": "sum"}),
        json!({"series": 5, "type": "area"}),
    ] {
        assert!(s.execute("chart.formatSelection", wrong.clone()).is_err(), "{wrong}");
        assert_eq!(chart(&s), before, "{wrong}");
    }
    for kind in ["bar", "pie", "scatter", "radar", "histogram"] {
        let mut s = charted(json!({"type": kind}));
        assert!(s.execute("chart.formatSelection", json!({"series": 1, "type": "line"})).is_err(), "{kind}");
    }
    // It goes to a file and comes back.
    s.execute("chart.formatSelection", json!({"series": 0, "type": "column"})).unwrap();
    s.execute("chart.formatSelection", json!({"series": 1, "secondary": true})).unwrap();
    let bytes = gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap();
    let (again, _) = gridcraft_xlsx::read_xlsx(&bytes).unwrap();
    let after = again.active().unwrap().charts[0].clone();
    assert_eq!((after.kind, after.series_kinds(), after.series[1].secondary), (Combo, vec![ColumnClustered, Line], true));
}

#[test]
fn one_series_becomes_a_curve() {
    let mut s = charted(json!({"type": "line"}));
    s.execute("chart.formatSelection", json!({"series": 1, "smooth": true})).unwrap();
    assert_eq!(chart(&s).series.iter().map(|series| series.smooth).collect::<Vec<_>>(), [false, true]);
    s.execute("chart.formatSelection", json!({"series": 1, "smooth": false})).unwrap();
    assert!(chart(&s).series.iter().all(|series| !series.smooth));
}

#[test]
fn a_trendline_takes_the_place_of_another_and_keeps_its_look() {
    let mut s = charted(json!({"type": "line"}));
    let trend = |more: Json| {
        let mut p = json!({"element": "trendline", "series": 1});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    s.execute("chart.addElement", trend(json!({}))).unwrap();
    let wb = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().wb);
    let line = &mut std::sync::Arc::make_mut(&mut wb.sheets[0]).charts[0].series[1].trendlines[0];
    let look = gridcraft_model::Trendline {
        name: Some("Forecast".into()),
        color: Some(Color::Theme(5, 0)),
        width: Some(3.0),
        intercept: Some(1.0),
        ..line.clone()
    };
    *line = look.clone();
    s.execute("chart.addElement", trend(json!({"replace": true, "forward": 2, "displayEquation": true}))).unwrap();
    assert_eq!(chart(&s).series[1].trendlines, [gridcraft_model::Trendline { forward: 2.0, display_equation: true, ..look.clone() }]);
    s.execute("chart.addElement", trend(json!({"replace": true, "type": "movingAverage", "period": 3}))).unwrap();
    let kind = gridcraft_model::TrendlineKind::MovingAverage(3);
    assert_eq!(chart(&s).series[1].trendlines, [gridcraft_model::Trendline { kind, intercept: None, ..look }], "an intercept is one of its own kind");
    // Without it another one is added, as before.
    s.execute("chart.addElement", trend(json!({}))).unwrap();
    assert_eq!(chart(&s).series[1].trendlines.len(), 2);
    s.execute("chart.addElement", trend(json!({"replace": true}))).unwrap();
    assert_eq!((chart(&s).series[1].trendlines.len(), chart(&s).series[0].trendlines.len()), (1, 0));
}

#[test]
fn bars_take_a_gap_and_an_overlap() {
    let mut s = charted(json!({"type": "column"}));
    let mut bars = |change: Json| {
        s.execute("chart.set", change).unwrap();
        chart(&s).bars
    };
    let both = |gap, overlap| [BarSpacing { gap, overlap }; 2];
    assert_eq!(bars(json!({"gapWidth": 50, "overlap": -20})), both(Some(50), Some(-20)));
    assert_eq!(bars(json!({"overlap": 30})), both(Some(50), Some(30)), "the other one stays");
    assert_eq!(bars(json!({"gapWidth": null, "overlap": null})), both(None, None));
    assert_eq!(bars(json!({"gapWidth": 500, "overlap": -100})), both(Some(500), Some(-100)));
    assert_eq!(bars(json!({"gapWidth": 150, "overlap": 0})), both(None, None), "the usual ones are not said");
    for wrong in [json!({"gapWidth": "wide"}), json!({"gapWidth": 501}), json!({"gapWidth": -1}), json!({"overlap": 101}), json!({"overlap": 2.5})] {
        assert!(s.execute("chart.set", wrong.clone()).is_err(), "{wrong}");
        assert_eq!(chart(&s).bars, both(None, None), "{wrong}");
    }
    let mut s = charted(json!({"type": "line"}));
    assert!(s.execute("chart.set", json!({"gapWidth": 50, "title": "Changed"})).is_err());
    assert_ne!(chart(&s).title.as_deref(), Some("Changed"));
}

#[test]
fn the_bars_of_each_axis_have_a_gap_of_their_own() {
    let mut s = charted(json!({"type": "column"}));
    assert!(s.execute("chart.set", json!({"gapWidth": 40, "barsOn": "y2"})).is_err(), "all are on the first axis");
    s.execute("chart.formatSelection", json!({"series": 1, "secondary": true})).unwrap();
    let mut gaps = |change: Json| {
        s.execute("chart.set", change).unwrap();
        chart(&s).bars.map(|bars| (bars.gap, bars.overlap))
    };
    assert_eq!(gaps(json!({"gapWidth": 40, "barsOn": "y2"})), [(None, None), (Some(40), None)]);
    assert_eq!(gaps(json!({"gapWidth": 300, "overlap": 25, "barsOn": "y"})), [(Some(300), Some(25)), (Some(40), None)]);
    assert_eq!(gaps(json!({"gapWidth": 60})), [(Some(60), Some(25)), (Some(60), None)], "without a word of an axis all of them");
    assert_eq!(gaps(json!({"gapWidth": null, "overlap": null, "barsOn": "y"})), [(None, None), (Some(60), None)]);
    assert!(s.execute("chart.set", json!({"gapWidth": 40, "barsOn": "both"})).is_err());
    // A line has none.
    s.execute("chart.formatSelection", json!({"series": 1, "type": "line"})).unwrap();
    assert!(s.execute("chart.set", json!({"gapWidth": 40, "barsOn": "y2"})).is_err());
}

#[test]
fn the_second_axis_has_a_name_while_there_are_series_on_it() {
    let mut s = charted(json!({"type": "column"}));
    let names = |s: &Session| {
        let c = chart(s);
        [c.x_title, c.y_title, c.y2_title].map(Option::unwrap_or_default)
    };
    assert!(s.execute("chart.set", json!({"y2Title": "Share"})).is_err());
    s.execute("chart.addElement", json!({"element": "axisTitles"})).unwrap();
    assert_eq!(names(&s), ["Axis Title", "Axis Title", ""]);
    s.execute("chart.formatSelection", json!({"series": 1, "secondary": true})).unwrap();
    s.execute("chart.set", json!({"yTitle": "Money", "y2Title": "Share"})).unwrap();
    s.execute("chart.addElement", json!({"element": "axisTitles"})).unwrap();
    assert_eq!(names(&s), ["Axis Title", "Money", "Share"], "it gives a name only where there is none");
    s.execute("chart.quickLayout", json!({"layout": 1})).unwrap();
    assert_eq!(names(&s), ["", "", ""]);
    s.execute("chart.quickLayout", json!({"layout": 5})).unwrap();
    assert_eq!(names(&s), ["Axis Title"; 3]);
    s.execute("chart.set", json!({"y2Title": null})).unwrap();
    assert_eq!(names(&s), ["Axis Title", "Axis Title", ""]);
    // An emptied name is none, not a name without letters.
    s.execute("chart.set", json!({"xTitle": "", "yTitle": " "})).unwrap();
    assert_eq!((chart(&s).x_title, chart(&s).y_title), (None, None));
}

#[test]
fn every_point_of_an_only_series_can_have_a_colour() {
    let mut s = charted(json!({"type": "column"}));
    assert!(s.execute("chart.set", json!({"varyColors": true})).is_err(), "two series keep theirs");
    s.execute("chart.setValuesRange", json!({"range": "B2:B4"})).unwrap();
    s.execute("chart.formatSelection", json!({"series": 0, "color": "#C00000"})).unwrap();
    s.execute("chart.set", json!({"varyColors": true})).unwrap();
    let c = chart(&s);
    assert!(c.varied() && c.series[0].color.is_none());
    s.execute("chart.set", json!({"varyColors": null})).unwrap();
    assert!(!chart(&s).varied());
    let mut s = charted(json!({"type": "pie"}));
    assert!(chart(&s).varied());
    s.execute("chart.set", json!({"varyColors": false})).unwrap();
    assert!(!chart(&s).varied());
}

#[test]
fn another_kind_of_chart_has_what_a_new_one_has() {
    // An area goes from one end of its axis to the other, and columns stand between the marks.
    let mut s = charted(json!({"type": "area"}));
    assert!(chart(&s).axes.x.on_marks);
    let mut kind = |kind: Json| {
        s.execute("chart.set", kind).unwrap();
        chart(&s)
    };
    assert!(!kind(json!({"type": "column"})).axes.x.on_marks);
    assert!(kind(json!({"type": "area", "subtype": "stacked"})).axes.x.on_marks);
    // What was chosen of it stays while the kind stays.
    kind(json!({"type": "column"}));
    let c = kind(json!({"type": "column", "gapWidth": 40, "overlap": -27}));
    assert_eq!(c.bars[0], BarSpacing { gap: Some(40), overlap: Some(-27) });
    // The bars of a stack stand on each other.
    let c = kind(json!({"type": "column", "subtype": "stacked"}));
    assert_eq!((c.kind, c.bars[0]), (ChartKind::ColumnStacked, BarSpacing { gap: Some(40), overlap: None }));
    assert_eq!(kind(json!({"type": "bar", "subtype": "stacked100", "overlap": 0})).bars[0].overlap, Some(0));
    assert_eq!(kind(json!({"type": "bar", "subtype": "stacked"})).bars[0].overlap, Some(0));
    assert_eq!(kind(json!({"type": "bar"})).bars[0].overlap, None);
}

#[test]
fn a_saved_chart_keeps_its_axes_and_its_bars() {
    let mut s = charted(json!({"type": "column"}));
    s.execute("chart.formatSelection", json!({"series": 1, "secondary": true})).unwrap();
    set(&mut s, "x", json!({"reversed": true, "labels": "high", "line": true}));
    set(&mut s, "y", json!({"min": 1, "max": 90, "major": 30, "logBase": 3, "unit": "hundreds", "line": false}));
    set(&mut s, "y2", json!({"max": 90, "numberFormat": "0.00", "crosses": "min", "line": true}));
    s.execute("chart.set", json!({"gapWidth": 33, "overlap": 10, "y2Title": "Share"})).unwrap();
    s.execute("chart.set", json!({"gapWidth": 75, "barsOn": "y2"})).unwrap();
    let before = chart(&s);
    let bytes = gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap();
    let (again, _) = gridcraft_xlsx::read_xlsx(&bytes).unwrap();
    let after = again.active().unwrap().charts[0].clone();
    assert_eq!((after.axes, after.bars, after.vary, after.y2_title), (before.axes, before.bars, before.vary, before.y2_title));
    assert_eq!(after.series.iter().map(|series| series.secondary).collect::<Vec<_>>(), [false, true]);
}
