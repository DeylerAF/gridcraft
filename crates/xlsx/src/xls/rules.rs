//! The conditional formats of an `.xls`. Excel 2007 writes each one as the condition Excel 2003 understands, which `craft-xls`
//! reads, and says in a `CFEx` record of its own ([MS-XLS] 2.4.43 and 2.5.22) what it really is: the kind of rule, its priority,
//! the exact colours. The scales, bars and icons that Excel 2003 does not have are only in the newer `CF12` (2.4.42).

use std::collections::HashMap;

use craft_xls as x;
use gridcraft_core::RangeRef;
use gridcraft_model::{CfRule, Color, CondFormat, Fill, NumFmt, PatternType, Sheet, Style};

use super::exact::{Extra, FRT_HEADER, extensions};
use super::records::{range, u16_at, u32_at};
use crate::sheet_read::text_rule;

const COND_FMT: u16 = 0x01B0;
const CF: u16 = 0x01B1;
const CF_EX: u16 = 0x087B;

/// The priorities of the rules that say none, beside others that do.
const LAST: u32 = 1 << 16;

#[derive(Default)]
pub(super) struct Rules {
    /// The number of the last conditional format, and how many of its rules came.
    format: (u16, u16),
    /// Every rule Excel 2003 understands, in the order of the file: the number of its format and its place there.
    places: Vec<(u16, u16)>,
    more: HashMap<(u16, u16), More>,
}

/// What a `CFEx` says of a rule.
struct More {
    active: bool,
    stop: bool,
    priority: u16,
    template: u8,
    parameters: [u8; 4],
    colors: Vec<Extra>,
}

impl Rules {
    pub(super) fn take(&mut self, ty: u16, d: &[u8]) {
        match ty {
            COND_FMT => self.format = (u16_at(d, 2).unwrap_or(0) >> 1, 0),
            CF => {
                self.places.push(self.format);
                self.format.1 = self.format.1.saturating_add(1);
            }
            CF_EX => {
                if let Some((place, more)) = more(d) {
                    self.more.insert(place, more);
                }
            }
            _ => {}
        }
    }

    pub(super) fn apply(&self, formats: &[x::ConditionalFormat], sheet: &mut Sheet) {
        // With one of them left out it is not known which is which.
        let known = self.places.len() == formats.len();
        let first = if self.more.is_empty() { 1 } else { LAST };
        for (order, format) in (first..).zip(formats) {
            let more = if known { self.places.get((order - first) as usize).and_then(|place| self.more.get(place)) } else { None };
            if more.is_some_and(|more| !more.active) {
                continue;
            }
            let mut style = Box::new(look(&format.format));
            for color in more.map_or(&[][..], |more| &more.colors) {
                color.give(&mut style, true);
            }
            sheet.cond_formats.push(CondFormat {
                ranges: format.ranges.iter().map(whole).collect(),
                rule: rule(&format.rule, more, style),
                priority: more.map_or(order, |more| u32::from(more.priority)),
                // Excel 2003 shows the first rule that is true and no other.
                stop_if_true: more.is_none_or(|more| more.stop),
            });
        }
    }
}

/// The rule a `CFEx` is about, and what it says of it. One for a rule Excel 2003 does not have says nothing here.
fn more(d: &[u8]) -> Option<((u16, u16), More)> {
    if u32_at(d, FRT_HEADER)? != 0 {
        return None;
    }
    let place = (u16_at(d, FRT_HEADER + 4)?, u16_at(d, FRT_HEADER + 6)?);
    let (flags, has_look) = (*d.get(FRT_HEADER + 12)?, *d.get(FRT_HEADER + 13)?);
    let look = d.get(FRT_HEADER + 14..)?;
    let (colors, size) = if has_look == 0 { (Vec::new(), 0) } else { newer_look(look)? };
    let parameters = look.get(size + 1..size + 5)?;
    let more = More {
        active: flags & 1 != 0,
        stop: flags & 2 != 0,
        priority: u16_at(d, FRT_HEADER + 10)?,
        template: *d.get(FRT_HEADER + 9)?,
        parameters: parameters.try_into().ok()?,
        colors,
    };
    Some((place, more))
}

/// The exact colours of a `DXFN12`, and how long it is.
pub(super) fn newer_look(d: &[u8]) -> Option<(Vec<Extra>, usize)> {
    let size = usize::try_from(u32_at(d, 0)?).ok()?;
    if size == 0 {
        return Some((Vec::new(), 6));
    }
    let look = d.get(4..size.checked_add(4)?)?;
    let more = look.get(old_look_size(look)?..).and_then(|more| more.get(6..));
    Some((more.map(extensions).unwrap_or_default(), 4 + size))
}

/// How long the `DXFN` at the start of `d` is.
fn old_look_size(d: &[u8]) -> Option<usize> {
    let (flags, own_number_format) = (u32_at(d, 0)?, u16_at(d, 4)? & 1 != 0);
    let has = |bit: u32| flags & (1 << bit) != 0;
    let mut size = 6;
    if has(25) {
        size += if own_number_format { usize::from(u16_at(d, size)?) } else { 2 };
    }
    // The font, the alignment, the borders, the fill and the protection.
    for (bit, part) in [(26, 118), (27, 8), (28, 8), (29, 4), (30, 2)] {
        if has(bit) {
            size += part;
        }
    }
    Some(size)
}

/// The kind of rule Excel 2007 names, or else the condition as it is.
fn rule(old: &x::ConditionRule, more: Option<&More>, style: Box<Style>) -> CfRule {
    let formula = match old {
        x::ConditionRule::CellIs { operator, formula1, formula2 } => {
            return CfRule::CellIs { op: super::operator(*operator), a: formula1.clone(), b: formula2.clone(), style };
        }
        x::ConditionRule::Expression { formula } => formula.clone(),
    };
    let Some(more) = more else { return CfRule::Expression { formula, style } };
    let number = u16_at(&more.parameters, 0).unwrap_or(0);
    let average = |below: bool, equal: bool, style| CfRule::AboveAverage { below, equal, std_dev: number.min(3) as u8, style };
    let period = |period: &str, style| CfRule::TimePeriod { period: period.into(), style };
    match more.template {
        0x05 => {
            let [flags, low, high, _] = more.parameters;
            CfRule::Top10 { bottom: flags & 1 == 0, percent: flags & 2 != 0, rank: u32::from(u16::from_le_bytes([low, high])), style }
        }
        0x07 => CfRule::Unique { style },
        0x08 => {
            let kind = match number {
                0 => "containsText",
                1 => "notContainsText",
                2 => "beginsWith",
                _ => "endsWith",
            };
            text_rule(kind, None, formula, style)
        }
        0x09 => CfRule::Blanks { style },
        0x0A => CfRule::NoBlanks { style },
        0x0B => CfRule::Errors { style },
        0x0C => CfRule::NoErrors { style },
        0x0F => period("today", style),
        0x10 => period("tomorrow", style),
        0x11 => period("yesterday", style),
        0x12 => period("last7Days", style),
        0x13 => period("lastMonth", style),
        0x14 => period("nextMonth", style),
        0x15 => period("thisWeek", style),
        0x16 => period("nextWeek", style),
        0x17 => period("lastWeek", style),
        0x18 => period("thisMonth", style),
        0x19 => average(false, false, style),
        0x1A => average(true, false, style),
        0x1B => CfRule::Duplicate { style },
        0x1D => average(false, true, style),
        0x1E => average(true, true, style),
        _ => CfRule::Expression { formula, style },
    }
}

/// A range of a rule, which goes on where the old grid ends.
fn whole(old: &x::Range) -> RangeRef {
    let edge = |at: u32| u16::try_from(at).unwrap_or(u16::MAX);
    range((edge(old.first.row), edge(old.last.row)), (edge(old.first.col), edge(old.last.col)))
}

/// The look a rule gives, as the reader of `dxf` elements makes it.
fn look(d: &x::DifferentialFormat) -> Style {
    let mut style = Style::default();
    let (font, off) = (&mut style.font, &mut style.dxf_stated);
    for (says, slot, stated) in
        [(d.bold, &mut font.bold, &mut off.bold), (d.italic, &mut font.italic, &mut off.italic), (d.strike, &mut font.strike, &mut off.strike)]
    {
        (*slot, *stated) = (says == Some(true), says == Some(false));
    }
    if let Some(underline) = d.underline {
        font.underline = super::underline(underline);
        off.underline = underline == x::Underline::None;
    }
    font.color = d.font_color.map_or(Color::Auto, super::color);
    if let Some(code) = &d.number_format {
        style.num_fmt = NumFmt::new(code);
    }
    let line = |line: Option<x::BorderLine>| line.map(super::line).unwrap_or_default();
    style.borders.left = line(d.left);
    style.borders.right = line(d.right);
    style.borders.top = line(d.top);
    style.borders.bottom = line(d.bottom);
    if let Some(fill) = &d.fill {
        let color = |color: Option<x::Color>| color.map_or(Color::Auto, super::color);
        let (front, behind) = (color(fill.fg), color(fill.bg));
        style.fill = match fill.pattern.map(super::pattern) {
            // The colour of a plain fill is the one behind its pattern.
            None | Some(PatternType::Solid) => {
                let plain = if behind == Color::Auto { front } else { behind };
                if plain == Color::Auto && fill.pattern.is_none() { Fill::default() } else { Fill::solid(plain) }
            }
            Some(PatternType::None) => Fill::default(),
            Some(pattern) => Fill { pattern, fg: front, bg: behind, gradient: None },
        };
    }
    style
}
