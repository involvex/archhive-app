use crate::db::Database;
use crate::error::AppResult;
use crate::library::hashing::{compute_md5, compute_oshash, compute_phash_from_image};
use crate::media::FfmpegProcessor;
use crate::models::ScanProgress;
use crate::runtime::AppRuntime;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Semaphore;

pub mod auto_tag;
pub mod backup;
pub mod duplicates;
pub mod hashing;
pub mod import;
pub mod organize;
pub mod studio_from_url;
pub mod subtitles;
pub mod thumbnail;
pub mod trash;
pub mod watch;

pub struct LibraryScanner;

type ProgressCb = Box<dyn Fn(ScanProgress) + Send>;

impl LibraryScanner {
    pub fn scan(
        db: &Database,
        library_path: &str,
        rules: &[String],
        on_progress: Option<ProgressCb>,
    ) -> AppResult<crate::models::ScanResult> {
        use walkdir::WalkDir;

        let path = Path::new(library_path);
        if !path.exists() {
            std::fs::create_dir_all(path)?;
            return Ok(crate::models::ScanResult {
                added: 0,
                updated: 0,
            });
        }

        // Batch-load all known paths for O(1) lookups instead of per-file SQL queries.
        let mut known_paths = db.all_scene_paths()?;

        let mut added = 0u32;
        let mut updated = 0u32;
        let mut scanned = 0u32;
        let extensions = watch::normalize_extensions(&[]);

        let emit = |scanned: u32, added: u32, updated: u32| {
            if let Some(ref cb) = on_progress {
                cb(ScanProgress {
                    scanned,
                    added,
                    updated,
                });
            }
        };

        for entry in WalkDir::new(path)
            .max_depth(5)
            .follow_links(false)
            .into_iter()
            // Never import media the user has hidden. The vault root carries a
            // `.nomedia` marker, so vaulted files can't be re-added to the
            // library by a rescan even when the library path sits above it.
            .filter_entry(|e| !is_hidden_dir(e.path()))
            .filter_map(|e| e.ok())
        {
            let file_path = entry.path();
            if !file_path.is_file() {
                continue;
            }
            if !watch::extension_allowed(file_path, &extensions) {
                continue;
            }

            scanned += 1;
            let path_str = file_path.to_string_lossy().to_string();

            if known_paths.contains(&path_str) {
                updated += 1;
            } else {
                match Self::import_new_file(db, file_path, rules) {
                    Ok(Some(_)) => {
                        added += 1;
                        known_paths.insert(path_str);
                    }
                    Ok(None) => {
                        updated += 1;
                    }
                    Err(e) => tracing::warn!("scan skip {}: {e}", path_str),
                }
            }

            if scanned.is_multiple_of(10) {
                emit(scanned, added, updated);
            }
        }

        emit(scanned, added, updated);
        Ok(crate::models::ScanResult { added, updated })
    }

    /// Insert a new scene for a file on disk if it is not already known.
    /// Returns `Some(scene_id)` when inserted, `None` when the path already exists.
    pub fn import_new_file(
        db: &Database,
        file_path: &Path,
        rules: &[String],
    ) -> AppResult<Option<String>> {
        use crate::library::auto_tag::apply_filename_rules;

        let path_str = file_path.to_string_lossy().to_string();
        if db.scene_by_path(&path_str)?.is_some() {
            return Ok(None);
        }
        // Also skip if a canonicalized path matches a known row (Windows \\?\).
        if let Ok(canon) = file_path.canonicalize() {
            let canon_str = canon.to_string_lossy().to_string();
            if canon_str != path_str && db.scene_by_path(&canon_str)?.is_some() {
                return Ok(None);
            }
        }

        let title = file_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Unknown")
            .to_string();
        let (performers, tags) = apply_filename_rules(&title, rules);
        let file_size = std::fs::metadata(file_path).ok().map(|m| m.len());
        let id = db.insert_scene(
            &title,
            Some(&path_str),
            None,
            &performers,
            &tags,
            None,
            None,
            None,
            None,
            None,
            file_size,
        )?;
        Ok(Some(id))
    }

    /// Generate JPEG sidecars for library scenes missing thumbs.
    /// Also probes and writes duration for scenes that don't have one.
    /// Caps concurrency to avoid USB thrash.
    pub async fn generate_missing_thumbs(
        db: Arc<Database>,
        runtime: AppRuntime,
        concurrency: usize,
    ) -> AppResult<crate::models::ThumbGenResult> {
        let missing = db.list_scenes_missing_thumbs()?;
        if missing.is_empty() {
            return Ok(crate::models::ThumbGenResult {
                generated: 0,
                errors: 0,
            });
        }

        let limit = concurrency.max(1);
        let sem = Arc::new(Semaphore::new(limit));
        let mut handles = Vec::new();
        let generated = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let errors = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let thumb_quality = db
            .get_settings()
            .map(|s| s.thumb_quality)
            .unwrap_or_default();

        for (scene_id, path_str) in missing {
            let permit = sem
                .clone()
                .acquire_owned()
                .await
                .map_err(|e| crate::error::AppError::Other(format!("thumb semaphore: {e}")))?;
            let db = db.clone();
            let runtime = runtime.clone();
            let generated = generated.clone();
            let errors = errors.clone();
            handles.push(tokio::spawn(async move {
                let _permit = permit;
                let video_path = PathBuf::from(&path_str);
                if !video_path.is_file() {
                    errors.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    return;
                }

                let ffmpeg = FfmpegProcessor::new(runtime);

                // Always re-extract thumbnail (don't rely on potentially stale sidecar).
                match ffmpeg.extract_thumbnail(&video_path, thumb_quality).await {
                    Ok(thumb) => {
                        // Soft-fail storyboard (R15) — hover scrub is optional.
                        let _ = ffmpeg.extract_storyboard(&video_path, 5, 5).await;
                        let thumb_str = thumb.to_string_lossy().to_string();
                        if db.set_scene_thumb(&scene_id, &thumb_str).is_ok() {
                            // Offload blocking hash computations to the blocking thread pool.
                            let phash = {
                                let t = thumb.clone();
                                tokio::task::spawn_blocking(move || {
                                    compute_phash_from_image(&t).ok()
                                })
                                .await
                                .ok()
                                .flatten()
                            };
                            let oshash = {
                                let p = video_path.clone();
                                tokio::task::spawn_blocking(move || compute_oshash(&p).ok())
                                    .await
                                    .ok()
                                    .flatten()
                            };
                            let md5 = {
                                let p = video_path.clone();
                                tokio::task::spawn_blocking(move || compute_md5(&p).ok())
                                    .await
                                    .ok()
                                    .flatten()
                            };
                            let _ = db.update_scene_hashes(
                                &scene_id,
                                phash.as_deref(),
                                oshash.as_deref(),
                                md5.as_deref(),
                                Some(&thumb_str),
                            );
                            generated.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        } else {
                            errors.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                    Err(e) => {
                        tracing::warn!("[thumb] failed for {path_str}: {e}");
                        errors.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                }

                // Probe duration if not already set.
                if let Some(dur) = ffmpeg.probe_duration(&video_path).await {
                    if dur > 0.0 {
                        let _ = db.update_scene_duration(&scene_id, dur as u32);
                    }
                }

                // Probe resolution if not already set.
                if let Some((width, height)) = ffmpeg.probe_resolution(&video_path).await {
                    let _ = db.update_scene_resolution(&scene_id, width, height);
                }
            }));
        }

        for h in handles {
            let _ = h.await;
        }

        // R15 backfill: scenes that already have thumbs still need storyboards.
        let missing_boards = db.list_scenes_missing_storyboards().unwrap_or_default();
        let mut board_handles = Vec::new();
        for (scene_id, path_str) in missing_boards {
            let permit = match sem.clone().acquire_owned().await {
                Ok(p) => p,
                Err(_) => break,
            };
            let runtime = runtime.clone();
            board_handles.push(tokio::spawn(async move {
                let _permit = permit;
                let video_path = PathBuf::from(&path_str);
                if !video_path.is_file() {
                    return;
                }
                let ffmpeg = FfmpegProcessor::new(runtime);
                let _ = ffmpeg.extract_storyboard(&video_path, 5, 5).await;
                let _ = scene_id; // keep id for future progress reporting
            }));
        }
        for h in board_handles {
            let _ = h.await;
        }

        Ok(crate::models::ThumbGenResult {
            generated: generated.load(std::sync::atomic::Ordering::Relaxed),
            errors: errors.load(std::sync::atomic::Ordering::Relaxed),
        })
    }

    /// Probe durations for all scenes that don't have one set.
    /// Also backfills missing resolutions. Returns the count of durations
    /// successfully probed.
    pub async fn probe_library_durations(
        db: Arc<Database>,
        runtime: AppRuntime,
        concurrency: usize,
    ) -> AppResult<crate::models::DurationProbeResult> {
        let mut missing = db.list_scenes_missing_durations()?;
        // Union in scenes missing resolution so one probe pass backfills both.
        for (id, path) in db.list_scenes_missing_resolution()? {
            if !missing.iter().any(|(mid, _)| mid == &id) {
                missing.push((id, path));
            }
        }
        if missing.is_empty() {
            return Ok(crate::models::DurationProbeResult {
                probed: 0,
                errors: 0,
            });
        }

        let limit = concurrency.max(1);
        let sem = Arc::new(Semaphore::new(limit));
        let mut handles = Vec::new();
        let probed = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let errors = Arc::new(std::sync::atomic::AtomicU32::new(0));

        for (scene_id, path_str) in missing {
            let permit = sem
                .clone()
                .acquire_owned()
                .await
                .map_err(|e| crate::error::AppError::Other(format!("probe semaphore: {e}")))?;
            let db = db.clone();
            let runtime = runtime.clone();
            let probed = probed.clone();
            let errors = errors.clone();
            handles.push(tokio::spawn(async move {
                let _permit = permit;
                let video_path = PathBuf::from(&path_str);
                if !video_path.is_file() {
                    errors.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    return;
                }

                let ffmpeg = FfmpegProcessor::new(runtime);
                if let Some((width, height)) = ffmpeg.probe_resolution(&video_path).await {
                    let _ = db.update_scene_resolution(&scene_id, width, height);
                }
                match ffmpeg.probe_duration(&video_path).await {
                    Some(dur)
                        if dur > 0.0 && db.update_scene_duration(&scene_id, dur as u32).is_ok() =>
                    {
                        probed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                    _ => {
                        errors.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            }));
        }

        for h in handles {
            let _ = h.await;
        }
        Ok(crate::models::DurationProbeResult {
            probed: probed.load(std::sync::atomic::Ordering::Relaxed),
            errors: errors.load(std::sync::atomic::Ordering::Relaxed),
        })
    }

    pub async fn post_process_file(
        db: &Database,
        runtime: AppRuntime,
        scene_id: &str,
        video_path: &Path,
    ) -> AppResult<(Option<String>, Option<String>, Option<String>)> {
        let ffmpeg = FfmpegProcessor::new(runtime.clone());
        let thumb_quality = db
            .get_settings()
            .map(|s| s.thumb_quality)
            .unwrap_or_default();
        let thumb = ffmpeg
            .extract_thumbnail(video_path, thumb_quality)
            .await
            .ok();
        let remuxed = if video_path.extension().and_then(|e| e.to_str()) == Some("mp4") {
            ffmpeg.remux_faststart(video_path).await.ok()
        } else {
            None
        };

        let final_path: &Path = remuxed.as_deref().unwrap_or(video_path);
        // Soft-fail storyboard beside the *final* path (after remux) so
        // scene_storyboard / sceneStoryboardUrl resolve the same sidecar.
        let _ = ffmpeg.extract_storyboard(final_path, 5, 5).await;

        // Offload blocking hash computations to the blocking thread pool.
        let oshash = {
            let path = final_path.to_path_buf();
            tokio::task::spawn_blocking(move || compute_oshash(&path).ok())
                .await
                .ok()
                .flatten()
        };
        let md5 = {
            let path = final_path.to_path_buf();
            tokio::task::spawn_blocking(move || compute_md5(&path).ok())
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

        let thumb_str = thumb.as_ref().map(|p| p.to_string_lossy().to_string());
        let path_str = final_path.to_string_lossy().to_string();

        db.update_scene_path(scene_id, &path_str, thumb_str.as_deref())?;
        db.update_scene_hashes(
            scene_id,
            phash.as_deref(),
            oshash.as_deref(),
            md5.as_deref(),
            thumb_str.as_deref(),
        )?;

        Ok((phash, oshash, thumb_str))
    }

    /// (Re)compute MD5 + OSHASH for every library file missing them, without
    /// touching thumbnails. One-shot repair for libraries hashed before the
    /// fingerprint fix (old rows stored SHA-256 as `oshash`, since purged).
    /// Caps concurrency to avoid storage thrash; MD5 streams the file.
    pub async fn rehash_library_hashes(
        db: Arc<Database>,
        concurrency: usize,
    ) -> AppResult<crate::models::RehashResult> {
        use tokio::sync::Semaphore;

        let missing = db.list_scenes_missing_hashes()?;
        if missing.is_empty() {
            return Ok(crate::models::RehashResult {
                rehashed: 0,
                errors: 0,
            });
        }

        let limit = concurrency.max(1);
        let sem = Arc::new(Semaphore::new(limit));
        let mut handles = Vec::new();
        let rehashed = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let errors = Arc::new(std::sync::atomic::AtomicU32::new(0));

        for (scene_id, path_str) in missing {
            let permit = sem
                .clone()
                .acquire_owned()
                .await
                .map_err(|e| crate::error::AppError::Other(format!("rehash semaphore: {e}")))?;
            let db = db.clone();
            let rehashed = rehashed.clone();
            let errors = errors.clone();
            handles.push(tokio::spawn(async move {
                let _permit = permit;
                let video_path = PathBuf::from(&path_str);
                if !video_path.is_file() {
                    errors.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    return;
                }
                let (md5, oshash) = {
                    let p = video_path.clone();
                    tokio::task::spawn_blocking(move || {
                        (compute_md5(&p).ok(), compute_oshash(&p).ok())
                    })
                    .await
                    .ok()
                    .unwrap_or((None, None))
                };
                // Refresh the phash from the stored thumb sidecar when present
                // (cheap, keeps duplicate detection in sync); otherwise keep
                // whatever is stored via COALESCE.
                let phash = db
                    .get_scene(&scene_id)
                    .ok()
                    .and_then(|s| s.thumb)
                    .filter(|t| Path::new(t).is_file())
                    .and_then(|t| compute_phash_from_image(Path::new(&t)).ok());
                match db.update_scene_hashes(
                    &scene_id,
                    phash.as_deref(),
                    oshash.as_deref(),
                    md5.as_deref(),
                    None,
                ) {
                    Ok(_) => {
                        if md5.is_some() || oshash.is_some() {
                            rehashed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        } else {
                            errors.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                    Err(e) => {
                        tracing::warn!("[rehash] failed for {path_str}: {e}");
                        errors.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            }));
        }

        for h in handles {
            let _ = h.await;
        }
        Ok(crate::models::RehashResult {
            rehashed: rehashed.load(std::sync::atomic::Ordering::Relaxed),
            errors: errors.load(std::sync::atomic::Ordering::Relaxed),
        })
    }
}

/// A directory the library refuses to index: hidden (dot-prefixed) folders and
/// anything carrying a `.nomedia` marker. The media vault writes that marker,
/// so vaulted files never come back through a rescan.
pub fn is_hidden_dir(path: &Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    let hidden_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.starts_with('.'))
        .unwrap_or(false);
    hidden_name || path.join(".nomedia").exists()
}
