//! Formulas typed in a region's syntax: the decimal mark, the argument and array separators.

use gridcraft_core::region::find;
use gridcraft_formula::{canonical, localize, parse};

/// The regions the typed-input tests cover, with a decimal comma, a decimal point and Swiss.
const REGIONS: &[&str] = &["es-ES", "es-MX", "es-CR", "de-DE", "fr-FR", "en-US", "pt-BR", "de-CH"];

fn region(tag: &str) -> &'static gridcraft_core::Region {
    find(tag).unwrap_or_else(|| panic!("no region {tag}"))
}

#[test]
fn localize_writes_the_regions_separators() {
    let es = region("es-ES");
    assert_eq!(localize("SUM(A1,B1)", es).unwrap(), "SUM(A1;B1)");
    assert_eq!(localize("1.5*A1+2.25", es).unwrap(), "1,5*A1+2,25");
    assert_eq!(localize("{1,2;3,4}", es).unwrap(), "{1\\2;3\\4}");
    assert_eq!(localize("(A1:B2,C3)", es).unwrap(), "(A1:B2;C3)", "a union uses the argument separator");
    assert_eq!(localize("SUM(A1,B1)", region("en-US")).unwrap(), "SUM(A1,B1)", "en-US is the canonical syntax");
    assert_eq!(localize("{1,2;3,4}", region("pt-BR")).unwrap(), "{1\\2;3\\4}");
}

#[test]
fn swiss_regions_use_a_semicolon_with_a_decimal_point() {
    let ch = region("de-CH");
    assert_eq!(localize("SUM(1.5,A1)", ch).unwrap(), "SUM(1.5;A1)");
    assert_eq!(localize("{1,2;3,4}", ch).unwrap(), "{1\\2;3\\4}");
}

#[test]
fn strings_sheet_names_and_references_are_not_touched() {
    let es = region("es-ES");
    let canonical_text = "IF(A1=\"a,b;c\",'My, Sheet'!B2,[1]Sheet1!A1)";
    assert_eq!(localize(canonical_text, es).unwrap(), "IF(A1=\"a,b;c\";'My, Sheet'!B2;[1]Sheet1!A1)");
    let table = "SUM(Table1[[Sales],[Tax]],A1)";
    assert_eq!(localize(table, es).unwrap(), "SUM(Table1[[Sales],[Tax]];A1)");
    assert_eq!(canonical("SUM(Table1[[Sales],[Tax]];A1)", es).unwrap(), table);
}

/// Canonical formulas the printer and the parser agree on. Each one must read back unchanged.
const FORMULAS: &[&str] = &[
    "SUM(A1,B1)",
    "1.5*A1+2.25",
    "IF(A1>0,\"yes, no\",-1)",
    "{1,2;3,4}",
    "(A1:B2,C3)",
    "AVERAGE(A1:A10,2.5,{1,2})",
    "A1%+B2^2",
    "TRUE&\"x\"",
    "#DIV/0!+A1",
    "'My, Sheet'!A1+1",
    "Sheet1!$A$1:$B$2",
    "SUM(Table1[[Sales],[Tax]])",
    "VLOOKUP(\"x\",A1:C9,3,FALSE)",
    "0.1+0.2",
    "100000+A1",
    "SUM(A1:A3)*(B1-C1)",
];

#[test]
fn canonical_reads_what_localize_writes() {
    for tag in REGIONS {
        let r = region(tag);
        for f in FORMULAS {
            let localized = localize(f, r).unwrap_or_else(|e| panic!("{tag} {f}: {e}"));
            assert_eq!(localized.len(), f.len(), "{tag}: {f} -> {localized} keeps its length");
            let back = canonical(&localized, r).unwrap_or_else(|e| panic!("{tag} {localized}: {e}"));
            assert_eq!(&back, f, "{tag}: {localized}");
            assert!(parse(&back).is_ok(), "{tag}: {back} parses");
        }
    }
}

#[test]
fn an_english_argument_separator_is_read_where_it_cannot_be_a_decimal_mark() {
    let es = region("es-ES");
    assert_eq!(canonical("SUM(A1,B1)", es).unwrap(), "SUM(A1,B1)");
    assert_eq!(canonical("SUM(A1;B1)", es).unwrap(), "SUM(A1,B1)");
    assert_eq!(canonical("{1\\2;3\\4}", es).unwrap(), "{1,2;3,4}");
    assert_eq!(canonical("IF(A1>0, 1, 2)", es).unwrap(), "IF(A1>0, 1, 2)");
}

#[test]
fn a_comma_between_digits_is_the_decimal_mark_in_a_decimal_comma_region() {
    let es = region("es-ES");
    assert_eq!(canonical("SUM(1,5)", es).unwrap(), "SUM(1.5)");
    assert_eq!(canonical("SUM(1,5;2)", es).unwrap(), "SUM(1.5,2)");
    assert_eq!(canonical("SUM(1,)", es).unwrap(), "SUM(1,)", "a comma not before a digit is a separator");
    assert_eq!(canonical("SUM(1,5)", region("en-US")).unwrap(), "SUM(1,5)", "a comma is a separator in en-US");
}

#[test]
fn a_dot_is_no_decimal_mark_in_a_decimal_comma_region() {
    // `1.500` is 1500 in this region, so the point is refused, with its place in the text.
    let err = canonical("1.5+A1", region("es-ES")).unwrap_err();
    assert_eq!(err.pos, 1, "{err:?}");
    assert!(canonical("=1.000,5", region("es-ES")).is_err());
    assert_eq!(canonical("1.5+A1", region("en-US")).unwrap(), "1.5+A1");
}

#[test]
fn broken_text_gives_the_parsers_error_with_its_place() {
    let es = region("es-ES");
    let unterminated = canonical("\"abc", es).unwrap_err();
    assert_eq!(unterminated.pos, 0, "{unterminated:?}");
    let semicolon = canonical("SUM(A1;B1)", region("en-US")).unwrap_err();
    // The parser reports the end of the offending token: the semicolon at byte 6 ends at 7.
    assert_eq!(semicolon.pos, 7, "in en-US a semicolon outside an array is not a separator: {semicolon:?}");
    // A missing parenthesis is accepted, as the engine accepts it, and left open in the text.
    assert_eq!(canonical("SUM(A1;B1", es).unwrap(), "SUM(A1,B1");
}

#[test]
fn a_lone_leading_decimal_mark_reads_as_zero_point() {
    assert_eq!(canonical(",5+A1", region("es-ES")).unwrap(), ".5+A1", "the same text with the point, which the parser reads as 0.5");
    assert_eq!(localize(".5+A1", region("es-ES")).unwrap(), ",5+A1");
}

#[test]
fn hostile_text_never_panics() {
    let junk = ["", "\"", "[", "'", "{", "}", "ñ€;", "\\", "1,,5", "#", "SUM(", "A1:", "{;;}", "1e", "=", "(((("];
    for tag in REGIONS {
        for text in junk {
            let _ = canonical(text, region(tag));
            let _ = localize(text, region(tag));
        }
    }
}

#[test]
fn a_decimal_comma_after_an_operand_is_an_argument_separator() {
    // A decimal comma needs a number before it: `A1,5` is not 1.5 beside A1, so it is refused as
    // en-US refuses it, rather than read as the name `A1.5`.
    let es = region("es-ES");
    assert!(canonical("A1,5", es).is_err(), "A1,5 is refused");
    assert!(canonical("1+A1,5", es).is_err(), "a decimal comma after a reference is refused");
    // The en-US argument separator reads where it cannot be a decimal mark, and a number after a
    // separator or an operator is still a decimal number.
    assert_eq!(canonical("SUM(A1,5)", es).unwrap(), "SUM(A1,5)");
    assert_eq!(canonical("SUM(1,5;A1)", es).unwrap(), "SUM(1.5,A1)");
    assert_eq!(canonical("1,5*A1+,5", es).unwrap(), "1.5*A1+.5");
}
