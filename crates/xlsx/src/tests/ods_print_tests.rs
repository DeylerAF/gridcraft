//! The page setup of ODS sheets: what the writer states and the reader takes back, the hand-built
//! files the reader must take without trouble, and the page setup LibreOffice reads from a written
//! file. The LibreOffice check needs `soffice` and `GRIDCRAFT_ODS_SCRATCH` (see `ods_write_tests`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::{NotePrintMode, Orientation, PageOrder, PrintSettings, Sheet, Workbook};

use super::make_zip;
use super::ods_write_tests::{soffice, through_libreoffice};
use crate::{read_ods, read_xlsx, write_ods, write_ods_report, write_xlsx};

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
fn ampersands_are_text_and_a_long_header_comes_back_whole() {
    // ODF holds a header of any length, so a 300-character footer is kept in full and nothing is named.
    let footer = format!("&C{}", "x".repeat(300));
    let print = PrintSettings { header: "Tom && Jerry".into(), footer: footer.clone(), ..PrintSettings::default() };
    let (bytes, _) = write_ods_report(&sheet_with(print), &|_, _| String::new()).unwrap();
    let (back, report) = read_ods(&bytes).unwrap();
    // Text with no section code is the centre section, which the file states.
    assert_eq!(back.sheets[0].print.header, "&CTom && Jerry");
    assert_eq!(back.sheets[0].print.footer, footer);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

#[test]
fn a_header_longer_than_the_cell_limit_is_cut_and_named() {
    // A part from a file is held to the length a cell's text may have; the cut is named.
    let long = centred(&"y".repeat(40_000));
    let (back, report) = read_ods(&spaced_package(0.8, 0.8, (0.2, 0.1), (0.2, 0.1), &long, "")).unwrap();
    let header = &back.sheets[0].print.header;
    assert_eq!(header.chars().count(), 32_767, "the cut is at the cell limit");
    assert!(report.warnings.iter().any(|w| w.contains("longer than 32767 characters")), "{:?}", report.warnings);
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
    // The top and bottom margins are measured in what it prints (see `printed_margins`): its workbooks count the size of the
    // letters of a header where the paper has the height of the line.
    for i in [0, 1, 4, 5] {
        assert!((got.margins[i] - want.margins[i]).abs() < 1e-3, "margin {i}: {} is not {}", got.margins[i], want.margins[i]);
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

/// A folder for the files LibreOffice prints in the test `name`, or none when it cannot print here.
fn printing(name: &str) -> Option<PathBuf> {
    let Some(scratch) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(|d| PathBuf::from(d).join(name)) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH to a directory to run the LibreOffice conversions");
        return None;
    };
    if ["soffice", "pdftotext"].iter().any(|program| Command::new(program).arg("--version").output().is_err()) {
        eprintln!("skipped: soffice or pdftotext is not on the PATH");
        return None;
    }
    let _ = fs::remove_dir_all(&scratch);
    fs::create_dir_all(&scratch).expect("the scratch directory");
    Some(scratch)
}

/// A page to be measured: its name, and its file, with the body in the middle of its height or not.
type Printed<'a> = (&'a str, &'a dyn Fn(bool) -> Vec<u8>);

/// Makes a package with one page, centred or not.
type PageOf<'a> = Box<dyn Fn(bool) -> Vec<u8> + 'a>;

/// The top and the bottom margin of the body in what LibreOffice prints of each page, in inches. Each page has the value 1
/// in its first cell and nothing else, which stands below the top margin, and halfway between the two when the body is
/// centred. The `plain` page, without header and footer and with margins of an inch, says where the cell stands in its row.
fn printed_margins(scratch: &Path, plain: &dyn Fn(bool) -> Vec<u8>, pages: &[Printed<'_>]) -> Vec<(f32, f32)> {
    let mut files = Vec::new();
    for (name, page) in std::iter::once(&("plain", plain)).chain(pages) {
        for centred in [false, true] {
            let file = scratch.join(format!("{name}-{centred}.ods"));
            fs::write(&file, page(centred)).expect("the scratch file is written");
            files.push(file);
        }
    }
    let profile = std::env::var_os("GRIDCRAFT_ODS_PROFILE").map(PathBuf::from).unwrap_or_else(|| scratch.join("profile"));
    let mut print = Command::new("soffice");
    print.arg(format!("-env:UserInstallation=file://{}", profile.display())).args(["--headless", "--convert-to", "pdf", "--outdir"]);
    assert!(print.arg(scratch).args(&files).status().expect("soffice runs").success(), "soffice prints the files");
    let places: Vec<f32> = files.iter().map(|file| place_of_one(&file.with_extension("pdf"))).collect();
    let (top, middle) = (places[0], places[1]);
    places[2..].chunks(2).map(|at| (1.0 + (at[0] - top), 1.0 + (at[0] - top) - 2.0 * (at[1] - middle))).collect()
}

/// How far from the top of the first page the word `1` is, in inches.
fn place_of_one(pdf: &Path) -> f32 {
    let out = Command::new("pdftotext").args(["-f", "1", "-l", "1", "-bbox"]).arg(pdf).arg("-").output().expect("pdftotext runs");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let word = text.lines().find(|line| line.contains(">1</word>")).unwrap_or_else(|| panic!("no cell on {}", pdf.display()));
    let place = word.split("yMin=\"").nth(1).and_then(|rest| rest.split('"').next()).and_then(|v| v.parse::<f32>().ok());
    place.expect("the place of the word") / 72.0
}

/// How exactly a page is measured: LibreOffice rounds what it places to a twentieth of a point, and more than once.
const PRINTED: f32 = 0.006;

/// The file of a sheet with the value 1 and the print settings `print`, with its body centred or not.
fn page_of(print: &PrintSettings, centred: bool) -> Vec<u8> {
    write_ods(&named_sheet("S", PrintSettings { center_v: centred, ..print.clone() })).expect("written")
}

/// The page of [`printed_margins`] that all the others are measured from.
fn plain_page(centred: bool) -> Vec<u8> {
    page_of(&PrintSettings { margins: [0.7, 0.7, 1.0, 1.0, 0.3, 0.3], ..PrintSettings::default() }, centred)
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
fn the_margins_follow_the_header_and_footer_as_libreoffice_prints_them() {
    // A header takes the height it has at least, or its line of text and the space below it when they need more, whether it
    // has text or not. (Measured in what LibreOffice prints, see `libreoffice_prints_the_body_where_the_reader_puts_it`.)
    const LINE: f32 = 11.17 / 72.0;
    // (header text?, header (minimum, spacing), footer text?, footer (minimum, spacing), top, bottom)
    type Case = (bool, (f32, f32), bool, (f32, f32), f32, f32);
    let cases: [Case; 6] = [
        (true, (0.2, 0.1), false, (0.2, 0.1), 0.8 + 0.1 + LINE, 0.8 + 0.1 + LINE),
        (true, (1.0, 1.0), false, (0.2953, 0.0984), 0.8 + 1.0 + LINE, 0.8 + 0.2953),
        (true, (1.0, 0.0), false, (0.2, 0.0), 0.8 + 1.0, 0.8 + 0.2),
        (false, (0.0, 0.0), true, (0.0, 0.1), 0.8 + LINE, 0.8 + 0.1 + LINE),
        (false, (0.45, 0.0), true, (1.0, 1.0), 0.8 + 0.45, 0.8 + 1.0 + LINE),
        (false, (0.1, 0.0), false, (1.0, 0.5), 0.8 + LINE, 0.8 + 1.0),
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
fn margins_a_page_does_not_state_are_the_two_centimetres_of_libreoffice() {
    let margins = |layout: &str, masters: &str| {
        let table = format!(r##"<table:table table:name="S"><table:table-row>{}</table:table-row></table:table>"##, value("1"));
        read_ods(&package(layout, masters, "", &table)).unwrap().0.sheets[0].print.margins
    };
    const USUAL: f32 = 2.0 / 2.54;
    let master = r##"<style:master-page style:name="Default" style:page-layout-name="pm1"/>"##;
    let layout = |props: &str| format!(r##"<style:page-layout style:name="pm1"><style:page-layout-properties {props}/></style:page-layout>"##);
    for got in [margins("", ""), margins("", master), margins(&layout(""), master)] {
        assert!(got[..4].iter().all(|m| (m - USUAL).abs() < 1e-4), "{got:?}");
    }
    let got = margins(&layout(r##"fo:margin="1in" fo:margin-left="0.5in""##), master);
    assert_eq!(got[..4], [0.5, 1.0, 1.0, 1.0], "one margin for all the sides, and one of its own");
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
    // The body of an OpenDocument page starts under its header, so a header that asked to start lower
    // than the body starts where the body was to, and the body after its line of 11 points.
    let print = PrintSettings { margins: [0.7, 0.7, 0.4, 0.75, 0.5, 0.3], header: "&CTitle".into(), ..PrintSettings::default() };
    let (bytes, warnings) = write_ods_report(&named_sheet("S", print), &|_, _| String::new()).unwrap();
    assert!(warnings.iter().any(|w| w.contains("header distance larger than the top margin")), "{warnings:?}");
    let margins = read_ods(&bytes).unwrap().0.sheets[0].print.margins;
    assert!((margins[4] - 0.4).abs() < 1e-3 && (margins[2] - 0.4 - 11.0 * 1.117 / 72.0).abs() < 1e-3, "{margins:?}");
}

#[test]
fn libreoffice_prints_the_body_where_the_workbook_has_its_margins() {
    let Some(scratch) = printing("printed-margins") else { return };
    let _profile = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    let usual = PrintSettings::default();
    let with = |header: &str, footer: &str| PrintSettings { header: header.into(), footer: footer.into(), ..usual.clone() };
    let wants = [
        ("empty", with("", "")),
        ("header", with("Head", "")),
        ("footer", with("", "Foot")),
        ("both", with("Head", "Foot")),
        ("two_lines", with("Line one\nLine two", "Foot one\nFoot two")),
        ("sized", with("&14A\n", "&20Big")),
        ("regions", with("&LLeft one\nLeft two&CMiddle&RRight", "")),
        ("even", PrintSettings { different_odd_even: true, even_header: "&CEven".into(), ..usual.clone() }),
        ("first_empty", PrintSettings { different_first: true, header: "Line one\nLine two".into(), ..usual.clone() }),
        ("leading_empty", with("\nHead", "Foot\n")),
        ("wide", PrintSettings { margins: [0.5, 0.5, 1.5, 1.25, 0.5, 0.25], header: "Head".into(), ..usual.clone() }),
        ("narrow", PrintSettings { margins: [0.5, 0.5, 0.3, 0.25, 0.3, 0.3], ..usual.clone() }),
    ];
    let pages: Vec<(&str, PageOf<'_>)> = wants.iter().map(|(name, want)| (*name, Box::new(|centred| page_of(want, centred)) as PageOf<'_>)).collect();
    let printed: Vec<Printed<'_>> = pages.iter().map(|(name, page)| (*name, page.as_ref())).collect();
    for ((name, want), (top, bottom)) in wants.iter().zip(printed_margins(&scratch, &plain_page, &printed)) {
        assert!((top - want.margins[2]).abs() < PRINTED, "{name}: the body starts at {top}, not at {}", want.margins[2]);
        assert!((bottom - want.margins[3]).abs() < PRINTED, "{name}: the body ends at {bottom}, not at {}", want.margins[3]);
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

/// The automatic text style `T{pt}` of a run `pt` points high.
fn sized(pt: u32) -> String {
    format!(r##"<style:style style:name="T{pt}" style:family="text"><style:text-properties fo:font-size="{pt}pt"/></style:style>"##)
}

/// A paragraph of `text` in the default size.
fn para(text: &str) -> String {
    format!("<text:p>{text}</text:p>")
}

/// An empty paragraph.
const EMPTY: &str = "<text:p/>";

/// A paragraph of `text` in a run `pt` points high.
fn sized_para(pt: u32, text: &str) -> String {
    format!(r##"<text:p><text:span text:style-name="T{pt}">{text}</text:span></text:p>"##)
}

/// The inner XML of a header or footer element with its paragraphs in the centre region.
fn centre(paragraphs: &str) -> String {
    format!("<style:region-center>{paragraphs}</style:region-center>")
}

/// A file whose one master page `Default` (layout `pm1`) has the top and bottom margins `edge` in inches, the least
/// height of its header and the space below it, the same of its footer (`header`, `footer`, inches), and the children
/// `children`: the header, the footer and their variants. The body is in the middle of its height when `centred`.
fn master_package(styles_auto: &str, edge: f32, header: (f32, f32), footer: (f32, f32), children: &str, centred: bool) -> Vec<u8> {
    let centring = if centred { r##" style:table-centering="vertical""## } else { "" };
    let ((h_min, h_gap), (f_min, f_gap)) = (header, footer);
    let layout = format!(
        r##"<style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="8.5in" fo:page-height="11in" fo:margin-top="{edge}in" fo:margin-bottom="{edge}in" fo:margin-left="0.7in" fo:margin-right="0.7in" style:print-orientation="portrait"{centring}/><style:header-style><style:header-footer-properties fo:min-height="{h_min}in" fo:margin-bottom="{h_gap}in"/></style:header-style><style:footer-style><style:header-footer-properties fo:min-height="{f_min}in" fo:margin-top="{f_gap}in"/></style:footer-style></style:page-layout>"##
    );
    let hidden = |tag: &str| if children.contains(&format!("<{tag}>")) { String::new() } else { format!(r##"<{tag} style:display="false"/>"##) };
    let masters = format!(
        r##"<style:master-page style:name="Default" style:page-layout-name="pm1">{}{}{children}</style:master-page>"##,
        hidden("style:header"),
        hidden("style:footer")
    );
    let table = format!(r##"<table:table table:name="S"><table:table-row>{}</table:table-row></table:table>"##, value("1"));
    package(&format!("{styles_auto}{layout}"), &masters, "", &table)
}

/// Headers and footers of several paragraphs, by name: the children of their master page, and the sizes their lines add up
/// to in the header and in the footer, in points. A line is 1.117 times as tall as its letters. An empty paragraph is one of
/// 10 points, the size of a file that states none, and so is a region without any: the least a header or footer takes. The
/// tallest region counts, and the tallest of the parts in use.
fn parts_of_several_lines() -> Vec<(&'static str, String, f32, f32)> {
    let mixed = r##"<text:p><text:span text:style-name="T10">small </text:span><text:span text:style-name="T20">BIG</text:span></text:p>"##;
    let left = |paragraphs: &str| format!("<style:region-left>{paragraphs}</style:region-left>");
    let part = |tag: &str, inner: String| format!("<style:{tag}>{inner}</style:{tag}>");
    let header = |inner: String| part("header", inner);
    let (a, ab, abcd) = (para("a"), para("a") + &para("b"), para("a") + &para("b") + &para("c") + &para("d"));
    vec![
        ("two", header(ab.clone()), 20.0, 0.0),
        ("three", header(format!("{ab}{}", para("c"))), 30.0, 0.0),
        ("big", header(sized_para(20, "Big")), 20.0, 0.0),
        ("big_big", header(sized_para(20, "Big") + &sized_para(20, "Bigger")), 40.0, 0.0),
        ("empty_first", header(format!("{EMPTY}{}", para("Body"))), 20.0, 0.0),
        ("empty_last", header(format!("{}{EMPTY}", para("Body"))), 20.0, 0.0),
        ("empty", header(EMPTY.into()), 10.0, 0.0),
        ("big_empty", header(format!("{}{EMPTY}", sized_para(20, "Big"))), 30.0, 0.0),
        ("around", header(format!("{EMPTY}{}{EMPTY}", sized_para(20, "Big"))), 40.0, 0.0),
        ("small", header(sized_para(8, "small")), 10.0, 0.0),
        ("small_small", header(sized_para(8, "small") + &sized_para(8, "small")), 16.0, 0.0),
        ("mixed", header(mixed.into()), 20.0, 0.0),
        ("regions", header(left(&ab) + &centre(&para("c"))), 20.0, 0.0),
        ("empty_region", header(left(&format!("{EMPTY}{EMPTY}{EMPTY}")) + &centre(&a)), 30.0, 0.0),
        ("footer", part("footer", format!("{EMPTY}{}", sized_para(20, "F2"))), 0.0, 30.0),
        ("both", header(centre(&a)) + &part("footer", ab), 10.0, 20.0),
        ("even", header(centre(&a)) + &part("header-left", centre(&abcd)), 40.0, 0.0),
        ("even_empty", header(centre(&abcd)) + &part("header-left", centre(EMPTY)), 40.0, 0.0),
        ("first", header(centre(&a)) + &part("header-first", centre(&abcd)), 40.0, 0.0),
        ("footer_first", header(centre(EMPTY)) + &part("footer", centre(&a)) + &part("footer-first", centre(&abcd)), 10.0, 40.0),
    ]
}

#[test]
fn a_header_or_footer_is_as_tall_as_the_lines_of_its_tallest_region() {
    let styles = format!("{}{}{}", sized(8), sized(10), sized(20));
    for (name, children, header, footer) in parts_of_several_lines() {
        let (back, _) = read_ods(&master_package(&styles, 1.0, (0.0, 0.0), (0.0, 0.0), &children, false)).unwrap();
        let m = back.sheets[0].print.margins;
        for (got, lines) in [(m[2], header), (m[3], footer)] {
            let want = 1.0 + lines * 1.117 / 72.0;
            assert!((got - want).abs() < 1e-3, "{name}: {got} is not {want}");
        }
    }
}

#[test]
fn libreoffice_prints_the_body_where_the_reader_puts_it() {
    let Some(scratch) = printing("read-margins") else { return };
    let _profile = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    let styles = format!("{}{}{}", sized(8), sized(10), sized(20));
    let page = |header: (f32, f32), footer: (f32, f32), children: String| {
        let styles = styles.clone();
        Box::new(move |centred: bool| master_package(&styles, 1.0, header, footer, &children, centred)) as PageOf<'static>
    };
    let mut pages: Vec<(&str, PageOf<'static>)> =
        parts_of_several_lines().into_iter().map(|(name, children, ..)| (name, page((0.0, 0.0), (0.0, 0.0), children))).collect();
    let both = |header: &str, footer: &str| format!("<style:header>{header}</style:header><style:footer>{footer}</style:footer>");
    pages.push(("usual", page((0.2953, 0.0984), (0.2953, 0.0984), both(&para("a"), &para("b")))));
    pages.push(("spaced", page((0.1, 0.5), (0.0, 0.25), both(&para("a"), EMPTY))));
    pages.push(("high", page((1.0, 0.1), (0.75, 0.0), both(EMPTY, &para("b")))));
    let printed: Vec<Printed<'_>> = pages.iter().map(|(name, page)| (*name, page.as_ref())).collect();
    let plain = page((0.0, 0.0), (0.0, 0.0), String::new());
    for ((name, page), (top, bottom)) in pages.iter().zip(printed_margins(&scratch, plain.as_ref(), &printed)) {
        let read = read_ods(&page(false)).unwrap().0.sheets[0].print.margins;
        assert!((top - read[2]).abs() < PRINTED, "{name}: the body starts at {top}, and the reader has it at {}", read[2]);
        assert!((bottom - read[3]).abs() < PRINTED, "{name}: the body ends at {bottom}, and the reader has it at {}", read[3]);
    }
}

#[test]
fn a_leading_empty_paragraph_is_kept_and_keeps_its_line() {
    // The empty first line of a header is as tall as the one after it. The reader keeps the paragraph, so the file reads
    // back the same text and margin.
    let styles = sized(10);
    let children = format!("<style:header>{}</style:header>", centre(&format!("{EMPTY}{}", para("Body"))));
    let bytes = master_package(&styles, 1.0, (0.0, 0.0), (0.0, 0.0), &children, false);
    let (back, report) = read_ods(&bytes).unwrap();
    assert_eq!(back.sheets[0].print.header, "&C\nBody");
    assert!((back.sheets[0].print.margins[2] - (1.0 + 20.0 * 1.117 / 72.0)).abs() < 1e-3, "{:?}", back.sheets[0].print.margins);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let (again, _) = read_ods(&write_ods(&back).unwrap()).unwrap();
    assert_eq!(again.sheets[0].print.header, "&C\nBody");
    assert_same_margins(&again.sheets[0].print.margins, &back.sheets[0].print.margins);
}

#[test]
fn a_trailing_empty_paragraph_is_kept_and_keeps_its_line() {
    // A text ending in a line feed ends in an empty paragraph, which reads back as that line feed.
    let print = PrintSettings { header: "Body\n".into(), ..PrintSettings::default() };
    let (bytes, warnings) = write_ods_report(&named_sheet("S", print), &|_, _| String::new()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let (back, _) = read_ods(&bytes).unwrap();
    assert_eq!(back.sheets[0].print.header, "&CBody\n");
    // Two lines of the default font fit the default header area (0.45 in), so the top margin stays.
    assert!((back.sheets[0].print.margins[2] - 0.75).abs() < 1e-3, "{:?}", back.sheets[0].print.margins);
}

/// The margins of two sheets agree to a ten-thousandth of an inch.
fn assert_same_margins(got: &[f32; 6], want: &[f32; 6]) {
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        assert!((g - w).abs() < 1e-4, "margin {i}: {g} is not {w}");
    }
}

#[test]
fn a_multi_line_header_keeps_its_margins_through_repeated_saves() {
    for (header, footer) in [("Line one\nLine two", "Foot one\nFoot two"), ("\nHead", "Foot\n\n"), ("&20Big\nLittle", "&14F1\n&8F2")] {
        let print = PrintSettings { header: header.into(), footer: footer.into(), ..PrintSettings::default() };
        let mut wb = named_sheet("S", print);
        let mut first: Option<(String, String, [f32; 6])> = None;
        for round in 0..3 {
            let (back, _) = read_ods(&write_ods(&wb).unwrap()).unwrap();
            let p = &back.sheets[0].print;
            let now = (p.header.clone(), p.footer.clone(), p.margins);
            match &first {
                None => first = Some(now),
                Some(f) => {
                    assert_eq!((&f.0, &f.1), (&now.0, &now.1), "round {round}: the text moved");
                    assert_same_margins(&now.2, &f.2);
                }
            }
            wb = back;
        }
    }
}

#[test]
fn a_double_underline_is_kept_apart_from_a_single_one() {
    // Excel's `&E` is the double underline and `&U` the single one. A run with both is double, the one
    // underline the file holds, so `&U&EU` comes back as the double one.
    for (header, double) in [("&EU", true), ("&UU", false), ("&U&EU", true)] {
        let print = PrintSettings { header: header.into(), ..PrintSettings::default() };
        let (bytes, _) = write_ods_report(&named_sheet("S", print), &|_, _| String::new()).unwrap();
        let (back, report) = read_ods(&bytes).unwrap();
        // The reader also states the font and size, so the check looks at the underline codes only.
        let text = back.sheets[0].print.header.clone();
        assert_eq!(text.contains("&E"), double, "{header}: {text}");
        assert_eq!(text.contains("&U"), !double, "{header}: {text}");
        assert!(text.ends_with('U'), "{header}: {text}");
        assert!(report.warnings.is_empty(), "{header}: {:?}", report.warnings);
    }
}

#[test]
fn a_libreoffice_double_underline_reads_as_the_double_code() {
    // LibreOffice writes a double line as a solid style with the type `double`.
    let styles = r##"<style:style style:name="T1" style:family="text"><style:text-properties style:text-underline-style="solid" style:text-underline-type="double"/></style:style>"##;
    let header = centre(r##"<text:p><text:span text:style-name="T1">Total</text:span></text:p>"##);
    let (back, _) = read_ods(&master_package(styles, 1.0, (0.0, 0.0), (0.0, 0.0), &format!("<style:header>{header}</style:header>"), false)).unwrap();
    assert_eq!(back.sheets[0].print.header, "&C&ETotal");
}

#[test]
fn a_percentage_scale_beside_a_fit_is_named_and_the_fit_is_kept() {
    let want = PrintSettings { scale: 85, fit_to: Some((1, 1)), ..PrintSettings::default() };
    let (bytes, warnings) = write_ods_report(&named_sheet("S", want), &|_, _| String::new()).unwrap();
    assert!(warnings.iter().any(|w| w.contains("percentage scale beside a fit to pages")), "{warnings:?}");
    let (back, _) = read_ods(&bytes).unwrap();
    assert_eq!(back.sheets[0].print.fit_to, Some((1, 1)));
}

#[test]
fn a_fit_with_no_page_count_is_named() {
    let want = PrintSettings { fit_to: Some((0, 0)), ..PrintSettings::default() };
    let (_, warnings) = write_ods_report(&named_sheet("S", want), &|_, _| String::new()).unwrap();
    assert!(warnings.iter().any(|w| w.contains("a fit to pages with no number of pages")), "{warnings:?}");
}

#[test]
fn a_scale_outside_the_range_is_written_at_the_limit_and_named() {
    let want = PrintSettings { scale: 1000, ..PrintSettings::default() };
    let (bytes, warnings) = write_ods_report(&named_sheet("S", want), &|_, _| String::new()).unwrap();
    assert!(warnings.iter().any(|w| w.contains("a scale outside 10 to 400")), "{warnings:?}");
    let (back, _) = read_ods(&bytes).unwrap();
    assert_eq!(back.sheets[0].print.scale, 400);
}

#[test]
fn a_scale_outside_the_range_in_a_file_is_read_at_the_limit_and_named() {
    let styles = r##"<style:page-layout style:name="pm1"><style:page-layout-properties style:scale-to="1000%"/></style:page-layout>"##;
    let masters = r##"<style:master-page style:name="Default" style:page-layout-name="pm1"/>"##;
    let table = format!(r##"<table:table table:name="S"><table:table-row>{}</table:table-row></table:table>"##, value("1"));
    let (back, report) = read_ods(&package(styles, masters, "", &table)).unwrap();
    assert_eq!(back.sheets[0].print.scale, 400);
    assert!(report.warnings.iter().any(|w| w.contains("outside 10 to 400")), "{:?}", report.warnings);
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

#[test]
fn a_header_reads_back_as_the_codes_it_was_written_with() {
    let print = PrintSettings {
        // Every section starts in the plain font, and a font or a size no code names stays unsaid.
        header: "&L&BNorth&CHello &BWorld&B again&R&16Large &IP&I &Bbold".into(),
        footer: "&L&K112233Red&CPage &P".into(),
        ..PrintSettings::default()
    };
    let (back, report) = read_ods(&write_ods(&sheet_with(print.clone())).unwrap()).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!((&back.sheets[0].print.header, &back.sheets[0].print.footer), (&print.header, &print.footer));
}

#[test]
fn repeated_rows_and_columns_past_the_last_cell_come_back_whole() {
    let print = PrintSettings { title_rows: Some((0, 11)), title_cols: Some((0, 6)), ..PrintSettings::default() };
    let (back, _) = read_ods(&write_ods(&sheet_with(print)).unwrap()).unwrap();
    assert_eq!((back.sheets[0].print.title_rows, back.sheets[0].print.title_cols), (Some((0, 11)), Some((0, 6))));
}

#[test]
fn narrow_margins_without_a_header_stay_where_they_are() {
    // The distance of a header that has no text is not worth a margin: a page with margins of a
    // quarter of an inch keeps them, however often it is saved.
    let print = PrintSettings { margins: [0.25, 0.25, 0.25, 0.25, 0.3, 0.3], ..PrintSettings::default() };
    let mut wb = sheet_with(print);
    for _ in 0..3 {
        let (bytes, warnings) = write_ods_report(&wb, &|_, _| String::new()).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        wb = read_ods(&bytes).unwrap().0;
        for margin in wb.sheets[0].print.margins {
            assert!((margin - 0.25).abs() < 1e-3, "{:?}", wb.sheets[0].print.margins);
        }
    }
}

#[test]
fn a_header_longer_than_excel_keeps_is_whole_in_an_ods_and_cut_in_an_xlsx() {
    let print = PrintSettings { header: format!("&C{}", "long ".repeat(80)), ..PrintSettings::default() };
    let wb = sheet_with(print.clone());
    assert_eq!(read_ods(&write_ods(&wb).unwrap()).unwrap().0.sheets[0].print.header, print.header);
    let cut: String = print.header.chars().take(crate::MAX_HEADER_FOOTER).collect();
    assert_eq!(read_xlsx(&write_xlsx(&wb).unwrap()).unwrap().0.sheets[0].print.header, cut);
}
