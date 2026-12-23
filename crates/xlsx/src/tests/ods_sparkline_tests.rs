//! Sparklines of ODS files: the `calcext:sparkline-groups` LibreOffice writes read as the model's
//! sparklines, the settings the model cannot hold counted, and hostile input bounded.

use gridcraft_core::CellRef;
use gridcraft_model::{Color, SparklineAxis, SparklineEmpty, SparklineKind};

use super::make_zip;
use crate::read_ods;

const MIME: &[u8] = b"application/vnd.oasis.opendocument.spreadsheet";
const MANIFEST: &[u8] = br#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/></manifest:manifest>"#;
const NS: &str = r##"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:calcext="urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0" xmlns:loext="urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0""##;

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

    // Each group states a setting the model does not hold: the colours and flags of the first, the
    // negative colour of the second, the right-to-left flag of the third.
    let settings: Vec<&String> = report.warnings.iter().filter(|w| w.contains("sparkline groups keep settings")).collect();
    assert_eq!(settings.len(), 1, "{:#?}", report.warnings);
    assert!(settings[0].starts_with("3 sparkline groups"), "{}", settings[0]);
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
