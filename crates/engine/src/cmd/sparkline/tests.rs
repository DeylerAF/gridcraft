//! Sparklines through the functions of the engine: made, changed, grouped, copied, moved and cleared.

use gridcraft_core::{CellRef, Value};
use gridcraft_model::{Color, Sparkline, SparklineAxis, SparklineColors, SparklineEmpty, SparklineGroup, SparklineKind, SparklineLook};
use serde_json::{Value as Json, json};

use crate::Session;

/// Six rows of five numbers from A1.
fn book() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    let rows: Vec<Vec<i32>> = (0..6).map(|row| (0..5).map(|col| (row + 1) * (col - 2)).collect()).collect();
    run(&mut s, "range.setValues", json!({"range": "A1", "values": rows}));
    s
}

fn run(s: &mut Session, id: &str, p: Json) -> Json {
    s.execute(id, p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn at(cell: &str) -> CellRef {
    CellRef::parse(cell).unwrap()
}

fn all(s: &Session) -> Vec<Sparkline> {
    let mut sparklines = s.doc().unwrap().wb.active().unwrap().sparklines.clone();
    sparklines.sort_by_key(|sp| (sp.cell.row, sp.cell.col));
    sparklines
}

/// Each sparkline as its cell and what it plots.
fn told(s: &Session) -> Vec<String> {
    all(s).iter().map(|sp| format!("{} {}", sp.cell.a1(), sp.source)).collect()
}

fn one(s: &Session, cell: &str) -> Sparkline {
    all(s).into_iter().find(|sp| sp.cell == at(cell)).unwrap_or_else(|| panic!("no sparkline in {cell}"))
}

/// The group of each cell's sparkline.
fn groups(s: &Session, cells: &[&str]) -> Vec<Option<usize>> {
    cells.iter().map(|cell| one(s, cell).group.map(|group| group.id)).collect()
}

fn undone(s: &mut Session, before: &[Sparkline]) {
    run(s, "edit.undo", json!({}));
    assert_eq!(all(s), before);
}

#[test]
fn one_call_makes_a_sparkline_for_each_row_or_column_of_the_data() {
    let mut s = book();
    run(&mut s, "insert.sparkline", json!({"range": "A1:E1", "location": "F1"}));
    assert_eq!(one(&s, "F1"), Sparkline::new(at("F1"), "A1:E1", SparklineKind::Line, Color::Theme(4, 0)));
    // in its place, and one for each row
    run(&mut s, "insert.sparkline", json!({"range": "A1:E3", "location": "F1:F3", "type": "column"}));
    assert_eq!(told(&s), ["F1 A1:E1", "F2 A2:E2", "F3 A3:E3"]);
    let same = groups(&s, &["F1", "F2", "F3"]);
    assert!(same[0].is_some() && same.iter().all(|id| *id == same[0]), "{same:?}");
    // for each column, from another sheet
    run(&mut s, "home.insertSheet", json!({}));
    run(&mut s, "insert.sparkline", json!({"range": "Sheet1!A1:E6", "location": "A1:E1"}));
    assert_eq!(told(&s), ["A1 Sheet1!A1:A6", "B1 Sheet1!B1:B6", "C1 Sheet1!C1:C6", "D1 Sheet1!D1:D6", "E1 Sheet1!E1:E6"]);
    // of a square the ones in a column plot the rows
    run(&mut s, "insert.sparkline", json!({"range": "Sheet1!A1:C3", "location": "H1:H3"}));
    assert_eq!(one(&s, "H2").source, "Sheet1!A2:C2");
    run(&mut s, "insert.sparkline", json!({"range": "Sheet1!A1:C3", "location": "H5:J5"}));
    assert_eq!(one(&s, "I5").source, "Sheet1!B1:B3");
}

#[test]
fn a_place_that_does_not_fit_the_data_is_refused() {
    let mut s = book();
    let before = all(&s);
    for p in [
        json!({"range": "A1:E3", "location": "F1:G3"}),
        json!({"range": "A1:E3", "location": "F1:F4"}),
        json!({"range": "SUM(A1)", "location": "F1:F4"}),
        json!({"range": "A1:E1", "location": "here"}),
        json!({"range": "A1:E1", "location": "Other!F1"}),
        json!({"range": "A1:E1"}),
        json!({"range": "A1:E1", "location": "F1", "type": "pie"}),
        json!({"range": "A1:E1", "location": "F1", "weight": -1}),
        json!({"range": "A1:E1", "location": "F1", "high": "yes"}),
        json!({"range": "A1:E1", "location": "F1", "colors": {"middle": "#112233"}}),
        json!({"range": "A1:E1", "location": "F1", "minimum": "low"}),
        json!({"range": "A1:E1", "location": "F1", "dates": "A1:"}),
    ] {
        assert!(s.execute("insert.sparkline", p.clone()).is_err(), "{p}");
    }
    assert_eq!(all(&s), before);
    assert!(s.execute("sparkline.set", json!({"range": "F1", "type": "column"})).is_err(), "there is none");
    assert!(s.execute("sparkline.clear", json!({"range": "F1"})).is_err());
}

#[test]
fn a_change_is_for_the_whole_group() {
    let mut s = book();
    run(&mut s, "insert.sparkline", json!({"range": "A1:E3", "location": "F1:F3"}));
    run(&mut s, "insert.sparkline", json!({"range": "A5:E5", "location": "F5"}));
    let before = all(&s);
    run(
        &mut s,
        "sparkline.set",
        json!({"range": "F2", "type": "column", "color": "#00AA00", "high": true, "axis": true, "colors": {"high": "#112233", "low": {"theme": 5}},
               "minimum": 0, "maximum": "group", "emptyCells": "span", "hiddenCells": true, "rightToLeft": true, "dates": "A6:E6"}),
    );
    let colors = SparklineColors {
        high: Some(Color::Rgb(0x112233)),
        low: Some(Color::Theme(5, 0)),
        axis: Some(SparklineColors::AXIS),
        negative: SparklineLook::plain(SparklineKind::Column).colors.negative,
        ..SparklineColors::default()
    };
    let look =
        SparklineLook { high: true, axis: true, negative: true, right_to_left: true, dates: Some("A6:E6".into()), colors, ..Default::default() };
    for cell in ["F1", "F2", "F3"] {
        let sp = one(&s, cell);
        assert_eq!((sp.kind, sp.color, sp.looks()), (SparklineKind::Column, Color::Rgb(0x00AA00), look.clone()), "{cell}");
        let group = sp.group.unwrap();
        assert_eq!((group.minimum, group.maximum), (Some(SparklineAxis::Custom(Some(0.0))), Some(SparklineAxis::Group)));
        assert_eq!((group.empty, group.display_hidden), (Some(SparklineEmpty::Span), Some(true)));
    }
    assert_eq!(one(&s, "F5"), before[3], "another group stays as it is");
    undone(&mut s, &before);
    // one that is alone gets a group when it is told something only a group has, and loses it with it
    run(&mut s, "sparkline.set", json!({"range": "F5", "minimum": -3.5}));
    assert_eq!(one(&s, "F5").group.map(|group| group.minimum), Some(Some(SparklineAxis::Custom(Some(-3.5)))));
    run(&mut s, "sparkline.set", json!({"range": "F5", "minimum": "auto", "dates": null, "weight": 0.75}));
    assert_eq!(one(&s, "F5"), before[3]);
}

#[test]
fn what_is_shown_says_its_colour_and_a_line_is_plain_again() {
    let mut s = book();
    run(&mut s, "insert.sparkline", json!({"range": "A1:E1", "location": "F1", "last": true, "markers": true, "weight": 2.25}));
    let sp = one(&s, "F1");
    assert_eq!((sp.markers, sp.looks().weight, sp.looks().colors.last), (true, 2.25, Some(SparklineColors::SET_OFF)));
    assert_eq!(sp.looks().colors.markers, None, "the dots are in the colour of the line");
    run(&mut s, "sparkline.set", json!({"range": "F1", "last": false, "markers": false, "weight": 0.75, "colors": {"last": null}}));
    assert_eq!(one(&s, "F1").look, None);
}

#[test]
fn the_data_of_one_sparkline_is_changed_alone() {
    let mut s = book();
    run(&mut s, "insert.sparkline", json!({"range": "A1:E3", "location": "F1:F3"}));
    run(&mut s, "sparkline.set", json!({"range": "F2", "source": "A5:D5"}));
    assert_eq!(told(&s), ["F1 A1:E1", "F2 A5:D5", "F3 A3:E3"]);
    let before = all(&s);
    assert!(s.execute("sparkline.set", json!({"range": "F1:F2", "source": "A5:D5"})).is_err());
    assert!(s.execute("sparkline.set", json!({"range": "F1", "source": "A5:"})).is_err());
    assert_eq!(all(&s), before);
}

#[test]
fn groups_are_made_and_undone_and_cleared() {
    let mut s = book();
    run(&mut s, "insert.sparkline", json!({"range": "A1:E1", "location": "F1", "type": "column", "color": "#AA0000", "minimum": 0}));
    run(&mut s, "insert.sparkline", json!({"range": "A2:E3", "location": "F2:F3"}));
    let first = one(&s, "F1");
    run(&mut s, "selection.set", json!({"range": "F1:F2"}));
    run(&mut s, "sparkline.group", json!({}));
    let two = one(&s, "F2");
    assert_eq!((two.kind, two.color, two.source.as_str()), (first.kind, first.color, "A2:E2"));
    let ids = groups(&s, &["F1", "F2"]);
    assert!(ids[0].is_some() && ids[0] == ids[1]);
    assert_eq!(one(&s, "F1").group.unwrap().minimum, Some(SparklineAxis::Custom(Some(0.0))));
    assert_eq!(groups(&s, &["F3"]), [None], "the one that is left is alone");
    run(&mut s, "sparkline.ungroup", json!({"range": "F1:F2"}));
    let ids = groups(&s, &["F1", "F2"]);
    assert!(ids[0].is_some() && ids[1].is_some() && ids[0] != ids[1], "each with the settings it had: {ids:?}");
    // only the ones of the cells, or the whole groups of them
    run(&mut s, "sparkline.group", json!({"range": "F1:F3"}));
    let before = all(&s);
    run(&mut s, "sparkline.clear", json!({"range": "F2"}));
    assert_eq!(told(&s), ["F1 A1:E1", "F3 A3:E3"]);
    undone(&mut s, &before);
    run(&mut s, "sparkline.clear", json!({"range": "F2", "groups": true}));
    assert!(all(&s).is_empty());
}

#[test]
fn a_fill_takes_sparklines_along_into_the_group_of_the_first() {
    let mut s = book();
    run(&mut s, "insert.sparkline", json!({"range": "A1:E1", "location": "F1", "type": "column", "dates": "A6:E6"}));
    let before = all(&s);
    run(&mut s, "edit.autoFill", json!({"source": "F1", "target": "F1:F4"}));
    assert_eq!(told(&s), ["F1 A1:E1", "F2 A2:E2", "F3 A3:E3", "F4 A4:E4"]);
    let ids = groups(&s, &["F1", "F2", "F3", "F4"]);
    assert!(ids[0].is_some() && ids.iter().all(|id| *id == ids[0]), "{ids:?}");
    assert_eq!(one(&s, "F4").looks().dates.as_deref(), Some("A6:E6"), "the days are the ones of the group");
    undone(&mut s, &before);
    run(&mut s, "edit.redo", json!({}));
    // more of a group that is there already, and upwards
    run(&mut s, "edit.autoFill", json!({"source": "F4", "target": "F4:F5"}));
    assert_eq!(groups(&s, &["F5"]), [ids[0]]);
    run(&mut s, "home.numberFormat", json!({"range": "F1", "code": "0.0"}));
    // filling only the formats, or the values, leaves them
    let before = all(&s);
    run(&mut s, "edit.autoFill", json!({"source": "F1", "target": "F1:H1", "mode": "formats"}));
    assert_eq!(all(&s), before);
}

#[test]
fn a_copy_plots_the_cells_beside_it_and_replaces_what_is_there() {
    let mut s = book();
    run(&mut s, "insert.sparkline", json!({"range": "A1:E2", "location": "F1:F2", "high": true}));
    run(&mut s, "insert.sparkline", json!({"range": "$A$4:$E$4", "location": "F4"}));
    run(&mut s, "insert.sparkline", json!({"range": "A6:E6", "location": "F6"}));
    let before = all(&s);
    run(&mut s, "edit.copy", json!({"range": "F1:F2"}));
    run(&mut s, "edit.paste", json!({"at": "F5"}));
    assert_eq!(told(&s), ["F1 A1:E1", "F2 A2:E2", "F4 $A$4:$E$4", "F5 A5:E5", "F6 A6:E6"]);
    let ids = groups(&s, &["F1", "F2", "F5", "F6"]);
    assert!(ids[0] == ids[1] && ids[2] == ids[3] && ids[2].is_some() && ids[0] != ids[2], "a group of their own: {ids:?}");
    assert_eq!(one(&s, "F6").look, one(&s, "F1").look);
    undone(&mut s, &before);
    // cells without one take the ones away that they are pasted over
    run(&mut s, "edit.copy", json!({"range": "A1:A2"}));
    run(&mut s, "edit.paste", json!({"at": "F1"}));
    assert_eq!(told(&s), ["F4 $A$4:$E$4", "F6 A6:E6"]);
    undone(&mut s, &before);
    // the values, the formats and the formulas of cells do not bring them
    run(&mut s, "edit.copy", json!({"range": "F1:F2"}));
    for what in ["values", "formats", "formulas"] {
        run(&mut s, "edit.pasteSpecial", json!({"what": what, "at": "H1"}));
        assert_eq!(all(&s), before, "{what}");
    }
    // a pinned range stays, and one off the sheet is an error
    run(&mut s, "edit.copy", json!({"range": "F4"}));
    run(&mut s, "edit.paste", json!({"at": "H5"}));
    assert_eq!(one(&s, "H5").source, "$A$4:$E$4");
    run(&mut s, "edit.copy", json!({"range": "F1"}));
    run(&mut s, "edit.paste", json!({"at": "D1"}));
    assert_eq!(one(&s, "D1").source, "#REF!");
}

#[test]
fn a_block_pasted_many_times_or_turned_brings_its_sparklines() {
    let mut s = book();
    run(&mut s, "insert.sparkline", json!({"range": "A1:E1", "location": "F1"}));
    run(&mut s, "edit.copy", json!({"range": "F1"}));
    run(&mut s, "selection.set", json!({"range": "F2:F4"}));
    run(&mut s, "edit.paste", json!({}));
    assert_eq!(told(&s), ["F1 A1:E1", "F2 A2:E2", "F3 A3:E3", "F4 A4:E4"]);
    let ids = groups(&s, &["F1", "F2", "F3", "F4"]);
    assert!(ids[0].is_none() && ids[1].is_some() && ids[1] == ids[2] && ids[2] == ids[3], "{ids:?}");
    // turned: a row of data beside the cell is a column of it above
    run(&mut s, "edit.copy", json!({"range": "F1"}));
    run(&mut s, "edit.pasteSpecial", json!({"what": "all", "transpose": true, "at": "J9"}));
    assert_eq!(one(&s, "J9").source, "J4:J8");
}

#[test]
fn on_another_sheet_a_copy_plots_that_sheet_and_a_cut_the_one_it_came_from() {
    let mut s = book();
    // as a file has them, with the name of the sheet
    run(&mut s, "insert.sparkline", json!({"range": "Sheet1!A1:E2", "location": "F1:F2", "dates": "Sheet1!A6:E6"}));
    run(&mut s, "home.insertSheet", json!({"name": "Other"}));
    run(&mut s, "sheet.activate", json!({"sheet": "Sheet1"}));
    let before = all(&s);
    run(&mut s, "edit.copy", json!({"range": "F1:F2"}));
    run(&mut s, "sheet.activate", json!({"sheet": "Other"}));
    run(&mut s, "edit.paste", json!({"at": "F3"}));
    assert_eq!(told(&s), ["F3 A3:E3", "F4 A4:E4"]);
    assert_eq!(one(&s, "F3").looks().dates.as_deref(), Some("A6:E6"));
    run(&mut s, "sheet.activate", json!({"sheet": "Sheet1"}));
    assert_eq!(all(&s), before);
    run(&mut s, "sparkline.set", json!({"range": "F1", "source": "A1:E1"}));
    run(&mut s, "edit.cut", json!({"range": "F1:F2"}));
    run(&mut s, "sheet.activate", json!({"sheet": "Other"}));
    run(&mut s, "edit.paste", json!({"at": "H1"}));
    assert_eq!(told(&s), ["H1 Sheet1!A1:E1", "H2 Sheet1!A2:E2", "F3 A3:E3", "F4 A4:E4"]);
    let ids = groups(&s, &["H1", "H2", "F3", "F4"]);
    assert!(ids[0].is_some() && ids[0] == ids[1] && ids[2] == ids[3] && ids[0] != ids[2], "{ids:?}");
    run(&mut s, "sheet.activate", json!({"sheet": "Sheet1"}));
    assert!(all(&s).is_empty());
}

#[test]
fn a_cut_moves_sparklines_and_what_moves_with_them() {
    let mut s = book();
    run(&mut s, "insert.sparkline", json!({"range": "A1:E3", "location": "F1:F3"}));
    run(&mut s, "insert.sparkline", json!({"range": "A5:E5", "location": "H2"}));
    let ids = groups(&s, &["F1", "F3"]);
    run(&mut s, "edit.cut", json!({"range": "F1:F2"}));
    run(&mut s, "edit.paste", json!({"at": "H1"}));
    assert_eq!(told(&s), ["H1 A1:E1", "H2 A2:E2", "F3 A3:E3"]);
    assert_eq!(groups(&s, &["H1", "H2", "F3"]), [ids[0], ids[0], ids[1]], "they stay in their group");
    // with their data
    run(&mut s, "edit.cut", json!({"range": "A1:H1"}));
    run(&mut s, "edit.paste", json!({"at": "A10"}));
    assert_eq!(told(&s), ["H2 A2:E2", "F3 A3:E3", "H10 A10:E10"]);
}

#[test]
fn a_block_pasted_over_its_filtered_rows_keeps_the_sparklines_of_the_hidden_ones() {
    let mut s = book();
    run(&mut s, "range.setValues", json!({"range": "H1", "values": [["Kind"], ["a"], ["b"], ["a"]]}));
    run(&mut s, "insert.sparkline", json!({"range": "A1:E4", "location": "I1:I4"}));
    run(&mut s, "data.filter", json!({"range": "H1:H4"}));
    run(&mut s, "data.filterBy", json!({"column": "H", "values": ["a"]}));
    run(&mut s, "edit.clearAll", json!({"range": "I1:I4"}));
    assert_eq!(told(&s), ["I3 A3:E3"]);
}

#[test]
fn clearing_all_of_a_cell_takes_its_sparkline_and_clearing_its_contents_does_not() {
    let mut s = book();
    run(&mut s, "insert.sparkline", json!({"range": "A1:E2", "location": "F1:F2"}));
    let before = all(&s);
    for id in ["edit.clearContents", "edit.clearFormats"] {
        run(&mut s, id, json!({"range": "F1"}));
        assert_eq!(all(&s), before, "{id}");
    }
    run(&mut s, "edit.clearAll", json!({"range": "F1"}));
    assert_eq!(told(&s), ["F2 A2:E2"]);
}

#[test]
fn the_sparklines_of_a_protected_sheet_stay() {
    let mut s = book();
    run(&mut s, "insert.sparkline", json!({"range": "A1:E2", "location": "F1:F2"}));
    run(&mut s, "home.formatCells", json!({"range": "F2", "style": {"protection": {"locked": false}}}));
    run(&mut s, "review.protectSheet", json!({}));
    let before = all(&s);
    for (id, p) in [
        ("insert.sparkline", json!({"range": "A3:E3", "location": "F2"})),
        ("sparkline.set", json!({"range": "F2", "type": "column"})),
        ("sparkline.clear", json!({"range": "F2"})),
        ("sparkline.group", json!({"range": "F1:F2"})),
        ("sparkline.ungroup", json!({"range": "F1:F2"})),
        ("edit.clearAll", json!({"range": "F1:F2"})),
    ] {
        assert!(s.execute(id, p).is_err(), "{id}");
        assert_eq!(all(&s), before, "{id}");
    }
    // an unlocked cell can be emptied
    run(&mut s, "edit.clearAll", json!({"range": "F2"}));
    assert_eq!(told(&s), ["F1 A1:E1"]);
}

#[test]
fn the_sparklines_of_a_copied_sheet_plot_the_copy() {
    let mut s = book();
    run(&mut s, "home.insertSheet", json!({"name": "Other"}));
    run(&mut s, "range.setValues", json!({"range": "A1", "values": [[1, 2, 3]]}));
    run(&mut s, "sheet.activate", json!({"sheet": "Sheet1"}));
    run(&mut s, "insert.sparkline", json!({"range": "Sheet1!A1:E1", "location": "F1", "dates": "Sheet1!A6:E6"}));
    run(&mut s, "insert.sparkline", json!({"range": "Other!A1:C1", "location": "F2"}));
    run(&mut s, "insert.sparkline", json!({"range": "A3:E3", "location": "F3"}));
    run(&mut s, "sheet.move", json!({"sheet": "Sheet1", "to": 2, "copy": true}));
    let wb = &s.doc().unwrap().wb;
    let copy = wb.sheets.iter().find(|sh| sh.name == "Sheet1 (2)").unwrap();
    let sources: Vec<&str> = copy.sparklines.iter().map(|sp| sp.source.as_str()).collect();
    assert_eq!(sources, ["'Sheet1 (2)'!A1:E1", "Other!A1:C1", "A3:E3"]);
    assert_eq!(copy.sparklines[0].looks().dates.as_deref(), Some("'Sheet1 (2)'!A6:E6"));
}

#[test]
fn rows_put_in_and_a_new_name_of_the_sheet_reach_the_dates_too() {
    let mut s = book();
    run(&mut s, "insert.sparkline", json!({"range": "Sheet1!A2:E2", "location": "F2", "dates": "Sheet1!A6:E6"}));
    run(&mut s, "home.insertRows", json!({"rows": "1:2"}));
    run(&mut s, "sheet.rename", json!({"name": "New"}));
    let sp = one(&s, "F4");
    assert_eq!((sp.source.as_str(), sp.looks().dates.as_deref()), ("New!A4:E4", Some("New!A8:E8")));
}

#[test]
fn charts_told_to_share_a_scale_share_one() {
    let mut s = book();
    // Charts of a file that names no group are each on their own.
    run(&mut s, "insert.sparkline", json!({"range": "A1:E3", "location": "F1:F3"}));
    run(&mut s, "sparkline.ungroup", json!({"range": "F1:F3"}));
    run(&mut s, "sparkline.set", json!({"range": "F1:F2", "minimum": "group", "maximum": "group"}));
    let ids = groups(&s, &["F1", "F2", "F3"]);
    assert!(ids[0].is_some() && ids[0] == ids[1] && ids[2] != ids[0], "{ids:?}");
    // The ones that already are of a group keep it.
    run(&mut s, "sparkline.set", json!({"range": "F3", "minimum": "group"}));
    assert_eq!(groups(&s, &["F1", "F2"]), [ids[0], ids[1]]);
    assert_ne!(groups(&s, &["F3"])[0], ids[0]);
}

#[test]
fn quick_analysis_makes_one_group() {
    let mut s = book();
    run(&mut s, "analysis.addSparklines", json!({"range": "A1:E3"}));
    let ids: Vec<Option<usize>> = all(&s).iter().map(|sp| sp.group.map(|group| group.id)).collect();
    assert!(ids.len() > 1 && ids[0].is_some() && ids.iter().all(|id| *id == ids[0]), "{ids:?}");
    let alone = SparklineGroup::alone(ids[0].unwrap());
    assert_eq!(all(&s)[0].group, Some(alone));
}

#[test]
fn a_chart_is_told_which_cells_it_plots() {
    let mut s = book();
    let id = run(&mut s, "insert.chart", json!({"range": "A1:E3", "type": "line"}))["chart"].clone();
    let plotted = |s: &Session| s.doc().unwrap().wb.active().unwrap().charts[0].plotted;
    assert_eq!((plotted(&s).hidden, plotted(&s).blanks), (false, SparklineEmpty::Gap));
    run(&mut s, "chart.set", json!({"chart": id, "hiddenCells": true, "emptyCells": "span"}));
    assert_eq!((plotted(&s).hidden, plotted(&s).blanks), (true, SparklineEmpty::Span));
    run(&mut s, "chart.set", json!({"chart": id, "title": "Sold"}));
    assert_eq!((plotted(&s).hidden, plotted(&s).blanks), (true, SparklineEmpty::Span));
    assert!(s.execute("chart.set", json!({"chart": id, "emptyCells": "what"})).is_err());
}

#[test]
fn a_sparkline_is_not_what_a_cell_holds() {
    let mut s = book();
    run(&mut s, "insert.sparkline", json!({"range": "A1:E1", "location": "F1"}));
    assert_eq!(s.doc().unwrap().wb.active().unwrap().value(at("F1")), Value::Empty);
}
