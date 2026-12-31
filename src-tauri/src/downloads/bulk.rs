/// Classify URLs for bulk import (mirrors frontend `parseBulkUrls.ts`).

pub fn is_browse_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url.trim()) else {
        return false;
    };
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return false;
    }
    let path = parsed.path().to_lowercase();
    if path.contains("/search") || path.contains("/channel/") || path.contains("/channels/") {
        return true;
    }
    if parsed.query_pairs().any(|(k, _)| k == "query") {
        return true;
    }
    false
}

fn file_url_has_video_ext(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url.trim()) else {
        return false;
    };
    if parsed.scheme() != "file" {
        return false;
    }
    let path = parsed.path().to_ascii_lowercase();
    crate::library::watch::DEFAULT_EXTENSIONS
        .iter()
        .any(|ext| path.ends_with(&format!(".{ext}")))
}

/// Resolve a `file:` URL to a local video path. `content:` URIs are not files.
/// Returns `None` when this OS cannot materialize the path (Windows vs Android).
pub fn local_media_path(url: &str) -> Option<std::path::PathBuf> {
    if !file_url_has_video_ext(url) {
        return None;
    }
    url::Url::parse(url.trim()).ok()?.to_file_path().ok()
}

pub fn is_local_media_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.to_ascii_lowercase().starts_with("content://") {
        return true;
    }
    file_url_has_video_ext(trimmed)
}

pub fn is_likely_video_url(url: &str) -> bool {
    if is_local_media_url(url) {
        return true;
    }
    let Ok(parsed) = url::Url::parse(url.trim()) else {
        return false;
    };
    if is_browse_url(url) {
        return false;
    }
    let path = parsed.path().to_lowercase();
    let host = parsed.host_str().unwrap_or("").to_lowercase();
    if path.contains("/watch") || path.contains("/video") {
        return true;
    }
    if host.contains("youtu.be") {
        return true;
    }
    if host.contains("youtube.com") && parsed.query_pairs().any(|(k, _)| k == "v") {
        return true;
    }
    if host.contains("redgifs.com") && path.len() > 1 {
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_file_urls_count_as_video() {
        assert!(is_likely_video_url(
            "file:///data/user/0/com.archhive.app/cache/view-share/clip.mp4"
        ));
        assert!(is_local_media_url("file:///tmp/clip.webm"));
        assert!(!is_local_media_url("file:///tmp/notes.txt"));
        assert!(!is_browse_url("file:///tmp/search/clip.mp4"));
    }

    #[test]
    fn content_uris_are_local_but_not_file_paths() {
        assert!(is_local_media_url("content://media/external/video/1"));
        assert!(local_media_path("content://media/external/video/1").is_none());
    }

    #[test]
    fn http_watch_urls_still_classify() {
        assert!(is_likely_video_url("https://example.com/watch/123"));
        assert!(is_browse_url("https://example.com/search?q=a"));
    }
}
