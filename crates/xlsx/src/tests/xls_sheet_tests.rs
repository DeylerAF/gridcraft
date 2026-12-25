//! What a sheet of an `.xls` says of itself beside its cells: the page, the view, the sizes, the conditional formats, the
//! filter, the links and the lock. Every record is put together here from the structures of [MS-XLS]; no file of Excel is used.

use gridcraft_core::{CellRef, MAX_COLS, MAX_ROWS, RangeRef};
use gridcraft_model::{
    AutoFilter, CfRule, Color, CondFormat, DateGroup, DynamicKind, ErrorCheck, FilterCriterion, NoButton, Orientation, PageOrder, PasswordHash,
    PrintSettings, ShowObjects, Workbook,
};

use super::xls_tests::{bof, cat, cell, compound, eof, rec, u16s, xlstr};
use crate::{ReadReport, read_xls};

const PORTRAIT: u16 = 0x0002;
const NO_PRINTER: u16 = 0x0004;
const FROZEN: u16 = 0x0008;
const FIT_TO_PAGE: u16 = 0x0100;

/// A workbook of one worksheet, "Sheet1": what the workbook says of itself, and the records of the sheet.
pub(super) fn read(globals: &[Vec<u8>], sheet: &[Vec<u8>]) -> (Workbook, ReadReport) {
    read_xls(&compound("Workbook", &stream(globals, sheet))).unwrap()
}

pub(super) fn stream(globals: &[Vec<u8>], sheet: &[Vec<u8>]) -> Vec<u8> {
    let bound_sheet = |at: u32| rec(0x0085, &cat(&[&at.to_le_bytes(), &[0, 0, 6, 0], b"Sheet1"]));
    let globals = |at: u32| cat(&[&bof(0x0005), &globals.concat(), &bound_sheet(at), &eof()]);
    cat(&[&globals(globals(0).len() as u32), &bof(0x0010), &sheet.concat(), &eof()])
}

fn of_sheet(records: &[Vec<u8>]) -> Workbook {
    read(&[], records).0
}

fn print_of(wb: &Workbook) -> &PrintSettings {
    &wb.sheets[0].print
}

fn at(a1: &str) -> CellRef {
    CellRef::parse(a1).unwrap()
}

fn range(a1: &str) -> RangeRef {
    RangeRef::parse(a1).unwrap()
}

/// `Ref8`: rows, then columns.
fn ref8(rows: (u16, u16), cols: (u16, u16)) -> Vec<u8> {
    u16s(&[rows.0, rows.1, cols.0, cols.1])
}

/// The twelve bytes before the data of the records Excel 2007 added.
pub(super) fn newer(id: u16, data: &[u8]) -> Vec<u8> {
    rec(id, &cat(&[&u16s(&[id, 0]), &[0; 8], data]))
}

fn setup(paper: u16, scale: u16, fit: (u16, u16), flags: u16, header: f64, footer: f64) -> Vec<u8> {
    let words = u16s(&[paper, scale, 7, fit.0, fit.1, flags, 600, 600]);
    rec(0x00A1, &cat(&[&words, &header.to_le_bytes(), &footer.to_le_bytes(), &u16s(&[1])]))
}

fn margin(id: u16, inches: f64) -> Vec<u8> {
    rec(id, &inches.to_le_bytes())
}

fn breaks(id: u16, after: &[u16]) -> Vec<u8> {
    let each: Vec<u8> = after.iter().flat_map(|at| u16s(&[*at, 0, 255])).collect();
    rec(id, &cat(&[&u16s(&[after.len() as u16]), &each]))
}

/// The flags, the first row and column that are seen, and the zooms of the page breaks and of the normal view.
fn window2(flags: u16, top: u16, left: u16, zooms: (u16, u16)) -> Vec<u8> {
    rec(0x023E, &u16s(&[flags, top, left, 64, 0, zooms.0, zooms.1, 0, 0]))
}

fn zoom(percent: u16) -> Vec<u8> {
    rec(0x00A0, &u16s(&[percent, 100]))
}

fn pane(x: u16, y: u16, top: u16, left: u16, active: u8) -> Vec<u8> {
    rec(0x0041, &cat(&[&u16s(&[x, y, top, left]), &[active, 0]]))
}

/// The active cell of a pane and the one range that is selected there.
fn selection(pane: u8, active: (u16, u16), rows: (u16, u16), cols: (u8, u8)) -> Vec<u8> {
    rec(0x001D, &cat(&[&[pane], &u16s(&[active.0, active.1, 0, 1]), &u16s(&[rows.0, rows.1]), &[cols.0, cols.1]]))
}

fn sheet_flags(flags: u16) -> Vec<u8> {
    rec(0x0081, &u16s(&[flags]))
}

fn number(row: u16, col: u16, value: f64) -> Vec<u8> {
    rec(0x0203, &cat(&[&cell(row, col, 0), &value.to_le_bytes()]))
}

#[test]
fn the_page_is_the_one_of_the_file() {
    let wb = of_sheet(&[
        margin(0x26, 0.5),
        margin(0x27, 0.6),
        margin(0x28, 0.75),
        margin(0x29, 0.8),
        setup(9, 85, (1, 1), 0x0001 | 0x0008 | 0x0010 | 0x0020 | 0x0080 | 0x0400, 0.3, 0.4),
    ]);
    let print = print_of(&wb);
    assert_eq!((print.paper.as_str(), print.scale, print.orientation), ("A4", 85, Orientation::Landscape));
    assert_eq!(print.margins, [0.5, 0.6, 0.75, 0.8, 0.3, 0.4]);
    assert_eq!((print.page_order, print.black_and_white, print.draft), (PageOrder::OverThenDown, Some(true), true));
    assert_eq!(print.first_page_number, Some(7));
    assert!(print.note_print_mode.is_some() && print.error_print_mode.is_some());
    assert_eq!(print.fit_to, None, "the sheet does not ask to be fitted");
    // Without a record of them the margins are the ones Excel 2003 has for a new sheet, not the ones of today.
    let old = of_sheet(&[]);
    assert_eq!(print_of(&old).margins, [0.75, 0.75, 1.0, 1.0, 0.5, 0.5]);
}

/// Without a printer the paper, the scale and the orientation mean nothing; the margins and how many pages it fits do.
#[test]
fn what_no_printer_said_is_not_taken_from_the_page() {
    let usual = PrintSettings::default();
    let wb = of_sheet(&[setup(9, 40, (2, 3), NO_PRINTER, 0.9, 0.8), sheet_flags(FIT_TO_PAGE)]);
    let print = print_of(&wb);
    assert_eq!((&print.paper, print.scale, print.orientation), (&usual.paper, usual.scale, usual.orientation));
    assert_eq!((print.margins[4], print.margins[5], print.fit_to), (0.9, 0.8, Some((2, 3))));
    let wb = of_sheet(&[setup(1, 100, (2, 0), PORTRAIT, 0.3, 0.3), sheet_flags(FIT_TO_PAGE)]);
    assert_eq!((print_of(&wb).fit_to, print_of(&wb).orientation), (Some((2, 0)), Orientation::Portrait));
}

#[test]
fn breaks_and_what_else_is_printed_are_read() {
    let flag = |id: u16, on: u16| rec(id, &u16s(&[on]));
    let wb = of_sheet(&[breaks(0x001B, &[20, 40]), breaks(0x001A, &[5]), flag(0x0083, 1), flag(0x0084, 0), flag(0x002B, 1), flag(0x002A, 1)]);
    let print = print_of(&wb);
    assert_eq!((print.row_breaks.as_slice(), print.col_breaks.as_slice()), (&[20, 40][..], &[5][..]));
    assert_eq!((print.center_h, print.center_v, print.gridlines, print.headings), (true, false, true, true));
}

#[test]
fn headers_and_footers_are_read_also_those_of_the_first_and_the_even_pages() {
    let plain = [rec(0x0014, &xlstr("Page &P")), rec(0x0015, &xlstr("Printed &D"))];
    let wb = of_sheet(&plain);
    let print = print_of(&wb);
    assert_eq!((print.header.as_str(), print.footer.as_str()), ("Page &P", "Printed &D"));
    assert!(!print.different_first && !print.different_odd_even && print.hf_scale_with_doc && !print.hf_align_with_margins);

    // An even header, no even footer, a first header of two bytes a character and a first footer.
    let wide = cat(&[&u16s(&[2]), &[1], &u16s(&[0x03A9, 'x' as u16])]);
    let more = cat(&[&[0; 16], &u16s(&[0x0001 | 0x0002 | 0x0008, 4, 0, 2, 5]), &xlstr("Even"), &wide, &xlstr("First")]);
    let wb = of_sheet(&[plain.concat(), newer(0x089C, &more)]);
    let print = print_of(&wb);
    assert_eq!((print.even_header.as_str(), print.even_footer.as_str()), ("Even", ""));
    assert_eq!((print.first_header.as_str(), print.first_footer.as_str()), ("Ωx", "First"));
    assert!(print.different_first && print.different_odd_even && !print.hf_scale_with_doc && print.hf_align_with_margins);
}

#[test]
fn frozen_panes_the_zoom_and_the_selection_are_read() {
    let selections = [selection(3, (0, 0), (0, 0), (0, 0)), selection(0, (12, 6), (10, 12), (5, 6))].concat();
    let wb = of_sheet(&[window2(FROZEN, 0, 0, (0, 0)), zoom(85), pane(2, 3, 10, 5, 0), selections]);
    let sheet = &wb.sheets[0];
    assert_eq!((sheet.freeze, sheet.zoom), (Some((3, 2)), 85));
    assert_eq!((sheet.view_top_left, sheet.view_active, sheet.view_range), (at("F11"), at("G13"), Some(range("F11:G13"))));
}

/// The zoom of the view in use has a record of its own; the window has those of the other views.
#[test]
fn each_view_keeps_its_zoom() {
    let page_breaks = of_sheet(&[window2(0x0800, 0, 0, (70, 120)), zoom(55)]);
    let shown = &page_breaks.sheets[0];
    assert_eq!((shown.view, shown.zoom), (gridcraft_model::SheetViewMode::PageBreakPreview, 55));
    assert_eq!((shown.view_zooms.normal, shown.view_zooms.page_break_preview), (Some(120), Some(55)));
    let normal = of_sheet(&[window2(0, 0, 0, (70, 120))]);
    assert_eq!((normal.sheets[0].zoom, normal.sheets[0].view_zooms.page_break_preview), (100, Some(70)), "no zoom record is 100 %");
}

#[test]
fn a_window_divided_without_being_frozen_stays_divided() {
    let wb = of_sheet(&[window2(0, 0, 0, (0, 0)), pane(1440, 720, 3, 0, 3)]);
    let sheet = &wb.sheets[0];
    let split = sheet.split_pane.as_ref().expect("the window is divided");
    assert_eq!((sheet.freeze, split.x, split.y), (None, Some(1440.0), Some(720.0)));
    assert_eq!((split.active_pane.as_deref(), split.top_left), (Some("topLeft"), Some(at("A4"))));
}

#[test]
fn records_that_end_too_soon_say_nothing_and_the_others_are_read() {
    let cut_short = cat(&[&u16s(&[5]), &u16s(&[7, 0, 255])]);
    let wb = of_sheet(&[rec(0x00A1, &[0; 10]), rec(0x001B, &cut_short), rec(0x0083, &u16s(&[1])), rec(0x01B8, &[0; 20]), rec(0x0862, &[0; 9])]);
    let print = print_of(&wb);
    assert_eq!((print.row_breaks.as_slice(), print.center_h), (&[7][..], true));
    assert_eq!(print.paper, PrintSettings::default().paper);
}

/// Columns have two bytes in the file, so a broken one can point past the last column.
#[test]
fn the_view_stays_on_the_grid() {
    let far = 60_000;
    let wb = of_sheet(&[window2(FROZEN, far, far, (0, 0)), pane(far, far, far, far, 0), selection(0, (far, far), (far, far), (1, 1))]);
    let sheet = &wb.sheets[0];
    assert!(sheet.view_top_left.is_valid() && sheet.view_active.is_valid());
    assert!(sheet.freeze.is_some_and(|(rows, cols)| rows < MAX_ROWS && cols < MAX_COLS));
}

#[test]
fn rows_and_columns_without_a_size_have_the_one_of_the_sheet() {
    let column = |first: u16, last: u16, width: u16| rec(0x007D, &u16s(&[first, last, width, 0, 0x0002, 0]));
    let row = rec(0x0208, &cat(&[&u16s(&[1, 0, 1, 400, 0, 0]), &0x0140u32.to_le_bytes()]));
    let records = [
        rec(0x0225, &u16s(&[0x0001, 500])),
        rec(0x0055, &u16s(&[11])),
        rec(0x0099, &u16s(&[3000])),
        // Of an old grid of 256 columns: the last one stands for all that come after it here.
        column(2, 256, 5120),
        row,
        number(0, 0, 1.0),
        number(1, 0, 2.0),
        number(4, 0, 3.0),
    ];
    let (wb, report) = read(&[], &records);
    let sheet = &wb.sheets[0];
    assert_eq!(sheet.xlsx_default_row.map(|row| (row.points, row.custom)), Some((25.0, true)));
    assert_eq!((sheet.default_row_height, sheet.row_height(1)), (crate::tables::pt_to_px(25.0), crate::tables::pt_to_px(20.0)));
    assert_eq!(sheet.default_col_width, crate::tables::col_width_to_px(3000.0 / 256.0));
    let wide = crate::tables::col_width_to_px(20.0);
    assert_eq!([1, 2, 255, 256, MAX_COLS - 1].map(|col| sheet.col_width(col) == wide), [false, true, true, true, true]);
    // The rows with something in them and no height of their own get the one their texts need.
    assert_eq!(report.unmeasured_rows, [(0, 0, 0), (0, 4, 4)]);
}

#[test]
fn names_for_the_macros_the_tab_and_the_sums_are_read() {
    // The colour Excel 2003 knows, and the exact one: green, a tenth lighter than the theme has it.
    let tab = |old: u32, of: u32| {
        let exact = cat(&[&3u32.to_le_bytes(), &6u32.to_le_bytes(), &0.1f64.to_le_bytes()]);
        newer(0x0862, &cat(&[&0x28u32.to_le_bytes(), &old.to_le_bytes(), &of.to_le_bytes(), &exact]))
    };
    let (wb, _) = read(&[rec(0x01BA, &xlstr("ThisWorkbook"))], &[rec(0x01BA, &xlstr("Sheet7")), tab(50, 50), sheet_flags(0x0040)]);
    let sheet = &wb.sheets[0];
    assert_eq!((wb.code_name.as_deref(), sheet.code_name.as_deref()), (Some("ThisWorkbook"), Some("Sheet7")));
    assert_eq!(sheet.tab_color, Some(Color::Theme(6, 100)));
    assert_eq!((sheet.summary_below, sheet.summary_right), (true, false));
    // Excel 2003 gave the tab another colour: the exact one is of the one before.
    let (wb, _) = read(&[], &[tab(10, 50)]);
    assert_eq!(wb.sheets[0].tab_color, Some(Color::Rgb(0xFF0000)));
}

#[test]
fn the_window_the_locks_and_the_hidden_objects_of_the_workbook_are_read() {
    // Without the bar across, without tabs, the tabs with 700 of a thousand parts.
    let window = rec(0x003D, &u16s(&[0, 0, 100, 100, 0x0010, 0, 0, 1, 700]));
    let sharing = rec(0x005B, &cat(&[&u16s(&[1, 0xCB9C]), &xlstr("Ana")]));
    let private = newer(0x0863, &[0, 0, 0, 0, 0x04, 0, 0, 0]);
    let locks = [rec(0x0012, &u16s(&[1])), rec(0x0013, &u16s(&[0x83AF]))].concat();
    let (wb, _) = read(&[window, sharing, private, locks, rec(0x008D, &u16s(&[2]))], &[]);
    assert_eq!((wb.view.show_horizontal_scroll, wb.view.show_vertical_scroll, wb.view.show_sheet_tabs), (false, true, false));
    assert_eq!((wb.view.tab_ratio, wb.show_objects, wb.remove_personal_info), (700, ShowObjects::None, true));
    assert_eq!((wb.protected_structure, wb.structure_password), (true, Some(PasswordHash::Legacy(0x83AF))));
    let reservation = wb.write_reservation.expect("the file asks for a password to be changed");
    assert_eq!((reservation.user_name.as_str(), reservation.read_only_recommended), ("Ana", true));
    assert_eq!(reservation.password, Some(PasswordHash::Legacy(0xCB9C)));
}

/// `CondFmt`: how many rules it has and its number, then its cells.
fn cond_fmt(id: u16, rules: u16, rows: (u16, u16), cols: (u16, u16)) -> Vec<u8> {
    let cells = ref8(rows, cols);
    rec(0x01B0, &cat(&[&u16s(&[rules, id << 1]), &cells, &u16s(&[1]), &cells]))
}

/// A condition Excel 2003 understands: the formula TRUE or FALSE, and a plain fill in one of the old colours.
fn old_rule(value: bool) -> Vec<u8> {
    let look = cat(&[&(1u32 << 29).to_le_bytes(), &[0, 0], &((1u32 << 10) | (22 << 23)).to_le_bytes()]);
    rec(0x01B1, &cat(&[&[2, 0], &u16s(&[2, 0]), &look, &[0x1D, u8::from(value)]]))
}

/// What Excel 2007 says of the rule `at` of the format `id`.
fn newer_rule(id: u16, at: u16, template: u8, priority: u16, flags: u8, parameters: [u8; 4]) -> Vec<u8> {
    // The exact colour of the fill: the one behind it.
    let colors = cat(&[&[0; 6], &u16s(&[1, 5, 20, 2, 0]), &0x00CE_C7FFu32.to_le_bytes(), &[0; 8]]);
    let look = cat(&[&(1u32 << 29).to_le_bytes(), &[0, 0], &((1u32 << 10) | (22 << 23)).to_le_bytes(), &colors]);
    let look = cat(&[&(look.len() as u32).to_le_bytes(), &look, &[16], &parameters, &[0; 12]]);
    newer(0x087B, &cat(&[&0u32.to_le_bytes(), &u16s(&[id, at]), &[0, template], &u16s(&[priority]), &[flags, 1], &look]))
}

fn rules(wb: &Workbook) -> &[CondFormat] {
    &wb.sheets[0].cond_formats
}

#[test]
fn conditional_formats_are_the_rules_of_excel_2007_with_their_colours() {
    let records = [
        cond_fmt(1, 2, (0, 9), (0, 0)),
        old_rule(true),
        old_rule(false),
        cond_fmt(2, 1, (0, u16::MAX), (3, 3)),
        old_rule(true),
        newer_rule(1, 0, 27, 3, 0x01, [0; 4]),
        newer_rule(1, 1, 5, 1, 0x03, [1 | 2, 10, 0, 0]),
        // This one is turned off.
        newer_rule(2, 0, 27, 2, 0x00, [0; 4]),
    ];
    let wb = of_sheet(&records);
    let [duplicates, top] = rules(&wb) else { panic!("two rules are on: {:?}", rules(&wb)) };
    assert!(matches!(&duplicates.rule, CfRule::Duplicate { style } if style.fill.fg == Color::Rgb(0xFFC7CE)), "{duplicates:?}");
    assert_eq!((duplicates.priority, duplicates.stop_if_true, duplicates.ranges.as_slice()), (3, false, &[range("A1:A10")][..]));
    assert!(matches!(top.rule, CfRule::Top10 { bottom: false, percent: true, rank: 10, .. }), "{top:?}");
    assert_eq!((top.priority, top.stop_if_true), (1, true));
}

/// A file of Excel 2003: its rules are formulas, the first one that is true is the only one, and the colours are the old ones.
#[test]
fn conditional_formats_of_excel_2003_stop_at_the_first_that_is_true() {
    let wb = of_sheet(&[cond_fmt(1, 2, (0, u16::MAX), (3, 3)), old_rule(true), old_rule(false)]);
    let formats = rules(&wb);
    assert_eq!(formats.iter().map(|format| (format.priority, format.stop_if_true)).collect::<Vec<_>>(), [(1, true), (2, true)]);
    let CfRule::Expression { formula, style } = &formats[0].rule else { panic!("{formats:?}") };
    assert_eq!((formula.as_str(), style.fill.fg), ("TRUE", Color::Rgb(0xC0C0C0)));
    assert_eq!(formats[0].ranges, [RangeRef::new(at("D1"), CellRef::new(MAX_ROWS - 1, 3))], "a whole column is one here too");
}

/// The name that says where the filter is, and the records of the sheet with what it lets through.
fn filtered(records: &[Vec<u8>]) -> AutoFilter {
    // Sheet1!$B$2:$F$20, in the hidden name Excel keeps for the filter of a sheet.
    let area = cat(&[&[0x3B], &u16s(&[0, 1, 19, 1, 5])]);
    let name = rec(0x0018, &cat(&[&u16s(&[0x0021]), &[0, 1], &u16s(&[area.len() as u16, 0, 1]), &[0; 4], &[0, 0x0D], &area]));
    let globals = [rec(0x01AE, &u16s(&[1, 0x0401])), rec(0x0017, &u16s(&[1, 0, 0, 0])), name];
    let (wb, _) = read(&globals, &[rec(0x009D, &u16s(&[5])), records.concat()]);
    wb.sheets[0].autofilter.clone().expect("the sheet has a filter")
}

/// The two conditions of an `AutoFilter`: what they are, and the texts of those with one.
fn old_filter(column: u16, flags: u16, conditions: [&[u8]; 2], texts: &[u8]) -> Vec<u8> {
    let sized = conditions.map(|condition| cat(&[condition, &vec![0; 10 - condition.len()]]));
    rec(0x009E, &cat(&[&u16s(&[column, flags]), &sized[0], &sized[1], texts]))
}

fn values(texts: &[&str], blanks: bool, dates: Vec<DateGroup>) -> FilterCriterion {
    FilterCriterion::Values {
        values: texts.iter().map(|text| text.to_string()).collect(),
        blanks,
        identities: Vec::new(),
        dates,
        calendar_type: None,
    }
}

fn custom(a: (&str, &str), b: Option<(&str, &str)>, and: bool) -> FilterCriterion {
    let own = |(operator, value): (&str, &str)| (operator.to_string(), value.to_string());
    FilterCriterion::Custom { a: own(a), b: b.map(own), and }
}

#[test]
fn the_filter_lets_through_what_it_does_in_the_file() {
    let greater_than_2_5 = cat(&[&[4, 4], &2.5f64.to_le_bytes()]);
    let filter = filtered(&[
        // "yes" or nothing.
        old_filter(0, 0x0001 | 0x0004 | 0x0008, [&[6, 2, 0, 0, 0, 0, 3], &[0x0C, 2]], b"\0yes"),
        // More than 2.5 and at most 7, a number packed in four bytes.
        old_filter(1, 0, [&greater_than_2_5, &cat(&[&[2, 3], &((7u32 << 2) | 2).to_le_bytes()])], &[]),
        // The 20 % at the end.
        old_filter(2, 0x0010 | 0x0040 | (20 << 7), [&[], &[]], &[]),
        // What starts with "a": no text of a list.
        old_filter(3, 0, [&[6, 2, 0, 0, 0, 0, 2], &[]], b"\0a*"),
        old_filter(4, 0, [&[0x0E, 5], &[]], &[]),
    ]);
    assert_eq!(filter.range, range("B2:F20"));
    let expected = [
        values(&["yes"], true, Vec::new()),
        custom((">", "2.5"), Some(("<=", "7")), true),
        FilterCriterion::Top10 { bottom: true, percent: true, count: 20 },
        custom(("=", "a*"), None, false),
        custom(("<>", " "), None, false),
    ];
    assert_eq!(filter.criteria, (0..).zip(expected).collect::<Vec<_>>());
    assert!(filter.no_button.is_empty());
}

/// `AutoFilter12`: how many conditions and dates come after it, and what follows for a colour or an icon.
fn newer_filter(column: u16, hidden: bool, kind: (u32, u32), parts: &[Vec<u8>], dates: u32, more: &[u8]) -> Vec<u8> {
    let conditions = parts.len() as u32 - dates;
    let numbers: Vec<u8> = [u32::from(hidden), kind.0, kind.1, conditions, dates].iter().flat_map(|number| number.to_le_bytes()).collect();
    let head = cat(&[&u16s(&[column]), &numbers, &u16s(&[8]), &[0; 4], &[0xFF; 4], &[0; 16], more]);
    let parts: Vec<u8> = parts.iter().flat_map(|part| newer(0x087F, part)).collect();
    cat(&[&newer(0x087E, &head), &parts])
}

#[test]
fn the_filters_of_excel_2007_are_read() {
    let text = |text: &str| cat(&[&[6, 2, text.len() as u8], &[0; 7], &[0], text.as_bytes()]);
    // March 2024, and the 5th of it.
    let month = cat(&[&u16s(&[2024, 3]), &[0; 16], &1u32.to_le_bytes()]);
    let day = cat(&[&u16s(&[2024, 3]), &5u32.to_le_bytes(), &[0; 12], &2u32.to_le_bytes()]);
    // The exact colour of the text, in a differential format with nothing else.
    let red = cat(&[&[0; 6], &[0; 6], &u16s(&[1, 13, 20, 2, 0]), &0x0000_06C0u32.to_le_bytes(), &[0; 8]]);
    let red = cat(&[&(red.len() as u32).to_le_bytes(), &red]);
    let filter = filtered(&[
        // Excel 2003 knows only two of the three texts.
        old_filter(0, 0x0001 | 0x0004 | 0x0008, [&[6, 2, 0, 0, 0, 0, 1], &[6, 2, 0, 0, 0, 0, 1]], b"\0a\0b"),
        newer_filter(0, false, (0, 0), &[text("a"), text("b"), text("c")], 0, &[]),
        newer_filter(1, false, (0, 0), &[text("x"), month, day], 2, &[]),
        newer_filter(2, true, (0, 0x1E), &[], 0, &[]),
        newer_filter(3, false, (2, 0), &[], 0, &red),
        newer_filter(4, false, (3, 0), &[], 0, &cat(&[&13u32.to_le_bytes(), &4u32.to_le_bytes()])),
    ]);
    let date = |day| DateGroup { year: 2024, month: Some(3), day, hour: None, minute: None, second: None };
    let expected = [
        values(&["a", "b", "c"], false, Vec::new()),
        values(&["x"], false, vec![date(None), date(Some(5))]),
        FilterCriterion::Dynamic { kind: DynamicKind::Month(3), val: None, max_val: None, val_iso: None, max_val_iso: None },
        FilterCriterion::FontColor(Color::Rgb(0xC00600)),
        FilterCriterion::Icon { set: "5Arrows".into(), id: Some(4) },
    ];
    assert_eq!(filter.criteria, (0..).zip(expected).collect::<Vec<_>>());
    assert_eq!(filter.no_button, [(2, NoButton::Hidden)]);
}

const ADDRESS: [u8; 16] = [0xE0, 0xC9, 0xEA, 0x79, 0xF9, 0xBA, 0xCE, 0x11, 0x8C, 0x82, 0, 0xAA, 0, 0x4B, 0xA9, 0x0B];
const FILE: [u8; 16] = [0x03, 0x03, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];

/// Two bytes for each character and for the one that ends it.
fn ended(text: &str) -> Vec<u8> {
    u16s(&text.encode_utf16().chain([0]).collect::<Vec<_>>())
}

/// The same after the number of characters.
fn counted(text: &str) -> Vec<u8> {
    let text = ended(text);
    cat(&[&(text.len() as u32 / 2).to_le_bytes(), &text])
}

fn link(rows: (u16, u16), cols: (u16, u16), flags: u32, parts: &[&[u8]]) -> Vec<u8> {
    rec(0x01B8, &cat(&[&ref8(rows, cols), &[0; 16], &2u32.to_le_bytes(), &flags.to_le_bytes(), &parts.concat()]))
}

#[test]
fn links_go_where_they_do_in_the_file() {
    let address = |to: &str| {
        // After the text there may be more of the address, which its length counts.
        let to = cat(&[&ended(to), &[7; 24]]);
        cat(&[&ADDRESS, &(to.len() as u32).to_le_bytes(), &to])
    };
    let file = |up: u16, short: &str, long: &str| {
        let short = cat(&[short.as_bytes(), &[0]]);
        let long: Vec<u8> = long.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let long = if long.is_empty() { Vec::new() } else { cat(&[&(long.len() as u32).to_le_bytes(), &u16s(&[3]), &long]) };
        cat(&[&FILE, &u16s(&[up]), &(short.len() as u32).to_le_bytes(), &short, &[0xFF; 4], &[0; 20], &(long.len() as u32).to_le_bytes(), &long])
    };
    let (wb, report) = read(
        &[],
        &[
            link((0, 1), (0, 0), 0x01 | 0x02 | 0x08 | 0x10, &[&counted("Shown"), &address("https://example.com/a"), &counted("part")]),
            rec(0x0800, &cat(&[&u16s(&[0x0800]), &ref8((0, 1), (0, 0)), &ended("A tip")])),
            link((0, 0), (1, 1), 0x08, &[&counted("Sheet1!C3")]),
            link((0, 0), (2, 2), 0x01, &[&file(1, "BUDGET~1.XLS", "plans\\budget 2003.xls")]),
            link((0, 0), (3, 3), 0x01 | 0x02, &[&file(0, "C:\\DATA.XLS", "")]),
            link((0, 0), (4, 4), 0x01 | 0x02 | 0x0100, &[&counted("\\\\server\\share\\a.xls")]),
            // A kind of target that no program of today writes.
            link((0, 0), (5, 5), 0x01, &[&[9; 16]]),
        ],
    );
    let links = &wb.sheets[0].hyperlinks;
    let to = |a1: &str| links.get(&at(a1)).map(|link| (link.target.as_str(), link.external));
    assert_eq!(to("A1"), Some(("https://example.com/a#part", true)));
    assert_eq!((to("A2"), links[&at("A1")].tooltip.as_deref()), (to("A1"), Some("A tip")));
    assert_eq!(to("B1"), Some(("Sheet1!C3", false)));
    assert_eq!(to("C1"), Some(("../plans/budget 2003.xls", true)));
    assert_eq!(to("D1"), Some(("file:///C:\\DATA.XLS", true)));
    assert_eq!(to("E1"), Some(("\\\\server\\share\\a.xls", true)));
    assert_eq!((to("F1"), report.warnings.iter().filter(|warning| warning.contains("yperlink")).count()), (None, 1));
}

/// A `Feat` record: a kind of feature, its ranges and what it says of them.
fn feature(kind: u16, ranges: &[Vec<u8>], data: &[u8]) -> Vec<u8> {
    let head = cat(&[&u16s(&[kind]), &[0; 5], &u16s(&[ranges.len() as u16]), &(data.len() as u32).to_le_bytes(), &[0; 2]]);
    newer(0x0868, &cat(&[&head, &ranges.concat(), data]))
}

#[test]
fn the_lock_of_a_sheet_and_what_it_leaves_open_are_read() {
    let on = |id: u16| rec(id, &u16s(&[1]));
    let locked = [on(0x0012), on(0x0063), rec(0x0013, &u16s(&[0xCB9C]))];
    // Sorting and choosing the cells without a lock.
    let allowed = newer(0x0867, &cat(&[&u16s(&[2]), &[1], &[0xFF; 4], &((1u32 << 11) | (1 << 14)).to_le_bytes()]));
    let open = |for_some: u32, password: u32, name: &str| cat(&[&for_some.to_le_bytes(), &password.to_le_bytes(), &xlstr(name)]);
    let wb = of_sheet(&[
        locked.concat(),
        allowed,
        feature(2, &[ref8((0, 1), (0, 0)), ref8((4, 4), (2, 3))], &open(0, 0x83AF, "Prices")),
        feature(2, &[ref8((9, 9), (0, 0))], &open(1, 0, "Of one person")),
        feature(3, &[ref8((0, 0), (1, 1))], &(0x04u32 | 0x40).to_le_bytes()),
    ]);
    let sheet = &wb.sheets[0];
    let lock = sheet.protection.as_ref().expect("the sheet is locked");
    assert_eq!((lock.password.clone(), lock.sort, lock.select_unlocked), (Some(PasswordHash::Legacy(0xCB9C)), true, true));
    assert_eq!((lock.select_locked, lock.format_cells, lock.edit_objects, lock.edit_scenarios), (false, false, false, true));
    let [prices] = sheet.edit_ranges.as_slice() else { panic!("only one range is open to everybody: {:?}", sheet.edit_ranges) };
    assert_eq!((prices.title.as_str(), prices.ranges.as_slice()), ("Prices", &[range("A1:A2"), range("C5:D5")][..]));
    assert_eq!(prices.password, Some(PasswordHash::Legacy(0x83AF)));
    assert_eq!(sheet.ignored_errors.len(), 1);
    assert_eq!(sheet.ignored_errors[0].checks, [ErrorCheck::NumberStoredAsText, ErrorCheck::UnlockedFormula]);
    // A sheet that Excel 2000 locked: cells can be chosen, and no more.
    let old = of_sheet(&[on(0x0012)]);
    let lock = old.sheets[0].protection.as_ref().expect("the sheet is locked");
    assert!(lock.select_locked && lock.select_unlocked && !lock.sort && !lock.format_cells && lock.edit_objects);
}
