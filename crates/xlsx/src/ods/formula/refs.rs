//! References inside brackets (`[.A1:.B3]`, `[$'My Sheet'.A1]`, `[.A:.A]`, `[.1:.2]`, `[.#REF!]`)
//! as the engine's references. Sheets are named as the workbook names them, after renames.

use gridcraft_core::CellError;
use gridcraft_core::addr::{MAX_ROWS, letters_to_col, parse_a1_prefix};
use gridcraft_formula::{Anchor, Expr, RefKind, Reference, SheetSel};

use super::Refused;
use crate::ods::SheetMap;

/// One side of a reference: an optional sheet and what it points at.
struct Part {
    /// The sheet as the document names it.
    sheet: Option<String>,
    target: Target,
}

enum Target {
    Cell(Anchor),
    /// A whole column: its index and whether it is absolute.
    Col(u32, bool),
    /// A whole row: its index and whether it is absolute.
    Row(u32, bool),
    /// `#REF!`.
    Error,
}

/// The expression for the bracketed reference `body`.
pub(super) fn reference(body: &str, sheets: &SheetMap) -> Result<Expr, Refused> {
    let halves = split_outside_quotes(body, ':');
    let [first, rest @ ..] = halves.as_slice() else { return Err(Refused::Syntax) };
    if rest.len() > 1 {
        return Err(Refused::Syntax);
    }
    let start = part(first)?;
    let end = match rest.first() {
        Some(s) => Some(part(s)?),
        None => None,
    };
    let Some(end) = end else {
        return match start.target {
            Target::Cell(anchor) => resolve(start.sheet.as_deref(), sheets).map(|sel| reference_expr(sel, RefKind::Cell(anchor))),
            Target::Error => Ok(Expr::Error(CellError::Ref)),
            Target::Col(..) | Target::Row(..) => Err(Refused::Syntax),
        };
    };
    // The end of a range names its sheet only when it differs from the start's.
    let (start_sheet, end_sheet) = (start.sheet.as_deref(), end.sheet.as_deref().or(start.sheet.as_deref()));
    let kind = match (start.target, end.target) {
        (Target::Error, _) | (_, Target::Error) => return Ok(Expr::Error(CellError::Ref)),
        (Target::Cell(a), Target::Cell(b)) => RefKind::Range(a, b),
        (Target::Col(a, aa), Target::Col(b, ba)) => RefKind::Cols(a, aa, b, ba),
        (Target::Row(a, aa), Target::Row(b, ba)) => RefKind::Rows(a, aa, b, ba),
        _ => return Err(Refused::Syntax),
    };
    if start_sheet != end_sheet {
        // A span across sheets (`Sheet1:Sheet3`) is a three-dimensional reference.
        let a = resolve(start_sheet, sheets)?;
        let b = resolve(end_sheet, sheets)?;
        let (SheetSel::Named(a), SheetSel::Named(b)) = (a, b) else { return Err(Refused::Syntax) };
        return Ok(reference_expr(SheetSel::Span(a, b), kind));
    }
    resolve(start_sheet, sheets).map(|sel| reference_expr(sel, kind))
}

fn reference_expr(sheet: SheetSel, kind: RefKind) -> Expr {
    Expr::Ref(Reference { sheet, kind })
}

/// The sheet selection for a document sheet name (`None`: the formula's own sheet).
fn resolve(sheet: Option<&str>, sheets: &SheetMap) -> Result<SheetSel, Refused> {
    match sheet {
        None => Ok(SheetSel::Current),
        Some(name) => sheets.final_name(name).map(|n| SheetSel::Named(n.to_string())).ok_or(Refused::Syntax),
    }
}

/// One side of a reference, with the sheet it names.
fn part(s: &str) -> Result<Part, Refused> {
    if has_external_marker(s) {
        return Err(Refused::External);
    }
    let (sheet, cell) = split_sheet(s).ok_or(Refused::Syntax)?;
    let target = target(cell).ok_or(Refused::Syntax)?;
    Ok(Part { sheet, target })
}

/// A `#` outside quotes that is not the `#REF!` of an error marks another document (`'x.ods'#$S.A1`).
fn has_external_marker(s: &str) -> bool {
    let plain = unquoted_chars(s);
    plain.contains('#') && !plain.ends_with("#REF!")
}

/// The sheet of a part and the rest. A leading `.` means the formula's own sheet; a `$` before a
/// sheet name marks the sheet absolute (`$Sheet1.A1`), which has no further meaning here.
fn split_sheet(s: &str) -> Option<(Option<String>, &str)> {
    if let Some(rest) = s.strip_prefix('.') {
        return Some((None, rest));
    }
    let s = s.strip_prefix('$').filter(|rest| rest.contains('.')).unwrap_or(s);
    if let Some(quoted) = s.strip_prefix('\'') {
        let (name, consumed) = quoted_name(quoted)?;
        let rest = quoted.get(consumed..)?.strip_prefix('.')?;
        return Some((Some(name), rest));
    }
    // An unquoted name may contain dots, so the sheet ends at the last dot that leaves a target.
    let dots: Vec<usize> = s.match_indices('.').map(|(i, _)| i).collect();
    for &i in dots.iter().rev() {
        let (name, rest) = (s.get(..i)?, s.get(i + 1..)?);
        if !name.is_empty() && target(rest).is_some() {
            return Some((Some(name.to_string()), rest));
        }
    }
    None
}

/// The name of a quoted sheet (its text after the opening quote), with `''` read as `'`, and the
/// bytes up to and including the closing quote.
fn quoted_name(s: &str) -> Option<(String, usize)> {
    let mut name = String::new();
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c != '\'' {
            name.push(c);
            continue;
        }
        if chars.peek().is_some_and(|(_, d)| *d == '\'') {
            name.push('\'');
            chars.next();
            continue;
        }
        return Some((name, i + 1));
    }
    None
}

/// What a target spells: `#REF!`, a cell (`$A$1`), a whole column (`A`, `$A`) or a whole row (`1`).
fn target(s: &str) -> Option<Target> {
    if s == "#REF!" {
        return Some(Target::Error);
    }
    if let Some((col, row, col_abs, row_abs, "")) = parse_a1_prefix(s) {
        return Some(Target::Cell(Anchor { row, col, row_abs, col_abs }));
    }
    let (abs, bare) = s.strip_prefix('$').map_or((false, s), |b| (true, b));
    if !bare.is_empty() && bare.bytes().all(|b| b.is_ascii_alphabetic()) {
        return letters_to_col(bare).map(|c| Target::Col(c, abs));
    }
    if !bare.is_empty() && bare.bytes().all(|b| b.is_ascii_digit()) {
        let row: u32 = bare.parse().ok()?;
        return (1..=MAX_ROWS).contains(&row).then(|| Target::Row(row - 1, abs));
    }
    None
}

/// The characters of `s` outside single quotes.
fn unquoted_chars(s: &str) -> String {
    let mut quoted = false;
    s.chars()
        .filter(|&c| {
            if c == '\'' {
                quoted = !quoted;
                return false;
            }
            !quoted
        })
        .collect()
}

/// Splits at `sep` outside single quotes.
fn split_outside_quotes(s: &str, sep: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut quoted = false;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        match c {
            '\'' => quoted = !quoted,
            c if c == sep && !quoted => {
                parts.push(s.get(start..i).unwrap_or_default());
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(s.get(start..).unwrap_or_default());
    parts
}
