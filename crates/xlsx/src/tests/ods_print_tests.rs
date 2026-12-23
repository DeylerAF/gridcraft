//! The page setup of ODS sheets: what the writer states and the reader takes back, the hand-built
//! files the reader must take without trouble, and the page setup LibreOffice reads from a written
//! file. The LibreOffice check needs `soffice` and `GRIDCRAFT_ODS_SCRATCH` (see `ods_write_tests`).

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::{NotePrintMode, Orientation, PageOrder, PrintSettings, Sheet, Workbook};

use super::make_zip;
use super::ods_write_tests::{soffice, through_libreoffice};
use crate::{read_ods, write_ods, write_ods_report, write_xlsx};

const MIME: &[u8] = b"application/vnd.oasis.opendocument.spreadsheet";
const MANIFEST: &[u8] = br#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/></manifest:manifest>"#;
const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0""#;

/// A package whose `styles.xml` has the automatic styles `styles_auto` and the master pages `masters`,
/// and whose `content.xml` has the automatic styles `content_auto` and one sheet, `table`.
fn package(styles_auto: &str, masters: &str, content_auto: &str, table: &str) -> Vec<u8> {
    let styles = format!(
        r##"<?xml version="1.0"?><office:document-styles {NS}><office:styles/><office:automatic-styles>{styles_auto}</office:automatic-styles><office:master-styles>{masters}</office:master-styles></office:document-styles>"##
    );
    let content = format!(
        r##"<?xml version="1.0"?><office:document-content {NS}><office:automatic-styles>{content_auto}</office:automatic-styles><office:body><office:spreadsheet>{table}</office:spreadsheet></office:body></office:document-content>"##
    );
    make_zip(&[("mimetype", MIME), ("META-INF/manifest.xml", MANIFEST), ("content.xml", content.as_bytes()), ("styles.xml", styles.as_bytes())])
}

fn value(v: &str) -> String {
    format!(r#"<table:table-cell office:value-type="float" office:value="{v}"/>"#)
}

/// A workbook whose first sheet holds cells at A1 and C5 (so the sheet has columns A to C and rows 1
/// to 5) and has the print settings `print`.
fn sheet_with(print: PrintSettings) -> Workbook {
    let mut wb = Workbook::new();
    let sheet = wb.sheet_mut(0).expect("the first sheet");
    sheet.set_value(CellRef::new(0, 0), Value::Number(1.0));
    sheet.set_value(CellRef::new(4, 2), Value::Number(2.0));
    sheet.print = print;
    wb
}

/// Every setting the file can hold, set to values that are not the defaults.
fn rich_print() -> PrintSettings {
    PrintSettings {
        orientation: Orientation::Landscape,
        paper: "A4".into(),
        margins: [0.5, 0.6, 1.0, 1.1, 0.4, 0.45],
        print_area: RangeRef::parse("A1:C5"),
        title_rows: Some((0, 0)),
        title_cols: Some((0, 0)),
        scale: 85,
        gridlines: true,
        headings: true,
        center_h: true,
        header: "&LLeft &P of &N&CMiddle&RDate &D".into(),
        footer: "&CPage &P".into(),
        row_breaks: vec![5, 20],
        col_breaks: vec![3],
        different_first: true,
        first_header: "&CFirst".into(),
        first_footer: String::new(),
        different_odd_even: true,
        even_header: "&REven".into(),
        even_footer: "&C&A".into(),
        page_order: PageOrder::OverThenDown,
        first_page_number: Some(3),
        excluded: true,
        ..PrintSettings::default()
    }
}

/// The settings as they read back: each margin to a ten-thousandth of an inch, the rest exactly.
fn assert_same_print(got: &PrintSettings, want: &PrintSettings) {
    for (i, (g, w)) in got.margins.iter().zip(want.margins).enumerate() {
        assert!((g - w).abs() < 1e-4, "margin {i}: {g} is not {w}");
    }
    let mut got = got.clone();
    got.margins = want.margins;
    assert_eq!(&got, want);
}

#[test]
fn print_settings_survive_a_write_and_a_read_and_a_second_round() {
    let want = rich_print();
    let (bytes, warnings) = write_ods_report(&sheet_with(want.clone()), &|_, _| String::new()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let (back, report) = read_ods(&bytes).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_same_print(&back.sheets[0].print, &want);

    // Reading a file and writing it again keeps the margins where they were.
    let (again, _) = write_ods_report(&back, &|_, _| String::new()).unwrap();
    let (back2, _) = read_ods(&again).unwrap();
    assert_same_print(&back2.sheets[0].print, &want);
}

#[test]
fn a_new_workbook_prints_on_letter_with_the_default_margins() {
    let bytes = write_ods(&Workbook::new()).unwrap();
    let (back, _) = read_ods(&bytes).unwrap();
    assert_eq!(back.sheets[0].print.paper, "Letter");
    assert_same_print(&back.sheets[0].print, &PrintSettings::default());
}

#[test]
fn paper_names_come_back_in_either_orientation() {
    for (paper, orientation) in [("A4", Orientation::Landscape), ("Legal", Orientation::Portrait), ("A3", Orientation::Landscape)] {
        let want = PrintSettings { paper: paper.into(), orientation, ..PrintSettings::default() };
        let (bytes, _) = write_ods_report(&sheet_with(want), &|_, _| String::new()).unwrap();
        let (back, _) = read_ods(&bytes).unwrap();
        assert_eq!(back.sheets[0].print.paper, paper);
        assert_eq!(back.sheets[0].print.orientation, orientation);
    }
}

#[test]
fn a_page_size_no_paper_matches_reads_as_the_nearest_with_a_warning() {
    let layout = r##"<style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="300mm" fo:page-height="200mm" style:print-orientation="portrait"/></style:page-layout>"##;
    let masters = r##"<style:master-page style:name="Default" style:page-layout-name="pm1"/>"##;
    let table = format!(r##"<table:table table:name="S"><table:table-row>{}</table:table-row></table:table>"##, value("1"));
    let (back, report) = read_ods(&package(layout, masters, "", &table)).unwrap();
    assert!(!back.sheets[0].print.paper.is_empty());
    assert!(report.warnings.iter().any(|w| w.contains("nearest")), "{:?}", report.warnings);
}

#[test]
fn several_print_ranges_keep_the_first_and_warn() {
    let table = format!(
        r##"<table:table table:name="S" table:print-ranges="S.A1:S.B2 S.D4:S.E5"><table:table-row>{}</table:table-row></table:table>"##,
        value("1")
    );
    let (back, report) = read_ods(&package("", "", "", &table)).unwrap();
    assert_eq!(back.sheets[0].print.print_area, RangeRef::parse("A1:B2"));
    assert!(report.warnings.iter().any(|w| w.contains("several print ranges")), "{:?}", report.warnings);
}

#[test]
fn repeated_rows_not_at_the_top_stay_in_the_model_and_are_named_as_left_out() {
    let print = PrintSettings { title_rows: Some((3, 4)), ..PrintSettings::default() };
    let (bytes, warnings) = write_ods_report(&sheet_with(print), &|_, _| String::new()).unwrap();
    assert!(warnings.iter().any(|w| w.contains("do not start at the first row or column")), "{warnings:?}");
    let (back, _) = read_ods(&bytes).unwrap();
    assert_eq!(back.sheets[0].print.title_rows, None);
}

#[test]
fn page_breaks_at_zero_or_past_the_sheet_are_not_written() {
    let print = PrintSettings { row_breaks: vec![0, 5, 5, 99_999_999], col_breaks: vec![0, 2, 1_000_000], ..PrintSettings::default() };
    let (bytes, _) = write_ods_report(&sheet_with(print), &|_, _| String::new()).unwrap();
    let (back, _) = read_ods(&bytes).unwrap();
    assert_eq!(back.sheets[0].print.row_breaks, vec![5]);
    assert_eq!(back.sheets[0].print.col_breaks, vec![2]);
}

#[test]
fn ampersands_are_text_and_long_header_text_is_capped_at_the_excel_length() {
    let print = PrintSettings { header: "Tom && Jerry".into(), footer: format!("&C{}", "x".repeat(300)), ..PrintSettings::default() };
    let (bytes, _) = write_ods_report(&sheet_with(print), &|_, _| String::new()).unwrap();
    let (back, report) = read_ods(&bytes).unwrap();
    // Text with no section code is the centre section, which the file states.
    assert_eq!(back.sheets[0].print.header, "&CTom && Jerry");
    assert!(back.sheets[0].print.footer.chars().count() <= 255, "{}", back.sheets[0].print.footer.len());
    assert!(back.sheets[0].print.footer.starts_with("&Cxxx"));
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

#[test]
fn hostile_lengths_percentages_and_cyclic_text_styles_read_without_panic() {
    let styles_auto = r##"<style:style style:name="T1" style:family="text" style:parent-style-name="T2"><style:text-properties fo:font-size="NaNpt"/></style:style>
        <style:style style:name="T2" style:family="text" style:parent-style-name="T1"><style:text-properties fo:font-weight="bold"/></style:style>
        <style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="1e999in" fo:page-height="2in" fo:margin-left="-5in" fo:margin-right="NaNmm" fo:margin-top="1e999in" fo:margin-bottom="2in" style:print-orientation="landscape" style:scale-to="99999%" style:first-page-number="99999999999"/><style:header-style><style:header-footer-properties fo:min-height="-1in"/></style:header-style></style:page-layout>"##;
    let masters = r##"<style:master-page style:name="Default" style:page-layout-name="pm1"><style:header><text:p><text:span text:style-name="T1">Cycle</text:span></text:p></style:header></style:master-page>"##;
    let table = format!(r##"<table:table table:name="S"><table:table-row>{}</table:table-row></table:table>"##, value("1"));
    let (back, _) = read_ods(&package(styles_auto, masters, "", &table)).unwrap();
    let print = &back.sheets[0].print;
    assert!(print.margins.iter().all(|m| m.is_finite() && (0.0..=200.0).contains(m)), "{:?}", print.margins);
    assert_eq!(print.scale, 400);
    assert_eq!(print.first_page_number, None);
}

#[test]
fn many_page_layouts_read_in_one_pass() {
    // The most sheets one document may hold; a sheet names one master page, so each layout is its own.
    let count = 1000;
    let mut styles_auto = String::new();
    let mut masters = String::new();
    let mut tables = String::new();
    for i in 0..count {
        styles_auto.push_str(&format!(
            r##"<style:page-layout style:name="pm{i}"><style:page-layout-properties fo:page-width="8.5in" fo:page-height="11in" style:scale-to="{}%"/></style:page-layout>"##,
            10 + i % 390
        ));
        masters.push_str(&format!(r##"<style:master-page style:name="M{i}" style:page-layout-name="pm{i}"/>"##));
        tables.push_str(&format!(
            r##"<table:table table:name="S{i}" table:style-name="TB{i}"><table:table-row>{}</table:table-row></table:table>"##,
            value("1")
        ));
    }
    let content_auto: String =
        (0..count).map(|i| format!(r##"<style:style style:name="TB{i}" style:family="table" style:master-page-name="M{i}"/>"##)).collect();
    let (back, _) = read_ods(&package(&styles_auto, &masters, &content_auto, &tables)).unwrap();
    assert_eq!(back.sheets.len(), count as usize);
    assert_eq!(back.sheets[17].print.scale, 27);
}

#[test]
fn libreoffice_reads_the_print_settings_the_writer_gives_it() {
    let Some(scratch) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(PathBuf::from) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH to a directory to run the LibreOffice conversions");
        return;
    };
    if Command::new("soffice").arg("--version").output().is_err() {
        eprintln!("skipped: soffice is not on the PATH");
        return;
    }
    let _profile = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(&scratch).expect("the scratch directory");
    let want = rich_print();
    let back = through_libreoffice(&scratch, "print_settings", &sheet_with(want.clone()));
    let got = &back.sheets[0].print;
    assert_eq!(got.paper, "A4");
    assert_eq!(got.orientation, Orientation::Landscape);
    assert_eq!(got.scale, 85);
    assert_eq!(got.title_rows, Some((0, 0)));
    for (i, (g, w)) in got.margins.iter().zip(want.margins).enumerate() {
        assert!((g - w).abs() < 1e-3, "margin {i}: {g} is not {w}");
    }
}

/// A workbook with one sheet called `name`, holding a value at A1 and the print settings `print`.
fn named_sheet(name: &str, print: PrintSettings) -> Workbook {
    let mut sheet = Sheet::new(name);
    sheet.set_value(CellRef::new(0, 0), Value::Number(1.0));
    sheet.print = print;
    let mut wb = Workbook::new();
    wb.sheets.clear();
    wb.sheets.push(Arc::new(sheet));
    wb
}

/// A package with one master page `Default` on the layout `pm1`, whose header-style and footer-style
/// state the given spacing and minimum heights (inches), and whose header and footer hold `header` and
/// `footer` (the inner XML of each part). Its page has the top and bottom margins `top` and `bottom`.
fn spaced_package(top: f32, bottom: f32, header_spacing: (f32, f32), footer_spacing: (f32, f32), header: &str, footer: &str) -> Vec<u8> {
    let (h_min, h_gap) = header_spacing;
    let (f_min, f_gap) = footer_spacing;
    let layout = format!(
        r##"<style:page-layout style:name="pm1"><style:page-layout-properties fo:margin-top="{top}in" fo:margin-bottom="{bottom}in" fo:margin-left="0.7in" fo:margin-right="0.7in" style:print-orientation="portrait"/><style:header-style><style:header-footer-properties fo:min-height="{h_min}in" fo:margin-bottom="{h_gap}in"/></style:header-style><style:footer-style><style:header-footer-properties fo:min-height="{f_min}in" fo:margin-top="{f_gap}in"/></style:footer-style></style:page-layout>"##
    );
    let masters = format!(
        r##"<style:master-page style:name="Default" style:page-layout-name="pm1"><style:header>{header}</style:header><style:footer>{footer}</style:footer></style:master-page>"##
    );
    let table = format!(r##"<table:table table:name="S"><table:table-row>{}</table:table-row></table:table>"##, value("1"));
    package(&layout, &masters, "", &table)
}

/// The text of one header or footer part, as LibreOffice's own part with its text in the centre.
fn centred(text: &str) -> String {
    format!("<style:region-center><text:p>{text}</text:p></style:region-center>")
}

#[test]
fn a_print_area_on_a_sheet_whose_name_has_a_space_reads_back() {
    let print = PrintSettings { print_area: RangeRef::parse("A1:B2"), ..PrintSettings::default() };
    let (bytes, warnings) = write_ods_report(&named_sheet("My Sheet", print), &|_, _| String::new()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let (back, report) = read_ods(&bytes).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(back.sheets[0].name, "My Sheet");
    assert_eq!(back.sheets[0].print.print_area, RangeRef::parse("A1:B2"));
}

#[test]
fn print_ranges_written_the_way_libreoffice_writes_them_keep_their_spaces_and_apostrophes() {
    // LibreOffice writes the quotes of a sheet name as `&apos;` in the attribute, which reads back as `'`.
    let table = r##"<table:table table:name="My Sheet" table:print-ranges="&apos;My Sheet&apos;.A1:&apos;My Sheet&apos;.B2"><table:table-row><table:table-cell office:value-type="float" office:value="1"/></table:table-row></table:table>"##;
    let (back, report) = read_ods(&package("", "", "", table)).unwrap();
    assert_eq!(back.sheets[0].print.print_area, RangeRef::parse("A1:B2"));
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);

    let apostrophe = r##"<table:table table:name="It's" table:print-ranges="&apos;It&apos;&apos;s&apos;.C3:&apos;It&apos;&apos;s&apos;.D4 &apos;It&apos;&apos;s&apos;.A1:&apos;It&apos;&apos;s&apos;.B2"><table:table-row><table:table-cell office:value-type="float" office:value="1"/></table:table-row></table:table>"##;
    let (back, report) = read_ods(&package("", "", "", apostrophe)).unwrap();
    assert_eq!(back.sheets[0].print.print_area, RangeRef::parse("C3:D4"));
    assert!(report.warnings.iter().any(|w| w.contains("several print ranges")), "{:?}", report.warnings);
}

#[test]
fn libreoffice_keeps_a_print_area_on_a_sheet_whose_name_has_a_space() {
    // Its own folder, so its LibreOffice profile is its own: tests run in parallel and two LibreOffice
    // runs cannot share a profile.
    let Some(scratch) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(|d| PathBuf::from(d).join("print-area-space")) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH to a directory to run the LibreOffice conversions");
        return;
    };
    if Command::new("soffice").arg("--version").output().is_err() {
        eprintln!("skipped: soffice is not on the PATH");
        return;
    }
    let _profile = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(&scratch).expect("the scratch directory");
    let print = PrintSettings { print_area: RangeRef::parse("A1:B2"), ..PrintSettings::default() };
    let xlsx = write_xlsx(&named_sheet("My Sheet", print)).expect("the xlsx is written");
    let path = scratch.join("print_area_space.xlsx");
    fs::write(&path, xlsx).expect("the scratch file is written");
    let ods = soffice(&scratch, "ods", &path).expect("soffice converts the xlsx to ods");
    let (back, _) = read_ods(&fs::read(&ods).expect("the ods")).expect("the ods reads");
    assert_eq!(back.sheets[0].print.print_area, RangeRef::parse("A1:B2"));
}

#[test]
fn header_fonts_come_back_through_a_write_and_a_read_and_a_second_round() {
    let header = "&\"Arial,Bold\"&12Title &\"Verdana\"&I&U&K1A2B3CItalic";
    let print = PrintSettings { header: header.into(), footer: "&\"Courier New\"&10Page &P".into(), ..PrintSettings::default() };
    let (first, report) = read_ods(&write_ods(&sheet_with(print)).unwrap()).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let text = first.sheets[0].print.header.clone();
    for code in ["&\"Arial\"", "&12", "&B", "&\"Verdana\"", "&I", "&U", "&K1A2B3C", "Title ", "Italic"] {
        assert!(text.contains(code), "{code} is not in {text:?}");
    }
    assert!(first.sheets[0].print.footer.contains("&\"Courier New\"&10"), "{:?}", first.sheets[0].print.footer);
    // Written and read again, the codes are the same: nothing is lost or moved.
    let (second, _) = read_ods(&write_ods(&first).unwrap()).unwrap();
    assert_eq!(second.sheets[0].print.header, text);
    assert_eq!(second.sheets[0].print.footer, first.sheets[0].print.footer);
}

#[test]
fn a_header_font_size_followed_by_a_digit_is_left_out_with_a_warning() {
    // A 14 pt span whose text starts with a digit: Excel's size code has no end, so `&141st` would be
    // read as 141 pt. The size is left out and named.
    let styles = r##"<style:style style:name="T1" style:family="text"><style:text-properties fo:font-size="14pt"/></style:style>"##;
    let header = r##"<style:region-center><text:p><text:span text:style-name="T1">1st Quarter</text:span> sales</text:p></style:region-center>"##;
    let masters = format!(
        r##"<style:master-page style:name="Default" style:page-layout-name="pm1"><style:header>{header}</style:header></style:master-page>"##
    );
    let layout = r##"<style:page-layout style:name="pm1"/>"##;
    let table = format!(r##"<table:table table:name="S"><table:table-row>{}</table:table-row></table:table>"##, value("1"));
    let (back, report) = read_ods(&package(&format!("{styles}{layout}"), &masters, "", &table)).unwrap();
    assert_eq!(back.sheets[0].print.header, "&C1st Quarter sales");
    assert!(report.warnings.iter().any(|w| w.contains("font size")), "{:?}", report.warnings);
    // The file it writes reads back the same text.
    let (again, _) = read_ods(&write_ods(&back).unwrap()).unwrap();
    assert_eq!(again.sheets[0].print.header, "&C1st Quarter sales");
}

#[test]
fn the_margins_follow_the_header_and_footer_spacing_as_libreoffice_reads_them() {
    // Each case is a file's page margins as LibreOffice's own XLSX export gives them when it reads
    // the file (measured on this build with hand-made files). A part adds its spacing (the bottom
    // margin of the header style, the top margin of the footer style) and one line of text when it has
    // text. Its minimum height does not move the body.
    const LINE: f32 = 0.1389;
    // (header text?, header (minimum, spacing), footer text?, footer (minimum, spacing), top, bottom)
    let cases: [(bool, (f32, f32), bool, (f32, f32), f32, f32); 7] = [
        (true, (0.2, 0.1), false, (0.2, 0.1), 0.8 + 0.1 + LINE, 0.8 + 0.1),
        (true, (1.0, 1.0), false, (0.2, 0.1), 0.8 + 1.0 + LINE, 0.8 + 0.1),
        (true, (1.0, 0.0), false, (0.2, 0.1), 0.8 + LINE, 0.8 + 0.1),
        (false, (1.0, 0.0), false, (0.2, 0.1), 0.8, 0.8 + 0.1),
        (false, (0.2, 0.1), true, (0.2, 0.1), 0.8 + 0.1, 0.8 + 0.1 + LINE),
        (false, (0.2, 0.1), true, (1.0, 1.0), 0.8 + 0.1, 0.8 + 1.0 + LINE),
        (false, (0.2, 0.1), false, (1.0, 1.0), 0.8 + 0.1, 0.8 + 1.0),
    ];
    for (i, (has_header, header_spacing, has_footer, footer_spacing, top, bottom)) in cases.into_iter().enumerate() {
        let header = if has_header { centred("Header") } else { String::new() };
        let footer = if has_footer { centred("Footer") } else { String::new() };
        let (back, _) = read_ods(&spaced_package(0.8, 0.8, header_spacing, footer_spacing, &header, &footer)).unwrap();
        let m = back.sheets[0].print.margins;
        assert!((m[2] - top).abs() < 1e-3, "case {i}: top {} is not {top}", m[2]);
        assert!((m[3] - bottom).abs() < 1e-3, "case {i}: bottom {} is not {bottom}", m[3]);
    }
}

#[test]
fn a_default_workbook_keeps_its_margins_through_repeated_saves_with_empty_and_texted_parts() {
    for (header, footer) in [("", ""), ("Head", ""), ("", "Foot"), ("Head", "Foot")] {
        let print = PrintSettings { header: header.into(), footer: footer.into(), ..PrintSettings::default() };
        let mut wb = named_sheet("S", print);
        let mut first = None;
        for _ in 0..3 {
            let (back, _) = read_ods(&write_ods(&wb).unwrap()).unwrap();
            let margins = back.sheets[0].print.margins;
            match first {
                None => first = Some(margins),
                Some(m) => assert_eq!(m, margins, "header {header:?} footer {footer:?}"),
            }
            wb = back;
        }
        let m = first.unwrap();
        assert!((m[2] - 0.75).abs() < 1e-3 && (m[3] - 0.75).abs() < 1e-3, "{header:?} {footer:?}: {m:?}");
    }
}

#[test]
fn a_header_distance_larger_than_the_top_margin_is_named() {
    // The file's top margin is the header distance (ODF has no body above its header), so the body moves.
    let print = PrintSettings { margins: [0.7, 0.7, 0.4, 0.75, 0.5, 0.3], ..PrintSettings::default() };
    let (bytes, warnings) = write_ods_report(&named_sheet("S", print), &|_, _| String::new()).unwrap();
    assert!(warnings.iter().any(|w| w.contains("header distance larger than the top margin")), "{warnings:?}");
    let (back, _) = read_ods(&bytes).unwrap();
    assert!((back.sheets[0].print.margins[2] - 0.5).abs() < 1e-3, "{:?}", back.sheets[0].print.margins);
}

#[test]
fn libreoffice_reads_the_margins_of_empty_and_texted_parts_as_the_writer_gives_them() {
    // Its own folder, for its own LibreOffice profile (see the print-area test above).
    let Some(scratch) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(|d| PathBuf::from(d).join("margins")) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH to a directory to run the LibreOffice conversions");
        return;
    };
    if Command::new("soffice").arg("--version").output().is_err() {
        eprintln!("skipped: soffice is not on the PATH");
        return;
    }
    let _profile = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(&scratch).expect("the scratch directory");
    for (name, header, footer) in [("empty", "", ""), ("header_text", "Head", ""), ("footer_text", "", "Foot"), ("both", "Head", "Foot")] {
        let want = PrintSettings { header: header.into(), footer: footer.into(), ..PrintSettings::default() };
        let back = through_libreoffice(&scratch, &format!("margins_{name}"), &named_sheet("S", want.clone()));
        let got = &back.sheets[0].print;
        for (i, (g, w)) in got.margins.iter().zip(want.margins).enumerate() {
            assert!((g - w).abs() < 1e-3, "{name}: margin {i} is {g}, not {w}");
        }
    }
}

#[test]
fn fit_to_centring_and_the_first_page_footer_read_back() {
    // The options the round trip above leaves out: a fit to pages, vertical centring, a footer of
    // the first page and the annotations printed where they are shown.
    let want = PrintSettings {
        fit_to: Some((1, 0)),
        center_v: true,
        first_footer: "&CFirst page".into(),
        different_first: true,
        note_print_mode: Some(NotePrintMode::AsDisplayed),
        ..PrintSettings::default()
    };
    let (bytes, warnings) = write_ods_report(&sheet_with(want.clone()), &|_, _| String::new()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let (back, report) = read_ods(&bytes).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_same_print(&back.sheets[0].print, &want);
}

#[test]
fn libreoffice_reads_the_top_margin_of_an_even_page_header_as_the_writer_gives_it() {
    // Only the even pages have a header: its line counts for the top margin, as the reader assumes.
    let Some(scratch) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(|d| PathBuf::from(d).join("even-header")) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH to a directory to run the LibreOffice conversions");
        return;
    };
    if Command::new("soffice").arg("--version").output().is_err() {
        eprintln!("skipped: soffice is not on the PATH");
        return;
    }
    let _profile = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(&scratch).expect("the scratch directory");
    let want = PrintSettings { different_odd_even: true, even_header: "&CEven".into(), ..PrintSettings::default() };
    let back = through_libreoffice(&scratch, "even_header", &named_sheet("S", want.clone()));
    let top = back.sheets[0].print.margins[2];
    assert!((top - want.margins[2]).abs() < 1e-3, "LibreOffice reads the top margin as {top}, not {}", want.margins[2]);
}

#[test]
fn a_two_row_print_title_reads_back_as_one_block() {
    // The writer puts both title rows in one header group; they read back as one block of two rows.
    let print = PrintSettings { title_rows: Some((0, 1)), ..PrintSettings::default() };
    let (bytes, warnings) = write_ods_report(&sheet_with(print), &|_, _| String::new()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let (back, report) = read_ods(&bytes).unwrap();
    assert_eq!(back.sheets[0].print.title_rows, Some((0, 1)));
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}
