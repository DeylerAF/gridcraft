//! Password-protected ODS files: detection, and decryption with the ODF crypt of craft-odf.
//!
//! Only reading is offered. The writer saves without a password, as the xlsx writer does, so
//! nothing here encrypts a file for saving.

use craft_odf::crypt::CryptError;

use crate::DecryptError;

/// Does this package hold encrypted files (an ODF manifest that names them)?
pub fn is_encrypted_ods(bytes: &[u8]) -> bool {
    craft_odf::crypt::is_encrypted(bytes)
}

/// The plain ODS package inside an encrypted one, opened with `password`.
pub fn decrypt_ods(bytes: &[u8], password: &str) -> Result<Vec<u8>, DecryptError> {
    craft_odf::crypt::decrypt(bytes, password).map_err(|e| match e {
        CryptError::WrongPassword => DecryptError::WrongPassword,
        // craft-odf does not tell an unsupported scheme from a broken package, so both are damage.
        CryptError::Unsupported(why) => DecryptError::Malformed(why),
    })
}
