mod cookie_bundle;

pub use cookie_bundle::{
    decrypt_cookie_entries, encrypt_cookie_entries, validate_cookie_export_password,
};

use crate::error::{AppError, AppResult};
use aes_gcm::{
    aead::{Aead, AeadCore, KeyInit, OsRng},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::Utc;
use rusqlite::params;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CookieSiteInfo {
    pub site_id: String,
    pub updated_at: String,
}

pub struct CookieVault {
    conn: Arc<Mutex<rusqlite::Connection>>,
    cipher: Aes256Gcm,
    cookie_dir: PathBuf,
}

impl CookieVault {
    pub fn new(data_dir: PathBuf, conn: Arc<Mutex<rusqlite::Connection>>) -> AppResult<Self> {
        let cookie_dir = data_dir.join("cookies");
        std::fs::create_dir_all(&cookie_dir)?;
        let key_path = data_dir.join("vault.key");
        let key = load_or_create_key(&key_path)?;
        let cipher = Aes256Gcm::new_from_slice(&key)
            .map_err(|e| AppError::Other(format!("cipher init: {e}")))?;
        // Generic encrypted secret store (stash-box API keys). Created lazily
        // here as well as in MIGRATION_018 so old vaults self-heal.
        if let Ok(guard) = conn.lock() {
            let _ = guard.execute_batch(
                "CREATE TABLE IF NOT EXISTS vault_secrets (
                    key TEXT PRIMARY KEY,
                    encrypted_data BLOB NOT NULL,
                    updated_at TEXT NOT NULL
                )",
            );
        }
        Ok(Self {
            conn,
            cipher,
            cookie_dir,
        })
    }

    pub fn list_sites(&self) -> AppResult<Vec<CookieSiteInfo>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt =
            conn.prepare("SELECT site_id, updated_at FROM site_cookies ORDER BY site_id")?;
        let rows = stmt.query_map([], |row| {
            Ok(CookieSiteInfo {
                site_id: row.get(0)?,
                updated_at: row.get(1)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    pub fn save_cookies(&self, site_id: &str, netscape_cookies: &str) -> AppResult<()> {
        // Normalize pasted exports (e.g. wrong TRUE/FALSE tailmatch flag) so
        // strict parsers like Python's http.cookiejar accept the file.
        let site_id = validate_site_id(site_id)?;
        let normalized = normalize_netscape(netscape_cookies);
        let encrypted = self.encrypt(normalized.as_bytes())?;
        let path = self.cookie_file_path(site_id)?;
        std::fs::write(&path, &normalized)?;
        let now = Utc::now().to_rfc3339();
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "INSERT INTO site_cookies (site_id, encrypted_data, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(site_id) DO UPDATE SET encrypted_data = excluded.encrypted_data, updated_at = excluded.updated_at",
            params![site_id, encrypted, now],
        )?;
        Ok(())
    }

    pub fn delete_cookies(&self, site_id: &str) -> AppResult<()> {
        let site_id = validate_site_id(site_id)?;
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "DELETE FROM site_cookies WHERE site_id = ?1",
            params![site_id],
        )?;
        let path = self.cookie_file_path(site_id)?;
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        Ok(())
    }

    pub fn cookie_file_path(&self, site_id: &str) -> AppResult<PathBuf> {
        let site_id = validate_site_id(site_id)?;
        Ok(self.cookie_dir.join(format!("{site_id}.txt")))
    }

    pub fn cookie_file_for_site(&self, site_id: &str) -> Option<PathBuf> {
        let path = self.cookie_file_path(site_id).ok()?;
        if !path.exists() {
            return None;
        }
        // Self-heal files saved before normalization existed.
        if let Ok(raw) = std::fs::read_to_string(&path) {
            let fixed = normalize_netscape(&raw);
            if fixed != raw {
                let _ = std::fs::write(&path, fixed);
            }
        }
        Some(path)
    }

    fn site_cookie_text(&self, site_id: &str) -> AppResult<Option<String>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let blob: Option<Vec<u8>> = conn
            .query_row(
                "SELECT encrypted_data FROM site_cookies WHERE site_id = ?1",
                params![site_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(blob) = blob else {
            return Ok(None);
        };
        let plain = self.decrypt(&blob)?;
        let text = String::from_utf8(plain).map_err(|e| AppError::Other(e.to_string()))?;
        Ok(Some(text))
    }

    pub fn cookie_header(&self, site_id: &str) -> AppResult<Option<String>> {
        Ok(self
            .site_cookie_text(site_id)?
            .map(|text| netscape_to_header(&text)))
    }

    /// Cookie header restricted to cookies whose Netscape domain matches
    /// `host` (exact or parent domain, e.g. `.chaturbate.com` for
    /// `chaturbate.com`).
    ///
    /// Vault entries can end up carrying cookies from other domains (a
    /// merged import, or yt-dlp writing an unrelated site's jar back into
    /// the file). Forwarding those to a CDN bloats the Cookie header until
    /// the edge rejects the request with HTTP 431, and leaks cookies across
    /// sites. Filter by host before attaching a vault cookie to a request.
    pub fn cookie_header_for_host(&self, site_id: &str, host: &str) -> AppResult<Option<String>> {
        let Some(text) = self.site_cookie_text(site_id)? else {
            return Ok(None);
        };
        let header = netscape_to_header_for_host(&text, host);
        if header.is_empty() {
            Ok(None)
        } else {
            Ok(Some(header))
        }
    }

    /// Decrypt and return Netscape cookie file contents for one site.
    pub fn export_netscape(&self, site_id: &str) -> AppResult<Option<String>> {
        let site_id = validate_site_id(site_id)?;
        // Prefer plaintext sidecar (already normalized for yt-dlp).
        let path = self.cookie_file_path(site_id)?;
        if path.exists() {
            let text = std::fs::read_to_string(&path)?;
            return Ok(Some(normalize_netscape(&text)));
        }
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let blob: Option<Vec<u8>> = conn
            .query_row(
                "SELECT encrypted_data FROM site_cookies WHERE site_id = ?1",
                params![site_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(blob) = blob else {
            return Ok(None);
        };
        let plain = self.decrypt(&blob)?;
        let text = String::from_utf8(plain).map_err(|e| AppError::Other(e.to_string()))?;
        Ok(Some(normalize_netscape(&text)))
    }

    /// Export all vault sites as Netscape text (portable across devices).
    pub fn export_all_netscape(&self) -> AppResult<Vec<crate::models::CookieBackupEntry>> {
        let sites = self.list_sites()?;
        let mut out = Vec::with_capacity(sites.len());
        for site in sites {
            if let Some(netscape) = self.export_netscape(&site.site_id)? {
                out.push(crate::models::CookieBackupEntry {
                    site_id: site.site_id,
                    netscape,
                });
            }
        }
        Ok(out)
    }

    /// Generic encrypted secret (stash-box API keys). Key format
    /// `stashbox:<endpoint-id>`; value is opaque text (never logged).
    pub fn set_secret(&self, key: &str, value: &str) -> AppResult<()> {
        let key = validate_secret_key(key)?;
        let encrypted = self.encrypt(value.as_bytes())?;
        let now = Utc::now().to_rfc3339();
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "INSERT INTO vault_secrets (key, encrypted_data, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET encrypted_data = excluded.encrypted_data, updated_at = excluded.updated_at",
            params![key, encrypted, now],
        )?;
        Ok(())
    }

    pub fn get_secret(&self, key: &str) -> AppResult<Option<String>> {
        let key = validate_secret_key(key)?;
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let blob: Option<Vec<u8>> = conn
            .query_row(
                "SELECT encrypted_data FROM vault_secrets WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        let Some(blob) = blob else {
            return Ok(None);
        };
        let plain = self.decrypt(&blob)?;
        String::from_utf8(plain)
            .map(Some)
            .map_err(|e| AppError::Other(e.to_string()))
    }

    pub fn delete_secret(&self, key: &str) -> AppResult<()> {
        let key = validate_secret_key(key)?;
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute("DELETE FROM vault_secrets WHERE key = ?1", params![key])?;
        Ok(())
    }

    fn encrypt(&self, plain: &[u8]) -> AppResult<Vec<u8>> {
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let ciphertext = self
            .cipher
            .encrypt(&nonce, plain)
            .map_err(|e| AppError::Other(format!("encrypt: {e}")))?;
        let mut out = nonce.to_vec();
        out.extend(ciphertext);
        Ok(out)
    }

    fn decrypt(&self, blob: &[u8]) -> AppResult<Vec<u8>> {
        if blob.len() < 12 {
            return Err(AppError::Other("invalid encrypted blob".into()));
        }
        let (nonce_bytes, ciphertext) = blob.split_at(12);
        let nonce = Nonce::from_slice(nonce_bytes);
        self.cipher
            .decrypt(nonce, ciphertext)
            .map_err(|e| AppError::Other(format!("decrypt: {e}")))
    }
}

/// Reject path separators / traversal so cookie files stay under `cookie_dir`.
fn validate_site_id(site_id: &str) -> AppResult<&str> {
    if site_id.is_empty()
        || !site_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(AppError::InvalidInput(format!(
            "Invalid site_id (use alphanumeric, '-', '_'): {site_id:?}"
        )));
    }
    Ok(site_id)
}

/// Vault secret keys are `namespace:id` (e.g. `stashbox:abc123`).
/// Allows URL-safe chars plus `:` `/` `.` for endpoint-derived ids.
fn validate_secret_key(key: &str) -> AppResult<&str> {
    if key.is_empty()
        || key.len() > 256
        || key.contains("..")
        || !key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '/' | '.' | '@'))
    {
        return Err(AppError::InvalidInput(format!(
            "Invalid secret key: {key:?}"
        )));
    }
    Ok(key)
}

/// Vault key for a stash-box endpoint id.
pub fn stashbox_secret_key(endpoint_id: &str) -> String {
    format!("stashbox:{endpoint_id}")
}

fn load_or_create_key(path: &PathBuf) -> AppResult<[u8; 32]> {
    if path.exists() {
        let encoded = std::fs::read_to_string(path)?;
        let bytes = STANDARD
            .decode(encoded.trim())
            .map_err(|e| AppError::Other(format!("key decode: {e}")))?;
        let key: [u8; 32] = bytes
            .try_into()
            .map_err(|_| AppError::Other("invalid vault key length".into()))?;
        return Ok(key);
    }
    let key = Aes256Gcm::generate_key(OsRng);
    std::fs::write(path, STANDARD.encode(key))?;
    Ok(key.into())
}

/// Netscape exports mark HttpOnly cookies as `#HttpOnly_<domain>\t...`; they
/// are real cookies (usually the login session), not comments.
const HTTP_ONLY_PREFIX: &str = "#HttpOnly_";

fn netscape_to_header(netscape: &str) -> String {
    netscape
        .lines()
        .map(|l| l.strip_prefix(HTTP_ONLY_PREFIX).unwrap_or(l))
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() >= 7 {
                Some(format!("{}={}", parts[5], parts[6]))
            } else {
                None
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// True when a Netscape cookie domain applies to `host`: the domain itself
/// or any subdomain of it (leading dot ignored, case-insensitive).
fn host_matches_cookie_domain(host: &str, cookie_domain: &str) -> bool {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let domain = cookie_domain
        .trim()
        .trim_start_matches('.')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty() || domain.is_empty() {
        return false;
    }
    host == domain || host.ends_with(&format!(".{domain}"))
}

/// Like [`netscape_to_header`], but keeps only cookies whose domain matches
/// `host` so unrelated cookies never ride along on a request.
fn netscape_to_header_for_host(netscape: &str, host: &str) -> String {
    netscape
        .lines()
        .map(|l| l.strip_prefix(HTTP_ONLY_PREFIX).unwrap_or(l))
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() >= 7 && host_matches_cookie_domain(host, parts[0]) {
                Some(format!("{}={}", parts[5], parts[6]))
            } else {
                None
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Normalize a Netscape cookie file so strict parsers accept it.
///
/// Python's http.cookiejar (used by yt-dlp `--cookies`) asserts
/// `domain_specified == initial_dot` and rejects the *whole file* on a
/// single mismatch. Browser extensions frequently export a leading-dot
/// domain with a FALSE flag (or vice versa); fix the flag to match the
/// domain instead of failing. Comments, blank lines, and cookie
/// name/value bytes are preserved verbatim (modulo CRLF newlines).
fn normalize_netscape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    for raw_line in text.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let trimmed = line.trim();
        let (http_only, line) = match line.strip_prefix(HTTP_ONLY_PREFIX) {
            Some(rest) => (true, rest),
            None => (false, line),
        };
        if trimmed.is_empty() || (!http_only && trimmed.starts_with('#')) {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let mut parts: Vec<&str> = line.split('\t').collect();
        if parts.len() == 7 {
            let domain = parts[0].trim();
            parts[0] = domain;
            if http_only {
                out.push_str(HTTP_ONLY_PREFIX);
            }
            parts[1] = if domain.starts_with('.') {
                "TRUE"
            } else {
                "FALSE"
            };
            out.push_str(&parts.join("\t"));
            out.push('\n');
        } else {
            if http_only {
                out.push_str(HTTP_ONLY_PREFIX);
            }
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        netscape_to_header, netscape_to_header_for_host, normalize_netscape, validate_secret_key,
        validate_site_id,
    };

    #[test]
    fn http_only_lines_are_cookies_not_comments() {
        let text = "# Netscape HTTP Cookie File\n#HttpOnly_.reddit.com\tFALSE\t/\tTRUE\t0\treddit_session\tabc\n.reddit.com\tTRUE\t/\tTRUE\t0\tcsv\t2\n";
        assert_eq!(netscape_to_header(text), "reddit_session=abc; csv=2");
        let fixed = normalize_netscape(text);
        assert!(fixed.contains("#HttpOnly_.reddit.com\tTRUE\t/\tTRUE\t0\treddit_session\tabc\n"));
        assert!(fixed.starts_with("# Netscape HTTP Cookie File\n"));
    }

    #[test]
    fn header_for_host_drops_foreign_domain_cookies() {
        let text = "# Netscape HTTP Cookie File
\
.stripchat.com\tTRUE\t/\tFALSE\t0\tstripchat_session\ts1
\
.stripchat.com\tTRUE\t/\tFALSE\t0\tcf_bm\tbig
\
#HttpOnly_.chaturbate.com\tTRUE\t/\tTRUE\t0\tsbr\tcb-session
\
.chaturbate.com\tTRUE\t/\tFALSE\t0\t__cf_bm\tcb-bm
";
        assert_eq!(
            netscape_to_header_for_host(text, "chaturbate.com"),
            "sbr=cb-session; __cf_bm=cb-bm"
        );
        assert_eq!(
            netscape_to_header_for_host(text, "www.chaturbate.com"),
            "sbr=cb-session; __cf_bm=cb-bm"
        );
        assert_eq!(
            netscape_to_header_for_host(text, "stripchat.com"),
            "stripchat_session=s1; cf_bm=big"
        );
        assert_eq!(netscape_to_header_for_host(text, "notchaturbate.com"), "");
        assert_eq!(
            netscape_to_header_for_host(text, "edge.example.mmcdn.com"),
            ""
        );
    }

    #[test]
    fn rejects_path_traversal_site_ids() {
        assert!(validate_site_id("../etc").is_err());
        assert!(validate_site_id("foo/bar").is_err());
        assert!(validate_site_id("foo\\bar").is_err());
        assert!(validate_site_id("").is_err());
        assert!(validate_site_id("pornhub").is_ok());
        assert!(validate_site_id("you_porn").is_ok());
        assert!(validate_site_id("x-videos").is_ok());
    }

    #[test]
    fn fixes_dot_domain_with_false_flag() {
        let input = ".de.pornhub.com\tFALSE\t/\tFALSE\t0\trp\t3010639425:jfru6D4+gJg=\n";
        let out = normalize_netscape(input);
        assert_eq!(
            out,
            ".de.pornhub.com\tTRUE\t/\tFALSE\t0\trp\t3010639425:jfru6D4+gJg=\n"
        );
    }

    #[test]
    fn fixes_bare_domain_with_true_flag() {
        let input = "pornhub.com\tTRUE\t/\tFALSE\t0\tname\tvalue\n";
        let out = normalize_netscape(input);
        assert_eq!(out, "pornhub.com\tFALSE\t/\tFALSE\t0\tname\tvalue\n");
    }

    #[test]
    fn preserves_valid_lines_comments_and_values() {
        let input =
            "# HTTP Cookie File\n\n.example.com\tTRUE\t/\tTRUE\t1893456000\tsess\ta+b=c:d;\n";
        assert_eq!(normalize_netscape(input), input);
    }

    #[test]
    fn strips_crlf() {
        let input = ".example.com\tFALSE\t/\tFALSE\t0\tn\tv\r\n";
        assert_eq!(
            normalize_netscape(input),
            ".example.com\tTRUE\t/\tFALSE\t0\tn\tv\n"
        );
    }

    #[test]
    fn validates_secret_keys() {
        assert!(validate_secret_key("stashbox:abc123").is_ok());
        assert!(validate_secret_key("stashbox:https://stashdb.org/graphql").is_ok());
        assert!(validate_secret_key("../etc").is_err());
        assert!(validate_secret_key("").is_err());
        assert!(validate_secret_key("a b").is_err());
    }
}
