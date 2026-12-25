//! What is drawn over the cells of an `.xls`: shapes, pictures, groups of them and the boxes of notes. Every record is put
//! together here from the structures of [MS-XLS] and [MS-ODRAW]; no file of Excel is used.

use gridcraft_core::CellRef;
use gridcraft_model::{Anchor, AnchorMode, Color, Shape, ShapeKind, ShapeTextAlign, ShapeTextAnchor, Sheet};

use super::xls_sheet_tests::read;
use super::xls_tests::{cat, rec, u16s, xlstr};

const RECTANGLE: u16 = 1;
const LINE: u16 = 20;
const PICTURE: u16 = 75;
const TEXT_BOX: u16 = 202;

/// The kinds of the objects of shapes.
const GROUP: u16 = 0x00;
const DRAWN: u16 = 0x1E;
const CHART: u16 = 0x05;
const DROP_DOWN: u16 = 0x14;
const NOTE_BOX: u16 = 0x19;

/// A piece of a drawing: its atoms, and the records that come between them, each with its place there.
#[derive(Clone, Default)]
struct Part {
    atoms: Vec<u8>,
    records: Vec<(usize, Vec<u8>)>,
}

fn atom(kind: u16, instance: u16, body: &[u8]) -> Part {
    let atoms = cat(&[&u16s(&[instance << 4, kind]), &(body.len() as u32).to_le_bytes(), body]);
    Part { atoms, records: Vec::new() }
}

fn container(kind: u16, parts: &[Part]) -> Part {
    let size: usize = parts.iter().map(|part| part.atoms.len()).sum();
    let mut whole = Part { atoms: cat(&[&u16s(&[0x000F, kind]), &(size as u32).to_le_bytes()]), records: Vec::new() };
    for part in parts {
        let start = whole.atoms.len();
        whole.records.extend(part.records.iter().map(|(at, record)| (start + at, record.clone())));
        whole.atoms.extend(&part.atoms);
    }
    whole
}

/// Where a shape is: the corners as a cell and parts of it, of 1,024 of its width and of 256 of its height.
fn on_sheet(mode: u16, from: [u16; 4], to: [u16; 4]) -> Part {
    atom(0xF010, 0, &u16s(&[&[mode], &from[..], &to[..]].concat()))
}

fn four(kind: u16, corners: [i32; 4]) -> Part {
    atom(kind, 0, &corners.iter().flat_map(|side| side.to_le_bytes()).collect::<Vec<_>>())
}

/// Where a shape is in its group.
fn in_group(corners: [i32; 4]) -> Part {
    four(0xF00F, corners)
}

fn head(kind: u16, flags: u32) -> Part {
    atom(0xF00A, kind, &cat(&[&1025u32.to_le_bytes(), &flags.to_le_bytes()]))
}

fn table(properties: &[(u16, u32)], long: &[&[u8]]) -> Part {
    let each: Vec<u8> = properties.iter().flat_map(|(id, value)| [&id.to_le_bytes()[..], &value.to_le_bytes()].concat()).collect();
    atom(0xF00B, properties.len() as u16, &cat(&[&each, &long.concat()]))
}

/// The end of a shape, with the record that says what its object is.
fn object(kind: u16, number: u16, flags: u16) -> Part {
    let record = rec(0x005D, &cat(&[&u16s(&[0x15, 0x12, kind, number, flags]), &[0; 12], &[0; 4]]));
    let place = atom(0xF011, 0, &[]);
    Part { records: vec![(place.atoms.len(), record)], ..place }
}

/// The text of a shape: how it is aligned, and the number of its font.
fn text(flags: u16, text: &str, font: u16) -> Part {
    let count = text.len() as u16;
    let record = rec(0x01B6, &u16s(&[flags, 0, 0, 0, 0, count, 16, 0, 0]));
    let (first, second) = text.as_bytes().split_at(text.len() / 2);
    let characters = |part: &[u8]| rec(0x003C, &cat(&[&[0], part]));
    let fonts = rec(0x003C, &u16s(&[0, font, 0, 0, count, 0, 0, 0]));
    let place = atom(0xF00D, 0, &[]);
    Part { records: vec![(place.atoms.len(), [record, characters(first), characters(second), fonts].concat())], ..place }
}

fn shape(parts: &[Part]) -> Part {
    container(0xF004, parts)
}

/// A group: the box its shapes are placed in, where it is, and the shapes.
fn group(own: [i32; 4], place: Part, shapes: &[Part]) -> Part {
    let first = shape(&[four(0xF009, own), head(0, 0x0201), place, object(GROUP, 99, 0)]);
    container(0xF003, &[&[first], shapes].concat())
}

/// The records of a drawing: the atoms, cut where another record comes in between.
fn drawing(shapes: &[Part]) -> Vec<Vec<u8>> {
    let sheet = shape(&[four(0xF009, [0; 4]), head(0, 0x0005)]);
    let all = container(0xF002, &[atom(0xF008, 1, &[0; 8]), container(0xF003, &[&[sheet], shapes].concat())]);
    let mut records = Vec::new();
    let mut done = 0;
    for (at, record) in all.records.iter().map(|(at, record)| (*at, record.clone())).chain([(all.atoms.len(), Vec::new())]) {
        if at > done {
            records.push(rec(0x00EC, &all.atoms[done..at]));
        }
        records.push(record);
        done = at;
    }
    records
}

/// The sheet with these shapes, and what the program says of what it left out.
fn drawn(globals: &[Vec<u8>], shapes: &[Part]) -> (Sheet, Vec<String>) {
    let (wb, report) = read(globals, &drawing(shapes));
    let left_out = report.warnings.into_iter().filter(|warning| warning.contains("skipped") || warning.contains("Form controls"));
    (wb.sheets[0].as_ref().clone(), left_out.collect())
}

fn only(sheet: &Sheet) -> &Shape {
    let [shape] = sheet.shapes.as_slice() else { panic!("one shape: {:?}", sheet.shapes) };
    shape
}

/// The edges of something: left, top, right and bottom, in whole pixels.
fn edges(sheet: &Sheet, anchor: &Anchor) -> [i64; 4] {
    let (left, top) = (sheet.col_left(anchor.cell.col) + f64::from(anchor.dx), sheet.row_top(anchor.cell.row) + f64::from(anchor.dy));
    [left, top, left + f64::from(anchor.width), top + f64::from(anchor.height)].map(|edge| edge.round() as i64)
}

/// The corner of a cell.
fn corner(sheet: &Sheet, row: u32, col: u32) -> [i64; 2] {
    [sheet.col_left(col), sheet.row_top(row)].map(|edge| edge.round() as i64)
}

#[test]
fn a_shape_is_where_it_was_with_its_text_and_its_colours() {
    let font = rec(0x0031, &cat(&[&u16s(&[280, 0x02, 12, 700, 0]), &[0, 2, 0, 0, 7, 0], b"Georgia"]));
    let looks = [(0x0181, 0x0800_000A), (0x01C0, 0x0000_80FF), (0x01CB, 25_400)];
    let shapes = [shape(&[
        head(RECTANGLE, 0x0A00),
        table(&looks, &[]),
        on_sheet(2, [1, 512, 2, 128], [3, 0, 6, 0]),
        object(DRAWN, 1, 0x6011),
        text(2 << 1 | 3 << 4, "Two halves", 0),
    ])];
    let (sheet, left_out) = drawn(&[font], &shapes);
    assert_eq!(left_out, [""; 0]);
    let shape = only(&sheet);
    let ([left, top], [right, bottom]) = (corner(&sheet, 2, 1), corner(&sheet, 6, 3));
    let (half_a_column, half_a_row) = (f64::from(sheet.col_width(1)) / 2.0, f64::from(sheet.row_height(2)) / 2.0);
    let expected = [left + half_a_column.round() as i64, top + half_a_row.round() as i64, right, bottom];
    assert_eq!(edges(&sheet, &shape.anchor), expected);
    assert_eq!((shape.anchor.cell, shape.anchor.mode), (CellRef::new(2, 1), AnchorMode::MoveOnly));
    assert_eq!((shape.kind, shape.fill, shape.line), (ShapeKind::Rectangle, Color::Rgb(0xFF0000), Color::Rgb(0xFF8000)));
    assert_eq!((shape.format.line_width_pt, shape.geometry.is_none()), (Some(2.0), true));
    assert_eq!((shape.text.as_str(), shape.format.align), ("Two halves", Some(ShapeTextAlign::Center)));
    assert_eq!((shape.format.anchor, shape.format.font.as_deref()), (Some(ShapeTextAnchor::Bottom), Some("Georgia")));
    assert_eq!((shape.format.font_size, shape.format.bold, shape.format.italic), (Some(14.0), true, true));
    assert_eq!(shape.format.text_color, Some(Color::Rgb(0x0000FF)));
}

/// A shape says what it has only when it is unlike the usual one: a white fill and a thin black line.
#[test]
fn a_shape_that_says_nothing_of_its_looks_has_the_usual_ones() {
    let place = || on_sheet(0, [0, 0, 0, 0], [2, 0, 2, 0]);
    let plain = shape(&[head(RECTANGLE, 0x0A00), place(), object(DRAWN, 1, 0)]);
    let bare = shape(&[head(TEXT_BOX, 0x0A00), table(&[(0x01BF, 0x0010_0000), (0x01FF, 0x0008_0000)], &[]), place(), object(DRAWN, 2, 0)]);
    let (sheet, _) = drawn(&[], &[plain, bare]);
    let [plain, bare] = sheet.shapes.as_slice() else { panic!("two shapes: {:?}", sheet.shapes) };
    assert_eq!((plain.fill, plain.line, plain.format.line_width_pt), (Color::Rgb(0xFFFFFF), Color::Rgb(0), Some(0.75)));
    assert!(!plain.format.no_fill && !plain.format.no_line);
    assert_eq!((bare.kind, bare.format.no_fill, bare.format.no_line), (ShapeKind::TextBox, true, true));
    assert_ne!(plain.id, bare.id);
}

#[test]
fn arrows_turned_shapes_and_mirrored_ones_look_as_they_did() {
    let place = || on_sheet(0, [1, 0, 1, 0], [5, 0, 2, 0]);
    let arrow = shape(&[head(LINE, 0x0A00 | 0x0080), table(&[(0x01D1, 1)], &[]), place(), object(DRAWN, 1, 0)]);
    // A quarter of a turn: the file has the box as if it stood.
    let turned = shape(&[head(RECTANGLE, 0x0A00), table(&[(0x0004, 90 << 16)], &[]), place(), object(DRAWN, 2, 0)]);
    let round = shape(&[head(2, 0x0A00), table(&[(0x0147, 5400)], &[]), place(), object(DRAWN, 3, 0)]);
    let (sheet, _) = drawn(&[], &[arrow, turned, round]);
    let [arrow, turned, round] = sheet.shapes.as_slice() else { panic!("three shapes: {:?}", sheet.shapes) };
    assert_eq!((arrow.kind, arrow.format.no_fill), (ShapeKind::Arrow, true));
    assert!(arrow.geometry.as_ref().is_some_and(|geometry| geometry.flip_v && !geometry.flip_h));
    assert_eq!(turned.rotation, 90.0);
    assert_eq!((turned.anchor.width, turned.anchor.height), (arrow.anchor.height, arrow.anchor.width));
    let middle = |[left, top, right, bottom]: [i64; 4]| [(left + right) / 2, (top + bottom) / 2];
    let [turned, arrow] = [turned, arrow].map(|shape| middle(edges(&sheet, &shape.anchor)));
    assert!(turned.iter().zip(arrow).all(|(a, b)| (a - b).abs() <= 1), "both have the same middle: {turned:?} {arrow:?}");
    let geometry = round.geometry.as_ref().expect("its corners are rounder than usual");
    assert_eq!((geometry.preset.as_str(), geometry.adjust.as_slice()), ("roundRect", &[("adj".to_string(), "val 25000".to_string())][..]));
}

/// The outline of a freeform is a list of points and one of steps: here two lines and a curve, then back to where it began.
#[test]
fn a_freeform_keeps_its_outline() {
    let list = |size: u16, items: &[u16]| {
        let count = items.len() as u16 * 2 / if size == 0xFFF0 { 4 } else { size };
        cat(&[&u16s(&[count, count, size]), &u16s(items)])
    };
    let points = list(0xFFF0, &[0, 0, 100, 0, 100, 50, 80, 50, 20, 50, 0, 25]);
    let steps = list(2, &[0x4000, 0x0002, 0xAC00, 0x2001, 0x6000, 0x8000]);
    let sizes = [(0x0142, 100), (0x0143, 50), (0xC145, points.len() as u32), (0xC146, steps.len() as u32)];
    let place = on_sheet(0, [0, 0, 0, 0], [2, 0, 2, 0]);
    let (sheet, left_out) = drawn(&[], &[shape(&[head(0, 0x0A00), table(&sizes, &[&points, &steps]), place, object(DRAWN, 1, 0)])]);
    assert_eq!(left_out, [""; 0]);
    let geometry = only(&sheet).geometry.as_ref().expect("it is a freeform");
    let [path] = geometry.paths.as_slice() else { panic!("one outline: {geometry:?}") };
    assert_eq!(path.outline, "M 0 0 L 100000 0 L 100000 100000 C 80000 100000 20000 100000 0 50000 Z");
}

#[test]
fn letters_as_large_as_their_shape_are_read() {
    let wide = |text: &str| u16s(&text.encode_utf16().chain([0]).collect::<Vec<_>>());
    let (letters, font) = (wide("SALE Ω"), wide("Impact"));
    let looks = [(0xC0C0, letters.len() as u32), (0x00C3, 24 << 16), (0xC0C5, font.len() as u32), (0x0181, 0x0000_00FF)];
    let place = on_sheet(0, [0, 0, 0, 0], [2, 0, 2, 0]);
    let (sheet, _) = drawn(&[], &[shape(&[head(136, 0x0A00), table(&looks, &[&letters, &font]), place, object(DRAWN, 1, 0)])]);
    let shape = only(&sheet);
    assert_eq!((shape.kind, shape.text.as_str(), shape.format.font.as_deref()), (ShapeKind::WordArt, "SALE Ω", Some("Impact")));
    assert_eq!((shape.format.font_size, shape.format.text_color), (Some(24.0), Some(Color::Rgb(0xFF0000))));
}

#[test]
fn the_shapes_of_a_group_are_where_they_were() {
    let child = |kind: u16, at: [i32; 4], number: u16| shape(&[head(kind, 0x0A02), in_group(at), object(DRAWN, number, 0)]);
    // The left half of the group, and in the other half a group of its own with a box in its lower right quarter.
    let inner = group([0, 0, 10, 10], in_group([1000, 0, 2000, 800]), &[child(3, [5, 5, 10, 10], 2), child(3, [0, 0, 1, 1], 3)]);
    let whole = group([0, 0, 2000, 800], on_sheet(0, [2, 0, 2, 0], [6, 0, 6, 0]), &[child(RECTANGLE, [0, 0, 1000, 800], 1), inner]);
    let (sheet, left_out) = drawn(&[], &[whole]);
    assert_eq!(left_out, [""; 0]);
    let [half, quarter, _] = sheet.shapes.as_slice() else { panic!("three shapes: {:?}", sheet.shapes) };
    let ([left, top], [middle, center], [right, bottom]) = (corner(&sheet, 2, 2), corner(&sheet, 4, 4), corner(&sheet, 6, 6));
    assert_eq!(edges(&sheet, &half.anchor), [left, top, middle, bottom]);
    assert_eq!(edges(&sheet, &quarter.anchor), [(middle + right) / 2, center, right, bottom]);
    assert_eq!((half.kind, quarter.kind), (ShapeKind::Rectangle, ShapeKind::Ellipse));
}

/// Newer versions of Excel write the box of a group in other units than its shapes, which fill it then.
#[test]
fn a_group_with_a_box_in_other_units_is_filled_by_its_shapes() {
    let line = shape(&[head(LINE, 0x0A02), in_group([635_000, 12_700, 1_270_000, 12_700]), object(DRAWN, 1, 0)]);
    let (sheet, _) = drawn(&[], &[group([50, 1, 100, 1], on_sheet(0, [1, 0, 3, 0], [4, 0, 3, 0]), &[line])]);
    let ([left, top], [right, _]) = (corner(&sheet, 3, 1), corner(&sheet, 3, 4));
    assert_eq!(edges(&sheet, &only(&sheet).anchor), [left, top, right, top]);
}

/// The store of the pictures of a workbook, with one PNG.
fn store(bytes: &[u8]) -> Vec<u8> {
    let blip = atom(0xF01E, 0x6E0, &cat(&[&[7; 16], &[0xFF], bytes]));
    // How many shapes have it is at the 24th byte; there is no name after the description.
    let entry =
        atom(0xF007, 6, &cat(&[&[6, 6], &[7; 16], &[0; 2], &(blip.atoms.len() as u32).to_le_bytes(), &1u32.to_le_bytes(), &[0; 8], &blip.atoms]));
    rec(0x00EB, &container(0xF000, &[atom(0xF006, 0, &[0; 16]), container(0xF001, &[entry])]).atoms)
}

#[test]
fn pictures_alone_and_in_groups_are_read() {
    let png = cat(&[&[0x89], b"PNG\r\n\x1a\n", &[1; 40]]);
    let words: Vec<u8> = "A map\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let looks = || table(&[(0x4104, 1), (0xC381, words.len() as u32)], &[&words]);
    let alone = shape(&[head(PICTURE, 0x0A00), looks(), on_sheet(2, [0, 0, 0, 0], [1, 0, 1, 0]), object(8, 1, 0)]);
    let inside = shape(&[head(PICTURE, 0x0A02), looks(), in_group([0, 0, 10, 10]), object(8, 2, 0)]);
    let missing = shape(&[head(PICTURE, 0x0A00), table(&[(0x4104, 7)], &[]), on_sheet(2, [0, 0, 9, 0], [1, 0, 10, 0]), object(8, 3, 0)]);
    let in_a_group = group([0, 0, 10, 10], on_sheet(0, [2, 0, 2, 0], [4, 0, 5, 0]), &[inside]);
    let (sheet, left_out) = drawn(&[store(&png)], &[alone, in_a_group, missing]);
    let [alone, inside] = sheet.images.as_slice() else { panic!("two pictures: {:?}", sheet.images.len()) };
    for image in [alone, inside] {
        assert_eq!((image.data.as_slice(), image.mime.as_str(), image.alt.as_str()), (&png[..], "image/png", "A map"));
    }
    let ([left, top], [right, bottom]) = (corner(&sheet, 2, 2), corner(&sheet, 5, 4));
    assert_eq!(edges(&sheet, &inside.anchor), [left, top, right, bottom]);
    assert_eq!(left_out.len(), 1, "the one that is not in the store is told: {left_out:?}");
}

/// What cannot be shown is told, but not what no person put there: the arrows of Excel beside its filters and lists.
#[test]
fn what_is_left_out_is_told() {
    let place = || on_sheet(0, [0, 0, 0, 0], [1, 0, 1, 0]);
    let of_kind = |kind: u16, flags: u16| shape(&[head(TEXT_BOX, 0x0A00), place(), object(kind, 1, flags)]);
    let told = |shapes: &[Part]| {
        let (sheet, left_out) = drawn(&[], shapes);
        assert!(sheet.shapes.is_empty() && sheet.images.is_empty(), "{:?}", sheet.shapes);
        left_out
    };
    assert_eq!(told(&[of_kind(DROP_DOWN, 0x2101)]), [""; 0]);
    assert!(matches!(told(&[of_kind(DROP_DOWN, 0x0011)]).as_slice(), [form] if form.contains("Form controls")));
    assert!(matches!(told(&[of_kind(CHART, 0)]).as_slice(), []));
    // One the person made invisible.
    let hidden = shape(&[head(RECTANGLE, 0x0A00), table(&[(0x03BF, 0x0002_0002)], &[]), place(), object(DRAWN, 1, 0)]);
    assert!(matches!(told(&[hidden]).as_slice(), [drawing] if drawing.contains("drawings")));
}

#[test]
fn a_note_is_in_its_box() {
    let place = on_sheet(3, [2, 512, 1, 0], [5, 0, 7, 128]);
    let note_box = shape(&[head(TEXT_BOX, 0x0A00), place, object(NOTE_BOX, 5, 0x4011), text(0x0212, "Ana:\nSee below", 0)]);
    // On B3, shown all the time.
    let note = rec(0x001C, &cat(&[&u16s(&[2, 1, 0x0002, 5]), &xlstr("Ana"), &[0]]));
    let (wb, _) = read(&[], &[drawing(&[note_box]).concat(), note]);
    let sheet = &wb.sheets[0];
    assert!(sheet.shapes.is_empty(), "the box of a note is no shape");
    let note = sheet.comments.get(&CellRef::new(2, 1)).expect("the cell has a note");
    assert_eq!((note.author.as_str(), note.text.as_str(), note.visible), ("Ana", "See below", true));
    let place = note.note_box.as_ref().expect("the box is not where a new one would be");
    assert_eq!((place.from.col, place.from.row, place.to.col, place.to.row), (1, -1, 4, 5));
    let half = (f64::from(sheet.col_width(2)) / 2.0).round() as u32;
    assert_eq!((place.from.col_px, place.from.row_px, place.to.col_px), (half, 0, 0));
}

/// Atoms that say they are longer than the drawing, or that hold themselves over and over, end nowhere bad.
#[test]
fn broken_drawings_do_no_harm() {
    let whole = drawing(&[shape(&[head(RECTANGLE, 0x0A00), on_sheet(0, [0, 0, 0, 0], [1, 0, 1, 0]), object(DRAWN, 1, 0)])]).concat();
    for cut in 0..whole.len() - 4 {
        let mut broken = whole.clone();
        // The first record is an MsoDrawing one: its size goes with what is left of it.
        broken[4 + cut % 60] ^= 0xFF;
        let _ = read(&[], &[broken]);
    }
    let mut deep = atom(0xF004, 0, &[]);
    for _ in 0..200 {
        deep = container(0xF003, &[deep]);
    }
    let (sheet, _) = drawn(&[], &[deep]);
    assert!(sheet.shapes.is_empty());
}
