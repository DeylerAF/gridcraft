//! Named cell styles of ODS files: the common `table-cell` styles of styles.xml read into
//! `Workbook.cell_styles`, without the default style and without the ones only conditional formats
//! apply, bounded; and written back to styles.xml, where they are read again as they were.

use std::sync::Arc;

use gridcraft_core::{CellRef, RangeRef};
use gridcraft_model::{Alignment, Cell, CfRule, Color, CondFormat, Fill, Font, HAlign, NumFmt, Sheet, Style, Workbook};

use super::make_zip;
use super::ods_sparkline_tests::{MANIFEST, MIME, NS};
use crate::{read_ods, write_ods_report};

/// The bold, red-on-pink style of the tests: a font, a solid fill and a number format.
fn alert() -> Style {
    Style {
        font: Font { bold: true, color: Color::Rgb(0xcc0000), ..Font::default() },
        fill: Fill::solid(Color::Rgb(0xffc7ce)),
        num_fmt: NumFmt::new("0.00"),
        ..Style::default()
    }
}

/// A package of one sheet `sheets` (its body) with `styles` as the common styles of styles.xml. The
/// content's automatic style `ce1` is italic, and the cells of the tests use it.
fn package(sheets: &str, styles: &str) -> Vec<u8> {
    let content = format!(
        r##"<?xml version="1.0"?><office:document-content {NS}><office:automatic-styles><style:style style:name="ce1" style:family="table-cell" style:parent-style-name="Default"><style:text-properties fo:font-style="italic"/></style:style></office:automatic-styles><office:body><office:spreadsheet>{sheets}</office:spreadsheet></office:body></office:document-content>"##
    );
    let styles_xml =
        format!(r##"<?xml version="1.0"?><office:document-styles {NS}><office:styles>{styles}</office:styles></office:document-styles>"##);
    make_zip(&[("mimetype", MIME), ("META-INF/manifest.xml", MANIFEST), ("content.xml", content.as_bytes()), ("styles.xml", styles_xml.as_bytes())])
}

/// A sheet named `Kinds` with one italic cell in A1, and `extra` after its rows.
fn kinds(extra: &str) -> String {
    format!(
        r##"<table:table table:name="Kinds"><table:table-row><table:table-cell table:style-name="ce1" office:value-type="float" office:value="1"/></table:table-row>{extra}</table:table>"##
    )
}

/// A workbook of one sheet, `Kinds`, with the named styles `styles` and the conditional formats `formats`.
fn workbook(styles: Vec<(String, Style)>, formats: Vec<CondFormat>) -> Workbook {
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let mut sheet = Sheet::new("Kinds");
    sheet.cond_formats = formats;
    wb.sheets.push(Arc::new(sheet));
    wb.cell_styles = styles;
    wb
}

/// The conditional format of the tests: a top-ten rule that applies `alert()` to A1:A3.
fn top_ten() -> CondFormat {
    let rule = CfRule::Top10 { bottom: false, percent: false, rank: 1, style: Box::new(alert()) };
    CondFormat { ranges: vec![RangeRef::parse("A1:A3").expect("a range")], rule, priority: 1, stop_if_true: false }
}

#[test]
fn a_named_style_and_a_cell_keep_their_outline_shadow_and_theme_colours() {
    let accent = |shade: i16| Color::Theme(4, shade);
    let style =
        Style { font: Font { outline: true, shadow: true, color: accent(0), ..Font::default() }, fill: Fill::solid(accent(400)), ..Style::default() };
    let mut wb = workbook(vec![("Fancy".to_string(), style.clone())], Vec::new());
    let id = wb.styles.intern(style.clone());
    Arc::make_mut(&mut wb.sheets[0]).set_cell(CellRef::new(0, 0), Cell { style: id, ..Cell::default() });
    let (bytes, warnings) = write_ods_report(&wb, &|_, _| String::new()).expect("a writable workbook");
    assert!(warnings.is_empty(), "{warnings:?}");
    let (back, _) = read_ods(&bytes).expect("a readable file");
    let rgb = |c: Color| c.resolve(&wb.theme).map(|[r, g, b]| Color::rgb(r, g, b)).expect("a colour of the theme");
    let cell = back.sheets[0].cell(CellRef::new(0, 0)).expect("the cell");
    for found in [&back.cell_styles[0].1, back.styles.get(cell.style)] {
        assert!(found.font.outline && found.font.shadow, "{found:?}");
        assert_eq!((found.font.color, found.fill.fg), (rgb(accent(0)), rgb(accent(400))), "the colours of the theme are written as they are seen");
    }
}

#[test]
fn the_named_cell_styles_of_a_libreoffice_file_are_read_but_not_the_conditional_ones_applied() {
    let styles = r##"<style:style style:name="Default" style:family="table-cell"/>
        <number:number-style style:name="N1"><number:number number:decimal-places="2" number:min-decimal-places="2" number:min-integer-digits="1"/></number:number-style>
        <style:style style:name="Alert" style:family="table-cell" style:parent-style-name="Default" style:data-style-name="N1"><style:table-cell-properties fo:background-color="#ffc7ce"/><style:text-properties fo:font-weight="bold" fo:color="#cc0000"/></style:style>
        <style:style style:name="Heading_20_1" style:display-name="Heading 1" style:family="table-cell" style:parent-style-name="Default"><style:text-properties fo:font-size="16pt" fo:font-weight="bold"/></style:style>
        <style:style style:name="ConditionalStyle_5f_1" style:display-name="ConditionalStyle_1" style:family="table-cell" style:parent-style-name="Default"><style:table-cell-properties fo:background-color="#ffc7ce"/></style:style>
        <style:style style:name="ConditionalStyle_5f_2" style:display-name="ConditionalStyle_2" style:family="table-cell" style:parent-style-name="Default"><style:text-properties fo:font-style="italic"/></style:style>
        <style:style style:name="Body" style:family="paragraph"><style:text-properties fo:font-size="11pt"/></style:style>"##;
    // The format names its style by display name, as LibreOffice does, so it is the first style.
    let cond = r##"<calcext:conditional-formats><calcext:conditional-format calcext:target-range-address="Kinds.A1:Kinds.A10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="&gt;5" calcext:base-cell-address="Kinds.A1"/></calcext:conditional-format></calcext:conditional-formats>"##;
    let (wb, _) = read_ods(&package(&kinds(cond), styles)).expect("a readable ODS");

    let names: Vec<&str> = wb.cell_styles.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["Alert", "Heading 1", "ConditionalStyle_2"], "{names:?}");
    let alert_read = &wb.cell_styles[0].1;
    assert!(alert_read.font.bold);
    assert_eq!(alert_read.font.color, Color::Rgb(0xcc0000));
    assert_eq!(alert_read.fill, Fill::solid(Color::Rgb(0xffc7ce)));
    assert_eq!(alert_read.num_fmt, NumFmt::new("0.00"));
    assert_eq!(wb.cell_styles[1].1.font.size, 16.0);

    // The cell keeps its own format: its automatic style is italic and takes nothing from a named style.
    let cell = wb.sheets[0].cell(CellRef::parse("A1").expect("a cell")).expect("A1 is written");
    let own = wb.styles.get(cell.style);
    assert!(own.font.italic);
    assert!(!own.font.bold);
}

#[test]
fn the_named_cell_styles_of_a_workbook_read_back_as_written() {
    let letters = Font { auto_color: true, ..Font::default() };
    let heading = Style { font: Font { bold: true, size: 16.0, ..letters.clone() }, ..Style::default() };
    let align = Alignment { h: HAlign::Center, ..Alignment::default() };
    let quoted = Style { font: letters, num_fmt: NumFmt::new("#,##0"), align, ..Style::default() };
    let styles = vec![("Alert".to_string(), alert()), ("Heading 1".to_string(), heading), ("Quote \"x\" & <y>".to_string(), quoted)];
    let wb = workbook(styles, vec![top_ten()]);
    let (bytes, _) = write_ods_report(&wb, &|_, _| String::new()).expect("a writable workbook");
    let (back, _) = read_ods(&bytes).expect("a readable ODS");

    // The conditional format's own style is written too, and it is not read back as a named style.
    assert_eq!(back.cell_styles, wb.cell_styles, "{:#?}", back.cell_styles);
    assert_eq!(back.sheets[0].cond_formats.len(), 1);
}

#[test]
fn the_default_style_and_a_repeated_name_are_not_written() {
    let wb = workbook(
        vec![("Default".to_string(), alert()), ("".to_string(), alert()), ("Alert".to_string(), alert()), ("Alert".to_string(), Style::default())],
        Vec::new(),
    );
    let (bytes, _) = write_ods_report(&wb, &|_, _| String::new()).expect("a writable workbook");
    let (back, _) = read_ods(&bytes).expect("a readable ODS");
    assert_eq!(back.cell_styles, vec![("Alert".to_string(), alert())]);
}

#[test]
fn an_empty_or_repeated_style_name_on_write_is_named_as_left_out() {
    let wb = workbook(vec![("Alert".to_string(), alert()), ("Alert".to_string(), Style::default()), ("".to_string(), alert())], Vec::new());
    let (_, warnings) = write_ods_report(&wb, &|_, _| String::new()).expect("a writable workbook");
    let line = warnings.iter().find(|w| w.starts_with("not written to the file")).expect("a warning naming the losses");
    assert!(line.contains("named cell styles with an empty or repeated name"), "{line}");
}

#[test]
fn a_style_whose_display_name_repeats_another_style_is_left_out_and_counted_on_read() {
    // `A` displays as `Same`, and the style named `Same` displays as its own name: both keys are `Same`.
    let styles = r##"<style:style style:name="A" style:display-name="Same" style:family="table-cell" style:parent-style-name="Default"><style:table-cell-properties fo:background-color="#ff0000"/></style:style><style:style style:name="Same" style:family="table-cell" style:parent-style-name="Default"><style:table-cell-properties fo:background-color="#00ff00"/></style:style><style:style style:name="Plain" style:family="table-cell" style:parent-style-name="Default"/>"##;
    let (read, report) = read_ods(&package(&kinds(""), styles)).expect("a readable ODS");
    let keys: Vec<&str> = read.cell_styles.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(keys, vec!["Same", "Plain"], "{:#?}", read.cell_styles);
    assert_eq!(read.cell_styles[0].1.fill, Fill::solid(Color::Rgb(0xff0000)), "the first style of a key is kept");
    assert!(report.warnings.iter().any(|w| w.contains("1 named cell styles were left out")), "{:#?}", report.warnings);
}

#[test]
fn named_cell_styles_past_the_limit_are_left_out_on_write_and_on_read() {
    // The limit of one file: 10,000 named cell styles.
    let limit = 10_000;
    let wb = workbook((0..=limit).map(|i| (format!("Style {i}"), Style::default())).collect(), Vec::new());
    let (bytes, warnings) = write_ods_report(&wb, &|_, _| String::new()).expect("a writable workbook");
    assert!(warnings.iter().any(|w| w.contains("named cell styles past")), "{warnings:#?}");
    let (back, _) = read_ods(&bytes).expect("a readable ODS");
    assert_eq!(back.cell_styles.len(), limit);

    let many: String =
        (0..=limit).map(|i| format!(r#"<style:style style:name="S{i}" style:family="table-cell" style:parent-style-name="Default"/>"#)).collect();
    let (read, report) =
        read_ods(&package(&kinds(""), &format!(r#"<style:style style:name="Default" style:family="table-cell"/>{many}"#))).expect("a readable ODS");
    assert_eq!(read.cell_styles.len(), limit);
    assert!(report.warnings.iter().any(|w| w.contains("named cell styles were left out")), "{:#?}", report.warnings);
}

/// Needs `soffice` and the environment variables GRIDCRAFT_ODS_SCRATCH and GRIDCRAFT_ODS_PROFILE.
/// Without them the test says so and passes.
#[test]
fn libreoffice_keeps_the_named_cell_styles_of_a_written_ods() {
    let Some(scratch) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(std::path::PathBuf::from) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH to run the LibreOffice named style test");
        return;
    };
    let Some(profile) = std::env::var_os("GRIDCRAFT_ODS_PROFILE").map(std::path::PathBuf::from) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_PROFILE to run the LibreOffice named style test");
        return;
    };
    let _lock = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    let heading = Style { font: Font { bold: true, size: 16.0, ..Font::default() }, ..Style::default() };
    let wb = workbook(vec![("Alert".to_string(), alert()), ("Heading 1".to_string(), heading)], vec![top_ten()]);
    std::fs::create_dir_all(&scratch).expect("a scratch folder");
    let ods = scratch.join("named-styles.ods");
    std::fs::write(&ods, crate::write_ods(&wb).expect("a writable workbook")).expect("the ODS file");
    let out = scratch.join("named-styles-resaved");
    std::fs::create_dir_all(&out).expect("a folder for LibreOffice's copy");
    let status = std::process::Command::new("soffice")
        .arg(format!("-env:UserInstallation=file://{}", profile.display()))
        .args(["--headless", "--convert-to", "ods", "--outdir"])
        .arg(&out)
        .arg(&ods)
        .status();
    if !status.is_ok_and(|s| s.success()) {
        eprintln!("skipped: soffice could not convert the file");
        return;
    }
    let bytes = std::fs::read(out.join("named-styles.ods")).expect("LibreOffice's ODS");
    let (back, _) = read_ods(&bytes).expect("a readable ODS");
    let find = |name: &str| back.cell_styles.iter().find(|(key, _)| key == name).map(|(_, style)| style.clone());
    let alert_back = find("Alert").expect("LibreOffice keeps the Alert style");
    assert!(alert_back.font.bold, "{alert_back:#?}");
    assert_eq!(alert_back.font.color, Color::Rgb(0xcc0000));
    assert_eq!(alert_back.fill, Fill::solid(Color::Rgb(0xffc7ce)));
    assert_eq!(alert_back.num_fmt, NumFmt::new("0.00"));
    assert_eq!(find("Heading 1").expect("LibreOffice keeps the Heading 1 style").font.size, 16.0);
}
