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
    assert_eq!(engine("of:=ORG.OPENOFFICE.SUM(1;2)").unwrap(), "SUM(1,2)");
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
