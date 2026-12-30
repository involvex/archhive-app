use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::library::auto_tag::apply_filename_rules;
use crate::library::import::import_download;
use crate::library::thumbnail::download_remote_thumbnail;
use crate::library::LibraryScanner;
use crate::media::FfmpegProcessor;
use crate::models::{DownloadJob, DownloadPlan, DownloadStatus, DownloadTool};
use crate::runtime::AppRuntime;
use crate::sites::yt_dlp::{enrich_metadata_from_ytdlp_json, SidecarRunner};
use crate::vault::CookieVault;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
#[cfg(mobile)]
use tauri::AppHandle;
use tauri::Manager;
use tauri_plugin_notification::NotificationExt;
use tokio::sync::{mpsc, Semaphore};

/// Hard ceiling for parallel downloads (settings clamp to 1..=this).
const MAX_CONCURRENT_DOWNLOADS: usize = 4;

fn download_concurrency_limit(db: &Database) -> usize {
    db.get_settings()
        .map(|s| {
            s.download_max_concurrent
                .clamp(1, MAX_CONCURRENT_DOWNLOADS as u32) as usize
        })
        .unwrap_or(2)
}

/// #55 notification channel ids (Android; created at startup, ignored on desktop).
/// The progress id is only referenced by the mobile-only channel
/// registration, hence the cfg'd allow on desktop builds.
#[cfg_attr(not(mobile), allow(dead_code))]
pub const NOTIF_CHANNEL_PROGRESS: &str = "archhive-downloads-progress";
pub const NOTIF_CHANNEL_DONE: &str = "archhive-downloads-done";
pub const NOTIF_CHANNEL_ERROR: &str = "archhive-downloads-error";

/// #55: register the Android notification channels. Best-effort — failures
/// only mean notifications fall back to the default channel.
#[cfg(mobile)]
pub fn register_download_channels(app: &AppHandle) {
    use tauri_plugin_notification::{Channel, Importance};

    let channels = [
        Channel::builder(NOTIF_CHANNEL_PROGRESS, "Download progress")
            .description("Ongoing download status")
            .importance(Importance::Low)
            .build(),
        Channel::builder(NOTIF_CHANNEL_DONE, "Downloads finished")
            .description("Download completed")
            .importance(Importance::Default)
            .build(),
        Channel::builder(NOTIF_CHANNEL_ERROR, "Download errors")
            .description("Download failed")
            .importance(Importance::High)
            .build(),
    ];
    for channel in channels {
        if let Err(e) = app.notification().create_channel(channel) {
            tracing::warn!("notification channel setup failed: {e}");
        }
    }
}

pub struct DownloadManager {
    db: Arc<Database>,
    runtime: AppRuntime,
    cancel_flags: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    queue_tx: mpsc::UnboundedSender<String>,
}

impl DownloadManager {
    pub fn new(db: Arc<Database>, runtime: AppRuntime, vault: Arc<CookieVault>) -> Self {
        let cancel_flags: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let (queue_tx, queue_rx) = mpsc::unbounded_channel();

        let worker_db = db.clone();
        let worker_runtime = runtime.clone();
        let worker_vault = vault.clone();
        let worker_flags = cancel_flags.clone();
        let worker_queue_tx = queue_tx.clone();

        tauri::async_runtime::spawn(worker_loop(
            queue_rx,
            worker_db,
            worker_runtime,
            worker_vault,
            worker_flags,
            worker_queue_tx,
        ));

        let manager = Self {
            db: db.clone(),
            runtime,
            cancel_flags,
            queue_tx,
        };

        if let Ok(jobs) = db.list_download_jobs() {
            for job in jobs {
                if matches!(job.status, DownloadStatus::Pending) {
                    let _ = manager.queue_tx.send(job.id);
                }
            }
        }

        manager
    }

    fn register_cancel(&self, job_id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(true));
        self.cancel_flags
            .lock()
            .insert(job_id.to_string(), flag.clone());
        flag
    }

    fn clear_cancel(&self, job_id: &str) {
        self.cancel_flags.lock().remove(job_id);
    }

    fn stop_flag(&self, job_id: &str) {
        if let Some(flag) = self.cancel_flags.lock().get(job_id) {
            flag.store(false, Ordering::Relaxed);
        }
    }

    fn enqueue(&self, job_id: &str) -> AppResult<()> {
        self.queue_tx
            .send(job_id.to_string())
            .map_err(|e| AppError::Other(format!("download queue: {e}")))?;
        Ok(())
    }

    /// Re-queue a job id (e.g. after WaitingForWifi → Pending). Ensures cancel flag exists.
    pub fn enqueue_job_id(&self, job_id: &str) -> AppResult<()> {
        self.register_cancel(job_id);
        self.enqueue(job_id)
    }

    /// Wake the worker for pending jobs whose deferred start time is now due.
    /// The existing 30s network tick calls this so a job deferred while it was
    /// the only remaining pending item still starts without a new poller.
    pub fn wake_due_deferred_jobs(&self) -> AppResult<()> {
        let now = chrono::Utc::now();
        let jobs = self.db.list_download_jobs()?;
        for job in jobs {
            if job.status == DownloadStatus::Pending
                && job.start_after.as_deref().is_some()
                && crate::db::download_start_after_due(job.start_after.as_deref(), now)
            {
                let _ = self.enqueue_job_id(&job.id);
            }
        }
        Ok(())
    }

    pub fn queue(&self, url: &str, adapter: &str, title: Option<&str>) -> AppResult<DownloadJob> {
        let settings = self.db.get_settings()?;
        let tool = crate::downloads::image::resolve_download_tool(url, adapter);
        let plan = DownloadPlan {
            url: url.to_string(),
            output_template: crate::downloads::naming::to_ytdlp_output_template(
                crate::downloads::naming::resolve_naming_template(&settings, Some(adapter)),
            ),
            tool,
            title: title.map(|s| s.to_string()),
            performers: vec![],
            tags: vec![],
            adapter_id: adapter.to_string(),
            thumbnail_url: None,
            duration: None,
            channel: None,
            referer: None,
            initial_status: None,
            audio_url: None,
            max_duration_secs: None,
        };
        self.queue_plan(plan)
    }

    pub fn queue_plan(&self, plan: DownloadPlan) -> AppResult<DownloadJob> {
        let job = self.db.insert_download_job(
            &plan.url,
            &plan.adapter_id,
            plan.title.as_deref(),
            None, // metadata - will be stored separately via store_download_job_metadata
            plan.initial_status,
        )?;
        self.db.store_download_job_metadata(
            &job.id,
            &plan.performers,
            &plan.tags,
            plan.thumbnail_url.as_deref(),
            plan.duration,
            plan.channel.as_deref(),
            plan.referer.as_deref(),
            &plan.tool,
            plan.audio_url.as_deref(),
            plan.max_duration_secs,
        )?;
        self.register_cancel(&job.id);
        // Do not start yt-dlp until Wi-Fi (or user resume) allows it.
        if !matches!(job.status, DownloadStatus::WaitingForWifi) {
            self.enqueue(&job.id)?;
        } else {
            self.runtime.emit("download:progress", &job);
            sync_android_download_lifecycle(&self.db, &self.runtime);
        }
        Ok(job)
    }

    pub fn pause(&self, id: &str) -> AppResult<()> {
        let Some(mut job) = self.db.get_download_job(id)? else {
            return Ok(());
        };
        if !matches!(job.status, DownloadStatus::Active | DownloadStatus::Pending) {
            return Ok(());
        }
        self.stop_flag(id);
        job.status = DownloadStatus::Paused;
        self.db.update_download_job(&job)?;
        self.runtime.emit("download:progress", &job);
        sync_android_download_lifecycle(&self.db, &self.runtime);
        Ok(())
    }

    pub fn resume(&self, id: &str) -> AppResult<()> {
        let Some(mut job) = self.db.get_download_job(id)? else {
            return Ok(());
        };
        if !matches!(
            job.status,
            DownloadStatus::Paused | DownloadStatus::WaitingForWifi
        ) {
            return Ok(());
        }
        self.register_cancel(id);
        job.status = DownloadStatus::Pending;
        job.error = None;
        self.db.update_download_job(&job)?;
        self.runtime.emit("download:progress", &job);
        self.enqueue(id)?;
        sync_android_download_lifecycle(&self.db, &self.runtime);
        Ok(())
    }

    pub fn retry(&self, id: &str) -> AppResult<()> {
        let Some(mut job) = self.db.get_download_job(id)? else {
            return Ok(());
        };
        if !matches!(
            job.status,
            DownloadStatus::Failed | DownloadStatus::Cancelled | DownloadStatus::Completed
        ) {
            return Ok(());
        }
        self.register_cancel(id);
        job.status = DownloadStatus::Pending;
        job.progress = 0.0;
        job.error = None;
        job.output_path = None;
        job.retry_count = 0;
        job.last_retry_at = None;
        self.db.update_download_job(&job)?;
        self.runtime.emit("download:progress", &job);
        self.enqueue(id)?;
        Ok(())
    }

    pub fn cancel(&self, id: &str) -> AppResult<()> {
        let Some(mut job) = self.db.get_download_job(id)? else {
            return Ok(());
        };
        if matches!(
            job.status,
            DownloadStatus::Completed | DownloadStatus::Cancelled
        ) {
            return Ok(());
        }
        self.stop_flag(id);
        job.status = DownloadStatus::Cancelled;
        self.db.update_download_job(&job)?;
        self.runtime.emit("download:progress", &job);
        sync_android_download_lifecycle(&self.db, &self.runtime);
        Ok(())
    }

    pub fn delete(&self, id: &str) -> AppResult<()> {
        if let Some(job) = self.db.get_download_job(id)? {
            if matches!(job.status, DownloadStatus::Active | DownloadStatus::Pending) {
                self.stop_flag(id);
            }
        }
        self.clear_cancel(id);
        self.db.delete_download_job(id)?;
        self.runtime.emit("download:deleted", id);
        sync_android_download_lifecycle(&self.db, &self.runtime);
        Ok(())
    }
}

fn plan_from_job(db: &Database, job: &DownloadJob) -> AppResult<DownloadPlan> {
    let settings = db.get_settings()?;
    let (
        performers,
        tags,
        thumbnail_url,
        duration,
        channel,
        referer,
        persisted_tool,
        audio_url,
        max_duration_secs,
    ) = deserialize_job_metadata(db, &job.id).unwrap_or_default();
    // Prefer the tool stored at queue time; fall back to URL-based detection
    // for jobs queued before tool persistence existed.
    let tool = persisted_tool
        .unwrap_or_else(|| crate::downloads::image::resolve_download_tool(&job.url, &job.adapter));
    Ok(DownloadPlan {
        url: job.url.clone(),
        output_template: crate::downloads::naming::to_ytdlp_output_template(
            crate::downloads::naming::resolve_naming_template(&settings, Some(&job.adapter)),
        ),
        tool,
        title: job.title.clone(),
        performers,
        tags,
        adapter_id: job.adapter.clone(),
        thumbnail_url,
        duration,
        channel,
        referer,
        initial_status: None,
        audio_url,
        max_duration_secs,
    })
}

#[allow(clippy::type_complexity)]
fn deserialize_job_metadata(
    db: &Database,
    job_id: &str,
) -> AppResult<(
    Vec<String>,
    Vec<String>,
    Option<String>,
    Option<u32>,
    Option<String>,
    Option<String>,
    Option<crate::models::DownloadTool>,
    Option<String>,
    Option<u32>,
)> {
    db.get_download_job_metadata(job_id)
}

pub(crate) fn mark_job_failed(
    db: Arc<Database>,
    runtime: &AppRuntime,
    queue_tx: &mpsc::UnboundedSender<String>,
    job_id: &str,
    error: &str,
) {
    let Ok(Some(mut job)) = db.get_download_job(job_id) else {
        return;
    };
    if matches!(
        job.status,
        DownloadStatus::Paused
            | DownloadStatus::Cancelled
            | DownloadStatus::Completed
            | DownloadStatus::Failed
    ) {
        return;
    }
    job.status = DownloadStatus::Failed;
    job.error = Some(error.to_string());
    let _ = db.update_download_job(&job);
    runtime.emit("download:progress", &job);
    sync_android_download_lifecycle(&db, runtime);

    let settings = db.get_settings().ok();
    let max_retries = settings
        .as_ref()
        .map(|s| s.download_max_retries)
        .unwrap_or(2);
    let delay_secs = settings
        .as_ref()
        .map(|s| s.download_retry_delay_seconds)
        .unwrap_or(30);

    if job.retry_count >= max_retries {
        let notify_failed = settings
            .as_ref()
            .map(|s| s.notify_download_failed)
            .unwrap_or(true);
        if notify_failed {
            let quiet_ok = settings
                .as_ref()
                .map(|s| s.notifications_allowed())
                .unwrap_or(true);
            if quiet_ok {
                if let Some(app) = runtime.app_handle() {
                    let title = job.title.as_deref().unwrap_or("Download failed");
                    let _ = app
                        .notification()
                        .builder()
                        .channel_id(NOTIF_CHANNEL_ERROR)
                        .title("Download failed")
                        .body(title)
                        .show();
                }
            }
        }
        return;
    }

    let db = db.clone();
    let runtime = runtime.clone();
    let queue_tx = queue_tx.clone();
    let job_id = job_id.to_string();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(delay_secs as u64)).await;
        let Ok(Some(mut job)) = db.get_download_job(&job_id) else {
            return;
        };
        if job.status != DownloadStatus::Failed {
            return;
        }
        job.retry_count += 1;
        job.last_retry_at = Some(chrono::Utc::now().to_rfc3339());
        job.status = DownloadStatus::Pending;
        job.progress = 0.0;
        job.error = None;
        job.output_path = None;
        let _ = db.update_download_job(&job);
        runtime.emit("download:progress", &job);
        let _ = queue_tx.send(job_id);
    });
}

async fn worker_loop(
    mut queue_rx: mpsc::UnboundedReceiver<String>,
    db: Arc<Database>,
    runtime: AppRuntime,
    vault: Arc<CookieVault>,
    cancel_flags: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    queue_tx: mpsc::UnboundedSender<String>,
) {
    // Fixed pool at the hard max; respect the user limit by releasing and
    // retrying when too many jobs are already in flight.
    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_DOWNLOADS));
    while let Some(_wake_id) = queue_rx.recv().await {
        let permit = loop {
            let acquired = match semaphore.clone().acquire_owned().await {
                Ok(p) => p,
                Err(_) => return,
            };
            let limit = download_concurrency_limit(&db);
            let in_flight = MAX_CONCURRENT_DOWNLOADS - semaphore.available_permits();
            if in_flight <= limit {
                break acquired;
            }
            drop(acquired);
            tokio::time::sleep(std::time::Duration::from_millis(75)).await;
        };
        let db = db.clone();
        let runtime = runtime.clone();
        let vault = vault.clone();
        let cancel_flags = cancel_flags.clone();
        let queue_tx = queue_tx.clone();
        tauri::async_runtime::spawn(async move {
            let _permit = permit;
            // Honor persisted sort_order: each wake claims the front of the
            // pending queue, so drag-reorder takes effect before the next start.
            let job = match db.claim_next_pending_download() {
                Ok(Some(j)) => j,
                Ok(None) => return,
                Err(e) => {
                    tracing::warn!("[queue] claim next failed: {e}");
                    return;
                }
            };
            let job_id = job.id.clone();
            let cancel = {
                let mut flags = cancel_flags.lock();
                flags
                    .entry(job_id.clone())
                    .or_insert_with(|| Arc::new(AtomicBool::new(true)))
                    .clone()
            };
            if !cancel.load(Ordering::Relaxed) {
                // Paused/cancelled between claim and start — revert to pending
                // so a later resume can pick it up again.
                if let Ok(Some(mut j)) = db.get_download_job(&job_id) {
                    if j.status == DownloadStatus::Active {
                        j.status = DownloadStatus::Paused;
                        let _ = db.update_download_job(&j);
                        runtime.emit("download:progress", &j);
                    }
                }
                return;
            }
            let plan = match plan_from_job(&db, &job) {
                Ok(p) => p,
                Err(e) => {
                    mark_job_failed(db.clone(), &runtime, &queue_tx, &job_id, &e.to_string());
                    return;
                }
            };
            let settings_path = db
                .get_settings()
                .map(|s| s.library_path)
                .unwrap_or_default();
            // An empty library path (the Settings field is clearable) would
            // resolve output templates against the process CWD (/ on Android
            // -> EROFS). Fall back to the app-data downloads dir, mirroring
            // the mobile bootstrap default.
            let library_path = if settings_path.trim().is_empty() {
                match runtime.data_dir() {
                    Ok(dir) => {
                        let fallback = dir.join("downloads");
                        if std::fs::create_dir_all(&fallback).is_ok() {
                            fallback.to_string_lossy().to_string()
                        } else {
                            settings_path
                        }
                    }
                    Err(_) => settings_path,
                }
            } else {
                settings_path
            };
            // Defensive: if library_path is still empty after fallback,
            // fail fast with a clear error instead of producing /VixenPlus.
            if library_path.trim().is_empty() {
                mark_job_failed(
                    db.clone(),
                    &runtime,
                    &queue_tx,
                    &job_id,
                    "Library path is not configured. Set it in Settings → Library.",
                );
                return;
            }
            if let Err(e) = run_job_with_plan(
                db.clone(),
                runtime.clone(),
                vault,
                cancel,
                job_id.clone(),
                &plan,
                &library_path,
            )
            .await
            {
                // run_job_with_plan marks Failed for tool errors; catch early ? failures too
                mark_job_failed(db.clone(), &runtime, &queue_tx, &job_id, &e.to_string());
            }
        });
    }
}

async fn run_job_with_plan(
    db: Arc<Database>,
    runtime: AppRuntime,
    vault: Arc<CookieVault>,
    cancel: Arc<AtomicBool>,
    job_id: String,
    plan: &DownloadPlan,
    library_path: &str,
) -> AppResult<DownloadJob> {
    let mut job = db
        .get_download_job(&job_id)?
        .ok_or_else(|| AppError::NotFound(job_id.clone()))?;

    if job.status == DownloadStatus::Paused || job.status == DownloadStatus::Cancelled {
        return Ok(job);
    }

    if !cancel.load(Ordering::Relaxed) {
        return Ok(job);
    }

    job.status = DownloadStatus::Active;
    job.error = None;
    db.update_download_job(&job)?;
    runtime.emit("download:progress", &job);
    sync_android_download_lifecycle(&db, &runtime);

    std::fs::create_dir_all(library_path)?;

    let runner = SidecarRunner::new(runtime.clone());
    let db_emit = db.clone();
    let runtime_emit = runtime.clone();
    let job_id_emit = job_id.clone();
    let cookies = vault.cookie_file_for_site(&plan.adapter_id);

    let result: AppResult<Vec<String>> = match plan.tool {
        DownloadTool::GalleryDl => {
            if !cancel.load(Ordering::Relaxed) {
                return handle_stopped(&db, &runtime, &job_id);
            }
            // Per-job subdir so DirSnapshot stays cheap (no full-library walk).
            let job_dir = Path::new(library_path).join("_dl").join(&job_id);
            std::fs::create_dir_all(&job_dir)?;
            let job_dir_str = job_dir.to_string_lossy().to_string();
            let snapshot = crate::downloads::gallery_dl::DirSnapshot::capture(&job_dir_str)?;
            let parsed = runner
                .run_gallery_dl(&plan.url, &job_dir_str, |line| {
                    update_progress(&db_emit, &runtime_emit, &job_id_emit, line, None);
                })
                .await;
            if parsed.is_err() && !cancel.load(Ordering::Relaxed) {
                return handle_stopped(&db, &runtime, &job_id);
            }
            let parsed = parsed?;
            let paths = crate::downloads::gallery_dl::resolve_output_paths(
                &parsed,
                &snapshot,
                &job_dir_str,
            )?;
            Ok(paths)
        }
        DownloadTool::DirectHttp => {
            if !cancel.load(Ordering::Relaxed) {
                return handle_stopped(&db, &runtime, &job_id);
            }
            let cookie_header = vault.cookie_header(&plan.adapter_id).ok().flatten();
            let mut last_reported = 0u64;
            let path = crate::downloads::image::download_direct(
                &plan.url,
                library_path,
                plan.title.as_deref(),
                plan.referer.as_deref(),
                cookie_header.as_deref(),
                Some(|downloaded: u64, total: Option<u64>| {
                    // Throttle progress events to ~1MB steps plus completion.
                    let done = total.is_some_and(|t| downloaded >= t);
                    if downloaded >= last_reported + 1024 * 1024 || done {
                        last_reported = downloaded;
                        let progress = total.and_then(|t| {
                            if t > 0 {
                                Some(downloaded as f32 / t as f32)
                            } else {
                                None
                            }
                        });
                        update_progress(&db_emit, &runtime_emit, &job_id_emit, "", progress);
                    }
                }),
            )
            .await;
            if path.is_err() && !cancel.load(Ordering::Relaxed) {
                return handle_stopped(&db, &runtime, &job_id);
            }
            Ok(vec![path?])
        }
        DownloadTool::FfmpegHls => {
            if !cancel.load(Ordering::Relaxed) {
                return handle_stopped(&db, &runtime, &job_id);
            }
            let cookie_header = vault.cookie_header(&plan.adapter_id).ok().flatten();
            std::fs::create_dir_all(library_path)?;
            let base = plan
                .title
                .clone()
                .filter(|t| {
                    let lower = t.trim().to_ascii_lowercase();
                    !lower.is_empty()
                        && !lower.starts_with("http://")
                        && !lower.starts_with("https://")
                })
                .map(|t| crate::downloads::image::sanitize_filename(&t))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "video".to_string());
            let filename = if Path::new(&base)
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| {
                    matches!(
                        e.to_ascii_lowercase().as_str(),
                        "mp4" | "webm" | "m4v" | "mov" | "mkv"
                    )
                }) {
                base
            } else {
                format!("{base}.mp4")
            };
            let out_path =
                crate::downloads::image::unique_path(Path::new(library_path).join(&filename));
            let processor = crate::media::FfmpegProcessor::new(runtime.clone());
            let progress_secs = plan.max_duration_secs.or(plan.duration);
            let result = processor
                .download_hls(
                    &plan.url,
                    &out_path,
                    plan.referer.as_deref(),
                    cookie_header.as_deref(),
                    progress_secs,
                    plan.max_duration_secs,
                    plan.audio_url.as_deref(),
                    cancel.clone(),
                    Some(|fraction: Option<f32>| {
                        update_progress(&db_emit, &runtime_emit, &job_id_emit, "", fraction);
                    }),
                )
                .await;
            let nonempty = path_nonempty(&out_path);
            match &result {
                Ok(()) => {}
                // Cancel/pause with bytes: keep partial for import below.
                Err(_) if !cancel.load(Ordering::Relaxed) && nonempty => {}
                Err(_) if !cancel.load(Ordering::Relaxed) => {
                    let _ = std::fs::remove_file(&out_path);
                    return handle_stopped(&db, &runtime, &job_id);
                }
                Err(_) => {
                    // Real failure — drop empty/corrupt output.
                    let _ = std::fs::remove_file(&out_path);
                    result?;
                }
            }
            Ok(vec![out_path.to_string_lossy().to_string()])
        }
        DownloadTool::YtDlp => {
            let cancel_clone = cancel.clone();
            let settings = db.get_settings().unwrap_or_default();
            let is_metered = runtime
                .app_handle()
                .and_then(|app| {
                    app.try_state::<Arc<crate::state::AppState>>()
                        .map(|s| s.network_monitor.is_metered())
                })
                .unwrap_or(false);
            let quality =
                crate::downloads::network::effective_download_quality(&settings, is_metered);
            let mut format_args =
                SidecarRunner::format_selection_args(quality, settings.prefer_mp4);
            crate::downloads::rate_limit::append_limit_rate_args(
                &mut format_args,
                settings.download_rate_limit.as_deref(),
            );
            let path_result = runner
                .run_yt_dlp(
                    &plan.url,
                    library_path,
                    &plan.output_template,
                    cookies.as_deref(),
                    cancel_clone,
                    |line| {
                        let progress = SidecarRunner::parse_progress(line);
                        update_progress(&db_emit, &runtime_emit, &job_id_emit, line, progress);
                    },
                    &format_args,
                )
                .await;
            if path_result.is_err() && !cancel.load(Ordering::Relaxed) {
                return handle_stopped(&db, &runtime, &job_id);
            }
            Ok(vec![path_result?])
        }
    };

    // Cancel with a nonempty partial (FfmpegHls live record) still imports.
    if !cancel.load(Ordering::Relaxed) {
        let keep_partial =
            matches!(&result, Ok(paths) if paths.iter().any(|p| path_nonempty(Path::new(p))));
        if !keep_partial {
            return handle_stopped(&db, &runtime, &job_id);
        }
    }

    match result {
        Ok(output_paths) => {
            let existing: Vec<String> = output_paths
                .into_iter()
                .filter(|p| !p.trim().is_empty() && path_nonempty(Path::new(p)))
                .collect();
            if existing.is_empty() {
                let err = AppError::Download("Download produced no output files".into());
                job.status = DownloadStatus::Failed;
                job.error = Some(err.to_string());
                db.update_download_job(&job)?;
                runtime.emit("download:progress", &job);
                return Err(err);
            }
            job.status = DownloadStatus::Completed;
            job.progress = 100.0;
            job.error = None;
            job.output_path = Some(existing.last().cloned().unwrap_or_default());
            db.update_download_job(&job)?;
            runtime.emit("download:progress", &job);
            sync_android_download_lifecycle(&db, &runtime);
            let settings_after = db.get_settings().unwrap_or_default();
            if settings_after.notify_download_complete && settings_after.notifications_allowed() {
                if let Some(app) = runtime.app_handle() {
                    let title = job.title.as_deref().unwrap_or("Download complete");
                    let _ = app
                        .notification()
                        .builder()
                        .channel_id(NOTIF_CHANNEL_DONE)
                        .title("Download complete")
                        .body(title)
                        .show();
                }
            }

            let mut enriched_performers = plan.performers.clone();
            let mut enriched_tags = plan.tags.clone();
            let mut enriched_channel = plan.channel.clone();
            let mut enriched_duration = plan.duration;
            let mut enriched_thumb_url = plan.thumbnail_url.clone();

            let auto_from_ytdlp = settings_after.auto_tag_from_ytdlp;
            if plan.tool == DownloadTool::YtDlp && auto_from_ytdlp {
                let cookies = vault.cookie_file_for_site(&plan.adapter_id);
                if let Ok(json) = runner
                    .resolve_media_json(&plan.url, cookies.as_deref())
                    .await
                {
                    let (yt_performers, yt_tags, yt_channel, yt_dur, yt_thumb) =
                        enrich_metadata_from_ytdlp_json(&json);
                    for p in yt_performers {
                        if !enriched_performers
                            .iter()
                            .any(|x| x.eq_ignore_ascii_case(&p))
                        {
                            enriched_performers.push(p);
                        }
                    }
                    for t in yt_tags {
                        if !enriched_tags.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
                            enriched_tags.push(t);
                        }
                    }
                    if enriched_tags.len() > 20 {
                        enriched_tags.truncate(20);
                    }
                    if enriched_channel.is_none() {
                        enriched_channel = yt_channel;
                    }
                    if enriched_duration.is_none() {
                        enriched_duration = yt_dur;
                    }
                    if enriched_thumb_url.is_none() {
                        enriched_thumb_url = yt_thumb;
                    }
                    db.store_download_job_metadata(
                        &job.id,
                        &enriched_performers,
                        &enriched_tags,
                        enriched_thumb_url.as_deref(),
                        enriched_duration,
                        enriched_channel.as_deref(),
                        plan.referer.as_deref(),
                        &plan.tool,
                        plan.audio_url.as_deref(),
                        plan.max_duration_secs,
                    )?;
                }
            }

            let plan_title = plan.title.clone().unwrap_or_else(|| job.url.clone());
            // Prefer stable room/page URL over ephemeral HLS CDN URLs.
            let source_url = plan
                .referer
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(job.url.as_str());
            for output_path in &existing {
                // Soft-fail: missing captions must not fail the video job (R33).
                if matches!(plan.tool, DownloadTool::YtDlp | DownloadTool::FfmpegHls) {
                    let runner = SidecarRunner::new(runtime.clone());
                    crate::library::subtitles::fetch_for_video(
                        &runner,
                        source_url,
                        Path::new(output_path),
                        cookies.as_deref(),
                        cancel.clone(),
                    )
                    .await;
                }
                let file_title = Path::new(output_path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&plan_title);
                let settings = db.get_settings().unwrap_or_default();
                let thumb_quality = settings.thumb_quality;
                let downloaded_thumb = if let Some(ref thumb_url) = enriched_thumb_url {
                    download_remote_thumbnail(thumb_url, Path::new(output_path), thumb_quality)
                        .await
                } else {
                    None
                };
                // Fallback: if remote thumbnail failed, try ffprobe extraction.
                let thumb_path = match downloaded_thumb {
                    Some(p) => Some(p.to_string_lossy().to_string()),
                    None => {
                        let ffmpeg = FfmpegProcessor::new(runtime.clone());
                        match ffmpeg
                            .extract_thumbnail(Path::new(output_path), thumb_quality)
                            .await
                        {
                            Ok(p) => Some(p.to_string_lossy().to_string()),
                            Err(_) => None,
                        }
                    }
                };
                // Storyboard is generated once in post_process_file (after remux).
                let thumb_str = thumb_path.as_deref();

                let rules = &settings.auto_tag_rules;
                let stem = Path::new(output_path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                let (fn_performers, fn_tags) = apply_filename_rules(stem, rules);

                let mut merged_performers = enriched_performers.clone();
                for p in fn_performers {
                    if !merged_performers.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
                        merged_performers.push(p);
                    }
                }
                let mut merged_tags = enriched_tags.clone();
                for t in fn_tags {
                    if !merged_tags.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
                        merged_tags.push(t);
                    }
                }

                // R20: resolve filename/yt-dlp performer tokens through aliases.
                let alias_catalog: Vec<crate::library::auto_tag::PerformerAliasEntry> = db
                    .list_performer_alias_catalog()
                    .unwrap_or_default()
                    .into_iter()
                    .map(
                        |(name, aliases)| crate::library::auto_tag::PerformerAliasEntry {
                            name,
                            aliases,
                        },
                    )
                    .collect();
                let merged_performers = crate::library::auto_tag::resolve_performer_names(
                    &alias_catalog,
                    &merged_performers,
                );

                // Live record caps are not the media duration — leave None so
                // probe/import can fill the real length from the partial file.
                let import_duration = if plan.max_duration_secs.is_some() {
                    None
                } else {
                    enriched_duration
                };

                let scene_id = import_download(
                    &db,
                    file_title,
                    Some(output_path),
                    Some(source_url),
                    &merged_performers,
                    &merged_tags,
                    thumb_str,
                    None,
                    None,
                    import_duration,
                    enriched_channel.as_deref(),
                )?;

                // R20: fill studio_name from source domain when channel/studio empty.
                if enriched_channel
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .is_none()
                {
                    let registry = crate::sites::registry::SiteRegistry::new();
                    if let Some(studio) =
                        crate::library::studio_from_url::studio_from_source_url(&job.url, &registry)
                    {
                        if let Err(e) = db.set_scene_studio_if_empty(&scene_id, &studio) {
                            tracing::warn!("[studio-from-url] {scene_id}: {e}");
                        }
                    }
                }

                // R19: optional move/copy into naming-template path (before hashes/storyboard).
                let process_path = if settings.auto_organize_enabled {
                    match crate::library::organize::organize_scene_files(
                        &db,
                        &scene_id,
                        &settings.library_path,
                        &settings,
                        Some(plan_title.as_str()),
                        Some(job.adapter.as_str()),
                    ) {
                        Ok(r) => {
                            if r.moved {
                                tracing::info!("[auto-organize] {} → {}", output_path, r.path);
                            }
                            PathBuf::from(r.path)
                        }
                        Err(e) => {
                            tracing::warn!("[auto-organize] skipped for {scene_id}: {e}");
                            PathBuf::from(output_path)
                        }
                    }
                } else {
                    PathBuf::from(output_path)
                };
                let _ = LibraryScanner::post_process_file(
                    &db,
                    runtime.clone(),
                    &scene_id,
                    &process_path,
                )
                .await;
            }
        }
        Err(e) => {
            if !cancel.load(Ordering::Relaxed) || e.to_string().contains("stopped") {
                return handle_stopped(&db, &runtime, &job_id);
            }
            job.status = DownloadStatus::Failed;
            job.error = Some(e.to_string());
            db.update_download_job(&job)?;
            runtime.emit("download:progress", &job);
            return Err(e);
        }
    }

    Ok(job)
}

fn path_nonempty(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

fn handle_stopped(db: &Database, runtime: &AppRuntime, job_id: &str) -> AppResult<DownloadJob> {
    let Some(mut job) = db.get_download_job(job_id)? else {
        return Err(AppError::NotFound(job_id.to_string()));
    };
    if matches!(
        job.status,
        DownloadStatus::Paused | DownloadStatus::Cancelled | DownloadStatus::Completed
    ) {
        return Ok(job);
    }
    job.status = DownloadStatus::Paused;
    db.update_download_job(&job)?;
    runtime.emit("download:progress", &job);
    sync_android_download_lifecycle(db, runtime);
    Ok(job)
}

fn update_progress(
    db: &Database,
    runtime: &AppRuntime,
    job_id: &str,
    _line: &str,
    progress: Option<f32>,
) {
    if let Ok(Some(mut job)) = db.get_download_job(job_id) {
        if matches!(
            job.status,
            DownloadStatus::Paused | DownloadStatus::Cancelled
        ) {
            return;
        }
        if let Some(p) = progress {
            job.progress = p;
        }
        job.status = DownloadStatus::Active;
        let _ = db.update_download_job(&job);
        runtime.emit("download:progress", &job);
        sync_android_download_lifecycle(db, runtime);
    }
}

/// Snapshot used to drive the Android download foreground notification.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AndroidKeepAliveSnapshot {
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

fn job_label(job: &DownloadJob) -> String {
    job.title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or("Downloading")
        .to_string()
}

/// Build the keep-alive notice for the current queue. `None` means stop the service.
pub(crate) fn android_keep_alive_snapshot(
    jobs: &[DownloadJob],
    pause_on_battery_saver: bool,
) -> Option<AndroidKeepAliveSnapshot> {
    let active: Vec<&DownloadJob> = jobs
        .iter()
        .filter(|j| matches!(j.status, DownloadStatus::Active))
        .collect();
    let pending: Vec<&DownloadJob> = jobs
        .iter()
        .filter(|j| matches!(j.status, DownloadStatus::Pending))
        .collect();
    let waiting: Vec<&DownloadJob> = jobs
        .iter()
        .filter(|j| matches!(j.status, DownloadStatus::WaitingForWifi))
        .collect();
    let paused: Vec<&DownloadJob> = jobs
        .iter()
        .filter(|j| matches!(j.status, DownloadStatus::Paused))
        .collect();

    let battery_paused = pause_on_battery_saver && !paused.is_empty() && active.is_empty();
    if active.is_empty() && pending.is_empty() && waiting.is_empty() && !battery_paused {
        return None;
    }

    let mut pause_ids: Vec<String> = active
        .iter()
        .chain(pending.iter())
        .map(|j| j.id.clone())
        .collect();
    let mut cancel_ids: Vec<String> = active
        .iter()
        .chain(pending.iter())
        .chain(waiting.iter())
        .map(|j| j.id.clone())
        .collect();
    if battery_paused {
        cancel_ids.extend(paused.iter().map(|j| j.id.clone()));
    }
    pause_ids.sort();
    pause_ids.dedup();
    cancel_ids.sort();
    cancel_ids.dedup();

    let grouped = active.len() > 1;
    let can_pause = !pause_ids.is_empty();
    let job_ids = if !active.is_empty() {
        active.iter().map(|j| j.id.clone()).collect()
    } else if !waiting.is_empty() {
        waiting.iter().map(|j| j.id.clone()).collect()
    } else if !pending.is_empty() {
        pending.iter().map(|j| j.id.clone()).collect()
    } else {
        paused.iter().map(|j| j.id.clone()).collect()
    };

    let (title, text, progress) = if active.len() == 1 {
        let job = active[0];
        let pct = job.progress.round() as i32;
        (
            "ArcHive downloads".to_string(),
            format!("{}% — {}", pct.clamp(0, 100), job_label(job)),
            pct.clamp(0, 100),
        )
    } else if grouped {
        (
            "ArcHive downloads".to_string(),
            format!("{} active", active.len()),
            active[0].progress.round() as i32,
        )
    } else if !waiting.is_empty() {
        (
            "ArcHive downloads".to_string(),
            "Waiting for Wi-Fi".to_string(),
            -1,
        )
    } else if !pending.is_empty() {
        (
            "ArcHive downloads".to_string(),
            if pending.len() == 1 {
                "Queued".to_string()
            } else {
                format!("{} queued", pending.len())
            },
            -1,
        )
    } else {
        (
            "ArcHive downloads".to_string(),
            "Paused — battery saver".to_string(),
            -1,
        )
    };

    let jobs_json = serde_json::to_string(
        &active
            .iter()
            .map(|j| {
                serde_json::json!({
                    "id": j.id,
                    "title": job_label(j),
                    "progress": (j.progress.round() as i32).clamp(0, 100),
                })
            })
            .collect::<Vec<_>>(),
    )
    .unwrap_or_else(|_| "[]".to_string());

    Some(AndroidKeepAliveSnapshot {
        title,
        text,
        progress: progress.clamp(-1, 100),
        pause_ids,
        cancel_ids,
        job_ids,
        can_pause,
        grouped,
        jobs_json,
    })
}

/// Keep Android foreground service / WorkManager in sync with the download queue.
pub(crate) fn sync_android_download_lifecycle(db: &Database, runtime: &AppRuntime) {
    let Some(app) = runtime.app_handle() else {
        return;
    };
    let Ok(jobs) = db.list_download_jobs() else {
        return;
    };
    let settings = db.get_settings().ok();
    let pause_on_battery = settings
        .as_ref()
        .map(|s| s.pause_on_battery_saver)
        .unwrap_or(true);
    let waiting = jobs.iter().any(|j| {
        matches!(
            j.status,
            DownloadStatus::Pending | DownloadStatus::WaitingForWifi
        )
    });

    if let Some(snapshot) = android_keep_alive_snapshot(&jobs, pause_on_battery) {
        let notice = crate::mobile::ytdlp_bridge::KeepAliveNotice {
            title: snapshot.title,
            text: snapshot.text,
            progress: snapshot.progress,
            pause_ids: snapshot.pause_ids,
            cancel_ids: snapshot.cancel_ids,
            job_ids: snapshot.job_ids,
            can_pause: snapshot.can_pause,
            grouped: snapshot.grouped,
            jobs_json: snapshot.jobs_json,
        };
        crate::mobile::ytdlp_bridge::start_keep_alive(app, &notice);
    } else {
        crate::mobile::ytdlp_bridge::stop_keep_alive(app);
    }

    if waiting {
        let require_unmetered = settings
            .as_ref()
            .map(|s| s.download_on_wifi_only)
            .unwrap_or(false);
        crate::mobile::ytdlp_bridge::schedule_pending_resume(app, require_unmetered);
    } else if !jobs
        .iter()
        .any(|j| matches!(j.status, DownloadStatus::Active))
    {
        crate::mobile::ytdlp_bridge::cancel_pending_resume(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::AppSettings;
    use tempfile::tempdir;

    #[test]
    fn retry_fields_persist_in_db() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let job = db
            .insert_download_job(
                "https://example.com/video.mp4",
                "generic_ytdlp",
                None,
                None,
                None,
            )
            .unwrap();

        let loaded = db.get_download_job(&job.id).unwrap().unwrap();
        assert_eq!(loaded.retry_count, 0);
        assert_eq!(loaded.last_retry_at, None);

        let mut updated = loaded;
        updated.retry_count = 3;
        updated.last_retry_at = Some("2024-01-01T00:00:00Z".to_string());
        db.update_download_job(&updated).unwrap();

        let reloaded = db.get_download_job(&job.id).unwrap().unwrap();
        assert_eq!(reloaded.retry_count, 3);
        assert_eq!(
            reloaded.last_retry_at,
            Some("2024-01-01T00:00:00Z".to_string())
        );
    }

    #[test]
    fn default_retry_settings() {
        let settings = AppSettings::default();
        assert_eq!(settings.download_max_retries, 2);
        assert_eq!(settings.download_retry_delay_seconds, 30);
        assert_eq!(settings.download_rate_limit, None);
    }

    #[test]
    fn reorder_beats_created_at_on_claim() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let older = db
            .insert_download_job(
                "https://example.com/a",
                "generic_ytdlp",
                Some("older"),
                None,
                None,
            )
            .unwrap();
        let newer = db
            .insert_download_job(
                "https://example.com/b",
                "generic_ytdlp",
                Some("newer"),
                None,
                None,
            )
            .unwrap();
        assert!(older.sort_order < newer.sort_order);

        // Move the newer job to the front of the queue.
        db.reorder_download_jobs(&[newer.id.clone(), older.id.clone()])
            .unwrap();

        let claimed = db.claim_next_pending_download().unwrap().unwrap();
        assert_eq!(
            claimed.id, newer.id,
            "reordered job must start before older"
        );
        assert_eq!(claimed.status, DownloadStatus::Active);

        let claimed2 = db.claim_next_pending_download().unwrap().unwrap();
        assert_eq!(claimed2.id, older.id);
    }

    #[test]
    fn manual_retry_resets_count() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let mut job = db
            .insert_download_job(
                "https://example.com/video.mp4",
                "generic_ytdlp",
                None,
                None,
                None,
            )
            .unwrap();
        job.status = DownloadStatus::Failed;
        job.retry_count = 2;
        job.error = Some("timeout".to_string());
        db.update_download_job(&job).unwrap();

        let loaded = db.get_download_job(&job.id).unwrap().unwrap();
        assert_eq!(loaded.retry_count, 2);

        let mut reset = loaded;
        reset.retry_count = 0;
        reset.last_retry_at = None;
        reset.status = DownloadStatus::Pending;
        reset.error = None;
        db.update_download_job(&reset).unwrap();

        let final_job = db.get_download_job(&job.id).unwrap().unwrap();
        assert_eq!(final_job.retry_count, 0);
        assert_eq!(final_job.status, DownloadStatus::Pending);
        assert_eq!(final_job.error, None);
    }

    fn sample_job(id: &str, status: DownloadStatus, progress: f32, title: &str) -> DownloadJob {
        DownloadJob {
            id: id.to_string(),
            url: format!("https://example.com/{id}"),
            adapter: "generic_ytdlp".into(),
            status,
            progress,
            output_path: None,
            error: None,
            title: Some(title.to_string()),
            created_at: "2026-01-01T00:00:00Z".into(),
            retry_count: 0,
            last_retry_at: None,
            sort_order: 0,
            start_after: None,
            queue_position: None,
        }
    }

    #[test]
    fn keep_alive_stops_when_queue_is_idle() {
        let jobs = vec![sample_job("a", DownloadStatus::Completed, 100.0, "done")];
        assert!(android_keep_alive_snapshot(&jobs, true).is_none());
    }

    #[test]
    fn keep_alive_shows_wifi_wait_text() {
        let jobs = vec![sample_job("w", DownloadStatus::WaitingForWifi, 0.0, "clip")];
        let snap = android_keep_alive_snapshot(&jobs, true).expect("waiting jobs keep the service");
        assert_eq!(snap.text, "Waiting for Wi-Fi");
        assert!(!snap.can_pause);
        assert_eq!(snap.cancel_ids, vec!["w".to_string()]);
        assert_eq!(snap.progress, -1);
    }

    #[test]
    fn keep_alive_groups_multiple_active_jobs() {
        let jobs = vec![
            sample_job("a", DownloadStatus::Active, 10.0, "one"),
            sample_job("b", DownloadStatus::Active, 40.0, "two"),
        ];
        let snap = android_keep_alive_snapshot(&jobs, false).expect("active jobs");
        assert!(snap.grouped);
        assert_eq!(snap.text, "2 active");
        assert!(snap.can_pause);
        assert_eq!(snap.pause_ids.len(), 2);
        assert!(snap.jobs_json.contains("\"id\":\"a\""));
        assert!(snap.jobs_json.contains("\"id\":\"b\""));
    }

    #[test]
    fn keep_alive_battery_saver_paused_text() {
        let jobs = vec![sample_job("p", DownloadStatus::Paused, 12.0, "clip")];
        assert!(android_keep_alive_snapshot(&jobs, false).is_none());
        let snap = android_keep_alive_snapshot(&jobs, true).expect("battery pause keeps notice");
        assert_eq!(snap.text, "Paused — battery saver");
        assert!(!snap.can_pause);
        assert_eq!(snap.cancel_ids, vec!["p".to_string()]);
    }
}
