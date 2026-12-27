//! Subtitle sidecars next to library videos (R33).
//!
//! yt-dlp writes `{stem}.{lang}.vtt` (or `{stem}.vtt`). Listing, LAN serve,
//! rename, organize, vault, and delete all discover tracks from disk so no
//! schema migration is required. Missing captions never fail a video download.

use crate::error::{AppError, AppResult};
use crate::models::SubtitleTrack;
use crate::sites::yt_dlp::SidecarRunner;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

const MAX_VTT_BYTES: u64 = 8 * 1024 * 1024;

/// Safe track id: language tags and an optional `-auto` suffix.
pub fn is_safe_track_id(id: &str) -> bool {
    let id = id.trim();
    if id.is_empty() || id.len() > 32 {
        return false;
    }
    id.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

fn video_stem(video: &Path) -> Option<&str> {
    video
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
}

fn sidecar_lang_from_name(stem: &str, file_name: &str) -> Option<(String, bool)> {
    let lower = file_name.to_ascii_lowercase();
    let vtt = lower.ends_with(".vtt");
    let srt = lower.ends_with(".srt");
    if !vtt && !srt {
        return None;
    }
    let without_ext = &file_name[..file_name.len() - 4];
    if without_ext.eq_ignore_ascii_case(stem) {
        return Some(("und".into(), vtt));
    }
    let prefix = format!("{stem}.");
    if without_ext.len() <= prefix.len()
        || !without_ext
            .get(..prefix.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(&prefix))
    {
        return None;
    }
    let rest = &without_ext[prefix.len()..];
    if rest.is_empty() || rest.contains('/') || rest.contains('\\') {
        return None;
    }
    // Skip derived image sidecars that happen to share a dotted stem.
    if rest.eq_ignore_ascii_case("lq") || rest.eq_ignore_ascii_case("storyboard") {
        return None;
    }
    Some((rest.to_string(), vtt))
}

fn label_for_lang(lang: &str) -> String {
    if lang.eq_ignore_ascii_case("und") {
        "Subtitles".into()
    } else {
        lang.to_string()
    }
}

/// Discover `.vtt` / `.srt` sidecars beside `video_path`. Prefers `.vtt` when
/// both exist for the same language.
pub fn list_sidecar_tracks(video_path: &Path) -> Vec<(SubtitleTrack, PathBuf)> {
    let Some(stem) = video_stem(video_path) else {
        return Vec::new();
    };
    let Some(dir) = video_path.parent() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut by_lang: Vec<(String, bool, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some((lang, is_vtt)) = sidecar_lang_from_name(stem, name) else {
            continue;
        };
        if !is_safe_track_id(&lang) {
            continue;
        }
        if let Some(existing) = by_lang
            .iter_mut()
            .find(|(l, _, _)| l.eq_ignore_ascii_case(&lang))
        {
            if is_vtt && !existing.1 {
                *existing = (lang, true, path);
            }
            continue;
        }
        by_lang.push((lang, is_vtt, path));
    }

    by_lang.sort_by_key(|a| a.0.to_ascii_lowercase());
    by_lang
        .into_iter()
        .map(|(lang, _, path)| {
            (
                SubtitleTrack {
                    id: lang.clone(),
                    label: label_for_lang(&lang),
                    language: lang,
                },
                path,
            )
        })
        .collect()
}

pub fn list_tracks(video_path: &Path) -> Vec<SubtitleTrack> {
    list_sidecar_tracks(video_path)
        .into_iter()
        .map(|(track, _)| track)
        .collect()
}

/// Resolve a track id to a readable sidecar next to the video.
pub fn sidecar_path_for_track(video_path: &Path, track_id: &str) -> Option<PathBuf> {
    if !is_safe_track_id(track_id) {
        return None;
    }
    list_sidecar_tracks(video_path)
        .into_iter()
        .find(|(track, _)| track.id.eq_ignore_ascii_case(track_id))
        .map(|(_, path)| path)
}

/// Read a sidecar as WebVTT text (converts SRT on the fly).
pub fn read_track_vtt(path: &Path) -> AppResult<String> {
    let meta = fs::metadata(path)?;
    if meta.len() > MAX_VTT_BYTES {
        return Err(AppError::InvalidInput("subtitle file is too large".into()));
    }
    let raw = fs::read_to_string(path)?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "srt" {
        Ok(srt_to_vtt(&raw))
    } else {
        Ok(ensure_webvtt_header(&raw))
    }
}

pub fn srt_to_vtt(srt: &str) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for line in srt.replace('\u{feff}', "").lines() {
        if line.contains("-->") {
            out.push_str(&line.replace(',', "."));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

fn ensure_webvtt_header(raw: &str) -> String {
    let trimmed = raw.trim_start_matches('\u{feff}');
    if trimmed.starts_with("WEBVTT") {
        trimmed.to_string()
    } else {
        format!("WEBVTT\n\n{trimmed}")
    }
}

/// Convert leftover `.srt` sidecars to `.vtt` next to the video.
pub fn convert_srt_sidecars(video_path: &Path) {
    let Some(stem) = video_stem(video_path) else {
        return;
    };
    let Some(dir) = video_path.parent() else {
        return;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.to_ascii_lowercase().ends_with(".srt") {
            continue;
        }
        let Some((lang, is_vtt)) = sidecar_lang_from_name(stem, name) else {
            continue;
        };
        if is_vtt {
            continue;
        }
        let vtt_name = if lang == "und" {
            format!("{stem}.vtt")
        } else {
            format!("{stem}.{lang}.vtt")
        };
        let dest = dir.join(vtt_name);
        if dest.is_file() {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&path) {
            let _ = fs::write(&dest, srt_to_vtt(&raw));
        }
    }
}

/// Soft-fail yt-dlp subtitle download beside an existing video file.
pub async fn fetch_for_video(
    runner: &SidecarRunner,
    page_url: &str,
    video_path: &Path,
    cookies: Option<&Path>,
    cancel: Arc<AtomicBool>,
) {
    if page_url.trim().is_empty() || !video_path.is_file() {
        return;
    }
    if let Err(e) = runner
        .fetch_subtitles(page_url, video_path, cookies, cancel)
        .await
    {
        tracing::info!("[subtitles] skip for {}: {e}", video_path.display());
    }
    convert_srt_sidecars(video_path);
}

/// Move/copy every subtitle sidecar from `src_video` to `dest_video`.
pub fn relocate_sidecars(src_video: &Path, dest_video: &Path, copy: bool) -> AppResult<()> {
    if src_video == dest_video {
        return Ok(());
    }
    let Some(dest_stem) = video_stem(dest_video) else {
        return Ok(());
    };
    let Some(dest_dir) = dest_video.parent() else {
        return Ok(());
    };
    for (track, src) in list_sidecar_tracks(src_video) {
        let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("vtt");
        let dest_name = if track.id == "und" {
            format!("{dest_stem}.{ext}")
        } else {
            format!("{dest_stem}.{}.{ext}", track.id)
        };
        let dest = dest_dir.join(dest_name);
        if dest.exists() {
            continue;
        }
        if copy {
            fs::copy(&src, &dest)?;
        } else if fs::rename(&src, &dest).is_err() {
            fs::copy(&src, &dest)?;
            let _ = fs::remove_file(&src);
        }
    }
    Ok(())
}

pub fn delete_sidecars(video_path: &Path) {
    for (_, path) in list_sidecar_tracks(video_path) {
        let _ = fs::remove_file(path);
    }
}

/// Pick a VTT (then SRT) URL from a yt-dlp `-J` subtitle map.
pub fn pick_caption_url(json: &serde_json::Value, lang: &str) -> Option<String> {
    let lang = lang.trim();
    if !is_safe_track_id(lang) {
        return None;
    }
    caption_url_from_map(json.get("subtitles"), lang)
        .or_else(|| caption_url_from_map(json.get("automatic_captions"), lang))
}

fn caption_url_from_map(map: Option<&serde_json::Value>, lang: &str) -> Option<String> {
    let obj = map?.as_object()?;
    let entries = obj.get(lang).or_else(|| {
        obj.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(lang))
            .map(|(_, v)| v)
    })?;
    let arr = entries.as_array()?;
    let mut srt: Option<String> = None;
    for item in arr {
        let ext = item
            .get("ext")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let url = item.get("url").and_then(|v| v.as_str()).unwrap_or("");
        if url.is_empty() {
            continue;
        }
        if ext == "vtt" {
            return Some(url.to_string());
        }
        if ext == "srt" && srt.is_none() {
            srt = Some(url.to_string());
        }
    }
    srt
}

pub fn tracks_from_ytdlp_json(json: &serde_json::Value) -> Vec<SubtitleTrack> {
    let mut out = Vec::new();
    collect_json_langs(json.get("subtitles"), false, &mut out);
    collect_json_langs(json.get("automatic_captions"), true, &mut out);
    out
}

fn collect_json_langs(map: Option<&serde_json::Value>, auto: bool, out: &mut Vec<SubtitleTrack>) {
    let Some(obj) = map.and_then(|v| v.as_object()) else {
        return;
    };
    for (lang, formats) in obj {
        if !is_safe_track_id(lang) {
            continue;
        }
        if lang.eq_ignore_ascii_case("live_chat") {
            continue;
        }
        let has_text = formats.as_array().is_some_and(|arr| {
            arr.iter().any(|item| {
                matches!(
                    item.get("ext").and_then(|v| v.as_str()).unwrap_or(""),
                    "vtt" | "srt"
                )
            })
        });
        if !has_text {
            continue;
        }
        if out
            .iter()
            .any(|t| t.language.eq_ignore_ascii_case(lang) && !auto)
        {
            continue;
        }
        if out.iter().any(|t| t.id.eq_ignore_ascii_case(lang)) {
            continue;
        }
        let label = if auto {
            format!("{} (auto)", label_for_lang(lang))
        } else {
            label_for_lang(lang)
        };
        out.push(SubtitleTrack {
            id: lang.clone(),
            label,
            language: lang.clone(),
        });
    }
}

pub async fn fetch_remote_vtt(url: &str) -> AppResult<String> {
    let safe = crate::sites::urls::validate_outbound_fetch_url(url)
        .map_err(|e| AppError::InvalidInput(format!("subtitle URL rejected: {e}")))?;
    let client = reqwest::Client::builder()
        .user_agent(crate::sites::BROWSER_UA)
        .timeout(std::time::Duration::from_secs(20))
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
        .map_err(|e| AppError::Other(e.to_string()))?;
    let resp = client
        .get(&safe)
        .send()
        .await
        .map_err(|e| AppError::Other(format!("subtitle fetch: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::Other(format!(
            "subtitle fetch HTTP {}",
            resp.status()
        )));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| AppError::Other(format!("subtitle body: {e}")))?;
    if bytes.len() as u64 > MAX_VTT_BYTES {
        return Err(AppError::InvalidInput("subtitle file is too large".into()));
    }
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    if raw.contains("-->") && !raw.trim_start().starts_with("WEBVTT") {
        Ok(srt_to_vtt(&raw))
    } else {
        Ok(ensure_webvtt_header(&raw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn lists_language_suffixed_and_plain_vtt() {
        let dir = tempdir().unwrap();
        let video = dir.path().join("clip.mp4");
        fs::write(&video, b"video").unwrap();
        fs::write(dir.path().join("clip.en.vtt"), "WEBVTT\n").unwrap();
        fs::write(dir.path().join("clip.vtt"), "WEBVTT\n").unwrap();
        fs::write(dir.path().join("clip.jpg"), b"jpg").unwrap();
        fs::write(dir.path().join("other.en.vtt"), "WEBVTT\n").unwrap();

        let tracks = list_tracks(&video);
        let ids: Vec<_> = tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["en", "und"]);
    }

    #[test]
    fn prefers_vtt_over_srt_for_same_lang() {
        let dir = tempdir().unwrap();
        let video = dir.path().join("clip.mp4");
        fs::write(&video, b"video").unwrap();
        fs::write(
            dir.path().join("clip.en.srt"),
            "1\n00:00:00,000 --> 00:00:01,000\nHi\n",
        )
        .unwrap();
        fs::write(dir.path().join("clip.en.vtt"), "WEBVTT\n").unwrap();
        let path = sidecar_path_for_track(&video, "en").unwrap();
        assert!(path.ends_with("clip.en.vtt"));
    }

    #[test]
    fn rejects_path_traversal_track_ids() {
        assert!(!is_safe_track_id("../etc"));
        assert!(!is_safe_track_id("en/us"));
        assert!(is_safe_track_id("en-US"));
        assert!(sidecar_path_for_track(Path::new("/tmp/clip.mp4"), "../x").is_none());
    }

    #[test]
    fn converts_srt_timestamps() {
        let vtt = srt_to_vtt("1\n00:00:01,000 --> 00:00:02,500\nHello\n");
        assert!(vtt.starts_with("WEBVTT"));
        assert!(vtt.contains("00:00:01.000 --> 00:00:02.500"));
    }

    #[test]
    fn relocate_renames_sidecars_with_stem() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("old.mp4");
        let dest = dir.path().join("new.mp4");
        fs::write(&src, b"video").unwrap();
        fs::write(&dest, b"video").unwrap();
        fs::write(dir.path().join("old.en.vtt"), "WEBVTT\n").unwrap();
        relocate_sidecars(&src, &dest, false).unwrap();
        assert!(dir.path().join("new.en.vtt").is_file());
        assert!(!dir.path().join("old.en.vtt").is_file());
    }

    #[test]
    fn picks_vtt_url_from_ytdlp_json() {
        let json = serde_json::json!({
            "subtitles": {
                "en": [
                    {"ext": "srt", "url": "https://cdn.example/en.srt"},
                    {"ext": "vtt", "url": "https://cdn.example/en.vtt"}
                ]
            },
            "automatic_captions": {
                "en": [{"ext": "vtt", "url": "https://cdn.example/auto.vtt"}],
                "live_chat": [{"ext": "json", "url": "https://cdn.example/chat"}]
            }
        });
        assert_eq!(
            pick_caption_url(&json, "en").as_deref(),
            Some("https://cdn.example/en.vtt")
        );
        let tracks = tracks_from_ytdlp_json(&json);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].id, "en");
    }
}
