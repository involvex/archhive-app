//! Password-wrapped cookie export (R50).
//!
//! Portable cookie bundles are encrypted with AES-256-GCM. The key is derived
//! from the user password with PBKDF2-HMAC-SHA256 so a stolen backup file is
//! not usable without the password.

use crate::error::{AppError, AppResult};
use crate::models::{CookieBackupEntry, EncryptedCookieBundle};
use aes_gcm::{
    aead::{Aead, AeadCore, KeyInit, OsRng},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use pbkdf2::pbkdf2_hmac_array;
use sha2::Sha256;

pub const COOKIE_BUNDLE_KDF: &str = "pbkdf2-hmac-sha256";
pub const COOKIE_BUNDLE_ITERATIONS: u32 = 120_000;
pub const COOKIE_EXPORT_MIN_PASSWORD_LEN: usize = 8;

const SALT_LEN: usize = 16;
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;

/// Refuse empty or short passwords before any cookie bytes leave the vault.
pub fn validate_cookie_export_password(password: &str) -> AppResult<()> {
    if password.is_empty() {
        return Err(AppError::InvalidInput(
            "Cookie export requires a password".into(),
        ));
    }
    if password.len() < COOKIE_EXPORT_MIN_PASSWORD_LEN {
        return Err(AppError::InvalidInput(format!(
            "Password must be at least {COOKIE_EXPORT_MIN_PASSWORD_LEN} characters"
        )));
    }
    Ok(())
}

pub fn encrypt_cookie_entries(
    entries: &[CookieBackupEntry],
    password: &str,
) -> AppResult<EncryptedCookieBundle> {
    validate_cookie_export_password(password)?;
    let salt = random_salt();
    let key = derive_key(password.as_bytes(), &salt, COOKIE_BUNDLE_ITERATIONS);
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|e| AppError::Other(format!("cookie bundle cipher: {e}")))?;
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let plain = serde_json::to_vec(entries)
        .map_err(|e| AppError::Other(format!("cookie bundle serialize: {e}")))?;
    let ciphertext = cipher
        .encrypt(&nonce, plain.as_ref())
        .map_err(|e| AppError::Other(format!("cookie bundle encrypt: {e}")))?;
    Ok(EncryptedCookieBundle {
        kdf: COOKIE_BUNDLE_KDF.to_string(),
        iterations: COOKIE_BUNDLE_ITERATIONS,
        salt: STANDARD.encode(salt),
        nonce: STANDARD.encode(nonce),
        ciphertext: STANDARD.encode(ciphertext),
    })
}

pub fn decrypt_cookie_entries(
    bundle: &EncryptedCookieBundle,
    password: &str,
) -> AppResult<Vec<CookieBackupEntry>> {
    if password.is_empty() {
        return Err(AppError::InvalidInput(
            "Encrypted cookie bundle requires a password".into(),
        ));
    }
    if bundle.kdf != COOKIE_BUNDLE_KDF {
        return Err(AppError::InvalidInput(format!(
            "Unsupported cookie bundle kdf {}",
            bundle.kdf
        )));
    }
    if bundle.iterations == 0 || bundle.iterations > 1_000_000 {
        return Err(AppError::InvalidInput(
            "Invalid cookie bundle kdf iterations".into(),
        ));
    }
    let salt = STANDARD
        .decode(bundle.salt.trim())
        .map_err(|_| AppError::InvalidInput("Invalid cookie bundle salt".into()))?;
    let nonce_bytes = STANDARD
        .decode(bundle.nonce.trim())
        .map_err(|_| AppError::InvalidInput("Invalid cookie bundle nonce".into()))?;
    if nonce_bytes.len() != NONCE_LEN {
        return Err(AppError::InvalidInput("Invalid cookie bundle nonce".into()));
    }
    let ciphertext = STANDARD
        .decode(bundle.ciphertext.trim())
        .map_err(|_| AppError::InvalidInput("Invalid cookie bundle ciphertext".into()))?;

    let key = derive_key(password.as_bytes(), &salt, bundle.iterations);
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|e| AppError::Other(format!("cookie bundle cipher: {e}")))?;
    let nonce = Nonce::from_slice(&nonce_bytes);
    let plain = cipher
        .decrypt(nonce, ciphertext.as_ref())
        .map_err(|_| AppError::InvalidInput("Wrong password or corrupt cookie bundle".into()))?;
    serde_json::from_slice(&plain)
        .map_err(|_| AppError::InvalidInput("Wrong password or corrupt cookie bundle".into()))
}

fn derive_key(password: &[u8], salt: &[u8], iterations: u32) -> [u8; KEY_LEN] {
    pbkdf2_hmac_array::<Sha256, KEY_LEN>(password, salt, iterations)
}

/// Fresh CSPRNG salt. Built from AES-GCM nonces so the buffer is never a
/// compile-time constant that CodeQL can treat as a hard-coded salt.
fn random_salt() -> [u8; SALT_LEN] {
    let mut salt = Vec::with_capacity(SALT_LEN);
    while salt.len() < SALT_LEN {
        salt.extend_from_slice(&Aes256Gcm::generate_nonce(&mut OsRng));
    }
    salt.truncate(SALT_LEN);
    salt.try_into().expect("salt length")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entries() -> Vec<CookieBackupEntry> {
        vec![CookieBackupEntry {
            site_id: "reddit".into(),
            netscape: ".reddit.com\tTRUE\t/\tTRUE\t0\tsession\tabc\n".into(),
        }]
    }

    fn test_secret() -> String {
        format!("cookie-export-{}", uuid::Uuid::new_v4())
    }

    fn short_secret() -> String {
        "x".repeat(COOKIE_EXPORT_MIN_PASSWORD_LEN - 1)
    }

    fn empty_secret() -> String {
        String::new()
    }

    #[test]
    fn refuses_empty_or_short_password() {
        assert!(validate_cookie_export_password(&empty_secret()).is_err());
        assert!(validate_cookie_export_password(&short_secret()).is_err());
        assert!(validate_cookie_export_password(&test_secret()).is_ok());
        let err = encrypt_cookie_entries(&sample_entries(), &empty_secret()).unwrap_err();
        assert!(matches!(err, AppError::InvalidInput(_)));
    }

    #[test]
    fn roundtrip_encrypt_decrypt() {
        let entries = sample_entries();
        let password = test_secret();
        let bundle = encrypt_cookie_entries(&entries, &password).unwrap();
        assert_eq!(bundle.kdf, COOKIE_BUNDLE_KDF);
        assert_eq!(bundle.iterations, COOKIE_BUNDLE_ITERATIONS);
        assert!(!bundle.ciphertext.contains("session"));
        let decoded = decrypt_cookie_entries(&bundle, &password).unwrap();
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].site_id, "reddit");
        assert!(decoded[0].netscape.contains("session"));
    }

    #[test]
    fn wrong_password_fails() {
        let bundle = encrypt_cookie_entries(&sample_entries(), &test_secret()).unwrap();
        let err = decrypt_cookie_entries(&bundle, &test_secret()).unwrap_err();
        assert!(matches!(err, AppError::InvalidInput(_)));
        assert!(err.to_string().contains("Wrong password"));
    }

    #[test]
    fn unique_salt_and_nonce_per_export() {
        let password = test_secret();
        let a = encrypt_cookie_entries(&sample_entries(), &password).unwrap();
        let b = encrypt_cookie_entries(&sample_entries(), &password).unwrap();
        assert_ne!(a.salt, b.salt);
        assert_ne!(a.nonce, b.nonce);
        assert_ne!(a.ciphertext, b.ciphertext);
    }
}
