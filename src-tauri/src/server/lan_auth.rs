//! R28 LAN scoped tokens: `read` vs `admin` allowlists and credential snapshot.

use crate::models::{AppSettings, LanTokenScope};
use axum::http::Method;

/// Active bearer secrets and their scopes for one LAN server generation.
#[derive(Debug, Clone, Default)]
pub struct LanAuthSnapshot {
    /// `(token, scope)` for non-revoked credentials. Primary `lan_token` is always Admin.
    pub entries: Vec<(String, LanTokenScope)>,
}

impl LanAuthSnapshot {
    pub fn resolve(&self, secret: &str) -> Option<LanTokenScope> {
        if secret.is_empty() {
            return None;
        }
        self.entries
            .iter()
            .find(|(tok, _)| tok == secret)
            .map(|(_, scope)| scope.clone())
    }

    pub fn fingerprint(&self) -> String {
        let mut parts: Vec<String> = self
            .entries
            .iter()
            .map(|(t, s)| {
                let scope = match s {
                    LanTokenScope::Read => "r",
                    LanTokenScope::Admin => "a",
                };
                format!("{scope}:{}", &t[..t.len().min(8)])
            })
            .collect();
        parts.sort();
        parts.join("|")
    }
}

/// Build the live credential set from settings (legacy `lan_token` = admin).
pub fn build_lan_auth_snapshot(settings: &AppSettings) -> LanAuthSnapshot {
    let mut entries = Vec::new();
    if let Some(t) = settings
        .lan_token
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        entries.push((t.to_string(), LanTokenScope::Admin));
    }
    for rec in &settings.lan_tokens {
        if rec.revoked_at.is_some() {
            continue;
        }
        let tok = rec.token.trim();
        if tok.is_empty() {
            continue;
        }
        if entries.iter().any(|(existing, _)| existing == tok) {
            continue;
        }
        entries.push((tok.to_string(), rec.scope.clone()));
    }
    LanAuthSnapshot { entries }
}

/// Routes a `read`-scoped LAN token may call (GET/HEAD only).
/// Broader than [`super::loopback_route_allowed`] — includes browse/library lists.
pub fn read_scope_allowed(method: &Method, path: &str) -> bool {
    if !matches!(*method, Method::GET | Method::HEAD) {
        return false;
    }
    if path == "/api/health" {
        return true;
    }
    // Media / stream (loopback parity)
    if path == "/api/files/stream"
        || path == "/api/media/proxy"
        || path == "/api/media/stream-url"
        || path == "/api/media/subtitles"
        || path == "/api/media/subtitles/vtt"
    {
        return true;
    }
    if path.starts_with("/api/scenes/")
        && (path.ends_with("/media")
            || path.ends_with("/thumb")
            || path.ends_with("/storyboard")
            || path.ends_with("/subtitles")
            || path.contains("/subtitles/")
            || path.ends_with("/watch")
            || path.ends_with("/suggest-tags"))
    {
        return true;
    }

    // Exact list/detail GET allowlist
    const EXACT: &[&str] = &[
        "/api/sites",
        "/api/scenes",
        "/api/performers",
        "/api/tags",
        "/api/studios",
        "/api/collections",
        "/api/duplicates",
        "/api/files",
        "/api/downloads",
        "/api/library/metadata-export",
        "/api/library/orphans",
        "/api/library/thumb-cache",
        "/api/library/storage-stats",
        "/api/library/ffmpeg-status",
        "/api/library/watched-urls",
        "/api/watch-progress",
        "/api/saved-searches",
        "/api/watchlist/status",
        "/api/diagnostics",
        "/api/system/versions",
        "/api/network/info",
        "/api/stashbox/endpoints",
        "/api/stashbox/unenriched",
        "/api/sites/pornhub/categories",
        "/api/settings/backup",
    ];
    if EXACT.contains(&path) {
        return true;
    }

    // Prefix patterns for nested GETs
    if path.starts_with("/api/sites/") && path.ends_with("/browse") {
        return true;
    }
    if path.starts_with("/api/sites/") && path.ends_with("/categories") {
        return true;
    }
    if path.starts_with("/api/scenes/") {
        // GET /api/scenes/{id} — single segment after /api/scenes/
        let rest = &path["/api/scenes/".len()..];
        if !rest.is_empty() && !rest.contains('/') {
            return true;
        }
    }
    if path.starts_with("/api/performers/") {
        let rest = &path["/api/performers/".len()..];
        if !rest.is_empty() && !rest.contains('/') {
            return true;
        }
    }
    if path.starts_with("/api/tags/") {
        let rest = &path["/api/tags/".len()..];
        if !rest.is_empty() && !rest.contains('/') {
            return true;
        }
    }
    if path.starts_with("/api/studios/") && path.ends_with("/scenes") {
        return true;
    }
    if path.starts_with("/api/collections/") {
        return true;
    }
    if path.starts_with("/api/watch-progress/") {
        return true;
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{LanTokenRecord, LanTokenScope};

    #[test]
    fn snapshot_includes_primary_as_admin() {
        let mut settings = AppSettings::default();
        settings.lan_token = Some("primarytok".into());
        let snap = build_lan_auth_snapshot(&settings);
        assert_eq!(snap.resolve("primarytok"), Some(LanTokenScope::Admin));
        assert_eq!(snap.resolve("missing"), None);
    }

    #[test]
    fn snapshot_skips_revoked_and_dedupes_primary() {
        let mut settings = AppSettings::default();
        settings.lan_token = Some("primarytok".into());
        settings.lan_tokens = vec![
            LanTokenRecord {
                id: "1".into(),
                label: "TV".into(),
                scope: LanTokenScope::Read,
                token: "readtok".into(),
                created_at: "2026-01-01T00:00:00Z".into(),
                revoked_at: None,
            },
            LanTokenRecord {
                id: "2".into(),
                label: "gone".into(),
                scope: LanTokenScope::Admin,
                token: "dead".into(),
                created_at: "2026-01-01T00:00:00Z".into(),
                revoked_at: Some("2026-01-02T00:00:00Z".into()),
            },
            LanTokenRecord {
                id: "3".into(),
                label: "dup".into(),
                scope: LanTokenScope::Read,
                token: "primarytok".into(),
                created_at: "2026-01-01T00:00:00Z".into(),
                revoked_at: None,
            },
        ];
        let snap = build_lan_auth_snapshot(&settings);
        assert_eq!(snap.resolve("readtok"), Some(LanTokenScope::Read));
        assert_eq!(snap.resolve("dead"), None);
        assert_eq!(snap.resolve("primarytok"), Some(LanTokenScope::Admin));
        assert_eq!(snap.entries.len(), 2);
    }

    #[test]
    fn read_scope_allows_browse_and_media() {
        assert!(read_scope_allowed(&Method::GET, "/api/scenes"));
        assert!(read_scope_allowed(&Method::GET, "/api/scenes/abc"));
        assert!(read_scope_allowed(&Method::GET, "/api/scenes/abc/media"));
        assert!(read_scope_allowed(&Method::HEAD, "/api/scenes/abc/thumb"));
        assert!(read_scope_allowed(
            &Method::GET,
            "/api/scenes/abc/subtitles"
        ));
        assert!(read_scope_allowed(
            &Method::GET,
            "/api/scenes/abc/subtitles/en"
        ));
        assert!(read_scope_allowed(&Method::GET, "/api/media/subtitles"));
        assert!(read_scope_allowed(&Method::GET, "/api/sites"));
        assert!(read_scope_allowed(
            &Method::GET,
            "/api/sites/chaturbate/browse"
        ));
        assert!(read_scope_allowed(&Method::GET, "/api/downloads"));
        assert!(read_scope_allowed(&Method::GET, "/api/files/stream"));
    }

    #[test]
    fn read_scope_denies_mutations_and_secrets() {
        assert!(!read_scope_allowed(&Method::POST, "/api/downloads"));
        assert!(!read_scope_allowed(&Method::GET, "/api/settings"));
        assert!(!read_scope_allowed(&Method::GET, "/api/cookies"));
        assert!(!read_scope_allowed(&Method::DELETE, "/api/scenes/abc"));
        assert!(!read_scope_allowed(&Method::POST, "/api/library/scan"));
        assert!(!read_scope_allowed(
            &Method::POST,
            "/api/media/record-livestream"
        ));
    }
}
