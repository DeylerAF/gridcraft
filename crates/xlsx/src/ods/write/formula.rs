//! Formulas written as OpenFormula (`of:=SUM([.A1:.A3];[.B1])`), the inverse of the reader in
//! [`super::super::formula`]: the engine's expression tree printed with the OpenFormula spelling
//! of each part. A formula with a part OpenFormula has no spelling for is not written; its cell
//! keeps its value.

use std::borrow::Cow;
use std::collections::BTreeSet;

use gridcraft_core::CellRef;
use gridcraft_formula::{Anchor, BinOp, Dialect, Expr, RefKind, Reference, SheetSel, UnOp};

/// The Excel 2010+ functions LibreOffice reads only under the `COM.MICROSOFT.` prefix, which is how it
/// writes them. A call with no arguments is `#NAME?` without the prefix and known with it (probed with
/// LibreOffice 26.8 for every name of the XLSX future-function list). The other names of that list,
/// such as `IFNA`, `BITAND` or `DAYS`, are known plain, and the prefix would break them.
const MICROSOFT_FUNCTIONS: &[&str] = &[
    "AGGREGATE",
    "BAHTTEXT",
    "BETA.DIST",
    "BETA.INV",
    "BINOM.DIST",
    "BINOM.INV",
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

/// The functions of the engine's registry that LibreOffice does not know under any spelling, with or
/// without the prefix (probed with LibreOffice 26.8 for every name of the registry). A formula that
/// calls one is written as it is, and LibreOffice shows `#NAME?` for it, so the save warns.
const UNKNOWN_TO_LIBREOFFICE: &[&str] = &[
    "ARRAYTOTEXT",
    "CHIDIST",
    "CHIINV",
    "CHITEST",
    "CUBEKPIMEMBER",
    "CUBEMEMBER",
    "CUBEMEMBERPROPERTY",
    "CUBERANKEDMEMBER",
    "CUBESET",
    "CUBESETCOUNT",
    "CUBEVALUE",
    "DBCS",
    "ECMA.CEILING",
    "GROUPBY",
    "NORMSDIST",
    "NORMSINV",
    "PERCENTOF",
    "PHONETIC",
    "PIVOTBY",
    "REGEXEXTRACT",
    "REGEXREPLACE",
    "REGEXTEST",
    "SKEW.P",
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
        s.push('[');
        match &r.sheet {
            SheetSel::Named(name) => {
                s.push('$');
                push_sheet(s, name);
                s.push('.');
            }
            // A span of sheets is refused before printing (see `refusal`); print the current sheet.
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

/// The OpenFormula text of `expr`, with its `of:=` prefix, or the reason it has no spelling.
pub(super) fn formula_text(expr: &Expr) -> Result<String, &'static str> {
    if let Some(why) = refusal(expr) {
        return Err(why);
    }
    Ok(format!("of:={}", gridcraft_formula::print_with(expr, &OpenFormula)))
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

/// Why a formula has no OpenFormula spelling: a part that the file cannot hold.
pub(super) fn refusal(expr: &Expr) -> Option<&'static str> {
    let mut why = None;
    expr.walk(&mut |e| {
        if why.is_some() {
            return;
        }
        why = match e {
            Expr::Struct(_) => Some("structured references"),
            Expr::Invoke(..) => Some("calls of a value"),
            Expr::Unary(UnOp::At | UnOp::Spill | UnOp::Trim(_), _) => Some("dynamic array operators"),
            Expr::Binary(BinOp::Range, ..) => Some("ranges built from parts"),
            Expr::Ref(r) if matches!(r.sheet, SheetSel::Span(..)) => Some("ranges across sheets"),
            _ => None,
        };
    });
    why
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
