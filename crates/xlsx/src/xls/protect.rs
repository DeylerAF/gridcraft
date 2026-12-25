//! The lock of a sheet of an `.xls`, what it still allows and the ranges it leaves open ([MS-XLS] 2.4.207 and 2.4.111), and the
//! cells in which Excel is told not to look for mistakes.

use gridcraft_core::RangeRef;
use gridcraft_model::{EditRange, ErrorCheck, IgnoredErrors, PasswordHash, Sheet, SheetProtection};

use super::exact::FRT_HEADER;
use super::records::{long_string, ref8, u16_at, u32_at};

const PROTECT: u16 = 0x0012;
const PASSWORD: u16 = 0x0013;
const OBJECTS: u16 = 0x0063;
const SCENARIOS: u16 = 0x00DD;
const ALLOWED: u16 = 0x0867;
const FEATURE: u16 = 0x0868;

/// The features.
const PROTECTION: u16 = 2;
const IGNORED_ERRORS: u16 = 3;

/// The mistakes, by the bits of the feature.
const CHECKS: [ErrorCheck; 8] = [
    ErrorCheck::EvalError,
    ErrorCheck::EmptyCellReference,
    ErrorCheck::NumberStoredAsText,
    ErrorCheck::FormulaRange,
    ErrorCheck::Formula,
    ErrorCheck::TwoDigitTextYear,
    ErrorCheck::UnlockedFormula,
    ErrorCheck::ListDataValidation,
];

#[derive(Default)]
pub(super) struct Protection {
    locked: bool,
    password: u16,
    objects: bool,
    scenarios: bool,
    /// What may still be done, as Excel 2002 and later say it.
    allowed: Option<u32>,
    open: Vec<EditRange>,
    ignored: Vec<IgnoredErrors>,
}

impl Protection {
    pub(super) fn take(&mut self, ty: u16, d: &[u8]) {
        let on = || u16_at(d, 0) == Some(1);
        match ty {
            PROTECT => self.locked = on(),
            PASSWORD => self.password = u16_at(d, 0).unwrap_or(0),
            OBJECTS => self.objects = on(),
            SCENARIOS => self.scenarios = on(),
            ALLOWED if u16_at(d, FRT_HEADER) == Some(PROTECTION) && u32_at(d, FRT_HEADER + 3) == Some(u32::MAX) => {
                self.allowed = u32_at(d, FRT_HEADER + 7);
            }
            FEATURE => {
                self.feature(d);
            }
            _ => {}
        }
    }

    /// One feature and the ranges it is about.
    fn feature(&mut self, d: &[u8]) -> Option<()> {
        let kind = u16_at(d, FRT_HEADER)?;
        let count = usize::from(u16_at(d, FRT_HEADER + 7)?);
        let start = FRT_HEADER + 15;
        let ranges: Vec<RangeRef> = (0..count).map(|i| ref8(d, start + 8 * i)).collect::<Option<_>>()?;
        let d = d.get(start + 8 * count..)?;
        if ranges.is_empty() {
            return None;
        }
        match kind {
            IGNORED_ERRORS => {
                let bits = u32_at(d, 0)?;
                let checks: Vec<ErrorCheck> =
                    CHECKS.into_iter().enumerate().filter(|(bit, _)| bits & (1 << bit) != 0).map(|(_, check)| check).collect();
                if !checks.is_empty() {
                    self.ignored.push(IgnoredErrors { ranges, checks });
                }
            }
            PROTECTION => {
                let (for_some, password) = (u32_at(d, 0)? & 1 != 0, u32_at(d, 4)?);
                // Without a password, one that only some people of a Windows network may change stays locked.
                if !for_some || password != 0 {
                    let password = (password != 0).then_some(PasswordHash::Legacy(password as u16));
                    self.open.push(EditRange { title: long_string(d.get(8..)?)?, ranges, password, security_descriptor: None });
                }
            }
            _ => {}
        }
        Some(())
    }

    pub(super) fn apply(&self, sheet: &mut Sheet) {
        sheet.edit_ranges.clone_from(&self.open);
        sheet.ignored_errors.clone_from(&self.ignored);
        if !self.locked {
            return;
        }
        // Before Excel 2002 only choosing cells was left.
        let allows = |bit: u32| self.allowed.map_or(matches!(bit, 10 | 14), |allowed| allowed & (1 << bit) != 0);
        sheet.protection = Some(SheetProtection {
            password: (self.password != 0).then_some(PasswordHash::Legacy(self.password)),
            legacy_password_hash: None,
            select_locked: allows(10),
            select_unlocked: allows(14),
            format_cells: allows(2),
            format_columns: allows(3),
            format_rows: allows(4),
            insert_hyperlinks: allows(7),
            insert_columns: allows(5),
            insert_rows: allows(6),
            delete_columns: allows(8),
            delete_rows: allows(9),
            sort: allows(11),
            autofilter: allows(12),
            edit_objects: !self.objects,
            edit_scenarios: !self.scenarios,
        });
    }
}
