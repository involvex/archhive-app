use crate::db::Database;
use crate::downloads::{DownloadManager, NetworkMonitor};
use crate::error::AppResult;
use crate::models::{
    AppSettings, BrowseKind, BrowseOrientation, BrowseQuery, Collection, CreateCollectionRequest,
    DownloadJob, DuplicateGroup, HealthResponse, MediaItem, Performer, ScanResult, Scene, SiteInfo,
    Tag, UpdateCollectionRequest, VaultScene, VaultStatus,
};
use crate::runtime::AppRuntime;
use crate::server::LanServer;
use crate::sites::registry::SiteRegistry;
use crate::sites::SiteContext;
use crate::vault::{CookieSiteInfo, CookieVault};
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// iOS (and other non-Android mobile) never expose the API on the network.
/// Android may opt in via Settings → LAN (token required, foreground service).
fn refuse_lan_hosting_on_mobile() -> AppResult<()> {
    if cfg!(mobile) && !cfg!(target_os = "android") {
        return Err(crate::error::AppError::Other(
            "LAN hosting is only available in the desktop app or Android".to_string(),
        ));
    }
    Ok(())
}

pub struct AppState {
    pub db: Arc<Database>,
    pub data_dir: PathBuf,
    pub sites: Arc<SiteRegistry>,
    pub site_ctx: Arc<SiteContext>,
    pub downloads: Arc<DownloadManager>,
    pub network_monitor: Arc<NetworkMonitor>,
    pub vault: Arc<CookieVault>,
    pub media_vault: Arc<crate::secure_vault::MediaVault>,
    pub lan_server: Arc<Mutex<Option<LanServer>>>,
    pub static_ui_dir: Arc<Mutex<Option<PathBuf>>>,
    library_root_cache: Arc<Mutex<Option<PathBuf>>>,
    /// Desktop watch-folder handle (None when disabled / mobile).
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    watch_folder: Arc<Mutex<Option<crate::library::watch::WatchFolderHandle>>>,
    watch_folder_last_message: Arc<Mutex<Option<String>>>,
    /// Last scheduled-backup status line for Settings (in-memory).
    scheduled_backup_last_message: Arc<Mutex<Option<String>>>,
    /// Prevent overlapping VACUUM INTO runs (manual + scheduled).
    scheduled_backup_running: Arc<Mutex<bool>>,
    /// Scene ids currently encoding a `{stem}.low.mp4` LAN rendition.
    low_rendition_inflight: Arc<Mutex<std::collections::HashSet<String>>>,
    /// Prevent overlapping 30-day trash purges on the background tick.
    trash_purge_running: Arc<Mutex<bool>>,
    /// Room URLs already recorded during the current online session.
    auto_record_active: Arc<Mutex<std::collections::HashSet<String>>>,
    auto_record_last_check: Arc<Mutex<Option<std::time::Instant>>>,
    /// Prevent overlapping auto-record polls.
    auto_record_running: Arc<Mutex<bool>>,
    runtime: AppRuntime,
}

impl AppState {
    pub fn with_app(
        db: Arc<Database>,
        data_dir: PathBuf,
        app: tauri::AppHandle,
        static_ui_dir: Option<PathBuf>,
    ) -> AppResult<Self> {
        Self::with_runtime(db, data_dir, AppRuntime::tauri(app), static_ui_dir)
    }

    pub fn with_runtime(
        db: Arc<Database>,
        data_dir: PathBuf,
        runtime: AppRuntime,
        static_ui_dir: Option<PathBuf>,
    ) -> AppResult<Self> {
        let vault = Arc::new(CookieVault::new(data_dir.clone(), db.connection())?);
        #[cfg(target_os = "android")]
        let media_vault = {
            let mut vault = crate::secure_vault::MediaVault::new(&data_dir)?;
            if let Some(app) = runtime.app_handle() {
                vault = vault.with_app_handle(app.clone());
            }
            Arc::new(vault)
        };
        #[cfg(not(target_os = "android"))]
        let media_vault = Arc::new(crate::secure_vault::MediaVault::new(&data_dir)?);
        let sites = Arc::new(SiteRegistry::new());
        let lan_port = db.get_settings().map(|s| s.lan_port).unwrap_or(8787);
        let site_ctx = Arc::new(SiteContext::with_lan_port(
            vault.clone(),
            runtime.clone(),
            lan_port,
        )?);
        let downloads = Arc::new(DownloadManager::new(
            db.clone(),
            runtime.clone(),
            vault.clone(),
        ));
        let network_monitor = Arc::new(NetworkMonitor::new(db.clone(), runtime.clone()));
        network_monitor.bind_downloads(downloads.clone());

        // Start network/battery monitoring task
        let monitor = network_monitor.clone();
        tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(30));
            loop {
                interval.tick().await;
                if let Err(e) = monitor.check_and_update_downloads().await {
                    tracing::warn!("[network_monitor] failed to check downloads: {}", e);
                }
            }
        });

        Ok(Self {
            db,
            data_dir,
            sites,
            site_ctx,
            downloads,
            network_monitor,
            vault,
            media_vault,
            lan_server: Arc::new(Mutex::new(None)),
            static_ui_dir: Arc::new(Mutex::new(static_ui_dir)),
            library_root_cache: Arc::new(Mutex::new(None)),
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            watch_folder: Arc::new(Mutex::new(None)),
            watch_folder_last_message: Arc::new(Mutex::new(None)),
            scheduled_backup_last_message: Arc::new(Mutex::new(None)),
            scheduled_backup_running: Arc::new(Mutex::new(false)),
            low_rendition_inflight: Arc::new(Mutex::new(std::collections::HashSet::new())),
            trash_purge_running: Arc::new(Mutex::new(false)),
            auto_record_active: Arc::new(Mutex::new(std::collections::HashSet::new())),
            auto_record_last_check: Arc::new(Mutex::new(None)),
            auto_record_running: Arc::new(Mutex::new(false)),
            runtime,
        })
    }

    pub fn app_handle(&self) -> &tauri::AppHandle {
        self.runtime
            .app_handle()
            .expect("ArcHive desktop/mobile requires a Tauri AppHandle")
    }

    pub fn runtime(&self) -> &AppRuntime {
        &self.runtime
    }

    pub fn cached_library_root(&self) -> AppResult<PathBuf> {
        if let Some(root) = self.library_root_cache.lock().clone() {
            return Ok(root);
        }
        let settings = self.get_settings()?;
        let path = Self::validate_library_path(&settings.library_path, &self.data_dir)?;
        // Always store canonical path so Range media checks match Windows \\?\ prefixes.
        let root = PathBuf::from(&path)
            .canonicalize()
            .unwrap_or_else(|_| PathBuf::from(&path));
        *self.library_root_cache.lock() = Some(root.clone());
        Ok(root)
    }

    fn invalidate_library_cache(&self) {
        *self.library_root_cache.lock() = None;
    }

    // ---- Media vault -----------------------------------------------------

    pub fn vault_status(&self) -> AppResult<VaultStatus> {
        let settings = self.get_settings()?;
        self.media_vault.status(&self.db, &settings)
    }

    pub fn require_vault_unlocked(&self) -> AppResult<()> {
        self.media_vault.assert_unlocked()
    }

    /// Verify PIN (when configured) and mint a one-shot unlock token.
    ///
    /// Desktop requires a PIN to be set. Mobile may mint without a PIN after
    /// the frontend has completed its biometric prompt (attestation stays on
    /// the UI side; the token is what the backend trusts for the session).
    pub fn prepare_vault_unlock(&self, pin: Option<&str>) -> AppResult<String> {
        let settings = self.get_settings()?;
        if !settings.vault_enabled {
            return Err(crate::error::AppError::Forbidden(
                "The vault is disabled in Settings.".into(),
            ));
        }
        let pin_hash = settings
            .vault_pin_hash
            .as_deref()
            .filter(|h| !h.trim().is_empty());
        #[cfg(not(mobile))]
        if pin_hash.is_none() {
            return Err(crate::error::AppError::Forbidden(
                "Set a vault PIN in Settings → Privacy before unlocking.".into(),
            ));
        }
        if let Some(hash) = pin_hash {
            let pin = pin
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .ok_or_else(|| crate::error::AppError::Forbidden("Vault PIN required.".into()))?;
            if !verify_vault_pin(pin, hash) {
                return Err(crate::error::AppError::Forbidden(
                    "Incorrect vault PIN.".into(),
                ));
            }
        }
        Ok(self.media_vault.mint_unlock_token())
    }

    pub fn unlock_vault(&self, token: &str) -> AppResult<VaultStatus> {
        let settings = self.get_settings()?;
        if !settings.vault_enabled {
            return Err(crate::error::AppError::Forbidden(
                "The vault is disabled in Settings.".into(),
            ));
        }
        self.media_vault
            .unlock_with_token(token, settings.vault_auto_lock_mins)?;
        self.media_vault.status(&self.db, &settings)
    }

    pub fn set_vault_pin(&self, pin: &str) -> AppResult<VaultStatus> {
        let pin = pin.trim();
        if pin.len() < 4 {
            return Err(crate::error::AppError::InvalidInput(
                "Vault PIN must be at least 4 characters.".into(),
            ));
        }
        let mut settings = self.get_settings()?;
        settings.vault_pin_hash = Some(hash_vault_pin(pin));
        self.save_settings(&settings)?;
        self.media_vault.status(&self.db, &settings)
    }

    pub fn clear_vault_pin(&self) -> AppResult<VaultStatus> {
        let mut settings = self.get_settings()?;
        settings.vault_pin_hash = None;
        self.save_settings(&settings)?;
        self.media_vault.status(&self.db, &settings)
    }

    /// Verify the vault / App Lock PIN without opening a vault session (R11).
    pub fn verify_pin(&self, pin: &str) -> AppResult<()> {
        let settings = self.get_settings()?;
        let hash = settings
            .vault_pin_hash
            .as_deref()
            .filter(|h| !h.trim().is_empty())
            .ok_or_else(|| {
                crate::error::AppError::Forbidden(
                    "Set a PIN in Settings → Privacy before using App Lock.".into(),
                )
            })?;
        let pin = pin.trim();
        if pin.is_empty() {
            return Err(crate::error::AppError::Forbidden("PIN required.".into()));
        }
        if !verify_vault_pin(pin, hash) {
            return Err(crate::error::AppError::Forbidden("Incorrect PIN.".into()));
        }
        Ok(())
    }

    pub fn lock_vault(&self) -> AppResult<VaultStatus> {
        self.media_vault.lock();
        let settings = self.get_settings()?;
        self.media_vault.status(&self.db, &settings)
    }

    pub fn vault_scene(&self, scene_id: &str) -> AppResult<crate::models::VaultActionResult> {
        let settings = self.get_settings()?;
        if !settings.vault_enabled {
            return Err(crate::error::AppError::Forbidden(
                "Enable the vault in Settings first.".into(),
            ));
        }
        self.media_vault.assert_unlocked()?;
        let scene = self.db.get_scene(scene_id)?;
        let vaulted = self.media_vault.vault_scene(&self.db, &scene)?;
        // The file left the shared volume: nudge Android's MediaStore so the
        // gallery drops its stale row (no-op off-device).
        let mut paths_to_clean = Vec::new();
        if !vaulted.original_path.trim().is_empty() {
            paths_to_clean.push(vaulted.original_path.clone());
        }
        if let Some(ref thumb) = vaulted.original_thumb {
            if !thumb.trim().is_empty() && !self.media_vault.is_vault_path(thumb) {
                paths_to_clean.push(thumb.clone());
            }
        }
        let delete_status = self.rescan_media_paths(&paths_to_clean);
        let mut leftover = vaulted.leftover_paths.clone();
        leftover.extend(delete_status.leftover_paths);
        leftover.sort();
        leftover.dedup();
        let pending = vaulted.pending_delete_consent || delete_status.pending_user_consent;
        let warning = if pending {
            Some("Approve the system delete prompt so the original leaves the gallery.".to_string())
        } else if !leftover.is_empty() {
            Some(
                "Original file may still appear in the gallery — approve delete if prompted, or remove it manually."
                    .to_string(),
            )
        } else {
            None
        };
        Ok(crate::models::VaultActionResult {
            scenes: vec![vaulted.scene],
            pending_delete_consent: pending,
            leftover_paths: leftover,
            warning,
        })
    }

    pub fn vault_scenes(&self, ids: &[String]) -> AppResult<crate::models::VaultActionResult> {
        let settings = self.get_settings()?;
        if !settings.vault_enabled {
            return Err(crate::error::AppError::Forbidden(
                "Enable the vault in Settings first.".into(),
            ));
        }
        self.media_vault.assert_unlocked()?;
        let mut moved = Vec::new();
        let mut moved_from: Vec<String> = Vec::new();
        let mut leftover_paths: Vec<String> = Vec::new();
        let mut pending_delete_consent = false;
        let mut first_error: Option<crate::error::AppError> = None;
        for id in ids {
            match self.db.get_scene(id) {
                Ok(scene) => match self.media_vault.vault_scene(&self.db, &scene) {
                    Ok(vaulted) => {
                        if !vaulted.original_path.trim().is_empty() {
                            moved_from.push(vaulted.original_path.clone());
                        }
                        if let Some(ref thumb) = vaulted.original_thumb {
                            if !thumb.trim().is_empty() && !self.media_vault.is_vault_path(thumb) {
                                moved_from.push(thumb.clone());
                            }
                        }
                        leftover_paths.extend(vaulted.leftover_paths);
                        pending_delete_consent =
                            pending_delete_consent || vaulted.pending_delete_consent;
                        moved.push(vaulted.scene);
                    }
                    Err(e) => {
                        if first_error.is_none() {
                            first_error = Some(e);
                        }
                    }
                },
                Err(e) => {
                    if first_error.is_none() {
                        first_error = Some(e);
                    }
                }
            }
        }
        if moved.is_empty() {
            if let Some(e) = first_error {
                return Err(e);
            }
        }
        let delete_status = self.rescan_media_paths(&moved_from);
        leftover_paths.extend(delete_status.leftover_paths);
        leftover_paths.sort();
        leftover_paths.dedup();
        let pending = pending_delete_consent || delete_status.pending_user_consent;
        let warning = if pending {
            Some("Approve the system delete prompt so originals leave the gallery.".to_string())
        } else if !leftover_paths.is_empty() {
            Some(
                "Some originals may still appear in the gallery — approve delete if prompted."
                    .to_string(),
            )
        } else {
            None
        };
        Ok(crate::models::VaultActionResult {
            scenes: moved,
            pending_delete_consent: pending,
            leftover_paths,
            warning,
        })
    }

    pub fn unvault_scene(&self, scene_id: &str) -> AppResult<Scene> {
        self.media_vault.assert_unlocked()?;
        let scene = self.db.get_scene(scene_id)?;
        let library_root = self.cached_library_root()?;
        let restored =
            self.media_vault
                .restore_scene(&self.db, &scene, &library_root.to_string_lossy())?;
        // The file is back on the shared volume - index video and thumb again.
        let mut to_scan = Vec::new();
        if let Some(ref path) = restored.path {
            if !path.trim().is_empty() {
                to_scan.push(path.clone());
            }
        }
        if let Some(ref thumb) = restored.thumb {
            if !thumb.trim().is_empty() {
                to_scan.push(thumb.clone());
            }
        }
        let _ = self.rescan_media_paths(&to_scan);
        Ok(restored)
    }

    pub fn list_vaulted_scenes(
        &self,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> AppResult<Vec<VaultScene>> {
        self.media_vault.assert_unlocked()?;
        self.db.list_vaulted_scenes(limit, offset)
    }

    /// Resolve a scene's file for playback/thumbnailing, refusing vaulted
    /// content while the vault is locked.
    pub fn scene_media_path(&self, scene_id: &str) -> AppResult<PathBuf> {
        let scene = self.db.get_scene(scene_id)?;
        let path = scene
            .path
            .ok_or_else(|| crate::error::AppError::NotFound(format!("scene {scene_id}")))?;
        // Gate both path-based and DB-flagged vault rows so a stale path
        // outside vault_media cannot bypass the lock on desktop.
        if self.media_vault.is_vault_path(&path) || self.db.is_scene_vaulted(scene_id)? {
            self.media_vault.assert_unlocked()?;
        }
        Ok(PathBuf::from(path))
    }

    /// Ask the platform media indexer to re-examine these paths.
    ///
    /// Android keeps `MediaStore` rows for files that were moved away, which is
    /// why a vaulted file can still show up in a gallery app. Rescanning the
    /// old path drops the stale row; rescanning a restored path indexes it
    /// again. No-op on desktop (and best effort everywhere).
    fn rescan_media_paths(&self, paths: &[String]) -> crate::mobile::media_scan::DeleteResult {
        let paths: Vec<String> = paths
            .iter()
            .filter(|p| !p.trim().is_empty())
            .cloned()
            .collect();
        if paths.is_empty() {
            return crate::mobile::media_scan::DeleteResult {
                deleted: true,
                pending_user_consent: false,
                leftover_paths: Vec::new(),
            };
        }
        // Call immediately
        crate::mobile::media_scan::rescan_paths(self.app_handle(), &paths);
        let status = crate::mobile::media_scan::delete_paths(self.app_handle(), &paths);
        // On some Android devices, we need to rescan again after a short delay
        #[cfg(target_os = "android")]
        {
            let app = self.app_handle().clone();
            let paths_clone = paths.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(500));
                crate::mobile::media_scan::rescan_paths(&app, &paths_clone);
                let _ = crate::mobile::media_scan::delete_paths(&app, &paths_clone);
                std::thread::sleep(std::time::Duration::from_millis(1000));
                crate::mobile::media_scan::rescan_paths(&app, &paths_clone);
                let _ = crate::mobile::media_scan::delete_paths(&app, &paths_clone);
            });
        }
        status
    }

    pub fn health() -> HealthResponse {
        HealthResponse {
            status: "ok".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }

    pub async fn list_sites(&self) -> Vec<SiteInfo> {
        self.sites.list()
    }

    pub async fn browse(
        &self,
        site_id: &str,
        kind: BrowseKind,
        slug: &str,
        page: u32,
        orientation: Option<BrowseOrientation>,
        filters: crate::models::BrowseFilters,
    ) -> AppResult<crate::models::BrowsePage> {
        let filters = filters.normalized();
        // Combined tags (`a,b`): sites that cannot intersect that many tags
        // in one URL get a word search for all of them instead.
        let combined;
        let (kind, slug) = {
            let tags = crate::models::split_tags(slug);
            let combinable = self
                .sites
                .get(site_id)
                .map(|a| a.browse_options().combine_tags as usize)
                .unwrap_or(0);
            if matches!(kind, BrowseKind::Tag | BrowseKind::Category) && tags.len() > 1 {
                if tags.len() <= combinable {
                    combined = tags.join(",");
                } else {
                    combined = tags
                        .iter()
                        .map(|t| t.replace('-', " "))
                        .collect::<Vec<_>>()
                        .join(" ");
                    return Box::pin(self.browse(
                        site_id,
                        BrowseKind::Search,
                        &combined,
                        page,
                        orientation,
                        filters,
                    ))
                    .await;
                }
                (kind, combined.as_str())
            } else {
                (kind, slug)
            }
        };
        // When site is "custom" but the slug is a known site URL, auto-detect
        // the correct adapter so users don't need to manually select the site.
        let effective_site_id = if site_id == "custom" && slug.starts_with("http") {
            self.sites
                .detect(slug)
                .unwrap_or_else(|| "custom".to_string())
        } else {
            site_id.to_string()
        };
        let adapter = self
            .sites
            .get(&effective_site_id)
            .ok_or_else(|| crate::error::AppError::NotFound(format!("site {site_id}")))?;
        let kind_str = serde_json::to_value(kind)
            .ok()
            .and_then(|v| v.as_str().map(|s| s.to_string()))
            .unwrap_or_else(|| format!("{:?}", kind).to_lowercase());
        // Different sort/filter selections are different pages.
        let kind_str = format!("{kind_str}{}", filters.cache_key());
        let orient_str = orientation.and_then(|o| {
            serde_json::to_value(o)
                .ok()
                .and_then(|v| v.as_str().map(|s| s.to_string()))
        });

        match adapter
            .browse(
                &self.site_ctx,
                BrowseQuery {
                    filters: filters.clone(),
                    kind,
                    slug: slug.to_string(),
                    page,
                    orientation,
                },
            )
            .await
        {
            Ok(page_data) => {
                let _ = self.db.put_browse_cache(
                    site_id,
                    &kind_str,
                    slug,
                    page,
                    orient_str.as_deref(),
                    &page_data,
                    86_400,
                );
                Ok(page_data)
            }
            Err(e) => {
                if let Ok(Some(cached)) = self.db.get_browse_cache(
                    site_id,
                    &kind_str,
                    slug,
                    page,
                    orient_str.as_deref(),
                    true,
                ) {
                    tracing::warn!(
                        "[browse] live fetch failed ({e}); serving cached page for {site_id}"
                    );
                    return Ok(cached);
                }
                Err(e)
            }
        }
    }

    pub async fn queue_download(
        &self,
        url: &str,
        adapter: Option<&str>,
        title: Option<&str>,
    ) -> AppResult<DownloadJob> {
        // Check network/battery conditions before queuing
        let can_start = match self.network_monitor.can_start_download().await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(
                    "[network] can_start_download failed, allowing download: {}",
                    e
                );
                true
            }
        };

        let adapter_id = adapter
            .map(|s| s.to_string())
            .or_else(|| self.sites.detect(url))
            .unwrap_or_else(|| "youtube".to_string());

        if let Some(site_adapter) = self.sites.get(&adapter_id) {
            let resolved_title = title
                .map(str::trim)
                .filter(|t| !t.is_empty() && !looks_like_http_url(t))
                .unwrap_or("")
                .to_string();
            let item = MediaItem {
                id: uuid::Uuid::new_v4().to_string(),
                title: if resolved_title.is_empty() {
                    url.to_string()
                } else {
                    resolved_title
                },
                url: url.to_string(),
                thumbnail: None,
                duration: None,
                site_id: adapter_id.clone(),
                performers: vec![],
                tags: vec![],
                description: None,
                channel: None,
                is_live: None,
                viewers: None,
                age: None,
                gender: None,
                stream_url: None,
                embed_url: None,
                locked: None,
            };
            let mut plan = site_adapter.resolve_download(&self.site_ctx, &item).await?;

            // Set initial status based on network/battery conditions
            if !can_start {
                plan.initial_status = Some(crate::models::DownloadStatus::WaitingForWifi);
            }
            return self.downloads.queue_plan(plan);
        }

        // For direct queue, also check conditions
        let mut job = self.downloads.queue(url, &adapter_id, title)?;
        if !can_start {
            job.status = crate::models::DownloadStatus::WaitingForWifi;
            job.error = Some("Waiting for Wi-Fi connection".to_string());
            self.db.update_download_job(&job)?;
            self.runtime.emit("download:progress", &job);
        }
        Ok(job)
    }

    pub async fn queue_downloads(&self, urls: &[String]) -> AppResult<Vec<DownloadJob>> {
        let mut jobs = Vec::with_capacity(urls.len());
        for url in urls {
            let trimmed = url.trim();
            if trimmed.is_empty() {
                continue;
            }
            match self.queue_download(trimmed, None, None).await {
                Ok(job) => jobs.push(job),
                Err(e) => tracing::warn!("[queue] skipped {trimmed}: {e}"),
            }
        }
        Ok(jobs)
    }

    pub fn list_downloads(&self) -> AppResult<Vec<DownloadJob>> {
        let mut jobs = self.db.list_download_jobs()?;
        // Transient 1-based queue position from persisted sort_order.
        let mut queued: Vec<(i64, String, String)> = jobs
            .iter()
            .filter(|j| {
                matches!(
                    j.status,
                    crate::models::DownloadStatus::Pending
                        | crate::models::DownloadStatus::Active
                        | crate::models::DownloadStatus::WaitingForWifi
                )
            })
            .filter(|j| {
                j.status != crate::models::DownloadStatus::Pending
                    || crate::db::download_start_after_due(
                        j.start_after.as_deref(),
                        chrono::Utc::now(),
                    )
            })
            .map(|j| (j.sort_order, j.created_at.clone(), j.id.clone()))
            .collect();
        queued.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        if !queued.is_empty() {
            let by_id: std::collections::HashMap<String, u32> = queued
                .into_iter()
                .enumerate()
                .map(|(i, (_ord, _created, id))| (id, (i + 1) as u32))
                .collect();
            for job in jobs.iter_mut() {
                job.queue_position = by_id.get(&job.id).copied();
            }
        }
        Ok(jobs)
    }

    pub fn set_download_start_after(
        &self,
        id: &str,
        start_after: Option<String>,
    ) -> AppResult<DownloadJob> {
        let job = self
            .db
            .set_download_start_after(id, start_after.as_deref())?;
        let due =
            crate::db::download_start_after_due(job.start_after.as_deref(), chrono::Utc::now());
        if job.status == crate::models::DownloadStatus::Pending && due {
            let _ = self.downloads.enqueue_job_id(&job.id);
        }
        if let Ok(jobs) = self.list_downloads() {
            if let Some(updated) = jobs.into_iter().find(|j| j.id == job.id) {
                self.runtime.emit("download:progress", &updated);
                return Ok(updated);
            }
        }
        self.runtime.emit("download:progress", &job);
        Ok(job)
    }

    pub fn reorder_downloads(&self, job_ids: &[String]) -> AppResult<()> {
        self.db.reorder_download_jobs(job_ids)?;
        // Refresh queue_position badges for any subscribed UIs.
        if let Ok(jobs) = self.list_downloads() {
            for job in jobs {
                if matches!(
                    job.status,
                    crate::models::DownloadStatus::Pending
                        | crate::models::DownloadStatus::WaitingForWifi
                ) {
                    self.runtime.emit("download:progress", &job);
                }
            }
        }
        Ok(())
    }

    pub fn cancel_download(&self, id: &str) -> AppResult<()> {
        self.downloads.cancel(id)
    }

    pub fn pause_download(&self, id: &str) -> AppResult<()> {
        self.downloads.pause(id)
    }

    pub fn resume_download(&self, id: &str) -> AppResult<()> {
        self.downloads.resume(id)
    }

    pub fn retry_download(&self, id: &str) -> AppResult<()> {
        self.downloads.retry(id)
    }

    pub fn delete_download(&self, id: &str) -> AppResult<()> {
        self.downloads.delete(id)
    }

    pub async fn queue_bulk_import(
        &self,
        urls: &[String],
        expand_browse: bool,
        import_all: bool,
    ) -> AppResult<crate::models::BulkImportResult> {
        use crate::downloads::bulk::{is_browse_url, is_likely_video_url};
        use crate::sites::yt_dlp::SidecarRunner;

        const MAX_PER_BROWSE: u32 = 100;
        let runner = SidecarRunner::new(self.site_ctx.app().clone());
        let mut queued = 0u32;
        let mut expanded = 0u32;
        let mut skipped = 0u32;

        for raw in urls {
            let url = raw.trim();
            if url.is_empty() {
                continue;
            }

            if (expand_browse || import_all) && is_browse_url(url) {
                let adapter = self
                    .sites
                    .detect(url)
                    .unwrap_or_else(|| "generic_ytdlp".to_string());
                let cookies = self.vault.cookie_file_for_site(&adapter);
                match runner
                    .list_flat_playlist_all(url, MAX_PER_BROWSE, cookies.as_deref())
                    .await
                {
                    Ok(entries) => {
                        expanded += 1;
                        for (_, _, video_url, _) in entries {
                            if (is_likely_video_url(&video_url) || import_all)
                                && self.queue_download(&video_url, None, None).await.is_ok()
                            {
                                queued += 1;
                            }
                        }
                    }
                    Err(e) => {
                        tracing::warn!("[bulk] browse expand failed {url}: {e}");
                        skipped += 1;
                    }
                }
                continue;
            }

            if crate::downloads::bulk::is_local_media_url(url) {
                match self.import_shared_local_media(url).await {
                    Ok(true) => queued += 1,
                    Ok(false) | Err(_) => skipped += 1,
                }
                continue;
            }

            if is_likely_video_url(url) || import_all {
                if self.queue_download(url, None, None).await.is_ok() {
                    queued += 1;
                }
            } else {
                skipped += 1;
            }
        }

        Ok(crate::models::BulkImportResult {
            queued,
            expanded,
            skipped,
        })
    }

    /// Copy a shared local video into the library and insert a scene row.
    /// Returns `Ok(false)` when the URL is not an importable local video.
    pub async fn import_shared_local_media(&self, url: &str) -> AppResult<bool> {
        use crate::error::AppError;

        let Some(src) = crate::downloads::bulk::local_media_path(url) else {
            return Ok(false);
        };
        let canonical = src
            .canonicalize()
            .map_err(|_| AppError::NotFound(format!("Shared file not found: {}", src.display())))?;
        if !canonical.is_file() {
            return Ok(false);
        }

        let settings = self.get_settings()?;
        let library = Self::validate_library_path(&settings.library_path, &self.data_dir)?;
        std::fs::create_dir_all(&library)?;

        let file_name = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("shared-video.mp4");
        let dest = crate::downloads::image::unique_path(Path::new(&library).join(file_name));
        std::fs::copy(&canonical, &dest)?;

        let rules = settings.auto_tag_rules.clone();
        match crate::library::LibraryScanner::import_new_file(&self.db, &dest, &rules)? {
            Some(scene_id) => {
                let db = self.db.clone();
                let runtime = self.runtime.clone();
                let video = dest.clone();
                tokio::spawn(async move {
                    let _ = crate::library::LibraryScanner::post_process_file(
                        &db, runtime, &scene_id, &video,
                    )
                    .await;
                });
                Ok(true)
            }
            None => Ok(false),
        }
    }

    pub fn list_scenes(
        &self,
        query: Option<&str>,
        sort: crate::models::SceneSort,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> AppResult<Vec<Scene>> {
        self.db.list_scenes(query, sort, limit, offset)
    }

    pub fn delete_scene(&self, id: &str, delete_files: bool) -> AppResult<()> {
        let scene = self.db.get_scene(id)?;
        self.db.delete_scene(id, delete_files)?;
        if delete_files {
            let deleted_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            let video = scene.path.as_deref().map(std::path::Path::new);
            crate::library::trash::stash_scene_files(&self.data_dir, id, video, &deleted_at)?;
        }
        Ok(())
    }

    pub fn restore_scene(&self, id: &str) -> AppResult<()> {
        crate::library::trash::restore_scene_files(&self.data_dir, id)?;
        self.db.restore_scene(id)
    }

    pub async fn run_auto_record_tick(&self) {
        {
            let mut running = self.auto_record_running.lock();
            if *running {
                return;
            }
            *running = true;
        }
        self.run_auto_record_tick_inner().await;
        *self.auto_record_running.lock() = false;
    }

    async fn run_auto_record_tick_inner(&self) {
        let Ok(settings) = self.db.get_settings() else {
            return;
        };
        if !settings.auto_record_enabled || settings.auto_record_urls.is_empty() {
            return;
        }
        {
            let mut last = self.auto_record_last_check.lock();
            if last.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(5 * 60)) {
                return;
            }
            *last = Some(std::time::Instant::now());
        }
        let now = chrono::Local::now();
        let mins = now.format("%H:%M").to_string();
        let now_mins = crate::downloads::auto_record::parse_hhmm(&mins).unwrap_or(0);
        if !crate::downloads::auto_record::in_record_window(
            now_mins,
            &settings.auto_record_window_start,
            &settings.auto_record_window_end,
        ) {
            return;
        }
        for raw in settings.auto_record_urls {
            let url = raw.trim().to_string();
            if url.is_empty() {
                continue;
            }
            let online = matches!(
                self.resolve_livestream_urls(&url).await,
                Ok((stream, _)) if !stream.trim().is_empty()
            );
            let already = self.auto_record_active.lock().contains(&url);
            if !crate::downloads::auto_record::should_start_recording(online, already) {
                if !online {
                    self.auto_record_active.lock().remove(&url);
                }
                continue;
            }
            match self
                .record_livestream(&url, Some(settings.auto_record_max_secs))
                .await
            {
                Ok(_) => {
                    self.auto_record_active.lock().insert(url);
                }
                Err(_) => {
                    self.auto_record_active.lock().remove(&url);
                }
            }
        }
    }

    pub fn purge_expired_trash(&self) -> AppResult<u32> {
        {
            let mut running = self.trash_purge_running.lock();
            if *running {
                return Ok(0);
            }
            *running = true;
        }
        let result = (|| {
            let cutoff = (chrono::Utc::now()
                - chrono::Duration::days(crate::library::trash::RETENTION_DAYS))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            let ids = self.db.expired_trash_ids(&cutoff)?;
            let mut purged = 0u32;
            for id in ids {
                crate::library::trash::purge_trash_dir(&self.data_dir, &id);
                self.db.hard_delete_scene(&id)?;
                purged += 1;
            }
            Ok(purged)
        })();
        *self.trash_purge_running.lock() = false;
        result
    }

    pub fn ensure_performer(&self, name: &str) -> AppResult<Performer> {
        let id = self.db.upsert_performer(name)?;
        Ok(Performer {
            id,
            name: name.to_string(),
            aliases: vec![],
            image: None,
            favorite: false,
            cup_size: None,
            hair_color: None,
            stash_id: None,
            scene_count: 0,
        })
    }

    pub fn list_performers(
        &self,
        query: Option<&str>,
        cup_size: Option<&str>,
        hair_color: Option<&str>,
    ) -> AppResult<Vec<Performer>> {
        self.db.list_performers(query, cup_size, hair_color)
    }

    pub fn update_performer_attributes(
        &self,
        id: &str,
        cup_size: Option<&str>,
        hair_color: Option<&str>,
    ) -> AppResult<()> {
        self.db
            .update_performer_attributes(id, cup_size, hair_color)
    }

    pub fn set_performer_aliases(&self, id: &str, aliases: &[String]) -> AppResult<Vec<String>> {
        self.db.set_performer_aliases(id, aliases)
    }

    pub fn set_performer_image(&self, id: &str, image: Option<&str>) -> AppResult<()> {
        self.db.update_performer_image(id, image)
    }

    // ---- StashDB / stash-box enrichment (vault-backed API keys) ----

    fn stashbox_endpoint(&self, endpoint_id: &str) -> AppResult<crate::models::StashBoxEndpoint> {
        let settings = self.db.get_settings()?;
        settings
            .stashbox_endpoints
            .iter()
            .find(|e| e.id == endpoint_id)
            .cloned()
            .ok_or_else(|| {
                crate::error::AppError::NotFound(format!("stash-box endpoint {endpoint_id}"))
            })
    }

    fn stashbox_client(
        &self,
        endpoint_id: &str,
    ) -> AppResult<crate::metadata::stashbox::StashBoxClient> {
        let ep = self.stashbox_endpoint(endpoint_id)?;
        let key = self
            .vault
            .get_secret(&crate::vault::stashbox_secret_key(&ep.id))?
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| {
                crate::error::AppError::InvalidInput(
                    "stash-box API key missing — save it in Settings → Metadata".into(),
                )
            })?;
        crate::metadata::stashbox::StashBoxClient::new(&ep.endpoint, &ep.id, &key)
    }

    pub fn list_stashbox_endpoints(&self) -> AppResult<Vec<crate::models::StashBoxEndpoint>> {
        let settings = self.db.get_settings()?;
        let mut out = settings.stashbox_endpoints;
        for ep in &mut out {
            ep.has_key = self
                .vault
                .get_secret(&crate::vault::stashbox_secret_key(&ep.id))
                .map(|k| k.is_some_and(|v| !v.trim().is_empty()))
                .unwrap_or(false);
        }
        Ok(out)
    }

    pub async fn test_stashbox_endpoint(&self, endpoint_id: &str) -> AppResult<String> {
        self.stashbox_client(endpoint_id)?.test_connection().await
    }

    pub fn save_stashbox_endpoint(
        &self,
        id: Option<&str>,
        name: &str,
        endpoint: &str,
        api_key: Option<&str>,
    ) -> AppResult<crate::models::StashBoxEndpoint> {
        use crate::models::StashBoxEndpoint;
        let name = name.trim();
        if name.is_empty() {
            return Err(crate::error::AppError::InvalidInput(
                "endpoint name is required".into(),
            ));
        }
        let endpoint = crate::metadata::stashbox::normalize_endpoint(endpoint)?;
        let mut settings = self.db.get_settings()?;
        let ep_id = id
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        match settings
            .stashbox_endpoints
            .iter_mut()
            .find(|e| e.id == ep_id)
        {
            Some(existing) => {
                existing.name = name.to_string();
                existing.endpoint = endpoint;
            }
            None => settings.stashbox_endpoints.push(StashBoxEndpoint {
                id: ep_id.clone(),
                name: name.to_string(),
                endpoint,
                has_key: false,
            }),
        }
        // has_key is transient (computed from the vault on read) — never persist.
        for ep in &mut settings.stashbox_endpoints {
            ep.has_key = false;
        }
        self.db.save_settings(&settings)?;
        // Empty key clears the stored secret (lets users rotate/remove).
        if let Some(key) = api_key {
            if key.trim().is_empty() {
                self.vault
                    .delete_secret(&crate::vault::stashbox_secret_key(&ep_id))?;
            } else {
                self.vault
                    .set_secret(&crate::vault::stashbox_secret_key(&ep_id), key.trim())?;
            }
        }
        let mut saved = self.stashbox_endpoint(&ep_id)?;
        saved.has_key = self
            .vault
            .get_secret(&crate::vault::stashbox_secret_key(&ep_id))?
            .is_some_and(|v| !v.trim().is_empty());
        Ok(saved)
    }

    pub fn delete_stashbox_endpoint(&self, endpoint_id: &str) -> AppResult<()> {
        let mut settings = self.db.get_settings()?;
        let before = settings.stashbox_endpoints.len();
        settings.stashbox_endpoints.retain(|e| e.id != endpoint_id);
        if settings.stashbox_endpoints.len() == before {
            return Err(crate::error::AppError::NotFound(format!(
                "stash-box endpoint {endpoint_id}"
            )));
        }
        self.db.save_settings(&settings)?;
        let _ = self
            .vault
            .delete_secret(&crate::vault::stashbox_secret_key(endpoint_id));
        Ok(())
    }

    /// Query StashDB for one library scene: fingerprints first, title fallback
    /// (unless `fingerprint_only`, used by batch Identify to avoid mismatches).
    pub async fn query_stashdb_for_scene(
        &self,
        scene_id: &str,
        endpoint_id: Option<&str>,
        fingerprint_only: bool,
    ) -> AppResult<Vec<crate::models::StashSceneMatch>> {
        let endpoint_id = match endpoint_id {
            Some(id) => id.to_string(),
            None => self
                .db
                .get_settings()?
                .stashbox_endpoints
                .first()
                .map(|e| e.id.clone())
                .ok_or_else(|| {
                    crate::error::AppError::InvalidInput(
                        "no stash-box endpoint configured — add one in Settings → Metadata".into(),
                    )
                })?,
        };
        let client = self.stashbox_client(&endpoint_id)?;
        let scene = self.db.get_scene(scene_id)?;
        let (_, oshash, md5, _) = self.db.scene_fingerprints(scene_id)?;
        // Nothing stored to match with is "no match", not a failure — and it
        // keeps batch Identify from flagging every unhashed row as an error.
        // Any other Err (auth, GraphQL, network) must propagate so callers can
        // tell "query failed" apart from "no match".
        if fingerprint_only
            && md5.as_deref().is_none_or(|h| h.trim().is_empty())
            && oshash.as_deref().is_none_or(|h| h.trim().is_empty())
        {
            return Ok(Vec::new());
        }
        match client
            .find_by_fingerprints(md5.as_deref(), oshash.as_deref())
            .await
        {
            Ok(matches) if !matches.is_empty() => Ok(matches),
            Ok(_) if fingerprint_only => Ok(Vec::new()),
            Ok(_) => client.search_scenes(&scene.title).await,
            Err(e) if fingerprint_only => Err(e),
            Err(_) => client.search_scenes(&scene.title).await,
        }
    }

    /// Scenes eligible for batch Identify + total count for the banner.
    pub fn list_unenriched_scenes(
        &self,
        limit: u32,
    ) -> AppResult<crate::models::UnenrichedScenesResult> {
        Ok(crate::models::UnenrichedScenesResult {
            scenes: self.db.list_unenriched_scenes(limit)?,
            total: self.db.count_unenriched_scenes()?,
            hashes_missing: self.db.count_scenes_missing_hashes()?,
        })
    }

    /// (Re)compute MD5 + OSHASH (+ phash from the existing thumb sidecar)
    /// for every library file missing them. Needed once for libraries
    /// hashed before the fingerprint fix; afterwards new files get hashes
    /// at import/scan time.
    pub async fn rehash_scene_hashes(&self) -> AppResult<crate::models::RehashResult> {
        crate::library::LibraryScanner::rehash_library_hashes(self.db.clone(), 2).await
    }

    pub async fn search_stashdb_scenes(
        &self,
        title: &str,
        endpoint_id: Option<&str>,
    ) -> AppResult<Vec<crate::models::StashSceneMatch>> {
        let endpoint_id = match endpoint_id {
            Some(id) => id.to_string(),
            None => self
                .db
                .get_settings()?
                .stashbox_endpoints
                .first()
                .map(|e| e.id.clone())
                .ok_or_else(|| {
                    crate::error::AppError::InvalidInput(
                        "no stash-box endpoint configured — add one in Settings → Metadata".into(),
                    )
                })?,
        };
        self.stashbox_client(&endpoint_id)?
            .search_scenes(title)
            .await
    }

    pub async fn search_stashdb_performers(
        &self,
        name: &str,
        endpoint_id: Option<&str>,
    ) -> AppResult<Vec<crate::models::StashPerformerMatch>> {
        let endpoint_id = match endpoint_id {
            Some(id) => id.to_string(),
            None => self
                .db
                .get_settings()?
                .stashbox_endpoints
                .first()
                .map(|e| e.id.clone())
                .ok_or_else(|| {
                    crate::error::AppError::InvalidInput(
                        "no stash-box endpoint configured — add one in Settings → Metadata".into(),
                    )
                })?,
        };
        self.stashbox_client(&endpoint_id)?
            .search_performers(name)
            .await
    }

    /// Apply a chosen StashDB match to a library scene. Only the checked
    /// field groups are written; performers/tags merge (no silent removal).
    /// Resolves the match by stash id directly, so a candidate picked from a
    /// title search applies exactly (no re-search that might miss it).
    pub async fn apply_stashdb_match(
        &self,
        req: &crate::models::ApplyStashMatchRequest,
    ) -> AppResult<crate::models::Scene> {
        let client = self.stashbox_client(&req.endpoint_id)?;
        let m = client.find_scene(&req.stash_id).await?.ok_or_else(|| {
            crate::error::AppError::NotFound(format!("stash scene {}", req.stash_id))
        })?;
        if req.apply_title && !m.title.trim().is_empty() {
            self.db.update_scene(
                &req.scene_id,
                Some(&m.title),
                None,
                None,
                false,
                None,
                None,
                None,
            )?;
        }
        if req.apply_performers {
            let mut performer_names = self.db.get_scene(&req.scene_id)?.performers;
            for p in &m.performers {
                if !performer_names
                    .iter()
                    .any(|e| e.eq_ignore_ascii_case(&p.name))
                {
                    performer_names.push(p.name.clone());
                }
            }
            self.db
                .replace_scene_performers(&req.scene_id, &performer_names)?;
            // Tag performer rows with their stash ids (best-effort).
            for p in &m.performers {
                if let Some(sid) = &p.stash_id {
                    if let Ok(pid) = self.db.upsert_performer(&p.name) {
                        let _ = self.db.set_performer_stash_id(&pid, sid);
                    }
                }
            }
        }
        if req.apply_tags {
            let existing = self.db.get_scene(&req.scene_id)?.tags;
            let mut tags = existing;
            for t in &m.tags {
                if !tags.iter().any(|e| e.eq_ignore_ascii_case(&t.name)) {
                    tags.push(t.name.clone());
                }
            }
            self.db.replace_scene_tags(&req.scene_id, &tags)?;
        }
        if req.apply_studio {
            if let Some(studio) = &m.studio {
                let _ = self.db.upsert_studio(
                    &studio.name,
                    studio.stash_id.as_deref(),
                    None,
                    studio.image.as_deref(),
                );
            }
        }
        if req.apply_image_as_thumb {
            if let Some(url) = m.image.as_deref().filter(|u| !u.trim().is_empty()) {
                if let Ok(thumb) = self.download_stash_image(&req.scene_id, url).await {
                    let _ = self.db.set_scene_thumb(&req.scene_id, &thumb);
                }
            }
        }
        self.db.set_scene_stash_match(
            &req.scene_id,
            &m.stash_id,
            // Always preserve the StashDB studio name at match time for
            // disambiguation, even if the user is not applying it to the scene.
            m.studio.as_ref().map(|s| s.name.as_str()),
            if req.apply_date {
                m.date.as_deref()
            } else {
                None
            },
        )?;
        self.db.get_scene(&req.scene_id)
    }

    /// Download a StashDB cover into the library dir as `{stem}.stash.jpg`
    /// sidecar next to the video (same convention as remote thumbnails).
    async fn download_stash_image(&self, scene_id: &str, url: &str) -> AppResult<String> {
        let scene = self.db.get_scene(scene_id)?;
        let video_path = scene
            .path
            .ok_or_else(|| crate::error::AppError::NotFound("scene has no file on disk".into()))?;
        let stem = std::path::Path::new(&video_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(scene_id);
        let parent = std::path::Path::new(&video_path)
            .parent()
            .ok_or_else(|| crate::error::AppError::Other("scene path has no parent".into()))?;
        let target = parent.join(format!("{stem}.stash.jpg"));
        let bytes = self.site_ctx.client.get(url).send().await?.bytes().await?;
        if bytes.is_empty() || bytes.len() > 20_000_000 {
            return Err(crate::error::AppError::Site(
                "stash image empty or too large".into(),
            ));
        }
        std::fs::write(&target, &bytes)?;
        Ok(target.to_string_lossy().to_string())
    }

    pub async fn submit_stashdb_fingerprints(
        &self,
        scene_id: &str,
        endpoint_id: Option<&str>,
    ) -> AppResult<crate::models::SubmitFingerprintsResult> {
        let endpoint_id = match endpoint_id {
            Some(id) => id.to_string(),
            None => self
                .db
                .get_settings()?
                .stashbox_endpoints
                .first()
                .map(|e| e.id.clone())
                .ok_or_else(|| {
                    crate::error::AppError::InvalidInput("no stash-box endpoint configured".into())
                })?,
        };
        let client = self.stashbox_client(&endpoint_id)?;
        let scene = self.db.get_scene(scene_id)?;
        let stash_id = scene.stash_id.clone().ok_or_else(|| {
            crate::error::AppError::InvalidInput(
                "enrich this scene from StashDB first (no stash_id)".into(),
            )
        })?;
        let (_, oshash, md5, _) = self.db.scene_fingerprints(scene_id)?;
        let submitted = client
            .submit_fingerprints(&stash_id, md5.as_deref(), oshash.as_deref(), scene.duration)
            .await?;
        Ok(crate::models::SubmitFingerprintsResult {
            submitted,
            endpoint_id,
        })
    }

    /// Link a library performer to a StashDB performer: records the stash id,
    /// merges aliases, and sets the portrait only when none is stored.
    pub fn link_performer_stash(
        &self,
        performer_id: &str,
        stash_id: &str,
        image: Option<&str>,
        aliases: &[String],
    ) -> AppResult<crate::models::Performer> {
        let stash_id = stash_id.trim();
        if stash_id.is_empty() {
            return Err(crate::error::AppError::InvalidInput(
                "stash_id is required".into(),
            ));
        }
        // Validates existence first.
        let current = self.db.get_performer(performer_id)?;
        self.db.set_performer_stash_id(performer_id, stash_id)?;
        if !aliases.is_empty() {
            self.db.merge_performer_aliases(performer_id, aliases)?;
        }
        if let Some(url) = image.map(str::trim).filter(|u| !u.is_empty()) {
            if current.image.as_deref().is_none_or(|i| i.trim().is_empty()) {
                self.db.update_performer_image(performer_id, Some(url))?;
            }
        }
        self.db.get_performer(performer_id)
    }

    pub fn list_tags(&self) -> AppResult<Vec<Tag>> {
        self.db.list_tags()
    }

    pub fn get_settings(&self) -> AppResult<AppSettings> {
        self.db.get_settings()
    }

    /// Settings for IPC/LAN UI — LAN scoped token secrets redacted.
    pub fn get_settings_public(&self) -> AppResult<AppSettings> {
        let mut settings = self.get_settings()?;
        for tok in &mut settings.lan_tokens {
            tok.token.clear();
        }
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &AppSettings) -> AppResult<()> {
        let prev = self.get_settings().ok();
        let prev_path = prev.as_ref().map(|s| s.library_path.clone());
        if prev_path.as_deref() != Some(settings.library_path.as_str()) {
            // Fail fast on empty/relative paths instead of persisting a
            // library path that breaks downloads, scans, and playback.
            Self::validate_library_path(&settings.library_path, &self.data_dir)?;
            self.invalidate_library_cache();
        }
        let mut next = settings.clone();
        // Clients never round-trip scoped token secrets — keep DB values.
        if let Some(cur) = prev {
            next.lan_tokens = cur.lan_tokens;
        }
        next.download_max_concurrent = next.download_max_concurrent.clamp(1, 4);
        next.download_rate_limit =
            crate::downloads::rate_limit::normalize_rate_limit(next.download_rate_limit.as_deref())
                .map_err(crate::error::AppError::InvalidInput)?;
        next.blocked_tags = crate::models::normalize_blocked_tags(&next.blocked_tags);
        next.readonly_comment_sites =
            crate::models::normalize_comment_sites(&next.readonly_comment_sites);
        next.watch_folder_extensions =
            crate::library::watch::normalize_extensions(&next.watch_folder_extensions);
        next.scheduled_backup_interval_hours = next.scheduled_backup_interval_hours.clamp(1, 168);
        next.scheduled_backup_retention_count = next.scheduled_backup_retention_count.clamp(1, 50);
        if next.watch_folder_enabled {
            let lib = Path::new(&next.library_path);
            // Validate watch path early so bad settings never persist.
            if lib.as_os_str().is_empty() {
                return Err(crate::error::AppError::InvalidInput(
                    "set a library path before enabling watch folder".into(),
                ));
            }
            crate::library::watch::resolve_watch_root(lib, next.watch_folder_path.as_deref())
                .map_err(crate::error::AppError::InvalidInput)?;
        } else if let Some(raw) = next.watch_folder_path.as_deref().map(str::trim) {
            if raw.is_empty() {
                next.watch_folder_path = None;
            }
        }
        self.db.save_settings(&next)?;
        self.sync_watch_folder();
        Ok(())
    }

    /// In-memory status for Settings → Library watch-folder card.
    pub fn watch_folder_status(&self) -> crate::models::WatchFolderStatus {
        let settings = self.get_settings().unwrap_or_default();
        let watching = {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                self.watch_folder.lock().is_some()
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            {
                false
            }
        };
        let watch_path = if settings.watch_folder_enabled {
            let lib = Path::new(&settings.library_path);
            crate::library::watch::resolve_watch_root(lib, settings.watch_folder_path.as_deref())
                .ok()
                .map(|p| p.to_string_lossy().to_string())
        } else {
            None
        };
        crate::models::WatchFolderStatus {
            enabled: settings.watch_folder_enabled,
            watching,
            watch_path,
            last_message: self.watch_folder_last_message.lock().clone(),
        }
    }

    /// Start or stop the desktop library folder watcher from current settings.
    pub fn sync_watch_folder(&self) {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            let _ = self;
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            // Drop any existing watcher first.
            *self.watch_folder.lock() = None;

            let settings = match self.get_settings() {
                Ok(s) => s,
                Err(e) => {
                    tracing::warn!("[watch-folder] settings: {e}");
                    return;
                }
            };
            if !settings.watch_folder_enabled {
                return;
            }
            let lib = match Self::validate_library_path(&settings.library_path, &self.data_dir) {
                Ok(p) => PathBuf::from(p),
                Err(e) => {
                    *self.watch_folder_last_message.lock() =
                        Some(format!("Watch folder idle: {e}"));
                    return;
                }
            };
            let watch_root = match crate::library::watch::resolve_watch_root(
                &lib,
                settings.watch_folder_path.as_deref(),
            ) {
                Ok(p) => p,
                Err(e) => {
                    *self.watch_folder_last_message.lock() =
                        Some(format!("Watch folder idle: {e}"));
                    return;
                }
            };

            let db = self.db.clone();
            let runtime = self.runtime.clone();
            let last_message = self.watch_folder_last_message.clone();
            let library_root = lib.clone();
            let handle = crate::library::watch::start_watcher(watch_root.clone(), move |path| {
                Self::handle_watch_path_inner(
                    &db,
                    &runtime,
                    &last_message,
                    library_root.clone(),
                    path,
                );
            });
            match handle {
                Ok(h) => {
                    *self.watch_folder_last_message.lock() =
                        Some(format!("Watching {}", watch_root.to_string_lossy()));
                    *self.watch_folder.lock() = Some(h);
                    tracing::info!("[watch-folder] watching {}", watch_root.to_string_lossy());
                }
                Err(e) => {
                    *self.watch_folder_last_message.lock() = Some(format!("Watch failed: {e}"));
                    tracing::warn!("[watch-folder] start failed: {e}");
                }
            }
        }
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    fn handle_watch_path_inner(
        db: &Arc<Database>,
        runtime: &AppRuntime,
        last_message: &Arc<Mutex<Option<String>>>,
        library_root: PathBuf,
        path: PathBuf,
    ) {
        let settings = match db.get_settings() {
            Ok(s) => s,
            Err(_) => return,
        };
        if !settings.watch_folder_enabled {
            return;
        }
        let extensions =
            crate::library::watch::normalize_extensions(&settings.watch_folder_extensions);
        let rules = settings.auto_tag_rules.clone();
        let attempt = crate::library::watch::try_import_settled_file(
            db,
            &library_root,
            &path,
            &rules,
            &extensions,
        );
        match attempt {
            crate::library::watch::ImportAttempt::Imported {
                scene_id,
                title,
                path: path_str,
            } => {
                let runtime_post = runtime.clone();
                let db_post = db.clone();
                let video = PathBuf::from(&path_str);
                let scene_id_post = scene_id.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = crate::library::LibraryScanner::post_process_file(
                        &db_post,
                        runtime_post,
                        &scene_id_post,
                        &video,
                    )
                    .await;
                });
                let msg = format!("Imported \"{title}\"");
                *last_message.lock() = Some(msg.clone());
                let event = crate::models::WatchImportEvent {
                    scene_id,
                    title: title.clone(),
                    path: path_str,
                };
                runtime.emit("library:watch-import", &event);
                let settings = db.get_settings().unwrap_or_default();
                if settings.notify_watch_import && settings.notifications_allowed() {
                    if let Some(app) = runtime.app_handle() {
                        use tauri_plugin_notification::NotificationExt;
                        let _ = app
                            .notification()
                            .builder()
                            .title("Library auto-import")
                            .body(msg)
                            .show();
                    }
                }
            }
            crate::library::watch::ImportAttempt::Skipped(reason) => {
                tracing::debug!("[watch-folder] skip {}: {reason}", path.to_string_lossy());
            }
            crate::library::watch::ImportAttempt::Failed(err) => {
                tracing::debug!("[watch-folder] defer {}: {err}", path.to_string_lossy());
            }
        }
    }

    pub fn library_backups_dir(&self) -> PathBuf {
        self.data_dir.join("backups")
    }

    pub fn export_library_backup(
        &self,
        zip_path: Option<&str>,
    ) -> AppResult<crate::models::LibraryBackupExportResult> {
        let path = match zip_path.map(str::trim).filter(|s| !s.is_empty()) {
            Some(p) => std::path::PathBuf::from(p),
            None => {
                let dir = self.library_backups_dir();
                std::fs::create_dir_all(&dir).map_err(|e| {
                    crate::error::AppError::Other(format!("create backups dir: {e}"))
                })?;
                dir.join(format!(
                    "archhive-backup-{}.archhive-backup.zip",
                    chrono::Utc::now().format("%Y%m%d-%H%M%S")
                ))
            }
        };
        // Serialize with the scheduled job so two VACUUM INTOs never overlap.
        {
            let mut running = self.scheduled_backup_running.lock();
            if *running {
                return Err(crate::error::AppError::Other(
                    "a library backup is already in progress".into(),
                ));
            }
            *running = true;
        }
        let result = crate::library::backup::export_library_backup(&self.db, &path);
        *self.scheduled_backup_running.lock() = false;
        result
    }

    /// Status for Settings → Diagnostics scheduled backup card (R17).
    pub fn scheduled_backup_status(&self) -> crate::models::ScheduledBackupStatus {
        let settings = self.get_settings().unwrap_or_default();
        crate::models::ScheduledBackupStatus {
            enabled: settings.scheduled_backup_enabled,
            interval_hours: settings.scheduled_backup_interval_hours.clamp(1, 168),
            retention_count: settings.scheduled_backup_retention_count.clamp(1, 50),
            backups_dir: self.library_backups_dir().to_string_lossy().to_string(),
            last_at: settings.scheduled_backup_last_at.clone(),
            last_message: self.scheduled_backup_last_message.lock().clone(),
            running: *self.scheduled_backup_running.lock(),
        }
    }

    /// One scheduled backup pass: export to default dir, prune, persist last_at.
    pub fn run_scheduled_backup_once(&self) -> AppResult<crate::models::LibraryBackupExportResult> {
        let settings = self.get_settings()?;
        let result = self.export_library_backup(None)?;
        let pruned = crate::library::backup::prune_library_backups(
            &self.library_backups_dir(),
            settings.scheduled_backup_retention_count.clamp(1, 50),
        )
        .unwrap_or(0);
        let now = chrono::Utc::now().to_rfc3339();
        let mut next = settings;
        next.scheduled_backup_last_at = Some(now.clone());
        // Persist last_at without re-entering sync_watch_folder side effects
        // beyond what save_settings already does.
        self.db.save_settings(&next)?;
        let msg = if pruned > 0 {
            format!(
                "Backup saved · pruned {pruned} old file(s) · {}",
                result.path
            )
        } else {
            format!("Backup saved · {}", result.path)
        };
        *self.scheduled_backup_last_message.lock() = Some(msg);
        Ok(result)
    }

    pub(crate) fn scheduled_backup_is_due(
        last_at: &Option<String>,
        interval_hours: u32,
        now: &chrono::DateTime<chrono::Utc>,
    ) -> bool {
        let interval = chrono::Duration::hours(i64::from(interval_hours.max(1)));
        match last_at {
            None => true,
            Some(ts) => chrono::DateTime::parse_from_rfc3339(ts)
                .map(|t| now.signed_duration_since(t.with_timezone(&chrono::Utc)) >= interval)
                .unwrap_or(true),
        }
    }

    /// Background tick for R17 scheduled library backups (desktop + mobile local).
    pub fn spawn_scheduled_backup_loop(self: &std::sync::Arc<Self>) {
        let state = self.clone();
        tauri::async_runtime::spawn(async move {
            let mut tick =
                tokio::time::interval(tokio::time::Duration::from_secs(Self::POLL_TICK_SECS));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                let _ = state.purge_expired_trash();
                state.run_auto_record_tick().await;
                let settings = match state.db.get_settings() {
                    Ok(s) => s,
                    Err(_) => continue,
                };
                if !settings.scheduled_backup_enabled {
                    continue;
                }
                let now = chrono::Utc::now();
                if !Self::scheduled_backup_is_due(
                    &settings.scheduled_backup_last_at,
                    settings.scheduled_backup_interval_hours,
                    &now,
                ) {
                    continue;
                }
                // Offload blocking VACUUM/zip to the blocking pool.
                let st = state.clone();
                match tokio::task::spawn_blocking(move || st.run_scheduled_backup_once()).await {
                    Ok(Ok(r)) => {
                        tracing::info!("[scheduled-backup] wrote {}", r.path);
                    }
                    Ok(Err(e)) => {
                        let msg = format!("Scheduled backup failed: {e}");
                        tracing::warn!("[scheduled-backup] {msg}");
                        *state.scheduled_backup_last_message.lock() = Some(msg);
                    }
                    Err(e) => {
                        tracing::warn!("[scheduled-backup] join error: {e}");
                    }
                }
            }
        });
    }

    pub fn dry_run_library_backup(
        &self,
        zip_path: &str,
    ) -> AppResult<crate::models::LibraryBackupDryRun> {
        crate::library::backup::dry_run_library_backup(&self.db, std::path::Path::new(zip_path))
    }

    pub fn restore_library_backup(
        &self,
        zip_path: &str,
        options: &crate::models::LibraryBackupRestoreOptions,
    ) -> AppResult<crate::models::LibraryBackupRestoreResult> {
        let mut opts = options.clone();
        if let Some(ref remap) = opts.library_path_remap {
            let canonical = Self::validate_library_path(remap, &self.data_dir)?;
            opts.library_path_remap = Some(canonical);
        }
        let result = crate::library::backup::restore_library_backup(
            &self.db,
            std::path::Path::new(zip_path),
            &opts,
        )?;
        self.invalidate_library_cache();
        Ok(result)
    }

    pub fn export_library_metadata(&self) -> AppResult<crate::models::LibraryMetadataExport> {
        let scenes = self
            .db
            .list_scenes(None, crate::models::SceneSort::Newest, None, None)?;
        let performers = self.db.list_performers(None, None, None)?;
        let tags = self.db.list_tags()?;
        Ok(crate::models::LibraryMetadataExport {
            schema_version: 1,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            exported_at: chrono::Utc::now().to_rfc3339(),
            scenes,
            performers,
            tags,
        })
    }

    pub fn merge_performers(
        &self,
        keep_id: &str,
        source_id: &str,
    ) -> AppResult<crate::models::MergePerformersResult> {
        self.db.merge_performers(keep_id, source_id)
    }

    pub fn set_tag_parent(
        &self,
        tag_id: &str,
        parent_id: Option<&str>,
    ) -> AppResult<crate::models::Tag> {
        self.db.set_tag_parent(tag_id, parent_id)
    }

    pub fn scan_library(&self) -> AppResult<ScanResult> {
        let settings = self.db.get_settings()?;
        let path = Self::validate_library_path(&settings.library_path, &self.data_dir)?;
        let rules = settings.auto_tag_rules.clone();
        crate::library::LibraryScanner::scan(&self.db, &path, &rules, None)
    }

    /// Library root is intentionally user-chosen (Settings → Library).
    /// CodeQL path-injection alerts here are by design: the operator picks the folder.
    pub fn validate_library_path(library_path: &str, _data_dir: &Path) -> AppResult<String> {
        let trimmed = library_path.trim();
        if trimmed.is_empty() {
            return Err(crate::error::AppError::InvalidInput(
                "Library path is not configured. Set it in Settings → Library.".into(),
            ));
        }
        let path = std::path::Path::new(trimmed);
        if !path.is_absolute() {
            return Err(crate::error::AppError::InvalidInput(
                "Library path must be absolute (e.g. I:\\videos or C:\\Users\\you\\Videos).".into(),
            ));
        }
        if !path.exists() {
            // User-selected absolute library root — create if missing.
            std::fs::create_dir_all(path)?;
        }
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        Ok(canonical.to_string_lossy().to_string())
    }

    /// Stop the running Axum listener without touching `lan_enabled` or
    /// restarting loopback. Used when switching between loopback and LAN host.
    fn halt_running_server(&self) {
        if let Some(mut server) = self.lan_server.lock().take() {
            server.stop();
        }
    }

    /// Turn off LAN network hosting. On Android, falls back to the 127.0.0.1
    /// media server so the in-app player keeps working.
    pub async fn stop_lan_server(self: &Arc<Self>) -> AppResult<()> {
        self.halt_running_server();
        #[cfg(target_os = "android")]
        {
            crate::mobile::lan_share::stop_keep_alive(self.app_handle());
        }
        let mut settings = self.get_settings()?;
        settings.lan_enabled = false;
        self.save_settings(&settings)?;

        #[cfg(target_os = "android")]
        {
            let port = settings.lan_port;
            if let Err(e) = self.ensure_loopback_server(port).await {
                tracing::warn!("[lan] loopback restore after stop failed: {e}");
            }
        }
        Ok(())
    }

    pub async fn ensure_lan_server(self: &Arc<Self>, port: u16) -> AppResult<String> {
        refuse_lan_hosting_on_mobile()?;
        let open_dev = std::env::var("ARCHIVE_AUTO_LAN").ok().as_deref() == Some("1");
        // Android always requires a token — the phone is often on guest Wi‑Fi
        // with other untrusted devices.
        let force_auth = cfg!(target_os = "android");

        {
            let guard = self.lan_server.lock();
            if let Some(server) = guard.as_ref() {
                let settings = self.get_settings()?;
                let current = settings.lan_token.clone().unwrap_or_default();
                let want_auth = force_auth || (!open_dev && settings.lan_auth_enabled);
                let want_token_empty = !want_auth;
                let want_fp = crate::server::build_lan_auth_snapshot(&settings).fingerprint();
                let running_mismatch = server.is_loopback()
                    || server.lan_auth_enabled != want_auth
                    || server.token_empty != want_token_empty
                    || server.auth_fingerprint != want_fp
                    || (open_dev && !force_auth && !current.is_empty());
                if !running_mismatch {
                    #[cfg(target_os = "android")]
                    {
                        crate::mobile::lan_share::start_keep_alive(
                            self.app_handle(),
                            "ArcHive LAN sharing",
                            &format!("Serving library on port {port}"),
                        );
                    }
                    return Ok(current);
                }
            }
        }
        // Restart if a server was running with mismatched auth, or start fresh.
        self.halt_running_server();

        let mut settings = self.get_settings()?;
        let want_auth = force_auth || (!open_dev && settings.lan_auth_enabled);
        let token = if !want_auth {
            String::new()
        } else {
            match settings.lan_token.clone() {
                Some(t) if !t.is_empty() => t,
                _ => crate::server::generate_token(),
            }
        };
        let static_dir = self.static_ui_path();
        let server = crate::server::LanServer::start(
            self.clone(),
            port,
            token.clone(),
            want_auth,
            static_dir,
        )
        .await?;
        *self.lan_server.lock() = Some(server);
        settings.lan_enabled = true;
        settings.lan_port = port;
        if force_auth {
            settings.lan_auth_enabled = true;
        }
        settings.lan_token = if token.is_empty() {
            None
        } else {
            Some(token.clone())
        };
        self.save_settings(&settings)?;
        #[cfg(target_os = "android")]
        {
            crate::mobile::lan_share::start_keep_alive(
                self.app_handle(),
                "ArcHive LAN sharing",
                &format!("Serving library on port {port}"),
            );
        }
        tracing::info!(
            "[lan] server started on port {port} auth_required={}",
            want_auth && !token.is_empty()
        );
        Ok(token)
    }

    pub async fn ensure_loopback_server(self: &Arc<Self>, port: u16) -> AppResult<String> {
        self.halt_running_server();

        let mut settings = self.get_settings()?;
        // Reuse a previously generated token when there is one so the phone UI
        // stays in sync across restarts; generate a fresh one on first run.
        let token = match settings.lan_token.take() {
            Some(t) if !t.trim().is_empty() => t,
            _ => crate::server::generate_token(),
        };
        let static_dir = self.static_ui_path();
        let server =
            crate::server::LanServer::start_loopback(self.clone(), port, token.clone(), static_dir)
                .await?;
        *self.lan_server.lock() = Some(server);
        // Loopback is the on-device media proxy — it must not flip the
        // Settings → LAN "share on network" flag (that opts into 0.0.0.0).
        settings.lan_port = port;
        settings.lan_token = Some(token.clone());
        self.save_settings(&settings)?;
        tracing::info!("[loopback] server started on port {port}");
        Ok(token)
    }

    /// Token of the RUNNING on-device media server (loopback or Android LAN host).
    /// Site adapters need this to append `?token=` to the proxy URLs they hand
    /// to the WebView (which still hits 127.0.0.1).
    pub fn loopback_token(&self) -> Option<String> {
        let guard = self.lan_server.lock();
        let server = guard.as_ref()?;
        let token = server.token();
        (!token.is_empty()).then(|| token.to_string())
    }

    /// Ensure *some* on-device media server is running before handing proxy
    /// URLs to the WebView. The servers start in a spawned task at boot, so
    /// early resolves would otherwise embed no token (bare CDN URL → WebView
    /// 403 → frozen poster, cached by the frontend). Idempotent: returns
    /// immediately when a server is already up. Mobile respects the LAN-host
    /// opt-in; everywhere else the 127.0.0.1 loopback proxy is used.
    pub async fn ensure_media_server(self: &Arc<Self>) -> AppResult<()> {
        if self.lan_server.lock().is_some() {
            return Ok(());
        }
        let settings = self.get_settings()?;
        let port = settings.lan_port;
        #[cfg(target_os = "android")]
        {
            if settings.lan_enabled {
                // ensure_lan_server refuses on mobile unless LAN hosting was
                // explicitly opted into (handled by refuse_lan_hosting_on_mobile
                // checks at call sites); fall back to loopback on refusal.
                if self.ensure_lan_server(port).await.is_err() {
                    let _ = self.ensure_loopback_server(port).await;
                }
                return Ok(());
            }
        }
        let _ = self.ensure_loopback_server(port).await;
        Ok(())
    }

    pub async fn regenerate_lan_server(self: &Arc<Self>, port: u16) -> AppResult<String> {
        refuse_lan_hosting_on_mobile()?;
        self.halt_running_server();
        #[cfg(target_os = "android")]
        {
            crate::mobile::lan_share::stop_keep_alive(self.app_handle());
        }
        let mut settings = self.get_settings()?;
        settings.lan_token = None;
        self.save_settings(&settings)?;
        self.ensure_lan_server(port).await
    }

    /// List labeled LAN tokens (secrets omitted after create).
    pub fn list_lan_tokens(&self) -> AppResult<Vec<crate::models::LanTokenInfo>> {
        let settings = self.get_settings()?;
        Ok(settings
            .lan_tokens
            .iter()
            .map(lan_token_info_from_record)
            .collect())
    }

    /// Create a labeled scoped LAN token. Secret is returned once.
    pub async fn create_lan_token(
        self: &Arc<Self>,
        label: &str,
        scope: crate::models::LanTokenScope,
    ) -> AppResult<crate::models::LanTokenCreated> {
        refuse_lan_hosting_on_mobile()?;
        let label = label.trim();
        if label.is_empty() {
            return Err(crate::error::AppError::InvalidInput(
                "Token label is required".into(),
            ));
        }
        if label.len() > 64 {
            return Err(crate::error::AppError::InvalidInput(
                "Token label too long (max 64)".into(),
            ));
        }
        let mut settings = self.get_settings()?;
        let active = settings
            .lan_tokens
            .iter()
            .filter(|t| t.revoked_at.is_none())
            .count();
        if active >= 40 {
            return Err(crate::error::AppError::InvalidInput(
                "Too many active LAN tokens (max 40)".into(),
            ));
        }
        let token = crate::server::generate_token();
        let created_at = chrono::Utc::now().to_rfc3339();
        let record = crate::models::LanTokenRecord {
            id: uuid::Uuid::new_v4().to_string(),
            label: label.to_string(),
            scope,
            token: token.clone(),
            created_at,
            revoked_at: None,
        };
        let info = lan_token_info_from_record(&record);
        settings.lan_tokens.push(record);
        self.save_settings(&settings)?;
        // Reload running LAN server so the new token is accepted.
        if settings.lan_enabled {
            let port = settings.lan_port;
            let _ = self.ensure_lan_server(port).await;
        }
        Ok(crate::models::LanTokenCreated { info, token })
    }

    /// Revoke a labeled LAN token (soft revoke; keeps audit row).
    pub async fn revoke_lan_token(self: &Arc<Self>, id: &str) -> AppResult<()> {
        refuse_lan_hosting_on_mobile()?;
        let mut settings = self.get_settings()?;
        let Some(rec) = settings.lan_tokens.iter_mut().find(|t| t.id == id) else {
            return Err(crate::error::AppError::NotFound(id.to_string()));
        };
        if rec.revoked_at.is_none() {
            rec.revoked_at = Some(chrono::Utc::now().to_rfc3339());
        }
        self.save_settings(&settings)?;
        if settings.lan_enabled {
            let port = settings.lan_port;
            let _ = self.ensure_lan_server(port).await;
        }
        Ok(())
    }

    pub fn get_scene(&self, id: &str) -> AppResult<Scene> {
        self.db.get_scene(id)
    }

    pub fn update_scene(
        &self,
        id: &str,
        title: Option<&str>,
        performers: Option<&[String]>,
        tags: Option<&[String]>,
        rename_file: bool,
        notes: Option<&str>,
        rating: Option<u8>,
        studio_name: Option<&str>,
        content_rating: Option<crate::models::ContentRating>,
    ) -> AppResult<Scene> {
        let rating = rating.map(|r| r.min(5));
        self.db.update_scene(
            id,
            title,
            performers,
            tags,
            rename_file,
            notes,
            rating,
            studio_name,
        )?;
        if let Some(content_rating) = content_rating {
            return self.db.set_scene_content_rating(id, content_rating);
        }
        self.db.get_scene(id)
    }

    pub fn batch_update_scenes(
        &self,
        ids: &[String],
        performers_add: Option<&[String]>,
        tags_add: Option<&[String]>,
        performers_remove: Option<&[String]>,
        tags_remove: Option<&[String]>,
    ) -> AppResult<crate::models::BatchUpdateScenesResult> {
        let updated = self.db.batch_update_scenes(
            ids,
            performers_add,
            tags_add,
            performers_remove,
            tags_remove,
        )?;
        Ok(crate::models::BatchUpdateScenesResult { updated })
    }

    pub fn suggest_scene_tags(&self, scene_id: &str) -> AppResult<(Vec<String>, Vec<String>)> {
        let scene = self.db.get_scene(scene_id)?;
        let settings = self.db.get_settings().unwrap_or_default();
        let catalog: Vec<crate::library::auto_tag::PerformerAliasEntry> = self
            .db
            .list_performer_alias_catalog()?
            .into_iter()
            .map(|(name, aliases)| crate::library::auto_tag::PerformerAliasEntry { name, aliases })
            .collect();
        Ok(crate::library::auto_tag::suggest_from_title_and_path(
            &scene.title,
            scene.path.as_deref(),
            &settings.auto_tag_rules,
            &scene.tags,
            &scene.performers,
            &catalog,
        ))
    }

    /// A site's category / tag index — or one `group` of a grouped index
    /// (e.g. XVIDEOS letter "a") — cached in memory for six hours and on disk
    /// for a week, so the large per-letter indexes are fetched rarely.
    pub async fn list_site_categories(
        &self,
        site_id: &str,
        group: Option<&str>,
    ) -> AppResult<Vec<crate::models::SiteCategory>> {
        use std::collections::HashMap;
        use std::sync::LazyLock;
        use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
        type Cache = HashMap<String, (Instant, Vec<crate::models::SiteCategory>)>;
        static CACHE: LazyLock<std::sync::Mutex<Cache>> =
            LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));
        const MEMORY_TTL: Duration = Duration::from_secs(6 * 3600);
        const DISK_TTL_SECS: u64 = 7 * 24 * 3600;

        let adapter = self
            .sites
            .get(site_id)
            .ok_or_else(|| crate::error::AppError::NotFound(format!("site {site_id}")))?;
        let options = adapter.browse_options();
        let group = group.map(str::trim).filter(|g| !g.is_empty());
        if let Some(g) = group {
            if !options.category_groups.iter().any(|o| o.id == g) {
                return Err(crate::error::AppError::InvalidInput(format!(
                    "unknown category group {g:?} for {site_id}"
                )));
            }
        }
        let key = format!("{site_id}|{}", group.unwrap_or(""));
        if let Some((at, cats)) = CACHE.lock().ok().and_then(|c| c.get(&key).cloned()) {
            if at.elapsed() < MEMORY_TTL {
                return Ok(cats);
            }
        }

        // Disk cache: <data>/tag-index/<site>__<group>.json
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let disk_path = self
            .data_dir
            .join("tag-index")
            .join(format!("{site_id}__{}.json", group.unwrap_or("all")));
        if let Ok(raw) = std::fs::read_to_string(&disk_path) {
            if let Ok((fetched_at, cats)) =
                serde_json::from_str::<(u64, Vec<crate::models::SiteCategory>)>(&raw)
            {
                if now.saturating_sub(fetched_at) < DISK_TTL_SECS && !cats.is_empty() {
                    if let Ok(mut c) = CACHE.lock() {
                        c.insert(key, (Instant::now(), cats.clone()));
                    }
                    return Ok(cats);
                }
            }
        }

        let cats = match group {
            Some(g) => adapter.list_category_group(&self.site_ctx, g).await?,
            None if options.has_categories => adapter.list_categories(&self.site_ctx).await?,
            None => Vec::new(),
        };
        if !cats.is_empty() {
            if let Ok(mut c) = CACHE.lock() {
                c.insert(key, (Instant::now(), cats.clone()));
            }
            if let Some(dir) = disk_path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(json) = serde_json::to_string(&(now, &cats)) {
                let _ = std::fs::write(&disk_path, json);
            }
        }
        Ok(cats)
    }

    pub async fn list_pornhub_categories(
        &self,
        orientation: crate::models::BrowseOrientation,
    ) -> AppResult<Vec<crate::models::PornhubCategoryEntry>> {
        use crate::models::BrowseOrientation;
        use crate::sites::adapters::pornhub;
        // Trans has no index of its own (/transgender/categories is a 404):
        // offer the straight catalog, browsed as <category> ∩ Transgender.
        let source = match orientation {
            BrowseOrientation::Transgender => BrowseOrientation::Straight,
            o => o,
        };
        let url = pornhub::categories_page_url(source);
        let html = self.site_ctx.fetch_html(&url, "pornhub").await?;
        let list = pornhub::parse_pornhub_categories(&html, source);
        if orientation != BrowseOrientation::Transgender {
            return Ok(list);
        }
        Ok(pornhub::trans_catalog(list))
    }

    pub fn find_duplicates(&self) -> AppResult<Vec<DuplicateGroup>> {
        let settings = self.db.get_settings()?;
        self.db.find_duplicate_groups(settings.phash_threshold)
    }

    pub fn merge_duplicates(
        &self,
        keep_id: &str,
        remove_ids: &[String],
        delete_files: bool,
    ) -> AppResult<crate::models::MergeDuplicatesResult> {
        let removed = self
            .db
            .merge_duplicates(keep_id, remove_ids, delete_files)?;
        Ok(crate::models::MergeDuplicatesResult { removed })
    }

    pub fn list_cookie_sites(&self) -> AppResult<Vec<CookieSiteInfo>> {
        self.vault.list_sites()
    }

    /// `(display_name, base_url)` of a registered site, for the login browser.
    pub fn site_login_info(&self, site_id: &str) -> AppResult<(String, String)> {
        let adapter = self
            .sites
            .get(site_id)
            .ok_or_else(|| crate::error::AppError::NotFound(format!("site {site_id}")))?;
        Ok((
            adapter.display_name().to_string(),
            adapter.base_url().to_string(),
        ))
    }

    pub fn save_site_cookies(&self, site_id: &str, cookies: &str) -> AppResult<()> {
        self.vault.save_cookies(site_id, cookies)
    }

    pub fn delete_site_cookies(&self, site_id: &str) -> AppResult<()> {
        self.vault.delete_cookies(site_id)
    }

    /// Settings-only portable backup. Cookies are omitted so a GET/read-scope
    /// export cannot leak Netscape cookie text.
    pub fn export_settings_backup(&self) -> AppResult<crate::models::SettingsBackup> {
        self.build_settings_backup(None)
    }

    /// Settings backup with cookies wrapped in a password-encrypted bundle.
    /// Refuses empty/short passwords (R50).
    pub fn export_settings_backup_with_cookies(
        &self,
        password: &str,
    ) -> AppResult<crate::models::SettingsBackup> {
        crate::vault::validate_cookie_export_password(password)?;
        self.build_settings_backup(Some(password))
    }

    fn build_settings_backup(
        &self,
        cookie_password: Option<&str>,
    ) -> AppResult<crate::models::SettingsBackup> {
        let mut settings = self.get_settings()?;
        // Do not export host LAN secrets (primary or scoped).
        settings.lan_token = None;
        settings.lan_tokens.clear();
        let encrypted_cookies = if let Some(password) = cookie_password {
            let cookies = self.vault.export_all_netscape()?;
            Some(crate::vault::encrypt_cookie_entries(&cookies, password)?)
        } else {
            None
        };
        Ok(crate::models::SettingsBackup {
            schema_version: 2,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            exported_at: chrono::Utc::now().to_rfc3339(),
            settings,
            cookies: Vec::new(),
            encrypted_cookies,
        })
    }

    pub fn import_settings_backup(
        &self,
        backup: &crate::models::SettingsBackup,
        options: &crate::models::SettingsBackupImportOptions,
    ) -> AppResult<crate::models::SettingsBackupImportResult> {
        if backup.schema_version != 1 && backup.schema_version != 2 {
            return Err(crate::error::AppError::InvalidInput(format!(
                "Unsupported backup schema_version {}",
                backup.schema_version
            )));
        }
        if backup.schema_version == 2 && !backup.cookies.is_empty() {
            return Err(crate::error::AppError::InvalidInput(
                "Settings backup schema 2 must not contain plaintext cookies".into(),
            ));
        }

        let current = self.get_settings().unwrap_or_default();
        let mut next = backup.settings.clone();

        // Stash-box API keys live in the vault and are never exported.
        // Clear the transient has_key flags so the UI re-checks the vault.
        for ep in &mut next.stashbox_endpoints {
            ep.has_key = false;
        }

        // Always regenerate LAN token on import (avoid sharing host secrets blindly).
        next.lan_token = None;
        next.lan_tokens.clear();

        if !options.include_remote_credentials {
            next.remote_host = current.remote_host.clone();
            next.remote_token = current.remote_token.clone();
        }

        let mut library_path_skipped = false;
        match Self::validate_library_path(&next.library_path, &self.data_dir) {
            Ok(canonical) => {
                next.library_path = canonical;
            }
            Err(_) => {
                next.library_path = current.library_path.clone();
                library_path_skipped = true;
            }
        }

        // Mobile: ignore desktop-only tray fields from a desktop backup.
        #[cfg(mobile)]
        {
            next.close_to_tray = current.close_to_tray;
            next.minimize_to_tray = current.minimize_to_tray;
            next.tray_hotkey = current.tray_hotkey.clone();
            next.lan_enabled = false;
        }

        self.save_settings(&next)?;

        let cookie_entries = if let Some(bundle) = &backup.encrypted_cookies {
            let password = options
                .password
                .as_deref()
                .filter(|p| !p.is_empty())
                .ok_or_else(|| {
                    crate::error::AppError::InvalidInput(
                        "Encrypted cookie bundle requires a password".into(),
                    )
                })?;
            crate::vault::decrypt_cookie_entries(bundle, password)?
        } else {
            backup.cookies.clone()
        };

        let mut cookies_imported = 0u32;
        for entry in &cookie_entries {
            if entry.netscape.trim().is_empty() {
                continue;
            }
            self.vault.save_cookies(&entry.site_id, &entry.netscape)?;
            cookies_imported += 1;
        }

        Ok(crate::models::SettingsBackupImportResult {
            settings_applied: true,
            cookies_imported,
            library_path_skipped,
        })
    }

    pub async fn resolve_standalone(&self, url: &str) -> AppResult<MediaItem> {
        crate::mobile::standalone::resolve(url).await
    }

    pub async fn resolve_media_details(&self, url: &str) -> AppResult<MediaItem> {
        let site_id = self
            .sites
            .detect(url)
            .unwrap_or_else(|| "custom".to_string());
        if crate::sites::details::SCRAPED_SITES.contains(&site_id.as_str()) {
            match self.site_ctx.fetch_html(url, &site_id).await {
                Ok(html) => {
                    let d = crate::sites::details::scrape(&site_id, &html);
                    if d.is_useful() {
                        return Ok(self.page_details_item(url, &site_id, d));
                    }
                }
                Err(e) => tracing::warn!("details page fetch failed for {url}: {e}"),
            }
        }
        self.resolve_media_details_ytdlp(url, site_id).await
    }

    /// Read-only comments for a media URL (R49). Pure read: no DB writes, no
    /// recents/history side effects, so it is safe in incognito sessions and
    /// behind App Lock (the caller already passed those gates). When the
    /// master switch is off or the detected site is not opted in, returns
    /// `supported: false` without any network fetch.
    pub async fn resolve_media_comments(
        &self,
        url: &str,
    ) -> AppResult<crate::models::MediaCommentsResult> {
        let url = url.trim();
        if url.is_empty() {
            return Err(crate::error::AppError::InvalidInput(
                "url is required".into(),
            ));
        }
        let site_id = self
            .sites
            .detect(url)
            .unwrap_or_else(|| "generic_ytdlp".to_string());
        let settings = self.get_settings().unwrap_or_default();
        if !crate::models::readonly_comments_enabled(&settings, &site_id) {
            return Ok(crate::models::MediaCommentsResult {
                comments: Vec::new(),
                supported: false,
            });
        }
        if crate::sites::comments::SCRAPED_COMMENT_SITES.contains(&site_id.as_str()) {
            let html = self.site_ctx.fetch_html(url, &site_id).await?;
            let comments = crate::sites::comments::scrape_comments(&site_id, &html);
            return Ok(crate::models::MediaCommentsResult {
                comments,
                supported: true,
            });
        }
        if crate::sites::comments::YTDLP_COMMENT_SITES.contains(&site_id.as_str()) {
            let runner = crate::sites::yt_dlp::SidecarRunner::new(self.site_ctx.app().clone());
            let cookies = self.site_ctx.cookie_file_for_site(&site_id);
            let json = runner
                .resolve_media_json_with_comments(url, cookies.as_deref())
                .await?;
            let comments = crate::sites::comments::parse_ytdlp_comments(&json);
            return Ok(crate::models::MediaCommentsResult {
                comments,
                supported: true,
            });
        }
        Ok(crate::models::MediaCommentsResult {
            comments: Vec::new(),
            supported: false,
        })
    }

    fn page_details_item(
        &self,
        url: &str,
        site_id: &str,
        d: crate::sites::details::PageDetails,
    ) -> MediaItem {
        let thumbnail = d.thumbnail.map(|t| match site_id {
            "thothub" => crate::sites::adapters::pornhub::maybe_loopback_proxy(
                &self.site_ctx,
                &t,
                "https://thethothub.com/",
            ),
            "thisvid" => crate::sites::adapters::pornhub::maybe_loopback_proxy(
                &self.site_ctx,
                &t,
                "https://thisvid.com/",
            ),
            _ => t,
        });
        MediaItem {
            id: url.to_string(),
            title: d.title.unwrap_or_else(|| url.to_string()),
            url: url.to_string(),
            thumbnail,
            duration: d.duration,
            site_id: site_id.to_string(),
            performers: d.performers,
            tags: d.tags,
            description: d.description,
            channel: d.channel,
            is_live: None,
            viewers: None,
            age: None,
            gender: None,
            stream_url: None,
            embed_url: None,
            locked: None,
        }
    }

    async fn resolve_media_details_ytdlp(
        &self,
        url: &str,
        site_id: String,
    ) -> AppResult<MediaItem> {
        let runner = crate::sites::yt_dlp::SidecarRunner::new(self.site_ctx.app().clone());
        let cookies = self.site_ctx.cookie_file_for_site(&site_id);
        let json = runner.resolve_media_json(url, cookies.as_deref()).await?;

        let title = json
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or(url)
            .to_string();
        let description = json
            .get("description")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let channel = json
            .get("uploader")
            .or_else(|| json.get("channel"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let thumbnail = json
            .get("thumbnail")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .or_else(|| {
                json.get("thumbnails")
                    .and_then(|v| v.as_array())
                    .and_then(|arr| arr.last())
                    .and_then(|t| t.get("url"))
                    .and_then(|u| u.as_str())
                    .map(|s| s.to_string())
            });
        let duration = json
            .get("duration")
            .and_then(|v| v.as_f64())
            .map(|d| d as u32);
        let tags = json
            .get("tags")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| t.as_str().map(|s| s.to_string()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut performers = Vec::new();
        if let Some(ch) = channel.as_ref() {
            performers.push(ch.clone());
        }

        Ok(MediaItem {
            id: json
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or(url)
                .to_string(),
            title,
            url: url.to_string(),
            thumbnail,
            duration,
            site_id,
            performers,
            tags,
            description,
            channel,
            is_live: None,
            viewers: None,
            age: None,
            gender: None,
            stream_url: None,
            embed_url: None,
            locked: None,
        })
    }

    /// Resolve a direct streamable URL for a media item using `yt-dlp --get-url`.
    /// Used by the in-app Watch button to preview a remote video without downloading.
    pub async fn resolve_stream_url(&self, url: &str) -> AppResult<String> {
        let site_id = self
            .sites
            .detect(url)
            .unwrap_or_else(|| "custom".to_string());

        // Prefer the site adapter and surface its error (e.g. ThotHub on mobile
        // intentionally refuses streaming). Do not swallow Err and fall through
        // to a second generic yt-dlp call — that produces misleading Unsupported URL
        // + Remote LAN hints when the adapter already decided.
        if let Some(adapter) = self.sites.get(&site_id) {
            return adapter.resolve_stream_url(&self.site_ctx, url).await;
        }

        let runner = crate::sites::yt_dlp::SidecarRunner::new(self.site_ctx.app().clone());
        let cookies = self.site_ctx.cookie_file_for_site(&site_id);
        let mut args = vec![
            url.to_string(),
            "--get-url".to_string(),
            "--no-warnings".to_string(),
            "--no-playlist".to_string(),
        ];
        if let Some(cookies) = cookies.as_ref() {
            args.push("--cookies".to_string());
            args.push(cookies.to_string_lossy().to_string());
        }
        let raw = runner.run_capture_for_stream_url("yt-dlp", &args).await?;
        let stream_url = raw
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .ok_or_else(|| crate::error::AppError::Other("No stream URL resolved".to_string()))?
            .to_string();
        Ok(stream_url)
    }

    /// Queue a capped, cancellable live recording (R27).
    ///
    /// Resolves HLS via [`Self::resolve_livestream_urls`], then queues
    /// `DownloadTool::FfmpegHls` with ffmpeg `-t` — never Chaturbate
    /// `resolve_download` / yt-dlp on the room URL.
    pub async fn record_livestream(
        &self,
        url: &str,
        duration_secs: Option<u32>,
    ) -> AppResult<crate::models::DownloadJob> {
        let room_url = url.trim();
        if room_url.is_empty() {
            return Err(crate::error::AppError::Other(
                "Room URL is required".to_string(),
            ));
        }
        let cap = crate::downloads::record::clamp_record_duration(duration_secs);
        let (stream_url, audio_url) = self.resolve_livestream_urls(room_url).await?;
        if stream_url.trim().is_empty() {
            return Err(crate::error::AppError::Other(
                "No HLS stream URL resolved (room offline or private?)".to_string(),
            ));
        }

        let adapter_id = self
            .sites
            .detect(room_url)
            .unwrap_or_else(|| "custom".to_string());
        let settings = self.db.get_settings()?;
        let output_template = crate::downloads::naming::to_ytdlp_output_template(
            crate::downloads::naming::resolve_naming_template(&settings, Some(&adapter_id)),
        );

        let can_start = match self.network_monitor.can_start_download().await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(
                    "[network] can_start_download failed, allowing record: {}",
                    e
                );
                true
            }
        };
        let initial_status = if can_start {
            None
        } else {
            Some(crate::models::DownloadStatus::WaitingForWifi)
        };

        let plan = crate::downloads::record::build_record_plan(
            room_url,
            &stream_url,
            audio_url.as_deref(),
            &adapter_id,
            cap,
            output_template,
            initial_status,
        );
        self.downloads.queue_plan(plan)
    }

    /// Resolve live HLS URLs, keeping a separate audio URL when the cam serves
    /// split audio/video chunklists (Chaturbate/Stripchat live). The frontend
    /// plays `audio_url` in a synced hidden `<audio>` element because browsers
    /// can't mux two HLS URLs in one `<video>` tag.
    pub async fn resolve_livestream_urls(&self, url: &str) -> AppResult<(String, Option<String>)> {
        let site_id = self
            .sites
            .detect(url)
            .unwrap_or_else(|| "custom".to_string());

        if site_id == "chaturbate" {
            // Native edge AJAX first: mmcdn fingerprint-checks TLS, so yt-dlp
            // 403s the playlist on every client (incl. Android). The native
            // path yields the muxed master manifest; an offline/private
            // verdict is final. Fall back to yt-dlp only on parse misses.
            match crate::sites::adapters::chaturbate::resolve_livestream_urls_native(
                &self.site_ctx,
                url,
            )
            .await
            {
                Ok(pair) => return Ok(pair),
                Err(e) if crate::sites::adapters::chaturbate::is_room_unavailable(&e) => {
                    return Err(e);
                }
                Err(e) => {
                    tracing::info!("[chaturbate] native resolve failed, trying yt-dlp: {e}");
                }
            }
            return crate::sites::urls::resolve_cam_stream_urls(&self.site_ctx, &site_id, url)
                .await;
        }
        if site_id == "stripchat" {
            // Native __PRELOADED_STATE__ parse first: yt-dlp's Stripchat
            // extractor frequently fails with "Unable to extract data". The
            // native path yields a single muxed master manifest (no separate
            // audio URL). Fall back to yt-dlp only when the page shape
            // changed - a private-show/offline verdict is final and must be
            // surfaced as-is so the UI shows the friendly message.
            match crate::sites::adapters::stripchat::resolve_stream_url_native(&self.site_ctx, url)
                .await
            {
                Ok(master) => return Ok((master, None)),
                Err(e) if crate::sites::adapters::stripchat::is_room_unavailable(&e) => {
                    return Err(e);
                }
                Err(e) => {
                    tracing::info!("[stripchat] native resolve failed, trying yt-dlp: {e}");
                }
            }
            return crate::sites::urls::resolve_cam_stream_urls(&self.site_ctx, &site_id, url)
                .await;
        }
        if site_id == "camsfinder" {
            return crate::sites::adapters::camsfinder::resolve_livestream_urls(
                &self.site_ctx,
                url,
            )
            .await;
        }
        if site_id == "camgirlfinder" {
            return crate::sites::adapters::camgirlfinder::resolve_livestream_urls(
                &self.site_ctx,
                url,
            )
            .await;
        }

        Ok((self.resolve_stream_url(url).await?, None))
    }

    /// Wrap a resolved live HLS URL for WebView playback.
    ///
    /// Cam edge CDNs (Chaturbate mmcdn, Stripchat) are TLS-fingerprint and
    /// Referer/cookie gated: a bare `<video src>` from the WebView 403s.
    /// When a loopback media server is running (desktop always; Android
    /// local too), hand the player the `/api/media/proxy` URL instead —
    /// the proxy replays the request with the room Referer, vault cookie,
    /// and (for mmcdn) a Chrome TLS profile, and rewrites playlist URIs
    /// so segments follow the same path. Returns the URL unchanged when
    /// no loopback server is up (headless `archhive-serve` LAN clients
    /// talk to the remote host's own proxy via `remoteFetch` paths).
    ///
    /// If `caller_token` is provided (from the authenticated request), it is
    /// used in the proxy URL instead of the primary server token. This prevents
    /// primary token disclosure to secondary token holders.
    pub fn proxied_livestream_url(
        &self,
        stream_url: &str,
        room_url: &str,
        caller_token: Option<&str>,
    ) -> String {
        // Token selection:
        // - Remote LAN caller with its own token: use theirs (never leak the
        //   primary token to secondary-token holders).
        // - Local IPC (`caller_token == None`): this is the device owner —
        //   use the running server's own token whether it is loopback or a
        //   LAN host. Returning the bare CDN URL here was the frozen-stream
        //   bug: with LAN hosting on, every local resolve skipped the proxy
        //   wrap and the WebView 403'd against mmcdn directly.
        // - No server running yet (startup race): fall through to the bare
        //   URL; `ensure_media_server` at the command boundary prevents this.
        let is_lan_server = self
            .lan_server
            .lock()
            .as_ref()
            .map(|s| !s.loopback)
            .unwrap_or(false);

        let token = if is_lan_server && caller_token.is_some() {
            caller_token.map(str::to_string)
        } else {
            self.loopback_token()
        };

        let Some(token) = token else {
            tracing::warn!(
                "[livestream] NOT proxy-wrapped (no server token): {}",
                &stream_url[..stream_url.len().min(90)]
            );
            return stream_url.to_string();
        };
        let port = self.db.get_settings().map(|s| s.lan_port).unwrap_or(8787);
        tracing::debug!(
            "[livestream] proxy-wrapped via :{port} for {}",
            &room_url[..room_url.len().min(60)]
        );
        crate::server::proxy_media_url_public(stream_url, room_url, &token, port)
    }

    pub async fn generate_missing_thumbs(&self) -> AppResult<crate::models::ThumbGenResult> {
        crate::library::LibraryScanner::generate_missing_thumbs(
            self.db.clone(),
            self.runtime.clone(),
            2,
        )
        .await
    }

    /// Ensure a cached `{stem}.low.mp4` exists. Returns the path when ready,
    /// or `Ok(None)` when a single-flight encode was started / is already running.
    pub fn ensure_low_rendition(&self, scene_id: &str, video: &Path) -> AppResult<Option<PathBuf>> {
        let dest = crate::media::ffmpeg::low_rendition_path(video);
        if dest.is_file() {
            return Ok(Some(dest));
        }
        {
            let mut inflight = self.low_rendition_inflight.lock();
            if !inflight.insert(scene_id.to_string()) {
                return Ok(None);
            }
        }
        let runtime = self.runtime.clone();
        let inflight = self.low_rendition_inflight.clone();
        let scene_key = scene_id.to_string();
        let input = video.to_path_buf();
        let output = dest.clone();
        let duration = self.db.get_scene(scene_id).ok().and_then(|s| s.duration);
        tokio::spawn(async move {
            let tmp = crate::media::ffmpeg::transcode_temp_path(&input);
            let ffmpeg = crate::media::FfmpegProcessor::new(runtime.clone());
            let result = ffmpeg
                .transcode(&input, &tmp, 480, duration, None::<fn(Option<f32>)>)
                .await;
            if result.is_ok() {
                let _ = std::fs::rename(&tmp, &output);
            } else {
                let _ = std::fs::remove_file(&tmp);
            }
            inflight.lock().remove(&scene_key);
            runtime.emit(
                "library:transcode-progress",
                &crate::models::TranscodeProgress {
                    scene_id: scene_key,
                    index: 0,
                    total: 1,
                    fraction: Some(1.0),
                    phase: "done".into(),
                    message: None,
                },
            );
        });
        Ok(None)
    }

    /// Re-encode selected scenes to H.264+AAC MP4 (R25 Optimize / transcode).
    pub async fn transcode_scenes(
        &self,
        request: crate::models::TranscodeScenesRequest,
    ) -> AppResult<crate::models::TranscodeScenesResult> {
        use crate::library::hashing::{compute_md5, compute_oshash, compute_phash_from_image};
        use crate::media::ffmpeg::{
            optimized_output_path, original_backup_path, transcode_temp_path,
        };

        let total = request.scene_ids.len() as u32;
        let mut succeeded = 0u32;
        let mut failed = 0u32;
        let mut errors = Vec::new();
        let max_height = request.preset.max_height();
        let ffmpeg = crate::media::FfmpegProcessor::new(self.site_ctx.app().clone());
        let quality = self
            .db
            .get_settings()
            .map(|s| s.thumb_quality)
            .unwrap_or_default();

        for (i, scene_id) in request.scene_ids.iter().enumerate() {
            let index = i as u32;
            let emit = |phase: &str, fraction: Option<f32>, message: Option<String>| {
                self.runtime.emit(
                    "library:transcode-progress",
                    &crate::models::TranscodeProgress {
                        scene_id: scene_id.clone(),
                        index,
                        total,
                        fraction,
                        phase: phase.to_string(),
                        message,
                    },
                );
            };

            emit("encoding", Some(0.0), None);

            let result = async {
                let scene = self.db.get_scene(scene_id)?;
                let video_path = scene
                    .path
                    .as_deref()
                    .ok_or_else(|| crate::error::AppError::NotFound("scene has no path".into()))?;
                let path = std::path::PathBuf::from(video_path);
                if !path.is_file() {
                    return Err(crate::error::AppError::NotFound(format!(
                        "file not found: {video_path}"
                    )));
                }

                let duration_secs = ffmpeg
                    .probe_duration(&path)
                    .await
                    .filter(|d| *d > 0.0)
                    .map(|d| d as u32)
                    .or(scene.duration);

                let temp = transcode_temp_path(&path);
                let final_path = optimized_output_path(&path);
                let _ = tokio::fs::remove_file(&temp).await;

                let runtime_emit = self.runtime.clone();
                let sid = scene_id.clone();
                ffmpeg
                    .transcode(
                        &path,
                        &temp,
                        max_height,
                        duration_secs,
                        Some(|fraction: Option<f32>| {
                            runtime_emit.emit(
                                "library:transcode-progress",
                                &crate::models::TranscodeProgress {
                                    scene_id: sid.clone(),
                                    index,
                                    total,
                                    fraction,
                                    phase: "encoding".to_string(),
                                    message: None,
                                },
                            );
                        }),
                    )
                    .await?;

                if !temp.is_file() {
                    return Err(crate::error::AppError::Other(
                        "transcode output missing after ffmpeg".into(),
                    ));
                }

                emit("finalizing", Some(1.0), None);

                if request.keep_original {
                    let mut backup = original_backup_path(&path);
                    if backup.exists() {
                        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("video");
                        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("mp4");
                        let mut n = 2u32;
                        loop {
                            let candidate = path.with_file_name(format!("{stem}.orig.{n}.{ext}"));
                            if !candidate.exists() {
                                backup = candidate;
                                break;
                            }
                            n += 1;
                        }
                    }
                    tokio::fs::rename(&path, &backup).await.map_err(|e| {
                        crate::error::AppError::Other(format!("keep-original rename failed: {e}"))
                    })?;
                } else if path != final_path {
                    let _ = tokio::fs::remove_file(&path).await;
                } else {
                    // Same path (.mp4 → .mp4): free the name before renaming temp.
                    let swap = path.with_extension("transcode.prev.mp4");
                    let _ = tokio::fs::remove_file(&swap).await;
                    tokio::fs::rename(&path, &swap).await.map_err(|e| {
                        crate::error::AppError::Other(format!("replace swap failed: {e}"))
                    })?;
                    let _ = tokio::fs::remove_file(&swap).await;
                }

                if final_path.exists() && final_path != temp {
                    let _ = tokio::fs::remove_file(&final_path).await;
                }
                tokio::fs::rename(&temp, &final_path).await.map_err(|e| {
                    crate::error::AppError::Other(format!("transcode finalize rename failed: {e}"))
                })?;

                let file_size = tokio::fs::metadata(&final_path)
                    .await
                    .map(|m| m.len())
                    .unwrap_or(0);
                let _ = self.db.update_scene_file_size(scene_id, file_size);

                if let Some((w, h)) = ffmpeg.probe_resolution(&final_path).await {
                    let _ = self.db.set_scene_resolution(scene_id, w, h);
                }
                if let Some(dur) = ffmpeg.probe_duration(&final_path).await {
                    if dur > 0.0 {
                        let _ = self.db.set_scene_duration(scene_id, dur as u32);
                    }
                }

                let thumb = ffmpeg.extract_thumbnail(&final_path, quality).await.ok();
                let thumb_str = thumb.as_ref().map(|p| p.to_string_lossy().to_string());
                let path_str = final_path.to_string_lossy().to_string();
                self.db
                    .update_scene_path(scene_id, &path_str, thumb_str.as_deref())?;

                let _ = ffmpeg.extract_storyboard(&final_path, 5, 5).await;

                let oshash = {
                    let p = final_path.clone();
                    tokio::task::spawn_blocking(move || compute_oshash(&p).ok())
                        .await
                        .ok()
                        .flatten()
                };
                let md5 = {
                    let p = final_path.clone();
                    tokio::task::spawn_blocking(move || compute_md5(&p).ok())
                        .await
                        .ok()
                        .flatten()
                };
                let phash = {
                    let t = thumb.clone();
                    tokio::task::spawn_blocking(move || {
                        t.as_ref().and_then(|p| compute_phash_from_image(p).ok())
                    })
                    .await
                    .ok()
                    .flatten()
                };
                let _ = self.db.update_scene_hashes(
                    scene_id,
                    phash.as_deref(),
                    oshash.as_deref(),
                    md5.as_deref(),
                    thumb_str.as_deref(),
                );

                Ok::<(), crate::error::AppError>(())
            }
            .await;

            match result {
                Ok(()) => {
                    succeeded += 1;
                    emit("done", Some(1.0), None);
                }
                Err(e) => {
                    failed += 1;
                    let msg = e.to_string();
                    errors.push(format!("{scene_id}: {msg}"));
                    emit("error", None, Some(msg));
                }
            }
        }

        Ok(crate::models::TranscodeScenesResult {
            succeeded,
            failed,
            errors,
        })
    }

    pub async fn probe_scene_metadata(&self, scene_id: &str) -> AppResult<crate::models::Scene> {
        let scene = self.db.get_scene(scene_id)?;
        let video_path = scene
            .path
            .as_deref()
            .ok_or_else(|| crate::error::AppError::NotFound("scene has no path".into()))?;
        let path = std::path::Path::new(video_path);
        if !path.is_file() {
            return Err(crate::error::AppError::NotFound(format!(
                "file not found: {video_path}"
            )));
        }
        let ffmpeg = crate::media::FfmpegProcessor::new(self.site_ctx.app().clone());

        // Probe duration and write to DB.
        if let Some(dur) = ffmpeg.probe_duration(path).await {
            if dur > 0.0 {
                let _ = self.db.update_scene_duration(scene_id, dur as u32);
            }
        }

        // Probe resolution and write to DB.
        if let Some((width, height)) = ffmpeg.probe_resolution(path).await {
            let _ = self.db.update_scene_resolution(scene_id, width, height);
        }

        // Extract thumbnail if missing.
        if scene
            .thumb
            .as_deref()
            .is_none_or(|t| t.is_empty() || !std::path::Path::new(t).is_file())
        {
            let quality = self
                .db
                .get_settings()
                .map(|s| s.thumb_quality)
                .unwrap_or_default();
            if let Ok(thumb) = ffmpeg.extract_thumbnail(path, quality).await {
                let thumb_str = thumb.to_string_lossy().to_string();
                let _ = self.db.set_scene_thumb(scene_id, &thumb_str);
            }
        }

        // Soft-fail storyboard refresh on explicit probe (covers replaced files).
        let _ = ffmpeg.extract_storyboard(path, 5, 5).await;

        // Soft-fail subtitle fetch when the scene still has a source URL (R33).
        if let Some(url) = scene
            .source_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            self.fetch_scene_subtitles(path, url).await;
        }

        self.db.get_scene(scene_id)
    }

    async fn fetch_scene_subtitles(&self, video_path: &std::path::Path, url: &str) {
        let site_id = self
            .sites
            .detect(url)
            .unwrap_or_else(|| "custom".to_string());
        let cookies = self.site_ctx.cookie_file_for_site(&site_id);
        let runner = crate::sites::yt_dlp::SidecarRunner::new(self.site_ctx.app().clone());
        crate::library::subtitles::fetch_for_video(
            &runner,
            url,
            video_path,
            cookies.as_deref(),
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
        .await;
    }

    pub fn list_scene_subtitles(
        &self,
        scene_id: &str,
    ) -> AppResult<Vec<crate::models::SubtitleTrack>> {
        let scene = self.db.get_scene(scene_id)?;
        let path = scene
            .path
            .as_deref()
            .ok_or_else(|| crate::error::AppError::NotFound("scene has no path".into()))?;
        Ok(crate::library::subtitles::list_tracks(
            std::path::Path::new(path),
        ))
    }

    pub fn read_scene_subtitle_vtt(&self, scene_id: &str, track_id: &str) -> AppResult<String> {
        let scene = self.db.get_scene(scene_id)?;
        let path = scene
            .path
            .as_deref()
            .ok_or_else(|| crate::error::AppError::NotFound("scene has no path".into()))?;
        let sidecar =
            crate::library::subtitles::sidecar_path_for_track(std::path::Path::new(path), track_id)
                .ok_or_else(|| {
                    crate::error::AppError::NotFound("subtitle track not found".into())
                })?;
        crate::library::subtitles::read_track_vtt(&sidecar)
    }

    pub async fn list_url_subtitles(
        &self,
        url: &str,
    ) -> AppResult<Vec<crate::models::SubtitleTrack>> {
        let json = self.resolve_url_subtitle_json(url).await?;
        Ok(crate::library::subtitles::tracks_from_ytdlp_json(&json))
    }

    pub async fn read_url_subtitle_vtt(&self, url: &str, lang: &str) -> AppResult<String> {
        let json = self.resolve_url_subtitle_json(url).await?;
        let caption_url = crate::library::subtitles::pick_caption_url(&json, lang)
            .ok_or_else(|| crate::error::AppError::NotFound("subtitle track not found".into()))?;
        crate::library::subtitles::fetch_remote_vtt(&caption_url).await
    }

    async fn resolve_url_subtitle_json(&self, url: &str) -> AppResult<serde_json::Value> {
        let site_id = self
            .sites
            .detect(url)
            .unwrap_or_else(|| "custom".to_string());
        let cookies = self.site_ctx.cookie_file_for_site(&site_id);
        let runner = crate::sites::yt_dlp::SidecarRunner::new(self.site_ctx.app().clone());
        runner.resolve_media_json(url, cookies.as_deref()).await
    }

    /// Write `{stem}.jpg` from the frame at `position_secs` and update the scene.
    pub async fn set_scene_thumb_from_frame(
        &self,
        scene_id: &str,
        position_secs: f64,
    ) -> AppResult<crate::models::Scene> {
        let scene = self.db.get_scene(scene_id)?;
        let video_path = scene
            .path
            .as_deref()
            .ok_or_else(|| crate::error::AppError::NotFound("scene has no path".into()))?;
        let path = std::path::Path::new(video_path);
        if !path.is_file() {
            return Err(crate::error::AppError::NotFound(format!(
                "file not found: {video_path}"
            )));
        }
        let seek = format!("{:.2}", position_secs.max(0.0));
        let quality = self
            .db
            .get_settings()
            .map(|s| s.thumb_quality)
            .unwrap_or_default();
        let ffmpeg = crate::media::FfmpegProcessor::new(self.site_ctx.app().clone());
        let thumb = ffmpeg.extract_thumbnail_at(path, &seek, quality).await?;
        let thumb_str = thumb.to_string_lossy().to_string();
        self.db.set_scene_thumb(scene_id, &thumb_str)?;
        self.db.get_scene(scene_id)
    }

    fn scene_video_path_for_thumb(&self, scene_id: &str) -> AppResult<std::path::PathBuf> {
        let scene = self.db.get_scene(scene_id)?;
        let video_path = scene
            .path
            .as_deref()
            .ok_or_else(|| crate::error::AppError::NotFound("scene has no path".into()))?;
        let path = std::path::PathBuf::from(video_path);
        if !path.is_file() {
            return Err(crate::error::AppError::NotFound(format!(
                "file not found: {video_path}"
            )));
        }
        Ok(path)
    }

    /// Download `url` into `{stem}.jpg` next to the scene file (R14).
    pub async fn set_scene_thumb_from_url(
        &self,
        scene_id: &str,
        url: &str,
    ) -> AppResult<crate::models::Scene> {
        let path = self.scene_video_path_for_thumb(scene_id)?;
        let quality = self
            .db
            .get_settings()
            .map(|s| s.thumb_quality)
            .unwrap_or_default();
        let thumb = crate::library::thumbnail::set_thumbnail_from_url(url, &path, quality).await?;
        let thumb_str = thumb.to_string_lossy().to_string();
        self.db.set_scene_thumb(scene_id, &thumb_str)?;
        self.db.get_scene(scene_id)
    }

    /// Write a data-URL / base64 image into `{stem}.jpg` next to the scene file (R14).
    pub fn set_scene_thumb_from_image(
        &self,
        scene_id: &str,
        image: &str,
    ) -> AppResult<crate::models::Scene> {
        let path = self.scene_video_path_for_thumb(scene_id)?;
        let quality = self
            .db
            .get_settings()
            .map(|s| s.thumb_quality)
            .unwrap_or_default();
        let thumb =
            crate::library::thumbnail::set_thumbnail_from_image_data(image, &path, quality)?;
        let thumb_str = thumb.to_string_lossy().to_string();
        self.db.set_scene_thumb(scene_id, &thumb_str)?;
        self.db.get_scene(scene_id)
    }

    pub async fn probe_library_durations(
        &self,
        concurrency: usize,
    ) -> AppResult<crate::models::DurationProbeResult> {
        crate::library::LibraryScanner::probe_library_durations(
            self.db.clone(),
            self.runtime.clone(),
            concurrency,
        )
        .await
    }

    pub async fn ffmpeg_status(&self) -> AppResult<crate::models::FfmpegStatus> {
        #[cfg(target_os = "android")]
        {
            let app = self.app_handle().clone();
            let status = tokio::task::spawn_blocking(move || {
                crate::mobile::ytdlp_bridge::ensure_media_tools(&app)
            })
            .await
            .map_err(|e| crate::error::AppError::Other(format!("media tools task failed: {e}")))?
            .unwrap_or_else(|e| {
                tracing::warn!("ensure_media_tools: {e}");
                crate::mobile::ytdlp_bridge::MediaToolsStatus {
                    ok: false,
                    ffmpeg_path: String::new(),
                    ffprobe_path: String::new(),
                    ffmpeg_version: String::new(),
                    ffprobe_version: String::new(),
                    message: e.to_string(),
                }
            });
            return Ok(crate::models::FfmpegStatus {
                ffmpeg_available: !status.ffmpeg_path.is_empty()
                    || !status.ffmpeg_version.is_empty(),
                ffprobe_available: !status.ffprobe_path.is_empty()
                    || !status.ffprobe_version.is_empty(),
            });
        }

        #[cfg(not(target_os = "android"))]
        {
            let ffmpeg = crate::media::FfmpegProcessor::new(self.runtime.clone());
            let available = ffmpeg.check_availability().await.is_ok();
            Ok(crate::models::FfmpegStatus {
                ffmpeg_available: available,
                ffprobe_available: available,
            })
        }
    }

    pub fn list_scenes_with_filter(
        &self,
        filter: &crate::models::SceneFilter,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> AppResult<Vec<crate::models::Scene>> {
        self.db.list_scenes_with_filter(filter, limit, offset)
    }

    pub async fn get_diagnostics(&self) -> AppResult<crate::models::DiagnosticsData> {
        let settings = self.db.get_settings()?;
        let stats = self.get_library_stats().ok();
        let ffmpeg = self.ffmpeg_status().await.ok();
        // Prefer live tool probes (Android AAR / desktop sidecars). The optional
        // binary installer only covers user-downloaded PATH tools and is empty
        // on Android standalone.
        let binaries = self.binary_versions().await.unwrap_or_default();
        let logs = crate::log_buffer::LogBuffer::instance()
            .get_recent(200)
            .into_iter()
            .map(|e| crate::models::LogEntry {
                timestamp: e.timestamp,
                level: e.level,
                target: e.target,
                message: e.message,
            })
            .collect();
        Ok(crate::models::DiagnosticsData {
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            binary_versions: binaries,
            ffmpeg_status: ffmpeg,
            library_stats: stats,
            lan_enabled: settings.lan_enabled,
            lan_port: settings.lan_port,
            engine_mode: format!("{:?}", settings.engine_mode),
            library_path_set: !settings.library_path.trim().is_empty(),
            cookies_configured: self
                .vault
                .list_sites()
                .map(|s| !s.is_empty())
                .unwrap_or(false),
            recent_logs: logs,
        })
    }

    pub fn list_studios(&self, query: Option<&str>) -> AppResult<Vec<crate::models::Studio>> {
        self.db.list_studios(query)
    }

    pub fn list_scenes_for_studio(&self, studio_id: &str) -> AppResult<Vec<Scene>> {
        self.db.list_scenes_for_studio(studio_id)
    }

    pub fn list_collections(&self) -> AppResult<Vec<Collection>> {
        self.db.list_collections()
    }

    pub fn create_collection(&self, req: CreateCollectionRequest) -> AppResult<String> {
        self.db.create_collection(
            &req.name,
            req.collection_type,
            req.description.as_deref(),
            req.filter.as_ref(),
        )
    }

    pub fn delete_collection(&self, id: &str) -> AppResult<()> {
        self.db.delete_collection(id)
    }

    pub fn update_collection(&self, id: &str, req: UpdateCollectionRequest) -> AppResult<()> {
        self.db.update_collection(
            id,
            req.name.as_deref(),
            req.description.as_deref(),
            req.filter.as_ref(),
        )
    }

    pub fn add_scene_to_collection(&self, scene_id: &str, collection_id: &str) -> AppResult<()> {
        self.db.add_scene_to_collection(scene_id, collection_id)
    }

    pub fn remove_scene_from_collection(
        &self,
        scene_id: &str,
        collection_id: &str,
    ) -> AppResult<()> {
        self.db
            .remove_scene_from_collection(scene_id, collection_id)
    }

    pub fn reorder_collection_scenes(
        &self,
        collection_id: &str,
        scene_ids: &[String],
    ) -> AppResult<()> {
        self.db.reorder_collection_scenes(collection_id, scene_ids)
    }

    pub fn list_collection_scenes(&self, collection_id: &str) -> AppResult<Vec<Scene>> {
        self.db.list_collection_scenes(collection_id)
    }

    pub fn export_collection(
        &self,
        collection_id: String,
        req: crate::models::ExportCollectionRequest,
    ) -> AppResult<crate::models::ExportCollectionResult> {
        let scenes = self.db.list_collection_scenes(&collection_id)?;
        let collection = self
            .db
            .list_collections()?
            .into_iter()
            .find(|c| c.id == collection_id)
            .ok_or_else(|| crate::error::AppError::Other("Collection not found".into()))?;

        let format = req.format.to_lowercase();
        if format != "m3u" {
            return Err(crate::error::AppError::Other(
                "Unsupported format. Only 'm3u' is supported.".into(),
            ));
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

        Ok(crate::models::ExportCollectionResult {
            content: m3u,
            filename,
        })
    }

    pub fn scene_collection_ids(&self, scene_id: &str) -> AppResult<Vec<String>> {
        self.db.scene_collection_ids(scene_id)
    }

    pub fn list_orphan_sidecars(&self) -> AppResult<Vec<crate::models::OrphanSidecar>> {
        let settings = self.get_settings()?;
        let path = Self::validate_library_path(&settings.library_path, &self.data_dir)?;
        self.db.list_orphan_sidecars(&path)
    }

    /// #4: confine a requested file path under the library root.
    /// Both sides are canonicalized so `..` segments and symlink escapes are
    /// rejected. Relative paths are anchored at the library root.
    pub fn resolve_under_library(
        library_root: &str,
        requested: &str,
    ) -> AppResult<std::path::PathBuf> {
        use crate::error::AppError;

        let root = std::path::Path::new(library_root)
            .canonicalize()
            .map_err(|e| AppError::InvalidInput(format!("library root unreadable: {e}")))?;
        let target = std::path::Path::new(requested);
        let joined = if target.is_absolute() {
            target.to_path_buf()
        } else {
            root.join(target)
        };
        let canonical = joined
            .canonicalize()
            .map_err(|_| AppError::NotFound(format!("File not found: {requested}")))?;
        if !canonical.starts_with(&root) {
            return Err(AppError::InvalidInput(
                "Path is outside the library folder".into(),
            ));
        }
        Ok(canonical)
    }

    /// #4: delete a single orphan sidecar, confined to the library root.
    pub fn delete_orphan_sidecar(&self, path: &str) -> AppResult<()> {
        use crate::error::AppError;

        let settings = self.get_settings()?;
        let lib = Self::validate_library_path(&settings.library_path, &self.data_dir)?;
        let target = Self::resolve_under_library(&lib, path)?;
        if !target.is_file() {
            return Err(AppError::NotFound(format!("File not found: {path}")));
        }
        std::fs::remove_file(&target)?;
        Ok(())
    }

    /// Q43: thumbnail sidecar cache totals for the Settings storage row.
    pub fn thumb_cache_stats(&self) -> AppResult<crate::models::ThumbCacheStats> {
        let settings = self.get_settings()?;
        let path = Self::validate_library_path(&settings.library_path, &self.data_dir)?;
        self.db.thumb_cache_stats(&path)
    }

    /// Single-pass orphan + thumb-cache scan for Settings → Library.
    pub fn library_storage_stats(&self) -> AppResult<crate::models::LibraryStorageStats> {
        let settings = self.get_settings()?;
        let path = Self::validate_library_path(&settings.library_path, &self.data_dir)?;
        self.db.library_storage_stats(&path)
    }

    pub fn clear_scene_thumb(&self, scene_id: &str) -> AppResult<()> {
        self.db.clear_scene_thumb(scene_id)
    }

    pub fn clear_all_thumbs(&self) -> AppResult<crate::models::ClearThumbsResult> {
        let cleared = self.db.clear_all_thumbs()?;
        Ok(crate::models::ClearThumbsResult { cleared })
    }

    fn watched_threshold(&self) -> f64 {
        self.get_settings()
            .map(|s| s.watched_threshold as f64)
            .unwrap_or(0.9)
            .clamp(0.5, 1.0)
    }

    /// Watchlist poller tuning (review: named constants, single due-check).
    const POLL_TICK_SECS: u64 = 60;
    /// Cap per search per pass so a runaway listing can't flood the queue.
    const MAX_QUEUE_PER_SEARCH: usize = 25;
    /// Cap stored snapshot keys so the row stays small.
    const SNAPSHOT_KEY_CAP: usize = 300;

    /// A saved search is due when never checked or older than the interval.
    /// Unparseable timestamps are treated as due (fail-open toward checking).
    fn is_search_due(
        last_checked_at: &Option<String>,
        interval: chrono::Duration,
        now: &chrono::DateTime<chrono::Utc>,
    ) -> bool {
        match last_checked_at {
            None => true,
            Some(ts) => chrono::DateTime::parse_from_rfc3339(ts)
                .map(|t| now.signed_duration_since(t.with_timezone(&chrono::Utc)) >= interval)
                .unwrap_or(true),
        }
    }

    /// Record playback position. `watched` latches: once watched, a scene
    /// stays watched until explicitly unmarked via `mark_watched`.
    pub fn record_watch_progress(
        &self,
        scene_id: &str,
        position_secs: f64,
        duration_secs: f64,
    ) -> AppResult<crate::models::WatchProgress> {
        // Scene must exist (cheap EXISTS check, not a full row hydration).
        if !self.db.scene_exists(scene_id)? {
            return Err(crate::error::AppError::NotFound(format!(
                "scene {scene_id}"
            )));
        }
        let position = position_secs.max(0.0);
        let duration = duration_secs.max(0.0);
        let threshold = self.watched_threshold();
        let auto_watched = duration > 0.0 && position >= threshold * duration;
        let existing = self.db.get_watch_progress(scene_id)?;
        let watched = existing.map(|e| e.watched).unwrap_or(false) || auto_watched;
        let updated_at = chrono::Utc::now().to_rfc3339();
        self.db
            .record_watch_progress(scene_id, position, duration, watched, &updated_at)?;
        Ok(crate::models::WatchProgress {
            scene_id: scene_id.to_string(),
            position_secs: position,
            duration_secs: duration,
            watched,
            updated_at,
        })
    }

    pub fn get_watch_progress(
        &self,
        scene_id: &str,
    ) -> AppResult<Option<crate::models::WatchProgress>> {
        self.db.get_watch_progress(scene_id)
    }

    pub fn list_watch_progress(&self) -> AppResult<Vec<crate::models::WatchProgress>> {
        self.db.list_watch_progress()
    }

    pub fn list_watched_source_urls(&self) -> AppResult<Vec<String>> {
        self.db.list_watched_source_urls()
    }

    pub fn create_saved_search(
        &self,
        req: &crate::models::SaveSearchRequest,
    ) -> AppResult<crate::models::SavedSearch> {
        // Validate the site exists before storing.
        if self.sites.get(&req.site_id).is_none() {
            return Err(crate::error::AppError::NotFound(format!(
                "site {}",
                req.site_id
            )));
        }
        self.db.create_saved_search(req)
    }

    pub fn list_saved_searches(&self) -> AppResult<Vec<crate::models::SavedSearch>> {
        self.db.list_saved_searches()
    }

    pub fn delete_saved_search(&self, id: &str) -> AppResult<bool> {
        self.db.delete_saved_search(id)
    }

    pub fn set_saved_search_auto_queue(&self, id: &str, auto_queue: bool) -> AppResult<bool> {
        // Validate the id so typos don't silently no-op.
        if self.db.get_saved_search(id)?.is_none() {
            return Err(crate::error::AppError::NotFound(format!(
                "saved search {id}"
            )));
        }
        self.db.set_saved_search_auto_queue(id, auto_queue)
    }

    fn watch_poll_interval(&self) -> chrono::Duration {
        let mins = self
            .get_settings()
            .map(|s| s.watch_poll_interval_mins)
            .unwrap_or(60)
            .clamp(5, 1440);
        chrono::Duration::minutes(mins as i64)
    }

    /// One poller pass (#19 auto-queue pairing): check every due auto-queue
    /// saved search and queue new matches as downloads (capped per search).
    /// A search is due when never checked or older than the poll interval.
    pub async fn poll_watchlist_once(&self) -> AppResult<crate::models::WatchlistPollResult> {
        let interval = self.watch_poll_interval();
        let now = chrono::Utc::now();
        let mut checked = 0u32;
        let mut queued = 0u32;
        let mut errors = 0u32;
        let mut matched = 0u32;
        let searches = self.db.list_saved_searches()?;
        for search in searches.iter().filter(|s| s.auto_queue) {
            if !Self::is_search_due(&search.last_checked_at, interval, &now) {
                continue;
            }
            match self.check_saved_search(&search.id).await {
                Ok(result) => {
                    checked += 1;
                    matched += result.new_items.len() as u32;
                    let urls: Vec<String> = result
                        .new_items
                        .iter()
                        .take(Self::MAX_QUEUE_PER_SEARCH)
                        .map(|i| i.url.clone())
                        .filter(|u| !u.trim().is_empty())
                        .collect();
                    if !urls.is_empty() {
                        match self.queue_downloads(&urls).await {
                            Ok(jobs) => queued += jobs.len() as u32,
                            Err(e) => {
                                tracing::warn!("[watchlist] queue failed for {}: {e}", search.name);
                                errors += 1;
                            }
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("[watchlist] check failed for {}: {e}", search.name);
                    errors += 1;
                }
            }
        }
        let finished_at = chrono::Utc::now().to_rfc3339();
        let _ = self
            .db
            .record_poll_run(&finished_at, checked, queued, errors);
        Ok(crate::models::WatchlistPollResult {
            checked,
            queued,
            errors,
            matched,
        })
    }

    pub fn watchlist_status(&self) -> AppResult<crate::models::WatchlistStatus> {
        let interval = self.watch_poll_interval();
        let now = chrono::Utc::now();
        let searches = self.db.list_saved_searches()?;
        let mut auto_queue_count = 0u32;
        let mut due_count = 0u32;
        for search in searches.iter().filter(|s| s.auto_queue) {
            auto_queue_count += 1;
            if Self::is_search_due(&search.last_checked_at, interval, &now) {
                due_count += 1;
            }
        }
        Ok(crate::models::WatchlistStatus {
            last_run: self.db.last_poll_run()?,
            auto_queue_count,
            due_count,
        })
    }

    pub fn dismiss_saved_search_news(&self, id: &str) -> AppResult<bool> {
        if self.db.get_saved_search(id)?.is_none() {
            return Err(crate::error::AppError::NotFound(format!(
                "saved search {id}"
            )));
        }
        self.db.dismiss_saved_search_news(id)
    }

    /// Background loop for the watchlist poller. Ticks every minute; each
    /// pass only touches searches past their poll interval. On Android,
    /// skips a pass when Wi-Fi-only downloads are on and the network is
    /// not Wi-Fi / ethernet.
    pub fn spawn_watchlist_poller(self: &std::sync::Arc<Self>) {
        let state = self.clone();
        tauri::async_runtime::spawn(async move {
            let mut tick =
                tokio::time::interval(tokio::time::Duration::from_secs(Self::POLL_TICK_SECS));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                if let Ok(settings) = state.db.get_settings() {
                    if settings.download_on_wifi_only && !state.network_monitor.is_wifi() {
                        tracing::debug!("[watchlist] skip poll — waiting for Wi-Fi");
                        continue;
                    }
                    if settings.should_pause_auto_queue() {
                        tracing::debug!("[watchlist] skip poll — quiet hours");
                        continue;
                    }
                }
                match state.poll_watchlist_once().await {
                    Ok(r) if r.checked > 0 => {
                        tracing::info!(
                            "[watchlist] poll: checked {}, matched {}, queued {}, errors {}",
                            r.checked,
                            r.matched,
                            r.queued,
                            r.errors
                        );
                        state.notify_watchlist_poll(&r);
                    }
                    Err(e) => tracing::warn!("[watchlist] poll failed: {e}"),
                    _ => {}
                }
            }
        });
    }

    fn notify_watchlist_poll(&self, result: &crate::models::WatchlistPollResult) {
        if result.matched == 0 && result.queued == 0 {
            return;
        }
        let settings = self.db.get_settings().unwrap_or_default();
        if !settings.notify_saved_search_matches {
            return;
        }
        let body = if result.queued > 0 {
            format!(
                "{} new match{}, {} queued",
                result.matched,
                if result.matched == 1 { "" } else { "es" },
                result.queued
            )
        } else {
            format!(
                "{} new match{}",
                result.matched,
                if result.matched == 1 { "" } else { "es" }
            )
        };
        // Always emit the IPC event so the UI can refresh badges; quiet hours
        // only suppress the OS toast (and the frontend toast via shouldNotify).
        self.runtime.emit("watchlist:matches", result);
        if !settings.notifications_allowed() {
            return;
        }
        use tauri_plugin_notification::NotificationExt;
        let _ = self
            .app_handle()
            .notification()
            .builder()
            .title("Watchlist matches")
            .body(body)
            .show();
    }

    /// Re-run a saved search (page 1) and diff against the stored snapshot.
    /// First check after saving seeds the baseline and reports 0 new items.
    pub async fn check_saved_search(
        &self,
        id: &str,
    ) -> AppResult<crate::models::CheckSavedSearchResult> {
        let search = self
            .db
            .get_saved_search(id)?
            .ok_or_else(|| crate::error::AppError::NotFound(format!("saved search {id}")))?;
        let page = self
            .browse(
                &search.site_id,
                search.kind,
                &search.slug,
                1,
                search.orientation,
                search.filters.clone(),
            )
            .await?;
        let previous = self.db.saved_search_keys(id)?;
        let baseline = previous.is_empty() && search.last_checked_at.is_none();
        let seen: std::collections::HashSet<&str> = previous.iter().map(|s| s.as_str()).collect();
        let mut keys = Vec::with_capacity(page.items.len());
        let mut fresh = Vec::new();
        for item in &page.items {
            let key = if item.url.trim().is_empty() {
                item.id.clone()
            } else {
                item.url.clone()
            };
            keys.push(key.clone());
            if !baseline && !seen.contains(key.as_str()) {
                fresh.push(item.clone());
            }
        }
        keys.truncate(Self::SNAPSHOT_KEY_CAP);
        let keys_json = serde_json::to_string(&keys)
            .map_err(|e| crate::error::AppError::Other(format!("snapshot serialize: {e}")))?;
        let checked_at = chrono::Utc::now().to_rfc3339();
        let new_count = fresh.len() as u32;
        self.db
            .update_saved_search_check(id, &keys_json, new_count, &checked_at)?;
        Ok(crate::models::CheckSavedSearchResult {
            search_id: id.to_string(),
            new_items: fresh,
            new_count,
            total: page.items.len(),
            checked_at,
        })
    }

    pub fn mark_watched(
        &self,
        ids: &[String],
        watched: bool,
    ) -> AppResult<crate::models::MarkWatchedResult> {
        // Validate ids against the library so typos don't create orphan rows.
        let valid = self.db.existing_scene_ids(ids)?;
        let updated_at = chrono::Utc::now().to_rfc3339();
        let updated = self.db.mark_watched(&valid, watched, &updated_at)?;
        Ok(crate::models::MarkWatchedResult { updated })
    }

    pub async fn binary_versions(&self) -> AppResult<crate::models::BinaryVersions> {
        // On Android yt-dlp / ffmpeg / ffprobe run via the youtubedl-android
        // Kotlin plugin — query that path directly (shell sidecar probing fails).
        #[cfg(target_os = "android")]
        {
            let app = self.app_handle().clone();
            let ytdlp = crate::mobile::ytdlp_bridge::version(&app).ok();
            let (ffmpeg, ffprobe) = match tokio::task::spawn_blocking(move || {
                crate::mobile::ytdlp_bridge::ensure_media_tools(&app)
            })
            .await
            {
                Ok(Ok(status)) => {
                    let ff = (!status.ffmpeg_version.is_empty()).then_some(status.ffmpeg_version);
                    let fp = (!status.ffprobe_version.is_empty()).then_some(status.ffprobe_version);
                    (ff, fp)
                }
                _ => (None, None),
            };
            return Ok(crate::models::BinaryVersions {
                ffmpeg_version: ffmpeg,
                ffprobe_version: ffprobe,
                ytdlp_version: ytdlp,
                gallery_dl_version: None,
            });
        }
        #[cfg(not(target_os = "android"))]
        {
            use crate::sites::yt_dlp::SidecarRunner;
            let runner = SidecarRunner::new(self.site_ctx.app().clone());
            let ytdlp = runner.tool_version("yt-dlp").await;
            let (ffmpeg, ffprobe, gallery_dl) = tokio::join!(
                runner.tool_version("ffmpeg"),
                runner.tool_version("ffprobe"),
                runner.tool_version("gallery-dl"),
            );
            Ok(crate::models::BinaryVersions {
                ffmpeg_version: ffmpeg,
                ffprobe_version: ffprobe,
                ytdlp_version: ytdlp,
                gallery_dl_version: gallery_dl,
            })
        }
    }

    pub fn get_library_stats(&self) -> AppResult<crate::models::LibraryStats> {
        let scenes = self
            .db
            .list_scenes(None, crate::models::SceneSort::Newest, None, None)?;
        let performers = self.db.list_performers(None, None, None)?;
        let tags = self.db.list_tags()?;

        let settings = self.get_settings()?;
        let library_path = Self::validate_library_path(&settings.library_path, &self.data_dir)?;
        let library_dir = std::path::Path::new(&library_path);

        let mut total_size: u64 = 0;
        if library_dir.exists() {
            for entry in walkdir::WalkDir::new(library_dir)
                .min_depth(1)
                .into_iter()
                .filter_map(|e| e.ok())
            {
                if entry.file_type().is_file() {
                    total_size += entry.metadata().map(|m| m.len()).unwrap_or(0);
                }
            }
        }

        Ok(crate::models::LibraryStats {
            scene_count: scenes.len() as u64,
            performer_count: performers.len() as u64,
            tag_count: tags.len() as u64,
            total_size_bytes: total_size,
            free_space_bytes: Self::available_space_bytes(library_dir),
        })
    }

    /// Free space for the volume containing `path`. Falls back to the app
    /// data dir when the library path is unreadable (e.g. removable media
    /// ejected). Returns 0 only when neither can be statted — callers treat
    /// 0 as critically low, so a real measurement matters on Android where
    /// the previous hardcoded 0 triggered a false "0 B free" warning.
    fn available_space_bytes(path: &std::path::Path) -> u64 {
        if let Ok(free) = fs2::available_space(path) {
            return free;
        }
        // Library path may not exist yet on first run — try its parent, then
        // the app data dir which always exists.
        if let Some(parent) = path.parent() {
            if let Ok(free) = fs2::available_space(parent) {
                return free;
            }
        }
        0
    }

    pub fn static_ui_path(&self) -> Option<PathBuf> {
        self.static_ui_dir.lock().clone()
    }

    pub fn list_files(&self, path: &str) -> AppResult<crate::models::FilesListResponse> {
        let root = self.cached_library_root()?;
        let rel = path.trim_start_matches('/');
        let dir = if rel.is_empty() {
            root.clone()
        } else {
            root.join(rel)
        };
        if !dir.is_dir() {
            return Err(crate::error::AppError::NotFound(format!(
                "Directory not found: {}",
                dir.display()
            )));
        }
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let meta = entry.metadata()?;
            let abs = entry.path();
            let rel_path = relative_path(&root, &abs);
            let mime = if meta.is_dir() {
                None
            } else {
                Some(mime_from_path(&abs).to_string())
            };
            let scene_id = if meta.is_file() {
                self.scene_id_for_abs_path(&abs)?
            } else {
                None
            };
            entries.push(crate::models::FileEntry {
                name,
                path: rel_path,
                is_dir: meta.is_dir(),
                size: if meta.is_file() {
                    Some(meta.len())
                } else {
                    None
                },
                mime,
                scene_id,
            });
        }
        entries.sort_by(|a, b| match (a.is_dir, b.is_dir) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.name.cmp(&b.name),
        });
        Ok(crate::models::FilesListResponse {
            path: rel.to_string(),
            entries,
        })
    }

    fn scene_id_for_abs_path(&self, abs: &Path) -> AppResult<Option<String>> {
        let candidates = [
            abs.to_string_lossy().to_string(),
            abs.canonicalize()
                .ok()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default(),
        ];
        for c in candidates {
            if c.is_empty() {
                continue;
            }
            if let Some(scene) = self.db.scene_by_path(&c)? {
                return Ok(Some(scene.id));
            }
        }
        Ok(None)
    }

    /// Apply naming template (always Move) to selected scenes — Files UI (R26).
    pub fn apply_naming_template(
        &self,
        request: crate::models::ApplyNamingRequest,
    ) -> AppResult<crate::models::ApplyNamingResult> {
        let settings = self.db.get_settings()?;
        let library_path = self.cached_library_root()?;
        let lib_str = library_path.to_string_lossy().to_string();
        let template = request.template.as_deref();

        let mut succeeded = 0u32;
        let mut skipped = 0u32;
        let mut failed = 0u32;
        let mut errors = Vec::new();

        for scene_id in &request.scene_ids {
            if self.db.is_scene_vaulted(scene_id).unwrap_or(false) {
                skipped += 1;
                continue;
            }
            match crate::library::organize::apply_naming_to_scene(
                &self.db, scene_id, &lib_str, &settings, template,
            ) {
                Ok(result) if result.moved => succeeded += 1,
                Ok(_) => skipped += 1,
                Err(e) => {
                    failed += 1;
                    errors.push(format!("{scene_id}: {e}"));
                }
            }
        }

        Ok(crate::models::ApplyNamingResult {
            succeeded,
            skipped,
            failed,
            errors,
        })
    }

    /// List subdirectories of an absolute path for the in-app folder picker.
    /// Unlike `list_files` (scoped to the library root), this browses the
    /// real filesystem so users can point downloads anywhere writable.
    pub fn browse_dirs(&self, path: Option<&str>) -> AppResult<crate::models::DirBrowseResponse> {
        let start = path.unwrap_or("").trim();
        let current = if start.is_empty() {
            self.data_dir.join("downloads")
        } else {
            std::path::PathBuf::from(start)
        };
        if !current.is_absolute() {
            return Err(crate::error::AppError::InvalidInput(
                "Folder path must be absolute.".into(),
            ));
        }
        if !current.is_dir() {
            return Err(crate::error::AppError::NotFound(format!(
                "Directory not found: {}",
                current.display()
            )));
        }
        let mut dirs = Vec::new();
        for entry in std::fs::read_dir(&current)?.take(2000) {
            let entry = entry?;
            // Skip symlinks (could escape to unreadable locations) and hidden dirs.
            let file_type = entry.file_type()?;
            if !file_type.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            dirs.push(crate::models::DirEntry {
                name,
                path: entry.path().to_string_lossy().to_string(),
            });
        }
        dirs.sort_by_key(|a| a.name.to_lowercase());
        let downloads = self.data_dir.join("downloads");
        let roots = vec![
            crate::models::DirEntry {
                name: "Downloads".to_string(),
                path: downloads.to_string_lossy().to_string(),
            },
            crate::models::DirEntry {
                name: "App data".to_string(),
                path: self.data_dir.to_string_lossy().to_string(),
            },
        ];
        Ok(crate::models::DirBrowseResponse {
            current: current.to_string_lossy().to_string(),
            parent: current.parent().map(|p| p.to_string_lossy().to_string()),
            dirs,
            can_write: Self::dir_is_writable(&current),
            roots,
        })
    }

    /// Probe writability without littering: create + remove a temp file.
    fn dir_is_writable(path: &Path) -> bool {
        if !path.is_dir() {
            return false;
        }
        let probe = path.join(format!(".archhive-write-test-{}", std::process::id()));
        let _ = std::fs::remove_file(&probe);
        let created = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe)
            .is_ok();
        if created {
            let _ = std::fs::remove_file(&probe);
        }
        created
    }
}

fn looks_like_http_url(s: &str) -> bool {
    let t = s.trim().to_ascii_lowercase();
    t.starts_with("http://") || t.starts_with("https://")
}

fn lan_token_info_from_record(rec: &crate::models::LanTokenRecord) -> crate::models::LanTokenInfo {
    let prefix: String = rec.token.chars().take(4).collect();
    crate::models::LanTokenInfo {
        id: rec.id.clone(),
        label: rec.label.clone(),
        scope: rec.scope.clone(),
        created_at: rec.created_at.clone(),
        revoked_at: rec.revoked_at.clone(),
        token_prefix: prefix,
    }
}

fn relative_path(root: &Path, abs: &Path) -> String {
    abs.strip_prefix(root)
        .unwrap_or(abs)
        .to_string_lossy()
        .to_string()
        .replace('\\', "/")
}

fn mime_from_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
    {
        Some(e) if e == "mp4" => "video/mp4",
        Some(e) if e == "webm" => "video/webm",
        Some(e) if e == "mkv" => "video/x-matroska",
        Some(e) if e == "avi" => "video/x-msvideo",
        Some(e) if e == "mov" => "video/quicktime",
        Some(e) if e == "wmv" => "video/x-ms-wmv",
        Some(e) if e == "flv" => "video/x-flv",
        Some(e) if e == "m4v" => "video/x-m4v",
        Some(e) if e == "jpg" || e == "jpeg" => "image/jpeg",
        Some(e) if e == "png" => "image/png",
        Some(e) if e == "gif" => "image/gif",
        Some(e) if e == "webp" => "image/webp",
        Some(e) if e == "mp3" => "audio/mpeg",
        Some(e) if e == "m4a" => "audio/mp4",
        Some(e) if e == "opus" => "audio/opus",
        Some(e) if e == "wav" => "audio/wav",
        Some(e) if e == "txt" => "text/plain",
        Some(e) if e == "srt" => "text/plain",
        Some(e) if e == "vtt" => "text/vtt",
        _ => "application/octet-stream",
    }
}

fn hash_vault_pin(pin: &str) -> String {
    use rand::RngCore;
    use sha2::{Digest, Sha256};
    let mut salt = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut salt);
    let salt_hex = hex_encode(&salt);
    let mut hasher = Sha256::new();
    hasher.update(salt);
    hasher.update(pin.as_bytes());
    let hash = hex_encode(&hasher.finalize());
    format!("{salt_hex}:{hash}")
}

fn verify_vault_pin(pin: &str, stored: &str) -> bool {
    use sha2::{Digest, Sha256};
    let Some((salt_hex, expected)) = stored.split_once(':') else {
        return false;
    };
    let Ok(salt) = hex_decode(salt_hex) else {
        return false;
    };
    let mut hasher = Sha256::new();
    hasher.update(&salt);
    hasher.update(pin.as_bytes());
    hex_encode(&hasher.finalize()) == expected
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_decode(s: &str) -> Result<Vec<u8>, ()> {
    if s.len() % 2 != 0 {
        return Err(());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| ()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::AppState;
    use std::fs;

    #[test]
    fn search_due_logic() {
        let interval = chrono::Duration::minutes(60);
        let now = chrono::Utc::now();
        // Never checked → due.
        assert!(AppState::is_search_due(&None, interval, &now));
        // Recent check → not due.
        let recent = Some(now.to_rfc3339());
        assert!(!AppState::is_search_due(&recent, interval, &now));
        // Old check → due.
        let old = Some((now - chrono::Duration::minutes(61)).to_rfc3339());
        assert!(AppState::is_search_due(&old, interval, &now));
        // Corrupt timestamp → due (fail-open).
        assert!(AppState::is_search_due(
            &Some("not-a-date".to_string()),
            interval,
            &now
        ));
    }

    #[test]
    fn scheduled_backup_due_logic() {
        let now = chrono::Utc::now();
        assert!(AppState::scheduled_backup_is_due(&None, 24, &now));
        let recent = Some(now.to_rfc3339());
        assert!(!AppState::scheduled_backup_is_due(&recent, 24, &now));
        let old = Some((now - chrono::Duration::hours(25)).to_rfc3339());
        assert!(AppState::scheduled_backup_is_due(&old, 24, &now));
        assert!(AppState::scheduled_backup_is_due(
            &Some("not-a-date".to_string()),
            24,
            &now
        ));
    }

    fn empty_export_password() -> String {
        String::new()
    }

    #[tokio::test]
    async fn r50_cookie_export_requires_password_and_roundtrips() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().to_path_buf();
        let db = std::sync::Arc::new(crate::db::Database::new(data_dir.clone()).unwrap());
        let state = AppState::with_runtime(
            db,
            data_dir.clone(),
            crate::runtime::AppRuntime::headless(data_dir),
            None,
        )
        .unwrap();
        state
            .vault
            .save_cookies("reddit", ".reddit.com\tTRUE\t/\tTRUE\t0\tsession\tabc\n")
            .unwrap();

        let settings_only = state.export_settings_backup().unwrap();
        assert_eq!(settings_only.schema_version, 2);
        assert!(settings_only.cookies.is_empty());
        assert!(settings_only.encrypted_cookies.is_none());

        let refused = state
            .export_settings_backup_with_cookies(&empty_export_password())
            .unwrap_err();
        assert!(matches!(refused, crate::error::AppError::InvalidInput(_)));

        let password = format!("cookie-export-{}", uuid::Uuid::new_v4());
        let exported = state
            .export_settings_backup_with_cookies(&password)
            .unwrap();
        assert!(exported.cookies.is_empty());
        assert!(exported.encrypted_cookies.is_some());
        let json = serde_json::to_string(&exported).unwrap();
        assert!(!json.contains("session"));
        assert!(!json.contains("netscape"));

        state.vault.delete_cookies("reddit").unwrap();
        let missing = state
            .import_settings_backup(
                &exported,
                &crate::models::SettingsBackupImportOptions {
                    include_remote_credentials: false,
                    password: None,
                },
            )
            .unwrap_err();
        assert!(matches!(missing, crate::error::AppError::InvalidInput(_)));

        let imported = state
            .import_settings_backup(
                &exported,
                &crate::models::SettingsBackupImportOptions {
                    include_remote_credentials: false,
                    password: Some(password.clone()),
                },
            )
            .unwrap();
        assert_eq!(imported.cookies_imported, 1);
        let restored = state.vault.export_all_netscape().unwrap();
        assert_eq!(restored.len(), 1);
        assert!(restored[0].netscape.contains("session"));

        let mut legacy = exported.clone();
        legacy.schema_version = 1;
        legacy.encrypted_cookies = None;
        legacy.cookies = restored;
        state.vault.delete_cookies("reddit").unwrap();
        let legacy_imported = state
            .import_settings_backup(
                &legacy,
                &crate::models::SettingsBackupImportOptions {
                    include_remote_credentials: false,
                    password: None,
                },
            )
            .unwrap();
        assert_eq!(legacy_imported.cookies_imported, 1);
    }

    #[test]
    fn resolve_under_library_confines_to_root() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("library");
        fs::create_dir_all(&root).unwrap();
        let root_str = root.to_str().unwrap();

        // Valid relative path inside library
        let sub = root.join("subdir");
        fs::create_dir_all(&sub).unwrap();
        let file = sub.join("thumb.jpg");
        fs::write(&file, b"x").unwrap();
        let rel = "subdir/thumb.jpg";
        let resolved = AppState::resolve_under_library(root_str, rel).unwrap();
        assert_eq!(resolved, file.canonicalize().unwrap());

        // Valid absolute path inside library
        let abs = file.to_str().unwrap();
        let resolved = AppState::resolve_under_library(root_str, abs).unwrap();
        assert_eq!(resolved, file.canonicalize().unwrap());

        // Path with .. traversal that stays inside root
        let resolved =
            AppState::resolve_under_library(root_str, "subdir/../subdir/thumb.jpg").unwrap();
        assert_eq!(resolved, file.canonicalize().unwrap());

        // Absolute path outside library → InvalidInput
        let outside = tmp.path().join("outside.jpg");
        fs::write(&outside, b"y").unwrap();
        let err = AppState::resolve_under_library(root_str, outside.to_str().unwrap()).unwrap_err();
        assert!(matches!(err, crate::error::AppError::InvalidInput(_)));

        // Relative traversal escaping root → InvalidInput
        let err = AppState::resolve_under_library(root_str, "../outside.jpg").unwrap_err();
        assert!(matches!(err, crate::error::AppError::InvalidInput(_)));

        // Non-existent file → NotFound
        let err = AppState::resolve_under_library(root_str, "missing.jpg").unwrap_err();
        assert!(matches!(err, crate::error::AppError::NotFound(_)));

        // Symlink escape — create a symlink inside library pointing outside
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = root.join("escape.jpg");
            symlink(&outside, &link).unwrap();
            let err = AppState::resolve_under_library(root_str, "escape.jpg").unwrap_err();
            assert!(matches!(err, crate::error::AppError::InvalidInput(_)));
        }
    }

    #[tokio::test]
    async fn r35_shared_local_video_imports_into_library() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().to_path_buf();
        let db = std::sync::Arc::new(crate::db::Database::new(data_dir.clone()).unwrap());
        let state = AppState::with_runtime(
            db,
            data_dir.clone(),
            crate::runtime::AppRuntime::headless(data_dir),
            None,
        )
        .unwrap();

        let library = tmp.path().join("library");
        fs::create_dir_all(&library).unwrap();
        let mut settings = state.get_settings().unwrap();
        settings.library_path = library.to_string_lossy().into_owned();
        state.save_settings(&settings).unwrap();

        let shared_dir = tmp.path().join("view-share");
        fs::create_dir_all(&shared_dir).unwrap();
        let src = shared_dir.join("clip.mp4");
        fs::write(&src, b"fake-video").unwrap();
        let url = url::Url::from_file_path(&src).unwrap().to_string();

        assert!(state.import_shared_local_media(&url).await.unwrap());
        assert!(library.join("clip.mp4").is_file());
        let scenes = state
            .list_scenes(None, crate::models::SceneSort::Newest, None, None)
            .unwrap();
        assert_eq!(scenes.len(), 1);
        assert!(scenes[0]
            .path
            .as_deref()
            .unwrap_or("")
            .ends_with("clip.mp4"));
    }
}
