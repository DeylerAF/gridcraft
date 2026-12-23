//! Number format codes as ODF data styles. The subset written: one section of digit placeholders
//! (with grouping and decimals), percent, a currency symbol, literal text, text placeholders, and
//! date and time fields. A format with several sections, colours, conditions, fractions, scientific
//! notation or fill characters is not translated; its cells keep their values and the save says so.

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

/// A data style: the ODF element (`number-style`, `date-style`, …) and its content.
pub(super) struct DataStyle {
    pub(super) kind: ValueKind,
    pub(super) element: &'static str,
    pub(super) inner: String,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    /// `0`, `#` or `?`.
    Digit(char),
    Point,
    Comma,
    Percent,
    /// Literal text, already unescaped.
    Lit(String),
    /// A run of one date or time letter (lower case) and its length.
    Field(char, usize),
    AmPm,
    /// `[$symbol-lcid]`: the symbol and the ISO code it stands for, when it is known.
    Currency(String, Option<&'static str>),
    Text,
}

/// The data style of `code`, or `None` when this subset does not translate it. `General` is not
/// a data style at all and is not passed here.
pub(super) fn translate(code: &str) -> Option<DataStyle> {
    let tokens = tokenize(code)?;
    let has_date = tokens.iter().enumerate().any(|(i, t)| matches!(t, Tok::Field(c, _) if is_date_letter(*c, &tokens, i)));
    let has_time = tokens.iter().enumerate().any(|(i, t)| matches!(t, Tok::Field(c, _) if is_time_letter(*c, &tokens, i)));
    let in_field = fraction_tokens(&tokens);
    let has_digits = tokens.iter().enumerate().any(|(i, t)| matches!(t, Tok::Digit(_)) && !in_field[i]);
    let has_percent = tokens.contains(&Tok::Percent);
    let has_symbol = tokens.iter().any(|t| matches!(t, Tok::Currency(..)));
    let symbol_code = tokens.iter().find_map(|t| match t {
        Tok::Currency(_, Some(code)) => Some(*code),
        _ => None,
    });
    let has_text = tokens.contains(&Tok::Text);
    let dates = has_date || has_time;
    // Digits and dates do not mix, a percent is a number, and a text format has no digits.
    if dates && (has_digits || has_percent || has_symbol || has_text) {
        return None;
    }
    if has_text && (has_digits || has_percent || has_symbol) {
        return None;
    }
    if !dates && !has_digits && !has_text {
        return None;
    }
    // A text format has no decimal point or comma to place; a number's marks must sit in its digits.
    if has_text && tokens.iter().any(|t| matches!(t, Tok::Point | Tok::Comma)) {
        return None;
    }
    if !dates && !has_text && !digit_run_is_plain(&tokens, &in_field) {
        return None;
    }
    if has_percent && has_symbol {
        return None;
    }
    let (kind, element) = if has_text {
        (ValueKind::Float, "text-style")
    } else if dates {
        let kind = match (has_date, has_time) {
            (true, true) => ValueKind::DateTime,
            (true, false) => ValueKind::Date,
            _ => ValueKind::Time,
        };
        (kind, if has_date { "date-style" } else { "time-style" })
    } else if has_percent {
        (ValueKind::Percentage, "percentage-style")
    } else if has_symbol {
        (symbol_code.map_or(ValueKind::Float, ValueKind::Currency), "currency-style")
    } else {
        (ValueKind::Float, "number-style")
    };
    let inner = match element {
        "date-style" | "time-style" => date_pieces(&tokens),
        "text-style" => pieces(&tokens, "")?,
        _ => pieces(&tokens, &number_element(&tokens)?)?,
    };
    Some(DataStyle { kind, element, inner })
}

/// Splits the code into tokens. A format with several sections (`;`), a colour, a condition, a
/// fill character or an exponent is refused.
fn tokenize(code: &str) -> Option<Vec<Tok>> {
    let chars: Vec<char> = code.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        i += 1;
        match c {
            '"' => {
                let close = chars[i..].iter().position(|&x| x == '"')?;
                out.push(Tok::Lit(chars[i..i + close].iter().collect()));
                i += close + 1;
            }
            '\\' | '_' => {
                let next = *chars.get(i)?;
                i += 1;
                out.push(Tok::Lit(if c == '_' { " ".into() } else { next.to_string() }));
            }
            '[' => {
                let close = chars[i..].iter().position(|&x| x == ']')?;
                let body: String = chars[i..i + close].iter().collect();
                i += close + 1;
                out.push(currency(&body)?);
            }
            '0' | '#' | '?' => out.push(Tok::Digit(c)),
            '.' => out.push(Tok::Point),
            ',' => out.push(Tok::Comma),
            '%' => out.push(Tok::Percent),
            '@' => out.push(Tok::Text),
            ';' | '*' | '/' => return None,
            'E' | 'e' if matches!(chars.get(i), Some('+' | '-')) => return None,
            'A' | 'a' if matches_ci(&chars, i - 1, "AM/PM") => {
                i += 4;
                out.push(Tok::AmPm);
            }
            'A' | 'a' if matches_ci(&chars, i - 1, "A/P") => {
                i += 2;
                out.push(Tok::AmPm);
            }
            'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' => {
                let letter = c.to_ascii_lowercase();
                let run = 1 + chars[i..].iter().take_while(|&&x| x.to_ascii_lowercase() == letter).count();
                i += run - 1;
                out.push(Tok::Field(letter, run));
            }
            c => out.push(Tok::Lit(c.to_string())),
        }
    }
    Some(out)
}

/// Whether the digits of a numeric format form one run: no text between them, at most one decimal
/// point, and no point or comma outside the run. A trailing comma scales the value by a thousand
/// and a lone point is text, so neither is written: the file could not show them.
fn digit_run_is_plain(tokens: &[Tok], in_field: &[bool]) -> bool {
    let digits: Vec<usize> = tokens.iter().enumerate().filter(|(i, t)| matches!(t, Tok::Digit(_)) && !in_field[*i]).map(|(i, _)| i).collect();
    let (Some(&first), Some(&last)) = (digits.first(), digits.last()) else {
        return true;
    };
    let inside = &tokens[first..=last];
    let all_numeric = inside.iter().all(|t| matches!(t, Tok::Digit(_) | Tok::Point | Tok::Comma));
    let points = inside.iter().filter(|t| matches!(t, Tok::Point)).count();
    let outside_marks = tokens[..first].iter().chain(&tokens[last + 1..]).any(|t| matches!(t, Tok::Point | Tok::Comma));
    all_numeric && points <= 1 && !outside_marks
}

/// Whether `chars` has `word` (ASCII, any case) at `at`.
fn matches_ci(chars: &[char], at: usize, word: &str) -> bool {
    word.chars().enumerate().all(|(k, w)| chars.get(at + k).is_some_and(|c| c.eq_ignore_ascii_case(&w)))
}

/// `[$€-407]` is a currency symbol; other brackets (colours, conditions, elapsed time) are not
/// translated.
fn currency(body: &str) -> Option<Tok> {
    let rest = body.strip_prefix('$')?;
    let (symbol, lcid) = rest.split_once('-').unwrap_or((rest, ""));
    let code = match (symbol, lcid) {
        ("€", _) => Some("EUR"),
        ("£", _) => Some("GBP"),
        ("$", "409") => Some("USD"),
        _ => None,
    };
    Some(Tok::Currency(symbol.to_string(), code))
}

/// `m` is minutes after an hour field and before a second field; any other run is a month. A
/// letter is a date letter when it is not a minute, and so on for the time letters.
fn is_date_letter(c: char, tokens: &[Tok], i: usize) -> bool {
    match c {
        'y' | 'd' => true,
        'm' => !is_minute(tokens, i),
        _ => false,
    }
}

fn is_time_letter(c: char, tokens: &[Tok], i: usize) -> bool {
    match c {
        'h' | 's' => true,
        'm' => is_minute(tokens, i),
        _ => false,
    }
}

fn is_minute(tokens: &[Tok], i: usize) -> bool {
    let before = tokens[..i].iter().rev().find(|t| !matches!(t, Tok::Lit(_)));
    let after = tokens[i + 1..].iter().find(|t| !matches!(t, Tok::Lit(_)));
    matches!(before, Some(Tok::Field('h', _))) || matches!(after, Some(Tok::Field('s', _)))
}

/// The number element of a numeric format: its digits, decimals and grouping.
fn number_element(tokens: &[Tok]) -> Option<String> {
    let first = tokens.iter().position(|t| matches!(t, Tok::Digit(_)))?;
    let last = tokens.iter().rposition(|t| matches!(t, Tok::Digit(_)))?;
    let int_zeros = tokens[first..].iter().take_while(|t| !matches!(t, Tok::Point)).filter(|t| matches!(t, Tok::Digit('0'))).count();
    let after_point = tokens.iter().skip_while(|t| !matches!(t, Tok::Point)).skip(1);
    let decimals: Vec<&Tok> = after_point.take_while(|t| matches!(t, Tok::Digit(_))).collect();
    let min_decimals = decimals.iter().filter(|t| matches!(t, Tok::Digit('0'))).count();
    // Grouping is a comma between two digit placeholders.
    let grouping = tokens[first..=last].contains(&Tok::Comma);
    let decimal_places = decimals.len();
    Some(format!(
        "<number:number number:decimal-places=\"{decimal_places}\" number:min-decimal-places=\"{min_decimals}\" number:min-integer-digits=\"{}\"{}/>",
        int_zeros,
        if grouping { " number:grouping=\"true\"" } else { "" }
    ))
}

/// The content of a numeric, percent, currency or text format: the number element at the place of
/// the first digit, literal text and symbols in order.
fn pieces(tokens: &[Tok], number: &str) -> Option<String> {
    let mut out = String::new();
    let mut placed = false;
    let mut skip_to = 0usize;
    for (i, t) in tokens.iter().enumerate() {
        if i < skip_to {
            continue;
        }
        match t {
            Tok::Digit(_) | Tok::Point | Tok::Comma => {
                if !placed && matches!(t, Tok::Digit(_)) {
                    out.push_str(number);
                    placed = true;
                }
            }
            Tok::Percent => out.push_str(&text_piece("%")),
            Tok::Lit(s) => out.push_str(&text_piece(s)),
            Tok::Currency(symbol, _) => out.push_str(&format!("<number:currency-symbol>{}</number:currency-symbol>", craft_xml::esc(symbol))),
            Tok::Text => out.push_str("<number:text-content/>"),
            Tok::Field(..) | Tok::AmPm => return None,
        }
        skip_to = i + 1;
    }
    // A number element must follow the digits in the place they occupy: the element is written
    // once, at the first digit, and the tail after the last digit keeps its literal text.
    Some(out)
}

fn text_piece(s: &str) -> String {
    format!("<number:text>{}</number:text>", craft_xml::esc(s))
}

/// The content of a date or time format.
fn date_pieces(tokens: &[Tok]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i] {
            Tok::Field(c, n) => {
                let minute = *c == 'm' && is_minute(tokens, i);
                let long = if *n >= 2 { "long" } else { "short" };
                let decimals = fraction_digits(tokens, i);
                let piece = match c {
                    'y' => format!("<number:year number:style=\"{}\"/>", if *n >= 3 { "long" } else { "short" }),
                    'm' if minute => format!("<number:minutes number:style=\"{long}\"/>"),
                    'm' if *n >= 3 => format!("<number:month number:textual=\"true\" number:style=\"{}\"/>", if *n >= 4 { "long" } else { "short" }),
                    'm' => format!("<number:month number:style=\"{long}\"/>"),
                    'd' if *n >= 3 => format!("<number:day-of-week number:style=\"{}\"/>", if *n >= 4 { "long" } else { "short" }),
                    'd' => format!("<number:day number:style=\"{long}\"/>"),
                    'h' => format!("<number:hours number:style=\"{long}\"/>"),
                    _ => match decimals {
                        Some(k) => {
                            i += 2 + k;
                            out.push_str(&format!("<number:seconds number:style=\"{long}\" number:decimal-places=\"{k}\"/>"));
                            continue;
                        }
                        None => format!("<number:seconds number:style=\"{long}\"/>"),
                    },
                };
                out.push_str(&piece);
                i += 1;
            }
            Tok::AmPm => {
                out.push_str("<number:am-pm/>");
                i += 1;
            }
            Tok::Lit(s) => {
                out.push_str(&text_piece(s));
                i += 1;
            }
            // The separators of `dd.mm.yyyy` and `mmm d, yyyy` are text; a seconds fraction was
            // taken with its seconds above.
            Tok::Point => {
                out.push_str(&text_piece("."));
                i += 1;
            }
            Tok::Comma => {
                out.push_str(&text_piece(","));
                i += 1;
            }
            // Digits, percent, symbols and text are refused in a date format.
            _ => i += 1,
        }
    }
    out
}

/// The tokens of a fraction of seconds (`ss.000`), which belong to the seconds field and are not
/// digits of a number.
fn fraction_tokens(tokens: &[Tok]) -> Vec<bool> {
    let mut marked = vec![false; tokens.len()];
    for (i, t) in tokens.iter().enumerate() {
        if let (Tok::Field('s', _), Some(k)) = (t, fraction_digits(tokens, i)) {
            for m in marked.iter_mut().skip(i + 1).take(k + 2) {
                *m = true;
            }
        }
    }
    marked
}

/// The number of fraction digits a seconds field has (`ss.000`: 3), when it has any.
fn fraction_digits(tokens: &[Tok], i: usize) -> Option<usize> {
    if !matches!(tokens.get(i + 1), Some(Tok::Point)) {
        return None;
    }
    let k = tokens[i + 2..].iter().take_while(|t| matches!(t, Tok::Digit('0' | '#' | '?'))).count();
    (k > 0).then_some(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_money_format_becomes_a_number_style_with_grouping_and_decimals() {
        let d = translate("#,##0.00").expect("translated");
        assert_eq!((d.kind, d.element), (ValueKind::Float, "number-style"));
        assert_eq!(
            d.inner,
            "<number:number number:decimal-places=\"2\" number:min-decimal-places=\"2\" number:min-integer-digits=\"1\" number:grouping=\"true\"/>"
        );
    }

    #[test]
    fn percent_and_currency_get_their_value_types() {
        let p = translate("0%").expect("translated");
        assert_eq!((p.kind, p.element), (ValueKind::Percentage, "percentage-style"));
        assert!(p.inner.ends_with("<number:text>%</number:text>"));
        let c = translate("[$€-407] #,##0.00").expect("translated");
        assert_eq!(c.kind, ValueKind::Currency("EUR"));
        assert_eq!(c.element, "currency-style");
    }

    #[test]
    fn dates_and_times_are_fields_and_minutes_follow_hours() {
        let d = translate("yyyy-mm-dd").expect("translated");
        assert_eq!((d.kind, d.element), (ValueKind::Date, "date-style"));
        assert!(d.inner.contains("<number:year number:style=\"long\"/>") && d.inner.contains("<number:day number:style=\"long\"/>"));
        let t = translate("hh:mm:ss.000").expect("translated");
        assert_eq!(t.kind, ValueKind::Time);
        assert!(t.inner.contains("<number:minutes number:style=\"long\"/>"));
        assert!(t.inner.contains("number:decimal-places=\"3\""));
        assert_eq!(translate("yyyy-mm-dd hh:mm").expect("translated").kind, ValueKind::DateTime);
    }

    #[test]
    fn dotted_and_comma_dates_keep_their_separators() {
        let d = translate("dd.mm.yyyy").expect("translated");
        assert_eq!(d.inner.matches("<number:text>.</number:text>").count(), 2);
        let m = translate("mmm d, yyyy").expect("translated");
        assert!(m.inner.contains("<number:text>,</number:text>"));
    }

    #[test]
    fn what_the_subset_does_not_hold_is_refused() {
        // Several sections, colours, scaling, a lone point, text between digits, two points.
        for code in ["0.00;-0.00", "[Red]0", "[>100]0", "0.0E+00", "# ?/?", "0*-", "", "\"a\"", "#,##0,", "0.", ".00", "0 0", "0.0.0", "@."] {
            assert!(translate(code).is_none(), "{code:?} must not translate");
        }
    }
}
