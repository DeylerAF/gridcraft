//! What the filter of a sheet of an `.xls` lets through in each column ([MS-XLS] 2.4.6). Excel 2007 says more of it in records of its
//! own (2.4.7): longer lists, dates, colours and icons.

use gridcraft_core::{CellError, RangeRef};
use gridcraft_model::{AutoFilter, Color, DateGroup, DynamicKind, FilterCriterion, NoButton, Sheet};

use super::exact::{Extra, FRT_HEADER, Place};
use super::records::{characters, f64_at, u16_at, u32_at};
use super::rules::newer_look;

const FILTER: u16 = 0x009E;
const NEWER_FILTER: u16 = 0x087E;
const NEWER_PART: u16 = 0x087F;

/// The icon sets, by their numbers.
const ICON_SETS: [&str; 17] = [
    "3Arrows",
    "3ArrowsGray",
    "3Flags",
    "3TrafficLights1",
    "3TrafficLights2",
    "3Signs",
    "3Symbols",
    "3Symbols2",
    "4Arrows",
    "4ArrowsGray",
    "4RedToBlack",
    "4Rating",
    "4TrafficLights",
    "5Arrows",
    "5ArrowsGray",
    "5Rating",
    "5Quarters",
];

#[derive(Default)]
pub(super) struct Filters {
    old: Vec<(u32, FilterCriterion)>,
    newer: Vec<Newer>,
}

/// A filter as Excel 2007 says it. The conditions and the dates come after it, each in a record of its own.
struct Newer {
    column: u32,
    hidden_button: bool,
    kind: Kind,
    /// How many of each are still to come.
    conditions: u32,
    dates: u32,
    list: Vec<Condition>,
    groups: Vec<DateGroup>,
}

enum Kind {
    /// The conditions and the dates, or one of the periods and averages Excel has a number for.
    List(u32),
    Fill(Color),
    Text(Color),
    Icon {
        set: String,
        id: Option<u32>,
    },
    Unknown,
}

/// What a cell is compared with.
enum Condition {
    Compare(&'static str, String),
    Blank,
    NotBlank,
}

impl Filters {
    pub(super) fn take(&mut self, ty: u16, d: &[u8]) {
        match ty {
            FILTER => self.old.extend(old(d)),
            NEWER_FILTER => self.newer.extend(newer(d)),
            NEWER_PART => {
                if let Some(filter) = self.newer.last_mut() {
                    filter.go_on(d.get(FRT_HEADER..).unwrap_or_default());
                }
            }
            _ => {}
        }
    }

    pub(super) fn apply(&self, range: RangeRef, sheet: &mut Sheet) {
        let mut filter = AutoFilter { range, criteria: Vec::new(), no_button: Vec::new() };
        for newer in self.newer.iter().filter(|newer| newer.column < range.width()) {
            if newer.hidden_button {
                filter.no_button.push((newer.column, NoButton::Hidden));
            }
            filter.criteria.extend(newer.criterion().map(|criterion| (newer.column, criterion)));
        }
        for (column, criterion) in &self.old {
            if *column < range.width() && filter.criteria.iter().all(|(known, _)| known != column) {
                filter.criteria.push((*column, criterion.clone()));
            }
        }
        filter.criteria.sort_by_key(|(column, _)| *column);
        sheet.autofilter = Some(filter);
    }
}

fn old(d: &[u8]) -> Option<(u32, FilterCriterion)> {
    let (column, flags) = (u32::from(u16_at(d, 0)?), u16_at(d, 2)?);
    if flags & 0x0010 != 0 {
        let count = u32::from(flags >> 7);
        return Some((column, FilterCriterion::Top10 { bottom: flags & 0x0020 == 0, percent: flags & 0x0040 != 0, count }));
    }
    let mut texts = d.get(24..)?;
    let mut conditions = Vec::new();
    for at in [4, 14] {
        conditions.extend(condition(d.get(at..at + 10)?, 6, &mut texts));
    }
    criterion(conditions, flags & 1 == 0, Vec::new()).map(|criterion| (column, criterion))
}

/// The conditions of a column as the model has them: a list of texts, or up to two comparisons.
fn criterion(mut conditions: Vec<Condition>, and: bool, dates: Vec<DateGroup>) -> Option<FilterCriterion> {
    let in_list = |condition: &Condition| match condition {
        Condition::Compare("=", text) => !text.contains(['*', '?', '~']),
        Condition::Blank => true,
        _ => false,
    };
    let is_list = conditions.iter().all(in_list) && (!and || conditions.len() < 2);
    if is_list || !dates.is_empty() {
        if conditions.is_empty() && dates.is_empty() {
            return None;
        }
        let blanks = conditions.iter().any(|condition| matches!(condition, Condition::Blank));
        let texts = conditions.into_iter().filter_map(|condition| match condition {
            Condition::Compare(_, text) => Some(text),
            _ => None,
        });
        return Some(FilterCriterion::Values { values: texts.collect(), blanks, identities: Vec::new(), dates, calendar_type: None });
    }
    let mut compare = conditions.drain(..).map(|condition| match condition {
        Condition::Compare(operator, text) => (operator.to_string(), text),
        // As Excel says it in an `.xlsx`.
        Condition::Blank => ("=".to_string(), " ".to_string()),
        Condition::NotBlank => ("<>".to_string(), " ".to_string()),
    });
    let (a, b) = (compare.next()?, compare.next());
    Some(FilterCriterion::Custom { a, and: and && b.is_some(), b })
}

/// An `AFDOper` ([MS-XLS] 2.5.5). The text of one is after the record's own part: `count_at` says where its length is.
fn condition(d: &[u8], count_at: usize, texts: &mut &[u8]) -> Option<Condition> {
    let operator = match d.get(1)? {
        1 => "<",
        3 => "<=",
        4 => ">",
        5 => "<>",
        6 => ">=",
        _ => "=",
    };
    let text = match d.first()? {
        0x02 => packed(u32_at(d, 2)?).to_string(),
        0x04 => f64_at(d, 2)?.to_string(),
        0x06 => {
            let count = usize::from(*d.get(count_at)?);
            let (flags, rest) = texts.split_first()?;
            let size = if flags & 1 != 0 { 2 * count } else { count };
            *texts = rest.get(size..)?;
            characters(count, *flags, rest)?
        }
        0x08 => match (d.get(2)?, d.get(3)?) {
            (0, 0) => "FALSE".into(),
            (_, 0) => "TRUE".into(),
            (code, _) => error(*code)?.as_str().into(),
        },
        0x0C => return Some(Condition::Blank),
        0x0E => return Some(Condition::NotBlank),
        _ => return None,
    };
    Some(Condition::Compare(operator, text))
}

/// A number in four bytes: half of one, or a whole one, and either may be a hundred times what it means.
fn packed(value: u32) -> f64 {
    let number = if value & 2 != 0 { f64::from(value.cast_signed() >> 2) } else { f64::from_bits(u64::from(value & !3) << 32) };
    if value & 1 != 0 { number / 100.0 } else { number }
}

fn error(code: u8) -> Option<CellError> {
    CellError::parse(match code {
        0x00 => "#NULL!",
        0x07 => "#DIV/0!",
        0x0F => "#VALUE!",
        0x17 => "#REF!",
        0x1D => "#NAME?",
        0x24 => "#NUM!",
        0x2A => "#N/A",
        _ => return None,
    })
}

fn newer(d: &[u8]) -> Option<Newer> {
    let d = d.get(FRT_HEADER..)?;
    // The filter of a list has the list's number, not this one.
    if u32_at(d, 28)? != u32::MAX {
        return None;
    }
    let more = d.get(48..).unwrap_or_default();
    let color = |text: bool| {
        let (colors, _) = newer_look(more)?;
        colors.into_iter().find_map(|extra| match extra {
            Extra::Color(Place::Text, color) if text => Some(color),
            Extra::Color(Place::Fill | Place::Pattern, color) if !text => Some(color),
            _ => None,
        })
    };
    let kind = match u32_at(d, 6)? {
        0 => Kind::List(u32_at(d, 10)?),
        1 => color(false).map_or(Kind::Unknown, Kind::Fill),
        2 => color(true).map_or(Kind::Unknown, Kind::Text),
        3 => {
            let set = usize::try_from(u32_at(more, 0)?).ok().and_then(|set| ICON_SETS.get(set)).map(|set| set.to_string());
            set.map_or(Kind::Unknown, |set| Kind::Icon { set, id: u32_at(more, 4).filter(|&id| id < 5) })
        }
        _ => Kind::Unknown,
    };
    Some(Newer {
        column: u32::from(u16_at(d, 0)?),
        hidden_button: u32_at(d, 2)? != 0,
        kind,
        conditions: u32_at(d, 14)?,
        dates: u32_at(d, 18)?,
        list: Vec::new(),
        groups: Vec::new(),
    })
}

impl Newer {
    fn go_on(&mut self, d: &[u8]) {
        if self.conditions > 0 {
            self.conditions -= 1;
            let mut text = d.get(10..).unwrap_or_default();
            self.list.extend(condition(d, 2, &mut text));
        } else if self.dates > 0 {
            self.dates -= 1;
            self.groups.extend(dates(d));
        }
    }

    fn criterion(&self) -> Option<FilterCriterion> {
        match &self.kind {
            Kind::List(0) => {
                let texts = self.list.iter().map(|condition| match condition {
                    Condition::Compare(operator, text) => Condition::Compare(operator, text.clone()),
                    Condition::Blank => Condition::Blank,
                    Condition::NotBlank => Condition::NotBlank,
                });
                criterion(texts.collect(), false, self.groups.clone())
            }
            Kind::List(1) => Some(FilterCriterion::AboveAverage(true)),
            Kind::List(2) => Some(FilterCriterion::AboveAverage(false)),
            Kind::List(number) => {
                period(*number).map(|kind| FilterCriterion::Dynamic { kind, val: None, max_val: None, val_iso: None, max_val_iso: None })
            }
            Kind::Fill(color) => Some(FilterCriterion::FillColor(*color)),
            Kind::Text(color) => Some(FilterCriterion::FontColor(*color)),
            Kind::Icon { set, id } => Some(FilterCriterion::Icon { set: set.clone(), id: *id }),
            Kind::Unknown => None,
        }
    }
}

/// The periods, by their numbers.
fn period(number: u32) -> Option<DynamicKind> {
    use DynamicKind as D;
    const PERIODS: [DynamicKind; 16] = [
        D::Tomorrow,
        D::Today,
        D::Yesterday,
        D::NextWeek,
        D::ThisWeek,
        D::LastWeek,
        D::NextMonth,
        D::ThisMonth,
        D::LastMonth,
        D::NextQuarter,
        D::ThisQuarter,
        D::LastQuarter,
        D::NextYear,
        D::ThisYear,
        D::LastYear,
        D::YearToDate,
    ];
    let of_year = |first: u32| u8::try_from(number - first + 1).ok();
    match number {
        0x08..=0x17 => PERIODS.get(usize::try_from(number - 0x08).ok()?).copied(),
        0x18..=0x1B => of_year(0x18).map(D::Quarter),
        0x1C..=0x27 => of_year(0x1C).map(D::Month),
        _ => None,
    }
}

/// An `AF12DateInfo` ([MS-XLS] 2.5.4): a year, or a month of it, and so on down to the second.
fn dates(d: &[u8]) -> Option<DateGroup> {
    let depth = u32_at(d, 20)?;
    let part = |level: u32, at: usize| if depth >= level { u16_at(d, at).and_then(|part| u8::try_from(part).ok()) } else { None };
    Some(DateGroup { year: u16_at(d, 0)?, month: part(1, 2), day: part(2, 4), hour: part(3, 8), minute: part(4, 10), second: part(5, 12) })
}
