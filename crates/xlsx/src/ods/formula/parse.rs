//! The formula tree of OpenFormula tokens, read by precedence climbing and built in the engine's
//! terms. OpenFormula binds its reference operators tightest (`!` intersection, then `~` union),
//! then the prefix signs, `%`, `^`, `*` `/`, `+` `-`, `&` and the comparisons, as Excel does.

use std::sync::Arc;

use gridcraft_formula::{BinOp, Expr, UnOp};

use super::Refused;
use super::lex::Tok;
use super::refs;
use crate::ods::SheetMap;

/// Deepest nesting the parser follows (parentheses, arguments, operands).
const MAX_DEPTH: usize = 128;

/// Binding powers. Higher binds tighter; each binary operator is left associative.
const COMPARE_BP: u8 = 10;
const CONCAT_BP: u8 = 20;
const ADD_BP: u8 = 30;
const MUL_BP: u8 = 40;
const POW_BP: u8 = 50;
const PERCENT_BP: u8 = 60;
const NEGATE_BP: u8 = 70;
const UNION_BP: u8 = 80;
const INTERSECT_BP: u8 = 90;
/// The range operator binds tighter than every other operator, as in the spreadsheet grammar.
const RANGE_BP: u8 = 100;

/// The function-name prefixes that spell a function of Excel by its name there: LibreOffice's, Excel's own,
/// and the ones the first OpenDocument files gave the functions of the analysis add-in
/// (`com.sun.star.sheet.addin.Analysis.getEdate`). A function under `ORG.LIBREOFFICE.` or `ORG.OPENOFFICE.`
/// (`REGEX`, `FOURIER`, `WEEKS`) is one of LibreOffice alone: it keeps the whole name, which is the only one
/// LibreOffice reads it by.
const PREFIXES: [&str; 3] = ["COM.MICROSOFT.", "_XLFN.", "COM.SUN.STAR.SHEET.ADDIN.ANALYSIS.GET"];

/// The prefix of the functions OpenFormula took over from Excel under a name it uses itself, or meant to use,
/// for another function: `LEGACY.FDIST` is Excel's `FDIST`, the right tail, and `FDIST` the left one.
const LEGACY_PREFIX: &str = "LEGACY.";

/// An operator after an operand.
#[derive(Clone, Copy)]
enum Infix {
    Binary(BinOp),
    Percent,
}

/// Whether an operand of the range operator is a reference, or a range of references.
fn is_range_part(e: &Expr) -> bool {
    match e {
        Expr::Ref(_) | Expr::Error(_) => true,
        Expr::Binary(BinOp::Range, a, b) => is_range_part(a) && is_range_part(b),
        _ => false,
    }
}

/// The infix operator a token is, and its binding power.
fn infix(t: &Tok) -> Option<(Infix, u8)> {
    Some(match t {
        Tok::Eq => (Infix::Binary(BinOp::Eq), COMPARE_BP),
        Tok::Ne => (Infix::Binary(BinOp::Ne), COMPARE_BP),
        Tok::Lt => (Infix::Binary(BinOp::Lt), COMPARE_BP),
        Tok::Gt => (Infix::Binary(BinOp::Gt), COMPARE_BP),
        Tok::Le => (Infix::Binary(BinOp::Le), COMPARE_BP),
        Tok::Ge => (Infix::Binary(BinOp::Ge), COMPARE_BP),
        Tok::Amp => (Infix::Binary(BinOp::Concat), CONCAT_BP),
        Tok::Plus => (Infix::Binary(BinOp::Add), ADD_BP),
        Tok::Minus => (Infix::Binary(BinOp::Sub), ADD_BP),
        Tok::Star => (Infix::Binary(BinOp::Mul), MUL_BP),
        Tok::Slash => (Infix::Binary(BinOp::Div), MUL_BP),
        Tok::Caret => (Infix::Binary(BinOp::Pow), POW_BP),
        Tok::Percent => (Infix::Percent, PERCENT_BP),
        Tok::Tilde => (Infix::Binary(BinOp::Union), UNION_BP),
        Tok::Bang => (Infix::Binary(BinOp::Intersect), INTERSECT_BP),
        Tok::Colon => (Infix::Binary(BinOp::Range), RANGE_BP),
        _ => return None,
    })
}

/// The engine's call of the OpenFormula function `raw`: Excel's function of the same meaning, which may go by
/// another name or ask for an argument OpenFormula lets a formula leave out.
fn call(raw: &str, args: Vec<Expr>) -> Expr {
    let mut name = raw.to_ascii_uppercase();
    let mut of_excel = false;
    while let Some(rest) = PREFIXES.iter().chain([&LEGACY_PREFIX]).find_map(|p| name.strip_prefix(p)).map(str::to_string) {
        name = rest;
        of_excel = true;
    }
    if of_excel { Expr::Call(name, args) } else { open_call(name, args) }
}

/// The call of a function under its own OpenFormula name.
fn open_call(name: String, mut args: Vec<Expr>) -> Expr {
    let given = args.len();
    // The values OpenFormula gives the arguments a formula leaves out, and the order Excel wants.
    match (name.as_str(), given) {
        ("ROUND" | "ROUNDUP" | "ROUNDDOWN" | "INDEX", 1) => args.push(Expr::Number(0.0)),
        ("IF", 1) | ("CHISQDIST" | "POISSON", 2) | ("FDIST" | "NORMDIST" | "GAMMADIST", 3) => args.push(Expr::Bool(true)),
        ("DCOUNT" | "DCOUNTA", 2) => args.insert(1, Expr::Missing),
        // The mean and the standard deviation of the standard distribution.
        ("LOGINV" | "LOGNORMDIST", 1 | 2) => {
            args.resize(2, Expr::Number(0.0));
            args.push(Expr::Number(1.0));
        }
        // The last argument says whether the function is cumulative, which Excel asks for before the bounds.
        ("BETADIST", 6) => args[3..].rotate_right(1),
        _ => {}
    }
    let excel = match (name.as_str(), given) {
        ("BETADIST", 6) => "BETA.DIST",
        ("LOGNORMDIST", 4) => "LOGNORM.DIST",
        ("HYPGEOMDIST", 5) => "HYPGEOM.DIST",
        ("FDIST", _) => "F.DIST",
        ("FINV", _) => "F.INV",
        ("CHISQDIST", _) => "CHISQ.DIST",
        ("CHISQINV", _) => "CHISQ.INV",
        ("SKEWP", _) => "SKEW.P",
        ("FORMULA", _) => "FORMULATEXT",
        ("B", 3 | 4) => "BINOM.DIST.RANGE",
        // OpenFormula rounds a negative number towards zero unless its third argument says otherwise.
        ("CEILING", _) => "CEILING.MATH",
        ("FLOOR", _) => "FLOOR.MATH",
        _ => return Expr::Call(name, args),
    };
    Expr::Call(excel.to_string(), args)
}

/// A literal, as an inline array holds it.
fn is_literal(e: &Expr) -> bool {
    match e {
        Expr::Number(_) | Expr::Text(_) | Expr::Bool(_) | Expr::Error(_) => true,
        Expr::Unary(UnOp::Neg | UnOp::Plus, inner) => matches!(**inner, Expr::Number(_)),
        _ => false,
    }
}

/// Reads a token list as one formula body.
pub(super) struct Parser<'a> {
    toks: Vec<Tok>,
    pos: usize,
    depth: usize,
    sheets: &'a SheetMap,
}

impl<'a> Parser<'a> {
    pub(super) fn new(toks: Vec<Tok>, sheets: &'a SheetMap) -> Parser<'a> {
        Parser { toks, pos: 0, depth: 0, sheets }
    }

    /// The whole body: one expression, and nothing after it.
    pub(super) fn finish(mut self) -> Result<Expr, Refused> {
        let e = self.expr(0)?;
        if self.pos == self.toks.len() { Ok(e) } else { Err(Refused::Syntax) }
    }

    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn bump(&mut self) -> Option<Tok> {
        let tok = self.toks.get(self.pos).cloned();
        self.pos += 1;
        tok
    }

    fn eat(&mut self, want: &Tok) -> bool {
        if self.peek() == Some(want) {
            self.pos += 1;
            return true;
        }
        false
    }

    /// An expression whose operators all bind tighter than `min_bp`.
    fn expr(&mut self, min_bp: u8) -> Result<Expr, Refused> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Refused::Syntax);
        }
        let mut lhs = self.prefix()?;
        while let Some((op, bp)) = self.peek().and_then(infix) {
            if bp < min_bp {
                break;
            }
            self.pos += 1;
            lhs = match op {
                Infix::Percent => Expr::Unary(UnOp::Percent, Box::new(lhs)),
                Infix::Binary(op) => {
                    let rhs = self.expr(bp + 1)?;
                    // The range operator joins references only; `A1:1` has no meaning in the file.
                    if op == BinOp::Range && !(is_range_part(&lhs) && is_range_part(&rhs)) {
                        return Err(Refused::Syntax);
                    }
                    let e = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
                    // A union is written with parentheses, so an argument list reads it as one argument.
                    if matches!(op, BinOp::Union) { Expr::Paren(Box::new(e)) } else { e }
                }
            };
        }
        self.depth -= 1;
        Ok(lhs)
    }

    fn prefix(&mut self) -> Result<Expr, Refused> {
        let tok = self.bump().ok_or(Refused::Syntax)?;
        Ok(match tok {
            Tok::Number(n) => Expr::Number(n),
            Tok::Text(s) => Expr::Text(Arc::from(s)),
            Tok::Error(e) => Expr::Error(e),
            Tok::Ref(body) => refs::reference(&body, self.sheets)?,
            Tok::Name(name) => self.name(name)?,
            Tok::Open => {
                let e = self.expr(0)?;
                if !self.eat(&Tok::Close) {
                    return Err(Refused::Syntax);
                }
                Expr::Paren(Box::new(e))
            }
            Tok::OpenBrace => self.array()?,
            Tok::Minus => Expr::Unary(UnOp::Neg, Box::new(self.expr(NEGATE_BP)?)),
            Tok::At => Expr::Unary(UnOp::At, Box::new(self.expr(NEGATE_BP)?)),
            Tok::Plus => Expr::Unary(UnOp::Plus, Box::new(self.expr(NEGATE_BP)?)),
            _ => return Err(Refused::Syntax),
        })
    }

    /// A function call, a defined name, or a logical constant. OpenFormula writes the constants as
    /// `TRUE()` and `FALSE()`, so a call of those with no arguments is the constant too.
    fn name(&mut self, name: String) -> Result<Expr, Refused> {
        if self.eat(&Tok::Open) {
            let args = self.args()?;
            return Ok(match call(&name, args) {
                Expr::Call(name, args) if args.is_empty() && name == "TRUE" => Expr::Bool(true),
                Expr::Call(name, args) if args.is_empty() && name == "FALSE" => Expr::Bool(false),
                call => call,
            });
        }
        Ok(match name.to_ascii_uppercase().as_str() {
            "TRUE" => Expr::Bool(true),
            "FALSE" => Expr::Bool(false),
            _ => Expr::Name(name),
        })
    }

    /// The arguments of a call, after its `(`, up to and including the `)`. An empty argument
    /// is an omitted one.
    fn args(&mut self) -> Result<Vec<Expr>, Refused> {
        let mut args = Vec::new();
        if self.eat(&Tok::Close) {
            return Ok(args);
        }
        loop {
            if matches!(self.peek(), Some(Tok::Semi | Tok::Close)) {
                args.push(Expr::Missing);
            } else {
                args.push(self.expr(0)?);
            }
            match self.bump() {
                Some(Tok::Semi) => {}
                Some(Tok::Close) => return Ok(args),
                _ => return Err(Refused::Syntax),
            }
        }
    }

    /// An inline array after its `{`: `;` between columns, `|` between rows, rows of equal length.
    fn array(&mut self) -> Result<Expr, Refused> {
        let mut rows: Vec<Vec<Expr>> = vec![Vec::new()];
        loop {
            let item = self.expr(0)?;
            if !is_literal(&item) {
                return Err(Refused::Syntax);
            }
            rows.last_mut().ok_or(Refused::Syntax)?.push(item);
            match self.bump() {
                Some(Tok::Semi) => {}
                Some(Tok::Bar) => rows.push(Vec::new()),
                Some(Tok::CloseBrace) => break,
                _ => return Err(Refused::Syntax),
            }
        }
        let width = rows.first().map_or(0, Vec::len);
        if width == 0 || rows.iter().any(|r| r.len() != width) {
            return Err(Refused::Syntax);
        }
        Ok(Expr::Array(rows))
    }
}
