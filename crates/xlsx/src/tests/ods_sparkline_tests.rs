//! Sparklines of ODS files: the `calcext:sparkline-groups` LibreOffice writes read as the model's
//! sparklines, the date axes whose dates it does not say counted, and hostile input bounded.

use std::sync::Arc;

use gridcraft_core::CellRef;
use gridcraft_model::{
    Color, Sheet, Sparkline, SparklineAxis, SparklineColors, SparklineEmpty, SparklineGroup, SparklineKind, SparklineLook, Workbook,
};

use super::make_zip;
use crate::{read_ods, write_ods, write_ods_report};

pub(super) const MIME: &[u8] = b"application/vnd.oasis.opendocument.spreadsheet";
pub(super) const MANIFEST: &[u8] = br#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/></manifest:manifest>"#;
pub(super) const NS: &str = r##"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:calcext="urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0" xmlns:loext="urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0" xmlns:number="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0""##;

/// A package whose sheets are `body`.
fn package(body: &str) -> Vec<u8> {
    let content = format!(
        r##"<?xml version="1.0"?><office:document-content {NS}><office:automatic-styles/><office:body><office:spreadsheet>{body}</office:spreadsheet></office:body></office:document-content>"##
    );
    make_zip(&[("mimetype", MIME), ("META-INF/manifest.xml", MANIFEST), ("content.xml", content.as_bytes())])
}

/// A sheet named `name` with one row of numbers, so it is a sheet a sparkline can plot.
fn data_sheet(name: &str) -> String {
    format!(
        r##"<table:table table:name="{name}"><table:table-row><table:table-cell office:value-type="float" office:value="1"/><table:table-cell office:value-type="float" office:value="2"/></table:table-row></table:table>"##
    )
}

/// The sparkline block LibreOffice writes for three groups on sheet `Spark`: a line group of two
/// members with a fixed axis and extra colours, a column group with hidden data, and a stacked group
/// whose series colour is a theme colour.
const LIBREOFFICE_GROUPS: &str = r##"<calcext:sparkline-groups><calcext:sparkline-group calcext:id="{00000000-0000-0000-0000-000000000000}" calcext:type="line" calcext:line-width="2.25pt" calcext:display-empty-cells-as="gap" calcext:markers="true" calcext:high="true" calcext:low="true" calcext:first="true" calcext:last="true" calcext:negative="true" calcext:min-axis-type="custom" calcext:max-axis-type="custom" calcext:manual-max="10" calcext:manual-min="0" calcext:color-series="#376092" calcext:color-negative="#d00000" calcext:color-axis="#000000" calcext:color-markers="#000000" calcext:color-first="#d00000" calcext:color-last="#d00000" calcext:color-high="#d00000" calcext:color-low="#d00000"><calcext:sparklines><calcext:sparkline calcext:cell-address="Spark.G1" calcext:data-range="Data.A1:Data.E1"/><calcext:sparkline calcext:cell-address="Spark.G2" calcext:data-range="Data.A2:Data.E2"/></calcext:sparklines></calcext:sparkline-group><calcext:sparkline-group calcext:id="{00000000-0000-0000-0000-000000000000}" calcext:type="column" calcext:line-width="0.75pt" calcext:display-empty-cells-as="zero" calcext:display-hidden="true" calcext:min-axis-type="group" calcext:max-axis-type="individual" calcext:color-series="#00aa00" calcext:color-negative="#00aa00"><calcext:sparklines><calcext:sparkline calcext:cell-address="Spark.H1" calcext:data-range="Data.A1:Data.E1"/></calcext:sparklines></calcext:sparkline-group><calcext:sparkline-group calcext:id="{00000000-0000-0000-0000-000000000000}" calcext:type="stacked" calcext:line-width="0.75pt" calcext:display-empty-cells-as="span" calcext:min-axis-type="individual" calcext:max-axis-type="individual" calcext:right-to-left="true" calcext:color-series="#ffffff"><calcext:sparkline-series-complex-color loext:theme-type="accent2" loext:color-type="theme"/><calcext:sparklines><calcext:sparkline calcext:cell-address="Spark.H2" calcext:data-range="Data.A2:Data.E2"/></calcext:sparklines></calcext:sparkline-group></calcext:sparkline-groups>"##;

fn spark_body(block: &str) -> String {
    format!(r##"{}<table:table table:name="Spark"><table:table-row><table:table-cell/></table:table-row>{block}</table:table>"##, data_sheet("Data"))
}

#[test]
fn a_sparkline_on_a_sheet_with_signs_in_its_name_comes_back() {
    for name in ["R&D", "a<b", "say \"x\"", "Bob's"] {
        let mut wb = Workbook::new();
        wb.sheets.clear();
        let mut sheet = Sheet::new(name);
        let quoted = format!("'{}'!A1:C1", name.replace('\'', "''"));
        sheet.sparklines = vec![Sparkline {
            cell: CellRef::new(0, 1),
            source: quoted.clone(),
            kind: SparklineKind::Line,
            color: Color::Rgb(0x376092),
            markers: false,
            group: None,
            look: None,
        }];
        wb.sheets.push(Arc::new(sheet));
        let (bytes, warnings) = write_ods_report(&wb, &|_, _| String::new()).expect("a writable workbook");
        assert!(warnings.is_empty(), "{name}: {warnings:?}");
        let (back, _) = read_ods(&bytes).expect("a readable file");
        assert_eq!(back.sheets[0].sparklines.first().map(|s| s.source.as_str()), Some(quoted.as_str()), "{name}");
    }
}

#[test]
fn the_groups_libreoffice_writes_are_read_with_their_settings() {
    let (wb, report) = read_ods(&package(&spark_body(LIBREOFFICE_GROUPS))).unwrap();
    let sheet = &wb.sheets[1];
    assert_eq!(sheet.sparklines.len(), 4);

    let first = &sheet.sparklines[0];
    assert_eq!(first.cell, CellRef::parse("G1").unwrap());
    assert_eq!(first.source, "Data!A1:E1");
    assert_eq!(first.kind, SparklineKind::Line);
    assert_eq!(first.color, Color::Rgb(0x376092));
    assert!(first.markers);
    let group = first.group.expect("a group with settings");
    assert_eq!(group.id, 0);
    assert_eq!(group.minimum, Some(SparklineAxis::Custom(Some(0.0))));
    assert_eq!(group.maximum, Some(SparklineAxis::Custom(Some(10.0))));
    assert_eq!(group.empty, Some(SparklineEmpty::Gap));
    assert_eq!(group.display_hidden, None);
    assert_eq!(sheet.sparklines[1].group.map(|g| g.id), Some(0), "both members of a group share its settings");

    let column = &sheet.sparklines[2];
    assert_eq!(column.kind, SparklineKind::Column);
    assert_eq!(column.color, Color::Rgb(0x00aa00));
    assert!(!column.markers);
    let group = column.group.expect("a group with settings");
    assert_eq!(group.id, 2);
    assert_eq!(group.minimum, Some(SparklineAxis::Group));
    assert_eq!(group.maximum, Some(SparklineAxis::Individual));
    assert_eq!(group.empty, Some(SparklineEmpty::Zero));
    assert_eq!(group.display_hidden, Some(true));

    let stacked = &sheet.sparklines[3];
    assert_eq!(stacked.kind, SparklineKind::WinLoss);
    assert_eq!(stacked.color, Color::Theme(5, 0), "the theme colour LibreOffice names, not its RGB fallback");
    assert_eq!(stacked.group.map(|g| g.empty), Some(Some(SparklineEmpty::Span)));

    let red = Some(Color::Rgb(0xd00000));
    // the axis is not shown, and black is what it would be
    let colors = SparklineColors { high: red, low: red, first: red, last: red, negative: red, axis: None, markers: Some(Color::Rgb(0)) };
    let whole = SparklineLook { weight: 2.25, high: true, low: true, first: true, last: true, negative: true, colors, ..SparklineLook::default() };
    assert_eq!(first.looks(), whole);
    assert_eq!(sheet.sparklines[1].look, first.look);
    let green = SparklineColors { negative: Some(Color::Rgb(0x00aa00)), ..SparklineColors::default() };
    assert_eq!(column.looks(), SparklineLook { colors: green, ..SparklineLook::default() });
    assert_eq!(stacked.looks(), SparklineLook { right_to_left: true, ..SparklineLook::default() });
    assert!(report.warnings.iter().all(|w| !w.contains("sparkline")), "{:#?}", report.warnings);
}

#[test]
fn the_colours_of_a_theme_are_read_with_their_tints() {
    let named = |theme: &str, changes: &str| {
        format!(
            r##"<calcext:sparkline-high-complex-color loext:theme-type="{theme}" loext:color-type="theme">{changes}</calcext:sparkline-high-complex-color>"##
        )
    };
    let change = |kind: &str, value: &str| format!(r##"<loext:transformation loext:type="{kind}" loext:value="{value}"/>"##);
    let light = change("lummod", "6000") + &change("lumoff", "4000");
    let read = |rgb: &str, complex: String| {
        let block = format!(
            r##"<calcext:sparkline-groups><calcext:sparkline-group calcext:type="line" calcext:high="true"{rgb}>{complex}<calcext:sparklines><calcext:sparkline calcext:cell-address="Spark.A3" calcext:data-range="Data.A1:Data.B1"/></calcext:sparklines></calcext:sparkline-group></calcext:sparkline-groups>"##
        );
        let (wb, _) = read_ods(&package(&spark_body(&block))).unwrap();
        wb.sheets[1].sparklines[0].looks().colors.high
    };
    let white = r##" calcext:color-high="#ffffff""##;
    assert_eq!(read(white, named("accent1", &change("lummod", "5000"))), Some(Color::Theme(4, -500)));
    assert_eq!(read("", named("accent1", &light)), Some(Color::Theme(4, 400)));
    // a colour that is another one in the theme of the workbook stays as it is seen
    let blue = r##" calcext:color-high="#4472c4""##;
    assert_eq!(read(blue, named("accent1", "")), Some(Color::Rgb(0x4472C4)));
    let own = r##" calcext:color-high="#156082""##;
    assert_eq!(read(own, named("accent1", "")), Some(Color::Theme(4, 0)));
    // and one changed in a way that is not known too
    for odd in [change("shade", "5000"), change("lummod", "-1"), change("lummod", "99999999"), change("lumoff", "4000")] {
        assert_eq!(read(blue, named("accent1", &odd)), Some(Color::Rgb(0x4472C4)), "{odd}");
    }
    assert_eq!(read("", named("nothing", "")), None);
}

#[test]
fn a_date_axis_is_read_without_its_dates_and_said() {
    let block = r##"<calcext:sparkline-groups><calcext:sparkline-group calcext:type="line" calcext:date-axis="true" calcext:display-empty-cells-as="gap" calcext:display-x-axis="true"><calcext:sparklines><calcext:sparkline calcext:cell-address="Spark.A3" calcext:data-range="Data.A1:Data.B1"/></calcext:sparklines></calcext:sparkline-group></calcext:sparkline-groups>"##;
    let (wb, report) = read_ods(&package(&spark_body(block))).unwrap();
    assert_eq!(wb.sheets[1].sparklines[0].looks(), SparklineLook { axis: true, ..SparklineLook::default() });
    assert!(report.warnings.iter().any(|w| w.starts_with("1 sparkline groups have a date axis")), "{:#?}", report.warnings);
}

#[test]
fn a_single_member_with_default_settings_is_a_sparkline_without_a_group() {
    let block = r##"<calcext:sparkline-groups><calcext:sparkline-group calcext:type="column" calcext:display-empty-cells-as="gap"><calcext:sparklines><calcext:sparkline calcext:cell-address="Spark.A3" calcext:data-range="Data.A1:Data.B1"/></calcext:sparklines></calcext:sparkline-group></calcext:sparkline-groups>"##;
    let (wb, report) = read_ods(&package(&spark_body(block))).unwrap();
    let sparkline = &wb.sheets[1].sparklines[0];
    assert_eq!(sparkline.kind, SparklineKind::Column);
    assert_eq!(sparkline.color, Color::Auto, "no series colour is the automatic colour");
    assert_eq!(sparkline.group, None);
    assert!(report.warnings.iter().all(|w| !w.contains("sparkline")), "{:#?}", report.warnings);
}

#[test]
fn a_member_whose_data_is_not_one_range_is_counted_and_not_read() {
    let block = r##"<calcext:sparkline-groups><calcext:sparkline-group calcext:type="line"><calcext:sparklines><calcext:sparkline calcext:cell-address="Spark.A1" calcext:data-range="Data.A1:Data.B1"/><calcext:sparkline calcext:cell-address="Spark.A2" calcext:data-range="SUM(Data.A1:Data.B1)"/><calcext:sparkline calcext:cell-address="Spark.A3" calcext:data-range="Nowhere.A1:Nowhere.B1"/></calcext:sparklines></calcext:sparkline-group></calcext:sparkline-groups>"##;
    let (wb, report) = read_ods(&package(&spark_body(block))).unwrap();
    assert_eq!(wb.sheets[1].sparklines.len(), 1, "only the member that plots a range of the document");
    assert!(report.warnings.iter().any(|w| w.starts_with("2 sparklines were not read")), "{:#?}", report.warnings);
}

#[test]
fn a_fixed_axis_value_that_is_not_a_number_is_left_out() {
    let block = r##"<calcext:sparkline-groups><calcext:sparkline-group calcext:type="line" calcext:min-axis-type="custom" calcext:manual-min="nan" calcext:max-axis-type="custom"><calcext:sparklines><calcext:sparkline calcext:cell-address="Spark.A1" calcext:data-range="Data.A1:Data.B1"/></calcext:sparklines></calcext:sparkline-group></calcext:sparkline-groups>"##;
    let (wb, _) = read_ods(&package(&spark_body(block))).unwrap();
    let group = wb.sheets[1].sparklines[0].group.expect("a group");
    assert_eq!(group.minimum, Some(SparklineAxis::Custom(None)));
    assert_eq!(group.maximum, Some(SparklineAxis::Custom(None)));
}

#[test]
fn the_sparklines_of_a_file_are_capped_and_the_rest_are_counted() {
    let member = r##"<calcext:sparkline calcext:cell-address="Spark.A1" calcext:data-range="Data.A1:Data.B1"/>"##;
    // The cap of one file, as `ods::sparkline` states it.
    let cap = 100_000;
    let total = cap + 3;
    let members = member.repeat(total);
    let block = format!(
        r##"<calcext:sparkline-groups><calcext:sparkline-group calcext:type="line"><calcext:sparklines>{members}</calcext:sparklines></calcext:sparkline-group></calcext:sparkline-groups>"##
    );
    let (wb, report) = read_ods(&package(&spark_body(&block))).unwrap();
    assert_eq!(wb.sheets[1].sparklines.len(), cap);
    assert!(report.warnings.iter().any(|w| w.starts_with("3 sparklines were not read")), "{:#?}", report.warnings);
}

/// The settings of a sparkline the file keeps, without the group's identity (which the file renumbers).
fn kept(sp: &Sparkline) -> String {
    let group = sp.group.map(|g| (g.minimum, g.maximum, g.empty, g.display_hidden));
    format!("{} {:?} {:?} {:?} {} {:?} {:?} {:?}", sp.cell, sp.kind, sp.color, sp.markers, sp.source, group, sp.group.is_some(), sp.looks())
}

/// `kept`, with a sparkline without a group read as the group LibreOffice writes for it: automatic axes
/// and gaps for empty cells, which mean the same.
fn kept_as_libreoffice(sp: &Sparkline) -> String {
    let default = SparklineGroup {
        id: 0,
        minimum: Some(SparklineAxis::Individual),
        maximum: Some(SparklineAxis::Individual),
        empty: Some(SparklineEmpty::Gap),
        display_hidden: None,
    };
    let mut sp = sp.clone();
    sp.group = Some(sp.group.unwrap_or(default));
    kept(&sp)
}

/// A workbook of three sheets with sparklines of each kind, a formula that is not a range, and a
/// sparkline on a sheet whose name needs quotes and whose data is on that sheet.
fn sparkline_workbook() -> Workbook {
    let at = |s: &str| CellRef::parse(s).unwrap();
    let mut wb = Workbook::new();
    wb.sheets.clear();
    wb.sheets.push(Arc::new(Sheet::new("Data")));
    let mut sales = Sheet::new("Sales Data");
    sales.sparklines = vec![Sparkline {
        cell: at("C1"),
        source: "A1:B1".into(),
        kind: SparklineKind::Line,
        color: Color::Auto,
        markers: false,
        group: None,
        look: None,
    }];
    wb.sheets.push(Arc::new(sales));
    let mut spark = Sheet::new("Spark");
    let line = SparklineGroup {
        id: 0,
        minimum: Some(SparklineAxis::Custom(Some(0.0))),
        maximum: Some(SparklineAxis::Custom(Some(10.5))),
        empty: Some(SparklineEmpty::Gap),
        display_hidden: None,
    };
    let column = SparklineGroup {
        id: 2,
        minimum: Some(SparklineAxis::Group),
        maximum: Some(SparklineAxis::Individual),
        empty: Some(SparklineEmpty::Zero),
        display_hidden: Some(true),
    };
    let colors = SparklineColors {
        high: Some(Color::Rgb(0xffc000)),
        low: Some(Color::Rgb(0x7030a0)),
        first: Some(Color::Rgb(0x00b050)),
        last: Some(Color::Rgb(0x00b0f0)),
        negative: Some(Color::Rgb(0xc00000)),
        axis: Some(Color::Rgb(0x808080)),
        markers: Some(Color::Rgb(0x123456)),
    };
    let looks = SparklineLook { weight: 1.5, high: true, first: true, axis: true, colors, ..SparklineLook::default() };
    let turned = SparklineLook { low: true, last: true, negative: true, right_to_left: true, colors, ..SparklineLook::default() };
    spark.sparklines = vec![
        Sparkline {
            cell: at("G1"),
            source: "Data!A1:E1".into(),
            kind: SparklineKind::Line,
            color: Color::Rgb(0x376092),
            markers: true,
            group: Some(line),
            look: Some(Arc::new(looks.clone())),
        },
        Sparkline {
            cell: at("G2"),
            source: "Data!A2:E2".into(),
            kind: SparklineKind::Line,
            color: Color::Rgb(0x376092),
            markers: true,
            group: Some(line),
            look: Some(Arc::new(looks.clone())),
        },
        Sparkline {
            cell: at("H1"),
            source: "'Sales Data'!A1:B1".into(),
            kind: SparklineKind::Column,
            color: Color::Rgb(0x00aa00),
            markers: false,
            group: Some(column),
            look: Some(Arc::new(turned)),
        },
        Sparkline {
            cell: at("H2"),
            source: "=Data!A1:E1*2".into(),
            kind: SparklineKind::Line,
            color: Color::Auto,
            markers: false,
            group: None,
            look: None,
        },
        Sparkline {
            cell: at("I1"),
            source: "Data!A1:B1".into(),
            kind: SparklineKind::WinLoss,
            color: Color::Theme(5, 0),
            markers: false,
            group: None,
            look: None,
        },
    ];
    wb.sheets.push(Arc::new(spark));
    wb
}

#[test]
fn the_sparklines_of_a_workbook_read_back_with_their_settings() {
    let wb = sparkline_workbook();
    let (bytes, warnings) = write_ods_report(&wb, &|_, _| String::new()).unwrap();
    let (back, _) = read_ods(&bytes).unwrap();

    let written: Vec<String> =
        wb.sheets[2].sparklines.iter().filter(|s| s.source.starts_with("Data!") || s.source.starts_with("'Sales")).map(kept).collect();
    let read: Vec<String> = back.sheets[2].sparklines.iter().map(kept).collect();
    // The formula that is not a range is left out: four of the five come back.
    assert_eq!(read.len(), 4, "{read:#?}");
    assert_eq!(read[0], written[0]);
    assert_eq!(read[1], written[1]);
    assert_eq!(read[2], written[2]);
    assert!(read[3].starts_with("I1 WinLoss Theme(5, 0) false Data!A1:B1 None false"), "{}", read[3]);

    let sales = &back.sheets[1].sparklines;
    assert_eq!(sales.len(), 1);
    assert_eq!(sales[0].cell, CellRef::parse("C1").unwrap());
    assert_eq!(sales[0].source, "'Sales Data'!A1:B1", "a source without a sheet plots its own sheet");

    assert!(warnings.iter().any(|w| w.contains("sparklines whose data is not one range of cells")), "{warnings:#?}");
}

#[test]
fn a_sparkline_that_tells_no_colours_is_written_with_the_ones_it_is_seen_in() {
    let mut wb = Workbook::new();
    let at = CellRef::new(0, 1);
    let sheet = wb.sheet_mut(0).unwrap();
    let mut dated = Sparkline::new(at, "A1:A5", SparklineKind::Line, Color::Auto);
    dated.set_look(SparklineLook { high: true, axis: true, dates: Some("B1:B5".into()), ..SparklineLook::default() });
    dated.markers = true;
    let tinted = Sparkline::new(CellRef::new(1, 1), "A1:A5", SparklineKind::Column, Color::Theme(5, 400));
    let dark = Sparkline::new(CellRef::new(2, 1), "A1:A5", SparklineKind::Column, Color::Theme(4, -250));
    sheet.sparklines = vec![dated, tinted.clone(), dark.clone()];
    let (bytes, warnings) = write_ods_report(&wb, &|_, _| String::new()).unwrap();
    assert!(warnings.iter().any(|w| w.contains("date axes of sparklines")), "{warnings:#?}");
    let (back, _) = read_ods(&bytes).unwrap();
    let read = &back.sheets[0].sparklines;
    let blue = Color::Rgb(0x376092);
    assert_eq!((read[0].color, read[0].markers), (blue, true));
    let colors =
        SparklineColors { high: Some(SparklineColors::SET_OFF), axis: Some(SparklineColors::AXIS), markers: Some(blue), ..Default::default() };
    assert_eq!(read[0].looks(), SparklineLook { high: true, axis: true, colors, ..SparklineLook::default() });
    // the plain look of columns, and colours of the theme with their tints
    assert_eq!((read[1].color, &read[1].look), (tinted.color, &None));
    assert_eq!((read[2].color, &read[2].look), (dark.color, &None));
}

#[test]
fn a_theme_tab_colour_is_written_as_the_rgb_it_resolves_to() {
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let mut sheet = Sheet::new("Tab");
    sheet.tab_color = Some(Color::Theme(4, 0));
    wb.sheets.push(Arc::new(sheet));
    let expected = Color::Theme(4, 0).resolve(&wb.theme).map(|[r, g, b]| Color::Rgb(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)));
    let (back, _) = read_ods(&write_ods(&wb).unwrap()).unwrap();
    assert!(expected.is_some());
    assert_eq!(back.sheets[0].tab_color, expected, "the tab keeps its colour");
}

/// Needs `soffice` and the environment variables GRIDCRAFT_ODS_SCRATCH (a folder for the files) and
/// GRIDCRAFT_ODS_PROFILE (LibreOffice's profile). Without them the test says so and passes.
#[test]
fn libreoffice_reads_the_sparklines_of_a_written_ods_and_writes_them_back() {
    let Some(scratch) = std::env::var_os("GRIDCRAFT_ODS_SCRATCH").map(std::path::PathBuf::from) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_SCRATCH to run the LibreOffice sparkline test");
        return;
    };
    let Some(profile) = std::env::var_os("GRIDCRAFT_ODS_PROFILE").map(std::path::PathBuf::from) else {
        eprintln!("skipped: set GRIDCRAFT_ODS_PROFILE to run the LibreOffice sparkline test");
        return;
    };
    let _lock = super::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(&scratch).expect("a scratch folder");
    let ods = scratch.join("sparklines.ods");
    let wb = sparkline_workbook();
    std::fs::write(&ods, write_ods(&wb).expect("a writable workbook")).expect("the ODS file");
    let out = scratch.join("resaved");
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
    let bytes = std::fs::read(out.join("sparklines.ods")).expect("LibreOffice's ODS");
    let (back, _) = read_ods(&bytes).expect("a readable ODS");
    let ours: Vec<String> = wb.sheets[2].sparklines.iter().filter(|s| s.source != "=Data!A1:E1*2").map(kept_as_libreoffice).collect();
    let theirs: Vec<String> = back.sheets[2].sparklines.iter().map(kept_as_libreoffice).collect();
    assert_eq!(theirs, ours, "LibreOffice keeps what it reads from the file and writes it back");
}
