//! Number format codes as ODF data styles.
//!
//! The code is parsed by `gridcraft_numfmt`, the engine that shows the cells, and written from
//! its sections in the shapes LibreOffice writes. A section becomes a `number-style`,
//! `currency-style`, `percentage-style`, `date-style`, `time-style` or `text-style`. The sections
//! the engine picks by a condition or by the sign of the value become volatile styles that the
//! main style maps to. A code this module cannot write is refused (`None`): the save reports it
//! and its cells keep their values, shown as General.

use craft_xml::{esc, esc_attr};
use gridcraft_core::region;
use gridcraft_numfmt::{Cond, CondOp, DatePart, FormatColor, NumberFormat, SecKind, Section, Tok};

/// The value type a cell with the format gets in the file, as LibreOffice writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ValueKind {
    Float,
    Percentage,
    /// Currency with its ISO code.
    Currency(&'static str),
    Date,
    Time,
    DateTime,
}

/// One ODF data style: its element, its extra attributes (with a leading space) and its content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Piece {
    pub(super) element: &'static str,
    pub(super) attrs: String,
    pub(super) inner: String,
}

/// A data style: its main piece, and the volatile pieces the main piece maps to, each with the
/// ODF condition (`value()>=0`) that selects it.
#[derive(Debug)]
pub(super) struct DataStyle {
    pub(super) kind: ValueKind,
    pub(super) main: Piece,
    pub(super) clauses: Vec<(String, Piece)>,
}

/// The condition that selects every number (ODF's largest value).
const ANY: &str = "value()<=1.7976931348623157E+308";
/// Most scaling commas a code may carry: each one divides by 1000.
const MAX_SCALE: u32 = 6;
/// Most digit placeholders a fraction denominator may show.
const MAX_DENOM_DIGITS: usize = 9;

/// The data style of `code`, or `None` when it cannot be written as one. `General` is not a data
/// style and is not passed here.
pub(super) fn translate(code: &str) -> Option<DataStyle> {
    let nf = NumberFormat::parse(code);
    let secs = nf.sections();
    if nf.is_general() || secs.iter().any(|s| s.invalid) {
        return None;
    }
    // Text in two sections is refused: a text value takes a different section in LibreOffice (the
    // first) and in the engine (the last), and a number under such a format is General in LibreOffice.
    if secs.iter().filter(|s| s.kind == SecKind::Text).count() > 1 {
        return None;
    }
    let plan = clauses(&nf, nf.text_section_index().is_some())?;
    // A text section is the main style; every number clause is then a map. Otherwise the last
    // clause is the main style and the others are maps.
    let (main_idx, maps) = match nf.text_section_index() {
        Some(t) => (t, plan),
        None => {
            let (last, rest) = plan.split_last()?;
            if rest.iter().any(|(c, _)| c.is_none()) {
                return None;
            }
            (last.1, rest.to_vec())
        }
    };
    let first = maps.first().map_or(main_idx, |m| m.1);
    let first_sec = secs.get(first)?;
    let kind = kind_of(first_sec, &section_piece(first_sec)?);
    let main_sec = secs.get(main_idx)?;
    // The text section is the main style whatever it holds: a fourth section with no `@` shows
    // only its literal text, so it is text, not a number section that would show General.
    let main = if nf.text_section_index().is_some() { text_section_piece(main_sec)? } else { section_piece(main_sec)? };
    let mut clauses = Vec::with_capacity(maps.len());
    for (cond, idx) in maps {
        clauses.push((ode_condition(cond), section_piece(secs.get(idx)?)?));
    }
    Some(DataStyle { kind, main, clauses })
}

/// The numeric clauses in the order the engine tests them: the condition and the section it
/// selects. `None` is the else: every value the clauses before it do not select. `text` says the
/// code has a text section, which takes no number: two conditions then need no else, but only when
/// they select every number (the engine shows the others as General, which a clause cannot).
fn clauses(nf: &NumberFormat, text: bool) -> Option<Vec<(Option<Cond>, usize)>> {
    let k = nf.number_section_count().min(3);
    let cond_at = |i: usize| if i < k { nf.sections().get(i).and_then(|s| s.cond) } else { None };
    let (c0, c1) = (cond_at(0), cond_at(1));
    if c0.is_none() && c1.is_none() {
        let cond = |op, value| Some(Cond { op, value });
        return Some(match k {
            0 => Vec::new(),
            1 => vec![(None, 0)],
            2 => vec![(cond(CondOp::Ge, 0.0), 0), (cond(CondOp::Lt, 0.0), 1)],
            _ => vec![(cond(CondOp::Gt, 0.0), 0), (cond(CondOp::Lt, 0.0), 1), (cond(CondOp::Eq, 0.0), 2)],
        });
    }
    match (c0, c1, k) {
        (Some(a), Some(b), 3) => Some(vec![(Some(a), 0), (Some(b), 1), (None, 2)]),
        (Some(a), Some(b), 2) if text && covers_every_number(&[a, b]) => Some(vec![(Some(a), 0), (Some(b), 1)]),
        (Some(a), None, 2 | 3) => Some(vec![(Some(a), 0), (None, 1)]),
        (None, Some(b), 2 | 3) => Some(vec![(Some(b), 1), (None, 0)]),
        _ => None,
    }
}

/// Whether some condition holds for every number. A condition changes its truth only at its own
/// value, so testing each value, each gap between two values and the two ends is enough. The
/// halves of a gap are taken apart so that the midpoint never overflows.
fn covers_every_number(conds: &[Cond]) -> bool {
    let mut at: Vec<f64> = conds.iter().map(|c| c.value).filter(|v| v.is_finite()).collect();
    at.sort_by(f64::total_cmp);
    at.dedup();
    let mut probes = at.clone();
    probes.extend(at.windows(2).map(|w| w[0] / 2.0 + w[1] / 2.0));
    probes.push(at.first().map_or(0.0, |v| v - 1.0));
    probes.push(at.last().map_or(0.0, |v| v + 1.0));
    probes.iter().all(|&p| conds.iter().any(|c| c.test(p)))
}

/// The ODF condition of a clause; `None` (the else) is every number.
fn ode_condition(cond: Option<Cond>) -> String {
    let Some(c) = cond else { return ANY.to_string() };
    let op = match c.op {
        CondOp::Eq => "=",
        CondOp::Ne => "<>",
        CondOp::Lt => "<",
        CondOp::Le => "<=",
        CondOp::Gt => ">",
        CondOp::Ge => ">=",
    };
    format!("value(){op}{}", threshold_text(c.value))
}

/// A threshold as the file writes it: its plain digits, or the exponent form when those are long.
/// A threshold of 1e300 has 301 digits as plain text, and a reader takes a code longer than 255
/// characters as General, so the long ones are written as `1E300` (a number the reader reads back).
fn threshold_text(v: f64) -> String {
    let plain = v.to_string();
    if plain.len() <= 20 { plain } else { format!("{v:E}") }
}

/// The style of one section. Its colour, when it names one, is the first child of the style.
fn section_piece(sec: &Section) -> Option<Piece> {
    let piece = match sec.kind {
        SecKind::Text => text_piece(sec),
        SecKind::Date => date_piece(sec),
        SecKind::Number | SecKind::General => number_piece(sec),
    }?;
    Some(colored(sec, piece))
}

/// A text section as the main style: its literal text and its `@`, whatever its kind.
fn text_section_piece(sec: &Section) -> Option<Piece> {
    Some(colored(sec, text_piece(sec)?))
}

/// The piece with the section's colour, when it names one, as the first child of the style.
fn colored(sec: &Section, mut piece: Piece) -> Piece {
    if let Some([r, g, b]) = sec.color.and_then(FormatColor::rgb) {
        piece.inner.insert_str(0, &format!("<style:text-properties fo:color=\"#{r:02x}{g:02x}{b:02x}\"/>"));
    }
    piece
}

/// The value type of a section, from its element and its currency symbol or its time fields.
fn kind_of(sec: &Section, piece: &Piece) -> ValueKind {
    match piece.element {
        "date-style" if has_time(sec) => ValueKind::DateTime,
        "date-style" => ValueKind::Date,
        "time-style" => ValueKind::Time,
        "percentage-style" => ValueKind::Percentage,
        "currency-style" => symbol_code(sec).map_or(ValueKind::Float, ValueKind::Currency),
        _ => ValueKind::Float,
    }
}

fn text_piece(sec: &Section) -> Option<Piece> {
    let mut inner = String::new();
    for t in &sec.toks {
        match t {
            Tok::At => inner.push_str("<number:text-content/>"),
            _ => inner.push_str(&literal_xml(t, false, false)?),
        }
    }
    Some(Piece { element: "text-style", attrs: String::new(), inner })
}

fn number_piece(sec: &Section) -> Option<Piece> {
    let has_symbol = sec.toks.iter().any(|t| matches!(t, Tok::Symbol { .. }));
    let symbol_style = sec.currency || has_symbol;
    if sec.has_at || sec.percent > 1 || sec.ampm || (sec.percent > 0 && symbol_style) {
        return None;
    }
    // General is the standard number: it takes no placeholder of its own.
    let general = sec.toks.iter().any(|t| matches!(t, Tok::General));
    if (general && sec.toks.iter().any(is_core)) || sec.toks.iter().any(|t| matches!(t, Tok::At | Tok::Date(_))) {
        return None;
    }
    // A fraction has no display factor in ODF, so the thousands of a trailing comma cannot scale it.
    if sec.fraction && sec.scale > 0 {
        return None;
    }
    // LibreOffice does not show a fraction or a scientific number inside a currency style (the
    // digits come out wrong). Such a section is a number style with its symbol as text: the
    // value and its display are the same, only the cell's value type is not currency.
    let currency = symbol_style && !(sec.fraction || sec.exp);
    let element = match (currency, sec.percent > 0) {
        (true, _) => "currency-style",
        (false, true) => "percentage-style",
        (false, false) => "number-style",
    };
    Some(Piece { element, attrs: String::new(), inner: number_xml(sec, currency)? })
}

/// Whether a token takes part in the number: a placeholder, the point, an exponent, a fraction bar
/// or a fixed denominator.
fn is_core(t: &Tok) -> bool {
    matches!(t, Tok::Digit(_) | Tok::Point | Tok::Exp { .. } | Tok::Slash | Tok::FixedDenom(_))
}

/// The content of a number section: the text before the number, the number, and the text after.
/// A section with no number is all text (its fill characters included).
fn number_xml(sec: &Section, currency: bool) -> Option<String> {
    let toks = &sec.toks;
    // A blank after a scientific number is plain text (see `literal_xml`).
    let plain = sec.exp;
    let outer = |t: &Tok| outer_xml(t, currency, plain);
    let Some(first) = toks.iter().position(is_core) else {
        return toks.iter().map(outer).collect();
    };
    let last = toks.iter().rposition(is_core)?;
    let mut out = String::new();
    for t in toks.get(..first)? {
        out.push_str(&outer(t)?);
    }
    out.push_str(&core_xml(sec, toks.get(first..=last)?)?);
    for t in toks.get(last + 1..)? {
        out.push_str(&outer(t)?);
    }
    Some(out)
}

/// A token outside the number: a fill character or a literal.
fn outer_xml(t: &Tok, currency: bool, plain: bool) -> Option<String> {
    match t {
        Tok::Fill(c) => Some(format!("<number:fill-character>{}</number:fill-character>", esc(&c.to_string()))),
        // A plain number element is the reader's General (see its `is_standard`).
        Tok::General => Some("<number:number number:min-integer-digits=\"1\"/>".to_string()),
        _ => literal_xml(t, currency, plain),
    }
}

/// A literal token as ODF text. In a currency section a symbol is a currency symbol. A blank is
/// its width character (`loext:blank-width-char`) so LibreOffice sizes it, except where that goes
/// wrong: a digit as the width character shows a stray quote, and a blank after a scientific number
/// (`plain`) drops the exponent's second digit. Those blanks are a plain space.
fn literal_xml(t: &Tok, currency: bool, plain: bool) -> Option<String> {
    Some(match t {
        Tok::Symbol { text, lcid } if currency => currency_symbol_xml(text, *lcid),
        Tok::Blank(c) if plain || c.is_ascii_digit() => "<number:text> </number:text>".to_string(),
        Tok::Blank(c) => format!("<number:text loext:blank-width-char=\"{}\"> </number:text>", esc_attr(&c.to_string())),
        Tok::Lit(_) | Tok::Symbol { .. } | Tok::Percent | Tok::Point | Tok::Comma | Tok::Slash => {
            let text = t.literal_text();
            if text.is_empty() { String::new() } else { format!("<number:text>{}</number:text>", esc(&text)) }
        }
        _ => return None,
    })
}

fn currency_symbol_xml(text: &str, lcid: Option<u32>) -> String {
    let region = lcid.and_then(|id| region::all().iter().copied().find(|r| u32::from(r.lcid) == id));
    let mut attrs = String::new();
    if let Some((lang, country)) = region.and_then(|r| r.tag.split_once('-')) {
        attrs = format!(" number:language=\"{}\" number:country=\"{}\"", esc_attr(lang), esc_attr(country));
    }
    format!("<number:currency-symbol{attrs}>{}</number:currency-symbol>", esc(text))
}

/// The core of a number: a fraction, a scientific number or a plain number with its digits.
fn core_xml(sec: &Section, core: &[Tok]) -> Option<String> {
    if sec.fraction {
        fraction_xml(core, sec.thousands)
    } else if sec.exp {
        scientific_xml(core)
    } else {
        digits_xml(sec, core)
    }
}

/// `#,##0.00`: the integer digits, the decimals, grouping and scaling. Literal text may sit among
/// the integer digits (it becomes embedded text); among the decimals it cannot be written.
fn digits_xml(sec: &Section, core: &[Tok]) -> Option<String> {
    let point = core.iter().position(|t| matches!(t, Tok::Point));
    let (int, dec): (&[Tok], &[Tok]) = match point {
        Some(p) => (core.get(..p)?, core.get(p + 1..)?),
        None => (core, &[]),
    };
    if dec.iter().any(|t| !matches!(t, Tok::Digit(_))) || !core.iter().any(|t| matches!(t, Tok::Digit(_))) {
        return None;
    }
    let (embedded, zeros, questions) = integer_xml(int)?;
    let dec_zeros = dec.iter().filter(|t| matches!(t, Tok::Digit('0'))).count();
    let dec_questions = dec.iter().filter(|t| matches!(t, Tok::Digit('?'))).count();
    let mut attrs = format!(
        " number:decimal-places=\"{}\" number:min-integer-digits=\"{}\" number:min-decimal-places=\"{dec_zeros}\"",
        dec.len(),
        zeros + questions
    );
    if sec.thousands {
        attrs.push_str(" number:grouping=\"true\"");
    }
    if sec.scale > 0 {
        attrs.push_str(&format!(" number:display-factor=\"{}\"", scale_factor(sec.scale)?));
    }
    if questions > 0 {
        attrs.push_str(&format!(" loext:max-blank-integer-digits=\"{questions}\""));
    }
    if dec_questions > 0 {
        attrs.push_str(&format!(" number:decimal-replacement=\" \" loext:max-blank-decimal-digits=\"{dec_questions}\""));
    }
    Some(if embedded.is_empty() { format!("<number:number{attrs}/>") } else { format!("<number:number{attrs}>{embedded}</number:number>") })
}

/// The integer part of a number: its embedded text, its zero and `?` placeholders. A `0` with an
/// optional `#` or `?` to its right (`0#`, `##0\-####`) is refused: ODF's minimum digit count
/// counts only the forced digits, so LibreOffice drops the forced zero that is left of the
/// optional digits (it shows `1` for `0#`, where the engine shows `01`).
fn integer_xml(int: &[Tok]) -> Option<(String, usize, usize)> {
    let places = int.iter().filter(|t| matches!(t, Tok::Digit(_))).count();
    let (mut seen, mut zeros, mut questions) = (0usize, 0usize, 0usize);
    let mut forced_before = false;
    let mut embedded = String::new();
    for t in int {
        match t {
            Tok::Digit(c) => {
                seen += 1;
                match c {
                    '0' => {
                        zeros += 1;
                        forced_before = true;
                    }
                    '?' => questions += 1,
                    _ => {}
                }
                if forced_before && *c != '0' {
                    return None;
                }
            }
            t if t.is_literal() => {
                let position = places.saturating_sub(seen);
                embedded.push_str(&format!("<number:embedded-text number:position=\"{position}\">{}</number:embedded-text>", esc(&t.literal_text())));
            }
            _ => return None,
        }
    }
    Some((embedded, zeros, questions))
}

/// `1000^scale`, for the scaling commas of a code.
fn scale_factor(scale: i32) -> Option<u64> {
    let s = u32::try_from(scale).ok().filter(|s| *s <= MAX_SCALE)?;
    1000u64.checked_pow(s)
}

/// `0.00E+00`: the mantissa, the exponent digits and the sign. The exponent interval is the
/// integer width when the integer part has several placeholders (`##0.0E+0`).
fn scientific_xml(core: &[Tok]) -> Option<String> {
    let e = core.iter().position(|t| matches!(t, Tok::Exp { .. }))?;
    // ODF writes only the upper-case `E`: a lower-case exponent is refused, not shown as `E`.
    if !matches!(core.get(e), Some(Tok::Exp { upper: true, .. })) {
        return None;
    }
    let plus = matches!(core.get(e), Some(Tok::Exp { plus: true, .. }));
    let mantissa = core.get(..e)?;
    let exponent = core.get(e + 1..)?;
    if exponent.is_empty() || exponent.iter().any(|t| !matches!(t, Tok::Digit(_))) {
        return None;
    }
    let point = mantissa.iter().position(|t| matches!(t, Tok::Point));
    let (int, dec): (&[Tok], &[Tok]) = match point {
        Some(p) => (mantissa.get(..p)?, mantissa.get(p + 1..)?),
        None => (mantissa, &[]),
    };
    if int.iter().chain(dec.iter()).any(|t| !matches!(t, Tok::Digit(_))) {
        return None;
    }
    // A point with no fraction digits (`0.E+00`) is refused: the reader of this crate writes such a
    // number without its point, so the read-back would show `1E+00` where the engine shows `1.E+00`.
    if point.is_some() && dec.is_empty() {
        return None;
    }
    let zeros = int.iter().filter(|t| matches!(t, Tok::Digit('0'))).count();
    let dec_zeros = dec.iter().filter(|t| matches!(t, Tok::Digit('0'))).count();
    let interval = if int.len() > 1 { int.len() } else { 1 };
    let forced = if plus { "true" } else { "false" };
    Some(format!(
        "<number:scientific-number number:decimal-places=\"{}\" number:min-integer-digits=\"{zeros}\" \
         number:min-decimal-places=\"{dec_zeros}\" number:min-exponent-digits=\"{}\" \
         number:exponent-interval=\"{interval}\" number:forced-exponent-sign=\"{forced}\"/>",
        dec.len(),
        exponent.len()
    ))
}

/// `# ?/?` and `?/8`: the whole part (when a space separates it), the numerator and the
/// denominator, which is either a fixed number or a run of placeholders. A grouped whole part
/// (`#,##0 ?/?`) carries the grouping on the fraction: LibreOffice reads it there only.
fn fraction_xml(core: &[Tok], thousands: bool) -> Option<String> {
    let s = core.iter().position(|t| matches!(t, Tok::Slash))?;
    let before = core.get(..s)?;
    let after = core.get(s + 1..)?;
    let start = before.iter().rposition(|t| !matches!(t, Tok::Digit(_))).map_or(0, |p| p + 1);
    let numerator = before.get(start..)?;
    if numerator.is_empty() {
        return None;
    }
    // A `0` placeholder in the numerator or the denominator is refused: ODF's digit counts do not
    // force it, and the reader of this crate (which keeps only `?` placeholders) would read `00/00`
    // back as `??/??`, showing another value. LibreOffice shows such a fraction only with the
    // extension attributes, which that reader does not read.
    if numerator.iter().chain(after).any(|t| matches!(t, Tok::Digit('0'))) {
        return None;
    }
    let whole = whole_part_attr(before.get(..start)?)?;
    let grouping = if thousands && !whole.is_empty() { " number:grouping=\"true\"" } else { "" };
    let denominator = denominator_attrs(after)?;
    let n = numerator.len();
    Some(format!("<number:fraction{whole}{grouping} number:min-numerator-digits=\"{n}\" number:max-numerator-digits=\"{n}\"{denominator}/>"))
}

/// The whole part of a fraction: its digits and the one space that separates them from the
/// numerator. Empty when there is none.
fn whole_part_attr(head: &[Tok]) -> Option<String> {
    match head.split_last() {
        None => Some(String::new()),
        Some((Tok::Lit(sep), digits)) if !digits.is_empty() && sep.chars().all(|c| c == ' ') && digits.iter().all(|t| matches!(t, Tok::Digit(_))) => {
            let zeros = digits.iter().filter(|t| matches!(t, Tok::Digit('0'))).count();
            Some(format!(" number:min-integer-digits=\"{zeros}\""))
        }
        _ => None,
    }
}

fn denominator_attrs(after: &[Tok]) -> Option<String> {
    match after {
        [Tok::FixedDenom(d)] => {
            let v: u32 = d.trim().parse().ok().filter(|v| *v > 0)?;
            Some(format!(" number:denominator-value=\"{v}\""))
        }
        digits if !digits.is_empty() && digits.len() <= MAX_DENOM_DIGITS && digits.iter().all(|t| matches!(t, Tok::Digit(_))) => {
            let n = digits.len();
            Some(format!(" number:min-denominator-digits=\"{n}\" number:max-denominator-value=\"{}\"", "9".repeat(n)))
        }
        _ => None,
    }
}

/// `yyyy-mm-dd hh:mm`, `[h]:mm:ss` and the like: date and time fields, with the elapsed
/// (`[h]`) flag on the style when the first time field is elapsed.
fn date_piece(sec: &Section) -> Option<Piece> {
    if sec.percent > 0 {
        return None;
    }
    let toks = &sec.toks;
    let mut inner = String::new();
    let mut time_fields: Vec<bool> = Vec::new();
    let mut i = 0;
    while let Some(t) = toks.get(i) {
        i += 1;
        match t {
            Tok::Date(part) => {
                let (xml, merged) = date_xml(*part, toks.get(i))?;
                if merged {
                    i += 1;
                }
                time_fields.extend(elapsed_flag(*part));
                inner.push_str(&xml);
            }
            // A symbol in a date or time style is plain text: LibreOffice reads a currency symbol
            // inside a date style as the name of a field (`[$€-407]yyyy` shows `€YYYY`).
            _ => inner.push_str(&literal_xml(t, false, false)?),
        }
    }
    let (element, attrs) = if sec.needs_date {
        if time_fields.iter().any(|e| *e) {
            return None;
        }
        ("date-style", String::new())
    } else {
        match time_fields.split_first() {
            Some((first, rest)) if *first && rest.iter().all(|e| !*e) => ("time-style", " number:truncate-on-overflow=\"false\"".to_string()),
            _ if time_fields.iter().any(|e| *e) => return None,
            _ => ("time-style", String::new()),
        }
    };
    Some(Piece { element, attrs, inner })
}

/// Whether a time field is elapsed (`[h]`); `None` for the other parts.
fn elapsed_flag(part: DatePart) -> Option<bool> {
    match part {
        DatePart::Hour(_) | DatePart::Minute(_) | DatePart::Second(_) => Some(false),
        DatePart::ElapsedH(_) | DatePart::ElapsedM(_) | DatePart::ElapsedS(_) => Some(true),
        _ => None,
    }
}

/// The ODF element of one date or time field. `merged` is true when the next token (the
/// fraction of a second) is written as part of this field.
fn date_xml(part: DatePart, next: Option<&Tok>) -> Option<(String, bool)> {
    let xml = match part {
        DatePart::Year(n) => (format!("<number:year{}/>", if n > 2 { " number:style=\"long\"" } else { "" }), false),
        DatePart::Month(n) => (month_xml(n)?, false),
        DatePart::Day(n) => (day_xml(n)?, false),
        DatePart::Hour(n) | DatePart::ElapsedH(n) => (format!("<number:hours{}/>", long(n)), false),
        DatePart::Minute(n) | DatePart::ElapsedM(n) => (format!("<number:minutes{}/>", long(n)), false),
        DatePart::Second(n) | DatePart::ElapsedS(n) => match next {
            Some(Tok::Date(DatePart::SubSec(d))) => (format!("<number:seconds{} number:decimal-places=\"{d}\"/>", long(n)), true),
            _ => (format!("<number:seconds{}/>", long(n)), false),
        },
        DatePart::AmPm => ("<number:am-pm/>".to_string(), false),
        DatePart::SubSec(_) | DatePart::AP(..) => return None,
    };
    Some(xml)
}

/// The `style="long"` attribute of a field written with two or more letters.
fn long(n: u8) -> &'static str {
    if n > 1 { " number:style=\"long\"" } else { "" }
}

fn month_xml(n: u8) -> Option<String> {
    Some(match n {
        1 => "<number:month/>".into(),
        2 => "<number:month number:style=\"long\"/>".into(),
        3 => "<number:month number:textual=\"true\"/>".into(),
        4 => "<number:month number:style=\"long\" number:textual=\"true\"/>".into(),
        _ => return None,
    })
}

/// `d` and `dd` are the day; `ddd` and `dddd` are the weekday.
fn day_xml(n: u8) -> Option<String> {
    Some(match n {
        1 => "<number:day/>".into(),
        2 => "<number:day number:style=\"long\"/>".into(),
        3 => "<number:day-of-week/>".into(),
        4 => "<number:day-of-week number:style=\"long\"/>".into(),
        _ => return None,
    })
}

fn has_time(sec: &Section) -> bool {
    sec.toks.iter().any(|t| matches!(t, Tok::Date(p) if elapsed_flag(*p).is_some() || *p == DatePart::AmPm))
}

/// The ISO code of the first currency symbol the section names, when the code is known.
fn symbol_code(sec: &Section) -> Option<&'static str> {
    sec.toks.iter().find_map(|t| match t {
        Tok::Symbol { text, lcid } => iso_code(text, *lcid),
        _ => None,
    })
}

fn iso_code(text: &str, lcid: Option<u32>) -> Option<&'static str> {
    match (text, lcid) {
        ("€", _) => Some("EUR"),
        ("£", _) => Some("GBP"),
        ("$", Some(0x409)) => Some("USD"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conditions(d: &DataStyle) -> Vec<&str> {
        d.clauses.iter().map(|c| c.0.as_str()).collect()
    }

    #[test]
    fn a_number_is_a_number_style_with_its_decimals_and_grouping() {
        let d = translate("#,##0.00").expect("written");
        assert_eq!((d.main.element, d.kind), ("number-style", ValueKind::Float));
        assert!(d.main.inner.contains("number:decimal-places=\"2\"") && d.main.inner.contains("number:grouping=\"true\""));
        assert!(d.clauses.is_empty());
    }

    #[test]
    fn two_sections_map_the_positive_numbers_and_the_negative_is_the_main() {
        let d = translate("#,##0;[Red]-#,##0").expect("written");
        assert_eq!(conditions(&d), ["value()>=0"]);
        assert!(d.main.inner.starts_with("<style:text-properties fo:color=\"#ff0000\"/>"));
    }

    #[test]
    fn three_sections_map_the_positive_and_the_negative_and_the_zero_is_the_main() {
        let d = translate("0;-0;\"zero\"").expect("written");
        assert_eq!(conditions(&d), ["value()>0", "value()<0"]);
    }

    #[test]
    fn a_text_section_is_the_main_style_and_the_numbers_map_explicitly() {
        let d = translate("0;-0;\"zero\";@").expect("written");
        assert_eq!(d.main.element, "text-style");
        assert!(d.main.inner.contains("<number:text-content/>"));
        assert_eq!(conditions(&d), ["value()>0", "value()<0", "value()=0"]);
    }

    #[test]
    fn conditions_select_their_sections_and_the_else_is_the_main() {
        let d = translate("[>=1000]#,##0,\"K\";[<0]0.00;0").expect("written");
        assert_eq!(conditions(&d), ["value()>=1000", "value()<0"]);
        assert!(d.main.inner.contains("<number:number"));
    }

    #[test]
    fn dates_and_times_have_their_own_kinds_and_elapsed_time_is_not_truncated() {
        assert_eq!(translate("yyyy-mm-dd").expect("written").kind, ValueKind::Date);
        assert_eq!(translate("hh:mm:ss").expect("written").kind, ValueKind::Time);
        assert_eq!(translate("yyyy-mm-dd hh:mm").expect("written").kind, ValueKind::DateTime);
        assert!(translate("[h]:mm").expect("written").main.attrs.contains("truncate-on-overflow=\"false\""));
    }

    #[test]
    fn a_currency_symbol_names_its_iso_code() {
        assert_eq!(translate("[$€-407]#,##0.00").expect("written").kind, ValueKind::Currency("EUR"));
        assert_eq!(translate("[$$-409]#,##0.00").expect("written").kind, ValueKind::Currency("USD"));
        assert_eq!(translate("[$₩-412]#,##0").expect("written").kind, ValueKind::Float);
    }

    #[test]
    fn a_code_that_no_data_style_can_express_is_refused() {
        for code in ["[>100]0", "[>1]0;[>2]0", "0%%", "#,##0,,,,,,,,", "0.00e+00", "0.E+00", "#.E+00"] {
            assert!(translate(code).is_none(), "{code} should be refused");
        }
    }

    #[test]
    fn a_symbol_in_a_date_is_text_because_a_currency_symbol_in_a_date_style_shows_field_names() {
        for code in ["[$€-407]yyyy-mm-dd", "[$$-409]mmm d, yyyy", "[$€-407]hh:mm", "[$£-809]dd/mm/yyyy;@"] {
            let d = translate(code).expect("written");
            assert!(!d.main.element.is_empty(), "{code}");
            assert!(!d.main.inner.contains("currency-symbol") && !d.clauses.iter().any(|c| c.1.inner.contains("currency-symbol")), "{code}");
        }
        assert!(translate("[$€-407]yyyy-mm-dd").expect("written").main.inner.contains("<number:text>€</number:text>"));
    }

    #[test]
    fn a_currency_with_a_fraction_or_a_scientific_part_is_a_number_style_with_its_symbol_as_text() {
        for code in ["[$€-407]# ?/?", "[$$-409]# ?/?", "[$€-407]0.00E+00", "[$€-407]0 ?/2"] {
            let d = translate(code).expect("written");
            assert_eq!((d.main.element, d.kind), ("number-style", ValueKind::Float), "{code}");
            assert!(!d.main.inner.contains("currency-symbol"), "{code}");
        }
        assert!(translate("[$€-407]# ?/?").expect("written").main.inner.contains("<number:text>€</number:text>"));
        assert_eq!(translate("[$€-407]#,##0.00").expect("written").main.element, "currency-style");
    }

    #[test]
    fn a_grouped_fraction_carries_its_grouping_on_the_fraction() {
        let grouped = translate("#,##0 ?/?").expect("written");
        assert!(grouped.main.inner.contains("<number:fraction") && grouped.main.inner.contains("number:grouping=\"true\""));
        let plain = translate("# ?/?").expect("written");
        assert!(!plain.main.inner.contains("grouping"));
    }

    #[test]
    fn a_forced_zero_before_an_optional_digit_is_refused_as_libreoffice_loses_it() {
        for code in ["0#", "00#", "0##", "0\\-#", "##0\\-####", "0\\-0#", "0#.0"] {
            assert!(translate(code).is_none(), "{code} should be refused");
        }
        for code in ["#0", "000\\-0000", "#\\-0", "0\\-0", "0.0#", "# ##0"] {
            assert!(translate(code).is_some(), "{code} should be written");
        }
    }

    #[test]
    fn a_conditional_section_before_a_text_section_maps_the_numbers_it_selects() {
        let d = translate("[>=100]0;[<100]0.0;@").expect("written");
        assert_eq!(d.main.element, "text-style");
        assert_eq!(conditions(&d), ["value()>=100", "value()<100"]);
        assert!(translate("[>100]0;[<-100]0.0;@").is_none(), "numbers between -100 and 100 have no section");
    }

    #[test]
    fn a_fourth_section_with_no_at_is_the_main_text_style_and_the_numbers_map() {
        for code in ["0;-0;0;", "0;;;", "#,##0;(#,##0);\"-\";", "0;0;;"] {
            let d = translate(code).expect("written");
            assert_eq!(d.main.element, "text-style", "{code}");
            assert!(!d.main.inner.contains("number:number") && !d.main.inner.contains("text-content"), "{code}");
            assert_eq!(d.clauses.len(), 3, "{code}");
        }
        assert_eq!(translate("0;-0;0;\"lit\"").expect("written").main.inner, "<number:text>lit</number:text>");
    }

    #[test]
    fn a_long_threshold_is_written_in_exponent_form_that_the_reader_takes() {
        let d = translate("[>1e300]0.0;0").expect("written");
        assert_eq!(conditions(&d), ["value()>1E300"]);
        let d = translate("[>=1e308]0;0").expect("written");
        assert_eq!(conditions(&d), ["value()>=1E308"]);
        assert_eq!(threshold_text(1000.0), "1000", "a short threshold keeps its plain digits");
        assert_eq!(threshold_text(-0.5), "-0.5");
    }

    #[test]
    fn text_in_two_sections_and_a_point_without_fraction_digits_are_refused() {
        for code in ["\"x\"@;\"neg\"@", "@;\"neg\"@", "0.E+00", "#.E+00"] {
            assert!(translate(code).is_none(), "{code} should be refused");
        }
        for code in ["\"Total: \"@", "0;-0;\"zero\";@", "#.##E+00"] {
            assert!(translate(code).is_some(), "{code} should be written");
        }
    }

    #[test]
    fn a_fraction_with_a_scaling_comma_or_a_zero_placeholder_is_refused() {
        for code in ["# ?/?,", "#,##0 ?/?,,", "00/00", "# 00/00", "0 00/00", "# ??/100,"] {
            assert!(translate(code).is_none(), "{code} should be refused");
        }
        assert!(translate("0 ?/2").is_some(), "a zero whole part is not a numerator placeholder");
    }

    #[test]
    fn a_blank_after_a_scientific_number_or_a_digit_is_a_plain_space() {
        for code in ["0.00E+00_)", "0.00E+00_)_)", "0.0E+00_-"] {
            let d = translate(code).expect("written");
            assert!(d.main.inner.contains("<number:text> </number:text>") && !d.main.inner.contains("blank-width-char"), "{code}");
        }
        let d = translate("0_0").expect("written");
        assert!(d.main.inner.contains("<number:text> </number:text>") && !d.main.inner.contains("blank-width-char"));
        assert!(translate("#,##0_)").expect("written").main.inner.contains("blank-width-char=\")\""), "a symbol blank keeps its width");
    }
}
