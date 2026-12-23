//! Tokens of an OpenFormula body (`SUM([.A1:.B3];2)`). Spaces are not tokens: OpenFormula has no
//! space operator, its intersection is `!`.

use gridcraft_core::CellError;

/// One token of a formula body.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Tok {
    Number(f64),
    /// A string literal, with its `""` escapes undone.
    Text(String),
    /// The text between `[` and `]`: a reference as the file writes it.
    Ref(String),
    /// A function or defined name, with any prefix (`COM.MICROSOFT.CONCAT`, `TRUE`).
    Name(String),
    Error(CellError),
    Open,
    Close,
    OpenBrace,
    CloseBrace,
    /// `;` separates arguments, and the columns of an inline array.
    Semi,
    /// `|` separates the rows of an inline array.
    Bar,
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Amp,
    Percent,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    /// `!`: intersection.
    Bang,
    /// `~`: union.
    Tilde,
    /// `:` between two references, outside brackets: the range of two parts (`[.A1]:[.B2]`).
    Colon,
    /// `@`: implicit intersection.
    At,
}

/// The characters an error literal is made of (`#DIV/0!`, `#N/A`, `#NAME?`).
fn is_error_char(c: char) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, '#' | '/' | '!' | '?' | '_')
}

/// Splits `src` into tokens. `None` for anything OpenFormula does not spell: an unbalanced
/// string or bracket, a comma, a colon outside brackets, an error literal that is not one.
pub(super) fn tokenize(src: &str) -> Option<Vec<Tok>> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let next = chars.get(i + 1).copied();
        let (tok, used) = match c {
            c if c.is_whitespace() => (None, 1),
            '"' => {
                let (text, used) = string_at(&chars, i)?;
                (Some(Tok::Text(text)), used)
            }
            '[' => {
                let (body, used) = bracket_at(&chars, i)?;
                (Some(Tok::Ref(body)), used)
            }
            '#' => {
                let run: String = chars[i..].iter().take_while(|c| is_error_char(**c)).collect();
                let error = CellError::parse(&run)?;
                (Some(Tok::Error(error)), run.chars().count())
            }
            '0'..='9' => number_at(&chars, i)?,
            '.' if next.is_some_and(|d| d.is_ascii_digit()) => number_at(&chars, i)?,
            c if c.is_alphabetic() || c == '_' => {
                let name: String = chars[i..].iter().take_while(|c| c.is_alphanumeric() || matches!(c, '.' | '_')).collect();
                let used = name.chars().count();
                (Some(Tok::Name(name)), used)
            }
            '(' => (Some(Tok::Open), 1),
            ')' => (Some(Tok::Close), 1),
            '{' => (Some(Tok::OpenBrace), 1),
            '}' => (Some(Tok::CloseBrace), 1),
            ';' => (Some(Tok::Semi), 1),
            '|' => (Some(Tok::Bar), 1),
            '+' => (Some(Tok::Plus), 1),
            '-' => (Some(Tok::Minus), 1),
            '*' => (Some(Tok::Star), 1),
            '/' => (Some(Tok::Slash), 1),
            '^' => (Some(Tok::Caret), 1),
            '&' => (Some(Tok::Amp), 1),
            '%' => (Some(Tok::Percent), 1),
            '=' => (Some(Tok::Eq), 1),
            '<' if next == Some('>') => (Some(Tok::Ne), 2),
            '<' if next == Some('=') => (Some(Tok::Le), 2),
            '<' => (Some(Tok::Lt), 1),
            '>' if next == Some('=') => (Some(Tok::Ge), 2),
            '>' => (Some(Tok::Gt), 1),
            '!' => (Some(Tok::Bang), 1),
            '~' => (Some(Tok::Tilde), 1),
            ':' => (Some(Tok::Colon), 1),
            '@' => (Some(Tok::At), 1),
            _ => return None,
        };
        out.extend(tok);
        i += used.max(1);
    }
    Some(out)
}

/// A string literal from the quote at `start`: the text and the characters it used.
fn string_at(chars: &[char], start: usize) -> Option<(String, usize)> {
    let mut text = String::new();
    let mut i = start + 1;
    while let Some(&c) = chars.get(i) {
        if c == '"' {
            if chars.get(i + 1) == Some(&'"') {
                text.push('"');
                i += 2;
                continue;
            }
            return Some((text, i + 1 - start));
        }
        text.push(c);
        i += 1;
    }
    None
}

/// The text inside the brackets at `start`. A `]` inside a quoted sheet name does not end it.
fn bracket_at(chars: &[char], start: usize) -> Option<(String, usize)> {
    let mut body = String::new();
    let mut quoted = false;
    let mut i = start + 1;
    while let Some(&c) = chars.get(i) {
        match c {
            '\'' => quoted = !quoted,
            ']' if !quoted => return Some((body, i + 1 - start)),
            _ => {}
        }
        body.push(c);
        i += 1;
    }
    None
}

/// A number at `start` (`12`, `.5`, `1.5E+3`), with the characters it used.
fn number_at(chars: &[char], start: usize) -> Option<(Option<Tok>, usize)> {
    let mut text = String::new();
    let mut i = start;
    let mut seen_dot = false;
    let mut seen_exp = false;
    while let Some(&c) = chars.get(i) {
        let ok = match c {
            '0'..='9' => true,
            '.' if !seen_dot && !seen_exp => {
                seen_dot = true;
                true
            }
            'E' | 'e' if !seen_exp && !text.is_empty() => {
                seen_exp = true;
                text.push('e');
                i += 1;
                if matches!(chars.get(i), Some('+' | '-')) {
                    text.push(chars[i]);
                    i += 1;
                }
                continue;
            }
            _ => false,
        };
        if !ok {
            break;
        }
        text.push(c);
        i += 1;
    }
    let n = text.parse::<f64>().ok().filter(|n| n.is_finite())?;
    Some((Some(Tok::Number(n)), i - start))
}
