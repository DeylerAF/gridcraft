//! Formulas written as OpenFormula (`of:=SUM([.A1:.A3];[.B1])`), the inverse of the reader in
//! [`super::super::formula`]: the engine's expression tree printed with the OpenFormula spelling
//! of each part. A structured reference is written as the cells it names, as LibreOffice saves
//! it. A formula with a part OpenFormula has no spelling for is not written; its cell keeps its
//! value.

use std::borrow::Cow;
use std::collections::BTreeSet;

use gridcraft_core::CellRef;
use gridcraft_formula::{Anchor, BinOp, Dialect, Expr, RefKind, Reference, SheetSel, StructItem, StructRef, UnOp};
use gridcraft_model::Workbook;

use super::Losses;

/// What a structured reference becomes in the file: the cells it names, which do not follow the table.
const STRUCTURED_AS_CELLS: &str = "structured references written as cell ranges";

/// The Excel functions LibreOffice reads only under the `COM.MICROSOFT.` prefix, which is how it writes
/// them. A call with no arguments is `#NAME?` without the prefix and known with it (probed with
/// LibreOffice 26.8 for every name of the XLSX future-function list). The other names of that list,
/// such as `IFNA`, `BITAND` or `DAYS`, are known plain, and the prefix would break them. Without it
/// `CEILING` and `FLOOR` are OpenFormula's own functions, which round negative numbers another way.
const MICROSOFT_FUNCTIONS: &[&str] = &[
    "AGGREGATE",
    "BAHTTEXT",
    "BETA.DIST",
    "BETA.INV",
    "BINOM.DIST",
    "BINOM.INV",
    "CEILING",
    "CEILING.MATH",
    "CEILING.PRECISE",
    "CHISQ.DIST",
    "CHISQ.DIST.RT",
    "CHISQ.INV",
    "CHISQ.INV.RT",
    "CHISQ.TEST",
    "CHOOSECOLS",
    "CHOOSEROWS",
    "CONCAT",
    "CONFIDENCE.NORM",
    "CONFIDENCE.T",
    "COVARIANCE.P",
    "COVARIANCE.S",
    "DROP",
    "ENCODEURL",
    "ERF.PRECISE",
    "ERFC.PRECISE",
    "EXPAND",
    "EXPON.DIST",
    "F.DIST",
    "F.DIST.RT",
    "F.INV",
    "F.INV.RT",
    "F.TEST",
    "FILTER",
    "FILTERXML",
    "FLOOR",
    "FLOOR.MATH",
    "FLOOR.PRECISE",
    "FORECAST.ETS",
    "FORECAST.ETS.CONFINT",
    "FORECAST.ETS.SEASONALITY",
    "FORECAST.ETS.STAT",
    "FORECAST.LINEAR",
    "GAMMA.DIST",
    "GAMMA.INV",
    "GAMMALN.PRECISE",
    "HSTACK",
    "HYPGEOM.DIST",
    "IFS",
    "ISO.CEILING",
    "LET",
    "LOGNORM.DIST",
    "LOGNORM.INV",
    "MAXIFS",
    "MINIFS",
    "MODE.MULT",
    "MODE.SNGL",
    "NEGBINOM.DIST",
    "NETWORKDAYS.INTL",
    "NORM.DIST",
    "NORM.INV",
    "NORM.S.DIST",
    "NORM.S.INV",
    "PERCENTILE.EXC",
    "PERCENTILE.INC",
    "PERCENTRANK.EXC",
    "PERCENTRANK.INC",
    "POISSON.DIST",
    "QUARTILE.EXC",
    "QUARTILE.INC",
    "RANDARRAY",
    "RANK.AVG",
    "RANK.EQ",
    "SEQUENCE",
    "SORT",
    "SORTBY",
    "STDEV.P",
    "STDEV.S",
    "SWITCH",
    "T.DIST",
    "T.DIST.2T",
    "T.DIST.RT",
    "T.INV",
    "T.INV.2T",
    "T.TEST",
    "TAKE",
    "TEXTAFTER",
    "TEXTBEFORE",
    "TEXTJOIN",
    "TEXTSPLIT",
    "TOCOL",
    "TOROW",
    "UNIQUE",
    "VAR.P",
    "VAR.S",
    "VSTACK",
    "WEBSERVICE",
    "WEIBULL.DIST",
    "WORKDAY.INTL",
    "WRAPCOLS",
    "WRAPROWS",
    "XLOOKUP",
    "XMATCH",
    "Z.TEST",
];

/// The Excel functions that go by another name in an OpenDocument file, as LibreOffice writes them. Some of
/// Excel's names mean another function there: `FDIST` is the left tail, and Excel's the right one.
const OTHER_NAMES: &[(&str, &str)] = &[
    ("CHIDIST", "LEGACY.CHIDIST"),
    ("CHIINV", "LEGACY.CHIINV"),
    ("CHITEST", "LEGACY.CHITEST"),
    ("DBCS", "JIS"),
    ("FDIST", "LEGACY.FDIST"),
    ("FINV", "LEGACY.FINV"),
    ("FORMULATEXT", "FORMULA"),
    ("NORMSDIST", "LEGACY.NORMSDIST"),
    ("NORMSINV", "LEGACY.NORMSINV"),
    ("SKEW.P", "SKEWP"),
    ("TDIST", "LEGACY.TDIST"),
];

/// The functions of the engine's registry that LibreOffice does not know under any spelling, with or
/// without the prefix (probed with LibreOffice 26.8 for every name of the registry). A formula that
/// calls one is written as it is, and LibreOffice shows `#NAME?` for it, so the save warns.
const UNKNOWN_TO_LIBREOFFICE: &[&str] = &[
    "ARRAYTOTEXT",
    "CUBEKPIMEMBER",
    "CUBEMEMBER",
    "CUBEMEMBERPROPERTY",
    "CUBERANKEDMEMBER",
    "CUBESET",
    "CUBESETCOUNT",
    "CUBEVALUE",
    "ECMA.CEILING",
    "GROUPBY",
    "PERCENTOF",
    "PHONETIC",
    "PIVOTBY",
    "REGEXEXTRACT",
    "REGEXREPLACE",
    "REGEXTEST",
    "USDOLLAR",
    "VALUETOTEXT",
];

/// Adds to `found` the names of the functions in `expr` that [`UNKNOWN_TO_LIBREOFFICE`] lists.
pub(super) fn unknown_functions(expr: &Expr, found: &mut BTreeSet<String>) {
    expr.walk(&mut |e| {
        if let Expr::Call(name, _) = e
            && UNKNOWN_TO_LIBREOFFICE.contains(&name.as_str())
        {
            found.insert(name.clone());
        }
    });
}

/// The OpenFormula spelling of the engine's syntax.
pub(super) struct OpenFormula;

impl Dialect for OpenFormula {
    fn reference(&self, s: &mut String, r: &Reference, sep: &str) {
        if let SheetSel::Span(first, last) = &r.sheet {
            push_span(s, first, last, &r.kind, sep);
            return;
        }
        s.push('[');
        match &r.sheet {
            SheetSel::Named(name) => {
                s.push('$');
                push_sheet(s, name);
                s.push('.');
            }
            // A span of sheets was handled above; the current sheet has no name in the reference.
            SheetSel::Current | SheetSel::Span(..) => s.push('.'),
        }
        match &r.kind {
            RefKind::Cell(a) => push_anchor(s, a),
            RefKind::Range(a, b) => {
                push_anchor(s, a);
                s.push_str(sep);
                s.push('.');
                push_anchor(s, b);
            }
            RefKind::Rows(r0, abs0, r1, abs1) => {
                push_row(s, *r0, *abs0);
                s.push_str(sep);
                s.push('.');
                push_row(s, *r1, *abs1);
            }
            RefKind::Cols(c0, abs0, c1, abs1) => {
                push_col(s, *c0, *abs0);
                s.push_str(sep);
                s.push('.');
                push_col(s, *c1, *abs1);
            }
        }
        s.push(']');
    }

    fn name(&self, s: &mut String, n: &str) {
        // A sheet-qualified name (`Sheet2!Total`) is `$Sheet2.Total` in OpenFormula.
        match n.rsplit_once('!') {
            Some((sheet, name)) => {
                s.push('$');
                push_sheet(s, sheet.trim_start_matches('\'').trim_end_matches('\''));
                s.push('.');
                s.push_str(name);
            }
            None => s.push_str(n),
        }
    }

    fn function<'a>(&self, name: &'a str) -> Cow<'a, str> {
        if MICROSOFT_FUNCTIONS.iter().any(|f| f.eq_ignore_ascii_case(name)) {
            Cow::Owned(format!("COM.MICROSOFT.{}", name.to_ascii_uppercase()))
        } else if let Some((_, other)) = OTHER_NAMES.iter().find(|(excel, _)| excel.eq_ignore_ascii_case(name)) {
            Cow::Borrowed(*other)
        } else {
            Cow::Borrowed(name)
        }
    }

    fn boolean(&self, b: bool) -> &'static str {
        if b { "TRUE()" } else { "FALSE()" }
    }

    fn separators(&self) -> (char, char, char) {
        // OpenFormula writes the parameter and column separators as `;` and the row separator of
        // an inline array as `|`.
        (';', ';', '|')
    }

    fn operator(&self, op: BinOp) -> &'static str {
        match op {
            BinOp::Intersect => "!",
            BinOp::Union => "~",
            _ => op.symbol(),
        }
    }
}

/// The OpenFormula text of `expr`, with its `of:=` prefix, or the reason it has no spelling. The
/// formula stands at `place` (the sheet's index and the cell's address); a defined name has none
/// (`None`), so its structured references must name a table. A structured reference that is written
/// as cells is named in `losses`.
pub(super) fn formula_text(wb: &Workbook, place: Option<(usize, CellRef)>, expr: &Expr, losses: &mut Losses) -> Result<String, &'static str> {
    let resolved = resolved(wb, place, expr);
    if let Some(why) = refusal(&resolved) {
        return Err(why);
    }
    // An `@` still there stands inside an array formula: outside one it is implied, and left out by the caller.
    let mut picks = false;
    resolved.walk(&mut |e| picks |= matches!(e, Expr::Unary(UnOp::At, _)));
    if place.is_some() && picks {
        return Err("one value picked of several inside an array formula");
    }
    // A structured reference left as it is was refused above.
    let mut structured = false;
    expr.walk(&mut |e| structured |= matches!(e, Expr::Struct(_)));
    if structured {
        losses.features.insert(STRUCTURED_AS_CELLS);
    }
    Ok(format!("of:={}", gridcraft_formula::print_with(&resolved, &OpenFormula)))
}

/// The OpenFormula text of an expression that stands in no cell of a workbook, such as a validation's
/// condition: a structured reference has nothing to resolve against there, so it is refused (Excel
/// does not take one in a validation either).
pub(super) fn formula_text_unplaced(expr: &Expr) -> Result<String, &'static str> {
    if let Some(why) = refusal(expr) {
        return Err(why);
    }
    Ok(format!("of:={}", gridcraft_formula::print_with(expr, &OpenFormula)))
}

/// `expr` with each part OpenFormula has no word for replaced by the reference of the cells it names: a
/// structured reference, the cells a formula fills (`A1#`), and the cell `@` picks of a range. One that names
/// nothing stays as it is, and [`refusal`] names it.
fn resolved<'a>(wb: &Workbook, place: Option<(usize, CellRef)>, expr: &'a Expr) -> Cow<'a, Expr> {
    let mut found = false;
    expr.walk(&mut |e| found |= matches!(e, Expr::Struct(_) | Expr::Unary(UnOp::Spill | UnOp::At, _)));
    if !found {
        return Cow::Borrowed(expr);
    }
    Cow::Owned(expr.clone().map(&mut |e| {
        let resolved = match &e {
            Expr::Struct(s) => resolved_struct(wb, place, s),
            Expr::Unary(UnOp::Spill, x) => filled(wb, place, x),
            Expr::Unary(UnOp::At, x) => place.and_then(|(_, at)| picked(at, x)),
            _ => None,
        };
        resolved.unwrap_or(e)
    }))
}

/// The cells the formula at the cell `x` fills, as a matrix of the file holds them.
fn filled(wb: &Workbook, place: Option<(usize, CellRef)>, x: &Expr) -> Option<Expr> {
    let Expr::Ref(Reference { sheet, kind: RefKind::Cell(a) }) = x else { return None };
    let own = match sheet {
        SheetSel::Current => wb.sheet(place?.0)?,
        SheetSel::Named(name) => wb.sheets.iter().find(|s| s.name.eq_ignore_ascii_case(name))?,
        SheetSel::Span(..) => return None,
    };
    let end = own.spill_ranges.get(&CellRef::new(a.row, a.col))?.end;
    let end = Anchor { row: end.row, col: end.col, ..*a };
    Some(Expr::Ref(Reference { sheet: sheet.clone(), kind: RefKind::Range(*a, end) }))
}

/// The one cell of the range `x` in the row or the column of `at`, which `@` takes.
fn picked(at: CellRef, x: &Expr) -> Option<Expr> {
    let r = match x {
        Expr::Ref(r) => r,
        Expr::Paren(x) => return picked(at, x),
        _ => return None,
    };
    let cell = match &r.kind {
        RefKind::Cell(a) => *a,
        RefKind::Range(a, b) if a.col == b.col && (a.row..=b.row).contains(&at.row) => Anchor { row: at.row, row_abs: false, ..*a },
        RefKind::Range(a, b) if a.row == b.row && (a.col..=b.col).contains(&at.col) => Anchor { col: at.col, col_abs: false, ..*a },
        RefKind::Cols(col, col_abs, last, _) if col == last => Anchor { row: at.row, col: *col, row_abs: false, col_abs: *col_abs },
        RefKind::Rows(row, row_abs, last, _) if row == last => Anchor { row: *row, col: at.col, row_abs: *row_abs, col_abs: false },
        _ => return None,
    };
    Some(Expr::Ref(Reference { sheet: r.sheet.clone(), kind: RefKind::Cell(cell) }))
}

/// The reference a structured reference names, or `None` when it names nothing. An unqualified
/// one (`[@Col]`) needs the cell it stands in, so it names nothing in a defined name.
fn resolved_struct(wb: &Workbook, place: Option<(usize, CellRef)>, s: &StructRef) -> Option<Expr> {
    let (sheet, at) = match place {
        Some(p) => p,
        None if s.table.is_empty() => return None,
        None => (0, CellRef::new(0, 0)),
    };
    let area = gridcraft_model::table_refs::resolve_struct(wb, sheet, at, s).ok()?;
    let name = wb.sheet(area.sheet)?.name.clone();
    // The way LibreOffice saves them: a row of the table keeps its column and moves with the row,
    // and a whole column, or any block, is absolute.
    let row_abs = !s.specifiers.contains(&StructItem::ThisRow);
    let anchor = |c: CellRef| Anchor { row: c.row, col: c.col, row_abs, col_abs: true };
    let range = area.range;
    let kind = if range.is_single() { RefKind::Cell(anchor(range.start)) } else { RefKind::Range(anchor(range.start), anchor(range.end)) };
    Some(Expr::Ref(Reference { sheet: SheetSel::Named(name), kind }))
}

/// The OpenFormula text of a reference target such as `Sheet2!A1` (a hyperlink's location), without
/// brackets or the sheet's `$`: `Sheet2.A1`.
pub(super) fn location(expr: &Expr) -> Option<String> {
    if refusal(expr).is_some() {
        return None;
    }
    let text = gridcraft_formula::print_with(expr, &OpenFormula);
    let inner = text.strip_prefix('[')?.strip_suffix(']')?;
    Some(inner.strip_prefix('$').unwrap_or(inner).to_string())
}

/// Why a formula has no OpenFormula spelling: a part that the file cannot hold. LibreOffice reads
/// neither a call of a value, nor the spill (`A1#`) and trim (`A1.:B2`) operators, so those stay out.
pub(super) fn refusal(expr: &Expr) -> Option<&'static str> {
    let mut why = None;
    expr.walk(&mut |e| {
        if why.is_some() {
            return;
        }
        why = match e {
            Expr::Struct(_) => Some("structured references"),
            Expr::Invoke(..) => Some("calls of a value"),
            Expr::Unary(UnOp::Spill, _) => Some("spill ranges"),
            Expr::Unary(UnOp::Trim(_), _) => Some("trimmed ranges"),
            Expr::Binary(BinOp::Range, a, b) if !is_reference(a) || !is_reference(b) => Some("ranges built from parts"),
            Expr::Ref(r) if matches!((&r.sheet, &r.kind), (SheetSel::Span(..), RefKind::Rows(..) | RefKind::Cols(..))) => {
                Some("ranges across sheets")
            }
            _ => None,
        };
    });
    why
}

/// A reference, or a range of references: what the range operator may join in OpenFormula.
fn is_reference(e: &Expr) -> bool {
    match e {
        Expr::Ref(_) => true,
        Expr::Binary(BinOp::Range, a, b) => is_reference(a) && is_reference(b),
        _ => false,
    }
}

/// A span of sheets over cells, `[$First.A1:$Last.B2]`: each end names its sheet. Row and column
/// spans are refused before printing (see [`refusal`]), so nothing is written for them.
fn push_span(s: &mut String, first: &str, last: &str, kind: &RefKind, sep: &str) {
    let (a, b) = match kind {
        RefKind::Cell(a) => (a, a),
        RefKind::Range(a, b) => (a, b),
        RefKind::Rows(..) | RefKind::Cols(..) => return,
    };
    s.push('[');
    s.push('$');
    push_sheet(s, first);
    s.push('.');
    push_anchor(s, a);
    s.push_str(sep);
    s.push('$');
    push_sheet(s, last);
    s.push('.');
    push_anchor(s, b);
    s.push(']');
}

/// A sheet name in OpenFormula: bare when it is a plain word, else in single quotes with the
/// quotes inside doubled.
pub(super) fn push_sheet(s: &mut String, name: &str) {
    let plain = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') && !name.starts_with(|c: char| c.is_ascii_digit());
    if plain {
        s.push_str(name);
    } else {
        s.push('\'');
        s.push_str(&name.replace('\'', "''"));
        s.push('\'');
    }
}

fn push_anchor(s: &mut String, a: &Anchor) {
    let cell = CellRef::new(a.row, a.col).a1();
    let letters: String = cell.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    if a.col_abs {
        s.push('$');
    }
    s.push_str(&letters);
    if a.row_abs {
        s.push('$');
    }
    s.push_str(&(a.row + 1).to_string());
}

fn push_row(s: &mut String, row: u32, abs: bool) {
    if abs {
        s.push('$');
    }
    s.push_str(&(row + 1).to_string());
}

fn push_col(s: &mut String, col: u32, abs: bool) {
    let cell = CellRef::new(0, col).a1();
    if abs {
        s.push('$');
    }
    s.push_str(&cell.chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>());
}
