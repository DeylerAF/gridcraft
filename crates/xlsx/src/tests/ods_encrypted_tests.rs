//! Password-protected ODS files: detection, decryption with the right password, and the refusal
//! of a wrong one or of a file that is not encrypted.

use std::sync::Arc;

use gridcraft_core::{CellRef, Value};
use gridcraft_model::{Cell, Sheet, StyleId, Workbook};

use crate::testing::encrypt_ods;
use crate::{DecryptError, decrypt_ods, is_encrypted_ods, read_ods, write_ods};

/// A plain ODS package with one sheet, `hidden` in A1.
fn plain_ods() -> Vec<u8> {
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let mut sheet = Sheet::new("Secret");
    sheet.cells.set(CellRef::new(0, 0), Cell { value: Value::text("hidden"), formula: None, style: StyleId::DEFAULT, py: None, rich: None });
    wb.sheets.push(Arc::new(sheet));
    write_ods(&wb).expect("the workbook is written")
}

#[test]
fn an_encrypted_ods_is_detected_and_refused_without_its_password() {
    let plain = plain_ods();
    let file = encrypt_ods(&plain, "Pass1234");
    assert!(is_encrypted_ods(&file), "the manifest names the encrypted parts");
    assert!(!is_encrypted_ods(&plain), "a plain package is not encrypted");
    let err = read_ods(&file).unwrap_err().to_string();
    assert!(err.contains("password"), "got: {err}");
}

#[test]
fn the_right_password_opens_the_package_and_a_wrong_one_is_refused() {
    let file = encrypt_ods(&plain_ods(), "Pass1234");
    let opened = decrypt_ods(&file, "Pass1234").expect("the right password opens it");
    let (wb, _) = read_ods(&opened).expect("the plain package reads");
    assert_eq!(wb.sheets[0].cells.get(CellRef::new(0, 0)).map(|c| c.value.clone()), Some(Value::text("hidden")));
    assert!(matches!(decrypt_ods(&file, "wrong"), Err(DecryptError::WrongPassword)));
}

#[test]
fn a_plain_package_or_a_damaged_one_is_no_encrypted_file() {
    assert!(decrypt_ods(&plain_ods(), "Pass1234").is_err(), "a plain package has nothing to decrypt");
    assert!(!is_encrypted_ods(b"not a zip package at all"));
    let mut cut = encrypt_ods(&plain_ods(), "Pass1234");
    cut.truncate(cut.len() / 2);
    if is_encrypted_ods(&cut) {
        assert!(decrypt_ods(&cut, "Pass1234").is_err(), "a truncated file does not open");
    }
}
