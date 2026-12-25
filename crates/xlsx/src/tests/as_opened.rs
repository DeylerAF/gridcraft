//! What a workbook of Excel says that is easy to lose without anybody noticing here: a save has to say it again, because
//! Excel and LibreOffice show it.

use gridcraft_core::{CellRef, MAX_ROWS, RangeRef};
use gridcraft_model::{AnchorMode, CfRule, Color, ErrorCheck, IgnoredErrors, LineIndex, NoButton, Sheet, Workbook, XlsxDefaultRow};

use super::minimal;
use crate::{read_xlsx, write_xlsx};

fn at(a: &str) -> CellRef {
    CellRef::parse(a).unwrap()
}

/// The part `name` of the workbook as a save writes it.
fn saved_part(wb: &Workbook, name: &str) -> String {
    let saved = write_xlsx(wb).unwrap();
    let mut package = crate::package::Package::open(&saved).unwrap();
    String::from_utf8(package.read(name).unwrap().unwrap()).unwrap()
}

fn saved_sheet(wb: &Workbook) -> String {
    saved_part(wb, "xl/worksheets/sheet1.xml")
}

fn open(body: &str) -> Workbook {
    read_xlsx(&minimal(body, &[], "", "")).unwrap().0
}

fn sheet_mut(wb: &mut Workbook) -> &mut Sheet {
    wb.sheet_mut(0).unwrap()
}

/// The text of the first tag `name` in `xml`, with its attributes.
fn tag<'a>(xml: &'a str, name: &str) -> &'a str {
    let start = xml.find(&format!("<{name} ")).unwrap_or_else(|| panic!("no {name} in {xml}"));
    xml[start..].split_inclusive('>').next().unwrap()
}

#[test]
fn the_default_row_height_is_written_as_it_was_read() {
    let format = |xml: &str| tag(xml, "sheetFormatPr").to_string();
    // Excel gives rows of 15.75 points to some fonts, and does not say that anybody chose them.
    let mut wb = open(r#"<sheetFormatPr defaultRowHeight="15.75"/><sheetData/>"#);
    assert_eq!(wb.sheets[0].xlsx_default_row, Some(XlsxDefaultRow { points: 15.75, custom: false }));
    let written = format(&saved_sheet(&wb));
    assert!(written.contains(r#"defaultRowHeight="15.75""#) && !written.contains("customHeight"), "{written}");
    // Another height is somebody's.
    sheet_mut(&mut wb).default_row_height = 40.0;
    let written = format(&saved_sheet(&wb));
    assert!(written.contains(r#"defaultRowHeight="30""#) && written.contains(r#"customHeight="1""#), "{written}");

    let wb = open(r#"<sheetFormatPr defaultRowHeight="15" customHeight="1"/><sheetData/>"#);
    let written = format(&saved_sheet(&wb));
    assert!(written.contains(r#"defaultRowHeight="15""#) && written.contains(r#"customHeight="1""#), "{written}");
}

#[test]
fn only_the_rows_nobody_measured_are_reported_as_such() {
    let body = r#"<sheetFormatPr defaultRowHeight="15"/><sheetData>
        <row r="1" xmlns:x14ac="http://schemas.microsoft.com/office/spreadsheetml/2009/9/ac" x14ac:dyDescent="0.25"><c r="A1"><v>1</v></c></row>
        <row r="2"><c r="A2"><v>1</v></c></row>
        <row r="3"><c r="A3"><v>1</v></c></row>
        <row r="4"/>
        <row r="5" ht="12"><c r="A5"><v>1</v></c></row>
        <row r="6"><c r="A6"><v>1</v></c></row>
    </sheetData>"#;
    let (wb, report) = read_xlsx(&minimal(body, &[], "", "")).unwrap();
    assert_eq!(report.unmeasured_rows, [(0, 1, 2), (0, 5, 5)]);
    assert_eq!(wb.sheets[0].rows.get(&4).and_then(|row| row.size), Some(16.0), "a height below the default one counts too");
    assert_eq!(wb.sheets[0].rows.get(&0).and_then(|row| row.size), None);
}

#[test]
fn a_column_of_a_filter_keeps_its_button_hidden() {
    let filter = concat!(
        r#"<autoFilter ref="B2:E9"><filterColumn colId="0" hiddenButton="1"><filters><filter val="x"/></filters></filterColumn>"#,
        r#"<filterColumn colId="2" showButton="0"/><filterColumn colId="7" hiddenButton="1"/></autoFilter>"#
    );
    let mut wb = open(&format!("<sheetData/>{filter}"));
    let sheet = &wb.sheets[0];
    let af = sheet.autofilter.as_ref().unwrap();
    assert_eq!(af.no_button, [(0, NoButton::Hidden), (2, NoButton::NotShown)], "a column past the filter is none of its columns");
    assert_eq!(af.criteria.len(), 1, "a hidden button hides no criterion");
    let shown: Vec<bool> = ["A2", "B2", "C2", "D2", "E2", "F2", "C3"].iter().map(|c| sheet.has_filter_button(at(c))).collect();
    assert_eq!(shown, [false, false, true, false, true, false, false]);
    assert_eq!(sheet.filter_button_space(at("B2")), 0.0, "there is no button to leave room for");
    let written = saved_sheet(&wb);
    for column in [r#"<filterColumn colId="0" hiddenButton="1"><filters>"#, r#"<filterColumn colId="2" showButton="0"/>"#] {
        assert!(written.contains(column), "{written}");
    }
    assert_eq!(written.matches("<filterColumn ").count(), 2, "{written}");
    sheet_mut(&mut wb).autofilter.as_mut().unwrap().no_button.clear();
    assert!(!saved_sheet(&wb).contains("Button"));
}

/// The ready-made workbooks of Excel hide the buttons of their tables this way.
#[test]
fn a_column_of_a_table_keeps_its_button_hidden() {
    let table = concat!(
        r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="T" displayName="T" ref="A1:C3" totalsRowShown="0">"#,
        r#"<autoFilter ref="A1:C3"><filterColumn colId="0" hiddenButton="1"/><filterColumn colId="2" hiddenButton="1"/></autoFilter>"#,
        r#"<tableColumns count="3"><tableColumn id="1" name="a"/><tableColumn id="2" name="b"/><tableColumn id="3" name="c"/></tableColumns></table>"#
    );
    let body = r#"<sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>a</t></is></c><c r="B1" t="inlineStr"><is><t>b</t></is></c><c r="C1" t="inlineStr"><is><t>c</t></is></c></row></sheetData><tableParts count="1"><tablePart r:id="rId1"/></tableParts>"#;
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/></Relationships>"#;
    let (wb, _) = read_xlsx(&minimal(body, &[("xl/tables/table1.xml", table), ("xl/worksheets/_rels/sheet1.xml.rels", rels)], "", "")).unwrap();
    let sheet = &wb.sheets[0];
    let shown: Vec<bool> = ["A1", "B1", "C1", "D1"].iter().map(|c| sheet.has_filter_button(at(c))).collect();
    assert_eq!(shown, [false, true, false, false]);
    let written = saved_part(&wb, "xl/tables/table1.xml");
    assert!(written.contains(r#"<filterColumn colId="0" hiddenButton="1"/><filterColumn colId="2" hiddenButton="1"/></autoFilter>"#), "{written}");
    assert_eq!(sheet.tables[0].range, RangeRef::parse("A1:C3").unwrap());
}

/// Excel writes the whole column H as `H1:H1048576` outside formulas, and LibreOffice reads no other form there.
#[test]
fn whole_columns_are_written_by_their_corners() {
    let body = concat!(
        r#"<sheetProtection sheet="1"/><protectedRanges><protectedRange sqref="A1:A1048576" name="names"/></protectedRanges>"#,
        r#"<autoFilter ref="A1:C1048576"/>"#,
        r#"<conditionalFormatting sqref="B1:B1048576 D2:D9 A3:XFD4"><cfRule type="duplicateValues" priority="1"/></conditionalFormatting>"#,
        r#"<dataValidations count="1"><dataValidation type="whole" sqref="C1:C1048576"><formula1>1</formula1><formula2>9</formula2></dataValidation></dataValidations>"#,
    );
    let wb = open(&format!("<sheetData/>{body}"));
    assert_eq!(wb.sheets[0].cond_formats[0].ranges[0].a1(), "B:B");
    let written = saved_sheet(&wb);
    for part in [
        r#"<protectedRange name="names" sqref="A1:A1048576"/>"#,
        r#"<autoFilter ref="A1:C1048576"/>"#,
        r#"<conditionalFormatting sqref="B1:B1048576 D2:D9 A3:XFD4">"#,
        r#"sqref="C1:C1048576""#,
    ] {
        assert!(written.contains(part), "{part} in {written}");
    }
}

#[test]
fn the_cells_of_a_filter_have_the_name_excel_gives_them() {
    let names = |wb: &Workbook| {
        let xml = saved_part(wb, "xl/workbook.xml");
        xml.split("<definedName ").skip(1).map(|name| name.split("</definedName>").next().unwrap().to_string()).collect::<Vec<_>>()
    };
    let mut wb = open(r#"<sheetData/><autoFilter ref="B2:E9"/>"#);
    wb.sheets.push(std::sync::Arc::new(Sheet::new("The rest")));
    wb.sheet_mut(1).unwrap().autofilter =
        Some(gridcraft_model::AutoFilter { range: RangeRef::parse("A:C").unwrap(), criteria: vec![], no_button: vec![] });
    let expected = [
        r#"name="_xlnm._FilterDatabase" localSheetId="0" hidden="1">Data!$B$2:$E$9"#,
        r#"name="_xlnm._FilterDatabase" localSheetId="1" hidden="1">'The rest'!$A:$C"#,
    ];
    assert_eq!(names(&wb), expected);
    let (back, _) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    assert!(back.names.is_empty(), "it is none of the names somebody gave");
    assert_eq!(names(&back), expected);
}

/// LibreOffice shows a text without a colour light on a dark fill, and one in the text colour of the theme as it is.
#[test]
fn a_font_without_a_colour_is_saved_without_one() {
    let styles = concat!(
        r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="3"><font><sz val="10"/><name val="Arial"/></font>"#,
        r#"<font><sz val="10"/><color theme="1"/><name val="Arial"/></font><font><sz val="10"/><color auto="1"/><name val="Verdana"/></font></fonts>"#,
        r#"<fills count="1"><fill/></fills><borders count="1"><border/></borders>"#,
        r#"<cellXfs count="3"><xf fontId="0"/><xf fontId="1" applyFont="1"/><xf fontId="2" applyFont="1"/></cellXfs></styleSheet>"#
    );
    let rel = r#"<Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#;
    let body = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1" s="1"><v>1</v></c><c r="C1" s="2"><v>1</v></c></row></sheetData>"#;
    let (mut wb, _) = read_xlsx(&minimal(body, &[("xl/styles.xml", styles)], rel, "")).unwrap();
    let font = |wb: &Workbook, cell: &str| wb.styles.get(wb.sheets[0].cell(at(cell)).unwrap().style).font.clone();
    let said: Vec<_> = ["A1", "B1", "C1"].iter().map(|cell| (font(&wb, cell).color, font(&wb, cell).auto_color)).collect();
    assert_eq!(said, [(Color::Auto, true), (Color::Auto, false), (Color::Auto, true)]);
    let fonts = |wb: &Workbook| {
        let xml = saved_part(wb, "xl/styles.xml");
        xml.split("<fonts ").nth(1).unwrap().split("</fonts>").next().unwrap().split("<font>").skip(1).map(str::to_string).collect::<Vec<_>>()
    };
    let written = fonts(&wb);
    assert_eq!(written.iter().map(|font| font.contains("<color")).collect::<Vec<_>>(), [false, true, false], "{written:?}");
    // A colour somebody gives it is written, and the automatic one again after it is not.
    let id = wb.sheets[0].cell(at("A1")).unwrap().style;
    let red = wb.styles.derive(id, |style| style.font.color = Color::Rgb(0xff0000));
    assert!(fonts(&wb).iter().any(|font| font.contains(r#"<color rgb="FFFF0000"/>"#)));
    assert_eq!(wb.styles.derive(red, |style| style.font.color = Color::Auto), id);
}

/// Excel writes `oneCellAnchor` for a box as large as its text: the size is the box's own, in a program whose columns are a
/// little wider too.
#[test]
fn an_object_with_a_size_of_its_own_keeps_it() {
    let shape = |id: u32| {
        format!(
            r#"<xdr:sp><xdr:nvSpPr><xdr:cNvPr id="{id}" name="S{id}"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:sp><xdr:clientData/>"#
        )
    };
    let from = "<xdr:from><xdr:col>1</xdr:col><xdr:colOff>9525</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>19050</xdr:rowOff></xdr:from>";
    let to = "<xdr:to><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>7</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>";
    let drawing = format!(
        r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><xdr:oneCellAnchor>{from}<xdr:ext cx="1905123" cy="952500"/>{}</xdr:oneCellAnchor><xdr:twoCellAnchor editAs="oneCell">{from}{to}{}</xdr:twoCellAnchor></xdr:wsDr>"#,
        shape(2),
        shape(3)
    );
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#;
    let parts = [("xl/worksheets/_rels/sheet1.xml.rels", rels), ("xl/drawings/drawing1.xml", drawing.as_str())];
    let (mut wb, _) = read_xlsx(&minimal(r#"<sheetData/><drawing r:id="rId1"/>"#, &parts, "", "")).unwrap();
    let anchors = |wb: &Workbook| {
        let xml = saved_part(wb, "xl/drawings/drawing1.xml");
        ["<xdr:oneCellAnchor>", r#"<xdr:ext cx="1905123" cy="952500"/>"#, r#"<xdr:twoCellAnchor editAs="oneCell">"#].map(|part| xml.contains(part))
    };
    assert_eq!(anchors(&wb), [true; 3]);
    // In wider columns it is as wide as before.
    let sheet = sheet_mut(&mut wb);
    assert_eq!((sheet.shapes[0].anchor.mode, sheet.shapes[1].anchor.mode), (AnchorMode::OneCell, AnchorMode::MoveOnly));
    sheet.cols.entry(1).or_default().size = Some(300.0);
    assert_eq!(anchors(&wb), [true; 3]);
}

/// The macros of a workbook are kept as they are, and what they do on an event of a sheet is found by this name.
#[test]
fn the_names_the_macros_use_are_kept() {
    let body = r#"<sheetPr codeName="Sheet7"/><sheetData/>"#;
    let wb = read_xlsx(&minimal(body, &[], "", r#"<workbookPr codeName="Book &amp; more" defaultThemeVersion="124226"/>"#)).unwrap().0;
    assert_eq!((wb.code_name.as_deref(), wb.sheets[0].code_name.as_deref()), (Some("Book & more"), Some("Sheet7")));
    assert!(tag(&saved_part(&wb, "xl/workbook.xml"), "workbookPr").contains(r#"codeName="Book &amp; more""#));
    assert!(tag(&saved_sheet(&wb), "sheetPr").contains(r#"codeName="Sheet7""#));
    assert!(!saved_sheet(&open("<sheetData/>")).contains("sheetPr"));
}

#[test]
fn what_is_scrolled_beside_frozen_rows_or_columns_stays_so() {
    let view = |frozen: &str| format!(r#"<sheetViews><sheetView workbookViewId="0"{frozen} state="frozen"/></sheetView></sheetViews><sheetData/>"#);
    for (frozen, first, whole, pane) in [
        // The rows beside frozen columns are scrolled for the whole sheet.
        (r#" topLeftCell="A95"><pane xSplit="2" topLeftCell="D1" activePane="topRight""#, "D95", Some("A95"), "D1"),
        (r#" topLeftCell="F1"><pane ySplit="3" topLeftCell="A40" activePane="bottomLeft""#, "F40", Some("F1"), "A40"),
        (r#"><pane xSplit="2" ySplit="3" topLeftCell="F40" activePane="bottomRight""#, "F40", None, "F40"),
        // What other programs say of both in the pane is understood too.
        (r#"><pane xSplit="2" topLeftCell="D95" activePane="topRight""#, "D95", Some("A95"), "D1"),
    ] {
        let wb = open(&view(frozen));
        assert_eq!(wb.sheets[0].view_top_left, at(first), "{frozen}");
        let saved = saved_sheet(&wb);
        let said = |name: &str| tag(&saved, name).split(r#"topLeftCell=""#).nth(1).and_then(|rest| rest.split('"').next().map(str::to_string));
        assert_eq!((said("sheetView").as_deref(), said("pane").as_deref()), (whole, Some(pane)), "{frozen}");
        assert_eq!(open(&view(frozen)).sheets[0].view_top_left, read_xlsx(&write_xlsx(&wb).unwrap()).unwrap().0.sheets[0].view_top_left);
    }
}

/// Excel leaves the number out when it is the first one there can be.
#[test]
fn pages_somebody_numbered_from_one_stay_so() {
    let number = |setup: &str| open(&format!("<sheetData/><pageSetup {setup}/>")).sheets[0].print.first_page_number;
    assert_eq!(number(r#"useFirstPageNumber="1""#), Some(1));
    assert_eq!(number(r#"firstPageNumber="4" useFirstPageNumber="1""#), Some(4));
    assert_eq!(number(r#"firstPageNumber="4""#), None);
}

#[test]
fn the_errors_somebody_ignored_stay_ignored() {
    let ignored = concat!(
        r#"<ignoredErrors><ignoredError sqref="A1:B2 D4" formula="0" numberStoredAsText="1"/>"#,
        r#"<ignoredError sqref="C1" evalError="1" emptyCellReference="1"/><ignoredError sqref="E1"/></ignoredErrors>"#
    );
    let wb = open(&format!("<sheetData/>{ignored}"));
    let sheet = &wb.sheets[0];
    let range = |a: &str| RangeRef::parse(a).unwrap();
    assert_eq!(
        sheet.ignored_errors,
        [
            IgnoredErrors { ranges: vec![range("A1:B2"), range("D4")], checks: vec![ErrorCheck::NumberStoredAsText] },
            IgnoredErrors { ranges: vec![range("C1")], checks: vec![ErrorCheck::EvalError, ErrorCheck::EmptyCellReference] },
        ]
    );
    assert!(sheet.ignores_error(at("B2"), ErrorCheck::NumberStoredAsText) && !sheet.ignores_error(at("B2"), ErrorCheck::EvalError));
    assert!(!sheet.ignores_error(at("C1"), ErrorCheck::NumberStoredAsText));
    let back = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap().0;
    assert_eq!(back.sheets[0].ignored_errors, sheet.ignored_errors);
}

#[test]
fn the_rows_nobody_uses_stay_hidden() {
    let rows = concat!(
        r#"<sheetFormatPr defaultRowHeight="15.75" zeroHeight="1"/><sheetData><row r="1"><c r="A1"><v>1</v></c></row>"#,
        r#"<row r="2" ht="30" customHeight="1"/><row r="4" hidden="1"/><row r="5"/></sheetData>"#
    );
    let shown = |sheet: &Sheet| (0..40).chain([MAX_ROWS - 1]).filter(|row| !sheet.is_row_hidden(*row)).map(|row| row + 1).collect::<Vec<_>>();
    let mut wb = open(rows);
    // Something written where nothing is shown is not shown either.
    sheet_mut(&mut wb).set_value(at("A9"), gridcraft_core::Value::Number(9.0));
    let back = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap().0;
    for wb in [&wb, &back] {
        let sheet = &wb.sheets[0];
        assert_eq!(shown(sheet), [1, 2, 5]);
        assert_eq!((sheet.row_height(0), sheet.row_height(1), sheet.row_height(2)), (21.0, 40.0, 0.0));
        assert_eq!((sheet.row_top(MAX_ROWS), sheet.row_at(70.0)), (82.0, 4));
        assert!(sheet.row_at(1e6) > 4, "below the last row there is");
        let index = LineIndex::new(&sheet.rows, sheet.usual_row_height(), MAX_ROWS);
        assert_eq!(index.visible(0, MAX_ROWS - 1).collect::<Vec<_>>(), [0, 1, 4]);
    }
    let sheet = sheet_mut(&mut wb);
    sheet.show_rows(6, 7);
    assert_eq!(shown(sheet), [1, 2, 5, 7, 8]);
    sheet.show_rows(0, MAX_ROWS - 1);
    assert_eq!(shown(sheet).len(), 41, "all of them");
}

/// The height of the rows of a new workbook is one like any other in a sheet whose rows are lower.
#[test]
fn a_height_is_read_beside_the_one_of_the_sheet_it_is_in() {
    let wb = open(concat!(
        r#"<sheetFormatPr defaultRowHeight="12.75"/><sheetData><row r="1" ht="15"><c r="A1"><v>1</v></c></row>"#,
        r#"<row r="2" ht="12.75"><c r="A2"><v>1</v></c></row></sheetData>"#
    ));
    let sheet = &wb.sheets[0];
    assert_eq!((sheet.row_height(0), sheet.row_height(1), sheet.row_height(2)), (20.0, 17.0, 17.0));
}

/// Without the apostrophe somebody typed in front of it, `01` becomes a number when the cell is edited in Excel.
#[test]
fn a_text_typed_behind_an_apostrophe_stays_one() {
    let mut wb = Workbook::new();
    let typed = wb.styles.derive(gridcraft_model::StyleId::DEFAULT, |style| style.quote_prefix = true);
    let sheet = sheet_mut(&mut wb);
    for (cell, style) in [("A1", typed), ("A2", gridcraft_model::StyleId::DEFAULT)] {
        sheet.set_value(at(cell), gridcraft_core::Value::text("01"));
        sheet.set_style(at(cell), style);
    }
    assert_eq!(saved_part(&wb, "xl/styles.xml").matches(r#"quotePrefix="1""#).count(), 1);
    let back = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap().0;
    let prefix = |cell: &str| back.styles.get(back.sheets[0].style_id(at(cell))).quote_prefix;
    assert_eq!((prefix("A1"), prefix("A2")), (true, false));
}

/// Excel lets a text rule look for what another cell holds, and says so in the formula alone. Read as a rule about a text it
/// would look for the empty one, which every cell contains.
#[test]
fn a_rule_that_looks_for_what_another_cell_holds_goes_on_doing_so() {
    let rule = |ty: &str, says: &str, formula: &str| {
        let formula = formula.replace('"', "&quot;");
        format!(
            r#"<conditionalFormatting sqref="A1:A9"><cfRule type="{ty}" priority="1"{says}><formula>{formula}</formula></cfRule></conditionalFormatting>"#
        )
    };
    let elsewhere = r#"<extLst><ext xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" uri="{78C0D931-6437-407d-A8EE-F0AAD7539E65}"><x14:conditionalFormattings><x14:conditionalFormatting xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:cfRule type="endsWith" priority="9" operator="endsWith" id="{00000000-0000-0000-0000-000000000001}"><xm:f>RIGHT(A1,LEN(Data!$B$1))=Data!$B$1</xm:f><xm:f>Data!$B$1</xm:f></x14:cfRule><xm:sqref>A1:A9</xm:sqref></x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst>"#;
    let body = [
        "<sheetData/>".to_string(),
        rule("containsText", "", "NOT(ISERROR(SEARCH($C$1,A1)))"),
        rule("notContainsText", r#" text="$C$1""#, "ISERROR(SEARCH($C$1,A1))"),
        rule("beginsWith", "", r#"LEFT(A1,LEN("a""b"))="a""b""#),
        rule("containsText", r#" text="x""#, r#"NOT(ISERROR(FIND("x",A1)))"#),
        elsewhere.to_string(),
    ];
    let wb = open(&body.concat());
    let check = |wb: &Workbook| {
        let rules: Vec<String> = wb.sheets[0]
            .cond_formats
            .iter()
            .map(|cf| match &cf.rule {
                CfRule::Expression { formula, .. } => format!("formula {formula}"),
                CfRule::BeginsWith { text, .. } => format!("begins with {text}"),
                CfRule::ContainsText { text, .. } => format!("contains {text}"),
                other => format!("{other:?}"),
            })
            .collect();
        let expected = [
            "formula NOT(ISERROR(SEARCH($C$1,A1)))",
            "formula ISERROR(SEARCH($C$1,A1))",
            "begins with a\"b",
            "contains x",
            "formula RIGHT(A1,LEN(Data!$B$1))=Data!$B$1",
        ];
        assert_eq!(rules, expected);
    };
    check(&wb);
    check(&read_xlsx(&write_xlsx(&wb).unwrap()).unwrap().0);
}
