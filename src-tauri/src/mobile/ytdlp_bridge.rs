//! Tauri plugin that wraps the youtubedl-android Kotlin plugin (Android only).
//!
//! On Android, the plugin registers `YtDlpPlugin` via JNI and exposes `run_mobile_plugin`
//! calls for execute / version / update / ffmpeg+ffprobe. Registration failures are soft:
//! the app still boots and download/media commands return a clear error.
//!
//! Media tools (ffmpeg/ffprobe) come from the youtubedl-android `ffmpeg` AAR
//! (`FFmpeg.init` unpacks Android/bionic binaries). They are NOT the Linux BtbN
//! sidecars under `src-tauri/binaries/*-linux-android`.

use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, Runtime};

#[derive(Debug, Serialize)]
pub struct YtDlpOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // fields are populated via JNI deserialization on Android only
struct PluginResponse {
    stdout: Option<String>,
    stderr: Option<String>,
    exit_code: Option<i32>,
    version: Option<String>,
    message: Option<String>,
    ok: Option<bool>,
    ffmpeg_path: Option<String>,
    ffprobe_path: Option<String>,
    ffmpeg_version: Option<String>,
    ffprobe_version: Option<String>,
    uri: Option<String>,
    display_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaToolsStatus {
    pub ok: bool,
    pub ffmpeg_path: String,
    pub ffprobe_path: String,
    pub ffmpeg_version: String,
    pub ffprobe_version: String,
    pub message: String,
}

const PLUGIN_UNAVAILABLE: &str =
    "yt-dlp Android plugin unavailable (YtDlpPlugin not registered). Rebuild the APK or run android:regen with overlays.";

/// Stored in Tauri managed state. Wraps the Kotlin plugin handle on Android.
pub struct YtDlpPluginState<R: Runtime> {
    #[cfg(target_os = "android")]
    handle: Option<PluginHandle<R>>,
    // Keeps the `R` parameter used on non-Android targets (avoids E0392).
    #[cfg(not(target_os = "android"))]
    _marker: std::marker::PhantomData<R>,
}

impl<R: Runtime> YtDlpPluginState<R> {
    #[cfg(target_os = "android")]
    fn handle(&self) -> AppResult<&PluginHandle<R>> {
        self.handle
            .as_ref()
            .ok_or_else(|| AppError::Download(PLUGIN_UNAVAILABLE.into()))
    }

    #[cfg(target_os = "android")]
    fn execute(&self, args: &[String]) -> AppResult<YtDlpOutput> {
        use serde_json::json;
        let payload = json!({ "args": args });
        let response: PluginResponse = self
            .handle()?
            .run_mobile_plugin("execute", payload)
            .map_err(|e| AppError::Download(format!("ytdlp plugin invoke failed: {e}")))?;
        Ok(YtDlpOutput {
            stdout: response.stdout.unwrap_or_default(),
            stderr: response.stderr.unwrap_or_default(),
            exit_code: response.exit_code.unwrap_or(-1),
        })
    }

    #[cfg(target_os = "android")]
    fn version(&self) -> AppResult<String> {
        use serde_json::json;
        let response: PluginResponse = self
            .handle()?
            .run_mobile_plugin("version", json!({}))
            .map_err(|e| AppError::Download(format!("ytdlp plugin invoke failed: {e}")))?;
        Ok(response.version.unwrap_or_default())
    }

    #[cfg(target_os = "android")]
    fn update(&self) -> AppResult<String> {
        use serde_json::json;
        let response: PluginResponse = self
            .handle()?
            .run_mobile_plugin("update", json!({}))
            .map_err(|e| AppError::Download(format!("ytdlp plugin invoke failed: {e}")))?;
        Ok(response.message.unwrap_or_default())
    }

    #[cfg(target_os = "android")]
    fn ensure_media_tools(&self) -> AppResult<MediaToolsStatus> {
        use serde_json::json;
        let response: PluginResponse = self
            .handle()?
            .run_mobile_plugin("ensureMediaTools", json!({}))
            .map_err(|e| AppError::Download(format!("ensureMediaTools failed: {e}")))?;
        Ok(MediaToolsStatus {
            ok: response.ok.unwrap_or(false),
            ffmpeg_path: response.ffmpeg_path.unwrap_or_default(),
            ffprobe_path: response.ffprobe_path.unwrap_or_default(),
            ffmpeg_version: response.ffmpeg_version.unwrap_or_default(),
            ffprobe_version: response.ffprobe_version.unwrap_or_default(),
            message: response.message.unwrap_or_default(),
        })
    }

    #[cfg(target_os = "android")]
    fn execute_media(&self, tool: &str, args: &[String]) -> AppResult<YtDlpOutput> {
        use serde_json::json;
        let payload = json!({ "tool": tool, "args": args });
        let response: PluginResponse = self
            .handle()?
            .run_mobile_plugin("executeMedia", payload)
            .map_err(|e| AppError::Download(format!("executeMedia({tool}) failed: {e}")))?;
        let out = YtDlpOutput {
            stdout: response.stdout.unwrap_or_default(),
            stderr: response.stderr.unwrap_or_default(),
            exit_code: response.exit_code.unwrap_or(-1),
        };
        if out.exit_code != 0 {
            let detail = if out.stderr.trim().is_empty() {
                out.stdout.trim().to_string()
            } else {
                out.stderr.trim().to_string()
            };
            return Err(AppError::Download(format!(
                "{tool} exited with code {}: {detail}",
                out.exit_code
            )));
        }
        Ok(out)
    }

    /// Run media tool and return combined stdout/stderr (ffmpeg often prints to stderr).
    #[cfg(target_os = "android")]
    fn execute_media_text(&self, tool: &str, args: &[String]) -> AppResult<String> {
        let out = self.execute_media(tool, args)?;
        let text = if out.stdout.trim().is_empty() {
            out.stderr
        } else if out.stderr.trim().is_empty() {
            out.stdout
        } else {
            format!("{}\n{}", out.stdout, out.stderr)
        };
        Ok(text)
    }

    /// Share a text file (settings backup) via the Android share sheet.
    #[cfg(target_os = "android")]
    fn share_file(&self, filename: &str, text: &str, mime: &str, title: &str) -> AppResult<()> {
        use serde_json::json;
        let payload = json!({ "filename": filename, "text": text, "mime": mime, "title": title });
        let response: PluginResponse =
            self.handle()?
                .run_mobile_plugin("shareTextFile", payload)
                .map_err(|e| AppError::Download(format!("shareTextFile failed: {e}")))?;
        if response.ok.unwrap_or(false) {
            Ok(())
        } else {
            Err(AppError::Download(
                response
                    .message
                    .unwrap_or_else(|| "shareTextFile failed".into()),
            ))
        }
    }
}

/// Build the Tauri plugin. Pass to `Builder::plugin(...)`.
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("ytdlp")
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            {
                match api.register_android_plugin("com.archhive.app", "YtDlpPlugin") {
                    Ok(handle) => {
                        app.manage(YtDlpPluginState {
                            handle: Some(handle),
                        });
                    }
                    Err(e) => {
                        eprintln!(
                            "[ytdlp] Failed to register YtDlpPlugin (continuing without it): {e}"
                        );
                        tracing::error!(
                            "Failed to register YtDlpPlugin (app will boot; downloads unavailable): {e}"
                        );
                        app.manage(YtDlpPluginState::<R> { handle: None });
                    }
                }
            }
            #[cfg(not(target_os = "android"))]
            {
                let _ = (app, api);
            }
            Ok(())
        })
        .build()
}

#[cfg(target_os = "android")]
fn with_plugin_state<T>(
    app: &AppHandle,
    f: impl FnOnce(&YtDlpPluginState<tauri::Wry>) -> AppResult<T>,
) -> AppResult<T> {
    let state = app
        .try_state::<YtDlpPluginState<tauri::Wry>>()
        .ok_or_else(|| AppError::Download(PLUGIN_UNAVAILABLE.into()))?;
    f(&state)
}

/// Execute yt-dlp via the Kotlin plugin.
pub fn execute(app: &AppHandle, args: &[String]) -> AppResult<YtDlpOutput> {
    #[cfg(target_os = "android")]
    {
        with_plugin_state(app, |state| state.execute(args))
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, args);
        Err(AppError::Download(
            "youtubedl-android is only available on Android".into(),
        ))
    }
}

/// Query the embedded yt-dlp version.
pub fn version(app: &AppHandle) -> AppResult<String> {
    #[cfg(target_os = "android")]
    {
        with_plugin_state(app, |state| state.version())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err(AppError::Download(
            "youtubedl-android is only available on Android".into(),
        ))
    }
}

/// Trigger yt-dlp update via the Kotlin plugin.
pub fn update(app: &AppHandle) -> AppResult<String> {
    #[cfg(target_os = "android")]
    {
        with_plugin_state(app, |state| state.update())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err(AppError::Download(
            "youtubedl-android is only available on Android".into(),
        ))
    }
}

/// Share a text file (settings backup) via the Android share sheet.
pub fn share_text_file(
    app: &AppHandle,
    filename: &str,
    text: &str,
    mime: &str,
    title: &str,
) -> AppResult<()> {
    #[cfg(target_os = "android")]
    {
        with_plugin_state(app, |state| state.share_file(filename, text, mime, title))
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, filename, text, mime, title);
        Err(AppError::Download(
            "File sharing is only available on Android".into(),
        ))
    }
}

/// Unpack/locate Android-native ffmpeg + ffprobe via youtubedl-android FFmpeg.init.
pub fn ensure_media_tools(app: &AppHandle) -> AppResult<MediaToolsStatus> {
    #[cfg(target_os = "android")]
    {
        with_plugin_state(app, |state| state.ensure_media_tools())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err(AppError::Download(
            "Android media tools are only available on Android".into(),
        ))
    }
}

/// Result of exporting an on-device scene into public Movies/Pictures (R34).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveToGalleryResult {
    pub uri: String,
    pub display_name: String,
}

/// Build a MediaStore display name from the scene title and source path.
pub fn gallery_display_name(title: &str, path: &str) -> String {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .unwrap_or_else(|| "bin".to_string());
    let mut stem: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    stem = stem.trim().trim_matches('.').to_string();
    if stem.is_empty() {
        stem = std::path::Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("scene")
            .to_string();
    }
    if stem.chars().count() > 80 {
        stem = stem.chars().take(80).collect();
        stem = stem.trim_end_matches('.').to_string();
        if stem.is_empty() {
            stem = "scene".to_string();
        }
    }
    format!("{stem}.{ext}")
}

/// Copy an on-device file into public Movies/Pictures and open the share sheet.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn save_to_gallery(
    app: &AppHandle,
    path: &str,
    display_name: &str,
    mime: &str,
) -> AppResult<SaveToGalleryResult> {
    #[cfg(target_os = "android")]
    {
        use serde_json::json;
        with_plugin_state(app, |state| {
            let response: PluginResponse = state
                .handle()?
                .run_mobile_plugin(
                    "saveToGallery",
                    json!({
                        "path": path,
                        "displayName": display_name,
                        "mime": mime,
                        "share": true,
                    }),
                )
                .map_err(|e| AppError::Other(format!("saveToGallery failed: {e}")))?;
            if response.ok.unwrap_or(false) {
                Ok(SaveToGalleryResult {
                    uri: response.uri.unwrap_or_default(),
                    display_name: response
                        .display_name
                        .unwrap_or_else(|| display_name.to_string()),
                })
            } else {
                Err(AppError::Other(
                    response
                        .message
                        .unwrap_or_else(|| "saveToGallery failed".into()),
                ))
            }
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, path, display_name, mime);
        Err(AppError::Other(
            "Save to Movies / Gallery is only available on Android".into(),
        ))
    }
}

/// Open a local file in another Android app (system chooser) through the
/// FileProvider; `file://` URIs are rejected across apps on Android 7+.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn open_file(app: &AppHandle, path: &str) -> AppResult<()> {
    #[cfg(target_os = "android")]
    {
        use serde_json::json;
        with_plugin_state(app, |state| {
            let response: PluginResponse = state
                .handle()?
                .run_mobile_plugin("openFile", json!({ "path": path, "mime": "" }))
                .map_err(|e| AppError::Other(format!("openFile failed: {e}")))?;
            if response.ok.unwrap_or(false) {
                Ok(())
            } else {
                Err(AppError::Other(
                    response
                        .message
                        .unwrap_or_else(|| "no app can open this file".into()),
                ))
            }
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, path);
        Err(AppError::Other("open_file is Android-only".into()))
    }
}

/// Run ffmpeg or ffprobe through the Kotlin plugin (Android-native binaries).
/// Returns combined stdout/stderr text on success.
pub fn execute_media(app: &AppHandle, tool: &str, args: &[String]) -> AppResult<String> {
    #[cfg(target_os = "android")]
    {
        with_plugin_state(app, |state| state.execute_media_text(tool, args))
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, tool, args);
        Err(AppError::Download(
            "Android media tools are only available on Android".into(),
        ))
    }
}

/// Payload for the Android download foreground notification.
#[derive(Debug, Clone)]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub struct KeepAliveNotice {
    pub title: String,
    pub text: String,
    pub progress: i32,
    pub pause_ids: Vec<String>,
    pub cancel_ids: Vec<String>,
    pub job_ids: Vec<String>,
    pub can_pause: bool,
    pub grouped: bool,
    pub jobs_json: String,
}

/// Pending shade action pulled from [DownloadNotificationBridge] on Android.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingDownloadNotification {
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub job_ids: String,
    #[serde(default)]
    pub open_downloads: bool,
}

#[cfg(target_os = "android")]
fn keep_alive_payload(notice: &KeepAliveNotice) -> serde_json::Value {
    serde_json::json!({
        "title": notice.title,
        "text": notice.text,
        "progress": notice.progress,
        "pauseIds": notice.pause_ids.join(","),
        "cancelIds": notice.cancel_ids.join(","),
        "jobIds": notice.job_ids.join(","),
        "canPause": notice.can_pause,
        "grouped": notice.grouped,
        "jobsJson": notice.jobs_json,
    })
}

/// Best-effort Android keep-alive / WorkManager helpers (no-op off Android).
pub fn start_keep_alive(app: &AppHandle, notice: &KeepAliveNotice) {
    #[cfg(target_os = "android")]
    {
        let payload = keep_alive_payload(notice);
        let _ = with_plugin_state(app, |state| {
            let _ = state
                .handle()?
                .run_mobile_plugin::<PluginResponse>("startKeepAlive", payload);
            Ok(())
        });
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, notice);
    }
}

/// Take + clear a pending notification tap / Pause / Cancel. Desktop returns empty.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn take_pending_download_notification(
    app: &AppHandle,
) -> AppResult<PendingDownloadNotification> {
    #[cfg(target_os = "android")]
    {
        with_plugin_state(app, |state| {
            let response: PendingDownloadNotification = state
                .handle()?
                .run_mobile_plugin("getPendingDownloadNotification", serde_json::json!({}))
                .map_err(|e| {
                    AppError::Download(format!("download notification plugin invoke failed: {e}"))
                })?;
            Ok(response)
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(PendingDownloadNotification::default())
    }
}

pub fn stop_keep_alive(app: &AppHandle) {
    #[cfg(target_os = "android")]
    {
        use serde_json::json;
        let _ = with_plugin_state(app, |state| {
            let _ = state
                .handle()?
                .run_mobile_plugin::<PluginResponse>("stopKeepAlive", json!({}));
            Ok(())
        });
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
    }
}

/// Keep the process alive while Android LAN hosting is on (separate notification
/// from download keep-alive).
pub fn start_lan_share_keep_alive(app: &AppHandle, title: &str, text: &str) {
    #[cfg(target_os = "android")]
    {
        use serde_json::json;
        let _ = with_plugin_state(app, |state| {
            let _ = state.handle()?.run_mobile_plugin::<PluginResponse>(
                "startLanShareKeepAlive",
                json!({ "title": title, "text": text }),
            );
            Ok(())
        });
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, title, text);
    }
}

pub fn stop_lan_share_keep_alive(app: &AppHandle) {
    #[cfg(target_os = "android")]
    {
        use serde_json::json;
        let _ = with_plugin_state(app, |state| {
            let _ = state
                .handle()?
                .run_mobile_plugin::<PluginResponse>("stopLanShareKeepAlive", json!({}));
            Ok(())
        });
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
    }
}

pub fn schedule_pending_resume(app: &AppHandle, require_unmetered: bool) {
    #[cfg(target_os = "android")]
    {
        use serde_json::json;
        let _ = with_plugin_state(app, |state| {
            let _ = state.handle()?.run_mobile_plugin::<PluginResponse>(
                "schedulePendingResume",
                json!({ "requireUnmetered": require_unmetered }),
            );
            Ok(())
        });
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, require_unmetered);
    }
}

pub fn cancel_pending_resume(app: &AppHandle) {
    #[cfg(target_os = "android")]
    {
        use serde_json::json;
        let _ = with_plugin_state(app, |state| {
            let _ = state
                .handle()?
                .run_mobile_plugin::<PluginResponse>("cancelPendingResume", json!({}));
            Ok(())
        });
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
    }
}

/// Immersive video fullscreen on Android: hide the system bars and (for
/// landscape video) lock to sensor-landscape. No-op elsewhere — desktop and
/// browsers use the HTML Fullscreen API.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn set_immersive(app: &AppHandle, enabled: bool, landscape: bool) -> AppResult<()> {
    #[cfg(target_os = "android")]
    {
        use serde_json::json;
        with_plugin_state(app, |state| {
            let response: PluginResponse = state
                .handle()?
                .run_mobile_plugin(
                    "setImmersive",
                    json!({ "enabled": enabled, "landscape": landscape }),
                )
                .map_err(|e| AppError::Other(format!("setImmersive failed: {e}")))?;
            if response.ok.unwrap_or(false) {
                Ok(())
            } else {
                Err(AppError::Other(
                    response
                        .message
                        .unwrap_or_else(|| "setImmersive failed".into()),
                ))
            }
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, enabled, landscape);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_display_name_sanitizes_title_and_keeps_extension() {
        assert_eq!(
            gallery_display_name("Clip: one/two", r"C:\lib\clip.mp4"),
            "Clip_ one_two.mp4"
        );
    }

    #[test]
    fn gallery_display_name_falls_back_to_file_stem() {
        assert_eq!(gallery_display_name("   ", "/lib/scene.webm"), "scene.webm");
    }
}
