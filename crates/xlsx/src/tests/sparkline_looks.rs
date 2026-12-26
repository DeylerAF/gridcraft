//! How sparklines look and which cells a chart plots, written to XLSX and read back.

use std::io::Read;

use gridcraft_core::CellRef;
use gridcraft_model::{
    Anchor, Chart, ChartKind, Color, LegendPos, Plotted, Series, Sparkline, SparklineAxis, SparklineColors, SparklineEmpty, SparklineGroup,
    SparklineKind, SparklineLook, Workbook,
};

use crate::{read_ods, read_xlsx, write_ods_report, write_xlsx};

fn part(bytes: &[u8], name: &str) -> String {
    let mut out = String::new();
    zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap().by_name(name).unwrap().read_to_string(&mut out).unwrap();
    out
}

fn at(cell: &str) -> CellRef {
    CellRef::parse(cell).unwrap()
}

/// The sparklines, written and read back, and the group elements of the file.
fn through(sparklines: Vec<Sparkline>) -> (Vec<Sparkline>, String) {
    let mut wb = Workbook::new();
    wb.sheet_mut(0).unwrap().sparklines = sparklines;
    let bytes = write_xlsx(&wb).unwrap();
    let xml = part(&bytes, "xl/worksheets/sheet1.xml");
    let start = xml.find("<x14:sparklineGroup ").unwrap();
    let groups = xml[start..xml.find("</x14:sparklineGroups>").unwrap()].to_string();
    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    (back.sheet(0).unwrap().sparklines.clone(), groups)
}

#[test]
fn a_group_keeps_all_that_excel_says_of_its_sparklines() {
    let mut line = Sparkline::new(at("G1"), "Sheet1!A1:E1", SparklineKind::Line, Color::Theme(4, 0));
    line.markers = true;
    line.group = Some(SparklineGroup {
        id: 0,
        minimum: Some(SparklineAxis::Group),
        maximum: Some(SparklineAxis::Custom(Some(9.5))),
        empty: Some(SparklineEmpty::Span),
        display_hidden: Some(true),
    });
    line.set_look(SparklineLook {
        weight: 2.25,
        high: true,
        low: true,
        first: true,
        last: true,
        negative: true,
        axis: true,
        right_to_left: true,
        dates: Some("Sheet1!A2:E2".into()),
        colors: SparklineColors {
            high: Some(Color::Rgb(0x112233)),
            low: Some(Color::Theme(5, -250)),
            first: Some(Color::Theme(6, 0)),
            last: Some(Color::Theme(7, 400)),
            negative: Some(Color::Rgb(0xD00000)),
            axis: Some(Color::Rgb(0)),
            markers: Some(Color::Rgb(0x445566)),
        },
    });
    let mut other = line.clone();
    (other.cell, other.source) = (at("G2"), "Sheet1!A3:E3".into());
    let (back, xml) = through(vec![line.clone(), other.clone()]);
    assert_eq!(back, [line, other]);
    assert_eq!(xml.matches("<x14:sparklineGroup ").count(), 1, "{xml}");
    // in the order of the schema
    let order = [
        "<x14:colorSeries theme=\"4\"/>",
        "<x14:colorNegative rgb=\"FFD00000\"/>",
        "<x14:colorAxis rgb=\"FF000000\"/>",
        "<x14:colorMarkers rgb=\"FF445566\"/>",
        "<x14:colorFirst theme=\"6\"/>",
        "<x14:colorLast theme=\"7\" tint=\"0.4\"/>",
        "<x14:colorHigh rgb=\"FF112233\"/>",
        "<x14:colorLow theme=\"5\" tint=\"-0.25\"/>",
        "<xm:f>Sheet1!A2:E2</xm:f>",
        "<x14:sparklines>",
    ];
    assert!(xml.contains(&order.concat()), "{xml}");
    for flag in ["lineWeight=\"2.25\"", "dateAxis=\"1\"", "displayXAxis=\"1\"", "rightToLeft=\"1\"", "displayHidden=\"1\""] {
        assert!(xml.contains(flag), "{flag}: {xml}");
    }
}

#[test]
fn a_sparkline_with_the_look_of_its_kind_says_only_that_columns_below_zero_are_red() {
    let line = Sparkline::new(at("G1"), "Sheet1!A1:E1", SparklineKind::Line, Color::Rgb(0x376092));
    let column = Sparkline::new(at("G2"), "Sheet1!A1:E1", SparklineKind::Column, Color::Rgb(0x376092));
    let (back, xml) = through(vec![line.clone(), column.clone()]);
    assert_eq!(back, [line, column]);
    let groups: Vec<&str> = xml.split("<x14:sparklineGroup ").skip(1).collect();
    assert!(groups[0].starts_with("displayEmptyCellsAs=\"gap\"><x14:colorSeries rgb=\"FF376092\"/><x14:sparklines>"), "{}", groups[0]);
    assert!(groups[1].contains(" negative=\"1\"") && groups[1].contains("<x14:colorNegative rgb=\"FFD64F45\"/>"), "{}", groups[1]);
    // columns that are not told to set them off are all of one colour
    let mut plain = Sparkline::new(at("G2"), "Sheet1!A1:E1", SparklineKind::Column, Color::Rgb(0x376092));
    plain.set_look(SparklineLook::default());
    let (back, xml) = through(vec![plain.clone()]);
    assert_eq!(back, [plain]);
    assert!(!xml.contains("negative"), "{xml}");
}

#[test]
fn dates_and_widths_that_say_nothing_are_not_kept() {
    let mut sp = Sparkline::new(at("G1"), "Sheet1!A1:E1", SparklineKind::Line, Color::Rgb(0x376092));
    sp.set_look(SparklineLook { weight: f64::NAN, ..SparklineLook::default() });
    let (back, xml) = through(vec![sp]);
    assert_eq!(back[0].looks(), SparklineLook::default());
    assert!(!xml.contains("lineWeight"), "{xml}");
}

fn chart(plotted: Plotted) -> Chart {
    let series = vec![Series { values: "Sheet1!$A$1:$A$4".into(), ..Default::default() }];
    Chart {
        id: 1,
        kind: ChartKind::Line,
        anchor: Anchor { width: 320.0, height: 200.0, ..Anchor::default() },
        title: None,
        series,
        legend: LegendPos::None,
        data_labels: false,
        data_table: None,
        gridlines: true,
        style: Chart::DEFAULT_STYLE,
        hole_size: 50,
        first_slice_angle: 0,
        x_title: None,
        y_title: None,
        y2_title: None,
        source: None,
        by_rows: false,
        pivot: None,
        plotted,
        text: Default::default(),
        axes: Default::default(),
        bars: Default::default(),
        vary: None,
    }
}

#[test]
fn a_chart_keeps_whether_it_plots_hidden_cells_and_how_the_empty_ones() {
    for hidden in [false, true] {
        for blanks in [SparklineEmpty::Gap, SparklineEmpty::Zero, SparklineEmpty::Span] {
            let plotted = Plotted { hidden, blanks, ..Plotted::default() };
            let mut wb = Workbook::new();
            wb.sheet_mut(0).unwrap().charts.push(chart(plotted));
            let (back, _) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
            assert_eq!(back.sheet(0).unwrap().charts[0].plotted, plotted);
            let (bytes, warnings) = write_ods_report(&wb, &|_, _| String::new()).unwrap();
            assert!(warnings.is_empty(), "{warnings:?}");
            let (back, _) = read_ods(&bytes).unwrap();
            assert_eq!(back.sheet(0).unwrap().charts[0].plotted, plotted);
        }
    }
}

/// What a file leaves out: hidden cells are not plotted, and an element without a value is a zero, as
/// the schema says.
#[test]
fn a_chart_that_does_not_say_which_cells_it_plots() {
    let read = |end: &str| {
        let xml = format!(
            "<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart><c:plotArea><c:lineChart><c:ser><c:val><c:numRef><c:f>Sheet1!$A$1:$A$4</c:f></c:numRef></c:val></c:ser></c:lineChart></c:plotArea>{end}</c:chart></c:chartSpace>"
        );
        crate::chart::read_chart(&crate::xml::parse(xml.as_bytes()).unwrap()).unwrap().0.plotted
    };
    assert_eq!(read(""), Plotted::default());
    let zero = Plotted { hidden: false, blanks: SparklineEmpty::Zero, ..Plotted::default() };
    assert_eq!(read("<c:plotVisOnly/><c:dispBlanksAs/>"), zero);
    assert_eq!(
        read("<c:plotVisOnly val=\"0\"/><c:dispBlanksAs val=\"span\"/>"),
        Plotted { hidden: true, blanks: SparklineEmpty::Span, ..Plotted::default() }
    );
    assert_eq!(read("<c:dispBlanksAs val=\"what\"/>"), Plotted::default());
}
