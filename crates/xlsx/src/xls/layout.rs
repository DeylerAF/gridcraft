//! How the sheets of an `.xls` are shown and printed: the view with its panes and its selection ([MS-XLS] 2.4.346), the page
//! (2.4.257), the breaks, and the size of the rows and columns that have none of their own. Of all that `craft-xls` gives only
//! what the window shows.

use gridcraft_core::{CellRef, MAX_COLS, MAX_ROWS, RangeRef};
use gridcraft_model::sheet::SplitPane;
use gridcraft_model::{
    Color, ErrorPrintMode, NotePrintMode, Orientation, PageOrder, PrintSettings, Sheet, SheetViewMode, SheetViewZooms, XlsxDefaultRow,
};

use super::exact::FRT_HEADER;
use super::fonts::Fonts;
use super::records::{cell, f64_at, i16_at, long_string, ref_u, u16_at, u32_at};
use crate::sheet_read::{DefaultSizes, set_zooms};
use crate::tables::paper_name;

const HEADER: u16 = 0x0014;
const FOOTER: u16 = 0x0015;
const COLUMN_BREAKS: u16 = 0x001A;
const ROW_BREAKS: u16 = 0x001B;
const SELECTION: u16 = 0x001D;
const LEFT_MARGIN: u16 = 0x0026;
const BOTTOM_MARGIN: u16 = 0x0029;
const PRINT_HEADINGS: u16 = 0x002A;
const PRINT_GRIDLINES: u16 = 0x002B;
const PANE: u16 = 0x0041;
const COLUMN_CHARACTERS: u16 = 0x0055;
const COLUMN: u16 = 0x007D;
const SHEET_FLAGS: u16 = 0x0081;
const CENTER_ACROSS: u16 = 0x0083;
const CENTER_DOWN: u16 = 0x0084;
const COLUMN_WIDTH: u16 = 0x0099;
const ZOOM: u16 = 0x00A0;
const SETUP: u16 = 0x00A1;
const CODE_NAME: u16 = 0x01BA;
const ROW_HEIGHT: u16 = 0x0225;
const WINDOW: u16 = 0x023E;
const SHEET_EXT: u16 = 0x0862;
const PAGE_LAYOUT: u16 = 0x088B;
const MORE_TEXTS: u16 = 0x089C;

/// The flags of `ROW_HEIGHT`.
const CHANGED: u16 = 0x0001;
const HIDES_UNUSED: u16 = 0x0002;

/// The one flag of a column that is read here: its width follows what the cells hold.
const BEST_FIT: u16 = 0x0004;
/// The last column of a sheet. The one after it stands for all the others.
const LAST_COLUMN: u16 = 0x00FF;

/// The flags of `SHEET_FLAGS`.
const SUMS_BELOW: u16 = 0x0040;
const SUMS_RIGHT: u16 = 0x0080;
const FIT_TO_PAGE: u16 = 0x0100;

/// The flags of `SETUP`.
const ACROSS: u16 = 0x0001;
const PORTRAIT: u16 = 0x0002;
const NO_PRINTER: u16 = 0x0004;
const BLACK_AND_WHITE: u16 = 0x0008;
const DRAFT: u16 = 0x0010;
const NOTES: u16 = 0x0020;
const NO_ORIENTATION: u16 = 0x0040;
const OWN_FIRST_PAGE: u16 = 0x0080;
const NOTES_AT_END: u16 = 0x0200;

/// The flags of `WINDOW`.
const FORMULAS: u16 = 0x0001;
const GRIDLINES: u16 = 0x0002;
const HEADINGS: u16 = 0x0004;
const FROZEN: u16 = 0x0008;
const ZEROS: u16 = 0x0010;
const RIGHT_TO_LEFT: u16 = 0x0040;
const OUTLINE: u16 = 0x0080;
const PAGE_BREAKS: u16 = 0x0800;

/// The flags of `MORE_TEXTS`.
const ODD_AND_EVEN: u16 = 0x0001;
const FIRST: u16 = 0x0002;
const SCALED: u16 = 0x0004;
const ALIGNED: u16 = 0x0008;

/// The margins a sheet that says none has in Excel 97 to 2003, in inches: left, right, top, bottom, header and footer.
const OLD_MARGINS: [f64; 6] = [0.75, 0.75, 1.0, 1.0, 0.5, 0.5];

/// The names of the panes, by their numbers.
const PANES: [&str; 4] = ["bottomRight", "topRight", "bottomLeft", "topLeft"];
const TOP_LEFT: u8 = 3;

#[derive(Default)]
pub(super) struct Layout {
    sizes: DefaultSizes,
    best_fit: Vec<(u16, u16)>,
    last_goes_on: bool,
    flags: Option<u16>,
    code_name: Option<String>,
    tab: Option<Tab>,

    windows: usize,
    window: Option<Window>,
    page_layout: Option<(u16, bool)>,
    zoom: Option<u16>,
    pane: Option<Pane>,
    selections: Vec<Selection>,

    setup: Option<Setup>,
    margins: [Option<f64>; 6],
    header: String,
    footer: String,
    more: Option<MoreTexts>,
    center_across: bool,
    center_down: bool,
    gridlines: bool,
    headings: bool,
    row_breaks: Vec<u32>,
    column_breaks: Vec<u32>,
}

/// The colour of the sheet's tab: the one Excel 2003 knows, and the exact one when it is of the same.
struct Tab {
    old: u16,
    exact: Vec<u8>,
}

struct Window {
    flags: u16,
    first: CellRef,
    /// The zooms of the two views Excel 2003 has, in percent.
    page_breaks: u16,
    normal: u16,
}

struct Pane {
    x: u16,
    y: u16,
    first: CellRef,
    active: u8,
}

struct Selection {
    pane: u8,
    active: CellRef,
    /// All that is selected, when it is one range.
    range: Option<RangeRef>,
}

struct Setup {
    paper: u16,
    scale: u16,
    first_page: i16,
    fit: (u16, u16),
    flags: u16,
}

/// What Excel 2007 added to the header and the footer.
#[derive(Default)]
struct MoreTexts {
    flags: u16,
    /// The header and the footer of the even pages, then those of the first one.
    texts: [String; 4],
}

impl Layout {
    pub(super) fn take(&mut self, ty: u16, d: &[u8]) {
        let on = || u16_at(d, 0).is_some_and(|word| word & 1 != 0);
        match ty {
            HEADER => self.header = long_string(d).unwrap_or_default(),
            FOOTER => self.footer = long_string(d).unwrap_or_default(),
            LEFT_MARGIN..=BOTTOM_MARGIN => {
                if let Some(slot) = self.margins.get_mut(usize::from(ty - LEFT_MARGIN)) {
                    *slot = inches(d, 0);
                }
            }
            SETUP => {
                let [.., header, footer] = &mut self.margins;
                (*header, *footer) = (inches(d, 16), inches(d, 24));
                self.setup = setup(d);
            }
            MORE_TEXTS => self.more = more_texts(d),
            CENTER_ACROSS => self.center_across = on(),
            CENTER_DOWN => self.center_down = on(),
            PRINT_GRIDLINES => self.gridlines = on(),
            PRINT_HEADINGS => self.headings = on(),
            ROW_BREAKS => self.row_breaks = breaks(d, MAX_ROWS),
            COLUMN_BREAKS => self.column_breaks = breaks(d, MAX_COLS),
            SHEET_FLAGS => self.flags = u16_at(d, 0),
            CODE_NAME => self.code_name = long_string(d).filter(|name| !name.is_empty()),
            SHEET_EXT => {
                self.tab =
                    u32_at(d, FRT_HEADER + 4).map(|old| Tab { old: (old & 0x7F) as u16, exact: d.get(FRT_HEADER + 8..).unwrap_or_default().into() });
            }
            ROW_HEIGHT => self.row_height(d),
            COLUMN_CHARACTERS => self.sizes.base_col = u16_at(d, 0).map(u32::from),
            COLUMN_WIDTH => self.sizes.col = u16_at(d, 0).filter(|&width| width != u16::MAX).map(|width| f64::from(width) / 256.0),
            COLUMN => {
                if let (Some(first), Some(last), Some(flags)) = (u16_at(d, 0), u16_at(d, 2), u16_at(d, 8)) {
                    if flags & BEST_FIT != 0 {
                        self.best_fit.push((first, last));
                    }
                    self.last_goes_on |= first <= LAST_COLUMN && last > LAST_COLUMN;
                }
            }
            WINDOW => {
                self.windows += 1;
                if self.windows == 1 {
                    self.window = window(d);
                }
            }
            // What follows a second window belongs to it.
            _ if self.windows != 1 => {}
            PAGE_LAYOUT => self.page_layout = u16_at(d, FRT_HEADER).zip(u16_at(d, FRT_HEADER + 2)).map(|(zoom, flags)| (zoom, flags & 1 != 0)),
            ZOOM => self.zoom = zoom(d),
            PANE => self.pane = pane(d),
            SELECTION => self.selections.extend(selection(d)),
            _ => {}
        }
    }

    fn row_height(&mut self, d: &[u8]) {
        let (Some(flags), Some(height)) = (u16_at(d, 0), u16_at(d, 2)) else { return };
        self.sizes.hides_unused_rows = flags & HIDES_UNUSED != 0;
        self.sizes.row = (height > 0).then(|| XlsxDefaultRow { points: f64::from(height) / 20.0, custom: flags & CHANGED != 0 });
    }

    /// The size of the rows and columns without one of their own.
    pub(super) fn sizes(&self) -> DefaultSizes {
        self.sizes
    }

    /// Whether the width of a column follows what its cells hold.
    pub(super) fn fits(&self, column: u16) -> bool {
        self.best_fit.iter().any(|(first, last)| (*first..=*last).contains(&column))
    }

    /// Whether the columns past the last one of the old grid are like it.
    pub(super) fn last_goes_on(&self) -> bool {
        self.last_goes_on
    }

    pub(super) fn apply(&self, sheet: &mut Sheet, fonts: &Fonts) {
        sheet.code_name.clone_from(&self.code_name);
        sheet.tab_color = self.tab.as_ref().and_then(|tab| tab.color(fonts));
        if let Some(flags) = self.flags {
            sheet.summary_below = flags & SUMS_BELOW != 0;
            sheet.summary_right = flags & SUMS_RIGHT != 0;
        }
        self.view(sheet);
        self.page(&mut sheet.print);
    }

    fn view(&self, sheet: &mut Sheet) {
        let Some(window) = &self.window else { return };
        let on = |bit: u16| window.flags & bit != 0;
        sheet.show_formulas = on(FORMULAS);
        sheet.show_gridlines = on(GRIDLINES);
        sheet.show_headings = on(HEADINGS);
        sheet.show_zeros = on(ZEROS);
        sheet.show_outline_symbols = on(OUTLINE);
        sheet.right_to_left = on(RIGHT_TO_LEFT);
        self.zooms(window, sheet);

        sheet.view_top_left = window.first;
        if let Some(pane) = self.pane.as_ref().filter(|pane| pane.x > 0 || pane.y > 0) {
            // In a direction that is not divided the whole window scrolls, and says how far.
            let row = if pane.y == 0 { pane.first.row.max(window.first.row) } else { pane.first.row };
            let first = CellRef::new(row, if pane.x == 0 { pane.first.col.max(window.first.col) } else { pane.first.col });
            if on(FROZEN) {
                sheet.freeze = Some((u32::from(pane.y), u32::from(pane.x).min(MAX_COLS - 1)));
                sheet.view_top_left = first;
            } else {
                let part = |at: u16| (at > 0).then(|| f64::from(at));
                let active_pane = PANES.get(usize::from(pane.active)).map(|name| name.to_string());
                sheet.split_pane = Some(SplitPane { x: part(pane.x), y: part(pane.y), top_left: Some(first), active_pane });
            }
        }
        let active = self.pane.as_ref().map_or(TOP_LEFT, |pane| pane.active);
        if let Some(selection) = self.selections.iter().find(|selection| selection.pane == active).or(self.selections.last()) {
            sheet.view_active = selection.active;
            sheet.view_range = selection.range.filter(|range| range.contains(selection.active) && *range != RangeRef::cell(selection.active));
        }
    }

    fn zooms(&self, window: &Window, sheet: &mut Sheet) {
        let (page_layout, in_page_layout) = self.page_layout.unwrap_or_default();
        sheet.view = if window.flags & PAGE_BREAKS != 0 {
            SheetViewMode::PageBreakPreview
        } else if in_page_layout {
            SheetViewMode::PageLayout
        } else {
            SheetViewMode::Normal
        };
        // The zoom of the view the sheet is in has a record of its own, and none when it is 100 %: here it means nothing.
        let other = |view: SheetViewMode, zoom: u16| Some(zoom).filter(|zoom| view != sheet.view && (10..=400).contains(zoom));
        let saved = SheetViewZooms {
            normal: other(SheetViewMode::Normal, window.normal),
            page_layout: other(SheetViewMode::PageLayout, page_layout),
            page_break_preview: other(SheetViewMode::PageBreakPreview, window.page_breaks),
        };
        set_zooms(sheet, saved, Some(self.zoom.unwrap_or(100)));
    }

    fn page(&self, print: &mut PrintSettings) {
        for (slot, (own, old)) in print.margins.iter_mut().zip(self.margins.into_iter().zip(OLD_MARGINS)) {
            *slot = own.unwrap_or(old) as f32;
        }
        print.center_h = self.center_across;
        print.center_v = self.center_down;
        print.gridlines = self.gridlines;
        print.headings = self.headings;
        print.row_breaks.clone_from(&self.row_breaks);
        print.col_breaks.clone_from(&self.column_breaks);
        if let Some(setup) = &self.setup {
            setup.apply(print);
        }
        if self.flags.is_some_and(|flags| flags & FIT_TO_PAGE != 0) {
            print.fit_to = Some(self.setup.as_ref().map_or((1, 1), |setup| setup.fit));
        }

        // Without the newer record the texts keep to the margins of old, and get smaller with the sheet.
        let none = MoreTexts { flags: SCALED, ..MoreTexts::default() };
        let more = self.more.as_ref().unwrap_or(&none);
        let [even_header, even_footer, first_header, first_footer] = &more.texts;
        for (slot, text) in [
            (&mut print.header, &self.header),
            (&mut print.footer, &self.footer),
            (&mut print.even_header, even_header),
            (&mut print.even_footer, even_footer),
            (&mut print.first_header, first_header),
            (&mut print.first_footer, first_footer),
        ] {
            *slot = text.chars().take(crate::MAX_HEADER_FOOTER).collect();
        }
        print.different_odd_even = more.flags & ODD_AND_EVEN != 0;
        print.different_first = more.flags & FIRST != 0;
        print.hf_scale_with_doc = more.flags & SCALED != 0;
        print.hf_align_with_margins = more.flags & ALIGNED != 0;
    }
}

impl Setup {
    fn apply(&self, print: &mut PrintSettings) {
        let on = |bit: u16| self.flags & bit != 0;
        // Some values are the printer's, and mean nothing in a file that had none.
        if !on(NO_PRINTER) {
            if let Some(name) = paper_name(u32::from(self.paper)) {
                print.paper = name.to_string();
            }
            if self.scale > 0 {
                print.scale = self.scale.clamp(10, 400);
            }
            print.orientation = if on(PORTRAIT) || on(NO_ORIENTATION) { Orientation::Portrait } else { Orientation::Landscape };
        }
        print.page_order = if on(ACROSS) { PageOrder::OverThenDown } else { PageOrder::DownThenOver };
        print.black_and_white = on(BLACK_AND_WHITE).then_some(true);
        print.draft = on(DRAFT);
        print.first_page_number = if on(OWN_FIRST_PAGE) { u32::try_from(self.first_page).ok() } else { None };
        print.note_print_mode = on(NOTES).then(|| if on(NOTES_AT_END) { NotePrintMode::AtEnd } else { NotePrintMode::AsDisplayed });
        print.error_print_mode = match (self.flags >> 10) & 3 {
            1 => Some(ErrorPrintMode::Blank),
            2 => Some(ErrorPrintMode::Dash),
            3 => Some(ErrorPrintMode::Na),
            _ => None,
        };
    }
}

impl Tab {
    fn color(&self, fonts: &Fonts) -> Option<Color> {
        // Excel 2003 may have given the tab another colour, and does not know the exact one.
        let same = u32_at(&self.exact, 0).is_some_and(|exact| exact & 0x7F == u32::from(self.old));
        let exact = if same { fonts.wide_color(&self.exact, 4) } else { None };
        exact.or_else(|| Some(fonts.color(self.old))).filter(|color| *color != Color::Auto)
    }
}

/// A margin, in inches.
fn inches(d: &[u8], at: usize) -> Option<f64> {
    f64_at(d, at).map(|inches| inches.clamp(0.0, 50.0))
}

fn setup(d: &[u8]) -> Option<Setup> {
    let pages = |at: usize| u16_at(d, at).map(|pages| pages.min(32767));
    Some(Setup { paper: u16_at(d, 0)?, scale: u16_at(d, 2)?, first_page: i16_at(d, 4)?, fit: (pages(6)?, pages(8)?), flags: u16_at(d, 10)? })
}

/// The breaks of a sheet: the first row or column after each, which has five more bytes of no use here.
fn breaks(d: &[u8], end: u32) -> Vec<u32> {
    let count = usize::from(u16_at(d, 0).unwrap_or(0));
    (0..count).map_while(|i| u16_at(d, 2 + 6 * i)).map(u32::from).filter(|at| (1..end).contains(at)).collect()
}

fn more_texts(d: &[u8]) -> Option<MoreTexts> {
    let mut more = MoreTexts { flags: u16_at(d, 28)?, ..MoreTexts::default() };
    let mut at = 38;
    for (i, slot) in more.texts.iter_mut().enumerate() {
        // One without characters is not there at all.
        if u16_at(d, 30 + 2 * i)? == 0 {
            continue;
        }
        let text = d.get(at..).unwrap_or_default();
        *slot = long_string(text).unwrap_or_default();
        let width = if text.get(2).is_some_and(|flags| flags & 1 != 0) { 2 } else { 1 };
        at += 3 + width * usize::from(u16_at(text, 0).unwrap_or(0));
    }
    Some(more)
}

fn window(d: &[u8]) -> Option<Window> {
    // Even the shortest one, of a sheet that is a chart, has ten bytes.
    d.get(..10)?;
    let zoom = |at: usize| u16_at(d, at).unwrap_or(0);
    Some(Window { flags: u16_at(d, 0)?, first: cell(u16_at(d, 2)?, u16_at(d, 4)?), page_breaks: zoom(10), normal: zoom(12) })
}

/// The zoom of the view the sheet is in, in percent.
fn zoom(d: &[u8]) -> Option<u16> {
    let (of, parts) = (i16_at(d, 0)?, i16_at(d, 2)?);
    (of > 0 && parts > 0).then(|| (f64::from(of) * 100.0 / f64::from(parts)).round().clamp(10.0, 400.0) as u16)
}

fn pane(d: &[u8]) -> Option<Pane> {
    Some(Pane { x: u16_at(d, 0)?, y: u16_at(d, 2)?, first: cell(u16_at(d, 4)?, u16_at(d, 6)?), active: *d.get(8)? })
}

fn selection(d: &[u8]) -> Option<Selection> {
    let range = if u16_at(d, 7)? == 1 { ref_u(d, 9) } else { None };
    Some(Selection { pane: *d.first()?, active: cell(u16_at(d, 1)?, u16_at(d, 3)?), range })
}
