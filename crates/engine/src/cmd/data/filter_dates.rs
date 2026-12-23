//! Date criteria of AutoFilters: the items of a date tree (`dateGroupItem`) and the periods of a
//! dynamic filter, in both date systems. "Today" is the clock TODAY() reads.

use gridcraft_core::Value;
#[cfg(test)]
use gridcraft_core::date::DateTime;
use gridcraft_core::date::{DateSystem, datetime_from_serial, serial_from_ymd, serial_in_system};
use gridcraft_model::{DateGroup, DynamicKind};
use gridcraft_numfmt::{FormatKind, NumberFormat};

/// Today, as a whole serial day of the date system: the clock TODAY() reads.
pub fn today(sys: DateSystem) -> f64 {
    serial_in_system(sys, gridcraft_calc::now_serial()).floor()
}

/// The moments a dynamic filter's period takes in. Serials are days, as the date system counts them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Period {
    /// Every day from `first` to `last`, both included.
    Days { first: f64, last: f64 },
    /// Quarter 1 to 4 of any year.
    Quarter(u8),
    /// Month 1 to 12 of any year.
    Month(u8),
}

impl Period {
    /// The period `kind` names, counted from `today` (a whole serial day). Weeks start on Sunday,
    /// as Excel's. `None` where the period leaves the date system's calendar.
    pub fn of(sys: DateSystem, today: f64, kind: DynamicKind) -> Option<Period> {
        use DynamicKind::*;
        match kind {
            Quarter(q) => return Some(Period::Quarter(q)),
            Month(m) => return Some(Period::Month(m)),
            _ => {}
        }
        let t = datetime_from_serial(sys, today)?;
        let (y, m) = (i64::from(t.year), i64::from(t.month));
        let ymd = |y: i64, m: i64, d: i64| serial_from_ymd(sys, y, m, d);
        // Month and day overflow roll over (month 0 is December, day 0 the month's last day).
        let months = |k: i64| Some((ymd(y, m + k, 1)?, ymd(y, m + k + 1, 0)?));
        let quarters = |k: i64| {
            let first_month = 3 * ((m - 1).div_euclid(3) + k) + 1;
            Some((ymd(y, first_month, 1)?, ymd(y, first_month + 3, 0)?))
        };
        let years = |k: i64| Some((ymd(y + k, 1, 1)?, ymd(y + k, 12, 31)?));
        let week = today - f64::from(t.weekday);
        let range = match kind {
            Today => Some((today, today)),
            Yesterday => Some((today - 1.0, today - 1.0)),
            Tomorrow => Some((today + 1.0, today + 1.0)),
            ThisWeek => Some((week, week + 6.0)),
            LastWeek => Some((week - 7.0, week - 1.0)),
            NextWeek => Some((week + 7.0, week + 13.0)),
            ThisMonth => months(0),
            LastMonth => months(-1),
            NextMonth => months(1),
            ThisQuarter => quarters(0),
            LastQuarter => quarters(-1),
            NextQuarter => quarters(1),
            ThisYear => years(0),
            LastYear => years(-1),
            NextYear => years(1),
            YearToDate => Some((ymd(y, 1, 1)?, today)),
            Quarter(_) | Month(_) => None,
        };
        range.map(|(first, last)| Period::Days { first, last })
    }

    /// The first and last day of a day period, the bounds a file keeps for it.
    pub fn bounds(self) -> Option<(f64, f64)> {
        match self {
            Period::Days { first, last } => Some((first, last)),
            Period::Quarter(_) | Period::Month(_) => None,
        }
    }

    /// Whether the moment `serial` (a day with an optional time) falls in the period.
    pub fn contains(self, sys: DateSystem, serial: f64) -> bool {
        match self {
            Period::Days { first, last } => {
                let day = serial.floor();
                day >= first && day <= last
            }
            Period::Quarter(q) => datetime_from_serial(sys, serial).is_some_and(|t| (t.month - 1) / 3 + 1 == u32::from(q)),
            Period::Month(m) => datetime_from_serial(sys, serial).is_some_and(|t| t.month == u32::from(m)),
        }
    }
}

/// The serial of a cell that holds a number shown in a date format. Only those match a date item
/// or a dynamic period: a number in another format is not a date to Excel.
pub fn date_serial(num_fmt: &str, v: &Value) -> Option<f64> {
    let serial = v.as_f64()?;
    (NumberFormat::parse_cached(num_fmt).kind() == FormatKind::Date).then_some(serial)
}

/// Whether the moment `t` falls in the date-tree item `g`: its year, and the month, day, hour,
/// minute and second beneath it, as far as the item goes. The filter answers from its index
/// (`DateItems`); this plain reading is what the tests check the index against.
#[cfg(test)]
pub fn group_contains(g: &DateGroup, t: &DateTime) -> bool {
    i32::from(g.year) == t.year
        && g.month.is_none_or(|v| u32::from(v) == t.month)
        && g.day.is_none_or(|v| u32::from(v) == t.day)
        && g.hour.is_none_or(|v| u32::from(v) == t.hour)
        && g.minute.is_none_or(|v| u32::from(v) == t.minute)
        && g.second.is_none_or(|v| u32::from(v) == t.second)
}

/// The group of a date typed in a `data.filterBy` parameter: `2024`, `2024-03` or `2024-03-15`.
pub fn group_from_text(text: &str) -> Option<DateGroup> {
    let fields: Vec<&str> = text.trim().split('-').collect();
    let (year, rest) = fields.split_first()?;
    let year = u16::try_from(year.parse::<u32>().ok()?).ok().filter(|y| (1..=9999).contains(y))?;
    if rest.len() > 2 {
        return None;
    }
    let level = |s: &str, lo: u32, hi: u32| -> Option<u8> {
        let v: u32 = s.parse().ok()?;
        (lo..=hi).contains(&v).then_some(v as u8)
    };
    let month = match rest.first() {
        Some(s) => Some(level(s, 1, 12)?),
        None => None,
    };
    let day = match rest.get(1) {
        Some(s) => Some(level(s, 1, 31)?),
        None => None,
    };
    Some(DateGroup { year, month, day, hour: None, minute: None, second: None })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gridcraft_core::date::serial_from_ymd;

    fn ymd(sys: DateSystem, y: i64, m: i64, d: i64) -> f64 {
        serial_from_ymd(sys, y, m, d).unwrap()
    }

    /// The first and last day of each period counted from Thursday 14 March 2024, in both systems.
    #[test]
    fn periods_count_from_today_in_both_date_systems() {
        for sys in [DateSystem::D1900, DateSystem::D1904] {
            let today = ymd(sys, 2024, 3, 14);
            let bounds = |kind| Period::of(sys, today, kind).and_then(Period::bounds);
            let span = |a: [i64; 3], b: [i64; 3]| Some((ymd(sys, a[0], a[1], a[2]), ymd(sys, b[0], b[1], b[2])));
            use DynamicKind::*;
            assert_eq!(bounds(Today), span([2024, 3, 14], [2024, 3, 14]), "{sys:?}");
            assert_eq!(bounds(Yesterday), span([2024, 3, 13], [2024, 3, 13]));
            assert_eq!(bounds(Tomorrow), span([2024, 3, 15], [2024, 3, 15]));
            // Weeks start on Sunday: 10 March 2024 is the Sunday of this week.
            assert_eq!(bounds(ThisWeek), span([2024, 3, 10], [2024, 3, 16]));
            assert_eq!(bounds(LastWeek), span([2024, 3, 3], [2024, 3, 9]));
            assert_eq!(bounds(NextWeek), span([2024, 3, 17], [2024, 3, 23]));
            assert_eq!(bounds(ThisMonth), span([2024, 3, 1], [2024, 3, 31]));
            // 2024 is a leap year: February has 29 days.
            assert_eq!(bounds(LastMonth), span([2024, 2, 1], [2024, 2, 29]));
            assert_eq!(bounds(NextMonth), span([2024, 4, 1], [2024, 4, 30]));
            assert_eq!(bounds(ThisQuarter), span([2024, 1, 1], [2024, 3, 31]));
            assert_eq!(bounds(LastQuarter), span([2023, 10, 1], [2023, 12, 31]));
            assert_eq!(bounds(NextQuarter), span([2024, 4, 1], [2024, 6, 30]));
            assert_eq!(bounds(ThisYear), span([2024, 1, 1], [2024, 12, 31]));
            assert_eq!(bounds(LastYear), span([2023, 1, 1], [2023, 12, 31]));
            assert_eq!(bounds(NextYear), span([2025, 1, 1], [2025, 12, 31]));
            assert_eq!(bounds(YearToDate), span([2024, 1, 1], [2024, 3, 14]));
        }
    }

    /// Quarters and months of any year, and the quarter that wraps from one year to the next.
    #[test]
    fn quarters_and_months_of_any_year_and_the_wrap_at_new_year() {
        let sys = DateSystem::D1900;
        let today = ymd(sys, 2024, 1, 10);
        assert_eq!(Period::of(sys, today, DynamicKind::Quarter(4)), Some(Period::Quarter(4)));
        assert_eq!(Period::of(sys, today, DynamicKind::Month(12)), Some(Period::Month(12)));
        let last_quarter = Period::of(sys, today, DynamicKind::LastQuarter).and_then(Period::bounds);
        assert_eq!(last_quarter, Some((ymd(sys, 2023, 10, 1), ymd(sys, 2023, 12, 31))));
        assert!(Period::Quarter(4).contains(sys, ymd(sys, 2019, 12, 31)));
        assert!(!Period::Quarter(4).contains(sys, ymd(sys, 2019, 9, 30)));
        assert!(Period::Month(1).contains(sys, ymd(sys, 1999, 1, 5) + 0.75), "the time of day does not count against the month");
        assert!(!Period::Month(1).contains(sys, ymd(sys, 1999, 2, 1)));
    }

    #[test]
    fn a_period_outside_the_calendar_has_no_bounds() {
        // Last month of January 1900 would be December 1899, before the 1900 system begins.
        let sys = DateSystem::D1900;
        assert!(Period::of(sys, ymd(sys, 1900, 1, 15), DynamicKind::LastMonth).is_none());
    }

    #[test]
    fn group_text_reads_a_year_a_month_or_a_day() {
        let g = |year, month, day| DateGroup { year, month, day, hour: None, minute: None, second: None };
        assert_eq!(group_from_text("2024"), Some(g(2024, None, None)));
        assert_eq!(group_from_text(" 2024-03 "), Some(g(2024, Some(3), None)));
        assert_eq!(group_from_text("2024-03-15"), Some(g(2024, Some(3), Some(15))));
        for bad in ["", "0", "-1", "2024-13", "2024-00", "2024-03-32", "2024--3", "2024-03-15-01", "x-1"] {
            assert_eq!(group_from_text(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_date_item_takes_the_moment_beneath_its_levels() {
        let t = DateTime { year: 2024, month: 3, day: 15, hour: 18, minute: 30, ..Default::default() };
        let item = |month, day, hour| DateGroup { year: 2024, month, day, hour, minute: None, second: None };
        assert!(group_contains(&DateGroup { year: 2024, month: None, day: None, hour: None, minute: None, second: None }, &t));
        assert!(group_contains(&item(Some(3), Some(15), None), &t));
        assert!(!group_contains(&item(Some(3), Some(16), None), &t));
        assert!(group_contains(&item(Some(3), Some(15), Some(18)), &t));
        assert!(!group_contains(&item(Some(3), Some(15), Some(17)), &t));
    }
}
