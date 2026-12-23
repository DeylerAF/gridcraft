use super::*;

#[test]
fn filter_blanks_include_empty_text_and_formula_results() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["id", "f"], ["e", null], ["ef", "=\"\""], ["sp", " "], ["z", 0]]})).unwrap();
    s.execute("data.filter", json!({"range": "A1:B5"})).unwrap();
    let r = s.execute("data.filterBy", json!({"column": "B", "values": [], "blanks": true})).unwrap();
    assert_eq!(r["hiddenRows"], json!(1));
    let vals = filter_values(&s.doc().unwrap().wb, 0, 1);
    // The `=""` result joins (Blanks) instead of showing as its own empty entry.
    assert!(!vals.iter().any(|(t, _)| t.is_empty()), "{vals:?}");
    let blanks: Vec<_> = vals.into_iter().filter(|(t, _)| t == "(Blanks)").collect();
    assert_eq!(blanks, vec![("(Blanks)".to_string(), true)]);
}

#[test]
fn subtotal_honours_header_false() {
    // #131: with header:false the first data row was treated as a header and left out of its
    // group's subtotal and the grand total.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["East", 10], ["East", 20], ["West", 30], ["West", 40]]})).unwrap();
    s.execute("data.subtotal", json!({"range": "A1:B4", "groupBy": "A", "function": "sum", "columns": ["B"], "header": false})).unwrap();
    let get = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap();
    assert_eq!(get(&mut s, "A1")["value"], json!("East"));
    assert_eq!(get(&mut s, "A3")["text"], json!("East Total"));
    assert_eq!(get(&mut s, "B3")["value"], json!(30.0), "East's subtotal counts both East rows");
    assert_eq!(get(&mut s, "A7")["text"], json!("Grand Total"));
    assert_eq!(get(&mut s, "B7")["value"], json!(100.0), "the grand total counts every data row");
}

#[test]
fn subtotal_of_the_grouping_field_keeps_its_captions() {
    // #4264: counting the grouping field wrote its formulas over the "A Count", "B Count" and
    // "Grand Count" captions. Excel inserts a caption column and shifts the list right instead.
    for columns in [json!(["A", "B"]), json!(["A"])] {
        let mut s = Session::new();
        s.new_workbook();
        s.execute("range.setValues", json!({"range": "A1", "values": [["Group", "Amount"], ["A", 10], ["A", 20], ["B", 30]]})).unwrap();
        s.execute("data.subtotal", json!({"range": "A1:B4", "groupBy": "A", "columns": columns, "function": "count"})).unwrap();
        let get = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap();
        assert_eq!(get(&mut s, "A4")["text"], json!("A Count"), "{columns}");
        assert_eq!(get(&mut s, "A6")["text"], json!("B Count"), "{columns}");
        assert_eq!(get(&mut s, "A7")["text"], json!("Grand Count"), "{columns}");
        assert_eq!(get(&mut s, "B1")["value"], json!("Group"), "{columns}");
        assert_eq!(get(&mut s, "B2")["value"], json!("A"), "{columns}");
        assert_eq!(get(&mut s, "C2")["value"], json!(10.0), "{columns}");
        assert_eq!(get(&mut s, "B4")["formula"], json!("=SUBTOTAL(3,B2:B3)"), "{columns}");
        assert_eq!(get(&mut s, "B4")["value"], json!(2.0), "{columns}");
        assert_eq!(get(&mut s, "B6")["value"], json!(1.0), "{columns}");
        assert_eq!(get(&mut s, "B7")["value"], json!(3.0), "{columns}");
        let amount = |s: &mut Session, a: &str| get(s, a)["value"].clone();
        if columns.as_array().is_some_and(|c| c.len() == 2) {
            assert_eq!(amount(&mut s, "C4"), json!(2.0));
            assert_eq!(amount(&mut s, "C6"), json!(1.0));
            assert_eq!(amount(&mut s, "C7"), json!(3.0));
        } else {
            assert_eq!(amount(&mut s, "C4"), json!(null), "Amount is not summarised");
        }
        // One undo takes the caption column back out with the subtotals.
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(get(&mut s, "A4")["value"], json!("B"), "{columns}");
        assert_eq!(get(&mut s, "B4")["value"], json!(30.0), "{columns}");
    }
}

#[test]
fn subtotal_rolls_back_caption_column_when_row_insert_is_refused() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Group", "Amount"], ["A", 10], ["A", 20], ["B", 30]]})).unwrap();
    s.execute("review.protectSheet", json!({"insertColumns": true, "insertRows": false})).unwrap();
    let undo_before = s.doc().unwrap().undo.len();
    let err = s.execute("data.subtotal", json!({"range": "A1:B4", "groupBy": "A", "columns": ["A", "B"], "function": "count"})).unwrap_err();
    assert!(!err.to_string().is_empty());
    let get = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap();
    assert_eq!(get(&mut s, "A1")["value"], json!("Group"), "caption column must be rolled back");
    assert_eq!(get(&mut s, "B1")["value"], json!("Amount"));
    assert_eq!(s.doc().unwrap().undo.len(), undo_before, "failed subtotal must not add an undo step");
}

#[test]
fn subtotal_shifts_only_columns_at_or_after_range_start() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Code", "Group", "Amount"], [1, "A", 10], [2, "A", 20], [3, "B", 30]]})).unwrap();
    s.execute("data.subtotal", json!({"range": "B1:C4", "groupBy": "B", "columns": ["A", "B"], "function": "sum"})).unwrap();
    let get = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap();
    assert_eq!(get(&mut s, "B4")["text"], json!("A Total"));
    assert_eq!(get(&mut s, "B6")["text"], json!("B Total"));
    assert_eq!(get(&mut s, "B7")["text"], json!("Grand Total"));
    assert_eq!(get(&mut s, "A4")["formula"], json!("=SUBTOTAL(9,A2:A3)"));
    assert_eq!(get(&mut s, "A4")["value"], json!(3.0));
    assert_eq!(get(&mut s, "A6")["value"], json!(3.0));
    assert_eq!(get(&mut s, "A7")["value"], json!(6.0));
    assert_eq!(get(&mut s, "C1")["value"], json!("Group"));
    assert_eq!(get(&mut s, "D1")["value"], json!("Amount"));
}

#[test]
fn subtotal_clamps_bold_endpoint_at_last_column_and_keeps_overflow_refusal() {
    for range in ["A1:XFD4", "1:4"] {
        let mut s = Session::new();
        s.new_workbook();
        s.execute("range.setValues", json!({"range": "A1", "values": [["Group", "Amount"], ["A", 10], ["A", 20], ["B", 30]]})).unwrap();
        s.execute("data.subtotal", json!({"range": range, "groupBy": "A", "columns": ["A"], "function": "count"})).unwrap();
        let get = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap();
        assert_eq!(get(&mut s, "A4")["text"], json!("A Count"), "{range}");
        assert_eq!(get(&mut s, "A6")["text"], json!("B Count"), "{range}");
        assert_eq!(get(&mut s, "A7")["text"], json!("Grand Count"), "{range}");
        assert_eq!(get(&mut s, "B1")["value"], json!("Group"), "{range}");
        assert_eq!(get(&mut s, "C2")["value"], json!(10.0), "{range}");
        assert_eq!(get(&mut s, "B4")["formula"], json!("=SUBTOTAL(3,B2:B3)"), "{range}");
        assert_eq!(get(&mut s, "B4")["value"], json!(2.0), "{range}");
        assert_eq!(get(&mut s, "B6")["value"], json!(1.0), "{range}");
        assert_eq!(get(&mut s, "B7")["value"], json!(3.0), "{range}");
        let wb = &s.doc().unwrap().wb;
        let sh = wb.active().unwrap();
        for cell in ["A4", "B4", "A6", "B6"] {
            let at = CellRef::parse(cell).unwrap();
            assert!(wb.styles.get(sh.style_id(at)).font.bold, "{range}: {cell} should be bold");
        }
    }

    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Group", "Amount"], ["A", 10], ["A", 20], ["B", 30]]})).unwrap();
    s.execute("cell.set", json!({"cell": "XFD1", "input": "edge"})).unwrap();
    let undo_before = s.doc().unwrap().undo.len();
    let err = s.execute("data.subtotal", json!({"range": "A1:XFD4", "groupBy": "A", "columns": ["A"], "function": "count"})).unwrap_err();
    assert!(err.to_string().contains("shift nonblank cells off of the worksheet"), "{err}");
    let get = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap();
    assert_eq!(get(&mut s, "A1")["value"], json!("Group"));
    assert_eq!(get(&mut s, "B1")["value"], json!("Amount"));
    assert_eq!(get(&mut s, "XFD1")["value"], json!("edge"));
    assert_eq!(s.doc().unwrap().undo.len(), undo_before);
}

#[test]
fn subtotal_puts_summary_rows_below_their_detail() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Region", "Sales"], ["East", 10], ["East", 20], ["West", 30]]})).unwrap();
    s.execute("data.outlineSettings", json!({"summaryBelow": false})).unwrap();
    s.execute("data.subtotal", json!({"range": "A1:B4", "groupBy": "A", "columns": ["B"]})).unwrap();
    let sh = s.doc().unwrap().wb.active().unwrap().clone();
    assert!(sh.summary_below, "the totals sit below their groups");
    // East's detail is rows 2–3 and its total row 4: showing level 2 keeps the total showing.
    s.execute("data.showLevels", json!({"rows": 2})).unwrap();
    let hidden = |s: &Session, row: u32| s.doc().unwrap().wb.active().unwrap().is_row_hidden(row);
    assert!(hidden(&s, 1) && hidden(&s, 2), "East's detail rows are hidden");
    assert!(!hidden(&s, 3), "East Total stays visible");
    // One undo takes the subtotals and the setting back.
    s.execute("edit.undo", json!({})).unwrap();
    s.execute("edit.undo", json!({})).unwrap();
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert!(!sh.summary_below);
    assert_eq!(sh.value(CellRef::new(3, 0)).display(), "West");
}

#[test]
fn subtotal_that_fails_part_way_changes_nothing() {
    // The grand total's row pushes the marker past the last row, after the group total went in.
    // The failed command must leave the sheet as it was and journal nothing.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Region", "Sales"], ["East", 10], ["East", 20]]})).unwrap();
    s.execute("cell.set", json!({"cell": "Z1048575", "input": "marker"})).unwrap();
    let journal = s.journal.len();
    assert!(s.execute("data.subtotal", json!({"range": "A1:B3", "groupBy": "A", "columns": ["B"]})).is_err());
    let sh = s.doc().unwrap().wb.active().unwrap().clone();
    assert_eq!(sh.value(CellRef::new(3, 0)).display(), "", "no group total was left behind");
    assert_eq!(sh.value(CellRef::new(1048574, 25)).display(), "marker");
    assert_eq!(s.journal.len(), journal);
}

#[test]
fn filter_list_orders_arabic_like_sort() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["H"], ["بج"], ["بُت"], ["\u{200F}بب"]]})).unwrap();
    s.execute("data.filter", json!({"range": "A1:A4"})).unwrap();
    let doc = s.doc().unwrap();
    let list: Vec<String> = filter_values(&doc.wb, 0, 0).into_iter().map(|(t, _)| t).collect();
    assert_eq!(list, ["\u{200F}بب", "بُت", "بج"]);
}

#[test]
fn filter_by_huge_numeric_column_is_rejected_not_overflowed() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "B1", "values": [["Name", "Qty"], ["a", 1], ["b", 2]]})).unwrap();
    s.execute("data.filter", json!({"range": "B1:C3"})).unwrap();
    for col in [json!(2), json!(u64::from(u32::MAX)), json!(u64::MAX)] {
        let err = s.execute("data.filterBy", json!({"column": col, "values": ["a"]})).unwrap_err();
        assert!(err.to_string().contains("column outside the filter range"), "{col}: {err}");
    }
    let ok = s.execute("data.filterBy", json!({"column": 0, "values": ["a"]})).unwrap();
    assert_eq!(ok["hiddenRows"], json!(1));
}

#[test]
fn filter_by_inside_a_table_installs_the_autofilter_and_keeps_the_button() {
    for sel in [json!({"cell": "A1"}), json!({"cell": "A2"}), json!({"range": "A1:A3"})] {
        let mut s = Session::new();
        s.new_workbook();
        s.execute("range.setValues", json!({"range": "A1", "values": [["H"], ["a"], ["b"]]})).unwrap();
        s.execute("insert.table", json!({"range": "A1:A3", "header": true})).unwrap();
        s.execute("selection.set", sel.clone()).unwrap();
        s.execute("data.filterBy", json!({"column": "A", "values": ["a"]})).unwrap();
        let sh = s.doc().unwrap().wb.active().unwrap();
        assert_eq!(sh.autofilter.as_ref().map(|a| a.range.a1()), Some("A1:A3".to_string()), "{sel}");
        assert!(sh.tables[0].filter_button, "{sel}");
        assert!(!sh.is_row_hidden(1), "{sel}");
        assert!(sh.is_row_hidden(2), "{sel}");
        assert_eq!(sh.value(CellRef::new(2, 0)).display(), "b", "{sel}");
    }
}

#[test]
fn autofilter_range_grows_when_a_value_is_entered_in_the_row_below() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Name", "Qty"], ["d", 4], ["b", 2]]})).unwrap();
    s.execute("data.filter", json!({"range": "A1:B3"})).unwrap();
    let range = |s: &Session| s.doc().unwrap().wb.active().unwrap().autofilter.as_ref().map(|a| a.range.a1());
    s.execute("cell.set", json!({"cell": "A4", "input": "e"})).unwrap();
    assert_eq!(range(&s), Some("A1:B4".to_string()));
    s.execute("range.setValues", json!({"range": "A5", "values": [["f", 6]]})).unwrap();
    assert_eq!(range(&s), Some("A1:B5".to_string()));
    // A row typed after a blank row does not grow it.
    s.execute("cell.set", json!({"cell": "A7", "input": "x"})).unwrap();
    assert_eq!(range(&s), Some("A1:B5".to_string()));
    // A cell outside the filter's columns does not either.
    s.execute("cell.set", json!({"cell": "C6", "input": "x"})).unwrap();
    assert_eq!(range(&s), Some("A1:B5".to_string()));
    // Empty text is a blank entry, not a value.
    s.execute("range.setValues", json!({"range": "A6", "parse": false, "values": [[""]]})).unwrap();
    assert_eq!(range(&s), Some("A1:B5".to_string()));
    // A formula and Ctrl+Enter (range.fill) are entries too.
    s.execute("cell.set", json!({"cell": "B6", "input": "=1+1"})).unwrap();
    assert_eq!(range(&s), Some("A1:B6".to_string()));
    s.execute("range.fill", json!({"range": "A7:B7", "input": "g"})).unwrap();
    assert_eq!(range(&s), Some("A1:B7".to_string()));
}

#[test]
fn list_validation_without_formula1_is_an_error() {
    let mut s = Session::new();
    s.new_workbook();
    assert!(s.execute("data.validation", json!({"range": "A1:A3", "type": "list", "source": "\"a,b,c\""})).is_err());
    assert!(s.execute("data.validation", json!({"range": "A1:A3", "type": "list"})).is_err());
    assert!(s.doc().unwrap().wb.active().unwrap().validations.is_empty());
    s.execute("data.validation", json!({"range": "A1:A3", "type": "list", "formula1": "\"a,b,c\""})).unwrap();
    assert_eq!(s.execute("data.validate", json!({"cell": "A1", "input": "a"})).unwrap()["ok"], json!(true));
}

#[test]
fn incomplete_list_source_leaves_new_and_existing_rules_untouched() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A2", "values": [["Pine"], ["Birch"], ["Maple"]]})).unwrap();
    s.execute("formulas.defineName", json!({"name": "Trees", "refersTo": "=Sheet1!$A$2:$A$4"})).unwrap();
    s.execute("formulas.defineName", json!({"name": "LastTree", "refersTo": "=Sheet1!$A$4"})).unwrap();
    s.execute("home.insertSheet", json!({"name": "Target"})).unwrap();
    s.execute("sheet.activate", json!({"sheet": "Target"})).unwrap();
    s.execute("range.setValues", json!({"range": "A2", "values": [["Spruce"]]})).unwrap();
    s.execute("cell.set", json!({"cell": "D2", "input": "=SEQUENCE(2)"})).unwrap();
    let rule = |range: &str, source: &str| json!({"range": range, "type": "list", "formula1": source});
    let incomplete = "=Sheet1!$A$2:$A";
    for source in [incomplete, "Sheet1!$A$2:$A", "=$A:$A$2", "=$A$2:$4"] {
        let error = s.execute("data.validation", rule("F3", source)).unwrap_err();
        assert!(error.to_string().contains("complete cell reference"), "{source}: {error}");
    }
    assert!(s.doc().unwrap().wb.active().unwrap().validations.is_empty());

    s.execute("data.validation", rule("F4:F5", "=Sheet1!$A$2:$A$100")).unwrap();
    let before = s.doc().unwrap().wb.clone();
    assert!(s.execute("data.validation", rule("F4", incomplete)).is_err());
    assert_eq!(s.doc().unwrap().wb.active().unwrap().validations, before.active().unwrap().validations);

    let controls = [
        ("F6", "=$A$2:$A$100", "Spruce"),
        ("F7", "=Trees", "Birch"),
        ("F8", "=D2#", "2"),
        ("F9", r#""$A$2:$A,Pine""#, "$A$2:$A"),
        ("F10", "=OFFSET(Sheet1!$A$2,0,0,3,1)", "Pine"),
        ("F11", "=Sheet1!$A$2:LastTree", "Maple"),
    ];
    for (cell, source, _) in controls {
        s.execute("data.validation", rule(cell, source)).unwrap();
    }
    s.execute("data.validation", rule("F12", "=$A:$A")).unwrap();
    let verify = |s: &mut Session, expected_source: &str| {
        let sh = s.doc().unwrap().wb.active().unwrap();
        let kept = sh.validations.iter().find(|dv| dv.ranges == [RangeRef::parse("F4:F5").unwrap()]).unwrap();
        assert_eq!(kept.f1, expected_source);
        let validate = |s: &mut Session, cell: &str, input: &str| {
            s.execute("data.validate", json!({"cell": cell, "input": input})).unwrap()["ok"].as_bool().unwrap()
        };
        assert!(s.execute("data.validationList", json!({"cell": "F3"})).is_err());
        for (cell, item) in [("F4", "Pine"), ("F5", "Pine")].into_iter().chain(controls.map(|(cell, _, item)| (cell, item))) {
            assert!(validate(s, cell, item), "{cell} rejected {item}");
            assert!(!validate(s, cell, "Cedar"), "{cell} accepted Cedar");
        }
        assert_eq!(s.execute("data.validationList", json!({"cell": "F12"})).unwrap()["items"], json!(["Spruce"]));
    };
    verify(&mut s, "Sheet1!$A$2:$A$100");

    let saved = s.execute("file.saveBytes", json!({"format": "xlsx"})).unwrap();
    let mut reopened = Session::new();
    reopened.execute("file.open", json!({"name": "list-source.xlsx", "base64": saved["base64"]})).unwrap();
    reopened.execute("sheet.activate", json!({"sheet": "Target"})).unwrap();
    // The XLSX reader restores the leading '=' for a list formula.
    verify(&mut reopened, "=Sheet1!$A$2:$A$100");
}

#[test]
fn partial_validation_edits_keep_the_rest_of_the_old_rule() {
    let mut s = Session::new();
    s.new_workbook();
    let rule = |range: &str, lo: &str, hi: &str| json!({"range": range, "type": "whole", "operator": "between", "formula1": lo, "formula2": hi});
    let ok =
        |s: &mut Session, cell: &str, input: &str| s.execute("data.validate", json!({"cell": cell, "input": input})).unwrap()["ok"] == json!(true);
    s.execute("data.validation", rule("B1:B3", "1", "10")).unwrap();
    s.execute("data.validation", json!({"range": "B2", "clear": true})).unwrap();
    assert!(ok(&mut s, "B2", "999"));
    assert!(!ok(&mut s, "B1", "999"));
    assert!(!ok(&mut s, "B3", "999"));
    s.execute("data.validation", rule("B2:B4", "100", "200")).unwrap();
    for cell in ["B2", "B3", "B4"] {
        assert!(ok(&mut s, cell, "150"), "{cell}");
        assert!(!ok(&mut s, cell, "5"), "{cell}");
    }
    assert!(ok(&mut s, "B1", "5"));
    assert!(!ok(&mut s, "B1", "150"));
}

#[test]
fn showing_detail_gives_zero_width_columns_their_width_back() {
    // #1714: templates hide grouped columns as `width="0" hidden="1"`; + must show them.
    let mut s = Session::new();
    s.new_workbook();
    let hidden = LineInfo { size: Some(0.0), hidden: true, outline: 1, ..LineInfo::default() };
    let sh = Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap();
    for c in 2..=4 {
        sh.cols.insert(c, hidden);
    }
    sh.cols.insert(5, LineInfo { collapsed: true, ..LineInfo::default() });
    s.execute("data.showDetail", json!({"cols": "C:E", "level": 1})).unwrap();
    let sh = s.doc().unwrap().wb.active().unwrap();
    for c in 2..=4 {
        assert_eq!(sh.col_width(c), sh.default_col_width, "column {c}");
    }
    // Hiding again hides them; the level buttons show zero-width columns too.
    s.execute("data.hideDetail", json!({"cols": "C:E", "level": 1})).unwrap();
    assert_eq!(s.doc().unwrap().wb.active().unwrap().col_width(2), 0.0);
    Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap().cols.insert(3, hidden);
    s.execute("data.showLevels", json!({"cols": 2})).unwrap();
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert_eq!((sh.col_width(2), sh.col_width(3)), (sh.default_col_width, sh.default_col_width));
}

#[test]
fn removing_an_autofilter_keeps_manually_hidden_and_collapsed_rows() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["H"], ["a"], ["b"], ["c"]]})).unwrap();
    s.execute("range.setValues", json!({"range": "A10", "values": [["z"]]})).unwrap();
    s.execute("data.group", json!({"rows": "2:4"})).unwrap();
    s.execute("data.hideDetail", json!({"rows": "2:4"})).unwrap();
    s.execute("home.hideRows", json!({"rows": "10:10"})).unwrap();
    let hidden = |s: &Session| -> Vec<u32> {
        let sh = s.doc().unwrap().wb.active().unwrap();
        sh.rows.iter().filter(|(_, l)| l.hidden).map(|(r, _)| *r).collect()
    };
    let before = hidden(&s);
    assert_eq!(before, [1, 2, 3, 9]);
    s.execute("data.filter", json!({"range": "A1:A4"})).unwrap();
    s.execute("data.filter", json!({"range": "A1:A4"})).unwrap();
    assert!(s.doc().unwrap().wb.active().unwrap().autofilter.is_none());
    assert_eq!(hidden(&s), before);
    assert_eq!(row_state(&s, 4..=4), [(false, true)]);
}

#[test]
fn table_dropdown_setup_outside_the_table_keeps_manually_hidden_rows() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["H"], ["a"], ["b"], ["c"]]})).unwrap();
    s.execute("range.setValues", json!({"range": "A10", "values": [["z"]]})).unwrap();
    s.execute("insert.table", json!({"range": "A1:A4", "header": true})).unwrap();
    s.execute("home.hideRows", json!({"rows": "3:3"})).unwrap();
    s.execute("home.hideRows", json!({"rows": "10:10"})).unwrap();
    s.execute("selection.set", json!({"range": "E1"})).unwrap();
    // The table filter dropdown installs an AutoFilter on demand by toggling `data.filter` twice.
    s.execute("data.filter", json!({"range": "A1:A4"})).unwrap();
    s.execute("data.filter", json!({"range": "A1:A4"})).unwrap();
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert_eq!(sh.rows.iter().filter(|(_, l)| l.hidden).map(|(r, _)| *r).collect::<Vec<_>>(), [2, 9]);
}

/// Rows 5:8 grouped, with 6:7 grouped again inside (0-based 4..=7 and 5..=6).
fn nested_rows() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("data.group", json!({"rows": "5:8"})).unwrap();
    s.execute("data.group", json!({"rows": "6:7"})).unwrap();
    s
}

/// (hidden, collapsed) of 0-based rows.
fn row_state(s: &Session, rows: std::ops::RangeInclusive<u32>) -> Vec<(bool, bool)> {
    let sh = s.doc().unwrap().wb.active().unwrap();
    rows.map(|r| sh.rows.get(&r).map(|l| (l.hidden, l.collapsed)).unwrap_or_default()).collect()
}

#[test]
fn hide_detail_marks_the_summary_collapsed_and_show_detail_keeps_inner_groups_collapsed() {
    let mut s = nested_rows();
    s.execute("data.hideDetail", json!({"rows": "6:7", "level": 2})).unwrap();
    assert_eq!(row_state(&s, 4..=8), [(false, false), (true, false), (true, false), (false, true), (false, false)]);
    s.execute("data.hideDetail", json!({"rows": "5:8", "level": 1})).unwrap();
    assert_eq!(row_state(&s, 4..=8), [(true, false), (true, false), (true, false), (true, true), (false, true)]);
    s.execute("data.showDetail", json!({"rows": "5:8", "level": 1})).unwrap();
    assert_eq!(row_state(&s, 4..=8), [(false, false), (true, false), (true, false), (false, true), (false, false)]);
    s.execute("data.showDetail", json!({"rows": "6:7", "level": 2})).unwrap();
    assert_eq!(row_state(&s, 4..=8), [(false, false); 5]);
    // Each step is one undoable command.
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(row_state(&s, 5..=7), [(true, false), (true, false), (false, true)]);
}

#[test]
fn hide_detail_on_the_summary_row_collapses_the_group_above_it() {
    let mut s = nested_rows();
    s.execute("data.hideDetail", json!({"rows": "9:9"})).unwrap();
    assert_eq!(row_state(&s, 4..=8), [(true, false), (true, false), (true, false), (true, false), (false, true)]);
}

#[test]
fn show_levels_collapses_and_expands_to_a_level() {
    let mut s = nested_rows();
    s.execute("data.showLevels", json!({"rows": 1})).unwrap();
    assert_eq!(row_state(&s, 4..=8), [(true, false), (true, false), (true, false), (true, true), (false, true)]);
    s.execute("data.showLevels", json!({"rows": 2})).unwrap();
    assert_eq!(row_state(&s, 4..=8), [(false, false), (true, false), (true, false), (false, true), (false, false)]);
    s.execute("data.showLevels", json!({"rows": 3})).unwrap();
    assert_eq!(row_state(&s, 4..=8), [(false, false); 5]);
    // Columns are separate; no level at all is an error rather than a guess.
    s.execute("data.group", json!({"cols": "C:E"})).unwrap();
    s.execute("data.showLevels", json!({"cols": 1})).unwrap();
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert!((2..=4).all(|c| sh.cols.get(&c).is_some_and(|l| l.hidden)));
    assert!(sh.cols.get(&5).is_some_and(|l| l.collapsed));
    assert_eq!(row_state(&s, 4..=4), [(false, false)]);
    assert!(s.execute("data.showLevels", json!({})).is_err());
}

#[test]
fn group_by_columns_for_a_block_of_cells() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("selection.set", json!({"range": "B2:C5"})).unwrap();
    s.execute("data.group", json!({"by": "cols"})).unwrap();
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert!((1..=2).all(|c| sh.cols.get(&c).is_some_and(|l| l.outline == 1)));
    assert!(sh.rows.values().all(|l| l.outline == 0));
}

#[test]
fn group_shortcuts_are_the_windows_ones() {
    let sc = |id: &str| specs().into_iter().find(|c| c.id == id).and_then(|c| c.shortcut);
    assert_eq!(sc("data.group"), Some("Alt+Shift+Right"));
    assert_eq!(sc("data.ungroup"), Some("Alt+Shift+Left"));
}

#[test]
fn summary_rows_above_the_detail_take_the_collapsed_mark() {
    let mut s = nested_rows();
    let r = s.execute("data.outlineSettings", json!({"summaryBelow": false})).unwrap();
    assert_eq!(r, json!({"summaryBelow": false, "summaryRight": true}));
    // Row 4 (index 3) is the outer group's summary, row 5 the inner one's.
    s.execute("data.hideDetail", json!({"rows": "5:8", "level": 1})).unwrap();
    assert_eq!(row_state(&s, 3..=8), [(false, true), (true, false), (true, false), (true, false), (true, false), (false, false)]);
    s.execute("data.showDetail", json!({"rows": "5:8", "level": 1})).unwrap();
    assert_eq!(row_state(&s, 3..=8), [(false, false); 6]);
    // Hide Detail on the summary row collapses the group below it.
    s.execute("data.hideDetail", json!({"rows": "4:4"})).unwrap();
    assert_eq!(row_state(&s, 3..=4), [(false, true), (true, false)]);
    s.execute("data.showLevels", json!({"rows": 1})).unwrap();
    assert_eq!(row_state(&s, 3..=8), [(false, true), (true, true), (true, false), (true, false), (true, false), (false, false)]);
    // Ungrouping the outer group clears its mark on the row above.
    s.execute("data.showLevels", json!({"rows": 3})).unwrap();
    s.execute("data.hideDetail", json!({"rows": "5:8", "level": 1})).unwrap();
    s.execute("data.ungroup", json!({"rows": "5:8"})).unwrap();
    assert_eq!(row_state(&s, 3..=3), [(false, false)]);
}

#[test]
fn changing_the_summary_direction_moves_collapsed_marks() {
    let mut s = nested_rows();
    s.execute("data.group", json!({"cols": "C:E"})).unwrap();
    s.execute("data.hideDetail", json!({"rows": "5:8", "level": 1})).unwrap();
    s.execute("data.hideDetail", json!({"cols": "C:E"})).unwrap();
    s.execute("data.outlineSettings", json!({"summaryBelow": false, "summaryRight": false})).unwrap();
    let col_marked = |s: &Session, c: u32| s.doc().unwrap().wb.active().unwrap().cols.get(&c).is_some_and(|l| l.collapsed);
    assert_eq!(row_state(&s, 3..=8).iter().map(|r| r.1).collect::<Vec<_>>(), [true, false, false, false, false, false]);
    assert!(col_marked(&s, 1) && !col_marked(&s, 5));
    s.execute("data.outlineSettings", json!({"summaryBelow": true})).unwrap();
    assert_eq!(row_state(&s, 3..=8).iter().map(|r| r.1).collect::<Vec<_>>(), [false, false, false, false, false, true]);
    assert!(col_marked(&s, 1), "columns keep their direction");
    // One undo step per change; no params leaves the settings as they are.
    s.execute("edit.undo", json!({})).unwrap();
    assert!(row_state(&s, 3..=3)[0].1);
    assert_eq!(s.execute("data.outlineSettings", json!({})).unwrap(), json!({"summaryBelow": false, "summaryRight": false}));
    // Nested groups that end on one row share its mark: it moves to the outer group only.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("data.group", json!({"rows": "5:8"})).unwrap();
    s.execute("data.group", json!({"rows": "6:8"})).unwrap();
    s.execute("data.showLevels", json!({"rows": 1})).unwrap();
    s.execute("data.outlineSettings", json!({"summaryBelow": false})).unwrap();
    assert_eq!(row_state(&s, 3..=8).iter().map(|r| r.1).collect::<Vec<_>>(), [true, false, false, false, false, false]);
    s.execute("data.showDetail", json!({"rows": "4:4"})).unwrap();
    assert_eq!(row_state(&s, 3..=8), [(false, false); 6]);
    // With only the inner group collapsed, its mark goes to row 5, and the outer group's
    // Hide and Show Detail keep it collapsed.
    s.execute("data.outlineSettings", json!({"summaryBelow": true})).unwrap();
    s.execute("data.hideDetail", json!({"rows": "6:8", "level": 2})).unwrap();
    s.execute("data.outlineSettings", json!({"summaryBelow": false})).unwrap();
    assert_eq!(row_state(&s, 3..=8), [(false, false), (false, true), (true, false), (true, false), (true, false), (false, false)]);
    s.execute("data.hideDetail", json!({"rows": "5:8", "level": 1})).unwrap();
    s.execute("data.showDetail", json!({"rows": "5:8", "level": 1})).unwrap();
    assert_eq!(row_state(&s, 3..=8), [(false, false), (false, true), (true, false), (true, false), (true, false), (false, false)]);
    // A group on the first row has no row above it to mark.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("data.group", json!({"rows": "1:3"})).unwrap();
    s.execute("data.outlineSettings", json!({"summaryBelow": false})).unwrap();
    s.execute("data.hideDetail", json!({"rows": "1:3"})).unwrap();
    assert_eq!(row_state(&s, 0..=3), [(true, false), (true, false), (true, false), (false, false)]);
}

#[test]
fn column_sort_rejects_row_key_zero_without_panicking() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("cell.set", json!({"cell": "A1", "input": "2"})).unwrap();
    for row in [0u64, 1 << 32] {
        let params = json!({"range": "A1:B2", "header": false, "orientation": "columns", "keys": [{"row": row}]});
        let err = s.execute("data.sort", params).unwrap_err();
        assert!(matches!(err, EngineError::BadParams { .. }), "row {row}: {err:?}");
    }
}

#[test]
fn single_row_and_column_parameters() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [[1, 2], [3, 4]]})).unwrap();
    s.execute("home.insertRows", json!({"rows": "2"})).unwrap();
    s.execute("home.insertColumns", json!({"cols": "B"})).unwrap();
    let v = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap()["value"].clone();
    assert_eq!(v(&mut s, "C3"), json!(4.0));
    s.execute("home.hideRows", json!({"rows": "1"})).unwrap();
    s.execute("data.group", json!({"cols": "C"})).unwrap();
    assert!(s.execute("home.deleteRows", json!({"rows": "0"})).is_err());
    s.execute("home.deleteRows", json!({"rows": "2"})).unwrap();
    s.execute("home.deleteColumns", json!({"cols": "B"})).unwrap();
    assert_eq!(v(&mut s, "B2"), json!(4.0));
}

#[test]
fn t2c_fixed_widths_are_positions_in_any_order_without_duplicates() {
    let cases: [(Json, [&str; 4]); 5] = [
        (json!([6, 3]), ["abc", "def", "ghij", ""]),
        (json!([3, 3]), ["abc", "defghij", "", ""]),
        (json!([0]), ["abcdefghij", "", "", ""]),
        (json!([20]), ["abcdefghij", "", "", ""]),
        (json!([7, 0, 3, 7, 10]), ["abc", "defg", "hij", ""]),
    ];
    for (widths, want) in cases {
        let mut s = Session::new();
        s.new_workbook();
        s.execute("cell.set", json!({"cell": "A1", "input": "abcdefghij"})).unwrap();
        s.execute("data.textToColumns", json!({"range": "A1:A1", "fixedWidths": widths})).unwrap();
        let sh = s.doc().unwrap().wb.active().unwrap();
        let got: Vec<String> = (0..4).map(|c| sh.value(CellRef::new(0, c)).display()).collect();
        assert_eq!(got, want, "{widths}");
    }
}

#[test]
fn split() {
    assert_eq!(split_delimited("a,b,,c", &[','], false, '"'), ["a", "b", "", "c"]);
    assert_eq!(split_delimited("a,b,,c", &[','], true, '"'), ["a", "b", "c"]);
    assert_eq!(split_delimited("\"x,y\",z", &[','], false, '"'), ["x,y", "z"]);
}

#[test]
fn remove_duplicates_without_a_valid_column_is_refused() {
    // `columns: []` (or only unusable names) used to compare nothing and delete every row
    // but the first.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["a"], ["b"], ["c"]]})).unwrap();
    for columns in [json!([]), json!(["ZZZ"])] {
        let err = s.execute("data.removeDuplicates", json!({"range": "A1:A3", "columns": columns})).unwrap_err();
        assert!(err.to_string().contains("columns"), "{err}");
    }
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert_eq!(sh.value(CellRef::new(0, 0)), Value::text("a"));
    assert_eq!(sh.value(CellRef::new(2, 0)), Value::text("c"));
}

#[test]
fn a_list_typed_without_quotes_is_saved_as_a_quoted_list() {
    // In a file an inline list is a string literal (`"a,b"`); unquoted it reads as a formula.
    // References, names and formulas stay unquoted, and every rule survives a save and reopen.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "K1:K3", "values": [["Red"], ["Green"], ["Blue"]]})).unwrap();
    s.execute("formulas.defineName", json!({"name": "Colors", "refersTo": "=Sheet1!$K$1:$K$3"})).unwrap();
    let rules = [
        ("A1", "Open,In progress,Closed", r#""Open,In progress,Closed""#),
        ("B1", r#""Open,In progress,Closed""#, r#""Open,In progress,Closed""#),
        ("C1", " 1,2,3 ", r#""1,2,3""#),
        ("D1", r#"Say "hi",Bye"#, r#""Say ""hi"",Bye""#),
        ("E1", "=$K$1:$K$3", "$K$1:$K$3"),
        ("F1", "$K$1:$K$3", "$K$1:$K$3"),
        ("G1", "=Colors", "Colors"),
        ("H1", "Sheet1!$K$1:$K$3", "Sheet1!$K$1:$K$3"),
        ("I1", "=OFFSET($K$1,0,0,3,1)", "OFFSET($K$1,0,0,3,1)"),
    ];
    for (cell, source, _) in rules {
        s.execute("data.validation", json!({"range": cell, "type": "list", "formula1": source})).unwrap();
    }
    let accepted = [
        ("A1", "In progress"),
        ("B1", "Closed"),
        ("C1", "2"),
        ("D1", r#"Say "hi""#),
        ("E1", "Green"),
        ("F1", "Blue"),
        ("G1", "Red"),
        ("H1", "Green"),
        ("I1", "Blue"),
    ];
    let check = |wb: &Workbook| {
        for (cell, input) in accepted {
            let at = CellRef::parse(cell).unwrap();
            assert!(check_validation(wb, 0, at, input).is_none(), "{cell} refuses {input}");
            assert!(check_validation(wb, 0, at, "Pending").is_some(), "{cell} accepts Pending");
        }
    };
    let wb = s.doc().unwrap().wb.clone();
    check(&wb);

    let sheet_xml = |wb: &Workbook| {
        let bytes = gridcraft_xlsx::write_xlsx(wb).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("xl/worksheets/sheet1.xml").unwrap(), &mut xml).unwrap();
        xml
    };
    let xml = sheet_xml(&wb);
    for (cell, _, saved) in rules {
        assert!(xml.contains(&format!(r#"sqref="{cell}"><formula1>{saved}</formula1>"#)), "{cell}: {saved} missing from {xml}");
    }
    let (reopened, _) = gridcraft_xlsx::read_xlsx(&gridcraft_xlsx::write_xlsx(&wb).unwrap()).unwrap();
    check(&reopened);
    assert_eq!(sheet_xml(&reopened), xml, "a second save writes the same rules");
}

#[test]
fn a_list_that_depends_on_another_cell_gives_the_values_of_that_range() {
    // Excel's dependent drop-downs: the second list is the range or the name the first cell says.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "K1:L3", "values": [["Fruit", "Colour"], ["Apple", "Red"], ["Pear", "Blue"]]})).unwrap();
    s.execute("formulas.defineName", json!({"name": "Fruit", "refersTo": "=Sheet1!$K$2:$K$3"})).unwrap();
    s.execute("formulas.defineName", json!({"name": "Colour", "refersTo": "=Sheet1!$L$2:$L$3"})).unwrap();
    s.execute("data.validation", json!({"range": "B1:B2", "type": "list", "formula1": "=INDIRECT($A1)"})).unwrap();
    s.execute("data.validation", json!({"range": "C1:C2", "type": "list", "formula1": "=IF($A1=\"Fruit\",$K$2:$K$3,$L$2:$L$3)"})).unwrap();
    s.execute("range.setValues", json!({"range": "A1:A2", "values": [["Fruit"], ["Colour"]]})).unwrap();
    let wb = s.doc().unwrap().wb.clone();
    for (cell, items) in [("B1", ["Apple", "Pear"]), ("B2", ["Red", "Blue"]), ("C1", ["Apple", "Pear"]), ("C2", ["Red", "Blue"])] {
        let at = CellRef::parse(cell).unwrap();
        let rule = wb.active().unwrap().validations.iter().find(|v| v.ranges[0].contains(at)).unwrap().clone();
        assert_eq!(list_items(&wb, 0, at, &rule), items, "{cell}");
        assert_eq!(list_search_source(&wb, 0, at, &rule, LIST_SOURCE_BUDGET).items, items, "{cell}");
        assert!(check_validation(&wb, 0, at, items[1]).is_none() && check_validation(&wb, 0, at, "Pine").is_some(), "{cell}");
    }
}

#[test]
fn spill_validation_lists_update_and_survive_xlsx_reopen() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("cell.set", json!({"cell": "A1", "input": "3"})).unwrap();
    s.execute("cell.set", json!({"cell": "F6", "input": "=SEQUENCE(A1)"})).unwrap();
    s.execute("data.validation", json!({"range": "H6", "type": "list", "formula1": "=F6#"})).unwrap();
    let items = |s: &mut Session| s.execute("data.validationList", json!({"cell": "H6"})).unwrap()["items"].clone();
    assert_eq!(items(&mut s), json!(["1", "2", "3"]));
    s.execute("cell.set", json!({"cell": "A1", "input": "2"})).unwrap();
    assert_eq!(items(&mut s), json!(["1", "2"]));
    let at = CellRef::parse("H6").unwrap();
    assert!(check_validation(&s.doc().unwrap().wb, 0, at, "2").is_none());
    assert!(check_validation(&s.doc().unwrap().wb, 0, at, "3").is_some());

    let saved = s.execute("file.saveBytes", json!({"format": "xlsx"})).unwrap();
    let mut reopened = Session::new();
    reopened.execute("file.open", json!({"name": "spill-list.xlsx", "base64": saved["base64"]})).unwrap();
    assert_eq!(reopened.doc().unwrap().wb.active().unwrap().validations[0].f1, "=F6#");
    assert_eq!(items(&mut reopened), json!(["1", "2"]));
    reopened.execute("cell.set", json!({"cell": "A1", "input": "4"})).unwrap();
    assert_eq!(items(&mut reopened), json!(["1", "2", "3", "4"]));
}

#[test]
fn a_relative_list_source_is_read_from_the_cell_being_checked() {
    // As in Excel, `=$B1:$B2` on A3:A4,A1:A2 is written for A1 (the top-left cell of all the
    // areas) and lists B4:B5 at A4. It used to list B1:B2 in every cell.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "B1:B5", "values": [["a"], ["b"], ["c"], ["d"], ["e"]]})).unwrap();
    s.execute("data.validation", json!({"range": "A3:A4,A1:A2", "type": "list", "formula1": "=$B1:$B2"})).unwrap();
    let wb = s.doc().unwrap().wb.clone();
    let dv = wb.active().unwrap().validations[0].clone();
    for (cell, items) in [("A1", ["a", "b"]), ("A2", ["b", "c"]), ("A3", ["c", "d"]), ("A4", ["d", "e"])] {
        let at = CellRef::parse(cell).unwrap();
        assert_eq!(list_items(&wb, 0, at, &dv), items, "{cell}");
        for v in ["a", "b", "c", "d", "e"] {
            assert_eq!(check_validation(&wb, 0, at, v).is_none(), items.contains(&v), "{cell} with {v}");
        }
    }
}

#[test]
fn a_list_source_that_takes_in_the_cell_does_not_list_the_value_being_typed() {
    // `=$A1:$A2` on A2:A3 is A1:A2 at A2 and A2:A3 at A3. The list is the one before the entry, as
    // in Excel; a new value used to land in its own source and pass.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1:A2", "values": [["x"], ["y"]]})).unwrap();
    s.execute("data.validation", json!({"range": "A2:A3", "type": "list", "formula1": "=$A1:$A2"})).unwrap();
    let wb = &s.doc().unwrap().wb;
    for (cell, accepted, refused) in [("A2", &["x", "y"][..], &["new"][..]), ("A3", &["y"], &["x", "new"])] {
        let at = CellRef::parse(cell).unwrap();
        for v in accepted {
            assert!(check_validation(wb, 0, at, v).is_none(), "{cell} refuses {v}");
        }
        for v in refused {
            assert!(check_validation(wb, 0, at, v).is_some(), "{cell} accepts {v}");
        }
    }
}

#[test]
fn a_rule_with_an_unknown_type_operator_or_error_style_is_refused() {
    // A typo used to give a rule that validates nothing (`type="none"`) or the wrong check,
    // with no error.
    let mut s = Session::new();
    s.new_workbook();
    for params in [
        json!({"range": "A1", "type": "lst", "formula1": "\"a,b\""}),
        json!({"range": "A1", "type": "whole", "operator": "greaterthan", "formula1": "1"}),
        json!({"range": "A1", "type": "whole", "operator": ">", "formula1": "1"}),
        json!({"range": "A1", "type": "list", "formula1": "\"a,b\"", "errorStyle": "warn"}),
    ] {
        let e = s.execute("data.validation", params.clone()).unwrap_err().to_string();
        assert!(e.contains("unknown"), "{params}: {e}");
    }
    assert!(s.doc().unwrap().wb.active().unwrap().validations.is_empty());
    for params in [
        json!({"range": "A1", "type": "any"}),
        json!({"range": "A2", "type": "whole", "operator": "greaterThan", "formula1": "1"}),
        json!({"range": "A3", "type": "list", "formula1": "\"a,b\"", "errorStyle": "warning"}),
    ] {
        s.execute("data.validation", params).unwrap();
    }
    let sh = s.doc().unwrap().wb.active().unwrap().clone();
    assert_eq!(sh.validations.len(), 3);
    assert!(check_validation(&s.doc().unwrap().wb, 0, CellRef::parse("A2").unwrap(), "0").is_some());
}
/// Excel AutoFilter ignores surrounding spaces when matching text values.
#[test]
fn autofilter_value_lists_and_equality_ignore_surrounding_spaces() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute(
        "range.setValues",
        json!({
            "range": "A1",
            "parse": false,
            "values": [
                ["Name"],
                ["Card"],
                ["Card "],
                [" Card"],
                ["  Card  "],
                ["card"],
                ["CARD"],
                ["Cardx"],
                ["Ca rd"],
                [" "],
                [""]
            ]
        }),
    )
    .unwrap();
    s.execute("data.filter", json!({"range": "A1:A11"})).unwrap();

    let assert_rows = |session: &Session| {
        let sh = session.doc().unwrap().wb.active().unwrap();
        for row in 1..=6 {
            assert!(!sh.is_row_hidden(row), "row {row} should be visible");
        }
        for row in 7..=10 {
            assert!(sh.is_row_hidden(row), "row {row} should be hidden");
        }
    };

    for value in ["Card", " Card"] {
        let result = s.execute("data.filterBy", json!({"column": "A", "values": [value]})).unwrap();
        assert_eq!(result["hiddenRows"], json!(4), "{value:?}");
        assert_rows(&s);

        let choices = filter_values(&s.doc().unwrap().wb, 0, 0);
        let card_entries: Vec<_> = choices.iter().filter(|(text, _)| text.trim().eq_ignore_ascii_case("Card")).collect();
        assert_eq!(card_entries.len(), 1, "{choices:?}");
        assert!(card_entries[0].1, "{choices:?}");
        assert!(!choices.iter().any(|(text, _)| text.trim().is_empty()), "{choices:?}");
        assert_eq!(choices.iter().filter(|(text, _)| text == "(Blanks)").count(), 1, "{choices:?}");
        assert!(choices.iter().any(|(text, on)| text == "(Blanks)" && !on), "{choices:?}");
    }

    for value in ["Card", " Card"] {
        let result = s.execute("data.filterBy", json!({"column": "A", "custom": {"op": "=", "value": value}})).unwrap();
        assert_eq!(result["hiddenRows"], json!(4));
        assert_rows(&s);
    }
}

fn finds(item: &str, typed: &str) -> bool {
    search_matches(&search_fold(item), &search_term(typed))
}

#[test]
fn list_search_matches_from_a_word_start() {
    let la = "Los Angeles - United States of America";
    for ok in ["Los an", " Los an", "Ange", "United St", "united st", "of America", "- United", "", "L"] {
        assert!(finds(la, ok), "{ok:?} should match");
    }
    for bad in ["United Amer", "geles", "os", "States America", "Los Angeles  -"] {
        assert!(!finds(la, bad), "{bad:?} should not match");
    }
    // A word start can hide behind an earlier, overlapping occurrence.
    assert!(finds("xa-a-a", "a-a"));
    assert!(finds("(USA)", "usa"));
    assert!(finds("2024 report", "202"));
}

#[test]
fn list_search_ignores_case_and_accents() {
    assert!(finds("États-Unis", "etats"));
    assert!(finds("États-Unis", "UNIS"));
    assert!(finds("Etats-Unis", "États"));
    assert!(finds("Straße", "strasse"));
    assert!(finds("Œuvre", "oe"));
    assert!(finds("Łódź", "lodz"));
    // Decomposed accents (e + combining acute) fold the same and don't start a word.
    assert!(finds("Cafe\u{301} noir", "café n"));
    assert!(!finds("Cafe\u{301}s", "s"));
    assert!(finds("東京", "東"));
    // Vietnamese (Latin Extended Additional, with ơ/ư from Latin Extended-B), any case.
    assert!(finds("Hà Nội - Vietnam", "ha noi"));
    assert!(finds("Đà Nẵng", "da nang"));
    assert!(finds("Thừa Thiên Huế", "thua thien hue"));
    assert!(finds("HỒ CHÍ MINH", "ho chi"));
    assert!(finds("Hồ Chí Minh", "HỒ CHÍ"));
    assert!(finds("Phường Bến Nghé", "phuong ben"));
    // Pinyin tone marks, transliterations with dots below.
    assert!(finds("Běijīng", "beijing"));
    assert!(finds("Lǜ", "lu"));
    assert!(finds("Ḥaifa", "haifa"));
    assert_eq!(search_fold("ỆỢỰẠẞ"), "eouass");
}

#[test]
fn filter_list_items_keeps_order_and_cap() {
    let items: Vec<String> = ["Dubai - United Arab Emirates", "Paris - France", "London - United Kingdom", "Boston - United States"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(filter_list_items(&items, "United", 100), [0, 2, 3]);
    assert_eq!(filter_list_items(&items, "United St", 100), [3]);
    assert_eq!(filter_list_items(&items, "United", 2), [0, 2]);
    assert!(filter_list_items(&items, "zzz", 100).is_empty());
}

#[test]
fn validation_list_command_returns_filtered_items() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute(
        "range.setValues",
        json!({"range": "E1", "values": [["Paris - France"], ["Dubai - United Arab Emirates"], ["New York - United States"]]}),
    )
    .unwrap();
    s.execute("data.validation", json!({"range": "B2:B5", "type": "list", "formula1": "=$E$1:$E$3"})).unwrap();
    let all = s.execute("data.validationList", json!({"cell": "B3"})).unwrap();
    assert_eq!(all["items"].as_array().map(Vec::len), Some(3));
    assert_eq!(all["truncated"], json!(false));
    let some = s.execute("data.validationList", json!({"cell": "B3", "search": "united s"})).unwrap();
    assert_eq!(some["items"], json!(["New York - United States"]));
    assert!(s.execute("data.validationList", json!({"cell": "A1"})).is_err(), "no list validation on A1");
    s.execute("data.validation", json!({"range": "C1", "type": "list", "formula1": "\"Été,Hiver\""})).unwrap();
    let lit = s.execute("data.validationList", json!({"cell": "C1", "search": "ete"})).unwrap();
    assert_eq!(lit["items"], json!(["Été"]));
}

#[test]
fn validation_list_search_reads_a_huge_source_within_its_budget() {
    // A list from a whole column used far past the source budget: a search with no match must
    // stop at the budget (and say so) rather than read and fold every cell first.
    let mut s = Session::new();
    s.new_workbook();
    let rows = LIST_SOURCE_BUDGET + 5_000;
    {
        let sh = Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap();
        for r in 0..rows {
            sh.cells.set(CellRef::new(r as u32, 4), Cell::value(Value::Text(format!("Item {r}").into())));
        }
    }
    s.execute("data.validation", json!({"range": "B2", "type": "list", "formula1": "=$E:$E"})).unwrap();
    let none = s.execute("data.validationList", json!({"cell": "B2", "search": "zzz"})).unwrap();
    assert_eq!(none["items"], json!([]));
    assert_eq!(none["truncated"], json!(true), "the source was not read to its end");
    let first = s.execute("data.validationList", json!({"cell": "B2", "search": "item 1"})).unwrap();
    assert_eq!(first["items"][0], json!("Item 1"));

    let wb = s.doc().unwrap().wb.clone();
    let dv = wb.active().unwrap().validations[0].clone();
    let src = list_search_source(&wb, 0, CellRef::new(1, 1), &dv, LIST_SOURCE_BUDGET);
    assert!(src.truncated);
    assert_eq!(src.items.len(), LIST_SOURCE_BUDGET, "exactly the budget's worth of cells read");
    // The membership check still sees the whole column.
    let last = format!("Item {}", rows - 1);
    assert!(check_validation(&wb, 0, CellRef::new(1, 1), &last).is_none(), "{last} is in the list");
    // A computed source (a name for a formula) over the same column runs out of formula work instead.
    s.execute("formulas.defineName", json!({"name": "Sorted", "refersTo": "=SORT(Sheet1!$E:$E)"})).unwrap();
    s.execute("data.validation", json!({"range": "C2", "type": "list", "formula1": "=Sorted"})).unwrap();
    let sorted = s.execute("data.validationList", json!({"cell": "C2", "search": "zzz"})).unwrap();
    assert_eq!(sorted["truncated"], json!(true));
}

#[test]
fn list_search_source_matches_list_items_within_budget() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "B1:B5", "values": [["a"], [null], ["c"], ["d"], ["e"]]})).unwrap();
    s.execute("cell.set", json!({"cell": "D1", "input": "=SEQUENCE(4)"})).unwrap();
    s.execute("data.validation", json!({"range": "A1:A2", "type": "list", "formula1": "=$B1:$B4"})).unwrap();
    s.execute("data.validation", json!({"range": "C1", "type": "list", "formula1": "=$D$1:$D$9"})).unwrap();
    s.execute("data.validation", json!({"range": "F1", "type": "list", "formula1": "\"x,y,z\""})).unwrap();
    s.execute("formulas.defineName", json!({"name": "Upper", "refersTo": "=UPPER(Sheet1!$B$1:$B$5)"})).unwrap();
    s.execute("data.validation", json!({"range": "G1", "type": "list", "formula1": "=Upper"})).unwrap();
    let wb = s.doc().unwrap().wb.clone();
    let rules = wb.active().unwrap().validations.clone();
    for (dv, cell) in rules.iter().zip(["A2", "C1", "F1", "G1"]) {
        let at = CellRef::parse(cell).unwrap();
        let full = list_items(&wb, 0, at, dv);
        assert!(!full.is_empty(), "{cell}");
        let src = list_search_source(&wb, 0, at, dv, LIST_SOURCE_BUDGET);
        assert_eq!(src, ListSource { items: full.clone(), truncated: false }, "{cell}");
        // A tiny budget keeps the beginning and says the rest was not read.
        let cut = list_search_source(&wb, 0, at, dv, 1);
        assert!(cut.truncated, "{cell}: {cut:?}");
        assert!(full.starts_with(&cut.items), "{cell}: {cut:?}");
    }
    // The spilled SEQUENCE is read cell by cell like stored values.
    assert_eq!(list_search_source(&wb, 0, CellRef::new(0, 2), &rules[1], 100).items, ["1", "2", "3", "4"]);
}

/// Two tables on a sheet: the filter buttons of both work, though only one filter can be the sheet's AutoFilter.
fn two_tables() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Item", "Qty"], ["Pen", 1], ["Ink", 2], ["Pen", 3], ["", 4]]})).unwrap();
    s.execute("insert.table", json!({"range": "A1:B5", "name": "Left"})).unwrap();
    s.execute("range.setValues", json!({"range": "D11", "values": [["Who", "Age"], ["Ann", 30], ["Bob", 40], ["Cid", 50]]})).unwrap();
    s.execute("insert.table", json!({"range": "D11:E14", "name": "Right"})).unwrap();
    s
}

fn hidden_rows_of(s: &Session) -> Vec<u32> {
    let sh = s.doc().unwrap().wb.active().unwrap();
    sh.rows.iter().filter(|(_, r)| r.hidden).map(|(row, _)| row + 1).collect()
}

fn labels(choices: &[FilterChoice]) -> Vec<(&str, bool)> {
    choices.iter().map(|c| (c.label.as_str(), c.checked)).collect()
}

#[test]
fn each_table_is_filtered_by_its_own_button() {
    let mut s = two_tables();
    let head = |a: &str| CellRef::parse(a).unwrap();
    s.execute("data.filterBy", json!({"table": "Left", "column": "A", "values": ["Pen"]})).unwrap();
    assert_eq!(hidden_rows_of(&s), [3, 5], "the filter made for the first table");
    s.execute("data.filterBy", json!({"table": "right", "column": "E", "custom": {"op": ">=", "value": "40"}})).unwrap();
    assert_eq!(hidden_rows_of(&s), [3, 5, 12], "the second table filters by itself, and the first one's rows stay hidden");
    {
        let wb = &s.doc().unwrap().wb;
        let left = filter_at(wb.active(), head("B1")).unwrap();
        assert_eq!((left.table.as_deref(), left.range.a1().as_str()), (Some("Left"), "A1:B5"));
        assert!(left.criterion(0).is_some() && left.criterion(1).is_none());
        let right = filter_at(wb.active(), head("D11")).unwrap();
        assert_eq!((right.table.as_deref(), right.range.a1().as_str()), (Some("Right"), "D11:E14"));
        assert!(matches!(right.criterion(4), Some(FilterCriterion::Custom { .. })) && right.criterion(3).is_none());
        assert!(filter_at(wb.active(), head("D12")).is_none(), "only a heading cell has a button");
        assert!(filter_at(wb.active(), head("C1")).is_none());
        assert_eq!(labels(&filter_choices_at(wb, 0, head("A1"))), [("Ink", false), ("Pen", true), ("(Blanks)", false)]);
        assert_eq!(labels(&filter_choices_at(wb, 0, head("D11"))), [("Bob", true), ("Cid", true)], "the rows its other column leaves");
        let all = filter_choices_selection_at(wb, 0, head("D11"), &filter_choices_at(wb, 0, head("D11")));
        assert_eq!(all.len(), 3, "with the ones that are not shown");
    }
    s.execute("data.filterBy", json!({"table": "Right", "column": 0, "values": ["Bob"]})).unwrap();
    assert_eq!(hidden_rows_of(&s), [3, 5, 12, 14]);
    // Clearing acts where the active cell is, or on the table named.
    s.execute("selection.set", json!({"cell": "D13"})).unwrap();
    s.execute("data.clearFilter", json!({})).unwrap();
    assert_eq!(hidden_rows_of(&s), [3, 5], "the second table shows all its rows, the first stays filtered");
    s.execute("data.clearFilter", json!({"table": "Left"})).unwrap();
    assert_eq!(hidden_rows_of(&s), Vec::<u32>::new());
    for bad in
        [json!({"table": "None", "column": "A", "clear": true}), json!({"table": "Right", "column": "A", "clear": true}), json!({"table": "Right"})]
    {
        assert!(s.execute("data.filterBy", bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn a_tables_own_filter_is_reapplied_and_kept_in_the_file() {
    let mut s = two_tables();
    s.execute("data.filterBy", json!({"table": "Left", "column": "B", "custom": {"op": ">", "value": "2"}})).unwrap();
    s.execute("data.filterBy", json!({"table": "Right", "column": "E", "custom": {"op": ">", "value": "35"}})).unwrap();
    assert_eq!(hidden_rows_of(&s), [2, 3, 12]);
    s.execute("cell.set", json!({"cell": "E13", "input": "20"})).unwrap();
    assert_eq!(hidden_rows_of(&s), [2, 3, 12], "a new value waits for Reapply");
    s.execute("selection.set", json!({"cell": "E13"})).unwrap();
    s.execute("data.reapply", json!({})).unwrap();
    assert_eq!(hidden_rows_of(&s), [2, 3, 12, 13]);
    let bytes = crate::io::save_bytes(&s.doc().unwrap().wb, "x.xlsx").unwrap();
    let (back, _) = crate::io::open_bytes("x.xlsx", &bytes).unwrap();
    let right = filter_at(back.active(), CellRef::parse("E11").unwrap()).unwrap();
    assert!(right.criterion(4).is_some(), "the second table's filter is in the file");
}

// ---------------------------------------------------------------- AutoFilter by date, period and colour

use gridcraft_core::date::{DateSystem, serial_from_ymd, serial_in_system};
use gridcraft_model::DynamicKind;

fn serial_of(sys: DateSystem, y: i64, m: i64, d: i64) -> f64 {
    serial_from_ymd(sys, y, m, d).unwrap()
}

fn set_date_system(s: &mut Session, sys: DateSystem) {
    std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().wb).date_system = sys;
}

/// A filtered A1:B7: a header, three dates (in the `yyyy-mm-dd` format), a 2024-04-01 date, a number in the
/// General format and a blank in column A.
fn dated_session(sys: DateSystem) -> Session {
    let mut s = Session::new();
    s.new_workbook();
    set_date_system(&mut s, sys);
    let values = json!([
        ["When", "Qty"],
        [serial_of(sys, 2024, 3, 15), 1],
        [serial_of(sys, 2024, 3, 20), 2],
        [serial_of(sys, 2023, 6, 1), 3],
        [serial_of(sys, 2024, 4, 1), 4],
        [5, 5],
        [null, 6]
    ]);
    s.execute("range.setValues", json!({"range": "A1", "values": values})).unwrap();
    s.execute("home.numberFormat", json!({"range": "A2:A5", "code": "yyyy-mm-dd"})).unwrap();
    s.execute("data.filter", json!({"range": "A1:B7"})).unwrap();
    s
}

#[test]
fn a_date_list_checks_dates_of_either_date_system_and_passes_only_dates() {
    for sys in [DateSystem::D1900, DateSystem::D1904] {
        let mut s = dated_session(sys);
        // March 2024 holds rows 2 and 3; the number in General format and the blank are not dates.
        s.execute("data.filterBy", json!({"column": "A", "dates": ["2024-03"]})).unwrap();
        assert_eq!(hidden_rows_of(&s), [4, 5, 6, 7], "{sys:?}");
        // A year and a day beside each other.
        s.execute("data.filterBy", json!({"column": "A", "dates": ["2023", "2024-03-15"]})).unwrap();
        assert_eq!(hidden_rows_of(&s), [3, 5, 6, 7], "{sys:?}");
    }
}

#[test]
fn a_list_of_values_and_dates_passes_a_row_that_matches_either() {
    // Row 6 holds the number 5 (text "5" in General format); row 4 is the 2023 date.
    for sys in [DateSystem::D1900, DateSystem::D1904] {
        let mut s = dated_session(sys);
        s.execute("data.filterBy", json!({"column": "A", "values": ["5"], "dates": ["2023"]})).unwrap();
        assert_eq!(hidden_rows_of(&s), [2, 3, 5, 7], "{sys:?}");
    }
}

#[test]
fn a_day_item_takes_a_date_with_a_time_of_day() {
    let sys = DateSystem::D1900;
    let mut s = Session::new();
    s.new_workbook();
    let values = json!([["When"], [serial_of(sys, 2024, 3, 15) + 0.775], [serial_of(sys, 2024, 3, 16) + 0.1]]);
    s.execute("range.setValues", json!({"range": "A1", "values": values})).unwrap();
    s.execute("home.numberFormat", json!({"range": "A2:A3", "code": "yyyy-mm-dd hh:mm"})).unwrap();
    s.execute("data.filter", json!({"range": "A1:A3"})).unwrap();
    s.execute("data.filterBy", json!({"column": "A", "dates": ["2024-03-15"]})).unwrap();
    assert_eq!(hidden_rows_of(&s), [3]);
}

#[test]
fn a_dynamic_period_counts_from_todays_date_in_both_date_systems() {
    for sys in [DateSystem::D1900, DateSystem::D1904] {
        let today = serial_in_system(sys, gridcraft_calc::now_serial()).floor();
        let mut s = Session::new();
        s.new_workbook();
        set_date_system(&mut s, sys);
        let values = json!([["When"], [today - 1.0], [today], [today + 1.0]]);
        s.execute("range.setValues", json!({"range": "A1", "values": values})).unwrap();
        s.execute("home.numberFormat", json!({"range": "A2:A4", "code": "yyyy-mm-dd"})).unwrap();
        s.execute("data.filter", json!({"range": "A1:A4"})).unwrap();
        s.execute("data.filterBy", json!({"column": "A", "dynamic": "today"})).unwrap();
        assert_eq!(hidden_rows_of(&s), [2, 4], "{sys:?}");
        s.execute("data.filterBy", json!({"column": "A", "dynamic": "tomorrow"})).unwrap();
        assert_eq!(hidden_rows_of(&s), [2, 3], "{sys:?}");
        // The filter keeps the bounds of the period it was made in, as the file will.
        let wb = &s.doc().unwrap().wb;
        let crit = filter_at(wb.active(), CellRef::parse("A1").unwrap()).unwrap().criterion(0).cloned();
        assert_eq!(
            crit,
            Some(FilterCriterion::Dynamic {
                kind: DynamicKind::Tomorrow,
                val: Some(today + 1.0),
                max_val: Some(today + 1.0),
                val_iso: None,
                max_val_iso: None
            })
        );
    }
}

#[test]
fn a_saved_date_filter_reapplied_hides_the_rows_it_hides() {
    let mut s = dated_session(DateSystem::D1900);
    s.execute("data.filterBy", json!({"column": "A", "dates": ["2024-03"]})).unwrap();
    let bytes = gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap();
    let (wb, _) = gridcraft_xlsx::read_xlsx(&bytes).unwrap();
    let mut reopened = Session::new();
    reopened.add_document(crate::DocState::from_saved(wb, None, "saved".into(), crate::Trust::FromFile));
    reopened.execute("data.reapply", json!({})).unwrap();
    assert_eq!(hidden_rows_of(&reopened), [4, 5, 6, 7], "the filter the file kept, not a list that hides every row");
}

#[test]
fn a_saved_colour_filter_reapplied_hides_the_rows_it_hides() {
    // The fill is kept as a dxf in the file, so the colour has to come back as the same RGB.
    let mut s = coloured_session();
    s.execute("data.filterBy", json!({"column": "A", "color": {"fill": "#FF0000"}})).unwrap();
    let bytes = gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap();
    let (wb, _) = gridcraft_xlsx::read_xlsx(&bytes).unwrap();
    let mut reopened = Session::new();
    reopened.add_document(crate::DocState::from_saved(wb, None, "saved".into(), crate::Trust::FromFile));
    reopened.execute("data.reapply", json!({})).unwrap();
    assert_eq!(hidden_rows_of(&reopened), [3, 4, 5]);
}

#[test]
fn undo_takes_back_a_date_filter() {
    let mut s = dated_session(DateSystem::D1904);
    s.execute("data.filterBy", json!({"column": "A", "dates": ["2024-03"]})).unwrap();
    assert_eq!(hidden_rows_of(&s), [4, 5, 6, 7]);
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(hidden_rows_of(&s), Vec::<u32>::new());
}

#[test]
fn a_date_filter_with_a_bad_date_or_period_is_refused() {
    let mut s = dated_session(DateSystem::D1900);
    for p in [
        json!({"column": "A", "dates": ["2024-13"]}),
        json!({"column": "A", "dates": ["March"]}),
        json!({"column": "A", "dates": "2024"}),
        json!({"column": "A", "dynamic": "thisDecade"}),
        json!({"column": "A", "color": {"fill": "red"}}),
        json!({"column": "A", "color": {"border": "#FF0000"}}),
    ] {
        assert!(s.execute("data.filterBy", p.clone()).is_err(), "{p}");
    }
}

/// Cells A2:A6 hold 1, 2, 3, 7 and 4 (in that order) with fills red, blue, none, and a conditional format
/// that paints values over 5 light red (#FFC7CE). A3 has a green font, the others the automatic font.
fn coloured_cells() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Value"], [1], [2], [3], [7], [4]]})).unwrap();
    s.execute("home.fillColor", json!({"range": "A2", "color": "#FF0000"})).unwrap();
    s.execute("home.fillColor", json!({"range": "A6", "color": "#FF0000"})).unwrap();
    s.execute("home.fillColor", json!({"range": "A3", "color": "#0000FF"})).unwrap();
    s.execute("home.fontColor", json!({"range": "A3", "color": "#00FF00"})).unwrap();
    s.execute(
        "home.conditionalFormat",
        json!({"range": "A2:A6", "rule": {"type": "cellIs", "operator": "greater", "value": "5", "preset": "lightRedFill"}}),
    )
    .unwrap();
    s
}

fn coloured_session() -> Session {
    let mut s = coloured_cells();
    s.execute("data.filter", json!({"range": "A1:A6"})).unwrap();
    s
}

#[test]
fn a_colour_filter_compares_the_colour_a_cell_shows_including_conditional_ones() {
    let cases = [
        (json!({"fill": "#FF0000"}), vec![3, 4, 5]),
        (json!({"fill": "none"}), vec![2, 3, 5, 6]),
        (json!({"fill": "#FFC7CE"}), vec![2, 3, 4, 6]),
        (json!({"font": "#00FF00"}), vec![2, 4, 5, 6]),
        (json!({"font": "auto"}), vec![3]),
    ];
    for (color, hidden) in cases {
        let mut s = coloured_session();
        s.execute("data.filterBy", json!({"column": "A", "color": color})).unwrap();
        assert_eq!(hidden_rows_of(&s), hidden, "{color}");
    }
}

#[test]
fn a_theme_fill_matches_the_rgb_it_resolves_to() {
    let mut s = coloured_cells();
    s.execute("home.fillColor", json!({"range": "A4", "color": {"theme": 4, "tint": 0}})).unwrap();
    s.execute("data.filter", json!({"range": "A1:A6"})).unwrap();
    let wb = &s.doc().unwrap().wb;
    let hex = gridcraft_model::Color::Theme(4, 0).hex(&wb.theme).unwrap();
    s.execute("data.filterBy", json!({"column": "A", "color": {"fill": hex}})).unwrap();
    assert_eq!(hidden_rows_of(&s), [2, 3, 5, 6], "only the theme-filled row is left");
}

#[test]
fn the_colour_list_gives_each_colour_once_in_order_with_no_fill_and_the_automatic_font() {
    let s = coloured_session();
    let colours = filter_colors_at(&s.doc().unwrap().wb, 0, CellRef::parse("A1").unwrap());
    assert_eq!(colours.fills, vec![[0xFF, 0, 0], [0, 0, 0xFF], [0xFF, 0xC7, 0xCE]]);
    assert!(colours.no_fill);
    assert_eq!(colours.fonts, vec![[0, 0xFF, 0]]);
    assert!(colours.auto_font);
}

#[test]
fn the_colour_list_stops_at_64_colours_of_a_kind() {
    let mut s = Session::new();
    s.new_workbook();
    let mut rows = vec![json!(["Value"])];
    rows.extend((0..70).map(|_| json!([0])));
    s.execute("range.setValues", json!({"range": "A1", "values": rows})).unwrap();
    for i in 0..70 {
        s.execute("home.fillColor", json!({"range": format!("A{}", i + 2), "color": format!("#{:06X}", i + 1)})).unwrap();
    }
    s.execute("data.filter", json!({"range": "A1:A71"})).unwrap();
    let colours = filter_colors_at(&s.doc().unwrap().wb, 0, CellRef::parse("A1").unwrap());
    assert_eq!(colours.fills.len(), 64);
    assert_eq!(colours.fills[0], [0, 0, 1]);
    assert!(colours.more_colours, "70 colours, 64 shown");
}

#[test]
fn the_colour_list_keeps_the_most_frequent_colours_in_order_of_appearance() {
    // 66 colours used once each, then red used on four rows at the end: red is one of the
    // 64 most frequent, so the 63 earliest single colours are kept with it.
    let mut s = Session::new();
    s.new_workbook();
    let mut rows = vec![json!(["Value"])];
    rows.extend((0..70).map(|_| json!([0])));
    s.execute("range.setValues", json!({"range": "A1", "values": rows})).unwrap();
    for i in 0..66 {
        s.execute("home.fillColor", json!({"range": format!("A{}", i + 2), "color": format!("#{:06X}", i + 1)})).unwrap();
    }
    for row in 68..=71 {
        s.execute("home.fillColor", json!({"range": format!("A{row}"), "color": "#FF0000"})).unwrap();
    }
    s.execute("data.filter", json!({"range": "A1:A71"})).unwrap();
    let colours = filter_colors_at(&s.doc().unwrap().wb, 0, CellRef::parse("A1").unwrap());
    let mut expected: Vec<[u8; 3]> = (1..=63u8).map(|v| [0, 0, v]).collect();
    expected.push([0xFF, 0, 0]);
    assert_eq!(colours.fills, expected);
    assert!(colours.more_colours);
}

#[test]
fn the_date_tree_gives_years_months_and_days_with_what_the_filter_checks() {
    let mut s = dated_session(DateSystem::D1900);
    let head = CellRef::parse("A1").unwrap();
    let tree = filter_date_tree_at(&s.doc().unwrap().wb, 0, head);
    assert_eq!(tree.iter().map(|y| (y.year, y.checked, y.partly)).collect::<Vec<_>>(), vec![(2023, true, false), (2024, true, false)]);
    assert_eq!(tree[1].months.iter().map(|m| m.month).collect::<Vec<_>>(), [3, 4]);
    assert_eq!(tree[1].months[0].days.iter().map(|d| (d.day, d.checked)).collect::<Vec<_>>(), [(15, true), (20, true)]);

    s.execute("data.filterBy", json!({"column": "A", "dates": ["2024-03-15"]})).unwrap();
    let tree = filter_date_tree_at(&s.doc().unwrap().wb, 0, head);
    assert!(!tree[0].checked && !tree[0].partly, "2023 has no row that passes");
    let y2024 = &tree[1];
    assert!(!y2024.checked && y2024.partly, "2024 is partly checked");
    let march = &y2024.months[0];
    assert!(!march.checked && march.partly);
    assert_eq!(march.days.iter().map(|d| (d.day, d.checked)).collect::<Vec<_>>(), [(15, true), (20, false)]);
}

#[test]
fn the_date_tree_follows_the_other_columns_filters() {
    let mut s = dated_session(DateSystem::D1900);
    s.execute("data.filterBy", json!({"column": "B", "custom": {"op": ">=", "value": "3"}})).unwrap();
    let tree = filter_date_tree_at(&s.doc().unwrap().wb, 0, CellRef::parse("A1").unwrap());
    assert_eq!(tree.iter().map(|y| y.year).collect::<Vec<_>>(), [2023, 2024]);
    assert_eq!(tree[1].months.iter().map(|m| m.month).collect::<Vec<_>>(), [4], "March's rows have quantities 1 and 2");
}

#[test]
fn a_colour_sort_orders_by_the_colour_the_cell_shows() {
    let mut s = coloured_cells();
    s.execute("range.setValues", json!({"range": "B1", "values": [["Name"], ["p"], ["q"], ["r"], ["s"], ["t"]]})).unwrap();
    s.execute("data.sort", json!({"range": "A1:B6", "header": true, "keys": [{"column": "A", "by": "cellColor"}]})).unwrap();
    let names: Vec<serde_json::Value> = (2..=6).map(|r| s.execute("cell.get", json!({"cell": format!("B{r}")})).unwrap()["value"].clone()).collect();
    // Blue, then the two reds in their order, then the conditional light red, then no fill last.
    assert_eq!(names, [json!("q"), json!("p"), json!("t"), json!("s"), json!("r")]);
}

#[test]
fn a_colour_sort_brings_the_rows_of_one_colour_to_the_top_or_the_bottom() {
    let sorted = |key: serde_json::Value| {
        let mut s = coloured_cells();
        s.execute("range.setValues", json!({"range": "B1", "values": [["Name"], ["p"], ["q"], ["r"], ["s"], ["t"]]})).unwrap();
        s.execute("data.sort", json!({"range": "A1:B6", "header": true, "keys": [key]})).unwrap();
        (2..=6)
            .map(|r| s.execute("cell.get", json!({"cell": format!("B{r}")})).unwrap()["value"].as_str().unwrap_or_default().to_string())
            .collect::<String>()
    };
    let mut filtered = coloured_cells();
    filtered.execute("data.filter", json!({"range": "A1:A6"})).unwrap();
    let colors = filter_colors_at(&filtered.doc().unwrap().wb, 0, CellRef::parse("A1").unwrap());
    let red = format!("#{:02X}{:02X}{:02X}", colors.fills[0][0], colors.fills[0][1], colors.fills[0][2]);
    assert_eq!(sorted(json!({"column": "A", "by": "cellColor", "color": red})), "ptqrs", "the others keep their order");
    assert_eq!(sorted(json!({"column": "A", "by": "cellColor", "color": red, "order": "desc"})), "qrspt");
    assert_eq!(sorted(json!({"column": "A", "by": "cellColor", "color": "none"})), "rpqst");
    let mut s = coloured_cells();
    assert!(s.execute("data.sort", json!({"range": "A1:B6", "keys": [{"column": "A", "by": "cellColor", "color": "reddish"}]})).is_err());
}

#[test]
fn the_choices_of_a_filter_say_which_day_a_date_is() {
    let mut s = dated_session(DateSystem::D1900);
    s.execute("cell.set", json!({"cell": "A3", "input": "a text"})).unwrap();
    let wb = s.doc().unwrap().wb.clone();
    let head = CellRef::parse("A1").unwrap();
    let tree: Vec<(i32, u8, u8)> = filter_date_tree_at(&wb, 0, head)
        .iter()
        .flat_map(|y| y.months.iter().flat_map(|m| m.days.iter().map(|d| (y.year, m.month, d.day))))
        .collect();
    let mut days: Vec<(i32, u8, u8)> = filter_choices_at(&wb, 0, head).iter().filter_map(|c| c.day).collect();
    days.sort_unstable();
    days.dedup();
    assert!(tree.len() > 1);
    assert_eq!(days, tree);
    assert!(filter_choices_at(&wb, 0, head).iter().any(|c| c.label == "a text" && c.day.is_none()));
}

/// Where a filtered list's filter lives: the sheet's AutoFilter, or a table on the sheet.
#[derive(Clone, Copy, Debug)]
enum FilteredBy {
    Sheet,
    Table,
}

/// Puts the filter on the list A1:B7: a header and six rows.
fn list_filter(s: &mut Session, on: FilteredBy) {
    match on {
        FilteredBy::Sheet => {
            s.execute("data.filter", json!({"range": "A1:B7"})).unwrap();
        }
        FilteredBy::Table => {
            s.execute("insert.table", json!({"range": "A1:B7", "header": true, "name": "List"})).unwrap();
            s.execute("selection.set", json!({"range": "A1"})).unwrap();
        }
    }
}

/// Sorts the list A1:B7 ascending by one column, the whole row with it.
fn sort_list_by(s: &mut Session, column: &str) {
    s.execute("data.sort", json!({"range": "A1:B7", "header": true, "keys": [{"column": column, "order": "asc"}]})).unwrap();
}

/// Six named rows, each with a date in column B shown as yyyy-mm-dd, under a header.
fn dated_list() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    let d = |y: i64, m: i64, day: i64| serial_of(DateSystem::D1900, y, m, day);
    let rows = json!([
        ["Name", "When"],
        ["delta", d(2024, 3, 15)],
        ["alpha", d(2023, 3, 15)],
        ["echo", d(2024, 4, 1)],
        ["bravo", d(2024, 3, 2)],
        ["foxtrot", d(2024, 3, 30)],
        ["charlie", d(2023, 12, 31)]
    ]);
    s.execute("range.setValues", json!({"range": "A1", "values": rows})).unwrap();
    s.execute("home.numberFormat", json!({"range": "B2:B7", "code": "yyyy-mm-dd"})).unwrap();
    s
}

/// Six named rows with an amount in column B, which a conditional format shows light red above 5.
fn amount_list() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    let rows = json!([["Name", "Amount"], ["alpha", 1], ["bravo", 8], ["charlie", 3], ["delta", 9], ["echo", 2], ["foxtrot", 7]]);
    s.execute("range.setValues", json!({"range": "A1", "values": rows})).unwrap();
    s.execute(
        "home.conditionalFormat",
        json!({"range": "B2:B7", "rule": {"type": "cellIs", "operator": "greater", "value": "5", "preset": "lightRedFill"}}),
    )
    .unwrap();
    s
}

#[test]
fn sorting_a_filtered_list_reapplies_a_date_group_filter() {
    for on in [FilteredBy::Sheet, FilteredBy::Table] {
        let mut s = dated_list();
        list_filter(&mut s, on);
        s.execute("data.filterBy", json!({"column": "B", "dates": ["2024-03"]})).unwrap();
        assert_eq!(hidden_rows_of(&s), [3, 4, 7], "{on:?}: alpha, echo and charlie are outside March 2024");
        sort_list_by(&mut s, "A");
        // By name the rows are alpha, bravo, charlie, delta, echo, foxtrot: March 2024 is bravo, delta and foxtrot.
        assert_eq!(hidden_rows_of(&s), [2, 4, 6], "{on:?}: after the sort the hidden rows follow the dates");
    }
}

#[test]
fn sorting_a_filtered_list_reapplies_a_dynamic_period() {
    for on in [FilteredBy::Sheet, FilteredBy::Table] {
        let mut s = dated_list();
        list_filter(&mut s, on);
        // M3 is March of any year, so the test does not depend on the day it runs.
        s.execute("data.filterBy", json!({"column": "B", "dynamic": "M3"})).unwrap();
        assert_eq!(hidden_rows_of(&s), [4, 7], "{on:?}: echo (April) and charlie (December) are out");
        sort_list_by(&mut s, "A");
        assert_eq!(hidden_rows_of(&s), [4, 6], "{on:?}: after the sort the hidden rows follow the dates");
    }
}

#[test]
fn sorting_a_filtered_list_reapplies_a_colour_from_a_conditional_format() {
    for on in [FilteredBy::Sheet, FilteredBy::Table] {
        let mut s = amount_list();
        list_filter(&mut s, on);
        s.execute("data.filterBy", json!({"column": "B", "color": {"fill": "#FFC7CE"}})).unwrap();
        assert_eq!(hidden_rows_of(&s), [2, 4, 6], "{on:?}: alpha, charlie and echo are not above 5");
        sort_list_by(&mut s, "B");
        // Sorted by amount the values read 1, 2, 3, 7, 8, 9. The format stays on the cells, so the
        // rows that now hold 7, 8 and 9 are light red and the other three are hidden.
        assert_eq!(hidden_rows_of(&s), [2, 3, 4], "{on:?}: the conditional colour follows the values now there");
    }
}

/// The text in column B of rows `rows`, as the sheet shows it.
fn column_b_values(s: &mut Session, rows: std::ops::RangeInclusive<u32>) -> Vec<serde_json::Value> {
    rows.map(|r| s.execute("cell.get", json!({"cell": format!("B{r}")})).unwrap()["value"].clone()).collect()
}

#[test]
fn sorting_by_colour_orders_own_pattern_and_conditional_fills_as_they_show() {
    // The shown colours: blue (an own fill), red on white in a pattern that covers a quarter (#FFBFBF, the
    // blend the sort compares), light red from a conditional format (#FFC7CE), and no fill.
    let build = || {
        let mut s = Session::new();
        s.new_workbook();
        let rows = json!([["Value", "Name"], [1, "blue"], [2, "pattern"], [7, "conditional"], [3, "none"]]);
        s.execute("range.setValues", json!({"range": "A1", "values": rows})).unwrap();
        s.execute("home.fillColor", json!({"range": "A2", "color": "#0000FF"})).unwrap();
        s.execute(
            "home.formatCells",
            json!({"range": "A3", "style": {"fill": {"pattern": "LightGrid", "fg": {"Rgb": 0xFF0000}, "bg": {"Rgb": 0xFFFFFF}}}}),
        )
        .unwrap();
        s.execute(
            "home.conditionalFormat",
            json!({"range": "A2:A5", "rule": {"type": "cellIs", "operator": "greater", "value": "5", "preset": "lightRedFill"}}),
        )
        .unwrap();
        s
    };
    let mut s = build();
    s.execute("data.sort", json!({"range": "A1:B5", "header": true, "keys": [{"column": "A", "by": "cellColor"}]})).unwrap();
    assert_eq!(column_b_values(&mut s, 2..=5), [json!("blue"), json!("pattern"), json!("conditional"), json!("none")]);
    let mut s = build();
    s.execute("data.sort", json!({"range": "A1:B5", "header": true, "keys": [{"column": "A", "by": "cellColor", "order": "desc"}]})).unwrap();
    assert_eq!(column_b_values(&mut s, 2..=5), [json!("none"), json!("conditional"), json!("pattern"), json!("blue")]);
}

#[test]
fn a_row_two_filters_have_is_shown_when_neither_leaves_it_out() {
    // A table's filter and the sheet's own over rows they share.
    let mut s = two_tables();
    s.execute("range.setValues", json!({"range": "G1", "values": [["No"], [1], [2], [3], [4]]})).unwrap();
    s.execute("selection.set", json!({"range": "G1"})).unwrap();
    s.execute("data.filter", json!({"range": "G1:G5"})).unwrap();
    s.execute("data.filterBy", json!({"table": "Left", "column": "A", "values": ["Pen"]})).unwrap();
    assert_eq!(hidden_rows_of(&s), [3, 5]);
    s.execute("data.filterBy", json!({"column": "G", "values": ["2", "4"]})).unwrap();
    assert_eq!(hidden_rows_of(&s), [2, 3, 4, 5]);
    // Taken off, each shows only what the other lets through.
    s.execute("data.filterBy", json!({"column": "G", "clear": true})).unwrap();
    assert_eq!(hidden_rows_of(&s), [3, 5]);
    s.execute("data.filterBy", json!({"column": "G", "values": ["2", "4"]})).unwrap();
    s.execute("data.filterBy", json!({"table": "Left", "column": "A", "clear": true})).unwrap();
    assert_eq!(hidden_rows_of(&s), [2, 4]);
}
