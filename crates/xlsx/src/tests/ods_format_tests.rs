//! The formats of a cell through an OpenDocument sheet and back: borders, underlines, fills and the place of the text,
//! in the words LibreOffice has for the ones of an Excel file.

use std::sync::Arc;

use gridcraft_core::{CellRef, Value};
use gridcraft_model::style::{GradientFill, GradientKind, GradientStop};
use gridcraft_model::{
    Alignment, BorderLine, BorderStyle, Borders, Cell, Color, Fill, Font, HAlign, PatternType, RichRun, RichText, Style, StyleId, Underline, VAlign,
    VertAlign, Workbook,
};

use super::ods_objects_tests::{namespaces, package};
use super::package_check::{parts_of, with_part};
use crate::{read_ods, write_ods};

/// A workbook with a text in each style, one below the other, and what it is after it was written and read.
fn there_and_back(styles: &[Style]) -> (Vec<Style>, String) {
    let mut wb = Workbook::new();
    let ids: Vec<StyleId> = styles.iter().map(|style| wb.styles.intern(style.clone())).collect();
    let sheet = Arc::make_mut(&mut wb.sheets[0]);
    for (row, id) in (0..).zip(ids) {
        sheet.cells.set(CellRef::new(row, 0), Cell { value: Value::text("words"), formula: None, style: id, py: None, rich: None });
    }
    let bytes = write_ods(&wb).expect("writes");
    let (back, _) = read_ods(&bytes).expect("reads");
    let read = (0..styles.len() as u32).map(|row| back.styles.get(back.sheets[0].style_id(CellRef::new(row, 0))).clone()).collect();
    let content = parts_of(&bytes).remove("content.xml").expect("a content part");
    (read, String::from_utf8(content).expect("text"))
}

fn aligned(align: Alignment) -> Style {
    Style { align, ..Style::default() }
}

fn framed(style: BorderStyle) -> Borders {
    let line = BorderLine { style, color: Color::Rgb(0x1F_4E79) };
    Borders { left: line, right: line, top: line, bottom: line, ..Borders::default() }
}

/// LibreOffice shows it light on a dark fill, and one in the text colour of the theme as it is.
#[test]
fn a_text_without_a_colour_has_none_in_an_xlsx_either() {
    let coloured = Style { font: Font { color: Color::Rgb(0x1F_4E79), ..Font::default() }, ..Style::default() };
    let (read, _) = there_and_back(&[Style::default(), coloured]);
    let fonts: Vec<_> = read.iter().map(|style| (style.font.color, style.font.auto_color)).collect();
    assert_eq!(fonts, [(Color::Auto, true), (Color::Rgb(0x1F_4E79), false)]);
    let mut wb = Workbook::new();
    wb.styles = gridcraft_model::StyleTable::with_default(read[0].clone());
    let styles = String::from_utf8(parts_of(&crate::write_xlsx(&wb).unwrap())["xl/styles.xml"].clone()).unwrap();
    let fonts = &styles[styles.find("<fonts").unwrap()..styles.find("</fonts>").unwrap()];
    assert!(!fonts.contains("<color"), "{fonts}");
}

#[test]
fn the_place_of_a_text_in_its_cell_reads_back() {
    let plain = Alignment::default;
    let places = [
        Alignment { h: HAlign::Right, indent: 2, ..plain() },
        Alignment { h: HAlign::Justify, wrap: true, ..plain() },
        Alignment { h: HAlign::Distributed, indent: 1, ..plain() },
        Alignment { v: VAlign::Top, wrap: true, ..plain() },
        Alignment { v: VAlign::Center, shrink: true, ..plain() },
        Alignment { v: VAlign::Justify, wrap: true, ..plain() },
        Alignment { v: VAlign::Distributed, wrap: true, ..plain() },
        Alignment { rotation: 45, upright: true, ..plain() },
        Alignment { rotation: -30, upright: true, ..plain() },
        // Letters one below the other.
        Alignment { rotation: 255, ..plain() },
        Alignment { h: HAlign::Right, padding: [Some(99), Some(950), Some(0), None], ..plain() },
    ];
    let (read, content) = there_and_back(&places.map(aligned));
    for (style, place) in read.iter().zip(places) {
        assert_eq!(style.align, place);
    }
    assert!(content.contains(r#"style:rotation-angle="330" style:rotation-align="none""#), "{content}");
    assert!(content.contains(r#"style:direction="ttb""#) && !content.contains(r#"rotation-angle="255""#), "{content}");
}

#[test]
fn a_framed_cell_leans_with_its_text_unless_it_stays_upright() {
    let turned = |upright| Style {
        borders: framed(BorderStyle::Thin),
        align: Alignment { rotation: 45, upright, ..Alignment::default() },
        ..Style::default()
    };
    let (read, content) = there_and_back(&[turned(false), turned(true)]);
    assert_eq!(read.iter().map(|s| s.align.upright).collect::<Vec<_>>(), [false, true]);
    assert_eq!(content.matches(r#"style:rotation-align="bottom""#).count(), 1);
    assert_eq!(content.matches(r#"style:rotation-align="none""#).count(), 1);
}

#[test]
fn every_kind_of_border_reads_back() {
    use BorderStyle as B;
    let kinds = [
        B::Hair,
        B::Thin,
        B::Medium,
        B::Thick,
        B::Dotted,
        B::Dashed,
        B::MediumDashed,
        B::Double,
        B::DashDot,
        B::MediumDashDot,
        B::DashDotDot,
        B::MediumDashDotDot,
    ];
    let styles = kinds.map(|kind| Style { borders: framed(kind), ..Style::default() });
    let (read, content) = there_and_back(&styles);
    for (style, kind) in read.iter().zip(kinds) {
        assert_eq!(style.borders, framed(kind));
    }
    // A double line is as wide as its two lines and the gap between them.
    assert!(content.contains(r##"fo:border-left="1.76pt double #1f4e79" style:border-line-width-left="0.0071in 0.0102in 0.0071in""##), "{content}");
    assert!(content.contains(r##"fo:border-top="0.06pt solid #1f4e79""##), "{content}");
    // The slanted one has no word of its own.
    let (read, _) = there_and_back(&[Style { borders: framed(B::SlantDashDot), ..Style::default() }]);
    assert_eq!(read[0].borders, framed(B::MediumDashDot));
}

#[test]
fn an_underline_says_apart_how_it_looks_and_how_many_lines_it_has() {
    let with = |underline| Style { font: Font { underline, ..Font::default() }, ..Style::default() };
    let lines = [Underline::None, Underline::Single, Underline::Double, Underline::SingleAccounting, Underline::DoubleAccounting];
    let (read, content) = there_and_back(&lines.map(with));
    let expected = [Underline::None, Underline::Single, Underline::Double, Underline::Single, Underline::Double];
    assert_eq!(read.iter().map(|s| s.font.underline).collect::<Vec<_>>(), expected);
    assert!(content.contains(r#"style:text-underline-style="solid" style:text-underline-type="double""#), "{content}");
    // The files of before said it in one word, and other programs have lines this one does not draw.
    for (words, line) in [
        (r#"style:text-underline-style="double""#, Underline::Double),
        (r#"style:text-underline-style="wave" style:text-underline-type="double""#, Underline::Double),
        (r#"style:text-underline-style="dotted""#, Underline::Single),
        (r#"style:text-underline-style="none" style:text-underline-type="double""#, Underline::None),
    ] {
        assert_eq!(first(&format!("<style:text-properties {words}/>"), "").font.underline, line, "{words}");
    }
}

#[test]
fn raised_letters_are_a_part_of_the_text_too() {
    let with = |vert| Style {
        font: Font { vert, bold: true, outline: true, shadow: true, color: Color::Theme(4, 0), ..Font::default() },
        ..Style::default()
    };
    let mut wb = Workbook::new();
    let ids = [VertAlign::Superscript, VertAlign::Subscript, VertAlign::Baseline].map(|vert| wb.styles.intern(with(vert)));
    let part = |text: &str, font: Option<Font>| RichRun { text: text.into(), font };
    let italic = Font { italic: true, auto_color: true, ..Font::default() };
    let sheet = Arc::make_mut(&mut wb.sheets[0]);
    for (col, id) in (0..).zip(ids) {
        sheet.cells.set(CellRef::new(0, col), Cell { value: Value::text("2 below"), style: id, ..Cell::default() });
        let rich = RichText::from_runs(vec![part("2 ", Some(italic.clone())), part("below", None)]);
        sheet.cells.set(CellRef::new(1, col), Cell { value: Value::text("2 below"), style: id, rich, ..Cell::default() });
        sheet.cells.set(CellRef::new(2, col), Cell { value: Value::Number(2.0), style: id, ..Cell::default() });
    }
    let bytes = write_ods(&wb).expect("writes");
    // LibreOffice looks for them in the text alone, and only where there is one.
    let content = String::from_utf8(parts_of(&bytes).remove("content.xml").expect("a content part")).expect("text");
    let spans = |row: usize| content.split("<table:table-row").nth(row + 1).unwrap_or_default().matches("<text:span").count();
    assert_eq!([spans(0), spans(1), spans(2)], [2, 5, 0], "{content}");
    let (back, _) = read_ods(&bytes).expect("reads");
    let cell = |row, col| back.sheets[0].cell(CellRef::new(row, col)).expect("a cell");
    for (col, vert) in [(0, VertAlign::Superscript), (1, VertAlign::Subscript), (2, VertAlign::Baseline)] {
        for row in 0..3 {
            assert_eq!(back.styles.get(cell(row, col).style).font.vert, vert);
        }
        // The whole text is no part of itself, and a part in the cell's own letters has none of its own. Another part has
        // nothing of the cell's that it did not have.
        assert!(cell(0, col).rich.is_none());
        let runs: Vec<_> = cell(1, col).rich_runs().expect("parts").iter().map(|r| (r.text.as_str(), r.font.as_ref())).collect();
        assert_eq!(runs, [("2 ", Some(&italic)), ("below", None)]);
    }
}

#[test]
fn a_pattern_and_a_gradient_are_written_as_the_colour_they_mix_to() {
    let fill = |pattern| Style { fill: Fill { pattern, fg: Color::Rgb(0xC0_0000), bg: Color::Rgb(0xFF_E699), gradient: None }, ..Style::default() };
    let gradient = GradientFill::new(
        GradientKind::linear(90.0),
        vec![GradientStop::new(0.0, Color::Rgb(0xFF_FFFF)), GradientStop::new(1.0, Color::Rgb(0x44_72C4))],
    );
    let styles = [
        fill(PatternType::Solid),
        fill(PatternType::DarkUp),
        fill(PatternType::LightTrellis),
        fill(PatternType::Gray0625),
        // Without colours of its own a pattern is black on white.
        Style { fill: Fill { pattern: PatternType::Gray50, ..Fill::default() }, ..Style::default() },
        Style { fill: Fill::gradient(gradient), ..Style::default() },
    ];
    let (read, _) = there_and_back(&styles);
    let colors: Vec<Color> = read.iter().map(|s| s.fill.fg).collect();
    assert_eq!(colors, [0xC0_0000, 0xE0_734D, 0xE7_9060, 0xFB_D88F, 0x80_8080, 0xA2_B9E2].map(Color::Rgb));
    assert!(read.iter().all(|s| s.fill.pattern == PatternType::Solid));
}

/// The style of the first cell of a sheet whose cell has the properties `own`, below a parent with those of `parent`.
fn first(own: &str, parent: &str) -> Style {
    let style =
        |name: &str, over: &str, body: &str| format!(r#"<style:style style:name="{name}" style:family="table-cell"{over}>{body}</style:style>"#);
    let body = r#"<table:table table:name="S"><table:table-row><table:table-cell table:style-name="Own" office:value-type="string"><text:p>x</text:p></table:table-cell></table:table-row></table:table>"#;
    let bytes = package(body, &[]);
    let content = String::from_utf8(parts_of(&bytes).remove("content.xml").expect("a content part")).expect("text");
    let automatic = style("Own", r#" style:parent-style-name="Parent""#, own);
    let content = content.replacen("<office:body>", &format!("<office:automatic-styles>{automatic}</office:automatic-styles><office:body>"), 1);
    let common = style("Parent", "", parent);
    let common =
        format!(r#"<office:document-styles{} office:version="1.3"><office:styles>{common}</office:styles></office:document-styles>"#, namespaces());
    let bytes = with_part(&with_part(&bytes, "content.xml", content.as_bytes()), "styles.xml", common.as_bytes());
    let (wb, _) = read_ods(&bytes).expect("reads");
    wb.styles.get(wb.sheets[0].style_id(CellRef::new(0, 0))).clone()
}

#[test]
fn what_a_style_says_of_all_the_sides_wins_over_one_side_of_its_parent() {
    let parent = r##"<style:table-cell-properties fo:border-left="none" fo:border-top="1.76pt solid #ff0000" fo:padding-left="0.2in"/>"##;
    let style = first(r##"<style:table-cell-properties fo:border="0.74pt solid #0000ff" fo:padding="1pt"/>"##, parent);
    let line = BorderLine { style: BorderStyle::Thin, color: Color::Rgb(0xFF) };
    assert_eq!(style.borders, Borders { left: line, right: line, top: line, bottom: line, ..Borders::default() });
    assert_eq!(style.align.padding, [Some(100); 4]);
    // What it says of one side is of that side alone.
    let style =
        first(r#"<style:table-cell-properties fo:border-top="none"/>"#, r##"<style:table-cell-properties fo:border="0.74pt solid #0000ff"/>"##);
    assert_eq!(style.borders, Borders { left: line, right: line, bottom: line, ..Borders::default() });
}

#[test]
fn a_wrap_among_the_defaults_of_the_family_wraps_no_cell() {
    let mut wb = Workbook::new();
    let wrapped = wb.styles.derive(StyleId::DEFAULT, |s| s.align.wrap = true);
    let sheet = Arc::make_mut(&mut wb.sheets[0]);
    for (row, style) in [(0, StyleId::DEFAULT), (1, wrapped)] {
        sheet.cells.set(CellRef::new(row, 0), Cell { value: Value::text("some words"), formula: None, style, py: None, rich: None });
    }
    let bytes = write_ods(&wb).expect("writes");
    let styles = String::from_utf8(parts_of(&bytes).remove("styles.xml").expect("a styles part")).expect("text");
    let defaults = r#"<style:default-style style:family="table-cell">"#;
    assert!(styles.contains(defaults), "{styles}");
    // LibreOffice writes this and does not follow it; the font and its size it does.
    let styles = styles.replacen(defaults, &format!(r#"{defaults}<style:table-cell-properties fo:wrap-option="wrap"/>"#), 1);
    let (back, _) = read_ods(&with_part(&bytes, "styles.xml", styles.as_bytes())).expect("reads");
    let wraps = [0, 1].map(|row| back.styles.get(back.sheets[0].style_id(CellRef::new(row, 0))).align.wrap);
    assert_eq!(wraps, [false, true]);
}

#[test]
fn an_amount_takes_the_currency_of_the_document_where_its_style_names_none() {
    let symbol = |attrs: &str| {
        format!(r#"<number:currency-symbol{attrs}/><number:number number:decimal-places="2" number:min-integer-digits="1" number:grouping="true"/>"#)
    };
    let styles = [("N1", "", ""), ("N2", r#" number:language="ja" number:country="JP""#, ""), ("N3", "", r#" number:country="GB""#), ("N4", "", r#" number:country="XX""#)]
        .map(|(name, of_style, of_symbol)| format!(r#"<number:currency-style style:name="{name}"{of_style}>{}</number:currency-style><style:style style:name="c{name}" style:family="table-cell" style:data-style-name="{name}"/>"#, symbol(of_symbol)))
        .concat();
    let cells = ["cN1", "cN2", "cN3", "cN4"]
        .map(|style| format!(r#"<table:table-cell table:style-name="{style}" office:value-type="currency" office:value="1234.5"/>"#))
        .concat();
    let bytes = package(&format!(r#"<table:table table:name="S"><table:table-row>{cells}</table:table-row></table:table>"#), &[]);
    let content = String::from_utf8(parts_of(&bytes).remove("content.xml").expect("a content part")).expect("text");
    let content = content.replacen("<office:body>", &format!("<office:automatic-styles>{styles}</office:automatic-styles><office:body>"), 1);
    let read = |country: &str| {
        let common = format!(
            r#"<office:document-styles{} office:version="1.3"><office:styles><style:default-style style:family="table-cell"><style:text-properties fo:language="es"{country}/></style:default-style></office:styles></office:document-styles>"#,
            namespaces()
        );
        let bytes = with_part(&with_part(&bytes, "content.xml", content.as_bytes()), "styles.xml", common.as_bytes());
        let (wb, _) = read_ods(&bytes).expect("reads");
        [0, 1, 2, 3].map(|col| wb.styles.get(wb.sheets[0].style_id(CellRef::new(0, col))).num_fmt.as_str().to_string())
    };
    assert_eq!(read(r#" fo:country="CR""#), ["[$₡]#,##0.00", "[$¥]#,##0.00", "[$£]#,##0.00", "#,##0.00"]);
    // A document that does not say where it is from has only the ones that are named.
    assert_eq!(read(""), ["#,##0.00", "[$¥]#,##0.00", "[$£]#,##0.00", "#,##0.00"]);
}

/// Two styles of a cell, red and green, and a sheet with `body`.
fn coloured(body: &str) -> Vec<u8> {
    let style = |name: &str, color: &str| {
        format!(
            r##"<style:style style:name="{name}" style:family="table-cell"><style:table-cell-properties fo:background-color="{color}"/></style:style>"##
        )
    };
    let styles = format!("<office:automatic-styles>{}{}</office:automatic-styles>", style("red", "#ff0000"), style("green", "#00ff00"));
    let bytes = package(&format!(r#"<table:table table:name="S">{body}</table:table>"#), &[]);
    let content = String::from_utf8(parts_of(&bytes).remove("content.xml").expect("a content part")).expect("text");
    with_part(&bytes, "content.xml", content.replacen("<office:body>", &format!("{styles}<office:body>"), 1).as_bytes())
}

#[test]
fn empty_cells_up_to_the_last_described_column_are_the_row_only_where_a_sheet_ends_there() {
    let read = |described: u32| {
        let body = format!(
            r#"<table:table-column table:number-columns-repeated="{described}"/><table:table-row><table:table-cell office:value-type="string"><text:p>x</text:p></table:table-cell><table:table-cell table:style-name="red" table:number-columns-repeated="{}"/></table:table-row>"#,
            described - 1
        );
        let (wb, _) = read_ods(&coloured(&body)).expect("reads");
        let sheet = &wb.sheets[0];
        let filled = |col: u32| wb.styles.get(sheet.style_id(CellRef::new(0, col))).fill != Fill::default();
        (filled(described - 1), filled(described.min(16_383)), sheet.cells.len())
    };
    assert_eq!(read(300), (true, false, 300), "a program that describes the columns in use");
    // The sheets of older programs end there, and the ones of today.
    for described in [256, 1024] {
        assert_eq!(read(described), (true, true, 1), "{described}");
    }
    assert_eq!(read(16_384), (true, true, 1));
}

#[test]
fn many_columns_with_styles_and_many_empty_rows_are_read_at_once() {
    let columns: String = (0..16_384)
        .map(|at| format!(r#"<table:table-column table:default-cell-style-name="{}"/>"#, if at % 2 == 0 { "red" } else { "green" }))
        .collect();
    let rows = r#"<table:table-row><table:table-cell table:number-columns-repeated="16384"/></table:table-row>"#.repeat(5_000);
    let last = r#"<table:table-row><table:table-cell office:value-type="string"><text:p>end</text:p></table:table-cell></table:table-row>"#;
    // Eighty million cells take a style of their column here, which is no work for each of them.
    let (wb, report) = read_ods(&coloured(&format!("{columns}{rows}{last}"))).expect("a sheet as large as a sheet can be");
    assert_eq!(wb.sheets[0].value(CellRef::new(5_000, 0)).display(), "end");
    assert!(report.warnings.iter().any(|w| w.contains("blank") || w.contains("empty")), "{:?}", report.warnings);
}
