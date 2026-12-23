//! A text file read as it is written.
//!
//! Typed input keeps the value of a field and gives it one of a few formats, so a file that is opened and
//! saved again would come back with other spellings (`1234.50` as 1234.5, `2026-05-31 10:30:15` as 5/31/2026
//! 10:30) and with values changed for good: the seconds of a time, the last digits of a long number, `3-4` as
//! a day of this year, `007` as 7. Here each field gets the number format that shows it the way the file has
//! it, and stays text when it is a name made of digits or no format keeps its value. The decimal mark is the
//! one the file uses.

use std::borrow::Cow;

use gridcraft_core::date::{DateTime, datetime_from_serial};
use gridcraft_core::parse::Parsed;
use gridcraft_core::region::{self, EN_US, Region};
use gridcraft_core::{DateSystem, Value};

/// The text a value has in a text file, with a number format and in a region: every digit it has.
pub type Shown<'a> = &'a dyn Fn(&Value, &str, &Region) -> String;

/// The digits a number keeps.
const DIGITS: usize = 15;

/// What a number says of the marks a file uses: the one before its decimals, and the one between its thousands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Marks {
    decimal: Option<char>,
    group: Option<char>,
}

/// The marks of one field, when it is a number that shows them: `1,5` and `1.234,5` have a decimal comma,
/// `1,234,567` has groups with one, and `1,234` may be either.
fn marks_of(field: &str) -> Option<Marks> {
    let body = field.trim().trim_start_matches(['-', '+']).trim_end_matches('%');
    let body = body.trim_matches(|c: char| c.is_whitespace() || matches!(c, '$' | '€' | '£'));
    if body.len() > 40 || !body.starts_with(|c: char| c.is_ascii_digit()) || !body.ends_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let mut parts = Vec::new();
    let mut marks = Vec::new();
    let mut from = 0;
    for (at, c) in body.char_indices().filter(|(_, c)| !c.is_ascii_digit()) {
        parts.push(body.get(from..at)?);
        marks.push(c);
        from = at + c.len_utf8();
    }
    parts.push(body.get(from..)?);
    let is_mark = |c: &char| matches!(c, ',' | '.');
    let is_group = |c: &char| is_mark(c) || c.is_whitespace() || matches!(c, '\'' | '’');
    let (last, others) = marks.split_last()?;
    let (end, starts) = parts.split_last()?;
    let first = parts.first()?;
    // the digits before the last mark, in groups of three after the first
    let grouped = first.len() <= 3 && !first.starts_with('0') && starts.iter().skip(1).all(|part| part.len() == 3);
    match others.first() {
        None if is_mark(last) && (end.len() != 3 || first.len() > 3 || first.starts_with('0')) => Some(Marks { decimal: Some(*last), group: None }),
        None => None,
        Some(kind) if !is_group(kind) || !grouped || others.iter().any(|c| c != kind) => None,
        Some(kind) if last != kind => is_mark(last).then_some(Marks { decimal: Some(*last), group: Some(*kind) }),
        // four numbers of up to 255 are an address
        Some(_) if end.len() != 3 || parts.len() == 4 && parts.iter().all(|part| part.parse::<u32>().is_ok_and(|n| n < 256)) => None,
        Some(kind) => Some(Marks { decimal: is_mark(kind).then_some(if *kind == '.' { ',' } else { '.' }), group: Some(*kind) }),
    }
}

/// The region that reads the numbers of a file, `own` when the file writes them its way, and the sign the file
/// has between the thousands.
pub(crate) fn region_of(rows: &[Vec<String>], delimiter: Option<char>, own: &'static Region) -> (&'static Region, char) {
    let (mut commas, mut points, mut groups) = (0usize, 0usize, Vec::new());
    for marks in rows.iter().flatten().filter_map(|field| marks_of(field)) {
        match marks.decimal {
            Some(',') => commas += 1,
            Some(_) => points += 1,
            None => {}
        }
        if let Some(group) = marks.group {
            groups.push((marks.decimal, group));
        }
    }
    let decimal = match commas.cmp(&points) {
        std::cmp::Ordering::Greater => ',',
        std::cmp::Ordering::Less => '.',
        // where a comma ends the field it hardly is the decimal mark
        std::cmp::Ordering::Equal if delimiter == Some(',') => '.',
        std::cmp::Ordering::Equal => own.decimal,
    };
    let group = groups.iter().find(|(of, _)| of.is_none_or(|of| of == decimal)).map(|(_, group)| *group);
    let reads = |r: &&'static Region| r.decimal == decimal && group.is_none_or(|group| r.is_group(group));
    let usual = ["en-US", "es-ES", "fr-FR"].into_iter().filter_map(region::find);
    let found = std::iter::once(own).chain(usual).chain(region::all().iter().copied()).find(reads);
    let region = found.unwrap_or(if decimal == ',' { region::find("es-ES").unwrap_or(own) } else { &EN_US });
    (region, group.filter(|_| found.is_some()).unwrap_or(region.group))
}

/// How a file writes TRUE and FALSE.
pub(crate) const BOOLEANS: [[&str; 2]; 3] = [["TRUE", "FALSE"], ["true", "false"], ["True", "False"]];

/// The reading of the fields of one file.
pub(crate) struct Reader<'a> {
    pub(crate) sys: DateSystem,
    /// The region of its numbers, and the sign between their thousands.
    pub(crate) region: &'a Region,
    pub(crate) group: char,
    pub(crate) shown: Shown<'a>,
}

/// What a column says of its dates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Column {
    /// The day comes before the month.
    pub(crate) day_first: bool,
    /// Days and months of one digit have a zero before.
    pub(crate) padded: bool,
}

/// The parts of a field: its runs of digits and of letters, and the signs between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Run<'a> {
    Digits(&'a str),
    Letters(&'a str),
    Sign(char),
}

fn runs(field: &str) -> Vec<Run<'_>> {
    let mut out = Vec::new();
    let mut rest = field;
    while let Some(c) = rest.chars().next() {
        let end = if c.is_ascii_digit() {
            rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len())
        } else if c.is_alphabetic() {
            rest.find(|c: char| !c.is_alphabetic()).unwrap_or(rest.len())
        } else {
            c.len_utf8()
        };
        let (run, after) = rest.split_at(end);
        out.push(match c {
            c if c.is_ascii_digit() => Run::Digits(run),
            c if c.is_alphabetic() => Run::Letters(run),
            c => Run::Sign(c),
        });
        rest = after;
    }
    out
}

/// A number whose General text is the field itself: no zeros to keep, nothing before or after its digits.
fn is_plain(field: &str, decimal: char) -> bool {
    let body = field.strip_prefix('-').unwrap_or(field);
    let (whole, part) = body.split_once(decimal).map_or((body, None), |(whole, part)| (whole, Some(part)));
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    digits(whole)
        && (whole == "0" || !whole.starts_with('0'))
        && part.is_none_or(|part| digits(part) && !part.ends_with('0'))
        && whole.len() + part.map_or(0, str::len) <= DIGITS
        && field != "-0"
}

/// The format of a number with zeros at the end of its decimals, `1234.50`, when 15 digits hold it: nothing
/// else is to be kept, so it need not be looked at again.
fn ends_in_zeros(field: &str, decimal: char) -> Option<String> {
    let body = field.strip_prefix('-').unwrap_or(field);
    let (whole, part) = body.split_once(decimal)?;
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let zero = body.bytes().all(|b| !b.is_ascii_digit() || b == b'0');
    let holds = digits(whole) && digits(part) && whole.len() + part.len() <= DIGITS && !(zero && field.starts_with('-'));
    holds.then(|| format!("0.{}", "0".repeat(part.len())))
}

/// A name made of digits, which is not a quantity: `007`, a telephone, more digits than a number keeps, the
/// parts of a version (`1.2.3`) or of a piece (`12-11-10`), and `2E10`, which no program writes for a number.
fn is_name(field: &str) -> bool {
    let body = field.strip_prefix(['-', '+']).unwrap_or(field);
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let (whole, part) = body.split_once(['.', ',']).unwrap_or((body, "0"));
    if digits(whole) && digits(part) && whole.len() > 1 && whole.starts_with('0') {
        return true;
    }
    if digits(body) {
        return body.len() > DIGITS || field.starts_with('+') && body.len() > 7;
    }
    if let Some((mantissa, exponent)) = body.split_once(['e', 'E']) {
        return digits(mantissa) && digits(exponent);
    }
    // a year has its four digits, or two after a slash
    ['.', '-', '/'].iter().any(|sign| {
        let parts: Vec<&str> = body.split(*sign).take(4).collect();
        let short = |part: &&str| part.len() < if *sign == '/' { 2 } else { 4 };
        parts.len() == 3 && parts.iter().all(|part| digits(part) && part.len() < 4) && parts.last().is_some_and(short)
    })
}

/// The format of a number written as `field`, without its marks for the negative ones.
fn number_code(field: &str, region: &Region) -> Option<String> {
    if let Some(inner) = field.strip_prefix('(').and_then(|rest| rest.strip_suffix(')')) {
        let code = number_code(inner, region).filter(|code| !code.contains(';'))?;
        return Some(format!("{code};({code})"));
    }
    let (plus, body) = match field.strip_prefix('+') {
        Some(rest) => (true, rest),
        None => (false, field.strip_prefix('-').unwrap_or(field)),
    };
    // the money before or after the digits, with the space there is
    let digit_at = body.find(|c: char| c.is_ascii_digit() || c == region.decimal)?;
    let (before, rest) = body.split_at(digit_at);
    let end = rest.rfind(|c: char| c.is_ascii_digit() || c == region.decimal)? + 1;
    let (number, after) = (rest.get(..end)?, rest.get(end..)?);
    let literal = |text: &str| -> Option<String> {
        match text.trim() {
            "" if text.is_empty() => Some(String::new()),
            "%" if text == "%" || text == " %" => Some(text.into()),
            sign if sign == region.currency || matches!(sign, "$" | "€" | "£") => Some(format!("\"{text}\"")),
            _ => None,
        }
    };
    let (before, after) = (literal(before).filter(|text| !text.contains('%'))?, literal(after)?);
    let (mantissa, exponent) = number.split_once(['e', 'E']).map_or((number, None), |(mantissa, exponent)| (mantissa, Some(exponent)));
    let (whole, part) = mantissa.split_once(region.decimal).map_or((mantissa, None), |(whole, part)| (whole, Some(part)));
    let digits = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
    let mut code = match whole {
        "" => "#",
        whole if digits(whole) => "0",
        whole if whole.chars().all(|c| c.is_ascii_digit() || region.is_group(c)) => "#,##0",
        _ => return None,
    }
    .to_string();
    if let Some(part) = part.filter(|part| digits(part) && part.len() <= 30) {
        code.push('.');
        code.push_str(&"0".repeat(part.len()));
    } else if part.is_some() {
        return None;
    }
    if let Some(exponent) = exponent {
        let size = exponent.trim_start_matches(['+', '-']);
        if size.is_empty() || size.len() > 3 || !digits(size) {
            return None;
        }
        code.push_str(if exponent.starts_with('+') { "E+" } else { "E-" });
        code.push_str(&"0".repeat(size.len()));
    }
    let code = format!("{before}{code}{after}");
    Some(if plus { format!("+{code};-{code}") } else { code })
}

/// The format of a day or a time written as `field`, whose parts are those of `time`.
fn date_code(field: &str, serial: f64, time: &DateTime, column: Column, region: &Region) -> Option<String> {
    let runs = runs(field);
    let is_clock = |at: usize| matches!((runs.get(at), runs.get(at + 1)), (Some(Run::Digits(_)), Some(Run::Sign(':'))));
    let clock = (0..runs.len()).find(|at| is_clock(*at)).unwrap_or(runs.len());
    let (date, hours) = runs.split_at(clock);
    let numbers: Vec<&str> = date.iter().filter_map(|run| if let Run::Digits(text) = run { Some(*text) } else { None }).collect();
    let named = date.iter().any(|run| matches!(run, Run::Letters(word) if region.month_from_name(word).is_some()));
    // which part each number is: `d`, `m` or `y`
    let is = |text: &str, part: char| {
        let year = u32::try_from(time.year).unwrap_or(0);
        text.parse::<u32>().is_ok_and(|n| match part {
            'd' => n == time.day && text.len() <= 2,
            'm' => n == time.month && text.len() <= 2,
            _ => text.len() == 4 && n == year || text.len() == 2 && n == year % 100,
        })
    };
    let orders: &[&str] = match (named, column.day_first) {
        (true, _) => &["dy", "yd"],
        (false, true) => &["dmy", "mdy", "ymd"],
        (false, false) => &["mdy", "dmy", "ymd"],
    };
    let fits = |order: &&&str| order.len() == numbers.len() && order.chars().zip(&numbers).all(|(part, text)| is(text, part));
    let whole_year_first = numbers.first().is_some_and(|text| text.len() == 4);
    let order = match (numbers.is_empty(), whole_year_first && !named) {
        (true, _) => "",
        (_, true) => ["ymd"].iter().find(fits)?,
        _ => orders.iter().find(fits)?,
    };
    let zero = |text: &&str| text.len() == 2 && text.starts_with('0');
    let days = || order.chars().zip(&numbers).filter(|(part, _)| *part != 'y').map(|(_, text)| text);
    let padded = column.padded || order == "ymd" || days().any(zero);
    let letters =
        |letter: char, text: &str, value: u32, padded: bool| letter.to_string().repeat(if text.len() == 2 && (value < 10 || padded) { 2 } else { 1 });
    let mut parts = order.chars();
    let mut code = String::new();
    for run in date {
        match *run {
            Run::Digits(text) => match parts.next()? {
                'd' => code.push_str(&letters('d', text, time.day, padded)),
                'm' => code.push_str(&letters('m', text, time.month, padded)),
                _ => code.push_str(&"y".repeat(text.len())),
            },
            Run::Letters(word) if region.month_from_name(word).is_some() => {
                let whole =
                    region.months.iter().any(|name| name.chars().count() == word.chars().count() && name.to_lowercase() == word.to_lowercase());
                code.push_str(if whole { "mmmm" } else { "mmm" });
            }
            Run::Letters(word) => code.push_str(&format!("\"{word}\"")),
            Run::Sign('/') if region.date_sep == '/' => code.push('/'),
            Run::Sign(sign @ ('-' | ' ' | ',')) => code.push(sign),
            Run::Sign('"') => return None,
            Run::Sign(sign) => code.extend(['\\', sign]),
        }
    }
    let mut count = 0;
    let mut fraction = false;
    for run in hours {
        match *run {
            Run::Digits(text) if fraction => {
                code.push_str(&"0".repeat(text.len()));
                fraction = false;
            }
            Run::Digits(text) => {
                count += 1;
                match count {
                    1 if serial >= 1.0 && date.is_empty() => code.push_str("[h]"),
                    1 => code.push_str(&letters('h', text, if text.starts_with('0') { 0 } else { 10 }, padded && !date.is_empty())),
                    2 => code.push_str("mm"),
                    3 => code.push_str("ss"),
                    _ => return None,
                }
            }
            Run::Sign('.' | ',') if count == 3 && !fraction => {
                code.push('.');
                fraction = true;
            }
            Run::Sign(':') => code.push(':'),
            Run::Sign(' ') => code.push(' '),
            Run::Letters(word) if word.eq_ignore_ascii_case("am") || word.eq_ignore_ascii_case("pm") => code.push_str("AM/PM"),
            _ => return None,
        }
    }
    Some(code)
}

/// The dates written with points have the day first everywhere: `31.05.2026`, also with a time.
fn dotted_day(field: &str) -> Option<(&str, &str, &str, &str)> {
    let (date, time) = field.split_once(' ').unwrap_or((field, ""));
    let mut parts = date.split('.');
    let (day, month, year) = (parts.next()?, parts.next()?, parts.next()?);
    let digits = |text: &str, most: usize| (1..=most).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
    (parts.next().is_none() && digits(day, 2) && digits(month, 2) && year.len() == 4 && digits(year, 4)).then_some((day, month, year, time))
}

/// Whether a date has a zero before a day or a month of one digit.
pub(crate) fn is_padded(field: &str) -> bool {
    field.split(['/', '-', '.']).take(2).any(|part| part.len() == 2 && part.starts_with('0'))
}

impl Reader<'_> {
    /// The text a save writes for a value with a format.
    fn text(&self, value: &Value, code: &str) -> String {
        let text = (self.shown)(value, code, self.region);
        if self.group == self.region.group { text } else { text.replace(self.region.group, &self.group.to_string()) }
    }

    /// The value of `field` and the format that shows it as it is written (`None` for General). `typed` reads a
    /// text as the column does.
    pub(crate) fn read(&self, field: &str, column: Column, typed: &dyn Fn(&str) -> Parsed) -> (Value, Option<Cow<'static, str>>) {
        let text = || (Value::text(field), None);
        if field.starts_with('\'') || is_name(field) {
            return text();
        }
        // read in the order of a year first, which nothing takes for another
        let dotted = dotted_day(field).map(|(day, month, year, time)| format!("{year}-{month}-{day} {time}"));
        let read = |field: &str| typed(field.trim_end());
        let parsed = match &dotted {
            Some(turned) => read(turned),
            None => typed(field),
        };
        let Value::Number(n) = parsed.value else {
            return if dotted.is_some() { text() } else { (parsed.value, parsed.format.map(Cow::Borrowed)) };
        };
        let value = Value::Number(n);
        // the spaces around a number are not in its format
        let field = field.trim();
        let is_time = parsed.format.is_some_and(|code| code.contains('h'));
        let is_day = parsed.format.is_some_and(|code| code.contains('y'));
        match parsed.format {
            None if is_plain(field, self.region.decimal) => return (value, None),
            None if let Some(code) = ends_in_zeros(field, self.region.decimal) => return (value, Some(Cow::Owned(code))),
            // a day without its year is as often a score, a size or a name, and `12A` is not midnight
            Some("d-mmm" | "mmm-yy") => return text(),
            _ if is_time && !field.contains(':') => return text(),
            _ => {}
        }
        let own = if is_time || is_day {
            let column = Column { day_first: column.day_first || dotted.is_some(), ..column };
            datetime_from_serial(self.sys, n).and_then(|time| date_code(field, n, &time, column, self.region))
        } else {
            // no format shows more digits than a number keeps; General has them all in the file
            number_code(field, self.region).filter(|_| parsed.format.is_some() || field.bytes().filter(u8::is_ascii_digit).count() <= DIGITS)
        };
        let usual = parsed.format.unwrap_or("General");
        // as the file has it, or else another spelling of the same value
        let mut others = Vec::new();
        for code in own.map(Cow::Owned).into_iter().chain([Cow::Borrowed(usual)]) {
            let now = self.text(&value, &code);
            if now == field || now.to_lowercase() == field.to_lowercase() {
                return (value, Some(code).filter(|code| code != "General"));
            }
            others.push((code, now));
        }
        match others.into_iter().find(|(_, now)| typed(now).value == value) {
            Some((code, _)) => (value, Some(code).filter(|code| code != "General")),
            None => text(),
        }
    }
}
