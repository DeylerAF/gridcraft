//! Conditional formats of ODS files: every kind of rule written and read back to the same model,
//! LibreOffice's own spelling read from a fixture, the warnings for what ODS cannot say, and hostile
//! input (a million ranges, a cyclic style parent, unknown rule names, broken formulas).

use std::sync::Arc;

use gridcraft_core::{CellRef, RangeRef};
use gridcraft_model::style::{DxfStated, Protection};
use gridcraft_model::{
    Alignment, BarAxis, BarDirection, BarLook, BorderLine, BorderStyle, Borders, CfOperator, CfRule, CfValueKind, Color, CondFormat, Fill, Font,
    HAlign, IconLook, NumFmt, Sheet, Style, Underline, Workbook,
};

use super::make_zip;
use crate::{read_ods, read_xlsx, write_ods, write_ods_report};

const MIME: &[u8] = b"application/vnd.oasis.opendocument.spreadsheet";
const MANIFEST: &[u8] = br##"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/></manifest:manifest>"##;
const NS: &str = r##"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:calcext="urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0""##;

/// A LibreOffice-saved `calcext:conditional-formats` of a sheet named `Kinds` (blocks picked from a
/// file LibreOffice wrote from an XLSX with every rule kind; the cell-operator and stop-if-true
/// pairs are its own separate blocks).
const LIBREOFFICE_BLOCKS: &str = r##"<calcext:conditional-formats><calcext:conditional-format calcext:target-range-address="Kinds.A1:Kinds.A10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="&gt;5" calcext:base-cell-address="Kinds.A1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.B1:Kinds.B10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="!=5" calcext:base-cell-address="Kinds.B1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.C1:Kinds.C10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="&lt;5" calcext:base-cell-address="Kinds.C1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.D1:Kinds.D10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="&gt;=5" calcext:base-cell-address="Kinds.D1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.E1:Kinds.E10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="&lt;=5" calcext:base-cell-address="Kinds.E1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.F1:Kinds.F10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="=[.$B$1]" calcext:base-cell-address="Kinds.F1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.G1:Kinds.G10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="between(1,10)" calcext:base-cell-address="Kinds.G1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.H1:Kinds.H10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="not-between(1,10)" calcext:base-cell-address="Kinds.H1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.I1:Kinds.I10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="formula-is([.$A2]&gt;3)" calcext:base-cell-address="Kinds.I1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.J1:Kinds.J10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="contains-text(&quot;x&quot;y&quot;)" calcext:base-cell-address="Kinds.J1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.K1:Kinds.K10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="not-contains-text(&quot;zz&quot;)" calcext:base-cell-address="Kinds.K1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.L1:Kinds.L10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="begins-with(&quot;No&quot;)" calcext:base-cell-address="Kinds.L1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.M1:Kinds.M10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="ends-with(&quot;th&quot;)" calcext:base-cell-address="Kinds.M1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.N1:Kinds.N10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="is-error" calcext:base-cell-address="Kinds.N1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.O1:Kinds.O10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="is-no-error" calcext:base-cell-address="Kinds.O1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.P1:Kinds.P10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="duplicate" calcext:base-cell-address="Kinds.P1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.Q1:Kinds.Q10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="unique" calcext:base-cell-address="Kinds.Q1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.R1:Kinds.R10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="top-elements(5)" calcext:base-cell-address="Kinds.R1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.S1:Kinds.S10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="bottom-elements(5)" calcext:base-cell-address="Kinds.S1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.T1:Kinds.T10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="top-percent(10)" calcext:base-cell-address="Kinds.T1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.U1:Kinds.U10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="bottom-percent(10)" calcext:base-cell-address="Kinds.U1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.V1:Kinds.V10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="above-average" calcext:base-cell-address="Kinds.V1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.W1:Kinds.W10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="below-average" calcext:base-cell-address="Kinds.W1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.X1:Kinds.X10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="above-equal-average" calcext:base-cell-address="Kinds.X1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.Y1:Kinds.Y10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="below-equal-average" calcext:base-cell-address="Kinds.Y1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.Z1:Kinds.Z10"><calcext:date-is calcext:style="ConditionalStyle_1" calcext:date="today"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.A1:Kinds.A10"><calcext:date-is calcext:style="ConditionalStyle_1" calcext:date="last-7-days"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.B1:Kinds.B10"><calcext:date-is calcext:style="ConditionalStyle_1" calcext:date="next-month"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.C1:Kinds.C10"><calcext:color-scale><calcext:color-scale-entry calcext:value="0" calcext:type="minimum" calcext:color="#f8696b"/><calcext:color-scale-entry calcext:value="50" calcext:type="percentile" calcext:color="#ffeb84"/><calcext:color-scale-entry calcext:value="0" calcext:type="maximum" calcext:color="#63be7b"/></calcext:color-scale></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.D1:Kinds.D10"><calcext:color-scale><calcext:color-scale-entry calcext:value="0" calcext:type="number" calcext:color="#ffffff"/><calcext:color-scale-entry calcext:value="=[.$A$1]+1" calcext:type="formula" calcext:color="#000000"/></calcext:color-scale></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.E1:Kinds.E10"><calcext:data-bar calcext:min-length="10" calcext:max-length="90" calcext:negative-color="#ff0000" calcext:axis-position="none" calcext:positive-color="#638ec6" calcext:axis-color="#000000"><calcext:formatting-entry calcext:value="0" calcext:type="minimum"/><calcext:formatting-entry calcext:value="0" calcext:type="maximum"/></calcext:data-bar></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.F1:Kinds.F10"><calcext:data-bar calcext:gradient="false" calcext:show-value="false" calcext:min-length="10" calcext:max-length="90" calcext:negative-color="#ff0000" calcext:axis-position="none" calcext:positive-color="#ff0000" calcext:axis-color="#000000"><calcext:formatting-entry calcext:value="1" calcext:type="number"/><calcext:formatting-entry calcext:value="0" calcext:type="maximum"/></calcext:data-bar></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.G1:Kinds.G10"><calcext:icon-set calcext:icon-set-type="3Arrows"><calcext:formatting-entry calcext:value="0" calcext:type="percent"/><calcext:formatting-entry calcext:value="33" calcext:type="percent"/><calcext:formatting-entry calcext:value="67" calcext:type="percent"/></calcext:icon-set></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.H1:Kinds.H10"><calcext:icon-set calcext:icon-set-type="4TrafficLights"><calcext:formatting-entry calcext:show-value="false" calcext:value="0" calcext:type="percent"/><calcext:formatting-entry calcext:value="25" calcext:type="percent"/><calcext:formatting-entry calcext:value="50" calcext:type="percent"/><calcext:formatting-entry calcext:value="75" calcext:type="percent"/></calcext:icon-set></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.I1:Kinds.I10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="&gt;3" calcext:base-cell-address="Kinds.I1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.I1:Kinds.I10"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="&lt;8" calcext:base-cell-address="Kinds.I1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.B2:Kinds.B10 Kinds.D2:Kinds.D2"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="formula-is([.B2]&gt;1)" calcext:base-cell-address="Kinds.B2"/></calcext:conditional-format></calcext:conditional-formats>"##;

/// The two named styles LibreOffice wrote for those blocks, in `styles.xml`.
const LIBREOFFICE_STYLES: &str = r##"<style:style style:name="ConditionalStyle_5f_1" style:display-name="ConditionalStyle_1" style:family="table-cell" style:parent-style-name="Default"><style:table-cell-properties fo:background-color="#ffc7ce"/><style:text-properties fo:font-weight="bold" style:font-weight-asian="bold" style:font-weight-complex="bold"/></style:style>"##;

fn rr(text: &str) -> RangeRef {
    RangeRef::parse(text).expect("a range")
}

fn red() -> Style {
    Style { font: Font { bold: true, ..Font::default() }, fill: Fill::solid(Color::Rgb(0xFFC7CE)), ..Style::default() }
}

fn format(ranges: &[&str], rule: CfRule, stop_if_true: bool) -> CondFormat {
    CondFormat { ranges: ranges.iter().map(|r| rr(r)).collect(), rule, priority: 0, stop_if_true }
}

/// The formats with priorities 1, 2, ... in the order given, as a sheet holds them.
fn numbered(mut formats: Vec<CondFormat>) -> Vec<CondFormat> {
    for (i, format) in formats.iter_mut().enumerate() {
        format.priority = u32::try_from(i + 1).expect("a small count");
    }
    formats
}

fn workbook(formats: Vec<CondFormat>) -> Workbook {
    workbook_named("Kinds", formats)
}

/// A workbook of one sheet called `name` that holds `formats`.
fn workbook_named(name: &str, formats: Vec<CondFormat>) -> Workbook {
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let mut sheet = Sheet::new(name);
    sheet.cond_formats = formats;
    wb.sheets.push(Arc::new(sheet));
    wb
}

/// One format of each rule kind, the stop-if-true pair and the two-range expression among them.
fn every_kind() -> Vec<CondFormat> {
    let cell = |op, a: &str, b: Option<&str>| CfRule::CellIs { op, a: a.into(), b: b.map(str::to_string), style: Box::new(red()) };
    let top = |bottom, percent, rank| CfRule::Top10 { bottom, percent, rank, style: Box::new(red()) };
    let average = |below, equal| CfRule::AboveAverage { below, equal, std_dev: 0, style: Box::new(red()) };
    let period = |p: &str| CfRule::TimePeriod { period: p.into(), style: Box::new(red()) };
    let text = |text: &str| text.to_string();
    numbered(vec![
        format(&["A1:A10"], cell(CfOperator::Greater, "5", None), false),
        format(&["B1:B10"], cell(CfOperator::NotEqual, "5", None), false),
        format(&["C1:C10"], cell(CfOperator::Less, "5", None), false),
        format(&["D1:D10"], cell(CfOperator::GreaterOrEqual, "5", None), false),
        format(&["E1:E10"], cell(CfOperator::LessOrEqual, "5", None), false),
        format(&["F1:F10"], cell(CfOperator::Equal, "$B$1", None), false),
        format(&["G1:G10"], cell(CfOperator::Between, "1", Some("10")), false),
        format(&["H1:H10"], cell(CfOperator::NotBetween, "1", Some("10")), false),
        format(&["I1:I10"], CfRule::Expression { formula: "$A2>3".into(), style: Box::new(red()) }, false),
        format(&["J1:J10"], CfRule::ContainsText { text: text("x\"y"), style: Box::new(red()) }, false),
        format(&["K1:K10"], CfRule::NotContainsText { text: text("zz"), style: Box::new(red()) }, false),
        format(&["L1:L10"], CfRule::BeginsWith { text: text("No"), style: Box::new(red()) }, false),
        format(&["M1:M10"], CfRule::EndsWith { text: text("th"), style: Box::new(red()) }, false),
        format(&["N1:N10"], CfRule::Errors { style: Box::new(red()) }, false),
        format(&["O1:O10"], CfRule::NoErrors { style: Box::new(red()) }, false),
        format(&["P1:P10"], CfRule::Duplicate { style: Box::new(red()) }, false),
        format(&["Q1:Q10"], CfRule::Unique { style: Box::new(red()) }, false),
        format(&["R1:R10"], top(false, false, 5), false),
        format(&["S1:S10"], top(true, false, 5), false),
        format(&["T1:T10"], top(false, true, 10), false),
        format(&["U1:U10"], top(true, true, 10), false),
        format(&["V1:V10"], average(false, false), false),
        format(&["W1:W10"], average(true, false), false),
        format(&["X1:X10"], average(false, true), false),
        format(&["Y1:Y10"], average(true, true), false),
        format(&["Z1:Z10"], period("today"), false),
        format(&["A1:A10"], period("last7Days"), false),
        format(&["B1:B10"], period("nextMonth"), false),
        format(
            &["C1:C10"],
            CfRule::ColorScale {
                stops: vec![
                    (CfValueKind::Min, Color::Rgb(0xF8696B)),
                    (CfValueKind::Percentile(50.0), Color::Rgb(0xFFEB84)),
                    (CfValueKind::Max, Color::Rgb(0x63BE7B)),
                ],
            },
            false,
        ),
        format(
            &["D1:D10"],
            CfRule::ColorScale {
                stops: vec![(CfValueKind::Number(0.0), Color::Rgb(0xFFFFFF)), (CfValueKind::Formula("$A$1+1".into()), Color::Rgb(0x000000))],
            },
            false,
        ),
        format(
            &["E1:E10"],
            CfRule::DataBar {
                min: CfValueKind::Min,
                max: CfValueKind::Max,
                color: Color::Rgb(0x638EC6),
                gradient: true,
                show_value: true,
                look: None,
            },
            false,
        ),
        format(
            &["F1:F10"],
            CfRule::DataBar {
                min: CfValueKind::Number(1.0),
                max: CfValueKind::Max,
                color: Color::Rgb(0xFF0000),
                gradient: false,
                show_value: false,
                look: None,
            },
            false,
        ),
        format(
            &["G1:G10"],
            CfRule::IconSet {
                set: "3Arrows".into(),
                thresholds: vec![CfValueKind::Percent(0.0), CfValueKind::Percent(33.0), CfValueKind::Percent(67.0)],
                reverse: false,
                show_value: true,
                look: None,
            },
            false,
        ),
        format(
            &["H1:H10"],
            CfRule::IconSet {
                set: "4TrafficLights".into(),
                thresholds: vec![CfValueKind::Percent(0.0), CfValueKind::Percent(25.0), CfValueKind::Percent(50.0), CfValueKind::Percent(75.0)],
                reverse: false,
                show_value: false,
                look: None,
            },
            false,
        ),
        format(&["I1:I10"], cell(CfOperator::Greater, "3", None), true),
        format(&["I1:I10"], cell(CfOperator::Less, "8", None), false),
        format(&["B2:B10", "D2:D2"], CfRule::Expression { formula: "B2>1".into(), style: Box::new(red()) }, false),
    ])
}

/// An ODS package whose one sheet `Kinds` holds `sheet` and whose styles are `styles`.
fn package(sheet: &str, styles: &str) -> Vec<u8> {
    package_named("Kinds", sheet, styles)
}

/// An ODS package whose one sheet called `name` holds `sheet` and whose styles are `styles`.
fn package_named(name: &str, sheet: &str, styles: &str) -> Vec<u8> {
    let content = format!(
        r##"<?xml version="1.0"?><office:document-content {NS}><office:body><office:spreadsheet><table:table table:name="{name}">{sheet}</table:table></office:spreadsheet></office:body></office:document-content>"##
    );
    let styles = format!(r##"<?xml version="1.0"?><office:document-styles {NS}><office:styles>{styles}</office:styles></office:document-styles>"##);
    make_zip(&[("mimetype", MIME), ("META-INF/manifest.xml", MANIFEST), ("content.xml", content.as_bytes()), ("styles.xml", styles.as_bytes())])
}

/// The warnings of a read, and the conditional formats read.
fn read(bytes: &[u8]) -> (Vec<CondFormat>, Vec<String>) {
    let (wb, report) = read_ods(bytes).expect("a readable file");
    (wb.sheets[0].cond_formats.clone(), report.warnings)
}

/// One conditional format whose target names `count` ranges, one cell each: a token of three bytes,
/// so the attribute passes the size limit up to about 349,000 ranges.
fn many_ranges(count: usize) -> String {
    let targets = vec!["A1"; count].join(" ");
    format!(
        r##"<calcext:conditional-formats><calcext:conditional-format calcext:target-range-address="{targets}"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="&gt;5" calcext:base-cell-address="Kinds.A1"/></calcext:conditional-format></calcext:conditional-formats>"##
    )
}

#[test]
fn every_kind_of_rule_reads_back_as_it_was_written() {
    let formats = every_kind();
    let (bytes, warnings) = write_ods_report(&workbook(formats.clone()), &|_, _| String::new()).expect("a writable workbook");
    assert!(!warnings.iter().any(|w| w.contains("conditional")), "{warnings:#?}");
    let (back, _) = read(&bytes);
    assert_eq!(back.len(), formats.len(), "{back:#?}");
    for (got, want) in back.iter().zip(&formats) {
        assert_eq!(got, want);
    }
}

#[test]
fn a_style_keeps_what_the_rule_states_and_nothing_else() {
    let styled = Style {
        font: Font { italic: true, strike: true, underline: Underline::Single, size: 14.0, color: Color::Rgb(0x123456), ..Font::default() },
        fill: Fill::solid(Color::Rgb(0xABCDEF)),
        borders: Borders { top: BorderLine { style: BorderStyle::Thin, color: Color::Rgb(0) }, ..Borders::default() },
        align: Alignment { h: HAlign::Center, wrap: true, ..Alignment::default() },
        ..Style::default()
    };
    // A bold the file states off: the default, which a conditional style must still carry.
    let stated_off = Style { dxf_stated: DxfStated { bold: true, ..DxfStated::default() }, ..Style::default() };
    let formats = numbered(vec![
        format(&["A1:A3"], CfRule::Errors { style: Box::new(styled) }, false),
        format(&["B1:B3"], CfRule::Errors { style: Box::new(stated_off) }, false),
    ]);
    let (bytes, _) = write_ods_report(&workbook(formats.clone()), &|_, _| String::new()).expect("a writable workbook");
    let (back, _) = read(&bytes);
    assert_eq!(back, formats);
}

#[test]
fn a_block_of_conditions_stops_at_its_first_match_and_is_one_block() {
    let formats = numbered(vec![
        format(&["A1:A10"], CfRule::Errors { style: Box::new(red()) }, true),
        format(&["A1:A10"], CfRule::Duplicate { style: Box::new(red()) }, true),
        format(&["A1:A10"], CfRule::Unique { style: Box::new(red()) }, false),
    ]);
    let (bytes, _) = write_ods_report(&workbook(formats.clone()), &|_, _| String::new()).expect("a writable workbook");
    let (back, _) = read(&bytes);
    assert_eq!(back, formats);
}

#[test]
fn what_ods_cannot_say_is_left_out_and_named_once() {
    let formats = numbered(vec![
        format(&["A1:A10"], CfRule::Blanks { style: Box::new(red()) }, false),
        format(&["B1:B10"], CfRule::AboveAverage { below: false, equal: false, std_dev: 1, style: Box::new(red()) }, false),
        format(
            &["C1:C10"],
            CfRule::IconSet { set: "3Arrows".into(), thresholds: vec![CfValueKind::Percent(0.0)], reverse: true, show_value: true, look: None },
            false,
        ),
        format(&["D1:D10"], CfRule::TimePeriod { period: "fortnight".into(), style: Box::new(red()) }, false),
        format(&["E1:E10"], CfRule::Errors { style: Box::new(red()) }, true),
        format(&["F1:F10"], CfRule::Expression { formula: "A1+".into(), style: Box::new(red()) }, false),
        format(&["G1:G10"], CfRule::Errors { style: Box::new(red()) }, false),
    ]);
    let (bytes, warnings) = write_ods_report(&workbook(formats), &|_, _| String::new()).expect("a writable workbook");
    let line = warnings.iter().find(|w| w.starts_with("not written to the file")).expect("a warning naming the losses");
    for kind in [
        "blank-cell rules",
        "averages with a standard deviation",
        "date periods ODS cannot state",
        "stop-if-true rules",
        "conditional formulas ODS cannot state",
    ] {
        assert_eq!(line.matches(kind).count(), 1, "{kind} in {line}");
    }
    let (back, _) = read(&bytes);
    let kinds: Vec<&CfRule> = back.iter().map(|f| &f.rule).collect();
    assert_eq!(back.len(), 3, "the reversed icon set and the two plain error rules are written: {back:#?}");
    assert!(
        matches!(kinds[0], CfRule::IconSet { reverse: true, look: None, .. })
            && matches!(kinds[1], CfRule::Errors { .. })
            && matches!(kinds[2], CfRule::Errors { .. }),
        "{kinds:#?}"
    );
}

/// LibreOffice's conversion of the XLSX that `every_kind` writes, read here, gives the rules the XLSX
/// reader gives. The one difference is the stop flags: LibreOffice writes one block per rule, so no
/// rule stops at a match.
#[test]
fn libreoffice_conversion_of_an_xlsx_reads_as_the_xlsx_reader_reads_it() {
    let xlsx = crate::write_xlsx(&workbook(every_kind())).expect("a writable workbook");
    let (from_xlsx, _) = read_xlsx(&xlsx).expect("a readable XLSX");
    let (from_ods, warnings) = read(&package(LIBREOFFICE_BLOCKS, LIBREOFFICE_STYLES));
    assert!(!warnings.iter().any(|w| w.contains("conditional")), "{warnings:#?}");
    let expected = &from_xlsx.sheets[0].cond_formats;
    assert_eq!(from_ods.len(), expected.len(), "{from_ods:#?}");
    for (got, want) in from_ods.iter().zip(expected) {
        assert_eq!(got.ranges, want.ranges, "{got:#?}");
        assert_eq!(got.priority, want.priority, "{got:#?}");
        assert_eq!(got.rule, want.rule, "{got:#?}");
        assert!(!got.stop_if_true, "LibreOffice keeps one rule per block: {got:#?}");
    }
}

#[test]
fn a_million_ranges_in_one_attribute_are_refused_by_its_size() {
    let sheet = many_ranges(1_000_000);
    let Err(err) = read_ods(&package(&sheet, "")) else { panic!("the attribute limit refuses it") };
    assert!(matches!(err, crate::IoError::TooLarge(_)), "the size limit names it: {err:?}");
}

#[test]
fn many_ranges_keep_their_first_1024_and_count_the_rest() {
    let (formats, warnings) = read(&package(&many_ranges(300_000), ""));
    assert_eq!(formats.len(), 1);
    assert_eq!(formats[0].ranges.len(), 1024);
    // The count is of ranges, and the warning names the limit they passed.
    assert!(warnings.iter().any(|w| w.contains("298976 ranges") && w.contains("1024")), "{warnings:#?}");
}

#[test]
fn ranges_past_the_1024_one_format_keeps_are_named_when_saved() {
    let ranges: Vec<RangeRef> = (0..1025u32).map(|row| RangeRef::new(CellRef::new(row, 0), CellRef::new(row, 0))).collect();
    let format = CondFormat { ranges, rule: CfRule::Errors { style: Box::new(red()) }, priority: 1, stop_if_true: false };
    let (bytes, line) = write_with_losses(vec![format]);
    assert!(line.contains("ranges of a conditional format past the limit"), "{line}");
    let (back, warnings) = read(&bytes);
    assert_eq!(back.len(), 1, "{back:#?}");
    assert_eq!(back[0].ranges.len(), 1024, "the first 1024 ranges are written and read");
    assert!(!warnings.iter().any(|w| w.contains("conditional")), "{warnings:#?}");
}

#[test]
fn a_file_past_its_range_budget_names_the_formats_left_out_when_saved() {
    // 1,000,000 ranges in a file and 1,024 to a format: 976 formats fit, and the rest are named.
    let ranges: Vec<RangeRef> = (0..1024u32).map(|row| RangeRef::new(CellRef::new(row, 0), CellRef::new(row, 0))).collect();
    let formats: Vec<CondFormat> = (1..=1000u32)
        .map(|priority| CondFormat { ranges: ranges.clone(), rule: CfRule::Errors { style: Box::new(red()) }, priority, stop_if_true: false })
        .collect();
    let (bytes, line) = write_with_losses(formats);
    assert!(line.contains("past the file's limit"), "{line}");
    let (back, warnings) = read(&bytes);
    assert_eq!(back.len(), 976, "the formats the file's budget holds are written and read");
    assert!(!warnings.iter().any(|w| w.contains("conditional")), "{warnings:#?}");
}

#[test]
fn a_cyclic_style_parent_reads_without_looping() {
    let styles = r##"<style:style style:name="Loop1" style:family="table-cell" style:parent-style-name="Loop2" style:display-name="Loop1"/><style:style style:name="Loop2" style:family="table-cell" style:parent-style-name="Loop1" style:display-name="Loop2"/>"##;
    let sheet = r##"<calcext:conditional-formats><calcext:conditional-format calcext:target-range-address="Kinds.A1:Kinds.A3"><calcext:condition calcext:value="is-error" calcext:apply-style-name="Loop1" calcext:base-cell-address="Kinds.A1"/></calcext:conditional-format></calcext:conditional-formats>"##;
    let (formats, _) = read(&package(sheet, styles));
    assert_eq!(formats.len(), 1);
    assert_eq!(formats[0].rule.style(), Some(&Style::default()));
}

#[test]
fn unknown_rule_names_are_left_out_and_counted() {
    let condition = |value: &str| format!(r##"<calcext:condition calcext:value="{value}" calcext:apply-style-name=""/>"##);
    let body: String = ["bogus(1)", "fancy", "between(1)", "top-elements(x)"]
        .iter()
        .map(|v| {
            format!(r##"<calcext:conditional-format calcext:target-range-address="Kinds.A1:Kinds.A3">{}</calcext:conditional-format>"##, condition(v))
        })
        .collect();
    let sheet = format!(
        r##"<calcext:conditional-formats>{body}<calcext:conditional-format calcext:target-range-address="Kinds.A1:Kinds.A3"><calcext:weird/></calcext:conditional-format></calcext:conditional-formats>"##
    );
    let (formats, warnings) = read(&package(&sheet, ""));
    assert!(formats.is_empty(), "{formats:#?}");
    assert!(warnings.iter().any(|w| w.contains("5 conditional formats")), "{warnings:#?}");
}

#[test]
fn broken_formulas_are_left_out_and_counted() {
    let sheet = r##"<calcext:conditional-formats>
        <calcext:conditional-format calcext:target-range-address="Kinds.A1:Kinds.A3"><calcext:condition calcext:value="=[.$A$1+" calcext:apply-style-name=""/></calcext:conditional-format>
        <calcext:conditional-format calcext:target-range-address="Kinds.A1:Kinds.A3"><calcext:condition calcext:value="formula-is([.$A2]&gt;)" calcext:apply-style-name=""/></calcext:conditional-format>
        <calcext:conditional-format calcext:target-range-address="Kinds.A1:Kinds.A3"><calcext:condition calcext:value="between(1,[.$A$1)" calcext:apply-style-name=""/></calcext:conditional-format>
        </calcext:conditional-formats>"##;
    let (formats, warnings) = read(&package(sheet, ""));
    assert!(formats.is_empty(), "{formats:#?}");
    assert!(warnings.iter().any(|w| w.contains("3 conditional formats")), "{warnings:#?}");
}

/// The bytes of a write of `formats` on one sheet, and the warnings that name what was not written or
/// was written in another form (empty when nothing was).
fn write_with_losses(formats: Vec<CondFormat>) -> (Vec<u8>, String) {
    let (bytes, warnings) = write_ods_report(&workbook(formats), &|_, _| String::new()).expect("a writable workbook");
    let named = |w: &String| w.starts_with("not written to the file: ") || w.starts_with("written to the file in another form: ");
    (bytes, warnings.into_iter().filter(named).collect::<Vec<_>>().join("\n"))
}

#[test]
fn libreoffice_quotes_a_sheet_name_with_a_space_in_every_range_and_all_blocks_are_read() {
    // The sheet is `My Data`: each target range names it in quotes, and the name holds a space.
    let block = |range: &str, base: &str, value: &str| {
        format!(
            r##"<calcext:conditional-format calcext:target-range-address="{range}"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="{value}" calcext:base-cell-address="{base}"/></calcext:conditional-format>"##
        )
    };
    let sheet = format!(
        "<calcext:conditional-formats>{}{}{}</calcext:conditional-formats>",
        block("'My Data'.A1:'My Data'.A3", "'My Data'.A1", "&gt;5"),
        block("'My Data'.A4:'My Data'.A6", "'My Data'.A4", "&lt;2"),
        block("'My Data'.B2:'My Data'.B3", "'My Data'.B2", "=5"),
    );
    let (formats, warnings) = read(&package_named("My Data", &sheet, LIBREOFFICE_STYLES));
    assert!(!warnings.iter().any(|w| w.contains("conditional")), "{warnings:#?}");
    let ranges: Vec<Vec<RangeRef>> = formats.iter().map(|f| f.ranges.clone()).collect();
    assert_eq!(ranges, vec![vec![rr("A1:A3")], vec![rr("A4:A6")], vec![rr("B2:B3")]], "{formats:#?}");
}

#[test]
fn a_sheet_name_with_a_space_or_a_colon_reads_back_its_conditional_formats() {
    for name in ["Sales Data", "Q1: Plan"] {
        let formats = numbered(vec![
            format(&["A1:A10"], CfRule::CellIs { op: CfOperator::Greater, a: "5".into(), b: None, style: Box::new(red()) }, false),
            format(&["B2:B4", "D2:D4"], CfRule::Expression { formula: "B2>1".into(), style: Box::new(red()) }, false),
        ]);
        let (bytes, warnings) = write_ods_report(&workbook_named(name, formats.clone()), &|_, _| String::new()).expect("a writable workbook");
        assert!(!warnings.iter().any(|w| w.contains("conditional")), "{name}: {warnings:#?}");
        let (back, read_warnings) = read(&bytes);
        assert!(!read_warnings.iter().any(|w| w.contains("conditional")), "{name}: {read_warnings:#?}");
        assert_eq!(back, formats, "{name}");
    }
}

#[test]
fn a_range_rule_without_its_second_formula_is_named_and_not_written() {
    // A range takes two formulas; ODS has no spelling for one without the other.
    let rule = CfRule::CellIs { op: CfOperator::Between, a: "1".into(), b: None, style: Box::new(red()) };
    let (bytes, line) = write_with_losses(numbered(vec![format(&["A1:A10"], rule, false)]));
    assert!(line.contains("comparisons with the wrong number of formulas"), "{line}");
    let (back, warnings) = read(&bytes);
    assert!(back.is_empty(), "{back:#?}");
    assert!(!warnings.iter().any(|w| w.contains("conditional formats")), "{warnings:#?}");
}

#[test]
fn a_single_comparison_with_a_second_formula_is_named_and_not_written() {
    let rule = CfRule::CellIs { op: CfOperator::Greater, a: "1".into(), b: Some("2".into()), style: Box::new(red()) };
    let (bytes, line) = write_with_losses(numbered(vec![format(&["A1:A10"], rule, false)]));
    assert!(line.contains("comparisons with the wrong number of formulas"), "{line}");
    assert!(read(&bytes).0.is_empty());
}

#[test]
fn a_format_without_a_range_is_named_and_not_written() {
    let rule = CfRule::CellIs { op: CfOperator::Greater, a: "5".into(), b: None, style: Box::new(red()) };
    let (bytes, line) = write_with_losses(numbered(vec![format(&[], rule, false)]));
    assert!(line.contains("conditional formats without a range"), "{line}");
    assert!(read(&bytes).0.is_empty());
}

/// The looks of Excel 2010 that ODS has: automatic ends, lengths, the colour below zero, the axis, thresholds a value has
/// to be above, icons chosen one by one and sets in reverse.
#[test]
fn the_looks_of_data_bars_and_icon_sets_come_back() {
    let bar = |look: BarLook| CfRule::DataBar {
        min: CfValueKind::Min,
        max: CfValueKind::Max,
        color: Color::Rgb(0x638EC6),
        gradient: true,
        show_value: true,
        look: Some(Box::new(look)),
    };
    let steps = || vec![CfValueKind::Percent(0.0), CfValueKind::Number(33.0), CfValueKind::Percentile(67.0)];
    let icons = |reverse: bool, look: IconLook| CfRule::IconSet {
        set: "3Stars".into(),
        thresholds: steps(),
        reverse,
        show_value: false,
        look: Some(Box::new(look)),
    };
    let own = vec![Some(("3Flags".to_string(), 2)), None, Some(("5Boxes".to_string(), 4))];
    let formats = numbered(vec![
        format(&["A1:A9"], bar(BarLook::default()), false),
        format(
            &["B1:B9"],
            bar(BarLook {
                auto_max: false,
                min_length: 5,
                max_length: 80,
                axis: BarAxis::Middle,
                axis_color: Some(Color::Rgb(0x112233)),
                negative_fill: None,
                ..BarLook::default()
            }),
            false,
        ),
        format(&["C1:C9"], bar(BarLook { axis: BarAxis::None, axis_color: None, ..BarLook::default() }), false),
        format(&["D1:D9"], icons(false, IconLook { above: vec![false, true, false], icons: own.clone() }), false),
        format(&["E1:E9"], icons(true, IconLook { above: vec![false, false, true], icons: Vec::new() }), false),
    ]);
    let (bytes, warnings) = write_ods_report(&workbook(formats.clone()), &|_, _| String::new()).expect("a writable workbook");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(read(&bytes).0, formats);
    // What it cannot say is named: the borders of a bar and its direction.
    let look = BarLook { border: Some(Color::Rgb(0)), direction: BarDirection::RightToLeft, ..BarLook::default() };
    let (_, line) = write_with_losses(numbered(vec![format(&["A1:A9"], bar(look), false)]));
    assert!(line.contains("borders of data bars") && line.contains("directions of data bars"), "{line}");
}

/// As LibreOffice 26.8 writes them from a workbook of Excel.
#[test]
fn the_data_bars_and_icons_of_libreoffice_are_read() {
    let formats = r##"<calcext:conditional-formats><calcext:conditional-format calcext:target-range-address="Kinds.A1:Kinds.A6"><calcext:data-bar calcext:min-length="10" calcext:max-length="90" calcext:negative-color="#00aa00" calcext:positive-color="#638ec6" calcext:axis-color="#778899"><calcext:formatting-entry calcext:value="0" calcext:type="auto-minimum"/><calcext:formatting-entry calcext:value="0" calcext:type="auto-maximum"/></calcext:data-bar></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.F1:Kinds.F6"><calcext:icon-set calcext:icon-set-type="3TrafficLights1" calcext:custom="true"><calcext:custom-iconset calcext:custom-iconset-name="3Stars" calcext:custom-iconset-index="0"/><calcext:custom-iconset calcext:custom-iconset-name="3TrafficLights1" calcext:custom-iconset-index="-1"/><calcext:custom-iconset calcext:custom-iconset-name="3Flags" calcext:custom-iconset-index="2"/><calcext:formatting-entry calcext:value="0" calcext:type="percent"/><calcext:formatting-entry calcext:value="33" calcext:greater_equal="false" calcext:type="percent"/><calcext:formatting-entry calcext:value="67" calcext:type="percent"/></calcext:icon-set></calcext:conditional-format></calcext:conditional-formats>"##;
    let (back, report) = read(&package(formats, ""));
    assert!(report.iter().all(|w| !w.contains("conditional")), "{report:?}");
    let [CfRule::DataBar { look: Some(bar), .. }, CfRule::IconSet { look: Some(icons), .. }] = [&back[0].rule, &back[1].rule] else {
        panic!("{back:#?}")
    };
    assert!(bar.auto_min && bar.auto_max && bar.axis == BarAxis::Automatic, "{bar:?}");
    assert_eq!((bar.negative_fill, bar.axis_color, bar.min_length, bar.max_length), (Some(Color::Rgb(0x00AA00)), Some(Color::Rgb(0x778899)), 10, 90));
    assert_eq!(icons.above, [false, true, false]);
    assert_eq!(icons.icons, [Some(("3Stars".to_string(), 0)), None, Some(("3Flags".to_string(), 2))]);
}

#[test]
fn an_icon_set_without_thresholds_is_named_and_not_written() {
    let rule = CfRule::IconSet { set: "3Arrows".into(), thresholds: Vec::new(), reverse: false, show_value: true, look: None };
    let (bytes, line) = write_with_losses(numbered(vec![format(&["A1:A10"], rule, false)]));
    assert!(line.contains("icon sets without thresholds"), "{line}");
    assert!(read(&bytes).0.is_empty());
}

/// Needs `soffice` and the environment variables GRIDCRAFT_ODS_SCRATCH (a folder for the files) and
/// GRIDCRAFT_ODS_PROFILE (LibreOffice's profile). Without them the test says so and passes.
#[test]
fn libreoffice_reads_the_conditional_formats_of_a_written_ods() {
    let Some(scratch) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(std::path::PathBuf::from) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH to run the LibreOffice conditional format test");
        return;
    };
    let Some(profile) = std::env::var_os("GRIDCRAFT_ODS_PROFILE").map(std::path::PathBuf::from) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_PROFILE to run the LibreOffice conditional format test");
        return;
    };
    let _lock = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(&scratch).expect("a scratch folder");
    let ods = scratch.join("conditional.ods");
    std::fs::write(&ods, write_ods(&workbook(every_kind())).expect("a writable workbook")).expect("the ODS file");
    let status = std::process::Command::new("soffice")
        .arg(format!("-env:UserInstallation=file://{}", profile.display()))
        .args(["--headless", "--convert-to", "xlsx", "--outdir"])
        .arg(&scratch)
        .arg(&ods)
        .status();
    if !status.is_ok_and(|s| s.success()) {
        eprintln!("skipped: soffice could not convert the file");
        return;
    }
    let bytes = std::fs::read(scratch.join("conditional.xlsx")).expect("LibreOffice's XLSX");
    let (wb, _) = read_xlsx(&bytes).expect("a readable XLSX");
    assert!(!wb.sheets[0].cond_formats.is_empty(), "LibreOffice shows the conditional formats");
}

/// The formats of every kind that holds a colour, each with `style` and the colour `colour` for its
/// scale and bar: the cell kinds, a colour scale of `colour` and white, and a data bar of `colour`.
fn coloured_kinds(style: &Style, colour: Color) -> Vec<CondFormat> {
    numbered(vec![
        format(&["A1:A3"], CfRule::CellIs { op: CfOperator::Greater, a: "5".into(), b: None, style: Box::new(style.clone()) }, false),
        format(&["B1:B3"], CfRule::Expression { formula: "B1>1".into(), style: Box::new(style.clone()) }, false),
        format(&["C1:C3"], CfRule::ContainsText { text: "x".into(), style: Box::new(style.clone()) }, false),
        format(&["D1:D3"], CfRule::Top10 { bottom: false, percent: false, rank: 2, style: Box::new(style.clone()) }, false),
        format(&["E1:E3"], CfRule::AboveAverage { below: true, equal: false, std_dev: 0, style: Box::new(style.clone()) }, false),
        format(&["F1:F3"], CfRule::TimePeriod { period: "today".into(), style: Box::new(style.clone()) }, false),
        format(&["G1:G3"], CfRule::Errors { style: Box::new(style.clone()) }, false),
        format(&["H1:H3"], CfRule::ColorScale { stops: vec![(CfValueKind::Min, colour), (CfValueKind::Max, Color::Rgb(0xFFFFFF))] }, false),
        format(
            &["I1:I3"],
            CfRule::DataBar { min: CfValueKind::Min, max: CfValueKind::Max, color: colour, gradient: true, show_value: true, look: None },
            false,
        ),
    ])
}

/// The colours a rule states: its font and fill, or the colours of its scale or bar.
fn colours_of(format: &CondFormat) -> Vec<Color> {
    match &format.rule {
        CfRule::ColorScale { stops } => stops.iter().map(|(_, c)| *c).collect(),
        CfRule::DataBar { color, .. } => vec![*color],
        rule => rule.style().map_or(Vec::new(), |s| vec![s.font.color, s.fill.fg]),
    }
}

/// The XLSX that LibreOffice makes of `bytes` (an ODS file), or `None` when the environment variables
/// of the LibreOffice checks are not set or LibreOffice does not convert it.
fn libreoffice_xlsx(name: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    let scratch = std::path::PathBuf::from(std::env::var_os("GRIDCRAFT_ODS_SCRATCH")?);
    let profile = std::path::PathBuf::from(std::env::var_os("GRIDCRAFT_ODS_PROFILE")?);
    let _lock = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(&scratch).ok()?;
    let ods = scratch.join(format!("{name}.ods"));
    std::fs::write(&ods, bytes).ok()?;
    let status = std::process::Command::new("soffice")
        .arg(format!("-env:UserInstallation=file://{}", profile.display()))
        .args(["--headless", "--convert-to", "xlsx", "--outdir"])
        .arg(&scratch)
        .arg(&ods)
        .status();
    if !status.is_ok_and(|s| s.success()) {
        return None;
    }
    std::fs::read(scratch.join(format!("{name}.xlsx"))).ok()
}

#[test]
fn a_theme_colour_of_every_conditional_kind_is_written_as_the_rgb_it_resolves_to() {
    // Craft's theme: Theme(0, 0) is white (lt1), Theme(4, 0) is accent 1 and Theme(5, 0) is accent 2.
    let themed =
        Style { font: Font { color: Color::Theme(0, 0), bold: true, ..Font::default() }, fill: Fill::solid(Color::Theme(5, 0)), ..Style::default() };
    let resolved = Style {
        font: Font { color: Color::Rgb(0xFFFFFF), bold: true, ..Font::default() },
        fill: Fill::solid(Color::Rgb(0xE97132)),
        ..Style::default()
    };
    let (bytes, warnings) =
        write_ods_report(&workbook(coloured_kinds(&themed, Color::Theme(4, 0))), &|_, _| String::new()).expect("a writable workbook");
    assert!(!warnings.iter().any(|w| w.contains("colour")), "{warnings:#?}");
    let (back, _) = read(&bytes);
    assert_eq!(back, coloured_kinds(&resolved, Color::Rgb(0x156082)));
}

#[test]
fn an_automatic_colour_of_a_colour_scale_is_written_as_black_and_named() {
    // A colour scale has no automatic colour in ODS: the stop is written as black, and the save says so.
    let rule = CfRule::ColorScale { stops: vec![(CfValueKind::Min, Color::Auto), (CfValueKind::Max, Color::Rgb(0xFFFFFF))] };
    let (bytes, line) = write_with_losses(numbered(vec![format(&["A1:A3"], rule, false)]));
    assert!(line.contains("automatic colours"), "{line}");
    let (back, _) = read(&bytes);
    assert_eq!(back.len(), 1, "{back:#?}");
    assert_eq!(back[0].rule, CfRule::ColorScale { stops: vec![(CfValueKind::Min, Color::Rgb(0)), (CfValueKind::Max, Color::Rgb(0xFFFFFF))] });
}

/// LibreOffice reads the theme colours of a written file as the RGB they resolve to, in every kind.
#[test]
fn libreoffice_reads_the_theme_colours_of_a_written_ods_as_their_rgb() {
    let themed =
        Style { font: Font { color: Color::Theme(0, 0), bold: true, ..Font::default() }, fill: Fill::solid(Color::Theme(5, 0)), ..Style::default() };
    let (bytes, _) = write_ods_report(&workbook(coloured_kinds(&themed, Color::Theme(4, 0))), &|_, _| String::new()).expect("a writable workbook");
    let Some(xlsx) = libreoffice_xlsx("theme-colours", &bytes) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH and GRIDCRAFT_ODS_PROFILE, with soffice on the PATH");
        return;
    };
    let (wb, _) = read_xlsx(&xlsx).expect("LibreOffice's XLSX reads");
    // The seven cell kinds state the white font and the accent 2 fill; the scale and the bar state
    // accent 1 (and white for the scale's top stop).
    let cell = vec![Color::Rgb(0xFFFFFF), Color::Rgb(0xE97132)];
    let want = vec![
        cell.clone(),
        cell.clone(),
        cell.clone(),
        cell.clone(),
        cell.clone(),
        cell.clone(),
        cell,
        vec![Color::Rgb(0x156082), Color::Rgb(0xFFFFFF)],
        vec![Color::Rgb(0x156082)],
    ];
    let got: Vec<Vec<Color>> = wb.sheets[0].cond_formats.iter().map(colours_of).collect();
    assert_eq!(got, want, "LibreOffice's reading of each format");
}

/// The `content.xml` of an ODS file, as text.
fn content_xml(bytes: &[u8]) -> String {
    let mut package = craft_odf::Package::open(bytes, &craft_odf::Limits::DEFAULT).expect("a package");
    String::from_utf8(package.read("content.xml").expect("read").expect("content.xml")).expect("UTF-8")
}

#[test]
fn a_quote_in_a_text_rule_is_written_doubled_and_reads_back_as_one() {
    let formats = numbered(vec![
        format(&["A1:A3"], CfRule::ContainsText { text: "a\"b".into(), style: Box::new(red()) }, false),
        format(&["B1:B3"], CfRule::NotContainsText { text: "\"".into(), style: Box::new(red()) }, false),
        format(&["C1:C3"], CfRule::BeginsWith { text: "\"x".into(), style: Box::new(red()) }, false),
        format(&["D1:D3"], CfRule::EndsWith { text: "y\"".into(), style: Box::new(red()) }, false),
    ]);
    let (bytes, warnings) = write_ods_report(&workbook(formats.clone()), &|_, _| String::new()).expect("a writable workbook");
    assert!(!warnings.iter().any(|w| w.contains("conditional")), "{warnings:#?}");
    // OpenFormula spells a quote inside a text literal as two quotes, so LibreOffice reads the rule as written.
    let content = content_xml(&bytes);
    assert!(content.contains("contains-text(&quot;a&quot;&quot;b&quot;)"), "{content}");
    assert!(content.contains("not-contains-text(&quot;&quot;&quot;&quot;)"), "{content}");
    let (back, _) = read(&bytes);
    assert_eq!(back, formats);
}

#[test]
fn a_doubled_quote_in_a_text_value_reads_as_one_quote() {
    // The doubled spelling, and LibreOffice's own single-quote spelling of the same text.
    let sheet = r##"<calcext:conditional-formats><calcext:conditional-format calcext:target-range-address="Kinds.A1:Kinds.A3"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="contains-text(&quot;a&quot;&quot;b&quot;)" calcext:base-cell-address="Kinds.A1"/></calcext:conditional-format><calcext:conditional-format calcext:target-range-address="Kinds.B1:Kinds.B3"><calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="contains-text(&quot;c&quot;d&quot;)" calcext:base-cell-address="Kinds.B1"/></calcext:conditional-format></calcext:conditional-formats>"##;
    let (formats, warnings) = read(&package(sheet, LIBREOFFICE_STYLES));
    assert!(!warnings.iter().any(|w| w.contains("conditional")), "{warnings:#?}");
    let texts: Vec<&str> = formats
        .iter()
        .map(|f| match &f.rule {
            CfRule::ContainsText { text, .. } => text.as_str(),
            other => panic!("a contains-text rule: {other:?}"),
        })
        .collect();
    assert_eq!(texts, ["a\"b", "c\"d"]);
}

/// LibreOffice reads a quote inside a text rule of a written file as the quote the model holds.
#[test]
fn libreoffice_reads_a_quote_in_a_text_rule_of_a_written_ods_as_the_quote() {
    let formats = numbered(vec![
        format(&["A1:A3"], CfRule::ContainsText { text: "a\"b".into(), style: Box::new(red()) }, false),
        format(&["B1:B3"], CfRule::BeginsWith { text: "\"x".into(), style: Box::new(red()) }, false),
    ]);
    let (bytes, _) = write_ods_report(&workbook(formats), &|_, _| String::new()).expect("a writable workbook");
    let Some(xlsx) = libreoffice_xlsx("text-quotes", &bytes) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH and GRIDCRAFT_ODS_PROFILE, with soffice on the PATH");
        return;
    };
    let (wb, _) = read_xlsx(&xlsx).expect("LibreOffice's XLSX reads");
    let texts: Vec<String> = wb.sheets[0]
        .cond_formats
        .iter()
        .map(|f| match &f.rule {
            CfRule::ContainsText { text, .. } | CfRule::BeginsWith { text, .. } => text.clone(),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(texts, ["a\"b", "\"x"], "LibreOffice's reading of each text rule");
}

#[test]
fn a_conditional_style_keeps_its_number_format() {
    let style = |code: &str| Style { num_fmt: NumFmt::new(code), ..Style::default() };
    let formats = numbered(vec![
        format(&["A1:A3"], CfRule::Errors { style: Box::new(style("0.00")) }, false),
        format(&["B1:B3"], CfRule::Unique { style: Box::new(style("[Red]0.0;-0.0")) }, false),
        format(&["C1:C3"], CfRule::Duplicate { style: Box::new(style("0.00")) }, false),
    ]);
    let (bytes, warnings) = write_ods_report(&workbook(formats.clone()), &|_, _| String::new()).expect("a writable workbook");
    assert!(warnings.is_empty(), "{warnings:#?}");
    assert_eq!(read(&bytes).0, formats);
}

#[test]
fn a_conditional_style_keeps_its_outline_shadow_and_indent() {
    // An outline and a shadow the rule states on, and an outline and a shadow it states off.
    let outlined = Style {
        font: Font { outline: true, shadow: true, ..Font::default() },
        align: Alignment { indent: 2, ..Alignment::default() },
        ..Style::default()
    };
    let stated_off = Style { dxf_stated: DxfStated { outline: true, shadow: true, ..DxfStated::default() }, ..Style::default() };
    let formats = numbered(vec![
        format(&["A1:A3"], CfRule::Errors { style: Box::new(outlined) }, false),
        format(&["B1:B3"], CfRule::Errors { style: Box::new(stated_off) }, false),
    ]);
    let (bytes, warnings) = write_ods_report(&workbook(formats.clone()), &|_, _| String::new()).expect("a writable workbook");
    assert!(!warnings.iter().any(|w| w.contains("conditional")), "{warnings:#?}");
    let (back, _) = read(&bytes);
    assert_eq!(back, formats);
}

#[test]
fn a_conditional_style_keeps_its_cell_protection() {
    let unlocked = Style { protection: Protection { locked: false, hidden: false }, ..Style::default() };
    let hidden = Style { protection: Protection { locked: true, hidden: true }, ..Style::default() };
    let formats = numbered(vec![
        format(&["A1:A3"], CfRule::Errors { style: Box::new(unlocked) }, false),
        format(&["B1:B3"], CfRule::Errors { style: Box::new(hidden) }, false),
    ]);
    let (bytes, warnings) = write_ods_report(&workbook(formats.clone()), &|_, _| String::new()).expect("a writable workbook");
    assert!(!warnings.iter().any(|w| w.contains("conditional")), "{warnings:#?}");
    let (back, _) = read(&bytes);
    assert_eq!(back, formats);
}

#[test]
fn condensed_and_extended_fonts_of_a_conditional_style_are_named() {
    // ODS has no font condense or extend: the save names them and writes the rest of the style.
    let styled = Style { font: Font { condense: true, extend: true, bold: true, ..Font::default() }, ..Style::default() };
    let (_, line) = write_with_losses(numbered(vec![format(&["A1:A3"], CfRule::Errors { style: Box::new(styled) }, false)]));
    assert!(line.contains("condensed and extended fonts"), "{line}");
}

/// LibreOffice reads the outline, shadow and indent of a written conditional style as the model holds them.
#[test]
fn libreoffice_reads_the_outline_shadow_and_indent_of_a_written_ods() {
    let styled = Style {
        font: Font { outline: true, shadow: true, ..Font::default() },
        align: Alignment { indent: 2, ..Alignment::default() },
        ..Style::default()
    };
    let formats = numbered(vec![format(&["A1:A3"], CfRule::Errors { style: Box::new(styled) }, false)]);
    let (bytes, _) = write_ods_report(&workbook(formats), &|_, _| String::new()).expect("a writable workbook");
    let Some(xlsx) = libreoffice_xlsx("dxf-effects", &bytes) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH and GRIDCRAFT_ODS_PROFILE, with soffice on the PATH");
        return;
    };
    let (wb, _) = read_xlsx(&xlsx).expect("LibreOffice's XLSX reads");
    let style = wb.sheets[0].cond_formats[0].rule.style().expect("a style");
    assert!(style.font.outline && style.font.shadow, "{style:#?}");
    assert_eq!(style.align.indent, 2, "{style:#?}");
}
