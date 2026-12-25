//! Cell styles of ODS files: the properties the model keeps, inheritance through parent styles
//! in `styles.xml`, and hostile style chains and values.

use gridcraft_core::{CellRef, Value};
use gridcraft_model::{
    Alignment, BorderStyle, Cell, Color, Font, HAlign, NumFmt, PatternType, Style, StyleId, StyleTable, Underline, VAlign, Workbook,
};

use super::make_zip;
use crate::{IoError, read_ods, write_ods};

const MIME: &[u8] = b"application/vnd.oasis.opendocument.spreadsheet";
const MANIFEST: &[u8] = br##"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/></manifest:manifest>"##;
const NS: &str = r##"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:number="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0""##;

/// A package with the given fonts and automatic styles, the optional `styles.xml` parts and tables.
fn package(fonts: &str, automatic: &str, tables: &str, styles_xml: Option<&str>) -> Vec<u8> {
    let content = format!(
        r##"<?xml version="1.0"?><office:document-content {NS}><office:font-face-decls>{fonts}</office:font-face-decls><office:automatic-styles>{automatic}</office:automatic-styles><office:body><office:spreadsheet>{tables}</office:spreadsheet></office:body></office:document-content>"##
    );
    let styles = styles_xml.map(|common| {
        format!(r##"<?xml version="1.0"?><office:document-styles {NS}><office:styles>{common}</office:styles></office:document-styles>"##)
    });
    let mut parts: Vec<(&str, &[u8])> = vec![("mimetype", MIME), ("META-INF/manifest.xml", MANIFEST), ("content.xml", content.as_bytes())];
    if let Some(s) = styles.as_ref() {
        parts.push(("styles.xml", s.as_bytes()));
    }
    make_zip(&parts)
}

/// One sheet with one row holding `cells`.
fn one_row(cells: &str) -> String {
    format!(r##"<table:table table:name="S"><table:table-row>{cells}</table:table-row></table:table>"##)
}

/// The style of cell A1 of the first sheet.
fn a1_style(bytes: &[u8]) -> (crate::Workbook, StyleId) {
    let (wb, _) = read_ods(bytes).unwrap();
    let id = wb.sheets[0].cell(CellRef::new(0, 0)).unwrap().style;
    (wb, id)
}

const ALL_BORDERS_ONE_STYLE: &str = r##"<style:style style:name="ce1" style:family="table-cell" style:data-style-name="N1">
  <style:table-cell-properties fo:background-color="#ffff00" fo:border="0.74pt solid #000000" style:vertical-align="top" fo:wrap-option="wrap"/>
  <style:text-properties style:font-name="Liberation Sans" fo:font-size="14pt" fo:font-weight="bold" fo:color="#ff0000" style:text-underline-style="solid"/>
  <style:paragraph-properties fo:text-align="center"/>
</style:style>
<number:number-style style:name="N1"><number:number number:decimal-places="2" number:min-integer-digits="1"/></number:number-style>"##;

#[test]
fn a_styled_cell_keeps_font_fill_borders_alignment_and_number_format() {
    let fonts = r##"<style:font-face style:name="Liberation Sans" svg:font-family="'Liberation Sans'"/>"##;
    let bytes = package(
        fonts,
        ALL_BORDERS_ONE_STYLE,
        &one_row(r##"<table:table-cell table:style-name="ce1" office:value-type="float" office:value="1.5"/>"##),
        None,
    );
    let (wb, id) = a1_style(&bytes);
    let style = wb.styles.get(id);
    assert_eq!(style.fill.pattern, PatternType::Solid);
    assert_eq!(style.fill.fg, Color::Rgb(0xffff00));
    assert_eq!(style.font.name, "Liberation Sans");
    assert_eq!(style.font.size, 14.0);
    assert!(style.font.bold && !style.font.italic);
    assert_eq!(style.font.color, Color::Rgb(0xff0000));
    assert_eq!(style.font.underline, Underline::Single);
    for side in [&style.borders.left, &style.borders.right, &style.borders.top, &style.borders.bottom] {
        assert_eq!(side.style, BorderStyle::Thin);
        assert_eq!(side.color, Color::Rgb(0));
    }
    assert_eq!(style.align.h, HAlign::Center);
    assert_eq!(style.align.v, VAlign::Top);
    assert!(style.align.wrap);
    assert!(style.num_fmt.as_str().contains("0.00"), "{}", style.num_fmt.as_str());
}

#[test]
fn a_side_border_overrides_the_shared_border_and_widths_pick_the_line() {
    let automatic = r##"<style:style style:name="ce2" style:family="table-cell"><style:table-cell-properties fo:border="1.5pt dashed #0000ff" fo:border-top="2.5pt double #00ff00" fo:border-left="none" fo:border-bottom="1.5pt solid"/></style:style>"##;
    let bytes = package("", automatic, &one_row(r##"<table:table-cell table:style-name="ce2" office:value-type="float" office:value="1"/>"##), None);
    let (wb, id) = a1_style(&bytes);
    let style = wb.styles.get(id);
    assert_eq!(style.borders.top.style, BorderStyle::Double, "the side's own line wins over the shared one");
    assert_eq!(style.borders.top.color, Color::Rgb(0x00ff00));
    assert_eq!(style.borders.right.style, BorderStyle::MediumDashed, "the shared line applies where no side states one");
    assert_eq!(style.borders.right.color, Color::Rgb(0x0000ff));
    assert_eq!(style.borders.left.style, BorderStyle::None, "fo:border-left none wins over the shared line");
    assert_eq!(style.borders.bottom.style, BorderStyle::Medium, "a solid line of 1.5pt is medium");
}

#[test]
fn a_child_style_inherits_from_its_parent_in_styles_xml() {
    let common = r##"<style:style style:name="Base" style:family="table-cell"><style:text-properties fo:font-weight="bold" fo:font-size="9pt"/></style:style>"##;
    let automatic = r##"<style:style style:name="ce3" style:family="table-cell" style:parent-style-name="Base"><style:text-properties fo:font-style="italic"/></style:style>"##;
    let bytes = package(
        "",
        automatic,
        &one_row(r##"<table:table-cell table:style-name="ce3" office:value-type="string" office:string-value="x"/>"##),
        Some(common),
    );
    let (wb, id) = a1_style(&bytes);
    let font = &wb.styles.get(id).font;
    assert!(font.bold, "bold from the parent");
    assert!(font.italic, "italic from the child");
    assert_eq!(font.size, 9.0, "size from the parent");
}

#[test]
fn a_style_chain_that_repeats_or_names_itself_stops_at_the_repeat() {
    // A names B and B names A; C names itself. Each read ends and keeps the cell.
    let common = r##"<style:style style:name="A" style:family="table-cell" style:parent-style-name="B"><style:text-properties fo:font-weight="bold"/></style:style>
        <style:style style:name="B" style:family="table-cell" style:parent-style-name="A"><style:text-properties fo:font-style="italic"/></style:style>
        <style:style style:name="C" style:family="table-cell" style:parent-style-name="C"><style:text-properties fo:font-size="11pt"/></style:style>"##;
    let automatic = r##"<style:style style:name="ce4" style:family="table-cell" style:parent-style-name="A"/>"##;
    let cells = r##"<table:table-cell table:style-name="ce4" office:value-type="float" office:value="2"/><table:table-cell table:style-name="C" office:value-type="float" office:value="3"/>"##;
    let bytes = package("", automatic, &one_row(cells), Some(common));
    let (wb, _) = read_ods(&bytes).unwrap();
    assert_eq!(wb.sheets[0].value(CellRef::new(0, 0)), gridcraft_core::Value::Number(2.0));
    assert_eq!(wb.sheets[0].value(CellRef::new(0, 1)), gridcraft_core::Value::Number(3.0));
}

#[test]
fn bad_style_values_are_ignored_not_read_as_numbers() {
    let automatic = r##"<style:style style:name="ce5" style:family="table-cell">
        <style:table-cell-properties fo:background-color="#12" fo:border="1ab solid #zzz" style:rotation-angle="NaN"/>
        <style:text-properties fo:font-size="huge" fo:font-weight="99999999999999999999" style:text-position="sideways"/>
      </style:style>
      <style:style style:name="ce6" style:family="table-cell"><style:table-cell-properties style:rotation-angle="9999"/></style:style>"##;
    let cells = r##"<table:table-cell table:style-name="ce5" office:value-type="float" office:value="4"/><table:table-cell table:style-name="ce6" office:value-type="float" office:value="5"/>"##;
    let bytes = package("", automatic, &one_row(cells), None);
    let (wb, _) = read_ods(&bytes).unwrap();
    let s = &wb.sheets[0];
    assert_eq!(s.value(CellRef::new(0, 0)), gridcraft_core::Value::Number(4.0));
    let first = wb.styles.get(s.cell(CellRef::new(0, 0)).unwrap().style);
    assert_eq!(first.fill.pattern, PatternType::None, "a 2-digit colour is not a colour");
    assert_eq!(first.font.size, 10.0, "a size that is not a length keeps the one of the file, LibreOffice's when it states none");
    assert!(!first.font.bold, "a weight that does not fit a number is not bold");
    assert_eq!(first.align.rotation, 0);
    assert_eq!(wb.styles.get(s.cell(CellRef::new(0, 1)).unwrap().style).align.rotation, 0, "a rotation out of range is ignored");
}

#[test]
fn unknown_style_names_read_as_the_default_and_shared_names_share_one_id() {
    let automatic = r##"<style:style style:name="ce7" style:family="table-cell"><style:text-properties fo:font-weight="bold"/></style:style>"##;
    let cells = r##"<table:table-cell table:style-name="nope" office:value-type="float" office:value="1"/><table:table-cell table:style-name="ce7" office:value-type="float" office:value="2"/><table:table-cell table:style-name="ce7" office:value-type="float" office:value="3"/>"##;
    let bytes = package("", automatic, &one_row(cells), None);
    let (wb, _) = read_ods(&bytes).unwrap();
    let s = &wb.sheets[0];
    assert_eq!(s.cell(CellRef::new(0, 0)).unwrap().style, StyleId::DEFAULT);
    assert_eq!(s.cell(CellRef::new(0, 1)).unwrap().style, s.cell(CellRef::new(0, 2)).unwrap().style);
    assert!(wb.styles.get(s.cell(CellRef::new(0, 1)).unwrap().style).font.bold);
}

#[test]
fn many_distinct_styles_read_without_limit_per_style() {
    let automatic: String = (0..2_000)
        .map(|i| {
            format!(
                r##"<style:style style:name="s{i}" style:family="table-cell"><style:text-properties fo:font-size="{}pt"/></style:style>"##,
                6 + i % 20
            )
        })
        .collect();
    let cells: String =
        (0..2_000).map(|i| format!(r##"<table:table-cell table:style-name="s{i}" office:value-type="float" office:value="{i}"/>"##)).collect();
    let bytes = package("", &automatic, &one_row(&cells), None);
    let (wb, _) = read_ods(&bytes).unwrap();
    assert_eq!(wb.sheets[0].cells.len(), 2_000);
}

#[test]
fn an_oversized_style_part_is_refused_while_read() {
    let big = "x".repeat(70 << 20);
    let automatic =
        format!(r##"<style:style style:name="big" style:family="table-cell"><style:text-properties fo:font-family="{big}"/></style:style>"##);
    let bytes = package("", &automatic, &one_row(r##"<table:table-cell table:style-name="big" office:value-type="float" office:value="1"/>"##), None);
    assert!(matches!(read_ods(&bytes), Err(IoError::TooLarge(_)) | Err(IoError::Format(_))));
}

#[test]
fn a_grouped_number_style_as_libreoffice_writes_it_reads_as_its_format() {
    let automatic = r##"<style:style style:name="ce9" style:family="table-cell" style:parent-style-name="Default" style:data-style-name="N4"/>
<number:number-style style:name="N4"><number:number number:decimal-places="2" number:min-decimal-places="2" number:min-integer-digits="1" number:grouping="true"/></number:number-style>"##;
    let bytes =
        package("", automatic, &one_row(r##"<table:table-cell table:style-name="ce9" office:value-type="float" office:value="10.5"/>"##), None);
    let (wb, _) = read_ods(&bytes).unwrap();
    let (_, id) = a1_style(&bytes);
    let code = wb.styles.get(id).num_fmt.as_str().to_string();
    assert_eq!(code, "#,##0.00", "the grouped form, as LibreOffice writes it");
}

#[test]
fn protection_states_follow_cell_protect() {
    let automatic = r##"<style:style style:name="ce10" style:family="table-cell"><style:table-cell-properties style:cell-protect="none"/></style:style>
<style:style style:name="ce11" style:family="table-cell"><style:table-cell-properties style:cell-protect="hidden-and-protected"/></style:style>"##;
    let cells = r##"<table:table-cell table:style-name="ce10" office:value-type="float" office:value="1"/><table:table-cell table:style-name="ce11" office:value-type="float" office:value="2"/><table:table-cell office:value-type="float" office:value="3"/>"##;
    let bytes = package("", automatic, &one_row(cells), None);
    let (wb, _) = read_ods(&bytes).unwrap();
    let s = &wb.sheets[0];
    let unlocked = wb.styles.get(s.cell(CellRef::new(0, 0)).unwrap().style).protection;
    assert!(!unlocked.locked && !unlocked.hidden, "none is an unlocked cell");
    let hidden = wb.styles.get(s.cell(CellRef::new(0, 1)).unwrap().style).protection;
    assert!(hidden.locked && hidden.hidden, "hidden-and-protected is a hidden formula");
    let default = wb.styles.get(s.cell(CellRef::new(0, 2)).unwrap().style).protection;
    assert!(default.locked && !default.hidden, "a cell without the attribute is locked, as in ODF");
}

/// A span states only what it changes: a bold span in a 14 pt cell of the Liberation Sans face and red is a run of
/// that face, size and colour, bold, and the text before it, with no span, stays in the cell's font.
#[test]
fn a_span_changes_only_what_its_style_states() {
    let fonts = r##"<style:font-face style:name="Liberation Sans" svg:font-family="'Liberation Sans'"/>"##;
    let automatic = r##"<style:style style:name="ce1" style:family="table-cell"><style:text-properties style:font-name="Liberation Sans" fo:font-size="14pt" fo:font-weight="normal" fo:color="#ff0000"/></style:style>
<style:style style:name="T1" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>"##;
    let cell = r##"<table:table-cell table:style-name="ce1" office:value-type="string"><text:p>Plain <text:span text:style-name="T1">bold</text:span></text:p></table:table-cell>"##;
    let bytes = package(fonts, automatic, &one_row(cell), None);
    let (wb, _) = read_ods(&bytes).unwrap();
    let read = wb.sheets[0].cell(CellRef::new(0, 0)).expect("the cell");
    let runs = read.rich_runs().expect("the span is a run of its own");
    let cells_font = gridcraft_model::Font { name: "Liberation Sans".into(), size: 14.0, color: Color::Rgb(0xff0000), ..Default::default() };
    let bold = gridcraft_model::Font { bold: true, ..cells_font.clone() };
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert_eq!((runs[0].text.as_str(), runs[0].font.clone()), ("Plain ", None), "the text before the span is the cell's font");
    assert_eq!((runs[1].text.as_str(), runs[1].font.clone()), ("bold", Some(bold)));
}

/// A span whose style names a parent character style of styles.xml inherits what the parent states,
/// as LibreOffice writes such spans; the nearest style that states a property wins, so a span that
/// states its own weight keeps it.
#[test]
fn a_span_inherits_what_its_parent_style_states() {
    let common = r##"<style:style style:name="Strong_20_Emphasis" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>"##;
    let automatic = r##"<style:style style:name="T1" style:family="text" style:parent-style-name="Strong_20_Emphasis"/><style:style style:name="T2" style:family="text" style:parent-style-name="Strong_20_Emphasis"><style:text-properties fo:font-weight="normal"/></style:style>"##;
    let cell = r##"<table:table-cell office:value-type="string"><text:p>plain <text:span text:style-name="T1">bold</text:span> <text:span text:style-name="T2">not</text:span></text:p></table:table-cell>"##;
    let bytes = package("", automatic, &one_row(cell), Some(common));
    let (wb, _) = read_ods(&bytes).unwrap();
    let read = wb.sheets[0].cell(CellRef::new(0, 0)).expect("the cell");
    let runs = read.rich_runs().expect("the bold span is a run of its own");
    let bold = |r: &gridcraft_model::RichRun| r.font.as_ref().is_some_and(|f| f.bold);
    let got: Vec<(&str, bool)> = runs.iter().map(|r| (r.text.as_str(), bold(r))).collect();
    assert_eq!(got, [("plain ", false), ("bold", true), (" not", false)], "{runs:?}");
}

#[test]
fn the_default_style_of_a_file_is_the_one_of_its_workbook() {
    let common = r##"<style:default-style style:family="table-cell"><style:text-properties style:font-name="Liberation Serif" fo:font-size="12pt"/></style:default-style>
        <style:style style:name="Default" style:family="table-cell"><style:table-cell-properties fo:background-color="#ddebf7" style:rotation-angle="0" fo:wrap-option="wrap"/><style:paragraph-properties fo:text-align="center"/><style:text-properties fo:color="#1f3864" fo:font-weight="bold"/></style:style>"##;
    let automatic = r##"<style:style style:name="ce1" style:family="table-cell" style:parent-style-name="Default"><style:table-cell-properties fo:background-color="transparent" fo:wrap-option="no-wrap" style:text-align-source="value-type"/><style:text-properties style:use-window-font-color="true" fo:font-weight="normal" fo:font-size="10pt"/></style:style>"##;
    let cells = r##"<table:table-cell office:value-type="float" office:value="1"/><table:table-cell table:style-name="ce1" office:value-type="float" office:value="2"/>"##;
    let fonts = r#"<style:font-face style:name="Liberation Serif" svg:font-family="'Liberation Serif'"/>"#;
    let (mut wb, _) = read_ods(&package(fonts, automatic, &one_row(cells), Some(common))).unwrap();
    // The same again from the file it is saved as.
    for _ in 0..2 {
        let base = wb.styles.get(StyleId::DEFAULT);
        assert_eq!((base.font.name.as_str(), base.font.size, base.font.bold), ("Liberation Serif", 12.0, true));
        assert_eq!((base.font.color, base.fill.fg), (Color::Rgb(0x1f3864), Color::Rgb(0xddebf7)));
        assert_eq!((base.align.h, base.align.wrap), (HAlign::Center, true));
        let style = |col: u32| wb.sheets[0].cell(CellRef::new(0, col)).unwrap().style;
        assert_eq!(style(0), StyleId::DEFAULT);
        let own = wb.styles.get(style(1));
        assert_eq!((own.font.name.as_str(), own.font.size, own.font.bold), ("Liberation Serif", 10.0, false));
        assert_eq!((own.font.color, own.fill.pattern), (Color::Auto, PatternType::None), "what a cell takes back of the default style");
        assert_eq!((own.align.h, own.align.wrap), (HAlign::General, false));
        wb = read_ods(&write_ods(&wb).unwrap()).unwrap().0;
    }
}

#[test]
fn a_cell_takes_back_all_the_default_style_has() {
    let full = |style: &mut Style| {
        style.font = Font { size: 9.0, color: Color::Rgb(0xff0000), outline: true, shadow: true, italic: true, ..style.font.clone() };
        style.align =
            Alignment { h: HAlign::Right, v: VAlign::Top, wrap: true, shrink: true, rotation: 45, upright: true, indent: 2, ..Alignment::default() };
        style.protection = gridcraft_model::style::Protection { locked: false, hidden: true };
        style.num_fmt = NumFmt::new("0.00");
    };
    let mut base = Style::default();
    full(&mut base);
    let mut wb = Workbook::new();
    wb.styles = StyleTable::with_default(base.clone());
    let letters = Font { auto_color: true, ..Font::default() };
    let plain = wb.styles.intern(Style { font: Font { size: 9.0, ..letters.clone() }, ..Style::default() });
    let align = Alignment { h: HAlign::Fill, rotation: -30, upright: true, ..Alignment::default() };
    let fill = wb.styles.intern(Style { font: letters, align, ..Style::default() });
    let sheet = wb.sheet_mut(0).unwrap();
    for (col, style) in [(0, StyleId::DEFAULT), (1, plain), (2, fill)] {
        sheet.cells.set(CellRef::new(0, col), Cell { value: Value::Number(1.0), style, ..Cell::default() });
    }
    let back = read_ods(&write_ods(&wb).unwrap()).unwrap().0;
    for (col, want) in [(0, StyleId::DEFAULT), (1, plain), (2, fill)] {
        let got = back.styles.get(back.sheets[0].cell(CellRef::new(0, col)).unwrap().style);
        assert_eq!(*got, *wb.styles.get(want), "column {col}");
    }
}
