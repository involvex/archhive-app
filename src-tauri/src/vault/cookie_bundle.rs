//! Password-wrapped cookie export (R50).
//!
//! Portable cookie bundles are encrypted with AES-256-GCM. The key is derived
//! from the user password with PBKDF2-HMAC-SHA256 so a stolen backup file is
//! not usable without the password. Uses only crates already in the tree
//! (`aes-gcm`, `sha2`, `rand`).

use crate::error::{AppError, AppResult};
use crate::models::{CookieBackupEntry, EncryptedCookieBundle};
use aes_gcm::{
    aead::{Aead, AeadCore, KeyInit, OsRng},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use rand::RngCore;
use sha2::{Digest, Sha256};

pub const COOKIE_BUNDLE_KDF: &str = "pbkdf2-hmac-sha256";
pub const COOKIE_BUNDLE_ITERATIONS: u32 = 120_000;
pub const COOKIE_EXPORT_MIN_PASSWORD_LEN: usize = 8;

const SALT_LEN: usize = 16;
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const SHA256_BLOCK: usize = 64;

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
    let mut salt = [0u8; SALT_LEN];
    OsRng.fill_bytes(&mut salt);
    let key = pbkdf2_hmac_sha256(password.as_bytes(), &salt, COOKIE_BUNDLE_ITERATIONS);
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

    let key = pbkdf2_hmac_sha256(password.as_bytes(), &salt, bundle.iterations);
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|e| AppError::Other(format!("cookie bundle cipher: {e}")))?;
    let nonce = Nonce::from_slice(&nonce_bytes);
    let plain = cipher
        .decrypt(nonce, ciphertext.as_ref())
        .map_err(|_| AppError::InvalidInput("Wrong password or corrupt cookie bundle".into()))?;
    serde_json::from_slice(&plain)
        .map_err(|_| AppError::InvalidInput("Wrong password or corrupt cookie bundle".into()))
}

fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut key_block = [0u8; SHA256_BLOCK];
    if key.len() > SHA256_BLOCK {
        let hashed = Sha256::digest(key);
        key_block[..KEY_LEN].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; SHA256_BLOCK];
    let mut opad = [0x5cu8; SHA256_BLOCK];
    for i in 0..SHA256_BLOCK {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message);
    let inner_hash = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    outer.finalize().into()
}

fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; KEY_LEN] {
    // Single block is enough for a 32-byte AES-256 key (PBKDF2 block index 1).
    let mut block = Vec::with_capacity(salt.len() + 4);
    block.extend_from_slice(salt);
    block.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac_sha256(password, &block);
    let mut out = u;
    for _ in 1..iterations {
        u = hmac_sha256(password, &u);
        for i in 0..KEY_LEN {
            out[i] ^= u[i];
        }
    }
    out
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

    #[test]
    fn refuses_empty_or_short_password() {
        assert!(validate_cookie_export_password("").is_err());
        assert!(validate_cookie_export_password("short").is_err());
        assert!(validate_cookie_export_password("long-enough").is_ok());
        let err = encrypt_cookie_entries(&sample_entries(), "").unwrap_err();
        assert!(matches!(err, AppError::InvalidInput(_)));
    }

    #[test]
    fn roundtrip_encrypt_decrypt() {
        let entries = sample_entries();
        let bundle = encrypt_cookie_entries(&entries, "correct-horse").unwrap();
        assert_eq!(bundle.kdf, COOKIE_BUNDLE_KDF);
        assert_eq!(bundle.iterations, COOKIE_BUNDLE_ITERATIONS);
        assert!(!bundle.ciphertext.contains("session"));
        let decoded = decrypt_cookie_entries(&bundle, "correct-horse").unwrap();
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].site_id, "reddit");
        assert!(decoded[0].netscape.contains("session"));
    }

    #[test]
    fn wrong_password_fails() {
        let bundle = encrypt_cookie_entries(&sample_entries(), "correct-horse").unwrap();
        let err = decrypt_cookie_entries(&bundle, "wrong-password").unwrap_err();
        assert!(matches!(err, AppError::InvalidInput(_)));
        assert!(err.to_string().contains("Wrong password"));
    }

    #[test]
    fn unique_salt_and_nonce_per_export() {
        let a = encrypt_cookie_entries(&sample_entries(), "correct-horse").unwrap();
        let b = encrypt_cookie_entries(&sample_entries(), "correct-horse").unwrap();
        assert_ne!(a.salt, b.salt);
        assert_ne!(a.nonce, b.nonce);
        assert_ne!(a.ciphertext, b.ciphertext);
    }

    #[test]
    fn pbkdf2_is_deterministic_for_known_input() {
        let a = pbkdf2_hmac_sha256(b"password", b"salt", 2);
        let b = pbkdf2_hmac_sha256(b"password", b"salt", 2);
        assert_eq!(a, b);
        let c = pbkdf2_hmac_sha256(b"password", b"other", 2);
        assert_ne!(a, c);
    }
}
