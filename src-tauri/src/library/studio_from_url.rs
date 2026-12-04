//! Derive a denormalized `scenes.studio_name` from a source URL domain (R20).
//!
//! Aggregate / UGC / live / custom sites are skipped so we do not invent a
//! "YouTube" studio for every uploader channel.

use crate::sites::registry::SiteRegistry;

/// Site ids where the domain is not a useful studio brand (multi-uploader / live / custom).
pub const AGGREGATE_SITE_ALLOWLIST: &[&str] = &[
    "youtube",
    "tiktok",
    "twitter",
    "instagram",
    "reddit",
    "redgifs",
    "chaturbate",
    "stripchat",
    "camsfinder",
    "camgirlfinder",
    "custom",
    "generic_ytdlp",
];

/// Return a studio label for tube-style sites, or `None` for aggregates / unknown.
pub fn studio_from_source_url(url: &str, registry: &SiteRegistry) -> Option<String> {
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    let site_id = registry.detect(url)?;
    if AGGREGATE_SITE_ALLOWLIST
        .iter()
        .any(|id| id.eq_ignore_ascii_case(&site_id))
    {
        return None;
    }
    let adapter = registry.get(&site_id)?;
    let name = adapter.display_name().trim();
    if name.is_empty() || name.eq_ignore_ascii_case("Custom URL") {
        return None;
    }
    let base = adapter.base_url().trim();
    if base.is_empty() {
        return None;
    }
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pornhub_becomes_studio() {
        let reg = SiteRegistry::new();
        let name = studio_from_source_url("https://www.pornhub.com/view_video.php?viewkey=x", &reg);
        assert_eq!(name.as_deref(), Some("PornHub"));
    }

    #[test]
    fn youtube_skipped() {
        let reg = SiteRegistry::new();
        assert!(studio_from_source_url("https://www.youtube.com/watch?v=abc", &reg).is_none());
    }

    #[test]
    fn reddit_skipped() {
        let reg = SiteRegistry::new();
        assert!(studio_from_source_url("https://www.reddit.com/r/foo/comments/x", &reg).is_none());
    }

    #[test]
    fn xvideos_becomes_studio() {
        let reg = SiteRegistry::new();
        let name = studio_from_source_url("https://www.xvideos.com/video123/foo", &reg);
        assert_eq!(name.as_deref(), Some("XVIDEOS"));
    }
}
