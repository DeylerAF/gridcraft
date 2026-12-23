//! OpenFormula formulas (`of:=SUM([.A1:.A3])`, and the `oooc:` and `msoxl:` spellings) as the
//! engine's formula trees. What the engine does not spell is refused, and its cell keeps the
//! saved result.

mod lex;
mod parse;
mod refs;

use gridcraft_formula::Expr;

use crate::ods::SheetMap;

/// Why a formula is not imported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// It refers to another document, which this import cannot reach.
    External,
    /// It is not a formula the engine can read: a syntax it does not spell, a sheet the
    /// document does not have, or a reference out of the grid.
    Syntax,
}

/// The formula tree of `text` (`of:=…` as the file writes it), with sheets named as the
/// workbook names them.
pub(crate) fn translate(text: &str, sheets: &SheetMap) -> Result<Expr, Refused> {
    let (prefix, body) = text.split_once('=').ok_or(Refused::Syntax)?;
    if !matches!(prefix, "of:" | "oooc:" | "msoxl:") || body.len() > gridcraft_formula::MAX_FORMULA_LEN {
        return Err(Refused::Syntax);
    }
    let tokens = lex::tokenize(body).ok_or(Refused::Syntax)?;
    parse::Parser::new(tokens, sheets).finish()
}
