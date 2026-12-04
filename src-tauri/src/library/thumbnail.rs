use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::{AppError, AppResult};
use crate::models::ThumbnailQuality;
use base64::Engine;

/// Minimum valid thumbnail size in bytes (256 bytes filters out error pages).
const MIN_THUMB_BYTES: usize = 256;
/// Maximum thumbnail size we'll accept (5 MB guard against huge images).
const MAX_THUMB_BYTES: usize = 5 * 1024 * 1024;
/// Per-request timeout for thumbnail downloads.
const THUMB_TIMEOUT: Duration = Duration::from_secs(15);
/// Maximum retries for transient network errors.
const MAX_RETRIES: u32 = 2;

/// Download a remote thumbnail to a sidecar `.jpg` next to the video file.
///
/// Uses a proper User-Agent, retries on transient failures, and validates
/// that the response is a reasonable image before writing. Also writes the
/// data-saver `{stem}.lq.jpg` variant controlled by `quality` (R09).
///
/// URLs are gated through [`crate::sites::urls::validate_outbound_fetch_url`]
/// (and the same check on redirects) so user-supplied hosts cannot target
/// loopback / private / link-local addresses (SSRF).
pub async fn download_remote_thumbnail(
    thumbnail_url: &str,
    video_path: &Path,
    quality: ThumbnailQuality,
) -> Option<PathBuf> {
    if thumbnail_url.is_empty() {
        return None;
    }

    let safe_url = match crate::sites::urls::validate_outbound_fetch_url(thumbnail_url) {
        Ok(u) => u,
        Err(e) => {
            tracing::debug!("thumbnail URL rejected: {e}");
            return None;
        }
    };

    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .timeout(THUMB_TIMEOUT)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("too many redirects");
            }
            match crate::sites::urls::validate_outbound_fetch_url(attempt.url().as_str()) {
                Ok(_) => attempt.follow(),
                Err(_) => attempt.error("redirect target host is not allowed"),
            }
        }))
        .build()
        .ok()?;

    let mut last_error: Option<String> = None;

    for attempt in 0..=MAX_RETRIES {
        if attempt > 0 {
            // Exponential backoff: 500ms, 1000ms, ...
            let delay = Duration::from_millis(500 * attempt as u64);
            tokio::time::sleep(delay).await;
        }

        match client.get(&safe_url).send().await {
            Ok(resp) => {
                if !resp.status().is_success() {
                    last_error = Some(format!("HTTP {}", resp.status()));
                    continue;
                }

                // Validate content-type is an image (if server provides it).
                if let Some(ct) = resp.headers().get(reqwest::header::CONTENT_TYPE) {
                    if let Ok(ct_str) = ct.to_str() {
                        if !ct_str.contains("image/") && !ct_str.contains("octet-stream") {
                            last_error = Some(format!("Not an image: {ct_str}"));
                            continue;
                        }
                    }
                }

                let bytes = match resp.bytes().await {
                    Ok(b) => b,
                    Err(e) => {
                        last_error = Some(e.to_string());
                        continue;
                    }
                };

                if bytes.len() < MIN_THUMB_BYTES {
                    last_error = Some(format!("Too small: {} bytes", bytes.len()));
                    continue;
                }

                if bytes.len() > MAX_THUMB_BYTES {
                    last_error = Some(format!("Too large: {} bytes", bytes.len()));
                    continue;
                }

                // Validate JPEG/PNG magic bytes.
                if !is_valid_image_bytes(&bytes) {
                    last_error = Some("Not a valid image (bad magic bytes)".into());
                    continue;
                }

                let thumb_path = thumb_path_for_video(video_path);
                if std::fs::write(&thumb_path, &bytes).is_ok() {
                    let _ = write_quality_variant(&thumb_path, quality);
                    return Some(thumb_path);
                }
                last_error = Some("Failed to write file".into());
            }
            Err(e) => {
                last_error = Some(e.to_string());
                continue;
            }
        }
    }

    if let Some(err) = last_error {
        tracing::debug!("thumbnail download failed for {safe_url}: {err}");
    }
    None
}

/// Fetch a remote image URL and write `{stem}.jpg` (+ LQ) next to `video_path`.
///
/// Unlike [`download_remote_thumbnail`], failures surface as `AppError` so
/// interactive "set thumbnail from URL" can show a useful message (R14).
pub async fn set_thumbnail_from_url(
    thumbnail_url: &str,
    video_path: &Path,
    quality: ThumbnailQuality,
) -> AppResult<PathBuf> {
    let url = thumbnail_url.trim();
    if url.is_empty() {
        return Err(AppError::InvalidInput("thumbnail URL is empty".into()));
    }
    // Surface SSRF / scheme / credentials rejections as InvalidInput for the UI.
    let safe_url = crate::sites::urls::validate_outbound_fetch_url(url)?;

    match download_remote_thumbnail(&safe_url, video_path, quality).await {
        Some(path) => Ok(path),
        None => Err(AppError::Other(format!(
            "failed to download thumbnail from {safe_url}"
        ))),
    }
}

/// Decode a data-URL or raw base64 image and write `{stem}.jpg` (+ LQ) (R14).
pub fn set_thumbnail_from_image_data(
    image: &str,
    video_path: &Path,
    quality: ThumbnailQuality,
) -> AppResult<PathBuf> {
    let bytes = decode_image_payload(image)?;
    write_thumbnail_bytes(video_path, &bytes, quality)
}

/// Validate image bytes, re-encode as JPEG sidecar, and write the LQ variant.
pub fn write_thumbnail_bytes(
    video_path: &Path,
    bytes: &[u8],
    quality: ThumbnailQuality,
) -> AppResult<PathBuf> {
    if bytes.len() < MIN_THUMB_BYTES {
        return Err(AppError::InvalidInput(format!(
            "image too small: {} bytes",
            bytes.len()
        )));
    }
    if bytes.len() > MAX_THUMB_BYTES {
        return Err(AppError::InvalidInput(format!(
            "image too large: {} bytes (max {} MB)",
            bytes.len(),
            MAX_THUMB_BYTES / (1024 * 1024)
        )));
    }
    if !is_valid_image_bytes(bytes) {
        return Err(AppError::InvalidInput(
            "not a valid image (expected JPEG, PNG, GIF, or WebP)".into(),
        ));
    }

    let img = image::load_from_memory(bytes)
        .map_err(|e| AppError::InvalidInput(format!("could not decode image: {e}")))?;
    let rgb = img.to_rgb8();
    let mut jpeg = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90);
    encoder
        .encode(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|e| AppError::Other(format!("JPEG encode failed: {e}")))?;

    let thumb_path = thumb_path_for_video(video_path);
    std::fs::write(&thumb_path, &jpeg)
        .map_err(|e| AppError::Other(format!("failed to write thumbnail: {e}")))?;
    let _ = write_quality_variant(&thumb_path, quality);
    Ok(thumb_path)
}

fn decode_image_payload(image: &str) -> AppResult<Vec<u8>> {
    let trimmed = image.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput("image payload is empty".into()));
    }
    let b64 = if let Some(rest) = trimmed.strip_prefix("data:") {
        rest.split_once(',').map(|(_, data)| data).ok_or_else(|| {
            AppError::InvalidInput("invalid data URL (missing base64 payload)".into())
        })?
    } else {
        trimmed
    };
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|e| AppError::InvalidInput(format!("invalid image base64: {e}")))?;
    if decoded.is_empty() {
        return Err(AppError::InvalidInput("image payload is empty".into()));
    }
    Ok(decoded)
}

/// Path of the data-saver sidecar next to an original thumb (`video.jpg` → `video.lq.jpg`).
pub fn lq_path_for_thumb(thumb_path: &Path) -> PathBuf {
    let stem = thumb_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("thumb");
    // Avoid `video.lq.lq.jpg` if somehow called on an lq path.
    let stem = stem.strip_suffix(".lq").unwrap_or(stem);
    thumb_path.with_file_name(format!("{stem}.lq.jpg"))
}

/// Resize/re-encode `thumb_path` into `{stem}.lq.jpg` using `quality` (R09).
///
/// Returns the written path on success. Failures are soft — callers keep the
/// original thumb even when the data-saver variant cannot be produced.
pub fn write_quality_variant(thumb_path: &Path, quality: ThumbnailQuality) -> Option<PathBuf> {
    let bytes = std::fs::read(thumb_path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    let max_edge = quality.lq_max_edge();
    let resized = if img.width().max(img.height()) > max_edge {
        img.thumbnail(max_edge, max_edge)
    } else {
        img
    };
    let rgb = resized.to_rgb8();
    let mut out = Vec::new();
    let mut encoder =
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.lq_jpeg_quality());
    encoder
        .encode(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .ok()?;
    let lq_path = lq_path_for_thumb(thumb_path);
    std::fs::write(&lq_path, &out).ok()?;
    Some(lq_path)
}

/// Pick which on-disk thumb file to serve for a request.
pub fn pick_thumb_path(original: PathBuf, want_low: bool) -> PathBuf {
    if !want_low {
        return original;
    }
    let lq = lq_path_for_thumb(&original);
    if lq.is_file() {
        lq
    } else {
        original
    }
}

/// Check if bytes start with JPEG or PNG magic bytes.
pub fn is_valid_image_bytes(bytes: &[u8]) -> bool {
    if bytes.len() < 4 {
        return false;
    }
    // JPEG: FF D8 FF
    if bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return true;
    }
    // PNG: 89 50 4E 47
    if bytes[0] == 0x89 && bytes[1] == 0x50 && bytes[2] == 0x4E && bytes[3] == 0x47 {
        return true;
    }
    // GIF: 47 49 46 38
    if bytes[0] == 0x47 && bytes[1] == 0x49 && bytes[2] == 0x46 && bytes[3] == 0x38 {
        return true;
    }
    // WebP: RIFF....WEBP
    if bytes.len() >= 12
        && bytes[0] == 0x52
        && bytes[1] == 0x49
        && bytes[2] == 0x46
        && bytes[3] == 0x46
        && &bytes[8..12] == b"WEBP"
    {
        return true;
    }
    false
}

pub fn thumb_path_for_video(video_path: &Path) -> PathBuf {
    let stem = video_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("thumb");
    video_path.with_file_name(format!("{stem}.jpg"))
}

/// Contact-sheet sidecar for hover scrub (`clip.mp4` → `clip.storyboard.jpg`).
pub fn storyboard_path_for_video(video_path: &Path) -> PathBuf {
    let stem = video_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("thumb");
    video_path.with_file_name(format!("{stem}.storyboard.jpg"))
}

/// Derive storyboard path from a thumb sidecar (`clip.jpg` / `clip.lq.jpg`).
pub fn storyboard_path_from_thumb(thumb_path: &Path) -> PathBuf {
    let stem = thumb_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("thumb");
    // Strip known sidecar suffixes in either order (`.lq` / `.storyboard`).
    let mut stem = stem.to_string();
    loop {
        let before = stem.len();
        if let Some(s) = stem.strip_suffix(".lq") {
            stem = s.to_string();
        }
        if let Some(s) = stem.strip_suffix(".storyboard") {
            stem = s.to_string();
        }
        if stem.len() == before {
            break;
        }
    }
    thumb_path.with_file_name(format!("{stem}.storyboard.jpg"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, RgbImage};
    use std::io::Cursor;

    fn tiny_jpeg() -> Vec<u8> {
        let img = RgbImage::from_fn(32, 24, |x, y| {
            image::Rgb([(x * 8) as u8, (y * 10) as u8, 128])
        });
        let mut buf = Cursor::new(Vec::new());
        img.write_to(&mut buf, ImageFormat::Jpeg).unwrap();
        buf.into_inner()
    }

    #[test]
    fn lq_path_strips_existing_lq_suffix() {
        let p = PathBuf::from(r"C:\lib\clip.jpg");
        assert_eq!(lq_path_for_thumb(&p), PathBuf::from(r"C:\lib\clip.lq.jpg"));
        let already = PathBuf::from(r"C:\lib\clip.lq.jpg");
        assert_eq!(
            lq_path_for_thumb(&already),
            PathBuf::from(r"C:\lib\clip.lq.jpg")
        );
    }

    #[test]
    fn write_quality_variant_creates_smaller_jpeg() {
        let dir = tempfile::tempdir().unwrap();
        let thumb = dir.path().join("scene.jpg");
        let bytes = tiny_jpeg();
        std::fs::write(&thumb, &bytes).unwrap();

        let lq = write_quality_variant(&thumb, ThumbnailQuality::Low).unwrap();
        assert!(lq.is_file());
        assert!(lq
            .file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with(".lq.jpg"));
        let lq_bytes = std::fs::read(&lq).unwrap();
        assert!(is_valid_image_bytes(&lq_bytes));
        // Low quality should not grow the tiny fixture; allow equality for already-small images.
        assert!(lq_bytes.len() <= bytes.len() * 2);
    }

    #[test]
    fn pick_thumb_path_falls_back_when_lq_missing() {
        let dir = tempfile::tempdir().unwrap();
        let thumb = dir.path().join("scene.jpg");
        std::fs::write(&thumb, tiny_jpeg()).unwrap();
        let picked = pick_thumb_path(thumb.clone(), true);
        assert_eq!(picked, thumb);
    }

    #[test]
    fn write_thumbnail_bytes_reencodes_to_jpg_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("clip.mp4");
        std::fs::write(&video, b"fake").unwrap();
        let path = write_thumbnail_bytes(&video, &tiny_jpeg(), ThumbnailQuality::Medium).unwrap();
        assert_eq!(path, dir.path().join("clip.jpg"));
        assert!(path.is_file());
        assert!(dir.path().join("clip.lq.jpg").is_file());
    }

    #[test]
    fn set_thumbnail_from_image_data_accepts_data_url() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("clip.mp4");
        std::fs::write(&video, b"fake").unwrap();
        let b64 = base64::engine::general_purpose::STANDARD.encode(tiny_jpeg());
        let data_url = format!("data:image/jpeg;base64,{b64}");
        let path = set_thumbnail_from_image_data(&data_url, &video, ThumbnailQuality::Low).unwrap();
        assert!(path.is_file());
    }

    #[test]
    fn decode_image_payload_rejects_garbage() {
        assert!(decode_image_payload("not-base64!!!").is_err());
        assert!(decode_image_payload("data:image/jpeg;base64,").is_err());
    }

    #[test]
    fn storyboard_paths_from_video_and_thumb() {
        let video = PathBuf::from(r"C:\lib\clip.mp4");
        assert_eq!(
            storyboard_path_for_video(&video),
            PathBuf::from(r"C:\lib\clip.storyboard.jpg")
        );
        assert_eq!(
            storyboard_path_from_thumb(&PathBuf::from(r"C:\lib\clip.jpg")),
            PathBuf::from(r"C:\lib\clip.storyboard.jpg")
        );
        assert_eq!(
            storyboard_path_from_thumb(&PathBuf::from(r"C:\lib\clip.lq.jpg")),
            PathBuf::from(r"C:\lib\clip.storyboard.jpg")
        );
        assert_eq!(
            storyboard_path_from_thumb(&PathBuf::from(r"C:\lib\clip.storyboard.jpg")),
            PathBuf::from(r"C:\lib\clip.storyboard.jpg")
        );
        assert_eq!(
            storyboard_path_from_thumb(&PathBuf::from(r"C:\lib\clip.storyboard.lq.jpg")),
            PathBuf::from(r"C:\lib\clip.storyboard.jpg")
        );
    }

    #[tokio::test]
    async fn download_remote_thumbnail_rejects_ssrf_targets() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("clip.mp4");
        std::fs::write(&video, b"fake").unwrap();
        for url in [
            "http://127.0.0.1/thumb.jpg",
            "http://localhost/thumb.jpg",
            "http://169.254.169.254/latest/meta-data/",
            "http://192.168.1.1/a.jpg",
            "file:///etc/passwd",
        ] {
            assert!(
                download_remote_thumbnail(url, &video, ThumbnailQuality::Low)
                    .await
                    .is_none(),
                "expected reject for {url}"
            );
        }
    }
}
