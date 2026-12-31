use crate::error::AppResult;
use crate::models::{
    AppSettings, BatchUpdateScenesRequest, BatchUpdateScenesResult, BrowseKind, BrowseOrientation,
    CheckSavedSearchResult, Collection, CreateCollectionRequest, DownloadJob, DuplicateGroup,
    ExportCollectionRequest, ExportCollectionResult, FfmpegStatus, HealthResponse, LanHost,
    LibraryStats, MarkWatchedRequest, MarkWatchedResult, MediaItem, MergeDuplicatesResult,
    OrphanSidecar, Performer, PornhubCategoryEntry, SaveSearchRequest, SavedSearch, ScanResult,
    Scene, SceneFilter, SceneSort, SiteInfo, Studio, SubtitleTrack, Tag, UpdateCollectionRequest,
    UpdateSavedSearchRequest, UpdateSceneRequest, VaultActionResult, VaultScene, VaultStatus,
    WatchProgress, WatchlistPollResult, WatchlistStatus,
};
use crate::state::AppState;
use crate::vault::CookieSiteInfo;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

type CmdResult<T> = Result<T, String>;

fn map_err<T>(result: AppResult<T>) -> CmdResult<T> {
    result.map_err(|e| e.to_string())
}

/// Refuse a scene whose files are in the vault while the vault is locked.
///
/// IPC is not behind the LAN gate, so this is the local equivalent: a stale UI
/// holding an id from before the lock must not get its path, title or
/// thumbnail, and must not be able to hand the file to an external player.
fn ensure_scene_visible(state: &AppState, scene: &Scene) -> CmdResult<()> {
    let path = scene.path.as_deref().unwrap_or_default();
    let thumb = scene.thumb.as_deref().unwrap_or_default();
    if (state.media_vault.is_vault_path(path) || state.media_vault.is_vault_path(thumb))
        && !state.media_vault.is_unlocked()
    {
        return Err("Scene not found".to_string());
    }
    Ok(())
}

#[tauri::command]
pub fn health() -> HealthResponse {
    AppState::health()
}

#[tauri::command]
pub async fn list_sites(state: State<'_, Arc<AppState>>) -> Result<Vec<SiteInfo>, String> {
    Ok(state.list_sites().await)
}

#[tauri::command]
pub async fn browse(
    state: State<'_, Arc<AppState>>,
    site_id: String,
    kind: BrowseKind,
    slug: String,
    page: Option<u32>,
    orientation: Option<BrowseOrientation>,
    filters: Option<crate::models::BrowseFilters>,
) -> CmdResult<crate::models::BrowsePage> {
    map_err(
        state
            .browse(
                &site_id,
                kind,
                &slug,
                page.unwrap_or(1),
                orientation,
                filters.unwrap_or_default(),
            )
            .await,
    )
}

#[tauri::command]
pub async fn list_site_categories(
    state: State<'_, Arc<AppState>>,
    site_id: String,
    group: Option<String>,
) -> CmdResult<Vec<crate::models::SiteCategory>> {
    map_err(state.list_site_categories(&site_id, group.as_deref()).await)
}

#[tauri::command]
pub fn put_browse_cache(
    state: State<'_, Arc<AppState>>,
    site_id: String,
    kind: String,
    slug: String,
    page: u32,
    orientation: Option<String>,
    payload: crate::models::BrowsePage,
    ttl_secs: Option<i64>,
) -> CmdResult<()> {
    map_err(state.db.put_browse_cache(
        &site_id,
        &kind,
        &slug,
        page,
        orientation.as_deref(),
        &payload,
        ttl_secs.unwrap_or(86_400),
    ))
}

#[tauri::command]
pub fn get_browse_cache(
    state: State<'_, Arc<AppState>>,
    site_id: String,
    kind: String,
    slug: String,
    page: u32,
    orientation: Option<String>,
    allow_stale: Option<bool>,
) -> CmdResult<Option<crate::models::BrowsePage>> {
    map_err(state.db.get_browse_cache(
        &site_id,
        &kind,
        &slug,
        page,
        orientation.as_deref(),
        allow_stale.unwrap_or(true),
    ))
}

#[tauri::command]
pub async fn queue_download(
    state: State<'_, Arc<AppState>>,
    url: String,
    adapter: Option<String>,
    title: Option<String>,
) -> CmdResult<DownloadJob> {
    map_err(
        state
            .queue_download(&url, adapter.as_deref(), title.as_deref())
            .await,
    )
}

#[tauri::command]
pub async fn queue_downloads(
    state: State<'_, Arc<AppState>>,
    urls: Vec<String>,
) -> CmdResult<Vec<DownloadJob>> {
    map_err(state.queue_downloads(&urls).await)
}

#[tauri::command]
pub fn list_downloads(state: State<'_, Arc<AppState>>) -> CmdResult<Vec<DownloadJob>> {
    map_err(state.list_downloads())
}

#[tauri::command]
pub fn reorder_downloads(state: State<'_, Arc<AppState>>, job_ids: Vec<String>) -> CmdResult<()> {
    map_err(state.reorder_downloads(&job_ids))
}

#[tauri::command]
pub fn set_download_start_after(
    state: State<'_, Arc<AppState>>,
    id: String,
    start_after: Option<String>,
) -> CmdResult<DownloadJob> {
    map_err(state.set_download_start_after(&id, start_after))
}

#[tauri::command]
pub fn cancel_download(state: State<'_, Arc<AppState>>, id: String) -> CmdResult<()> {
    map_err(state.cancel_download(&id))
}

#[tauri::command]
pub fn pause_download(state: State<'_, Arc<AppState>>, id: String) -> CmdResult<()> {
    map_err(state.pause_download(&id))
}

#[tauri::command]
pub fn resume_download(state: State<'_, Arc<AppState>>, id: String) -> CmdResult<()> {
    map_err(state.resume_download(&id))
}

#[tauri::command]
pub fn retry_download(state: State<'_, Arc<AppState>>, id: String) -> CmdResult<()> {
    map_err(state.retry_download(&id))
}

#[tauri::command]
pub fn delete_download(state: State<'_, Arc<AppState>>, id: String) -> CmdResult<()> {
    map_err(state.delete_download(&id))
}

#[tauri::command]
pub fn update_network_state(
    state: State<'_, Arc<AppState>>,
    connection_type: String,
    metered: bool,
) -> CmdResult<()> {
    state.network_monitor.set_connection_type(&connection_type);
    state.network_monitor.set_metered(metered);
    // Immediately check and update downloads
    let monitor = state.network_monitor.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = monitor.check_and_update_downloads().await {
            tracing::warn!(
                "[network] failed to update downloads after network change: {}",
                e
            );
        }
    });
    Ok(())
}

#[derive(serde::Serialize)]
pub struct NetworkInfo {
    connection_type: String,
    metered: bool,
}

#[tauri::command]
pub fn get_network_info(state: State<'_, Arc<AppState>>) -> CmdResult<NetworkInfo> {
    Ok(NetworkInfo {
        connection_type: state.network_monitor.connection_type(),
        metered: state.network_monitor.is_metered(),
    })
}

#[tauri::command]
pub async fn queue_bulk_import(
    state: State<'_, Arc<AppState>>,
    urls: Vec<String>,
    expand_browse: bool,
    import_all: bool,
) -> CmdResult<crate::models::BulkImportResult> {
    map_err(
        state
            .queue_bulk_import(&urls, expand_browse, import_all)
            .await,
    )
}

#[cfg(target_os = "android")]
fn split_job_ids(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

/// Android download notification: take + clear a pending tap or Pause/Cancel
/// action. Pause/cancel reuse the same queue commands as the Downloads page.
/// Desktop returns an empty payload.
#[tauri::command]
pub fn consume_download_notification(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> CmdResult<crate::mobile::ytdlp_bridge::PendingDownloadNotification> {
    #[cfg(target_os = "android")]
    {
        let pending = crate::mobile::ytdlp_bridge::take_pending_download_notification(&app)
            .unwrap_or_default();
        let ids = split_job_ids(&pending.job_ids);
        match pending.action.as_str() {
            "pause" => {
                for id in &ids {
                    let _ = state.pause_download(id);
                }
            }
            "cancel" => {
                for id in &ids {
                    let _ = state.cancel_download(id);
                }
            }
            _ => {}
        }
        Ok(pending)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, state);
        Ok(crate::mobile::ytdlp_bridge::PendingDownloadNotification::default())
    }
}

/// Android share-target intake: take + clear the pending shared text stashed by
/// ShareIntentPlugin (ACTION_SEND / ACTION_SEND_MULTIPLE, text/plain, and
/// ACTION_VIEW of an http(s) URL or video file).
/// Returns `None` on desktop and when nothing was shared.
#[tauri::command]
pub fn get_pending_share(app: AppHandle) -> CmdResult<Option<String>> {
    #[cfg(target_os = "android")]
    {
        map_err(crate::mobile::share::take_pending(&app))
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(None)
    }
}

/// Android screenshot / recents block (R51). Sets FLAG_SECURE while App Lock
/// or Private Mode is enabled. Desktop and iOS succeed without changing anything.
#[tauri::command]
pub fn set_screenshot_guard(app: AppHandle, enabled: bool) -> CmdResult<()> {
    map_err(crate::mobile::screenshot_guard::set_enabled(&app, enabled))
}

/// Share a text file (settings backup JSON) via the Android system share
/// sheet. Android-only: Web Share with files and `<a download>` are both
/// unreliable in the WebView, and scoped storage forbids direct writes to
/// shared Downloads — so the Kotlin plugin writes to app cache and shares
/// through FileProvider.
#[tauri::command]
pub fn share_text_file(
    app: AppHandle,
    filename: String,
    text: String,
    mime: Option<String>,
    title: Option<String>,
) -> CmdResult<()> {
    map_err(crate::mobile::ytdlp_bridge::share_text_file(
        &app,
        &filename,
        &text,
        mime.as_deref().unwrap_or("application/json"),
        title.as_deref().unwrap_or("Share backup"),
    ))
}

#[tauri::command]
pub fn list_scenes(
    state: State<'_, Arc<AppState>>,
    query: Option<String>,
    sort: Option<SceneSort>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> CmdResult<Vec<Scene>> {
    map_err(state.list_scenes(query.as_deref(), sort.unwrap_or_default(), limit, offset))
}

#[tauri::command]
pub fn delete_scene(
    state: State<'_, Arc<AppState>>,
    id: String,
    delete_files: Option<bool>,
) -> CmdResult<()> {
    map_err(state.delete_scene(&id, delete_files.unwrap_or(false)))
}

#[tauri::command]
pub fn restore_scene(state: State<'_, Arc<AppState>>, id: String) -> CmdResult<()> {
    map_err(state.restore_scene(&id))
}

#[tauri::command]
pub fn ensure_performer(state: State<'_, Arc<AppState>>, name: String) -> CmdResult<Performer> {
    map_err(state.ensure_performer(&name))
}

#[tauri::command]
pub fn list_performers(
    state: State<'_, Arc<AppState>>,
    query: Option<String>,
    cup_size: Option<String>,
    hair_color: Option<String>,
) -> CmdResult<Vec<Performer>> {
    map_err(state.list_performers(query.as_deref(), cup_size.as_deref(), hair_color.as_deref()))
}

#[tauri::command]
pub fn list_tags(state: State<'_, Arc<AppState>>) -> CmdResult<Vec<Tag>> {
    map_err(state.list_tags())
}

#[tauri::command]
pub fn get_settings(state: State<'_, Arc<AppState>>) -> CmdResult<AppSettings> {
    map_err(state.get_settings_public())
}

#[tauri::command]
pub fn get_watch_folder_status(
    state: State<'_, Arc<AppState>>,
) -> CmdResult<crate::models::WatchFolderStatus> {
    Ok(state.watch_folder_status())
}

#[tauri::command]
pub fn get_scheduled_backup_status(
    state: State<'_, Arc<AppState>>,
) -> CmdResult<crate::models::ScheduledBackupStatus> {
    Ok(state.scheduled_backup_status())
}

#[tauri::command]
pub fn save_settings(
    _app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
    settings: AppSettings,
) -> CmdResult<()> {
    let _prev = state.get_settings().ok();
    map_err(state.save_settings(&settings))?;
    #[cfg(not(mobile))]
    if _prev
        .as_ref()
        .is_none_or(|p| crate::desktop::tray_settings_changed(p, &settings))
    {
        crate::desktop::sync_from_settings(&_app, &settings);
    }
    Ok(())
}

#[tauri::command]
pub async fn scan_library(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> CmdResult<ScanResult> {
    let app_state = state.inner().clone();
    let app_for_scan = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let settings = app_state.db.get_settings().map_err(|e| e.to_string())?;
            let path = AppState::validate_library_path(&settings.library_path, &app_state.data_dir)
                .map_err(|e| e.to_string())?;
            let rules = settings.auto_tag_rules.clone();
            let app_for_progress = app_for_scan.clone();
            crate::library::LibraryScanner::scan(
                &app_state.db,
                &path,
                &rules,
                Some(Box::new(move |progress| {
                    let _ = app_for_progress.emit("library:scan-progress", progress);
                })),
            )
            .map_err(|e| e.to_string())
        }))
        .map_err(|_| "Library scan panicked — skipped unreadable files.".to_string())?
    })
    .await
    .map_err(|e| e.to_string())??;

    // Best-effort thumb generation after scan (does not fail the scan).
    let thumbs_state = state.inner().clone();
    let _ = thumbs_state.generate_missing_thumbs().await;

    if result.added + result.updated > 0 {
        let settings = state.db.get_settings().unwrap_or_default();
        if settings.notify_library_scan && settings.notifications_allowed() {
            use tauri_plugin_notification::NotificationExt;
            let body = format!("{} added, {} updated", result.added, result.updated);
            let _ = app
                .notification()
                .builder()
                .title("Library scan finished")
                .body(body)
                .show();
        }
    }

    Ok(result)
}

#[tauri::command]
pub async fn generate_missing_thumbs(
    state: State<'_, Arc<AppState>>,
) -> CmdResult<crate::models::ThumbGenResult> {
    map_err(state.generate_missing_thumbs().await)
}

/// (Re)compute MD5 + OSHASH for library files missing them (one-shot repair
/// after the fingerprint fix; afterwards hashes are written at import time).
#[tauri::command]
pub async fn rehash_scene_hashes(
    state: State<'_, Arc<AppState>>,
) -> CmdResult<crate::models::RehashResult> {
    map_err(state.rehash_scene_hashes().await)
}

#[tauri::command]
pub async fn resolve_media_details(
    state: State<'_, Arc<AppState>>,
    url: String,
) -> CmdResult<MediaItem> {
    map_err(state.resolve_media_details(&url).await)
}

/// Read-only site comments for a media URL (R49). No writes anywhere.
#[tauri::command]
pub async fn resolve_media_comments(
    state: State<'_, Arc<AppState>>,
    url: String,
) -> CmdResult<crate::models::MediaCommentsResult> {
    map_err(state.resolve_media_comments(&url).await)
}

#[tauri::command]
pub async fn resolve_stream_url(state: State<'_, Arc<AppState>>, url: String) -> CmdResult<String> {
    map_err(state.resolve_stream_url(&url).await)
}

#[tauri::command]
pub async fn record_livestream(
    state: State<'_, Arc<AppState>>,
    url: String,
    duration_secs: Option<u32>,
) -> CmdResult<DownloadJob> {
    map_err(state.record_livestream(&url, duration_secs).await)
}

#[tauri::command]
pub async fn resolve_livestream(
    state: State<'_, Arc<AppState>>,
    url: String,
) -> CmdResult<serde_json::Value> {
    let proxy_referer = crate::sites::urls::livestream_proxy_referer(&url);
    let embed_url = crate::sites::urls::derive_embed_url(&url);
    // Resolve via the native/yt-dlp cascade. If it fails, fall back to the
    // embed iframe (e.g. Chaturbate affiliate embed with embed_video_only=1).
    // The failure reason is surfaced as `stream_error` so the UI can show why
    // direct HLS was unavailable (cookies, separate A/V, expired session…).
    // `audio_url` carries a separate audio chunklist for cams that serve split
    // audio/video streams; the player syncs it with the video element.
    //
    // On success cam URLs are proxy-wrapped (Referer/cookie/TLS-gated CDNs
    // 403 a bare WebView fetch; see `AppState::proxied_livestream_url`).
    // Aggregator listing URLs (CamsFinder / CamGirlFinder) detect as those
    // sites, so wrap by the resolved CDN host and replay the underlying
    // Chaturbate/Stripchat room as Referer.
    // Await media-server readiness first: the loopback/LAN server starts in
    // a boot task, and resolves that beat it would embed no token (bare CDN
    // URL → frozen poster).
    let _ = state.ensure_media_server().await;
    let wrap = |u: &str| -> String {
        if crate::sites::urls::livestream_needs_proxy(&url, u) {
            // Local IPC: no caller token (loopback falls back to its own).
            state.proxied_livestream_url(u, &proxy_referer, None)
        } else {
            u.to_string()
        }
    };
    let (stream_url, audio_url, stream_error) = match state.resolve_livestream_urls(&url).await {
        Ok((v, a)) => (wrap(&v), a.as_deref().map(wrap), String::new()),
        Err(e) => {
            tracing::warn!(
                "resolve_stream_url failed for live stream, falling back to embed iframe: {}",
                e
            );
            (
                String::new(),
                None,
                e.to_string().replace("site error:", "").trim().to_string(),
            )
        }
    };
    Ok(serde_json::json!({
        "stream_url": stream_url,
        "audio_url": audio_url,
        "embed_url": embed_url,
        "stream_error": stream_error,
    }))
}

/// Open a URL in a native secondary webview window ("in-app viewer").
///
/// Top-level webview loads ignore `X-Frame-Options`, so sites that block
/// embedding (CamsFinder and most cam sites) render fully — cookies, age
/// gates, native player. The frontend falls back to the external browser when
/// this errors (e.g. Android < 12L without multi-window support).
#[tauri::command]
pub async fn open_in_app_viewer(app: tauri::AppHandle, url: String) -> Result<(), String> {
    crate::viewer::open_viewer(&app, &url)
}

#[tauri::command]
pub fn find_duplicates(state: State<'_, Arc<AppState>>) -> CmdResult<Vec<DuplicateGroup>> {
    map_err(state.find_duplicates())
}

#[tauri::command]
pub fn merge_duplicates(
    state: State<'_, Arc<AppState>>,
    keep_id: String,
    remove_ids: Vec<String>,
    delete_files: Option<bool>,
) -> CmdResult<MergeDuplicatesResult> {
    map_err(state.merge_duplicates(&keep_id, &remove_ids, delete_files.unwrap_or(false)))
}

#[tauri::command]
pub fn list_cookie_sites(state: State<'_, Arc<AppState>>) -> CmdResult<Vec<CookieSiteInfo>> {
    map_err(state.list_cookie_sites())
}

#[tauri::command]
pub fn save_site_cookies(
    state: State<'_, Arc<AppState>>,
    site_id: String,
    cookies: String,
) -> CmdResult<()> {
    map_err(state.save_site_cookies(&site_id, &cookies))
}

/// Open the in-app login browser for a site and return the cookies captured
/// once the user finishes (the frontend stores them via `save_site_cookies`,
/// which also covers Remote LAN hosts). Async: reading webview cookies from a
/// synchronous command deadlocks on Windows.
#[tauri::command]
pub async fn cookie_login(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    site_id: String,
) -> CmdResult<crate::cookie_login::CookieLoginResult> {
    let (display_name, base_url) = map_err(state.site_login_info(&site_id))?;
    let target = crate::cookie_login::login_target(&site_id, &base_url);
    map_err(crate::cookie_login::capture(&app, &site_id, &display_name, &target).await)
}

/// Desktop: save (`save = true`) or cancel the open login window.
#[tauri::command]
pub fn cookie_login_finish(app: AppHandle, save: bool) -> CmdResult<()> {
    map_err(crate::cookie_login::finish(&app, save))
}

#[tauri::command]
pub fn delete_site_cookies(state: State<'_, Arc<AppState>>, site_id: String) -> CmdResult<()> {
    map_err(state.delete_site_cookies(&site_id))
}

/// Open the in-app login window that harvests a site's session cookies from a
/// WebView (Android only). The frontend then polls [`poll_cookie_harvest`].
#[tauri::command]
pub fn catch_login_cookies(app: AppHandle, site_id: String) -> CmdResult<()> {
    let url = crate::mobile::cookie_harvest::login_url_for_site(&site_id)
        .map(str::to_string)
        .ok_or_else(|| {
            format!("No known login page for '{site_id}'. Use the DevTools / JSON import instead.")
        })?;
    map_err(crate::mobile::cookie_harvest::open_login(
        &app, &site_id, &url,
    ))
}

/// Take + clear the in-app login window state.
///
/// `state: "pending"` while the window is still open; otherwise `"harvest"`
/// (with the cookie jar), `"cancelled"` or `"timeout"`.
#[tauri::command]
pub fn poll_cookie_harvest(
    app: AppHandle,
) -> CmdResult<crate::mobile::cookie_harvest::HarvestPoll> {
    map_err(crate::mobile::cookie_harvest::poll(&app))
}

/// Availability of the Termux RUN_COMMAND bridge (custom fork, Android only).
#[tauri::command]
pub fn termux_status(app: AppHandle) -> CmdResult<crate::mobile::termux_bridge::TermuxStatus> {
    map_err(crate::mobile::termux_bridge::status(&app))
}

/// Push the stored Netscape cookie jar for a site into the Termux home
/// (`$HOME/arc-hive/<site>.cookies`) via the RUN_COMMAND intent, for manual
/// `yt-dlp` workflows inside Termux.
#[tauri::command]
pub fn termux_push_cookies(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    site_id: String,
) -> CmdResult<()> {
    // Site ids become a path component inside Termux own home; keep it strict.
    let safe = site_id.trim().to_ascii_lowercase();
    if safe.is_empty()
        || !safe
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("Invalid site id".into());
    }

    let netscape = map_err(state.vault.export_netscape(&safe))?
        .ok_or_else(|| format!("No cookies stored for '{safe}'. Catch or import cookies first."))?;

    let home = crate::mobile::termux_bridge::TERMUX_HOME;
    let dir = format!("{home}/arc-hive");
    let file = format!("{dir}/{safe}.cookies");
    let script = format!("mkdir -p \"{dir}\" && cat > \"{file}\"");
    let cmd = crate::mobile::termux_bridge::RunCommand {
        executable: crate::mobile::termux_bridge::TERMUX_SH.to_string(),
        arguments: vec!["-c".to_string(), script],
        stdin: Some(netscape),
        workdir: Some(home.to_string()),
        label: Some(format!("ArcHive cookies: {safe}")),
    };
    map_err(crate::mobile::termux_bridge::send_run_command(&app, &cmd))
}

#[tauri::command]
pub fn export_settings_backup(
    state: State<'_, Arc<AppState>>,
) -> CmdResult<crate::models::SettingsBackup> {
    map_err(state.export_settings_backup())
}

#[tauri::command]
pub fn export_settings_backup_with_cookies(
    state: State<'_, Arc<AppState>>,
    password: String,
) -> CmdResult<crate::models::SettingsBackup> {
    map_err(state.export_settings_backup_with_cookies(&password))
}

#[tauri::command]
pub fn export_library_backup(
    state: State<'_, Arc<AppState>>,
    path: Option<String>,
) -> CmdResult<crate::models::LibraryBackupExportResult> {
    map_err(state.export_library_backup(path.as_deref()))
}

#[tauri::command]
pub fn dry_run_library_backup(
    state: State<'_, Arc<AppState>>,
    path: String,
) -> CmdResult<crate::models::LibraryBackupDryRun> {
    map_err(state.dry_run_library_backup(&path))
}

#[tauri::command]
pub fn restore_library_backup(
    state: State<'_, Arc<AppState>>,
    path: String,
    options: Option<crate::models::LibraryBackupRestoreOptions>,
) -> CmdResult<crate::models::LibraryBackupRestoreResult> {
    let opts = options.unwrap_or(crate::models::LibraryBackupRestoreOptions {
        library_path_remap: None,
    });
    map_err(state.restore_library_backup(&path, &opts))
}

#[tauri::command]
pub fn export_library_metadata(
    state: State<'_, Arc<AppState>>,
) -> CmdResult<crate::models::LibraryMetadataExport> {
    map_err(state.export_library_metadata())
}

#[tauri::command]
pub fn merge_performers(
    state: State<'_, Arc<AppState>>,
    keep_id: String,
    source_id: String,
) -> CmdResult<crate::models::MergePerformersResult> {
    map_err(state.merge_performers(&keep_id, &source_id))
}

#[tauri::command]
pub fn set_tag_parent(
    state: State<'_, Arc<AppState>>,
    tag_id: String,
    parent_id: Option<String>,
) -> CmdResult<crate::models::Tag> {
    map_err(state.set_tag_parent(&tag_id, parent_id.as_deref()))
}

#[tauri::command]
pub fn import_settings_backup(
    _app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
    backup: crate::models::SettingsBackup,
    options: Option<crate::models::SettingsBackupImportOptions>,
) -> CmdResult<crate::models::SettingsBackupImportResult> {
    let opts = options.unwrap_or(crate::models::SettingsBackupImportOptions {
        include_remote_credentials: false,
        password: None,
    });
    let result = map_err(state.import_settings_backup(&backup, &opts))?;
    #[cfg(not(mobile))]
    if let Ok(settings) = state.get_settings() {
        crate::desktop::sync_from_settings(&_app, &settings);
    }
    Ok(result)
}

#[tauri::command]
pub async fn resolve_standalone(
    state: State<'_, Arc<AppState>>,
    url: String,
) -> CmdResult<MediaItem> {
    map_err(state.resolve_standalone(&url).await)
}

#[tauri::command]
pub async fn discover_lan_hosts(timeout_ms: Option<u64>) -> CmdResult<Vec<LanHost>> {
    let timeout = timeout_ms.unwrap_or(4000);
    tauri::async_runtime::spawn_blocking(move || crate::discovery::discover_lan_hosts(timeout))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn start_lan_server(
    state: State<'_, Arc<AppState>>,
    port: u16,
) -> CmdResult<serde_json::Value> {
    let token = map_err(state.ensure_lan_server(port).await)?;
    Ok(serde_json::json!({ "token": token, "port": port, "auth_required": !token.is_empty() }))
}

#[tauri::command]
pub async fn stop_lan_server(state: State<'_, Arc<AppState>>) -> CmdResult<()> {
    map_err(state.stop_lan_server().await)
}

#[tauri::command]
pub async fn regenerate_lan_server(
    state: State<'_, Arc<AppState>>,
    port: u16,
) -> CmdResult<serde_json::Value> {
    let token = map_err(state.regenerate_lan_server(port).await)?;
    Ok(serde_json::json!({ "token": token, "port": port, "auth_required": !token.is_empty() }))
}

#[tauri::command]
pub fn list_lan_tokens(
    state: State<'_, Arc<AppState>>,
) -> CmdResult<Vec<crate::models::LanTokenInfo>> {
    map_err(state.list_lan_tokens())
}

#[tauri::command]
pub async fn create_lan_token(
    state: State<'_, Arc<AppState>>,
    label: String,
    scope: crate::models::LanTokenScope,
) -> CmdResult<crate::models::LanTokenCreated> {
    map_err(state.create_lan_token(&label, scope).await)
}

#[tauri::command]
pub async fn revoke_lan_token(state: State<'_, Arc<AppState>>, id: String) -> CmdResult<()> {
    map_err(state.revoke_lan_token(&id).await)
}

#[tauri::command]
pub fn get_scene(state: State<'_, Arc<AppState>>, id: String) -> CmdResult<Scene> {
    // A locked vault must not hand out vaulted rows (paths, titles, thumbs) to
    // any caller — including a stale UI holding an id from before the lock.
    let scene = map_err(state.get_scene(&id))?;
    ensure_scene_visible(&state, &scene)?;
    Ok(scene)
}

#[tauri::command]
pub fn update_scene(
    state: State<'_, Arc<AppState>>,
    id: String,
    body: UpdateSceneRequest,
) -> CmdResult<Scene> {
    map_err(state.update_scene(
        &id,
        body.title.as_deref(),
        body.performers.as_deref(),
        body.tags.as_deref(),
        body.rename_file.unwrap_or(false),
        body.notes.as_deref(),
        body.rating,
        body.studio_name.as_deref(),
        body.content_rating,
    ))
}

#[tauri::command]
pub async fn open_scene_in_explorer(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt;
    let scene = map_err(state.get_scene(&id))?;
    ensure_scene_visible(&state, &scene)?;
    let path = scene
        .path
        .ok_or_else(|| "Scene has no file on disk".to_string())?;
    app.opener()
        .reveal_item_in_dir(&path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn open_scene_with_default(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> CmdResult<()> {
    let scene = map_err(state.get_scene(&id))?;
    ensure_scene_visible(&state, &scene)?;
    let path = scene
        .path
        .ok_or_else(|| "Scene has no file on disk".to_string())?;
    // The opener plugin's open_path does nothing useful on Android (needs a
    // content:// URI); hand the file to other apps via our FileProvider.
    #[cfg(target_os = "android")]
    {
        map_err(crate::mobile::ytdlp_bridge::open_file(&app, &path))
    }
    #[cfg(not(target_os = "android"))]
    {
        use tauri_plugin_opener::OpenerExt;
        app.opener()
            .open_path(&path, None::<&str>)
            .map_err(|e| e.to_string())
    }
}

/// Copy an on-device scene into public Movies (videos) or Pictures (images)
/// via MediaStore, then open the Android share sheet (R34). Desktop, iOS,
/// Remote LAN, and headless builds return a clear Android-only error.
#[tauri::command]
pub async fn save_scene_to_gallery(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> CmdResult<crate::mobile::ytdlp_bridge::SaveToGalleryResult> {
    let scene = map_err(state.get_scene(&id))?;
    ensure_scene_visible(&state, &scene)?;
    let path = scene
        .path
        .ok_or_else(|| "Scene has no file on disk".to_string())?;
    let display_name = crate::mobile::ytdlp_bridge::gallery_display_name(&scene.title, &path);
    map_err(crate::mobile::ytdlp_bridge::save_to_gallery(
        &app,
        &path,
        &display_name,
        "",
    ))
}

#[tauri::command]
pub fn batch_update_scenes(
    state: State<'_, Arc<AppState>>,
    body: BatchUpdateScenesRequest,
) -> CmdResult<BatchUpdateScenesResult> {
    map_err(state.batch_update_scenes(
        &body.scene_ids,
        body.performers_add.as_deref(),
        body.tags_add.as_deref(),
        body.performers_remove.as_deref(),
        body.tags_remove.as_deref(),
    ))
}

#[tauri::command]
pub fn suggest_scene_tags(
    state: State<'_, Arc<AppState>>,
    scene_id: String,
) -> CmdResult<serde_json::Value> {
    let (performers, tags) = map_err(state.suggest_scene_tags(&scene_id))?;
    Ok(serde_json::json!({ "performers": performers, "tags": tags }))
}

#[tauri::command]
pub async fn list_pornhub_categories(
    state: State<'_, Arc<AppState>>,
    orientation: BrowseOrientation,
) -> CmdResult<Vec<PornhubCategoryEntry>> {
    map_err(state.list_pornhub_categories(orientation).await)
}

#[tauri::command]
pub async fn probe_scene_metadata(
    state: State<'_, Arc<AppState>>,
    scene_id: String,
) -> CmdResult<Scene> {
    map_err(state.probe_scene_metadata(&scene_id).await)
}

#[tauri::command]
pub fn list_scene_subtitles(
    state: State<'_, Arc<AppState>>,
    scene_id: String,
) -> CmdResult<Vec<SubtitleTrack>> {
    let scene = map_err(state.get_scene(&scene_id))?;
    ensure_scene_visible(&state, &scene)?;
    map_err(state.list_scene_subtitles(&scene_id))
}

#[tauri::command]
pub fn read_scene_subtitle(
    state: State<'_, Arc<AppState>>,
    scene_id: String,
    track_id: String,
) -> CmdResult<String> {
    let scene = map_err(state.get_scene(&scene_id))?;
    ensure_scene_visible(&state, &scene)?;
    map_err(state.read_scene_subtitle_vtt(&scene_id, &track_id))
}

#[tauri::command]
pub async fn list_url_subtitles(
    state: State<'_, Arc<AppState>>,
    url: String,
) -> CmdResult<Vec<SubtitleTrack>> {
    map_err(state.list_url_subtitles(&url).await)
}

#[tauri::command]
pub async fn read_url_subtitle(
    state: State<'_, Arc<AppState>>,
    url: String,
    lang: String,
) -> CmdResult<String> {
    map_err(state.read_url_subtitle_vtt(&url, &lang).await)
}

#[tauri::command]
pub async fn transcode_scenes(
    state: State<'_, Arc<AppState>>,
    request: crate::models::TranscodeScenesRequest,
) -> CmdResult<crate::models::TranscodeScenesResult> {
    map_err(state.transcode_scenes(request).await)
}

#[tauri::command]
pub async fn probe_library_durations(
    state: State<'_, Arc<AppState>>,
    concurrency: Option<u32>,
) -> CmdResult<crate::models::DurationProbeResult> {
    map_err(
        state
            .probe_library_durations(concurrency.unwrap_or(2) as usize)
            .await,
    )
}

#[tauri::command]
pub async fn ffmpeg_status(state: State<'_, Arc<AppState>>) -> CmdResult<FfmpegStatus> {
    map_err(state.ffmpeg_status().await)
}

#[tauri::command]
pub fn list_scenes_with_filter(
    state: State<'_, Arc<AppState>>,
    filter: SceneFilter,
    limit: Option<i64>,
    offset: Option<i64>,
) -> CmdResult<Vec<Scene>> {
    map_err(state.list_scenes_with_filter(&filter, limit, offset))
}

#[tauri::command]
pub fn list_orphan_sidecars(state: State<'_, Arc<AppState>>) -> CmdResult<Vec<OrphanSidecar>> {
    map_err(state.list_orphan_sidecars())
}

#[tauri::command]
pub fn apply_naming_template(
    state: State<'_, Arc<AppState>>,
    request: crate::models::ApplyNamingRequest,
) -> CmdResult<crate::models::ApplyNamingResult> {
    map_err(state.apply_naming_template(request))
}

/// Q43: thumbnail sidecar cache totals for the Settings storage row.
#[tauri::command]
pub fn thumb_cache_stats(
    state: State<'_, Arc<AppState>>,
) -> CmdResult<crate::models::ThumbCacheStats> {
    map_err(state.thumb_cache_stats())
}

/// Single-pass orphan + thumb-cache scan for Settings → Library.
#[tauri::command]
pub fn library_storage_stats(
    state: State<'_, Arc<AppState>>,
) -> CmdResult<crate::models::LibraryStorageStats> {
    map_err(state.library_storage_stats())
}

#[tauri::command]
pub fn delete_orphan_sidecar(state: State<'_, Arc<AppState>>, path: String) -> CmdResult<()> {
    map_err(state.delete_orphan_sidecar(&path))
}

#[tauri::command]
pub fn clear_scene_thumb(state: State<'_, Arc<AppState>>, scene_id: String) -> CmdResult<()> {
    map_err(state.clear_scene_thumb(&scene_id))
}

#[tauri::command]
pub async fn set_scene_thumb_from_frame(
    state: State<'_, Arc<AppState>>,
    scene_id: String,
    position_secs: f64,
) -> CmdResult<Scene> {
    map_err(
        state
            .set_scene_thumb_from_frame(&scene_id, position_secs)
            .await,
    )
}

#[tauri::command]
pub async fn set_scene_thumb_from_url(
    state: State<'_, Arc<AppState>>,
    scene_id: String,
    url: String,
) -> CmdResult<Scene> {
    map_err(state.set_scene_thumb_from_url(&scene_id, &url).await)
}

#[tauri::command]
pub fn set_scene_thumb_from_image(
    state: State<'_, Arc<AppState>>,
    scene_id: String,
    image: String,
) -> CmdResult<Scene> {
    map_err(state.set_scene_thumb_from_image(&scene_id, &image))
}

#[tauri::command]
pub fn clear_all_thumbs(
    state: State<'_, Arc<AppState>>,
) -> CmdResult<crate::models::ClearThumbsResult> {
    map_err(state.clear_all_thumbs())
}

#[tauri::command]
pub async fn binary_versions(
    state: State<'_, Arc<AppState>>,
) -> CmdResult<crate::models::BinaryVersions> {
    map_err(state.binary_versions().await)
}

#[tauri::command]
pub async fn get_library_stats(state: State<'_, Arc<AppState>>) -> CmdResult<LibraryStats> {
    let s = Arc::clone(&state);
    let result = tauri::async_runtime::spawn_blocking(move || s.get_library_stats())
        .await
        .map_err(|e| e.to_string())?;
    map_err(result)
}

#[tauri::command]
pub async fn get_diagnostics(
    state: State<'_, Arc<AppState>>,
) -> CmdResult<crate::models::DiagnosticsData> {
    map_err(state.get_diagnostics().await)
}

#[tauri::command]
pub fn clear_logs() -> CmdResult<()> {
    crate::log_buffer::LogBuffer::instance().clear();
    Ok(())
}

#[tauri::command]
pub fn get_recent_logs(limit: Option<usize>) -> CmdResult<Vec<crate::models::LogEntry>> {
    Ok(crate::log_buffer::LogBuffer::instance().get_recent(limit.unwrap_or(200)))
}

#[tauri::command]
pub fn record_watch_progress(
    state: State<'_, Arc<AppState>>,
    scene_id: String,
    position_secs: f64,
    duration_secs: f64,
) -> CmdResult<WatchProgress> {
    map_err(state.record_watch_progress(&scene_id, position_secs, duration_secs))
}

#[tauri::command]
pub fn get_watch_progress(
    state: State<'_, Arc<AppState>>,
    scene_id: String,
) -> CmdResult<Option<WatchProgress>> {
    map_err(state.get_watch_progress(&scene_id))
}

#[tauri::command]
pub fn list_watch_progress(state: State<'_, Arc<AppState>>) -> CmdResult<Vec<WatchProgress>> {
    map_err(state.list_watch_progress())
}

#[tauri::command]
pub fn mark_watched(
    state: State<'_, Arc<AppState>>,
    body: MarkWatchedRequest,
) -> CmdResult<MarkWatchedResult> {
    map_err(state.mark_watched(&body.scene_ids, body.watched))
}

#[tauri::command]
pub fn list_watched_source_urls(state: State<'_, Arc<AppState>>) -> CmdResult<Vec<String>> {
    map_err(state.list_watched_source_urls())
}

#[tauri::command]
pub fn save_search(
    state: State<'_, Arc<AppState>>,
    body: SaveSearchRequest,
) -> CmdResult<SavedSearch> {
    map_err(state.create_saved_search(&body))
}

#[tauri::command]
pub fn list_saved_searches(state: State<'_, Arc<AppState>>) -> CmdResult<Vec<SavedSearch>> {
    map_err(state.list_saved_searches())
}

#[tauri::command]
pub fn delete_saved_search(state: State<'_, Arc<AppState>>, id: String) -> CmdResult<bool> {
    map_err(state.delete_saved_search(&id))
}

#[tauri::command]
pub async fn check_saved_search(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> CmdResult<CheckSavedSearchResult> {
    map_err(state.check_saved_search(&id).await)
}

#[tauri::command]
pub fn update_saved_search(
    state: State<'_, Arc<AppState>>,
    id: String,
    body: UpdateSavedSearchRequest,
) -> CmdResult<bool> {
    map_err(state.set_saved_search_auto_queue(&id, body.auto_queue))
}

#[tauri::command]
pub async fn poll_watchlist(state: State<'_, Arc<AppState>>) -> CmdResult<WatchlistPollResult> {
    map_err(state.poll_watchlist_once().await)
}

#[tauri::command]
pub fn watchlist_status(state: State<'_, Arc<AppState>>) -> CmdResult<WatchlistStatus> {
    map_err(state.watchlist_status())
}

#[tauri::command]
pub fn dismiss_saved_search_news(state: State<'_, Arc<AppState>>, id: String) -> CmdResult<bool> {
    map_err(state.dismiss_saved_search_news(&id))
}

#[tauri::command]
pub fn export_performers(state: State<'_, Arc<AppState>>) -> CmdResult<Vec<Performer>> {
    map_err(state.list_performers(None, None, None))
}

#[tauri::command]
pub fn update_performer_attributes(
    state: State<'_, Arc<AppState>>,
    id: String,
    cup_size: Option<String>,
    hair_color: Option<String>,
) -> CmdResult<()> {
    map_err(state.update_performer_attributes(&id, cup_size.as_deref(), hair_color.as_deref()))
}

#[tauri::command]
pub fn set_performer_aliases(
    state: State<'_, Arc<AppState>>,
    id: String,
    aliases: Vec<String>,
) -> CmdResult<Vec<String>> {
    map_err(state.set_performer_aliases(&id, &aliases))
}

#[tauri::command]
pub fn set_performer_image(
    state: State<'_, Arc<AppState>>,
    id: String,
    image: Option<String>,
) -> CmdResult<()> {
    map_err(state.set_performer_image(&id, image.as_deref()))
}

#[tauri::command]
pub async fn install_yt_dlp(state: State<'_, Arc<AppState>>) -> CmdResult<serde_json::Value> {
    let installer = crate::mobile::binary_installer::BinaryInstaller::new(
        state.app_handle().clone(),
        state.data_dir.clone(),
    )
    .map_err(|e| e.to_string())?;

    let path = installer
        .install_yt_dlp()
        .await
        .map_err(|e| e.to_string())?;

    Ok(serde_json::json!({
        "installed": true,
        "path": path.to_string_lossy().to_string(),
    }))
}

#[tauri::command]
pub async fn install_gallery_dl(state: State<'_, Arc<AppState>>) -> CmdResult<serde_json::Value> {
    let installer = crate::mobile::binary_installer::BinaryInstaller::new(
        state.app_handle().clone(),
        state.data_dir.clone(),
    )
    .map_err(|e| e.to_string())?;

    let path = installer
        .install_gallery_dl()
        .await
        .map_err(|e| e.to_string())?;

    Ok(serde_json::json!({
        "installed": true,
        "path": path.to_string_lossy().to_string(),
    }))
}

#[tauri::command]
pub async fn get_installed_binaries(
    state: State<'_, Arc<AppState>>,
) -> CmdResult<crate::models::BinaryVersions> {
    let installer = crate::mobile::binary_installer::BinaryInstaller::new(
        state.app_handle().clone(),
        state.data_dir.clone(),
    )
    .map_err(|e| e.to_string())?;

    Ok(installer.get_installed_versions().await)
}

#[tauri::command]
pub async fn uninstall_binary(state: State<'_, Arc<AppState>>, name: String) -> CmdResult<bool> {
    let installer = crate::mobile::binary_installer::BinaryInstaller::new(
        state.app_handle().clone(),
        state.data_dir.clone(),
    )
    .map_err(|e| e.to_string())?;

    let path = installer.install_dir().join(&name);
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| e.to_string())?;
        Ok(true)
    } else {
        Ok(false)
    }
}

#[tauri::command]
pub fn list_files(
    state: State<'_, Arc<AppState>>,
    path: Option<String>,
) -> CmdResult<crate::models::FilesListResponse> {
    map_err(state.list_files(path.as_deref().unwrap_or("")))
}

/// Diagnose why an ffmpeg/ffprobe sidecar reports "not found": distinguishes
/// "not bundled in this build" from "bundled but failed to execute".
#[tauri::command]
pub async fn probe_sidecar(
    state: State<'_, Arc<AppState>>,
    name: String,
) -> CmdResult<crate::models::SidecarProbe> {
    if name != "ffmpeg" && name != "ffprobe" {
        return Err("Only ffmpeg and ffprobe can be probed.".to_string());
    }

    #[cfg(target_os = "android")]
    {
        let app = state.app_handle().clone();
        let tool = name.clone();
        let status = tokio::task::spawn_blocking(move || {
            let status = crate::mobile::ytdlp_bridge::ensure_media_tools(&app)?;
            let version = if tool == "ffmpeg" {
                status.ffmpeg_version.clone()
            } else {
                status.ffprobe_version.clone()
            };
            let path = if tool == "ffmpeg" {
                status.ffmpeg_path.clone()
            } else {
                status.ffprobe_path.clone()
            };
            if version.is_empty() && path.is_empty() {
                return Ok(crate::models::SidecarProbe {
                    name: tool,
                    bundled: false,
                    detail: format!("not found after FFmpeg.init — {}", status.message),
                });
            }
            Ok(crate::models::SidecarProbe {
                name: tool,
                bundled: true,
                detail: if version.is_empty() { path } else { version },
            })
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e: crate::error::AppError| e.to_string())?;
        return Ok(status);
    }

    #[cfg(not(target_os = "android"))]
    {
        use tauri_plugin_shell::ShellExt;
        let app = state.app_handle().clone();
        let bin = format!("binaries/{name}");
        if let Err(e) = app.shell().sidecar(&bin) {
            return Ok(crate::models::SidecarProbe {
                name: name.clone(),
                bundled: false,
                detail: format!("sidecar not bundled in this build: {e}"),
            });
        }
        let runner =
            crate::sites::yt_dlp::SidecarRunner::new(crate::runtime::AppRuntime::tauri(app));
        match runner.probe_version(&name).await {
            Ok(detail) => Ok(crate::models::SidecarProbe {
                name,
                bundled: true,
                detail,
            }),
            Err(e) => Ok(crate::models::SidecarProbe {
                name,
                bundled: true,
                detail: format!(
                    "bundled but failed to execute — {e}. \
                     If the message mentions a missing shared library, \
                     re-run bun run setup:binaries for a static desktop build."
                ),
            }),
        }
    }
}

/// List subdirectories of an absolute filesystem path for the in-app folder
/// picker (used on mobile, where the native dialog cannot pick directories).
#[tauri::command]
pub fn browse_dirs(
    state: State<'_, Arc<AppState>>,
    path: Option<String>,
) -> CmdResult<crate::models::DirBrowseResponse> {
    map_err(state.browse_dirs(path.as_deref()))
}

/// Resolve the default on-device download folder (`<app-data>/downloads`,
/// creating it if needed). Used by the Settings folder picker "Reset" action.
#[tauri::command]
pub fn default_library_dir(state: State<'_, Arc<AppState>>) -> CmdResult<String> {
    let dir = state.data_dir.join("downloads");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.to_string_lossy().to_string())
}

/// Update the embedded yt-dlp engine on Android (youtubedl-android downloads
/// the latest build into app storage). Desktop bundles yt-dlp as a sidecar.
#[tauri::command]
pub async fn update_yt_dlp(state: State<'_, Arc<AppState>>) -> CmdResult<String> {
    #[cfg(target_os = "android")]
    {
        let app = state.app_handle().clone();
        // The Kotlin bridge downloads tens of MB synchronously over JNI —
        // keep it off the async runtime so other commands keep flowing.
        let task = tokio::task::spawn_blocking(move || crate::mobile::ytdlp_bridge::update(&app));
        match tokio::time::timeout(std::time::Duration::from_secs(600), task).await {
            Ok(Ok(Ok(msg))) => Ok(msg),
            Ok(Ok(Err(e))) => Err(e.to_string()),
            Ok(Err(join_err)) => Err(format!("yt-dlp update task failed: {join_err}")),
            Err(_) => Err(
                "yt-dlp update timed out after 10 minutes. Check connectivity and retry."
                    .to_string(),
            ),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = state;
        Err(
            "yt-dlp is bundled with the desktop app — update the app to get a newer engine."
                .to_string(),
        )
    }
}

/// Check GitHub for the latest release versions of yt-dlp and gallery-dl. (#69)
#[tauri::command]
pub async fn check_binary_updates(
    state: State<'_, Arc<AppState>>,
) -> CmdResult<crate::models::BinaryLatestVersions> {
    let installer = crate::mobile::binary_installer::BinaryInstaller::new(
        state.app_handle().clone(),
        state.data_dir.clone(),
    )
    .map_err(|e| e.to_string())?;
    Ok(installer.check_latest_versions().await)
}

/// Update a desktop binary (yt-dlp or gallery-dl) with rollback support. (#69)
#[tauri::command]
pub async fn update_binary(
    state: State<'_, Arc<AppState>>,
    name: String,
) -> CmdResult<crate::models::BinaryUpdateResult> {
    let installer = crate::mobile::binary_installer::BinaryInstaller::new(
        state.app_handle().clone(),
        state.data_dir.clone(),
    )
    .map_err(|e| e.to_string())?;
    installer
        .update_binary(&name)
        .await
        .map_err(|e| e.to_string())
}

/// Rollback a binary to its `.bak` backup, if one exists. (#69)
#[tauri::command]
pub async fn rollback_binary(
    state: State<'_, Arc<AppState>>,
    name: String,
) -> CmdResult<crate::models::BinaryUpdateResult> {
    let installer = crate::mobile::binary_installer::BinaryInstaller::new(
        state.app_handle().clone(),
        state.data_dir.clone(),
    )
    .map_err(|e| e.to_string())?;
    installer
        .rollback_binary(&name)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_studios(
    state: State<'_, Arc<AppState>>,
    query: Option<String>,
) -> CmdResult<Vec<Studio>> {
    state
        .list_studios(query.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_scenes_for_studio(
    state: State<'_, Arc<AppState>>,
    studio_id: String,
) -> CmdResult<Vec<Scene>> {
    state
        .list_scenes_for_studio(&studio_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_collections(state: State<'_, Arc<AppState>>) -> CmdResult<Vec<Collection>> {
    state.list_collections().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn create_collection(
    state: State<'_, Arc<AppState>>,
    req: CreateCollectionRequest,
) -> CmdResult<String> {
    state.create_collection(req).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_collection(state: State<'_, Arc<AppState>>, id: String) -> CmdResult<()> {
    state.delete_collection(&id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn update_collection(
    state: State<'_, Arc<AppState>>,
    id: String,
    req: UpdateCollectionRequest,
) -> CmdResult<()> {
    state.update_collection(&id, req).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn add_scene_to_collection(
    state: State<'_, Arc<AppState>>,
    scene_id: String,
    collection_id: String,
) -> CmdResult<()> {
    state
        .add_scene_to_collection(&scene_id, &collection_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn remove_scene_from_collection(
    state: State<'_, Arc<AppState>>,
    scene_id: String,
    collection_id: String,
) -> CmdResult<()> {
    state
        .remove_scene_from_collection(&scene_id, &collection_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn reorder_collection_scenes(
    state: State<'_, Arc<AppState>>,
    collection_id: String,
    scene_ids: Vec<String>,
) -> CmdResult<()> {
    state
        .reorder_collection_scenes(&collection_id, &scene_ids)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_collection_scenes(
    state: State<'_, Arc<AppState>>,
    collection_id: String,
) -> CmdResult<Vec<Scene>> {
    state
        .list_collection_scenes(&collection_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn scene_collection_ids(
    state: State<'_, Arc<AppState>>,
    scene_id: String,
) -> CmdResult<Vec<String>> {
    state
        .scene_collection_ids(&scene_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn export_collection(
    state: State<'_, Arc<AppState>>,
    collection_id: String,
    req: ExportCollectionRequest,
) -> CmdResult<ExportCollectionResult> {
    let scenes = state
        .list_collection_scenes(&collection_id)
        .map_err(|e| e.to_string())?;
    let collection = state
        .list_collections()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|c| c.id == collection_id)
        .ok_or("Collection not found")?;

    let format = req.format.to_lowercase();
    if format != "m3u" {
        return Err("Unsupported format. Only 'm3u' is supported.".into());
    }

    let mut m3u = String::new();
    m3u.push_str("#EXTM3U\n");

    for scene in scenes {
        let title = scene.title.replace('\n', " ").replace('\r', "");
        let duration = scene.duration.unwrap_or(0);
        let path = scene.path.unwrap_or_default();
        m3u.push_str(&format!("#EXTINF:{},{}", duration, title));
        m3u.push('\n');
        m3u.push_str(&path);
        m3u.push('\n');
    }

    let filename = format!("{}.m3u", collection.name.replace(['/', '\\'], "_"));

    Ok(ExportCollectionResult {
        content: m3u,
        filename,
    })
}

/// StashDB / stash-box endpoints (vault-backed API keys).
#[tauri::command]
pub fn list_stashbox_endpoints(
    state: State<'_, Arc<AppState>>,
) -> CmdResult<Vec<crate::models::StashBoxEndpoint>> {
    map_err(state.list_stashbox_endpoints())
}

#[tauri::command]
pub fn save_stashbox_endpoint(
    state: State<'_, Arc<AppState>>,
    id: Option<String>,
    name: String,
    endpoint: String,
    api_key: Option<String>,
) -> CmdResult<crate::models::StashBoxEndpoint> {
    map_err(state.save_stashbox_endpoint(id.as_deref(), &name, &endpoint, api_key.as_deref()))
}

#[tauri::command]
pub fn delete_stashbox_endpoint(state: State<'_, Arc<AppState>>, id: String) -> CmdResult<()> {
    map_err(state.delete_stashbox_endpoint(&id))
}

#[tauri::command]
pub async fn test_stashbox_endpoint(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> CmdResult<String> {
    state
        .test_stashbox_endpoint(&id)
        .await
        .map_err(|e| e.to_string())
}

/// Query StashDB for one library scene (fingerprints, title fallback
/// unless fingerprint_only — used by batch Identify to avoid mismatches).
#[tauri::command]
pub async fn query_stashdb_for_scene(
    state: State<'_, Arc<AppState>>,
    scene_id: String,
    endpoint_id: Option<String>,
    fingerprint_only: Option<bool>,
) -> CmdResult<Vec<crate::models::StashSceneMatch>> {
    state
        .query_stashdb_for_scene(
            &scene_id,
            endpoint_id.as_deref(),
            fingerprint_only.unwrap_or(false),
        )
        .await
        .map_err(|e| e.to_string())
}

/// Scenes eligible for batch Identify (have fingerprints, no stash_id yet).
#[tauri::command]
pub fn list_unenriched_scenes(
    state: State<'_, Arc<AppState>>,
    limit: Option<u32>,
) -> CmdResult<crate::models::UnenrichedScenesResult> {
    map_err(state.list_unenriched_scenes(limit.unwrap_or(25)))
}

#[tauri::command]
pub async fn search_stashdb_scenes(
    state: State<'_, Arc<AppState>>,
    title: String,
    endpoint_id: Option<String>,
) -> CmdResult<Vec<crate::models::StashSceneMatch>> {
    state
        .search_stashdb_scenes(&title, endpoint_id.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn search_stashdb_performers(
    state: State<'_, Arc<AppState>>,
    name: String,
    endpoint_id: Option<String>,
) -> CmdResult<Vec<crate::models::StashPerformerMatch>> {
    state
        .search_stashdb_performers(&name, endpoint_id.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn apply_stashdb_match(
    state: State<'_, Arc<AppState>>,
    body: crate::models::ApplyStashMatchRequest,
) -> CmdResult<Scene> {
    state
        .apply_stashdb_match(&body)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn submit_stashdb_fingerprints(
    state: State<'_, Arc<AppState>>,
    scene_id: String,
    endpoint_id: Option<String>,
) -> CmdResult<crate::models::SubmitFingerprintsResult> {
    state
        .submit_stashdb_fingerprints(&scene_id, endpoint_id.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn link_performer_stash(
    state: State<'_, Arc<AppState>>,
    performer_id: String,
    stash_id: String,
    image: Option<String>,
    aliases: Option<Vec<String>>,
) -> CmdResult<crate::models::Performer> {
    map_err(state.link_performer_stash(
        &performer_id,
        &stash_id,
        image.as_deref(),
        aliases.as_deref().unwrap_or(&[]),
    ))
}

/// #73: Load a demo scene for empty-state testing in the first-run wizard.
/// Downloads a small, known-good test video and imports it via the normal pipeline.
#[tauri::command]
pub async fn load_demo_scene(state: State<'_, Arc<AppState>>) -> CmdResult<String> {
    // Use a small, reliable public-domain test video (Big Buck Bunny, 720p).
    // This exercises the full download → import → thumbnail pipeline.
    const DEMO_URL: &str =
        "https://download.blender.org/mirror/BigBuckBunny_Bbik-sequence_720p_24fps_1537KB.mp4";
    const DEMO_TITLE: &str = "Big Buck Bunny (Demo Scene)";

    let job = state
        .queue_download(DEMO_URL, Some("generic_ytdlp"), Some(DEMO_TITLE))
        .await
        .map_err(|e| e.to_string())?;

    Ok(format!(
        "Demo scene queued (job {}). It will download and appear in your library shortly.",
        job.id
    ))
}

/// Phone video fullscreen: immersive window (system bars hidden) and an
/// optional landscape lock. A no-op on desktop, which uses the HTML API.
#[tauri::command]
pub fn set_player_fullscreen(app: AppHandle, enabled: bool, landscape: bool) -> CmdResult<()> {
    map_err(crate::mobile::ytdlp_bridge::set_immersive(
        &app, enabled, landscape,
    ))
}

// ==== Media vault ========================================================

#[tauri::command]
pub async fn vault_status(state: State<'_, Arc<AppState>>) -> CmdResult<VaultStatus> {
    map_err(state.vault_status())
}

/// Mint a one-shot unlock token after PIN verification (when configured).
#[tauri::command]
pub async fn prepare_vault_unlock(
    state: State<'_, Arc<AppState>>,
    pin: Option<String>,
) -> CmdResult<String> {
    map_err(state.prepare_vault_unlock(pin.as_deref()))
}

/// Consume a mint token and open the vault session.
#[tauri::command]
pub async fn vault_unlock(
    state: State<'_, Arc<AppState>>,
    token: String,
) -> CmdResult<VaultStatus> {
    map_err(state.unlock_vault(&token))
}

#[tauri::command]
pub async fn set_vault_pin(state: State<'_, Arc<AppState>>, pin: String) -> CmdResult<VaultStatus> {
    map_err(state.set_vault_pin(&pin))
}

#[tauri::command]
pub async fn clear_vault_pin(state: State<'_, Arc<AppState>>) -> CmdResult<VaultStatus> {
    map_err(state.clear_vault_pin())
}

/// Verify the vault / App Lock PIN without unlocking the media vault (R11).
#[tauri::command]
pub async fn verify_vault_pin(state: State<'_, Arc<AppState>>, pin: String) -> CmdResult<()> {
    map_err(state.verify_pin(&pin))
}

#[tauri::command]
pub async fn vault_lock(state: State<'_, Arc<AppState>>) -> CmdResult<VaultStatus> {
    map_err(state.lock_vault())
}

#[tauri::command]
pub async fn vault_scene(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> CmdResult<VaultActionResult> {
    // The move is a copy across filesystems for big files; keep it off the
    // async runtime so the rest of the UI/IPC stays responsive.
    let app_state = state.inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || app_state.vault_scene(&id))
        .await
        .map_err(|e| format!("Vault move failed: {e}"))?;
    map_err(result)
}

#[tauri::command]
pub async fn vault_scenes(
    state: State<'_, Arc<AppState>>,
    ids: Vec<String>,
) -> CmdResult<VaultActionResult> {
    let app_state = state.inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || app_state.vault_scenes(&ids))
        .await
        .map_err(|e| format!("Vault move failed: {e}"))?;
    map_err(result)
}

#[tauri::command]
pub async fn unvault_scene(state: State<'_, Arc<AppState>>, id: String) -> CmdResult<Scene> {
    let app_state = state.inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || app_state.unvault_scene(&id))
        .await
        .map_err(|e| format!("Vault restore failed: {e}"))?;
    map_err(result)
}

#[tauri::command]
pub async fn vault_list(
    state: State<'_, Arc<AppState>>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> CmdResult<Vec<VaultScene>> {
    map_err(state.list_vaulted_scenes(limit, offset))
}

/// CamGirlFinder face search: `image_base64` is raw image bytes (not data-URL).
#[tauri::command]
pub async fn camgirlfinder_face_search(
    state: State<'_, Arc<AppState>>,
    image_base64: String,
) -> CmdResult<Vec<MediaItem>> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(image_base64.trim())
        .map_err(|e| format!("Invalid image base64: {e}"))?;
    map_err(
        crate::sites::adapters::camgirlfinder::face_search(state.site_ctx.as_ref(), &bytes).await,
    )
}

#[tauri::command]
pub async fn camgirlfinder_get_model(
    state: State<'_, Arc<AppState>>,
    platform: String,
    model: String,
) -> CmdResult<crate::sites::adapters::camgirlfinder::CamgirlfinderProfile> {
    map_err(
        crate::sites::adapters::camgirlfinder::get_model_profile(
            state.site_ctx.as_ref(),
            &platform,
            &model,
        )
        .await,
    )
}

#[tauri::command]
pub async fn camgirlfinder_similar(
    state: State<'_, Arc<AppState>>,
    platform: String,
    model: String,
) -> CmdResult<Vec<MediaItem>> {
    let page = state
        .browse(
            "camgirlfinder",
            BrowseKind::Tag,
            &format!("similar:{platform}/{model}"),
            1,
            None,
            Default::default(),
        )
        .await;
    map_err(page.map(|p| p.items))
}
