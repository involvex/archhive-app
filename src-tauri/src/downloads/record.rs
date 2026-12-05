//! R27 Manual live record helpers (capped + cancellable HLS via FfmpegHls).

use crate::models::{DownloadPlan, DownloadStatus, DownloadTool};

/// Default / clamp range for live record duration (seconds).
pub const DEFAULT_RECORD_SECS: u32 = 900;
pub const MIN_RECORD_SECS: u32 = 60;
pub const MAX_RECORD_SECS: u32 = 7200;

pub fn clamp_record_duration(secs: Option<u32>) -> u32 {
    secs.unwrap_or(DEFAULT_RECORD_SECS)
        .clamp(MIN_RECORD_SECS, MAX_RECORD_SECS)
}

/// Last non-empty path segment of a room URL (performer / room slug).
pub fn slug_from_room_url(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| {
            u.path_segments()
                .map(|segs| segs.rev().find(|s| !s.is_empty()).unwrap_or("").to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "live".to_string())
}

/// Build the FfmpegHls download plan for a resolved live stream.
pub fn build_record_plan(
    room_url: &str,
    stream_url: &str,
    audio_url: Option<&str>,
    adapter_id: &str,
    duration_secs: u32,
    output_template: String,
    initial_status: Option<DownloadStatus>,
) -> DownloadPlan {
    let slug = slug_from_room_url(room_url);
    let title = format!("{slug} live");
    DownloadPlan {
        url: stream_url.to_string(),
        output_template,
        tool: DownloadTool::FfmpegHls,
        title: Some(title),
        performers: vec![slug.clone()],
        tags: vec![],
        adapter_id: adapter_id.to_string(),
        thumbnail_url: None,
        // Progress denominator for time= fraction during the capped run.
        duration: Some(duration_secs),
        channel: Some(slug),
        referer: Some(room_url.to_string()),
        initial_status,
        audio_url: audio_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        max_duration_secs: Some(duration_secs),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_duration_range() {
        assert_eq!(clamp_record_duration(None), 900);
        assert_eq!(clamp_record_duration(Some(30)), 60);
        assert_eq!(clamp_record_duration(Some(900)), 900);
        assert_eq!(clamp_record_duration(Some(10_000)), 7200);
    }

    #[test]
    fn slug_from_common_room_urls() {
        assert_eq!(
            slug_from_room_url("https://chaturbate.com/some_model/"),
            "some_model"
        );
        assert_eq!(
            slug_from_room_url("https://stripchat.com/ModelName"),
            "ModelName"
        );
        assert_eq!(
            slug_from_room_url("https://www.camsfinder.com/model/cb/alice"),
            "alice"
        );
    }

    #[test]
    fn build_record_plan_sets_hls_cap_and_referer() {
        let plan = build_record_plan(
            "https://chaturbate.com/alice/",
            "https://cdn.example/v.m3u8",
            Some("https://cdn.example/a.m3u8"),
            "chaturbate",
            600,
            "%(title)s.%(ext)s".to_string(),
            None,
        );
        assert_eq!(plan.tool, DownloadTool::FfmpegHls);
        assert_eq!(plan.url, "https://cdn.example/v.m3u8");
        assert_eq!(
            plan.audio_url.as_deref(),
            Some("https://cdn.example/a.m3u8")
        );
        assert_eq!(plan.max_duration_secs, Some(600));
        assert_eq!(plan.duration, Some(600));
        assert_eq!(
            plan.referer.as_deref(),
            Some("https://chaturbate.com/alice/")
        );
        assert_eq!(plan.channel.as_deref(), Some("alice"));
        assert_eq!(plan.performers, vec!["alice".to_string()]);
        assert_eq!(plan.title.as_deref(), Some("alice live"));
    }
}
