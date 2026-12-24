//! OpenFormula text read into the engine's formula trees: the forms LibreOffice writes, the
//! references of each kind, and what is refused.

use gridcraft_formula::print;

use crate::ods::SheetMap;
use crate::ods::formula::{Refused, translate};

fn sheets() -> SheetMap {
    let ods = ["Sheet1", "My Sheet", "Data"].map(String::from);
    let finals = ["Sheet1", "My Sheet", "Data"].map(String::from);
    SheetMap::new(&ods, &finals)
}

/// The engine's spelling of an OpenFormula text, or the refusal.
fn engine(text: &str) -> Result<String, Refused> {
    translate(text, &sheets()).map(|e| print(&e))
}

#[test]
fn arithmetic_functions_and_literals_translate() {
    assert_eq!(engine("of:=1+2*3").unwrap(), "1+2*3");
    assert_eq!(engine("of:=(1+2)*3").unwrap(), "(1+2)*3");
    assert_eq!(engine("of:=2^-1").unwrap(), "2^-1");
    assert_eq!(engine("of:=50%").unwrap(), "50%");
    assert_eq!(engine("of:=\"a\"\"b\"&\"c\"").unwrap(), "\"a\"\"b\"&\"c\"");
    assert_eq!(engine("of:=TRUE").unwrap(), "TRUE");
    // The constants as OpenFormula writes them are the constants again; with arguments TRUE is a call.
    assert_eq!(engine("of:=TRUE()").unwrap(), "TRUE");
    assert_eq!(engine("of:=FALSE()").unwrap(), "FALSE");
    assert_eq!(engine("of:=TRUE(1)").unwrap(), "TRUE(1)");
    assert_eq!(engine("of:=SUM(1;2)").unwrap(), "SUM(1,2)");
    assert_eq!(engine("of:=IF([.A1]<>[.B1];1;\"\")").unwrap(), "IF(A1<>B1,1,\"\")");
    assert_eq!(engine("of:=-[.A1]").unwrap(), "-A1");
}

#[test]
fn library_function_names_lose_their_prefixes() {
    assert_eq!(engine("of:=COM.MICROSOFT.CONCAT(\"a\";\"b\")").unwrap(), "CONCAT(\"a\",\"b\")");
    assert_eq!(engine("of:=_xlfn.CONCAT(\"a\";\"b\")").unwrap(), "CONCAT(\"a\",\"b\")");
    assert_eq!(engine("of:=com.sun.star.sheet.addin.Analysis.getEdate([.A1];1)").unwrap(), "EDATE(A1,1)");
    // A function of LibreOffice alone keeps the whole name, the only one LibreOffice knows it by.
    assert_eq!(engine("of:=ORG.LIBREOFFICE.REGEX([.A1];\"b\")").unwrap(), "ORG.LIBREOFFICE.REGEX(A1,\"b\")");
    assert_eq!(engine("of:=ORG.OPENOFFICE.WEEKS(1;100;0)").unwrap(), "ORG.OPENOFFICE.WEEKS(1,100,0)");
}

/// OpenFormula gives some of Excel's names to other functions, and Excel's functions other names.
#[test]
fn a_function_is_read_as_the_one_of_excel_with_its_meaning() {
    for (open, excel) in [
        // The right tail is LEGACY.FDIST, and the plain name the left one, cumulative unless told otherwise.
        ("LEGACY.FDIST(2.5;5;7)", "FDIST(2.5,5,7)"),
        ("FDIST(2.5;5;7)", "F.DIST(2.5,5,7,TRUE)"),
        ("FDIST(2.5;5;7;FALSE())", "F.DIST(2.5,5,7,FALSE)"),
        ("LEGACY.FINV(0.3;5;7)", "FINV(0.3,5,7)"),
        ("FINV(0.3;5;7)", "F.INV(0.3,5,7)"),
        ("LEGACY.CHIDIST(1;5)", "CHIDIST(1,5)"),
        ("CHISQDIST(1;5)", "CHISQ.DIST(1,5,TRUE)"),
        ("CHISQINV(0.3;5)", "CHISQ.INV(0.3,5)"),
        ("LEGACY.NORMSDIST(1)", "NORMSDIST(1)"),
        ("SKEWP([.A1:.A6])", "SKEW.P(A1:A6)"),
        ("FORMULA([.A1])", "FORMULATEXT(A1)"),
        ("B(10;0.4;3)", "BINOM.DIST.RANGE(10,0.4,3)"),
        // Excel's CEILING has a prefix; the plain one rounds a negative number towards zero.
        ("COM.MICROSOFT.CEILING(-2.5;-2)", "CEILING(-2.5,-2)"),
        ("CEILING(-2.5;-2)", "CEILING.MATH(-2.5,-2)"),
        ("CEILING(2.5)", "CEILING.MATH(2.5)"),
        ("FLOOR(-2.5;-2;1)", "FLOOR.MATH(-2.5,-2,1)"),
        // Arguments OpenFormula lets a formula leave out and Excel asks for.
        ("ROUND(2.5)", "ROUND(2.5,0)"),
        ("ROUND(2.5;1)", "ROUND(2.5,1)"),
        ("IF([.A1]>1)", "IF(A1>1,TRUE)"),
        ("NORMDIST(1;0;1)", "NORMDIST(1,0,1,TRUE)"),
        ("POISSON(1;2)", "POISSON(1,2,TRUE)"),
        ("LOGINV(0.5)", "LOGINV(0.5,0,1)"),
        ("LOGNORMDIST(2;1)", "LOGNORMDIST(2,1,1)"),
        ("LOGNORMDIST(2;1;1;FALSE())", "LOGNORM.DIST(2,1,1,FALSE)"),
        ("HYPGEOMDIST(2;5;6;20;TRUE())", "HYPGEOM.DIST(2,5,6,20,TRUE)"),
        ("BETADIST(2;2;3;1;4;TRUE())", "BETA.DIST(2,2,3,TRUE,1,4)"),
        ("BETADIST(2;2;3;1;4)", "BETADIST(2,2,3,1,4)"),
        ("DCOUNT([.A1:.C6];[.E1:.E2])", "DCOUNT(A1:C6,,E1:E2)"),
    ] {
        assert_eq!(engine(&format!("of:={open}")).unwrap(), excel, "{open}");
    }
}

#[test]
fn cell_ranges_whole_columns_rows_and_sheets() {
    assert_eq!(engine("of:=SUM([.A1:.A3])").unwrap(), "SUM(A1:A3)");
    assert_eq!(engine("of:=[.A1]+[.$B$2]").unwrap(), "A1+$B$2");
    assert_eq!(engine("of:=[.A:.A]").unwrap(), "A:A");
    assert_eq!(engine("of:=[.1:.1]").unwrap(), "1:1");
    assert_eq!(engine("of:=[$'My Sheet'.A1:.B2]").unwrap(), "'My Sheet'!A1:B2");
    assert_eq!(engine("of:=[$Data.C3]").unwrap(), "Data!C3");
    // A range that starts on one sheet and ends on another is a 3-D span of the sheets between.
    assert_eq!(engine("of:=[$Sheet1.A1:$Data.B2]").unwrap(), "Sheet1:Data!A1:B2");
}

#[test]
fn union_intersection_and_inline_arrays_translate() {
    assert_eq!(engine("of:=[.A1]~[.B1]").unwrap(), "(A1,B1)");
    // The intersection keeps the single-cell operand as a range; both spellings name the same cell.
    assert_eq!(engine("of:=[.A1:.B1]![.A1:.A1]").unwrap(), "A1:B1 A1:A1");
    assert_eq!(engine("of:={1;2|3;4}").unwrap(), "{1,2;3,4}");
    assert_eq!(engine("of:={\"x\";TRUE}").unwrap(), "{\"x\",TRUE}");
}

#[test]
fn errors_and_missing_arguments_translate() {
    assert_eq!(engine("of:=#REF!").unwrap(), "#REF!");
    assert_eq!(engine("of:=[.#REF!]").unwrap(), "#REF!");
    assert_eq!(engine("of:=#DIV/0!").unwrap(), "#DIV/0!");
    assert_eq!(engine("of:=IF(TRUE;;1)").unwrap(), "IF(TRUE,,1)");
}

#[test]
fn references_to_other_documents_are_refused_as_external() {
    assert_eq!(engine("of:=['file:///shared/other.ods'#$Sheet1.A1]"), Err(Refused::External));
    assert_eq!(engine("of:=['../other.ods'#$Sheet1.A1:.B2]"), Err(Refused::External));
}

#[test]
fn what_the_engine_does_not_read_is_refused_as_syntax() {
    assert_eq!(engine("1+2"), Err(Refused::Syntax), "no prefix");
    assert_eq!(engine("of:=1+"), Err(Refused::Syntax));
    assert_eq!(engine("of:=[Nope.A1]"), Err(Refused::Syntax), "a sheet the document does not have");
    assert_eq!(engine("of:=[.XFE1]"), Err(Refused::Syntax), "a column past the grid");
    assert_eq!(engine("of:=[.A1048577]"), Err(Refused::Syntax), "a row past the grid");
    assert_eq!(engine("of:=FOO(\"unclosed)"), Err(Refused::Syntax));
}

#[test]
fn the_prefixes_of_each_writer_are_read() {
    assert_eq!(translate("oooc:=1+1", &sheets()).map(|e| print(&e)).unwrap(), "1+1");
    assert_eq!(translate("msoxl:=1+1", &sheets()).map(|e| print(&e)).unwrap(), "1+1");
}

#[test]
fn hostile_formulas_are_refused_not_expanded() {
    let deep = format!("of:=={}1{}", "(".repeat(5_000), ")".repeat(5_000));
    assert_eq!(engine(&deep), Err(Refused::Syntax), "a nesting deeper than the parser allows");
    let long = format!("of:=1{}", "+1".repeat(200_000));
    assert_eq!(engine(&long), Err(Refused::Syntax), "a formula longer than the engine's limit");
    let wide = format!("of:={{{}}}", (0..300).map(|_| "1").collect::<Vec<_>>().join(";"));
    assert!(engine(&wide).is_ok() || engine(&wide) == Err(Refused::Syntax), "a wide array is read or refused, never a panic");
}

#[test]
fn implicit_intersection_and_the_range_of_two_references_read() {
    // LibreOffice writes `@` for implicit intersection and reads a range built from two references.
    assert_eq!(engine("of:=@[.A1:.A3]").unwrap(), "@A1:A3");
    assert_eq!(engine("of:=[.A1]:[.A3]").unwrap(), "A1:A3");
    assert_eq!(engine("of:=SUM([.A1]:[.A3];1)").unwrap(), "SUM(A1:A3,1)");
    assert!(engine("of:=[.A1]:1").is_err(), "a range of a reference and a number has no meaning");
}
