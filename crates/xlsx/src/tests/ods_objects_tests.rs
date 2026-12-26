//! Pictures, charts and shapes of OpenDocument spreadsheets: what the reader takes from a file and
//! what the writer puts into one, checked on files made by hand, on the writer's own output and,
//! where LibreOffice is on the PATH, on its conversions.

use std::sync::Arc;

use crate::{read_ods, write_ods, write_ods_report};
use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::{
    Anchor, Cell, Chart, ChartKind, Color, Image, LegendPos, Series, Shape, ShapeFormat, ShapeGeometry, ShapeKind, ShapeTextAlign, ShapeTextAnchor,
    Sheet, StyleId, Validation, ValidationKind, Workbook,
};

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let mut body = kind.to_vec();
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend(crc32(&body).to_be_bytes());
}

/// A valid PNG of one colour: 8-bit RGB scanlines in stored (uncompressed) deflate blocks.
pub(crate) fn png(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut raw = Vec::new();
    for _ in 0..height.max(1) {
        raw.push(0);
        raw.extend(std::iter::repeat_n(rgb, width.max(1) as usize).flatten());
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, block) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        let len = block.len() as u16;
        z.extend(len.to_le_bytes());
        z.extend((!len).to_le_bytes());
        z.extend_from_slice(block);
    }
    z.extend(adler32(&raw).to_be_bytes());
    let mut ihdr = Vec::new();
    ihdr.extend(width.max(1).to_be_bytes());
    ihdr.extend(height.max(1).to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"IDAT", &z);
    png_chunk(&mut out, b"IEND", &[]);
    out
}

pub(super) fn at(cell: &str) -> CellRef {
    CellRef::parse(cell).expect("a cell address")
}

/// An anchor at `cell`, with its size in pixels (the model's unit).
fn anchor(cell: &str, width: f32, height: f32) -> Anchor {
    Anchor { cell: at(cell), dx: 0.0, dy: 0.0, width, height, ..Default::default() }
}

fn put(sheet: &mut Sheet, cell: &str, value: Value) {
    sheet.cells.set(at(cell), Cell { value, formula: None, style: StyleId::DEFAULT, py: None, rich: None });
}

pub(super) fn series(name: &str, categories: &str, values: &str) -> Series {
    Series { name: Some(name.into()), categories: Some(categories.into()), values: values.into(), ..Default::default() }
}

pub(super) fn chart(id: u32, kind: ChartKind, cell: &str, title: Option<&str>, series: Vec<Series>) -> Chart {
    Chart {
        id,
        kind,
        anchor: anchor(cell, 300.0, 200.0),
        title: title.map(str::to_string),
        series,
        legend: LegendPos::Bottom,
        data_labels: false,
        data_table: None,
        gridlines: true,
        style: Chart::DEFAULT_STYLE,
        hole_size: 75,
        first_slice_angle: 0,
        x_title: None,
        y_title: None,
        y2_title: None,
        source: None,
        by_rows: false,
        pivot: None,
        plotted: Default::default(),
        text: Default::default(),
        axes: Default::default(),
        bars: Default::default(),
        vary: None,
    }
}

fn shape(id: u32, kind: ShapeKind, cell: &str, fill: Color, text: &str) -> Shape {
    Shape {
        id,
        kind,
        anchor: anchor(cell, 120.0, 60.0),
        fill,
        line: Color::rgb(0x33, 0x33, 0x33),
        text: text.into(),
        format: ShapeFormat { font_size: Some(14.0), bold: true, ..Default::default() },
        rotation: 0.0,
        geometry: None,
        math: Default::default(),
    }
}

/// A sheet with a small table: regions, plan, actual and a size for each.
pub(super) fn data_sheet(name: &str) -> Sheet {
    let mut s = Sheet::new(name);
    for (cell, text) in [("A1", "Region"), ("B1", "Plan"), ("C1", "Actual"), ("D1", "Size")] {
        put(&mut s, cell, Value::text(text));
    }
    for (row, (region, plan, actual, size)) in [("North", 4.0, 7.0, 3.0), ("South", 6.0, 3.0, 5.0), ("East", 5.0, 5.0, 8.0)].into_iter().enumerate() {
        let r = row + 2;
        put(&mut s, &format!("A{r}"), Value::text(region));
        put(&mut s, &format!("B{r}"), Value::Number(plan));
        put(&mut s, &format!("C{r}"), Value::Number(actual));
        put(&mut s, &format!("D{r}"), Value::Number(size));
    }
    s
}

/// One sheet with a table, a picture and three charts (column, pie, scatter) and three shapes.
pub(crate) fn objects_fixture() -> Workbook {
    let mut s = data_sheet("Sales");
    s.images.push(Image {
        id: 1,
        anchor: anchor("F2", 96.0, 72.0),
        data: Arc::new(png(4, 3, [0x70, 0x70, 0x70])),
        mime: "image/png".into(),
        alt: "A grey square".into(),
    });
    s.charts.push(chart(
        2,
        ChartKind::ColumnClustered,
        "A6",
        Some("Plan and actual"),
        vec![series("Plan", "Sales!$A$2:$A$4", "Sales!$B$2:$B$4"), series("Actual", "Sales!$A$2:$A$4", "Sales!$C$2:$C$4")],
    ));
    s.charts.push(chart(3, ChartKind::Pie, "F6", Some("Actual share"), vec![series("Actual", "Sales!$A$2:$A$4", "Sales!$C$2:$C$4")]));
    s.charts.push(chart(4, ChartKind::Scatter, "A20", Some("Plan against actual"), vec![series("Points", "Sales!$B$2:$B$4", "Sales!$C$2:$C$4")]));
    s.shapes.push(shape(5, ShapeKind::Rectangle, "H2", Color::rgb(0xF2, 0xC1, 0x2E), "Note"));
    s.shapes.push(shape(6, ShapeKind::Ellipse, "H6", Color::rgb(0x2E, 0x86, 0xC1), ""));
    s.shapes.push(shape(7, ShapeKind::TextBox, "H10", Color::Auto, "Totals"));
    workbook(vec![s])
}

/// Every chart kind OpenDocument has, a combination chart, a bubble chart, the value and series
/// options (data labels, legend places, axis titles, a literal series name).
pub(crate) fn charts_fixture() -> Workbook {
    let mut s = data_sheet("Charts");
    let plan = |name: &str| series(name, "Charts!$A$2:$A$4", "Charts!$B$2:$B$4");
    let actual = |name: &str| series(name, "Charts!$A$2:$A$4", "Charts!$C$2:$C$4");
    let kinds = [
        (ChartKind::BarClustered, "Horizontal bars"),
        (ChartKind::ColumnStacked, "Stacked columns"),
        (ChartKind::ColumnStacked100, "Stacked to 100%"),
        (ChartKind::BarStacked, "Stacked bars"),
        (ChartKind::Line, "Lines"),
        (ChartKind::LineMarkers, "Lines with markers"),
        (ChartKind::LineStacked, "Stacked lines"),
        (ChartKind::Area, "Area"),
        (ChartKind::AreaStacked100, "Area to 100%"),
        (ChartKind::Doughnut, "Ring"),
        (ChartKind::Radar, "Radar"),
        (ChartKind::ScatterLines, "Scatter with lines"),
    ];
    let mut id = 10;
    for (i, (kind, title)) in kinds.into_iter().enumerate() {
        let cell = format!("{}{}", ["A", "F", "K"][i % 3], 6 + (i / 3) * 16);
        let data = if matches!(kind, ChartKind::Doughnut | ChartKind::Radar | ChartKind::ScatterLines) {
            vec![actual("Actual")]
        } else {
            vec![plan("Plan"), actual("Actual")]
        };
        s.charts.push(chart(id, kind, &cell, Some(title), data));
        id += 1;
    }
    let mut bubble = chart(id, ChartKind::Bubble, "A70", Some("Bubbles"), vec![series("Size", "Charts!$B$2:$B$4", "Charts!$C$2:$C$4")]);
    bubble.series[0].bubble_sizes = Some("Charts!$D$2:$D$4".into());
    s.charts.push(bubble);
    let mut combo = chart(id + 1, ChartKind::Combo, "F70", Some("Columns and a line"), vec![plan("Plan"), actual("Actual")]);
    combo.series[0].kind = Some(ChartKind::ColumnClustered);
    combo.series[1].kind = Some(ChartKind::Line);
    s.charts.push(combo);
    let mut labelled = chart(id + 2, ChartKind::ColumnClustered, "K70", None, vec![Series { name: Some("Forecast".into()), ..plan("x") }]);
    labelled.data_labels = true;
    labelled.legend = LegendPos::Top;
    labelled.x_title = Some("Region".into());
    labelled.y_title = Some("Units".into());
    s.charts.push(labelled);
    workbook(vec![s])
}

/// Shapes of every kind the model holds that OpenDocument can, with a picture moved inside its
/// cell, for the layout checks.
pub(crate) fn shapes_fixture() -> Workbook {
    let mut s = data_sheet("Shapes");
    let mut rotated = shape(30, ShapeKind::Rectangle, "B9", Color::rgb(0x2E, 0x86, 0xC1), "Rotated");
    rotated.rotation = 30.0;
    rotated.format.text_color = Some(Color::rgb(0xFF, 0x00, 0x00));
    s.shapes.push(rotated);
    let mut line = shape(31, ShapeKind::Line, "B14", Color::Auto, "");
    line.line = Color::rgb(0x12, 0x34, 0x56);
    line.format.line_width_pt = Some(2.0);
    s.shapes.push(line);
    s.shapes.push(shape(32, ShapeKind::Arrow, "B17", Color::Auto, ""));
    let mut text = shape(33, ShapeKind::TextBox, "B20", Color::Auto, "Two\nlines");
    text.format.align = Some(ShapeTextAlign::Center);
    text.format.anchor = Some(ShapeTextAnchor::Middle);
    text.format.italic = true;
    s.shapes.push(text);
    let mut hollow = shape(34, ShapeKind::Ellipse, "F9", Color::Auto, "");
    hollow.format.no_fill = true;
    s.shapes.push(hollow);
    s.shapes.push(shape(35, ShapeKind::RoundedRectangle, "F14", Color::rgb(0x88, 0x88, 0x88), ""));
    s.shapes.push(shape(36, ShapeKind::Triangle, "F18", Color::rgb(0xFF, 0x99, 0x00), ""));
    let mut star = shape(37, ShapeKind::Rectangle, "K9", Color::rgb(0xFF, 0xCC, 0x00), "");
    star.geometry = Some(ShapeGeometry { preset: "star5".into(), ..Default::default() });
    s.shapes.push(star);
    s.images.push(Image {
        id: 40,
        anchor: Anchor { cell: at("K14"), dx: 10.0, dy: 5.0, width: 64.0, height: 48.0, ..Default::default() },
        data: Arc::new(png(4, 3, [0x20, 0x90, 0x40])),
        mime: "image/png".into(),
        alt: String::new(),
    });
    workbook(vec![s])
}

pub(super) fn workbook(sheets: Vec<Sheet>) -> Workbook {
    let mut wb = Workbook::new();
    wb.sheets.clear();
    for s in sheets {
        wb.sheets.push(Arc::new(s));
    }
    wb
}

/// Writes the fixtures as XLSX into the directory `GRIDCRAFT_ODS_OBJECTS_DUMP` names, so that a
/// LibreOffice conversion of them can be inspected by hand. Skipped without the variable.
#[test]
fn dump_objects_fixtures_for_inspection() {
    let Some(dir) = std::env::var_os("GRIDCRAFT_ODS_OBJECTS_DUMP") else {
        return;
    };
    let dir = std::path::Path::new(&dir);
    for (name, wb) in [("objects", objects_fixture()), ("charts", charts_fixture()), ("shapes", shapes_fixture())] {
        let bytes = crate::write_xlsx(&wb).expect("the fixture is written as XLSX");
        std::fs::write(dir.join(format!("{name}.xlsx")), bytes).expect("the dump is written");
    }
}

/// A sheet with three pictures: two of the same bytes (one part in the file), one without a
/// description, each at its own cell with an offset.
fn picture_workbook() -> Workbook {
    let mut s = Sheet::new("Pictures");
    let grey = png(4, 3, [0x70, 0x70, 0x70]);
    s.images.push(Image {
        id: 1,
        anchor: anchor("F2", 96.0, 72.0),
        data: Arc::new(grey.clone()),
        mime: "image/png".into(),
        alt: "A grey square".into(),
    });
    s.images.push(Image {
        id: 2,
        anchor: Anchor { cell: at("H5"), dx: 10.0, dy: 5.0, width: 64.0, height: 48.0, ..Default::default() },
        data: Arc::new(grey),
        mime: "image/png".into(),
        alt: String::new(),
    });
    s.images.push(Image {
        id: 3,
        anchor: anchor("A10", 32.0, 32.0),
        data: Arc::new(png(2, 2, [0xF2, 0xC1, 0x2E])),
        mime: "image/png".into(),
        alt: "Yellow".into(),
    });
    workbook(vec![s])
}

/// The names of the entries of an ODS package.
pub(super) fn entries(bytes: &[u8]) -> Vec<String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a ZIP package");
    (0..zip.len()).filter_map(|i| zip.by_index(i).ok()?.name().ok().map(|n| n.to_string())).collect()
}

/// The `xmlns` declarations of the reader's namespaces, for a hand-made `content.xml`.
pub(super) fn namespaces() -> String {
    craft_odf::NAMESPACES.iter().map(|(prefix, uri)| format!(" xmlns:{prefix}=\"{uri}\"")).collect()
}

/// An ODS package whose sheet is `body` (the rows of a `table:table`) and whose parts are `parts`.
pub(super) fn package(body: &str, parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let content = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content{ns} office:version=\"1.3\"><office:body><office:spreadsheet>{body}</office:spreadsheet></office:body></office:document-content>",
        ns = namespaces()
    );
    let mut pkg = craft_odf::PackageWriter::new("application/vnd.oasis.opendocument.spreadsheet");
    pkg.file("content.xml", "text/xml", content.as_bytes());
    for (path, data) in parts {
        pkg.stored(path, "image/png", data);
    }
    pkg.finish().expect("the package is written")
}

#[test]
fn pictures_are_stored_once_per_content_and_read_back_at_their_cells() {
    let wb = picture_workbook();
    let bytes = write_ods(&wb).expect("the workbook is written");
    let pictures: Vec<String> = entries(&bytes).into_iter().filter(|n| n.starts_with("Pictures/")).collect();
    assert_eq!(pictures.len(), 2, "two distinct pictures, one part each: {pictures:?}");

    let (back, report) = read_ods(&bytes).expect("the written file reads back");
    assert!(report.warnings.is_empty(), "nothing is left out: {:?}", report.warnings);
    let images = &back.sheets[0].images;
    assert_eq!(images.len(), 3);
    for original in &wb.sheets[0].images {
        let read = images.iter().find(|i| i.anchor.cell == original.anchor.cell).expect("the picture is at its cell");
        assert_eq!(read.data.as_slice(), original.data.as_slice(), "the bytes are kept");
        assert_eq!(read.mime, "image/png");
        assert_eq!(read.alt, original.alt, "the description is kept");
        assert!((read.anchor.dx - original.anchor.dx).abs() < 0.05, "the offset is kept: {}", read.anchor.dx);
        assert!((read.anchor.dy - original.anchor.dy).abs() < 0.05, "the offset is kept: {}", read.anchor.dy);
        assert!((read.anchor.width - original.anchor.width).abs() < 0.05, "the width is kept: {}", read.anchor.width);
        assert!((read.anchor.height - original.anchor.height).abs() < 0.05, "the height is kept: {}", read.anchor.height);
    }
}

#[test]
fn a_picture_keeps_its_format_and_what_it_is_a_bitmap_of() {
    let grey = png(4, 3, [0x70, 0x70, 0x70]);
    let drawing = br#"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" width="4" height="3"/>"#.to_vec();
    let mut enhanced = vec![1, 0, 0, 0];
    enhanced.resize(40, 0);
    enhanced.extend(b" EMF");
    let kinds: [(&str, Vec<u8>, &str); 5] = [
        ("e.emf", enhanced, "image/x-emf"),
        ("w.wmf", vec![0xD7, 0xCD, 0xC6, 0x9A, 0, 0], "image/x-wmf"),
        ("t.tif", b"II*\0\x08\0\0\0".to_vec(), "image/tiff"),
        ("p.webp", b"RIFF\0\0\0\0WEBPVP8 ".to_vec(), "image/webp"),
        ("m.svm", b"VCLMTF\x01\0".to_vec(), ""),
    ];
    let frame = |hrefs: &[&str]| {
        let images: String = hrefs.iter().map(|href| format!("<draw:image xlink:href=\"Pictures/{href}\"/>")).collect();
        format!(
            "<table:table-cell><draw:frame svg:x=\"0in\" svg:y=\"0in\" svg:width=\"1in\" svg:height=\"1in\">{images}</draw:frame></table:table-cell>"
        )
    };
    // each alone, two with the bitmap after them, and one drawing whose bitmap is beside it without being named
    let cells: String = kinds.iter().map(|(name, ..)| frame(&[name])).collect();
    let cells = cells + &frame(&["d.svg", "g.png"]) + &frame(&["m.svm", "h.png"]) + &frame(&["b.svg"]) + &frame(&["g.png"]);
    let body = format!("<table:table table:name=\"Sheet1\"><table:table-row>{cells}</table:table-row></table:table>");
    let mut parts: Vec<(String, Vec<u8>)> = kinds.iter().map(|(name, data, _)| (format!("Pictures/{name}"), data.clone())).collect();
    parts.extend(
        [
            ("d.svg", drawing.clone()),
            ("g.png", grey.clone()),
            ("h.png", png(2, 2, [1, 2, 3])),
            ("b.svg", drawing.clone()),
            ("b.png", png(3, 3, [4, 5, 6])),
        ]
        .map(|(name, data)| (format!("Pictures/{name}"), data)),
    );
    let parts: Vec<(&str, Vec<u8>)> = parts.iter().map(|(name, data)| (name.as_str(), data.clone())).collect();
    let read = |bytes: &[u8]| read_ods(bytes).expect("the file is read");
    let (first, report) = read(&package(&body, &parts));
    // the metafile of LibreOffice with no bitmap is the only one that the window does not draw
    assert!(report.warnings.iter().any(|w| w.starts_with("1 pictures")), "{:?}", report.warnings);
    let (again, report) = read(&write_ods(&first).expect("the workbook is written"));
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    for wb in [&first, &again] {
        let images = &wb.sheets[0].images;
        assert_eq!(
            images.iter().map(|i| i.mime.as_str()).collect::<Vec<_>>(),
            ["image/x-emf", "image/x-wmf", "image/tiff", "image/webp", "image/png", "image/png", "image/png", "image/png"]
        );
        for (image, (_, data, _)) in images.iter().zip(&kinds[..4]) {
            assert_eq!(image.data.as_slice(), data.as_slice());
        }
        let source = |at: usize| wb.picture_sources.get(&Image::source_key(&images[at].data)).map(|source| source.as_slice());
        assert_eq!(
            [source(0), source(4), source(5), source(6)],
            [None, Some(drawing.as_slice()), Some(kinds[4].1.as_slice()), Some(drawing.as_slice())]
        );
    }
    // a picture of its own is a part of its own, and the drawing and the metafile are not in a file of another type
    let names = entries(&write_ods(&first).expect("the workbook is written"));
    assert_eq!(names.iter().filter(|name| name.starts_with("Pictures/")).count(), 9, "{names:?}");
    let other = crate::write_xlsx(&first).expect("the workbook is written");
    assert!(!entries(&other).iter().any(|name| name.ends_with(".svg") || name.ends_with(".svm")));
}

#[test]
fn a_broken_picture_frame_is_left_out_and_reported() {
    let frame = |href: &str, size: &str| format!("<draw:frame{size}><draw:image xlink:href=\"{href}\"/></draw:frame>");
    let body = format!(
        "<table:table table:name=\"Sheet1\"><table:table-row>\
         <table:table-cell>{missing}</table:table-cell>\
         <table:table-cell>{unsized}</table:table-cell>\
         <table:table-cell>{good}</table:table-cell>\
         </table:table-row></table:table>",
        missing = frame("Pictures/missing.png", " svg:width=\"1in\" svg:height=\"1in\""),
        unsized = frame("Pictures/good.png", ""),
        good = frame("Pictures/good.png", " svg:width=\"1in\" svg:height=\"1in\" svg:x=\"0in\" svg:y=\"0in\""),
    );
    let bytes = package(&body, &[("Pictures/good.png", png(2, 2, [0x20, 0x40, 0x60]))]);
    let (back, report) = read_ods(&bytes).expect("a broken picture does not stop the read");
    assert_eq!(back.sheets[0].images.len(), 1, "only the valid picture is read");
    assert!(report.warnings.iter().any(|w| w.contains("not read")), "the report names the picture: {:?}", report.warnings);
}

#[test]
fn an_object_on_the_sheet_is_placed_in_the_cell_under_its_position() {
    // A frame at 1.25 in, 0.75 in from the sheet's corner (120 px, 72 px) lies in the cell that holds
    // that point, at the offset the sheet's own column widths and row heights give.
    let body = "<table:table table:name=\"Sheet1\"><table:table-column table:number-columns-repeated=\"4\"/>\
         <table:table-row><table:table-cell/></table:table-row>\
         <table:shapes><draw:frame svg:x=\"1.25in\" svg:y=\"0.75in\" svg:width=\"1in\" svg:height=\"1in\">\
         <draw:image xlink:href=\"Pictures/p.png\"/></draw:frame></table:shapes></table:table>";
    let bytes = package(body, &[("Pictures/p.png", png(2, 2, [1, 2, 3]))]);
    let (back, _) = read_ods(&bytes).expect("the package reads");
    let sheet = &back.sheets[0];
    let image = &sheet.images[0];
    let (col, row) = (sheet.col_at(120.0), sheet.row_at(72.0));
    assert_eq!(image.anchor.cell, CellRef::new(row, col));
    assert!((f64::from(image.anchor.dx) - (120.0 - sheet.col_left(col))).abs() < 0.5, "x within the cell: {}", image.anchor.dx);
    assert!((f64::from(image.anchor.dy) - (72.0 - sheet.row_top(row))).abs() < 0.5, "y within the cell: {}", image.anchor.dy);
}

/// The scratch folder of the LibreOffice tests, from `GRIDCRAFT_ODS_SCRATCH`, or `None` to skip them.
pub(super) fn scratch(name: &str) -> Option<std::path::PathBuf> {
    let dir = std::path::PathBuf::from(std::env::var_os("GRIDCRAFT_ODS_SCRATCH")?).join(name);
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

#[test]
fn libreoffice_opens_the_written_pictures_at_their_cells() {
    let _guard = crate::tests::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(dir) = scratch("pictures") else { return };
    let input = dir.join("pictures.ods");
    std::fs::write(&input, write_ods(&picture_workbook()).expect("written")).expect("the file is saved");
    let out = dir.join("out");
    let status = std::process::Command::new("soffice")
        .arg(format!("-env:UserInstallation=file://{}", dir.join("profile").display()))
        .args(["--headless", "--convert-to", "xlsx", "--outdir"])
        .arg(&out)
        .arg(&input)
        .status()
        .expect("soffice runs");
    assert!(status.success(), "LibreOffice converts the file");
    let bytes = std::fs::read(out.join("pictures.xlsx")).expect("the converted file");
    let (back, _) = crate::read_xlsx(&bytes).expect("the converted file reads");
    let mut cells: Vec<CellRef> = back.sheets[0].images.iter().map(|i| i.anchor.cell).collect();
    cells.sort_by_key(|c| (c.row, c.col));
    assert_eq!(cells, vec![at("F2"), at("H5"), at("A10")], "LibreOffice puts each picture in its cell");
}

/// What a chart holds that a file must keep: its kind and the kind of each series, its title, legend,
/// labels, axis titles, and each series' name, references, sizes and colour.
fn chart_shape(c: &Chart) -> String {
    let series: Vec<_> =
        c.series.iter().map(|s| (s.name.clone(), s.categories.clone(), s.values.clone(), s.bubble_sizes.clone(), s.secondary, s.color)).collect();
    format!(
        "{:?} {:?} title={:?} legend={:?} labels={} x={:?} y={:?} grid={} series={:?}",
        c.kind,
        c.series_kinds(),
        c.title,
        c.legend,
        c.data_labels,
        c.x_title,
        c.y_title,
        c.gridlines,
        series
    )
}

#[test]
fn charts_are_written_and_read_back_with_their_kinds_series_and_titles() {
    let wb = charts_fixture();
    let bytes = write_ods(&wb).expect("the workbook is written");
    let (back, report) = read_ods(&bytes).expect("the written file reads back");
    assert!(report.warnings.is_empty(), "nothing is left out: {:?}", report.warnings);
    let before = &wb.sheets[0].charts;
    let after = &back.sheets[0].charts;
    assert_eq!(after.len(), before.len(), "every chart is read back");
    for original in before {
        let read = after.iter().find(|c| c.anchor.cell == original.anchor.cell).expect("the chart is at its cell");
        assert_eq!(chart_shape(read), chart_shape(original), "the chart at {:?}", original.anchor.cell);
        assert!((read.anchor.width - original.anchor.width).abs() < 0.05, "the width is kept");
        assert!((read.anchor.height - original.anchor.height).abs() < 0.05, "the height is kept");
    }
}

/// A chart title keeps the spaces at its edges: the title is written as text spaces.
#[test]
fn a_chart_title_keeps_the_spaces_at_its_edges() {
    let mut s = data_sheet("Charts");
    s.charts.push(chart(1, ChartKind::ColumnClustered, "F6", Some(" Sales "), vec![series("Plan", "Charts!$A$2:$A$4", "Charts!$B$2:$B$4")]));
    let (back, _) = read_ods(&write_ods(&workbook(vec![s])).expect("the workbook is written")).expect("the written file reads back");
    let read = back.sheets[0].charts.first().expect("the chart is read back");
    assert_eq!(read.title.as_deref(), Some(" Sales "));
}

#[test]
fn a_chart_with_no_content_or_an_unknown_class_is_left_out_and_reported() {
    let frame = |folder: &str| format!("<draw:frame svg:width=\"2in\" svg:height=\"1in\"><draw:object xlink:href=\"./{folder}\"/></draw:frame>");
    let body = format!(
        "<table:table table:name=\"Sheet1\"><table:table-row>\
         <table:table-cell>{missing}</table:table-cell>\
         <table:table-cell>{unknown}</table:table-cell>\
         <table:table-cell>{garbage}</table:table-cell>\
         </table:table-row></table:table>",
        missing = frame("Object 9"),
        unknown = frame("Object 1"),
        garbage = frame("Object 2"),
    );
    let unknown = b"<?xml version=\"1.0\"?><office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:chart=\"urn:oasis:names:tc:opendocument:xmlns:chart:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\"><office:body><office:chart><chart:chart chart:class=\"chart:gantt\"/></office:chart></office:body></office:document-content>";
    let bytes = package(&body, &[("Object 1/content.xml", unknown.to_vec()), ("Object 2/content.xml", b"not XML at all".to_vec())]);
    let (back, report) = read_ods(&bytes).expect("a broken chart does not stop the read");
    assert!(back.sheets[0].charts.is_empty(), "no chart is read from them");
    assert!(report.warnings.iter().any(|w| w.contains("not read")), "the report names them: {:?}", report.warnings);
}

/// Runs LibreOffice on `input` to `ext` in `dir`, and returns the converted file's bytes.
pub(super) fn soffice_convert(dir: &std::path::Path, input: &std::path::Path, ext: &str) -> Vec<u8> {
    let out = dir.join("out");
    let status = std::process::Command::new("soffice")
        .arg(format!("-env:UserInstallation=file://{}", dir.join("profile").display()))
        .args(["--headless", "--convert-to", ext, "--outdir"])
        .arg(&out)
        .arg(input)
        .status()
        .expect("soffice runs");
    assert!(status.success(), "LibreOffice converts the file to {ext}");
    let name = input.file_stem().expect("a file name").to_string_lossy().to_string();
    std::fs::read(out.join(format!("{name}.{ext}"))).expect("the converted file")
}

#[test]
fn libreoffice_reads_the_written_charts_with_their_titles_and_ranges() {
    let _guard = crate::tests::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(dir) = scratch("charts") else { return };
    let input = dir.join("charts.ods");
    std::fs::write(&input, write_ods(&charts_fixture()).expect("written")).expect("the file is saved");
    let (back, _) = crate::read_xlsx(&soffice_convert(&dir, &input, "xlsx")).expect("the converted file reads");
    let charts = &back.sheets[0].charts;
    let mut titles: Vec<String> = charts.iter().filter_map(|c| c.title.clone()).filter(|t| !t.is_empty()).collect();
    titles.sort();
    // The chart of one series without a title of its own shows the name of the series.
    let mut expected: Vec<String> = charts_fixture().sheets[0].charts.iter().map(|c| c.title.clone().unwrap_or("Forecast".into())).collect();
    expected.sort();
    assert_eq!(titles, expected, "LibreOffice keeps every title");
    let values = charts.iter().flat_map(|c| c.series.iter().map(|s| s.values.clone())).collect::<Vec<_>>();
    assert!(values.iter().any(|v| v == "Charts!$B$2:$B$4"), "LibreOffice keeps the plan range: {values:?}");
    assert!(values.iter().any(|v| v == "Charts!$C$2:$C$4"), "LibreOffice keeps the actual range: {values:?}");
}

#[test]
fn libreoffice_written_charts_read_back_with_their_kinds_and_ranges() {
    let _guard = crate::tests::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(dir) = scratch("charts-from-xlsx") else { return };
    let wb = charts_fixture();
    let xlsx = dir.join("charts.xlsx");
    std::fs::write(&xlsx, crate::write_xlsx(&wb).expect("the fixture is written as XLSX")).expect("the file is saved");
    let (back, _) = read_ods(&soffice_convert(&dir, &xlsx, "ods")).expect("the LibreOffice file reads");
    let charts = &back.sheets[0].charts;
    let kinds: Vec<ChartKind> = charts.iter().map(|c| c.kind).collect();
    assert!(kinds.contains(&ChartKind::Doughnut), "a ring is read as a doughnut: {kinds:?}");
    assert!(kinds.contains(&ChartKind::Radar), "a radar is read: {kinds:?}");
    assert!(kinds.contains(&ChartKind::Bubble), "a bubble is read: {kinds:?}");
    assert!(kinds.iter().any(|k| matches!(k, ChartKind::BarClustered)), "horizontal bars are read: {kinds:?}");
    let values: Vec<String> = charts.iter().flat_map(|c| c.series.iter().map(|s| s.values.clone())).collect();
    assert!(values.iter().any(|v| v == "Charts!$B$2:$B$4"), "the plan range is read: {values:?}");
    let legend: Vec<_> = charts.iter().map(|c| c.legend).collect();
    assert!(legend.contains(&LegendPos::Top), "the top legend is read: {legend:?}");
}

#[test]
fn libreoffice_renders_the_written_pictures_and_charts_to_pdf() {
    let _guard = crate::tests::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(dir) = scratch("pdf") else { return };
    let mut wb = objects_fixture();
    wb.sheets.extend(charts_fixture().sheets);
    wb.sheets.extend(shapes_fixture().sheets);
    let input = dir.join("objects.ods");
    std::fs::write(&input, write_ods(&wb).expect("written")).expect("the file is saved");
    let pdf = soffice_convert(&dir, &input, "pdf");
    assert!(pdf.starts_with(b"%PDF"), "LibreOffice writes a PDF");
    assert!(pdf.len() > 1000, "the PDF has content: {} bytes", pdf.len());
}

/// What a shape holds, apart from its id: its kind, colours, text, format, geometry and where it is.
fn shape_key(s: &Shape) -> String {
    format!(
        "{:?} fill={:?} line={:?} text={:?} rot={:.1} geometry={:?} format={:?} cell={}:{} at={:.1},{:.1} size={:.1}x{:.1}",
        s.kind,
        s.fill,
        s.line,
        s.text,
        s.rotation,
        s.geometry,
        s.format,
        s.anchor.cell.row,
        s.anchor.cell.col,
        s.anchor.dx + 0.0,
        s.anchor.dy + 0.0,
        s.anchor.width,
        s.anchor.height
    )
}

fn sorted_shapes(sheet: &Sheet) -> Vec<String> {
    let mut keys: Vec<String> = sheet.shapes.iter().map(shape_key).collect();
    keys.sort();
    keys
}

#[test]
fn shapes_are_written_and_read_back_with_their_kinds_formats_and_places() {
    let wb = shapes_fixture();
    let bytes = write_ods(&wb).expect("the workbook is written");
    let (back, report) = read_ods(&bytes).expect("the written file reads back");
    assert!(report.warnings.is_empty(), "nothing is left out: {:?}", report.warnings);
    let before = sorted_shapes(&wb.sheets[0]);
    let after = sorted_shapes(&back.sheets[0]);
    assert_eq!(before.len(), 8, "the fixture has eight shapes");
    assert_eq!(after, before);
}

#[test]
fn a_broken_shape_is_left_out_and_reported() {
    let body = "<table:table table:name=\"Sheet1\"><table:table-row><table:table-cell>\
        <draw:custom-shape svg:width=\"1in\" svg:height=\"1in\"><draw:enhanced-geometry draw:type=\"ooxml-\"/></draw:custom-shape>\
        <draw:rect svg:x=\"0in\" svg:y=\"0in\"/>\
        <draw:line svg:x1=\"0in\" svg:y1=\"0in\"/>\
        <draw:custom-shape svg:width=\"1in\" svg:height=\"1in\"><draw:enhanced-geometry draw:type=\"ooxml-rect\"/></draw:custom-shape>\
        </table:table-cell></table:table-row></table:table>";
    let bytes = package(body, &[]);
    let (back, report) = read_ods(&bytes).expect("a broken shape does not stop the read");
    assert_eq!(back.sheets[0].shapes.len(), 1, "only the valid shape is kept");
    assert!(report.warnings.iter().any(|w| w.contains("not read")), "the report names them: {:?}", report.warnings);
}

#[test]
fn libreoffice_places_the_written_turned_shape_where_it_was_written() {
    let _guard = crate::tests::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(dir) = scratch("shapes") else { return };
    let wb = shapes_fixture();
    let input = dir.join("shapes.ods");
    std::fs::write(&input, write_ods(&wb).expect("written")).expect("the file is saved");
    let (back, _) = crate::read_xlsx(&soffice_convert(&dir, &input, "xlsx")).expect("the converted file reads");
    let turned: Vec<&Shape> = back.sheets[0].shapes.iter().filter(|s| s.rotation.abs() > 1.0).collect();
    assert_eq!(turned.len(), 1, "the turned rectangle is read back turned");
    let shape = turned[0];
    assert!((shape.rotation - 30.0).abs() < 0.5, "the turn is kept: {}", shape.rotation);
    assert_eq!((shape.anchor.cell.row, shape.anchor.cell.col), (8, 1), "it is still at B9");
    assert!(shape.anchor.dx.abs() < 2.0 && shape.anchor.dy.abs() < 2.0, "its corner is still at the cell: {:?}", shape.anchor);
}

#[test]
fn libreoffice_written_shapes_read_back_with_their_kinds_and_places() {
    let _guard = crate::tests::LIBREOFFICE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(dir) = scratch("shapes-from-xlsx") else { return };
    let xlsx = dir.join("shapes.xlsx");
    std::fs::write(&xlsx, crate::write_xlsx(&shapes_fixture()).expect("the fixture is written as XLSX")).expect("the file is saved");
    let (back, _) = read_ods(&soffice_convert(&dir, &xlsx, "ods")).expect("the LibreOffice file reads");
    let shapes = &back.sheets[0].shapes;
    assert_eq!(shapes.len(), 8, "every shape is read: {:?}", shapes.iter().map(|s| s.kind).collect::<Vec<_>>());
    let kinds: Vec<ShapeKind> = shapes.iter().map(|s| s.kind).collect();
    assert!(kinds.contains(&ShapeKind::Ellipse), "an ellipse is read: {kinds:?}");
    // LibreOffice writes a text box of an XLSX as a shape with its text, not as a draw:frame, so it reads back as a rectangle.
    assert!(kinds.contains(&ShapeKind::Rectangle), "rectangles are read: {kinds:?}");
    assert!(shapes.iter().any(|s| s.geometry.as_ref().is_some_and(|g| g.preset == "star5")), "the star keeps its preset");
    assert!(shapes.iter().any(|s| s.text == "Two\nlines"), "the text keeps its two lines");
}

/// A picture on a cell that holds a value, and a shape on a blank cell, both under one validation:
/// the validated cells and the objects' cells share their elements. Each object reads back at its
/// own cell, the validation keeps its range, and the blank cell stays blank.
#[test]
fn an_object_on_a_validated_cell_reads_back_at_its_cell() {
    let mut s = Sheet::new("Checks");
    put(&mut s, "A1", Value::Number(1.0));
    put(&mut s, "A2", Value::Number(2.0));
    s.validations.push(Validation {
        ranges: vec![RangeRef::new(at("A1"), at("A3"))],
        kind: ValidationKind::Whole,
        f1: "0".into(),
        f2: Some("9".into()),
        ..Default::default()
    });
    s.images.push(Image {
        id: 1,
        anchor: Anchor { cell: at("A2"), width: 96.0, height: 72.0, ..Default::default() },
        data: Arc::new(png(4, 3, [0x20, 0x90, 0x40])),
        mime: "image/png".into(),
        alt: "On a value".into(),
    });
    s.shapes.push(Shape {
        id: 2,
        kind: ShapeKind::Rectangle,
        anchor: Anchor { cell: at("A3"), width: 120.0, height: 60.0, ..Default::default() },
        fill: Color::rgb(0xF2, 0xC1, 0x2E),
        line: Color::Auto,
        text: "Checked".into(),
        format: ShapeFormat::default(),
        rotation: 0.0,
        geometry: None,
        math: Default::default(),
    });
    let (bytes, warnings) = write_ods_report(&workbook(vec![s]), &|_, _| String::new()).expect("the workbook is written");
    assert!(warnings.is_empty(), "nothing is left out of this workbook: {warnings:?}");
    let (back, report) = read_ods(&bytes).expect("the file reads back");
    assert!(report.warnings.is_empty(), "the reader warns about its own file: {:?}", report.warnings);
    let got = &back.sheets[0];
    assert_eq!(got.images.len(), 1, "the picture is read");
    assert_eq!(got.images[0].anchor.cell, at("A2"), "the picture stays on its value");
    assert_eq!(got.shapes.len(), 1, "the shape is read");
    assert_eq!(got.shapes[0].anchor.cell, at("A3"), "the shape stays on its blank cell");
    assert_eq!(got.shapes[0].text, "Checked");
    assert_eq!(got.validations.len(), 1, "the validation is read");
    assert_eq!(got.validations[0].ranges, vec![RangeRef::new(at("A1"), at("A3"))]);
    assert_eq!(got.value(at("A3")), Value::Empty, "the text of the shape is not the cell's");
}

/// The text and the link of a text box that sits in a cell are the box's, not the cell's: the cell
/// is blank and has no link, and the box is read as an object.
#[test]
fn a_drawing_in_a_cell_adds_no_text_or_link_to_the_cell() {
    let body = "<table:table table:name=\"Drawn\"><table:table-row><table:table-cell>\
        <draw:frame draw:name=\"Box\" svg:x=\"0cm\" svg:y=\"0cm\" svg:width=\"3cm\" svg:height=\"1cm\">\
        <draw:text-box><text:p>Inside <text:a xlink:href=\"https://example.com/\">a link</text:a></text:p></draw:text-box>\
        </draw:frame></table:table-cell></table:table-row></table:table>";
    let (wb, _) = read_ods(&package(body, &[])).expect("the file reads");
    let sheet = &wb.sheets[0];
    assert_eq!(sheet.value(at("A1")), Value::Empty, "the cell holds no text of the drawing");
    assert!(sheet.hyperlinks.is_empty(), "the link of the drawing is not the cell's");
}

/// Frames that show one picture share its bytes: the picture is inflated once, however many frames name
/// it, and whatever spelling its path has.
#[test]
fn frames_that_show_one_picture_share_its_bytes() {
    let frame = |href: &str| {
        format!("<draw:frame svg:width=\"1in\" svg:height=\"1in\" svg:x=\"0in\" svg:y=\"0in\"><draw:image xlink:href=\"{href}\"/></draw:frame>")
    };
    let body = format!(
        "<table:table table:name=\"Sheet1\"><table:table-row><table:table-cell>{}{}{}</table:table-cell></table:table-row></table:table>",
        frame("Pictures/one.png"),
        frame("./Pictures/one.png"),
        frame("Pictures/one.png")
    );
    let bytes = package(&body, &[("Pictures/one.png", png(2, 2, [0x20, 0x40, 0x60]))]);
    let (back, _) = read_ods(&bytes).expect("the pictures read");
    let images = &back.sheets[0].images;
    assert_eq!(images.len(), 3, "each frame is a picture");
    assert!(images.iter().all(|i| std::sync::Arc::ptr_eq(&i.data, &images[0].data)), "the frames share one copy of the bytes");
}

/// The stacking order of the objects is written as `draw:z-index`, back to front, and read back in that order: a
/// shape set behind another is still behind it after a save, although the file lists the shapes the other way.
#[test]
fn the_stacking_order_of_objects_is_written_and_read_back() {
    let mut s = Sheet::new("Sheet1");
    s.set_stacking(vec![2, 1]);
    s.shapes.push(shape(1, ShapeKind::Rectangle, "A1", Color::rgb(0xF2, 0xC1, 0x2E), "front"));
    s.shapes.push(shape(2, ShapeKind::Rectangle, "A1", Color::rgb(0x2E, 0x86, 0xC1), "back"));
    let texts = |sheet: &Sheet| -> Vec<String> {
        sheet
            .stacked()
            .into_iter()
            .filter(|(o, _)| o.kind == gridcraft_model::ObjKind::Shape)
            .map(|(_, at)| sheet.shapes[at].text.to_string())
            .collect()
    };
    assert_eq!(texts(&s), ["back", "front"]);
    let bytes = write_ods(&workbook(vec![s])).expect("written");
    let (back, _) = read_ods(&bytes).expect("reads back");
    assert_eq!(texts(back.sheets[0].as_ref()), ["back", "front"], "the order the file gives is the order the save had");
}

/// Objects anchored in several cells share one stacking order: each keeps its place in the sheet's order
/// whatever cell it is in, so a save writes and reads back the same order.
#[test]
fn objects_in_several_cells_keep_one_stacking_order() {
    let mut s = Sheet::new("Sheet1");
    s.set_stacking(vec![3, 1, 2]);
    s.shapes.push(shape(1, ShapeKind::Rectangle, "A1", Color::rgb(0xF2, 0xC1, 0x2E), "one"));
    s.shapes.push(shape(2, ShapeKind::Rectangle, "C3", Color::rgb(0x2E, 0x86, 0xC1), "two"));
    s.shapes.push(shape(3, ShapeKind::Rectangle, "E5", Color::rgb(0x2E, 0x86, 0xC1), "three"));
    let texts = |sheet: &Sheet| -> Vec<String> {
        sheet
            .stacked()
            .into_iter()
            .filter(|(o, _)| o.kind == gridcraft_model::ObjKind::Shape)
            .map(|(_, at)| sheet.shapes[at].text.to_string())
            .collect()
    };
    assert_eq!(texts(&s), ["three", "one", "two"]);
    let bytes = write_ods(&workbook(vec![s])).expect("written");
    let (back, _) = read_ods(&bytes).expect("reads back");
    assert_eq!(texts(back.sheets[0].as_ref()), ["three", "one", "two"], "the same order after a save");
}
