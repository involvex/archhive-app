use crate::error::AppResult;
use crate::runtime::AppRuntime;
use crate::sites::yt_dlp::SidecarRunner;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub struct FfmpegProcessor {
    runner: SidecarRunner,
}

impl FfmpegProcessor {
    pub fn new(runtime: AppRuntime) -> Self {
        Self {
            runner: SidecarRunner::new(runtime),
        }
    }

    /// Probe the duration (in seconds) of a video file via ffprobe.
    /// Returns `None` on any failure (missing ffprobe, corrupt file, etc.).
    pub async fn probe_duration(&self, video_path: &Path) -> Option<f64> {
        let args = vec![
            "-v".to_string(),
            "error".to_string(),
            "-show_entries".to_string(),
            "format=duration".to_string(),
            "-of".to_string(),
            "default=noprint_wrappers=1:nokey=1".to_string(),
            video_path.to_string_lossy().to_string(),
        ];
        let raw = self.runner.spawn_ffprobe(&args).await.ok()?;
        raw.trim().parse::<f64>().ok()
    }

    /// Probe the video resolution (width, height) via ffprobe.
    /// Returns `None` on any failure.
    pub async fn probe_resolution(&self, video_path: &Path) -> Option<(u32, u32)> {
        let args = vec![
            "-v".to_string(),
            "error".to_string(),
            "-select_streams".to_string(),
            "v:0".to_string(),
            "-show_entries".to_string(),
            "stream=width,height".to_string(),
            "-of".to_string(),
            "csv=p=0".to_string(),
            video_path.to_string_lossy().to_string(),
        ];
        let raw = self.runner.spawn_ffprobe(&args).await.ok()?;
        let mut parts = raw.trim().split(',');
        let width: u32 = parts.next()?.trim().parse().ok()?;
        let height: u32 = parts.next()?.trim().parse().ok()?;
        if width == 0 || height == 0 {
            return None;
        }
        Some((width, height))
    }

    /// Extract a single JPEG thumbnail from the video.
    ///
    /// Strategy:
    /// 1. Probe duration via ffprobe (fast, negligible cost).
    /// 2. Seek to `min(3s, duration * 0.1)` so short clips get a visible frame.
    /// 3. If the probe fails, fall back to `-ss 0` (first frame) so we never
    ///    skip a video entirely.
    /// 4. If the primary pass fails, retry with `-ss 0` as a last resort.
    pub async fn extract_thumbnail(
        &self,
        video_path: &Path,
        quality: crate::models::ThumbnailQuality,
    ) -> AppResult<PathBuf> {
        let seek_pos = match self.probe_duration(video_path).await {
            Some(dur) if dur > 0.0 => {
                let t = dur.min(30.0) * 0.1;
                format!("{:.2}", t)
            }
            _ => "0".to_string(),
        };
        self.extract_thumbnail_at(video_path, &seek_pos, quality)
            .await
    }

    /// Extract a JPEG thumbnail at an explicit seek position (seconds as `"12.34"`).
    /// Writes `{stem}.jpg` next to the video, plus `{stem}.lq.jpg` for data-saver (R09).
    /// Retries at `0` if the seek fails.
    pub async fn extract_thumbnail_at(
        &self,
        video_path: &Path,
        seek_secs: &str,
        quality: crate::models::ThumbnailQuality,
    ) -> AppResult<PathBuf> {
        let thumb_path = video_path.with_extension("jpg");
        let video_str = video_path.to_string_lossy().to_string();
        let seek = if seek_secs.trim().is_empty() {
            "0".to_string()
        } else {
            seek_secs.trim().to_string()
        };

        let mut args = vec![
            "-y".to_string(),
            "-ss".to_string(),
            seek,
            "-i".to_string(),
            video_str,
            "-frames:v".to_string(),
            "1".to_string(),
            "-q:v".to_string(),
            "2".to_string(),
            thumb_path.to_string_lossy().to_string(),
        ];

        let ok = if self.runner.spawn_ffmpeg(&args, |_| {}).await.is_ok() {
            true
        } else {
            // Retry with first frame if seek position was invalid.
            args[2] = "0".to_string();
            self.runner.spawn_ffmpeg(&args, |_| {}).await?;
            true
        };

        if ok {
            let _ = crate::library::thumbnail::write_quality_variant(&thumb_path, quality);
        }
        Ok(thumb_path)
    }

    /// Build a contact-sheet storyboard (`{stem}.storyboard.jpg`) for hover scrub (R15).
    ///
    /// Evenly samples `cols * rows` frames (default 5×5), scales each cell to
    /// 160×90, and tiles them. Soft failures are expected for corrupt/short
    /// files — callers should ignore errors.
    pub async fn extract_storyboard(
        &self,
        video_path: &Path,
        cols: u32,
        rows: u32,
    ) -> AppResult<PathBuf> {
        let cols = cols.clamp(1, 8);
        let rows = rows.clamp(1, 8);
        let n = cols * rows;
        let out = crate::library::thumbnail::storyboard_path_for_video(video_path);
        // Need a real duration so frames spread across the timeline — a
        // probe failure would otherwise sample only the opening second.
        let duration = self.probe_duration(video_path).await.ok_or_else(|| {
            crate::error::AppError::Other("storyboard skipped: duration probe failed".into())
        })?;
        // Spread `n` frames across the full timeline. Cap only the *upper*
        // bound so sub-second clips don't request dozens of samples; never
        // floor fps — that would truncate long videos to the opening minutes.
        if duration <= 0.05 {
            return Err(crate::error::AppError::Other(
                "storyboard skipped: clip too short".into(),
            ));
        }
        let fps = ((n as f64) / duration).min(24.0);
        let vf = format!(
            "fps={fps:.6},scale=160:90:force_original_aspect_ratio=decrease,pad=160:90:(ow-iw)/2:(oh-ih)/2,setsar=1,tile={cols}x{rows}"
        );
        // Write to a temp path, then rename so partial/interrupted runs never
        // leave a half-written sheet that later probes treat as complete.
        let tmp = out.with_extension("storyboard.tmp.jpg");
        let _ = tokio::fs::remove_file(&tmp).await;
        let args = vec![
            "-y".to_string(),
            "-i".to_string(),
            video_path.to_string_lossy().to_string(),
            "-vf".to_string(),
            vf,
            "-frames:v".to_string(),
            "1".to_string(),
            "-q:v".to_string(),
            "5".to_string(),
            tmp.to_string_lossy().to_string(),
        ];
        let spawn = self.runner.spawn_ffmpeg(&args, |_| {}).await;
        if spawn.is_err() || !tmp.is_file() {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(spawn.err().unwrap_or_else(|| {
                crate::error::AppError::Other("storyboard output missing after ffmpeg".into())
            }));
        }
        let _ = tokio::fs::remove_file(&out).await;
        tokio::fs::rename(&tmp, &out)
            .await
            .map_err(|e| crate::error::AppError::Other(format!("storyboard rename failed: {e}")))?;
        Ok(out)
    }

    /// Download an HLS (`.m3u8`) stream to `out_path` via stream copy.
    ///
    /// Sends `Referer` (+ optional `Cookie`) headers, required by gated CDNs
    /// such as PornHub's phncdn that refuse bare `<video>` / plain-HTTP
    /// fetches. `duration_secs` enables fractional progress parsed from
    /// ffmpeg's `time=` output; without it the callback only marks activity
    /// (throttled to one call per 2s).
    ///
    /// `max_secs` adds ffmpeg `-t` (R27 live record cap). `audio_url` enables
    /// dual-input remux for split A/V HLS. `cancel` kills the ffmpeg child
    /// (desktop); Android is best-effort (no mid-run kill).
    pub async fn download_hls(
        &self,
        url: &str,
        out_path: &Path,
        referer: Option<&str>,
        cookie_header: Option<&str>,
        duration_secs: Option<u32>,
        max_secs: Option<u32>,
        audio_url: Option<&str>,
        cancel: Arc<AtomicBool>,
        mut on_progress: Option<impl FnMut(Option<f32>)>,
    ) -> AppResult<()> {
        let args =
            build_hls_download_args(url, out_path, referer, cookie_header, max_secs, audio_url);

        let mut last_fraction = 0.0f32;
        let mut last_emit = std::time::Instant::now()
            .checked_sub(std::time::Duration::from_secs(10))
            .unwrap_or_else(std::time::Instant::now);
        self.runner
            .spawn_ffmpeg_cancellable(&args, cancel, |line| {
                let Some(t) = parse_ffmpeg_time(line) else {
                    return;
                };
                let fraction = duration_secs
                    .filter(|d| *d > 0)
                    .map(|d| (t / f64::from(d)).clamp(0.0, 1.0) as f32);
                let advanced = fraction.is_some_and(|f| f >= last_fraction + 0.02);
                if advanced || last_emit.elapsed() >= std::time::Duration::from_secs(2) {
                    if let Some(f) = fraction {
                        last_fraction = f;
                    }
                    last_emit = std::time::Instant::now();
                    if let Some(cb) = on_progress.as_mut() {
                        cb(fraction);
                    }
                }
            })
            .await?;
        Ok(())
    }

    pub async fn remux_faststart(&self, video_path: &Path) -> AppResult<PathBuf> {
        let out_path = video_path.with_extension("remux.mp4");
        let args = vec![
            "-y".to_string(),
            "-i".to_string(),
            video_path.to_string_lossy().to_string(),
            "-c".to_string(),
            "copy".to_string(),
            "-movflags".to_string(),
            "+faststart".to_string(),
            out_path.to_string_lossy().to_string(),
        ];
        self.runner.spawn_ffmpeg(&args, |_| {}).await?;
        Ok(out_path)
    }

    /// Re-encode to H.264+AAC MP4 capped at `max_height` (R25 Optimize).
    ///
    /// Progress mirrors `download_hls`: parse `time=` when `duration_secs` is set,
    /// throttle callbacks to ~2% / 2s. Caller owns temp→final rename and DB updates.
    pub async fn transcode(
        &self,
        input: &Path,
        output: &Path,
        max_height: u32,
        duration_secs: Option<u32>,
        mut on_progress: Option<impl FnMut(Option<f32>)>,
    ) -> AppResult<()> {
        let height = max_height.max(1);
        let vf = scale_filter(height);
        let args = vec![
            "-y".to_string(),
            "-hide_banner".to_string(),
            "-loglevel".to_string(),
            "info".to_string(),
            "-i".to_string(),
            input.to_string_lossy().to_string(),
            "-vf".to_string(),
            vf,
            "-c:v".to_string(),
            "libx264".to_string(),
            "-preset".to_string(),
            "medium".to_string(),
            "-crf".to_string(),
            "23".to_string(),
            "-c:a".to_string(),
            "aac".to_string(),
            "-b:a".to_string(),
            "128k".to_string(),
            "-movflags".to_string(),
            "+faststart".to_string(),
            output.to_string_lossy().to_string(),
        ];

        let mut last_fraction = 0.0f32;
        let mut last_emit = std::time::Instant::now()
            .checked_sub(std::time::Duration::from_secs(10))
            .unwrap_or_else(std::time::Instant::now);
        self.runner
            .spawn_ffmpeg(&args, |line| {
                let Some(t) = parse_ffmpeg_time(line) else {
                    return;
                };
                let fraction = duration_secs
                    .filter(|d| *d > 0)
                    .map(|d| (t / f64::from(d)).clamp(0.0, 1.0) as f32);
                let advanced = fraction.is_some_and(|f| f >= last_fraction + 0.02);
                if advanced || last_emit.elapsed() >= std::time::Duration::from_secs(2) {
                    if let Some(f) = fraction {
                        last_fraction = f;
                    }
                    last_emit = std::time::Instant::now();
                    if let Some(cb) = on_progress.as_mut() {
                        cb(fraction);
                    }
                }
            })
            .await?;
        Ok(())
    }

    /// Check whether ffmpeg/ffprobe binaries are reachable.
    /// Returns `Ok(())` if both are reachable, or an error message.
    #[allow(dead_code)]
    pub async fn check_availability(&self) -> Result<(), String> {
        // Check ffmpeg
        let ffmpeg_args = vec!["-version".to_string()];
        self.runner
            .spawn_ffmpeg(&ffmpeg_args, |_| {})
            .await
            .map_err(|e| format!("ffmpeg not found: {e}"))?;

        // Check ffprobe
        let ffprobe_args = vec!["-version".to_string()];
        self.runner
            .spawn_ffprobe(&ffprobe_args)
            .await
            .map_err(|e| format!("ffprobe not found: {e}"))?;

        Ok(())
    }
}

/// Build ffmpeg args for HLS stream-copy (optional `-t` cap + dual `-i`).
pub fn build_hls_download_args(
    url: &str,
    out_path: &Path,
    referer: Option<&str>,
    cookie_header: Option<&str>,
    max_secs: Option<u32>,
    audio_url: Option<&str>,
) -> Vec<String> {
    let mut headers = String::new();
    if let Some(r) = referer.filter(|s| !s.is_empty()) {
        headers.push_str(&format!("Referer: {r}\r\n"));
    }
    if let Some(c) = cookie_header.filter(|s| !s.is_empty()) {
        headers.push_str(&format!("Cookie: {c}\r\n"));
    }
    let mut args = vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "info".to_string(),
    ];
    if !headers.is_empty() {
        args.push("-headers".to_string());
        args.push(headers);
    }
    args.push("-i".to_string());
    args.push(url.to_string());
    let has_audio = audio_url.is_some_and(|a| !a.is_empty());
    if let Some(audio) = audio_url.filter(|a| !a.is_empty()) {
        args.push("-i".to_string());
        args.push(audio.to_string());
    }
    if let Some(secs) = max_secs.filter(|s| *s > 0) {
        args.push("-t".to_string());
        args.push(secs.to_string());
    }
    args.push("-c".to_string());
    args.push("copy".to_string());
    if has_audio {
        args.extend([
            "-map".to_string(),
            "0:v:0".to_string(),
            "-map".to_string(),
            "1:a:0?".to_string(),
        ]);
    }
    args.push(out_path.to_string_lossy().to_string());
    args
}

/// Parse ffmpeg's `time=HH:MM:SS.xx` progress stamp into seconds.
/// Returns `None` for lines without a stamp (e.g. `time=N/A`).
fn parse_ffmpeg_time(line: &str) -> Option<f64> {
    let idx = line.find("time=")?;
    let rest = &line[idx + "time=".len()..];
    let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ':'))?;
    let mut parts = rest[..end].split(':');
    let h: f64 = parts.next()?.parse().ok()?;
    let m: f64 = parts.next()?.parse().ok()?;
    let s: f64 = parts.next()?.parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + s)
}

/// Scale filter that never upscales (`min(H,ih)`).
pub fn scale_filter(max_height: u32) -> String {
    format!("scale=-2:'min({max_height},ih)'")
}

/// Cached low-bandwidth LAN rendition (`{stem}.low.mp4`). Distinct from
/// `{stem}.lq.jpg` thumbnail sidecars.
pub fn low_rendition_path(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    input.with_file_name(format!("{stem}.low.mp4"))
}

/// Temp encode target next to the source video.
pub fn transcode_temp_path(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    input.with_file_name(format!("{stem}.transcode.tmp.mp4"))
}

/// Backup name for keep-original (`{stem}.orig.{ext}`).
pub fn original_backup_path(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    let ext = input.extension().and_then(|e| e.to_str()).unwrap_or("mp4");
    input.with_file_name(format!("{stem}.orig.{ext}"))
}

/// Final optimized path is always `{stem}.mp4`.
pub fn optimized_output_path(input: &Path) -> PathBuf {
    input.with_extension("mp4")
}

#[cfg(test)]
mod tests {
    use super::{
        build_hls_download_args, low_rendition_path, optimized_output_path, original_backup_path,
        parse_ffmpeg_time, scale_filter, transcode_temp_path,
    };
    use std::path::Path;

    #[test]
    fn parses_progress_timestamp() {
        let line = "frame= 1234 fps=60 q=-1.0 size=    8192kB time=00:01:23.45 bitrate= 803.1kbits/s speed=1.01x";
        assert!((parse_ffmpeg_time(line).unwrap() - 83.45).abs() < 0.01);
    }

    #[test]
    fn rejects_missing_timestamp() {
        assert!(parse_ffmpeg_time("frame= 1 fps=0 q=-1.0 size= 0kB time=N/A speed=N/A").is_none());
        assert!(parse_ffmpeg_time("video:1234kB audio:0kB").is_none());
    }

    #[test]
    fn scale_filter_caps_height() {
        assert_eq!(scale_filter(720), "scale=-2:'min(720,ih)'");
        assert_eq!(scale_filter(480), "scale=-2:'min(480,ih)'");
    }

    #[test]
    fn path_helpers_use_stem() {
        let input = Path::new("/lib/clip.webm");
        assert_eq!(
            transcode_temp_path(input),
            Path::new("/lib/clip.transcode.tmp.mp4")
        );
        assert_eq!(
            original_backup_path(input),
            Path::new("/lib/clip.orig.webm")
        );
        assert_eq!(optimized_output_path(input), Path::new("/lib/clip.mp4"));
    }

    #[test]
    fn hls_args_include_duration_cap() {
        let args = build_hls_download_args(
            "https://cdn.example/v.m3u8",
            Path::new("/lib/out.mp4"),
            Some("https://chaturbate.com/room/"),
            None,
            Some(900),
            None,
        );
        let t_idx = args.iter().position(|a| a == "-t").expect("-t present");
        assert_eq!(args[t_idx + 1], "900");
        assert!(args.contains(&"https://cdn.example/v.m3u8".to_string()));
        assert!(args
            .windows(2)
            .any(|w| w[0] == "-headers" && w[1].contains("Referer: https://chaturbate.com/room/")));
    }

    #[test]
    fn hls_args_dual_input_maps_audio() {
        let args = build_hls_download_args(
            "https://cdn.example/v.m3u8",
            Path::new("/lib/out.mp4"),
            None,
            None,
            Some(120),
            Some("https://cdn.example/a.m3u8"),
        );
        assert!(args
            .windows(2)
            .any(|w| w[0] == "-i" && w[1].contains("/v.m3u8")));
        assert!(args
            .windows(2)
            .any(|w| w[0] == "-i" && w[1].contains("/a.m3u8")));
        assert!(args.windows(2).any(|w| w[0] == "-map" && w[1] == "0:v:0"));
        assert!(args.windows(2).any(|w| w[0] == "-map" && w[1] == "1:a:0?"));
    }

    #[test]
    fn low_rendition_does_not_collide_with_lq_thumb() {
        let path = low_rendition_path(Path::new("/lib/clip.mkv"));
        assert!(path.ends_with("clip.low.mp4"));
        assert!(!path.to_string_lossy().contains(".lq."));
    }

    #[test]
    fn hls_args_skip_cap_when_unset() {
        let args = build_hls_download_args(
            "https://cdn.example/v.m3u8",
            Path::new("/lib/out.mp4"),
            None,
            None,
            None,
            None,
        );
        assert!(!args.iter().any(|a| a == "-t"));
        assert!(!args.iter().any(|a| a == "-map"));
    }
}
