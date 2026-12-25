//! What an `.xls` says of the whole workbook and `craft-xls` leaves out: where each sheet starts, the window ([MS-XLS] 2.4.345),
//! the locks, and the name the macros know the workbook by.

use gridcraft_model::{PasswordHash, ShowObjects, Workbook, WorkbookView, WriteReservation};

use super::records::{long_string, short_string, u16_at, u32_at};

const BOUND_SHEET: u16 = 0x0085;
const WINDOW: u16 = 0x003D;
const CODE_NAME: u16 = 0x01BA;
const PROTECT: u16 = 0x0012;
const PASSWORD: u16 = 0x0013;
const FILE_SHARING: u16 = 0x005B;
const HIDE_OBJECTS: u16 = 0x008D;
const BOOK_EXT: u16 = 0x0863;

const HORIZONTAL_BAR: u16 = 0x0008;
const VERTICAL_BAR: u16 = 0x0010;
const TABS: u16 = 0x0020;

#[derive(Default)]
pub(super) struct Book {
    /// All the sheets, in the order of their tabs.
    sheets: Vec<Entry>,
    window: Option<Window>,
    code_name: Option<String>,
    locked: bool,
    password: u16,
    reservation: Option<WriteReservation>,
    objects: ShowObjects,
    /// The names of people are taken out when it is saved.
    private: bool,
}

struct Entry {
    /// The name of a worksheet; a sheet of another kind has none here.
    worksheet: Option<String>,
    /// Where its records start.
    offset: usize,
}

struct Window {
    flags: u16,
    first_tab: u16,
    tab_ratio: u16,
}

impl Book {
    pub(super) fn take(&mut self, ty: u16, d: &[u8]) {
        match ty {
            BOUND_SHEET => {
                let worksheet = if d.get(5) == Some(&0) { d.get(6..).and_then(short_string) } else { None };
                self.sheets.push(Entry { worksheet, offset: u32_at(d, 0).and_then(|at| usize::try_from(at).ok()).unwrap_or(usize::MAX) });
            }
            // The first window; a second one onto the same workbook is not kept.
            WINDOW if self.window.is_none() => {
                self.window = window(d);
            }
            CODE_NAME => self.code_name = long_string(d).filter(|name| !name.is_empty()),
            PROTECT => self.locked = u16_at(d, 0) == Some(1),
            PASSWORD => self.password = u16_at(d, 0).unwrap_or(0),
            FILE_SHARING => self.reservation = reservation(d),
            HIDE_OBJECTS => {
                self.objects = match u16_at(d, 0) {
                    Some(1) => ShowObjects::Placeholders,
                    Some(2) => ShowObjects::None,
                    _ => ShowObjects::All,
                }
            }
            BOOK_EXT => self.private = d.get(16).is_some_and(|flags| flags & 0x04 != 0),
            _ => {}
        }
    }

    /// Where the records of a worksheet start.
    pub(super) fn offset_of(&self, name: &str) -> Option<usize> {
        self.sheets.iter().find(|sheet| sheet.worksheet.as_deref() == Some(name)).map(|sheet| sheet.offset)
    }

    pub(super) fn apply(&self, wb: &mut Workbook) {
        if let Some(window) = &self.window {
            let shown = |bit: u16| window.flags & bit != 0;
            // The sheets that are not read have tabs in the file.
            let from_first = self.sheets.iter().skip(usize::from(window.first_tab)).filter_map(|sheet| sheet.worksheet.as_deref());
            let first_tab = from_first.filter_map(|name| wb.sheets.iter().position(|sheet| sheet.name == name)).next().unwrap_or(0);
            wb.view = WorkbookView {
                show_sheet_tabs: shown(TABS),
                show_horizontal_scroll: shown(HORIZONTAL_BAR),
                show_vertical_scroll: shown(VERTICAL_BAR),
                tab_ratio: u32::from(window.tab_ratio).min(WorkbookView::MAX_TAB_RATIO),
                first_tab,
            };
        }
        wb.code_name.clone_from(&self.code_name);
        wb.protected_structure = self.locked;
        wb.structure_password = (self.locked && self.password != 0).then_some(PasswordHash::Legacy(self.password));
        wb.write_reservation.clone_from(&self.reservation);
        wb.show_objects = self.objects;
        wb.remove_personal_info = self.private;
    }
}

fn window(d: &[u8]) -> Option<Window> {
    Some(Window { flags: u16_at(d, 8)?, first_tab: u16_at(d, 12)?, tab_ratio: u16_at(d, 16)? })
}

/// Who wants the file opened to read, and the password that lets others change it.
fn reservation(d: &[u8]) -> Option<WriteReservation> {
    let (read_only, password) = (u16_at(d, 0)? != 0, u16_at(d, 2)?);
    let user_name = if password == 0 { None } else { d.get(4..).and_then(long_string) };
    (read_only || password != 0).then(|| WriteReservation {
        user_name: user_name.unwrap_or_default(),
        read_only_recommended: read_only,
        password: (password != 0).then_some(PasswordHash::Legacy(password)),
    })
}
