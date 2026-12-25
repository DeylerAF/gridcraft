//! What the cells of an `.xls` look like where its old records say it roughly: the exact colours and the theme of Excel 2007, the
//! fonts of parts of a text. And what the file says of itself as a document. Every record is put together here from the
//! structures of [MS-XLS] and [MS-OLEPS]; no file of Excel is used.

use gridcraft_core::{CellRef, Value};
use gridcraft_model::style::GradientKind;
use gridcraft_model::{Color, DocProps, PatternType, ReadingOrder, RichRun, Style, StyleId, Underline, Workbook};

use super::make_zip;
use super::xls_sheet_tests::{newer, read, stream};
use super::xls_tests::{cat, cell, compound, dir_entry, put32, rec, u16s};
use crate::read_xls;

/// A font: its size in points, its effects, the number of its colour, how heavy it is and its name.
fn font(points: u16, effects: u16, color: u16, weight: u16, name: &str) -> Vec<u8> {
    rec(0x0031, &cat(&[&u16s(&[points * 20, effects, color, weight, 0]), &[0, 2, 0, 0, name.len() as u8, 0], name.as_bytes()]))
}

/// A cell format: its font, its flags and its fill, which is a pattern with a colour in front of one behind.
fn xf(font: u16, flags: u16, (pattern, front, behind): (u32, u16, u16)) -> Vec<u8> {
    let look = cat(&[&[0x20, 0, 0, 0], &[0; 4], &(pattern << 26).to_le_bytes(), &u16s(&[front | behind << 7])]);
    rec(0x00E0, &cat(&[&u16s(&[font, 0, flags]), &look]))
}

const NO_FILL: (u32, u16, u16) = (0, 64, 65);

/// The sum of the cell formats, with the table of [MS-OSHARED] 2.4.3.
fn sum_of(formats: &[Vec<u8>]) -> u32 {
    let step = |at: u32| (0..8).fold(at << 24, |sum, _| if sum >> 31 == 1 { sum << 1 ^ 0xAF } else { sum << 1 });
    let steps: Vec<u32> = (0..256).map(step).collect();
    let bytes = formats.iter().flat_map(|record| &record[4..]);
    bytes.fold(0, |sum: u32, byte| sum << 8 ^ steps[(sum >> 24) as usize ^ usize::from(*byte)])
}

/// The record that says which cell formats the exact looks belong to.
fn belongs_to(formats: &[Vec<u8>], sum: u32) -> Vec<u8> {
    newer(0x087C, &cat(&[&u16s(&[0, formats.len() as u16]), &sum.to_le_bytes()]))
}

/// What Excel 2007 says of the format `at`.
fn exact(at: u16, properties: &[Vec<u8>]) -> Vec<u8> {
    newer(0x087D, &cat(&[&u16s(&[0, at, 0, properties.len() as u16]), &properties.concat()]))
}

/// A colour of a part of a format: its kind (2 is an exact one, 3 one of the theme), how much lighter it is and what it is.
fn color(part: u16, kind: u16, tint: i16, value: u32) -> Vec<u8> {
    cat(&[&u16s(&[part, 20, kind]), &tint.to_le_bytes(), &value.to_le_bytes(), &[0; 8]])
}

fn number(col: u16, format: u16) -> Vec<u8> {
    rec(0x0203, &cat(&[&cell(0, col, format), &1f64.to_le_bytes()]))
}

fn style_at(wb: &Workbook, col: u32) -> &Style {
    wb.styles.get(wb.sheets[0].cell(CellRef::new(0, col)).expect("the cell has something in it").style)
}

/// Two formats: the usual one, and one with a grey fill and red text, which are really a pink and a dark blue of the theme.
fn pink(sum: impl Fn(&[Vec<u8>]) -> u32) -> Workbook {
    let formats = [xf(0, 0, NO_FILL), xf(1, 0, (1, 22, 64))];
    let looks = exact(1, &[color(4, 2, 0, 0x00CE_C7FF), color(13, 3, -8192, 4), u16s(&[15, 6, 20])]);
    let fonts = [font(10, 0, 0x7FFF, 400, "Arial"), font(10, 0, 10, 700, "Arial")];
    read(&[fonts.concat(), formats.concat(), belongs_to(&formats, sum(&formats)), looks], &[number(0, 1)]).0
}

#[test]
fn the_exact_looks_of_excel_2007_win_over_the_rough_ones() {
    let wb = pink(sum_of);
    let style = style_at(&wb, 0);
    assert_eq!((style.fill.pattern, style.fill.fg), (PatternType::Solid, Color::Rgb(0xFFC7CE)));
    assert_eq!((style.font.color, style.font.bold), (Color::Theme(4, -250), true));
    assert_eq!(style.align.indent, 20);
}

/// An older program that changed the formats left what it does not know as it was: then the sum is no longer theirs.
#[test]
fn exact_looks_of_formats_that_were_changed_since_say_nothing() {
    let wb = pink(|formats| sum_of(formats) ^ 1);
    let style = style_at(&wb, 0);
    assert_eq!((style.fill.fg, style.font.color, style.align.indent), (Color::Rgb(0xC0C0C0), Color::Rgb(0xFF0000), 0));
}

/// The sum of what a new workbook of Excel 2003 has as its first format, worked out by another program.
#[test]
fn the_sum_of_the_formats_is_the_one_of_office() {
    assert_eq!(sum_of(&[xf(0, 0xFFF5, NO_FILL)]), 0xB322_6A7F);
    assert_eq!(sum_of(&[xf(0, 0xFFF5, NO_FILL), xf(5, 1, (1, 22, 64))]), 0x7061_F9DD);
}

#[test]
fn a_gradient_is_a_fill_too() {
    let stop = |rgb: u32, at: f64| cat(&[&u16s(&[2]), &rgb.to_le_bytes(), &at.to_le_bytes(), &0f64.to_le_bytes()]);
    let way = cat(&[&0u32.to_le_bytes(), &90f64.to_le_bytes(), &[0; 32], &2u32.to_le_bytes(), &stop(0xFF, 0.0), &stop(0xFF00, 1.0)]);
    let gradient = cat(&[&u16s(&[6, way.len() as u16 + 4]), &way]);
    let formats = [xf(0, 0, NO_FILL), xf(0, 0, (1, 22, 64))];
    let globals = [font(10, 0, 0x7FFF, 400, "Arial"), formats.concat(), belongs_to(&formats, sum_of(&formats)), exact(1, &[gradient])];
    let (wb, _) = read(&globals, &[number(0, 1)]);
    let gradient = style_at(&wb, 0).fill.gradient.as_ref().expect("the fill is a gradient");
    assert_eq!(gradient.kind, GradientKind::linear(90.0));
    assert_eq!(gradient.stops.iter().map(|stop| stop.color).collect::<Vec<_>>(), [Color::Rgb(0xFF0000), Color::Rgb(0x00FF00)]);
}

#[test]
fn the_theme_is_the_one_in_the_file_or_the_first_one_of_excel() {
    let (wb, _) = read(&[newer(0x0896, &124_226u32.to_le_bytes())], &[]);
    assert_eq!((wb.theme.major_font.as_str(), wb.theme.colors[4]), ("Cambria", 0x4F81BD));

    // A package of its own, in two records.
    let color = |name: &str, rgb: &str| format!("<a:{name}><a:srgbClr val=\"{rgb}\"/></a:{name}>");
    let names = ["dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"];
    let colors: String = names.iter().enumerate().map(|(at, name)| color(name, &format!("0000{at:02X}"))).collect();
    let fonts = "<a:fontScheme name=\"F\"><a:majorFont><a:latin typeface=\"Big\"/></a:majorFont><a:minorFont><a:latin typeface=\"Small\"/></a:minorFont></a:fontScheme>";
    let theme = format!(
        "<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Own\"><a:themeElements><a:clrScheme name=\"C\">{colors}</a:clrScheme>{fonts}</a:themeElements></a:theme>"
    );
    let package = make_zip(&[("theme/theme/theme1.xml", theme.as_bytes())]);
    let (first, rest) = package.split_at(package.len() / 2);
    let (wb, _) = read(&[newer(0x0896, &cat(&[&0u32.to_le_bytes(), first])), newer(0x087F, rest)], &[]);
    assert_eq!((wb.theme.name.as_str(), wb.theme.minor_font.as_str(), wb.theme.colors[4]), ("Own", "Small", 0x000004));
    // Without that record it is the one of the program.
    assert_eq!(read(&[], &[]).0.theme, gridcraft_model::Theme::default());
}

#[test]
fn fonts_have_all_their_effects_and_the_colours_of_the_workbook() {
    // The ninth colour is one of the workbook's own.
    let palette = rec(0x0092, &cat(&[&u16s(&[2]), &[1, 2, 3, 0], &[0x12, 0x34, 0x56, 0]]));
    let fonts = [font(10, 0, 0x7FFF, 400, "Arial"), font(14, 0x02 | 0x08 | 0x10 | 0x20 | 0x40 | 0x80, 9, 700, "Georgia")];
    // The first format is of the Normal style; the second has an apostrophe and goes from right to left.
    let turned = {
        let mut format = xf(1, 0x0008, NO_FILL);
        format[4 + 8] = 0x80;
        format
    };
    let (wb, _) = read(&[fonts.concat(), xf(0, 1, NO_FILL), turned, palette], &[number(0, 0), number(1, 1)]);
    let normal = &wb.styles.get(StyleId::DEFAULT).font;
    assert_eq!((normal.name.as_str(), normal.size, normal.color, normal.auto_color), ("Arial", 10.0, Color::Auto, true));
    assert_eq!(wb.sheets[0].cell(CellRef::new(0, 0)).unwrap().style, StyleId::DEFAULT);
    let style = style_at(&wb, 1);
    let font = &style.font;
    assert_eq!((font.name.as_str(), font.size, font.color, font.underline), ("Georgia", 14.0, Color::Rgb(0x123456), Underline::None));
    assert!([font.bold, font.italic, font.strike, font.outline, font.shadow, font.condense, font.extend].iter().all(|on| *on), "{font:?}");
    assert!(style.quote_prefix);
    assert_eq!(style.align.reading_order, Some(ReadingOrder::RightToLeft));
}

/// The parts of a text start at a character and have a font of their own; what is before the first one has the font of the cell.
/// The list of texts goes on from one record to the next wherever it was full: among the characters, which then say anew how wide
/// they are, and among the parts.
#[test]
fn parts_of_a_text_have_their_own_fonts() {
    let fonts: Vec<u8> = [("Arial", 400), ("One", 400), ("Two", 400), ("Three", 400), ("Heavy", 700), ("Thin", 400)]
        .iter()
        .flat_map(|(name, weight)| font(10, 0, 0x7FFF, *weight, name))
        .collect();
    let plain = cat(&[&u16s(&[5]), &[0], b"plain"]);
    // Two parts: from the fifth character on in the font after the fourth, which no record has the number of, and from the ninth.
    let first = cat(&[&2u32.to_le_bytes(), &2u32.to_le_bytes(), &plain, &u16s(&[12]), &[0x08], &u16s(&[2]), b"one tw"]);
    let second = cat(&[&[1], &u16s(&"o thrŁ".encode_utf16().collect::<Vec<_>>()), &u16s(&[4, 5])]);
    let texts = cat(&[&rec(0x00FC, &first), &rec(0x003C, &second), &rec(0x003C, &u16s(&[8, 6]))]);
    let label = |col: u16, text: u32| rec(0x00FD, &cat(&[&cell(0, col, 0), &text.to_le_bytes()]));
    let (wb, _) = read(&[fonts, xf(0, 0, NO_FILL), texts], &[label(0, 0), label(1, 1)]);
    let sheet = &wb.sheets[0];
    assert_eq!(sheet.cell(CellRef::new(0, 0)).unwrap().rich, None);
    let cell = sheet.cell(CellRef::new(0, 1)).unwrap();
    assert_eq!(cell.value, Value::from("one two thrŁ"));
    let runs = &cell.rich.as_ref().expect("the text has parts").runs;
    let part = |run: &RichRun| (run.text.clone(), run.font.as_ref().map(|font| (font.name.clone(), font.bold)));
    let expected = [("one ", None), ("two ", Some(("Heavy", true))), ("thrŁ", Some(("Thin", false)))];
    let expected = expected.map(|(text, font)| (text.to_string(), font.map(|(name, bold)| (name.to_string(), bold))));
    assert_eq!(runs.iter().map(part).collect::<Vec<_>>(), expected);
}

/// A compound file with several streams, each of them long enough for the large sectors.
fn file_of(streams: &[(&str, Vec<u8>)]) -> Vec<u8> {
    const END: u32 = 0xFFFF_FFFE;
    const SECTORS: usize = 10;
    // The first sector is the table of sectors and the second one the directory.
    let start = |at: usize| (2 + SECTORS * at) as u32;
    let mut directory = dir_entry("Root Entry", 5, 1, END, 0).to_vec();
    let mut table = vec![0xFFFF_FFFD, END];
    let mut data = Vec::new();
    for (at, (name, stream)) in streams.iter().enumerate() {
        let mut entry = dir_entry(name, 2, u32::MAX, start(at), (SECTORS * 512) as u32);
        if at + 1 < streams.len() {
            put32(&mut entry, 72, at as u32 + 2);
        }
        directory.extend(entry);
        table.extend((1..SECTORS as u32).map(|next| start(at) + next).chain([END]));
        assert!(stream.len() <= SECTORS * 512);
        data.extend(stream.iter().copied().chain(std::iter::repeat(0)).take(SECTORS * 512));
    }
    directory.resize(512, 0);
    table.resize(128, u32::MAX);
    let mut file = compound("Workbook", &[0; 5000])[..512].to_vec();
    put32(&mut file, 48, 1);
    cat(&[&file, &table.iter().flat_map(|sector| sector.to_le_bytes()).collect::<Vec<_>>(), &directory, &data])
}

/// A stream of properties, by their numbers.
fn properties(values: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let (mut places, mut data) = (Vec::new(), Vec::new());
    for (number, value) in values {
        let at = (8 + 8 * values.len() + data.len()) as u32;
        places.extend([number.to_le_bytes(), at.to_le_bytes()].concat());
        data.extend(value);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    let size = (8 + places.len() + data.len()) as u32;
    let head = cat(&[&u16s(&[0xFFFE, 0]), &[0; 20], &1u32.to_le_bytes(), &[0; 16], &48u32.to_le_bytes()]);
    cat(&[&head, &size.to_le_bytes(), &(values.len() as u32).to_le_bytes(), &places, &data])
}

#[test]
fn the_properties_of_the_document_are_read_in_its_code_page() {
    let page = |number: u16| (1, cat(&[&2u32.to_le_bytes(), &u16s(&[number])]));
    let narrow = |text: &[u8]| cat(&[&0x1Eu32.to_le_bytes(), &(text.len() as u32 + 1).to_le_bytes(), text, &[0]]);
    let wide = |text: &str| {
        let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
        cat(&[&0x1Fu32.to_le_bytes(), &(units.len() as u32).to_le_bytes(), &u16s(&units)])
    };
    // 1970 and a day, and none: a moment is counted from 1601.
    let moment = |days: u64| cat(&[&0x40u32.to_le_bytes(), &(days * 864_000_000_000).to_le_bytes()]);
    // In Cyrillic: a title of one byte a character, and an author of two.
    let summary = properties(&[
        page(1251),
        (2, narrow(&[0xCE, 0xF2, 0xF7, 0xB8, 0xF2])),
        (4, wide("Ωmega")),
        (6, narrow(b"Two\nlines")),
        (8, wide("Sam")),
        (11, moment(0)),
        (12, moment(134_774 + 1)),
        (13, moment(134_774 + 31)),
        (18, narrow(b"Another program")),
    ]);
    let more = properties(&[page(65001), (14, narrow(b"Ann")), (15, narrow("Año".as_bytes()))]);
    let workbook = stream(&[], &[]);
    let streams = [("Workbook", workbook), ("\u{5}SummaryInformation", summary), ("\u{5}DocumentSummaryInformation", more)];
    let props = read_xls(&file_of(&streams)).unwrap().0.props;
    let expected = DocProps {
        title: "Отчёт".into(),
        author: "Ωmega".into(),
        description: "Two\nlines".into(),
        company: "Año".into(),
        created: "1970-01-02T00:00:00Z".into(),
        modified: "1970-02-01T00:00:00Z".into(),
        last_saved_by: "Sam".into(),
        others: [("Manager".to_string(), "Ann".to_string())].into(),
        ..DocProps::default()
    };
    assert_eq!(props, expected);
}

/// Properties that say they are elsewhere, or longer than they are, are left out; the workbook is read.
#[test]
fn broken_properties_are_left_out() {
    let text = cat(&[&0x1Eu32.to_le_bytes(), &0xFFFF_FFF0u32.to_le_bytes(), b"abc"]);
    let mut summary = properties(&[(2, text), (3, cat(&[&0x1Eu32.to_le_bytes(), &4u32.to_le_bytes(), b"abc\0"]))]);
    // The subject is far past the end.
    put32(&mut summary, 48 + 8 + 8 + 4, 0x7FFF_FFFF);
    for summary in [summary, vec![0xFE, 0xFF], Vec::new()] {
        let streams = [("Workbook", stream(&[], &[])), ("\u{5}SummaryInformation", summary)];
        assert_eq!(read_xls(&file_of(&streams)).unwrap().0.props, DocProps::default());
    }
}
