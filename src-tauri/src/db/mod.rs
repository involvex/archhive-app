mod migrate;
mod migrations;

pub use migrate::{
    integrity_check, migration_status, migrations, run_migrations, MigrationReport,
    MigrationStatus, CURRENT_MIGRATION_ID,
};

use crate::error::{AppError, AppResult};
use crate::models::{
    AppSettings, Collection, CollectionType, DownloadJob, DownloadStatus, DuplicateGroup,
    Performer, Scene, SceneFilter, Tag, VaultScene,
};
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const DOWNLOAD_JOB_SELECT: &str =
    "id, url, adapter, status, progress, output_path, error, title, created_at, retry_count, last_retry_at, sort_order, start_after";

/// True when a pending job may be claimed: no deferral, or the stored
/// RFC3339 instant is at or before `now`. Unparseable values are treated as
/// due so a corrupt row cannot stall the queue.
pub(crate) fn download_start_after_due(start_after: Option<&str>, now: DateTime<Utc>) -> bool {
    match start_after.map(str::trim).filter(|s| !s.is_empty()) {
        None => true,
        Some(raw) => match DateTime::parse_from_rfc3339(raw) {
            Ok(dt) => dt.with_timezone(&Utc) <= now,
            Err(_) => true,
        },
    }
}

/// Parse and normalize a start-after timestamp to UTC RFC3339 seconds.
pub(crate) fn normalize_start_after(raw: &str) -> AppResult<String> {
    let parsed = DateTime::parse_from_rfc3339(raw.trim())
        .map_err(|_| AppError::InvalidInput("start_after must be an RFC3339 timestamp".into()))?;
    Ok(parsed
        .with_timezone(&Utc)
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

/// URL-safe studio id derived from the display name (stable across list/detail).
fn studio_slug(name: &str) -> String {
    let slug: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else if c.is_whitespace() || c == '-' || c == '_' {
                '-'
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if slug.is_empty() {
        format!("studio-{}", name.len())
    } else {
        slug
    }
}

/// Canonical cup sizes stored in `performers.cup_size` (mirrors V1 `CupId`).
const VALID_CUP_SIZES: &[&str] = &[
    "A",
    "B",
    "C",
    "D",
    "DD",
    "F",
    "G",
    "H+",
    "big-tits",
    "huge-tits",
];

/// Canonical hair colors stored in `performers.hair_color` (mirrors V1 `HairId` minus `any`).
const VALID_HAIR_COLORS: &[&str] = &["blonde", "brunette", "black", "red", "auburn"];

fn normalize_cup_size(raw: Option<&str>) -> AppResult<Option<String>> {
    match raw.map(str::trim) {
        None | Some("") => Ok(None),
        Some(v) => {
            let upper = v.to_ascii_uppercase();
            // Accept "DD/E", "E" as aliases for "DD" (V1 label is "DD / E").
            let canonical = match upper.as_str() {
                "DD/E" | "E" | "DD" => "DD",
                "H+" | "H" => "H+",
                "BIG TITS" | "BIG-TITS" | "BIGTITS" => "big-tits",
                "HUGE TITS" | "HUGE-TITS" | "HUGETITS" => "huge-tits",
                _ => upper.as_str(),
            };
            // Re-borrow as owned for the allowlist check.
            let owned = canonical.to_string();
            let check = if owned == "big-tits" || owned == "huge-tits" {
                owned.as_str()
            } else {
                // Single-letter sizes stay uppercase; H+ handled above.
                owned.as_str()
            };
            if VALID_CUP_SIZES.contains(&check) {
                Ok(Some(check.to_string()))
            } else {
                Err(AppError::InvalidInput(format!(
                    "invalid cup_size '{v}' (expected one of A,B,C,D,DD,F,G,H+,big-tits,huge-tits)"
                )))
            }
        }
    }
}

fn normalize_hair_color(raw: Option<&str>) -> AppResult<Option<String>> {
    match raw.map(str::trim) {
        None | Some("") => Ok(None),
        Some(v) => {
            let lower = v.to_ascii_lowercase();
            if VALID_HAIR_COLORS.contains(&lower.as_str()) {
                Ok(Some(lower))
            } else {
                Err(AppError::InvalidInput(format!(
                    "invalid hair_color '{v}' (expected one of blonde,brunette,black,red,auburn)"
                )))
            }
        }
    }
}

type SceneRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<u32>,
    Option<String>,
    Option<i64>,
    Option<u32>,
    Option<u32>,
    Option<u8>,
);

pub struct Database {
    conn: Arc<Mutex<Connection>>,
    db_path: PathBuf,
}

impl Database {
    pub fn new(data_dir: PathBuf) -> AppResult<Self> {
        std::fs::create_dir_all(&data_dir)?;
        let db_path = data_dir.join("archhive.db");
        let conn = Connection::open(&db_path)?;
        run_migrations(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path,
        })
    }

    pub fn connection(&self) -> Arc<Mutex<Connection>> {
        self.conn.clone()
    }

    pub fn db_path(&self) -> PathBuf {
        self.db_path.clone()
    }

    pub fn count_scenes(&self) -> AppResult<u32> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM scenes", [], |row| row.get(0))?;
        Ok(count.max(0) as u32)
    }

    pub fn get_settings(&self) -> AppResult<AppSettings> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = 'settings'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        match raw {
            Some(json) => serde_json::from_str(&json)
                .map_err(|e| AppError::Other(format!("settings parse: {e}"))),
            None => Ok(AppSettings::default()),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let json = serde_json::to_string(settings)
            .map_err(|e| AppError::Other(format!("settings serialize: {e}")))?;
        conn.execute(
            "INSERT INTO app_settings (key, value) VALUES ('settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![json],
        )?;
        Ok(())
    }

    pub fn browse_cache_key(
        site_id: &str,
        kind: &str,
        slug: &str,
        page: u32,
        orientation: Option<&str>,
    ) -> String {
        format!(
            "{}|{}|{}|{}|{}",
            site_id,
            kind,
            slug,
            page,
            orientation.unwrap_or("")
        )
    }

    pub fn put_browse_cache(
        &self,
        site_id: &str,
        kind: &str,
        slug: &str,
        page: u32,
        orientation: Option<&str>,
        page_payload: &crate::models::BrowsePage,
        ttl_secs: i64,
    ) -> AppResult<()> {
        let mut to_store = page_payload.clone();
        to_store.from_cache = false;
        to_store.cache_age_secs = None;
        let payload = serde_json::to_string(&to_store)
            .map_err(|e| AppError::Other(format!("browse cache serialize: {e}")))?;
        let key = Self::browse_cache_key(site_id, kind, slug, page, orientation);
        let fetched_at = Utc::now().to_rfc3339();
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "INSERT INTO browse_cache (cache_key, site_id, kind, slug, page, orientation, payload, fetched_at, ttl_secs)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(cache_key) DO UPDATE SET
               payload = excluded.payload,
               fetched_at = excluded.fetched_at,
               ttl_secs = excluded.ttl_secs,
               orientation = excluded.orientation",
            params![
                key,
                site_id,
                kind,
                slug,
                page as i64,
                orientation,
                payload,
                fetched_at,
                ttl_secs,
            ],
        )?;
        // Prune rows older than 7 days
        let _ = conn.execute(
            "DELETE FROM browse_cache WHERE fetched_at < datetime('now', '-7 days')",
            [],
        );
        Ok(())
    }

    /// Load a cached browse page. When `allow_stale` is true, return past TTL with age set.
    pub fn get_browse_cache(
        &self,
        site_id: &str,
        kind: &str,
        slug: &str,
        page: u32,
        orientation: Option<&str>,
        allow_stale: bool,
    ) -> AppResult<Option<crate::models::BrowsePage>> {
        let key = Self::browse_cache_key(site_id, kind, slug, page, orientation);
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let row: Option<(String, String, i64)> = conn
            .query_row(
                "SELECT payload, fetched_at, ttl_secs FROM browse_cache WHERE cache_key = ?1",
                params![key],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((payload, fetched_at, ttl_secs)) = row else {
            return Ok(None);
        };
        let fetched = chrono::DateTime::parse_from_rfc3339(&fetched_at)
            .map(|d| d.with_timezone(&Utc))
            .ok();
        let age_secs = match fetched {
            Some(dt) => (Utc::now() - dt).num_seconds().max(0) as u64,
            None => u64::MAX, // unparseable → treat as stale
        };
        let fresh = age_secs <= ttl_secs.max(0) as u64;
        if !fresh && !allow_stale {
            return Ok(None);
        }
        let mut page: crate::models::BrowsePage = serde_json::from_str(&payload)
            .map_err(|e| AppError::Other(format!("browse cache parse: {e}")))?;
        page.from_cache = true;
        page.cache_age_secs = Some(age_secs);
        Ok(Some(page))
    }

    pub fn insert_download_job(
        &self,
        url: &str,
        adapter: &str,
        title: Option<&str>,
        metadata: Option<&str>,
        initial_status: Option<DownloadStatus>,
    ) -> AppResult<DownloadJob> {
        let initial_status = initial_status.unwrap_or(DownloadStatus::Pending);
        let is_waiting_for_wifi = initial_status == DownloadStatus::WaitingForWifi;
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let sort_order: i64 = conn.query_row(
            "SELECT COALESCE(MAX(sort_order), 0) + 1 FROM download_jobs",
            [],
            |row| row.get(0),
        )?;
        let job = DownloadJob {
            id: Uuid::new_v4().to_string(),
            url: url.to_string(),
            adapter: adapter.to_string(),
            status: initial_status,
            progress: 0.0,
            output_path: None,
            error: if is_waiting_for_wifi {
                Some("Waiting for Wi-Fi connection".to_string())
            } else {
                None
            },
            title: title.map(|s| s.to_string()),
            created_at: Utc::now().to_rfc3339(),
            retry_count: 0,
            last_retry_at: None,
            sort_order,
            start_after: None,
            queue_position: None,
        };
        conn.execute(
            "INSERT INTO download_jobs (id, url, adapter, status, progress, output_path, error, title, metadata, created_at, retry_count, last_retry_at, sort_order)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                job.id,
                job.url,
                job.adapter,
                format!("{:?}", job.status).to_lowercase(),
                job.progress,
                job.output_path,
                job.error,
                job.title,
                metadata,
                job.created_at,
                job.retry_count,
                job.last_retry_at,
                job.sort_order,
            ],
        )?;
        Ok(job)
    }

    pub fn update_download_job(&self, job: &DownloadJob) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let status = format!("{:?}", job.status).to_lowercase();
        conn.execute(
            "UPDATE download_jobs SET status = ?2, progress = ?3, output_path = ?4, error = ?5, title = ?6, retry_count = ?7, last_retry_at = ?8
             WHERE id = ?1",
            params![
                job.id,
                status,
                job.progress,
                job.output_path,
                job.error,
                job.title,
                job.retry_count,
                job.last_retry_at,
            ],
        )?;
        Ok(())
    }

    pub fn store_download_job_metadata(
        &self,
        job_id: &str,
        performers: &[String],
        tags: &[String],
        thumbnail_url: Option<&str>,
        duration: Option<u32>,
        channel: Option<&str>,
        referer: Option<&str>,
        tool: &crate::models::DownloadTool,
        audio_url: Option<&str>,
        max_duration_secs: Option<u32>,
    ) -> AppResult<()> {
        let metadata = serde_json::json!({
            "performers": performers,
            "tags": tags,
            "thumbnail_url": thumbnail_url,
            "duration": duration,
            "channel": channel,
            "referer": referer,
            "tool": serde_json::to_value(tool).unwrap_or(serde_json::Value::Null),
            "audio_url": audio_url,
            "max_duration_secs": max_duration_secs,
        });
        let json = serde_json::to_string(&metadata)
            .map_err(|e| AppError::Other(format!("metadata serialize: {e}")))?;
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "UPDATE download_jobs SET metadata = ?2 WHERE id = ?1",
            params![job_id, json],
        )?;
        Ok(())
    }

    #[allow(clippy::type_complexity)]
    pub fn get_download_job_metadata(
        &self,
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
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let metadata: Option<String> = conn
            .query_row(
                "SELECT metadata FROM download_jobs WHERE id = ?1",
                params![job_id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        match metadata {
            Some(json) => {
                let v: serde_json::Value = serde_json::from_str(&json)
                    .map_err(|e| AppError::Other(format!("metadata parse: {e}")))?;
                let performers = v
                    .get("performers")
                    .and_then(|p| p.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                let tags = v
                    .get("tags")
                    .and_then(|t| t.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                let thumbnail_url = v
                    .get("thumbnail_url")
                    .and_then(|t| t.as_str())
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let duration = v.get("duration").and_then(|d| d.as_u64()).map(|d| d as u32);
                let channel = v
                    .get("channel")
                    .and_then(|c| c.as_str())
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                // Absent in rows written before referer/tool persistence.
                let referer = v
                    .get("referer")
                    .and_then(|r| r.as_str())
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let tool = v.get("tool").and_then(|t| {
                    serde_json::from_value::<crate::models::DownloadTool>(t.clone()).ok()
                });
                let audio_url = v
                    .get("audio_url")
                    .and_then(|a| a.as_str())
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let max_duration_secs = v
                    .get("max_duration_secs")
                    .and_then(|d| d.as_u64())
                    .map(|d| d as u32);
                Ok((
                    performers,
                    tags,
                    thumbnail_url,
                    duration,
                    channel,
                    referer,
                    tool,
                    audio_url,
                    max_duration_secs,
                ))
            }
            None => Ok((vec![], vec![], None, None, None, None, None, None, None)),
        }
    }

    pub fn list_download_jobs(&self) -> AppResult<Vec<DownloadJob>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {DOWNLOAD_JOB_SELECT}
             FROM download_jobs
             ORDER BY
               CASE
                 WHEN status IN ('pending', 'waitingforwifi') THEN 0
                 WHEN status = 'active' THEN 1
                 WHEN status = 'paused' THEN 2
                 ELSE 3
               END,
               CASE
                 WHEN status IN ('pending', 'waitingforwifi', 'active', 'paused') THEN sort_order
                 ELSE 0
               END ASC,
               created_at DESC
             LIMIT 100"
        ))?;
        let rows = stmt.query_map([], map_download_job_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    pub fn delete_download_job(&self, id: &str) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute("DELETE FROM download_jobs WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn get_download_job(&self, id: &str) -> AppResult<Option<DownloadJob>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.query_row(
            &format!("SELECT {DOWNLOAD_JOB_SELECT} FROM download_jobs WHERE id = ?1"),
            params![id],
            map_download_job_row,
        )
        .optional()
        .map_err(AppError::from)
    }

    /// Set or clear the deferred start time on a queued job.
    pub fn set_download_start_after(
        &self,
        id: &str,
        start_after: Option<&str>,
    ) -> AppResult<DownloadJob> {
        let Some(mut job) = self.get_download_job(id)? else {
            return Err(AppError::NotFound(id.to_string()));
        };
        if !matches!(
            job.status,
            DownloadStatus::Pending | DownloadStatus::WaitingForWifi
        ) {
            return Err(AppError::InvalidInput(
                "start time can only be set on queued downloads".into(),
            ));
        }
        let normalized = match start_after.map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(raw) => Some(normalize_start_after(raw)?),
        };
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "UPDATE download_jobs SET start_after = ?2 WHERE id = ?1",
            params![id, normalized],
        )?;
        job.start_after = normalized;
        Ok(job)
    }

    /// Atomically claim the next due pending job (lowest `sort_order`) by
    /// marking it active. Jobs whose `start_after` is still in the future are
    /// skipped so they do not block later due jobs. Returns `None` when no
    /// due pending job exists.
    pub fn claim_next_pending_download(&self) -> AppResult<Option<DownloadJob>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let tx = conn
            .unchecked_transaction()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let now = Utc::now();
        let candidates: Vec<(String, Option<String>)> = {
            let mut stmt = tx.prepare(
                "SELECT id, start_after FROM download_jobs
                 WHERE status = 'pending'
                 ORDER BY sort_order ASC, created_at ASC, id ASC",
            )?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let next_id = candidates.into_iter().find_map(|(id, start_after)| {
            if download_start_after_due(start_after.as_deref(), now) {
                Some(id)
            } else {
                None
            }
        });
        let Some(id) = next_id else {
            tx.commit().map_err(|e| AppError::Other(e.to_string()))?;
            return Ok(None);
        };
        let changed = tx.execute(
            "UPDATE download_jobs SET status = 'active', error = NULL
             WHERE id = ?1 AND status = 'pending'",
            params![id],
        )?;
        if changed != 1 {
            tx.commit().map_err(|e| AppError::Other(e.to_string()))?;
            return Ok(None);
        }
        let job = tx.query_row(
            &format!("SELECT {DOWNLOAD_JOB_SELECT} FROM download_jobs WHERE id = ?1"),
            params![id],
            map_download_job_row,
        )?;
        tx.commit().map_err(|e| AppError::Other(e.to_string()))?;
        Ok(Some(job))
    }

    /// Persist a new order for pending / waiting-for-Wi-Fi jobs. `job_ids`
    /// must list every reorderable job exactly once (front of queue first).
    pub fn reorder_download_jobs(&self, job_ids: &[String]) -> AppResult<()> {
        if job_ids.is_empty() {
            return Ok(());
        }
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let tx = conn
            .unchecked_transaction()
            .map_err(|e| AppError::Other(e.to_string()))?;

        let mut expected: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT id FROM download_jobs
                 WHERE status IN ('pending', 'waitingforwifi')
                 ORDER BY sort_order ASC, created_at ASC, id ASC",
            )?;
            let rows = stmt.query_map([], |row| row.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        expected.sort();
        let mut provided = job_ids.to_vec();
        provided.sort();
        if provided != expected {
            return Err(AppError::InvalidInput(
                "reorder must include every pending and waiting-for-Wi-Fi job exactly once".into(),
            ));
        }

        for (idx, id) in job_ids.iter().enumerate() {
            tx.execute(
                "UPDATE download_jobs SET sort_order = ?1 WHERE id = ?2",
                params![(idx as i64) + 1, id],
            )?;
        }
        tx.commit().map_err(|e| AppError::Other(e.to_string()))?;
        Ok(())
    }

    pub fn upsert_performer(&self, name: &str) -> AppResult<String> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        Self::upsert_performer_with_conn(&conn, name)
    }

    fn upsert_performer_with_conn(conn: &Connection, name: &str) -> AppResult<String> {
        let existing: Option<String> = conn
            .query_row(
                "SELECT id FROM performers WHERE name = ?1",
                params![name],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            return Ok(id);
        }
        let id = Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO performers (id, name) VALUES (?1, ?2)",
            params![id, name],
        )?;
        Ok(id)
    }

    pub fn update_performer_image(&self, id: &str, image: Option<&str>) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "UPDATE performers SET image = ?2 WHERE id = ?1",
            params![id, image],
        )?;
        Ok(())
    }

    #[allow(dead_code)]
    pub fn upsert_tag(&self, name: &str) -> AppResult<String> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        Self::upsert_tag_with_conn(&conn, name)
    }

    fn upsert_tag_with_conn(conn: &Connection, name: &str) -> AppResult<String> {
        let existing: Option<String> = conn
            .query_row(
                "SELECT id FROM tags WHERE name = ?1",
                params![name],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            return Ok(id);
        }
        let id = Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO tags (id, name) VALUES (?1, ?2)",
            params![id, name],
        )?;
        Ok(id)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn insert_scene(
        &self,
        title: &str,
        path: Option<&str>,
        source_url: Option<&str>,
        performers: &[String],
        tags: &[String],
        thumb: Option<&str>,
        phash: Option<&str>,
        oshash: Option<&str>,
        duration: Option<u32>,
        channel: Option<&str>,
        file_size: Option<u64>,
    ) -> AppResult<String> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        // Prefer an explicit studio_name later; until then mirror channel so the
        // virtual Studios browser has something to group on.
        let studio_name = channel.filter(|c| !c.trim().is_empty());
        conn.execute(
            "INSERT INTO scenes (id, title, path, source_url, thumb, phash, oshash, duration, channel, studio_name, file_size, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![id, title, path, source_url, thumb, phash, oshash, duration, channel, studio_name, file_size.map(|v| v as i64), now],
        )?;
        for p in performers {
            let pid = Self::upsert_performer_with_conn(&conn, p)?;
            conn.execute(
                "INSERT OR IGNORE INTO scene_performers (scene_id, performer_id) VALUES (?1, ?2)",
                params![id, pid],
            )?;
        }
        for t in tags {
            let tid = Self::upsert_tag_with_conn(&conn, t)?;
            conn.execute(
                "INSERT OR IGNORE INTO scene_tags (scene_id, tag_id) VALUES (?1, ?2)",
                params![id, tid],
            )?;
        }
        Ok(id)
    }

    pub fn replace_scene_performers(&self, scene_id: &str, performers: &[String]) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "DELETE FROM scene_performers WHERE scene_id = ?1",
            params![scene_id],
        )?;
        for p in performers {
            let pid = Self::upsert_performer_with_conn(&conn, p)?;
            conn.execute(
                "INSERT OR IGNORE INTO scene_performers (scene_id, performer_id) VALUES (?1, ?2)",
                params![scene_id, pid],
            )?;
        }
        Ok(())
    }

    pub fn replace_scene_tags(&self, scene_id: &str, tags: &[String]) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "DELETE FROM scene_tags WHERE scene_id = ?1",
            params![scene_id],
        )?;
        for t in tags {
            let tid = Self::upsert_tag_with_conn(&conn, t)?;
            conn.execute(
                "INSERT OR IGNORE INTO scene_tags (scene_id, tag_id) VALUES (?1, ?2)",
                params![scene_id, tid],
            )?;
        }
        Ok(())
    }

    pub fn update_scene_path(&self, id: &str, path: &str, thumb: Option<&str>) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "UPDATE scenes SET path = ?2, thumb = COALESCE(?3, thumb) WHERE id = ?1",
            params![id, path, thumb],
        )?;
        Ok(())
    }

    pub fn update_scene_hashes(
        &self,
        id: &str,
        phash: Option<&str>,
        oshash: Option<&str>,
        md5: Option<&str>,
        thumb: Option<&str>,
    ) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "UPDATE scenes SET phash = COALESCE(?2, phash), oshash = COALESCE(?3, oshash), md5 = COALESCE(?4, md5), thumb = COALESCE(?5, thumb) WHERE id = ?1",
            params![id, phash, oshash, md5, thumb],
        )?;
        Ok(())
    }

    pub fn update_scene_duration(&self, id: &str, duration_secs: u32) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "UPDATE scenes SET duration = ?2 WHERE id = ?1 AND (duration IS NULL OR duration = 0)",
            params![id, duration_secs],
        )?;
        Ok(())
    }

    pub fn update_scene_resolution(&self, id: &str, width: u32, height: u32) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "UPDATE scenes SET width = ?2, height = ?3 WHERE id = ?1 AND (width IS NULL OR width = 0 OR height IS NULL OR height = 0)",
            params![id, width, height],
        )?;
        Ok(())
    }

    /// Force-set width/height after a transcode (fill-only `update_scene_resolution` skips).
    pub fn set_scene_resolution(&self, id: &str, width: u32, height: u32) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "UPDATE scenes SET width = ?2, height = ?3 WHERE id = ?1",
            params![id, width, height],
        )?;
        Ok(())
    }

    /// Force-set duration after a transcode (fill-only `update_scene_duration` skips).
    pub fn set_scene_duration(&self, id: &str, duration_secs: u32) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "UPDATE scenes SET duration = ?2 WHERE id = ?1",
            params![id, duration_secs],
        )?;
        Ok(())
    }

    pub fn update_scene_file_size(&self, id: &str, file_size: u64) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "UPDATE scenes SET file_size = ?2 WHERE id = ?1",
            params![id, file_size as i64],
        )?;
        Ok(())
    }

    /// Scenes with a video path but no usable thumbnail (thumb missing or thumb file deleted).
    pub fn list_scenes_missing_thumbs(&self) -> AppResult<Vec<(String, String)>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt = conn.prepare(
            "SELECT id, path, thumb FROM scenes
             WHERE path IS NOT NULL AND path != ''
             AND COALESCE(is_vaulted, 0) = 0",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, path, thumb): (String, String, Option<String>) = row?;
            let needs_thumb = match &thumb {
                None => true,
                Some(t) if t.is_empty() => true,
                Some(t) => !std::path::Path::new(t).is_file(),
            };
            if needs_thumb {
                out.push((id, path));
            }
        }
        Ok(out)
    }

    /// Non-vaulted scenes whose `{stem}.storyboard.jpg` sidecar is missing (R15 backfill).
    pub fn list_scenes_missing_storyboards(&self) -> AppResult<Vec<(String, String)>> {
        // Collect rows under the DB lock, then stat files outside it so a large
        // library doesn't stall UI queries on filesystem I/O.
        let candidates: Vec<(String, String)> = {
            let conn = self
                .conn
                .lock()
                .map_err(|e| AppError::Other(e.to_string()))?;
            let mut stmt = conn.prepare(
                "SELECT id, path FROM scenes
                 WHERE path IS NOT NULL AND path != ''
                 AND COALESCE(is_vaulted, 0) = 0",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            out
        };
        let mut missing = Vec::new();
        for (id, path) in candidates {
            let video = std::path::Path::new(&path);
            if !video.is_file() {
                continue;
            }
            let storyboard = crate::library::thumbnail::storyboard_path_for_video(video);
            if !storyboard.is_file() {
                missing.push((id, path));
            }
        }
        Ok(missing)
    }

    /// Scenes with a video path but no duration set.
    pub fn list_scenes_missing_durations(&self) -> AppResult<Vec<(String, String)>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt = conn.prepare(
            "SELECT id, path FROM scenes
             WHERE path IS NOT NULL AND path != ''
             AND (duration IS NULL OR duration = 0)
             AND COALESCE(is_vaulted, 0) = 0",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    /// Scenes with a video path but no resolution stored.
    pub fn list_scenes_missing_resolution(&self) -> AppResult<Vec<(String, String)>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt = conn.prepare(
            "SELECT id, path FROM scenes
             WHERE path IS NOT NULL AND path != ''
             AND (width IS NULL OR width = 0 OR height IS NULL OR height = 0)",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    /// Cheap existence check (review: avoids hydrating full Scene rows for validation).
    pub fn scene_exists(&self, id: &str) -> AppResult<bool> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let exists: Option<String> = conn
            .query_row("SELECT id FROM scenes WHERE id = ?1", params![id], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(exists.is_some())
    }

    /// Filter ids down to scenes that exist, in a single query (review:
    /// avoids N+1 `get_scene` validation in bulk mark-watched).
    pub fn existing_scene_ids(&self, ids: &[String]) -> AppResult<Vec<String>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let placeholders = ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql = format!("SELECT id FROM scenes WHERE id IN ({placeholders})");
        let mut stmt = conn.prepare(&sql)?;
        let params: Vec<&dyn rusqlite::ToSql> =
            ids.iter().map(|id| id as &dyn rusqlite::ToSql).collect();
        let rows = stmt.query_map(params.as_slice(), |row| row.get::<_, String>(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    /// Upsert a watch-progress row. `watched` is computed by the caller.
    pub fn record_watch_progress(
        &self,
        scene_id: &str,
        position_secs: f64,
        duration_secs: f64,
        watched: bool,
        updated_at: &str,
    ) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "INSERT INTO watch_history (scene_id, position_secs, duration_secs, watched, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(scene_id) DO UPDATE SET
               position_secs = excluded.position_secs,
               duration_secs = excluded.duration_secs,
               watched = excluded.watched,
               updated_at = excluded.updated_at",
            params![scene_id, position_secs, duration_secs, watched as i32, updated_at],
        )?;
        Ok(())
    }

    pub fn get_watch_progress(
        &self,
        scene_id: &str,
    ) -> AppResult<Option<crate::models::WatchProgress>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let row: Option<(f64, f64, i32, String)> = conn
            .query_row(
                "SELECT position_secs, duration_secs, watched, updated_at FROM watch_history WHERE scene_id = ?1",
                params![scene_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        Ok(
            row.map(|(position_secs, duration_secs, watched, updated_at)| {
                crate::models::WatchProgress {
                    scene_id: scene_id.to_string(),
                    position_secs,
                    duration_secs,
                    watched: watched != 0,
                    updated_at,
                }
            }),
        )
    }

    pub fn list_watch_progress(&self) -> AppResult<Vec<crate::models::WatchProgress>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt = conn.prepare(
            "SELECT scene_id, position_secs, duration_secs, watched, updated_at FROM watch_history",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(crate::models::WatchProgress {
                scene_id: row.get(0)?,
                position_secs: row.get(1)?,
                duration_secs: row.get(2)?,
                watched: row.get::<_, i32>(3)? != 0,
                updated_at: row.get(4)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    /// Bulk mark scenes watched/unwatched. Marking watched keeps the stored
    /// position; unmarking resets position to 0.
    pub fn mark_watched(&self, ids: &[String], watched: bool, updated_at: &str) -> AppResult<u32> {
        let valid = self.existing_scene_ids(ids)?;
        if valid.is_empty() {
            return Ok(0);
        }
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut updated = 0u32;
        for id in &valid {
            let existing: Option<(f64, f64)> = conn
                .query_row(
                    "SELECT position_secs, duration_secs FROM watch_history WHERE scene_id = ?1",
                    params![id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let (position, duration) = existing.unwrap_or((0.0, 0.0));
            let position = if watched { position } else { 0.0 };
            conn.execute(
                "INSERT INTO watch_history (scene_id, position_secs, duration_secs, watched, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(scene_id) DO UPDATE SET
                   position_secs = excluded.position_secs,
                   watched = excluded.watched,
                   updated_at = excluded.updated_at",
                params![id, position, duration, watched as i32, updated_at],
            )?;
            updated += 1;
        }
        Ok(updated)
    }

    /// Source URLs of scenes marked watched — used to hide watched matches
    /// in browse results (#28).
    pub fn list_watched_source_urls(&self) -> AppResult<Vec<String>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt = conn.prepare(
            "SELECT s.source_url FROM scenes s
             JOIN watch_history w ON w.scene_id = s.id
             WHERE w.watched = 1 AND s.source_url IS NOT NULL AND s.source_url != ''",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    /// Insert a saved search (#28). Returns the created row.
    pub fn create_saved_search(
        &self,
        req: &crate::models::SaveSearchRequest,
    ) -> AppResult<crate::models::SavedSearch> {
        use crate::models::{BrowseKind, BrowseOrientation};
        let name = req.name.trim();
        if name.is_empty() {
            return Err(AppError::InvalidInput("name is required".into()));
        }
        if req.slug.trim().is_empty() {
            return Err(AppError::InvalidInput("slug is required".into()));
        }
        let kind_str = match req.kind {
            BrowseKind::Tag => "tag",
            BrowseKind::Model => "model",
            BrowseKind::Channel => "channel",
            BrowseKind::Search => "search",
            BrowseKind::Video => "video",
            BrowseKind::Category => "category",
            BrowseKind::Livestream => "livestream",
        };
        let orientation_str = req.orientation.map(|o| match o {
            BrowseOrientation::Straight => "straight",
            BrowseOrientation::Gay => "gay",
            BrowseOrientation::Lesbian => "lesbian",
            BrowseOrientation::Transgender => "transgender",
        });
        let filters = req.filters.clone().normalized();
        let filters_json = if filters.is_empty() {
            None
        } else {
            Some(
                serde_json::to_string(&filters)
                    .map_err(|e| AppError::Other(format!("filters serialize: {e}")))?,
            )
        };
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let id = uuid::Uuid::new_v4().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO saved_searches (id, name, site_id, kind, slug, orientation, last_checked_at, last_item_keys, new_count, created_at, filters)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, '[]', 0, ?7, ?8)",
            rusqlite::params![
                id,
                name,
                req.site_id,
                kind_str,
                req.slug.trim(),
                orientation_str,
                created_at,
                filters_json
            ],
        )?;
        Ok(crate::models::SavedSearch {
            id,
            name: name.to_string(),
            site_id: req.site_id.clone(),
            kind: req.kind,
            slug: req.slug.trim().to_string(),
            orientation: req.orientation,
            filters,
            last_checked_at: None,
            new_count: 0,
            auto_queue: false,
            created_at,
        })
    }

    fn map_saved_search_row(
        row: &rusqlite::Row<'_>,
    ) -> rusqlite::Result<crate::models::SavedSearch> {
        use crate::models::{BrowseKind, BrowseOrientation};
        let kind_str: String = row.get(3)?;
        let kind = match kind_str.as_str() {
            "tag" => BrowseKind::Tag,
            "model" => BrowseKind::Model,
            "channel" => BrowseKind::Channel,
            "video" => BrowseKind::Video,
            "category" => BrowseKind::Category,
            "livestream" => BrowseKind::Livestream,
            _ => BrowseKind::Search,
        };
        let orientation_str: Option<String> = row.get(5)?;
        let orientation = orientation_str.map(|o| match o.as_str() {
            "gay" => BrowseOrientation::Gay,
            "lesbian" => BrowseOrientation::Lesbian,
            "transgender" => BrowseOrientation::Transgender,
            _ => BrowseOrientation::Straight,
        });
        Ok(crate::models::SavedSearch {
            id: row.get(0)?,
            name: row.get(1)?,
            site_id: row.get(2)?,
            kind,
            slug: row.get(4)?,
            orientation,
            last_checked_at: row.get(6)?,
            new_count: row.get::<_, i64>(8).unwrap_or(0).max(0) as u32,
            auto_queue: row.get::<_, i64>(10).unwrap_or(0) != 0,
            created_at: row.get(9)?,
            // Unreadable filter JSON degrades to the site defaults.
            filters: row
                .get::<_, Option<String>>(11)?
                .and_then(|j| serde_json::from_str(&j).ok())
                .unwrap_or_default(),
        })
    }

    pub fn list_saved_searches(&self) -> AppResult<Vec<crate::models::SavedSearch>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt = conn.prepare(
            "SELECT id, name, site_id, kind, slug, orientation, last_checked_at, last_item_keys, new_count, created_at, auto_queue, filters
             FROM saved_searches ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], Self::map_saved_search_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    pub fn get_saved_search(&self, id: &str) -> AppResult<Option<crate::models::SavedSearch>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let row = conn
            .query_row(
                "SELECT id, name, site_id, kind, slug, orientation, last_checked_at, last_item_keys, new_count, created_at, auto_queue, filters
                 FROM saved_searches WHERE id = ?1",
                rusqlite::params![id],
                Self::map_saved_search_row,
            )
            .optional()?;
        Ok(row)
    }

    pub fn set_saved_search_auto_queue(&self, id: &str, auto_queue: bool) -> AppResult<bool> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let changed = conn.execute(
            "UPDATE saved_searches SET auto_queue = ?2 WHERE id = ?1",
            rusqlite::params![id, auto_queue as i32],
        )?;
        Ok(changed > 0)
    }

    /// Record a finished poller pass (single-row table, id = 1).
    pub fn record_poll_run(
        &self,
        finished_at: &str,
        checked: u32,
        queued: u32,
        errors: u32,
    ) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "INSERT INTO watchlist_poll_state (id, finished_at, checked, queued, errors)
             VALUES (1, ?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
               finished_at = excluded.finished_at,
               checked = excluded.checked,
               queued = excluded.queued,
               errors = excluded.errors",
            rusqlite::params![finished_at, checked as i64, queued as i64, errors as i64],
        )?;
        Ok(())
    }

    pub fn last_poll_run(&self) -> AppResult<Option<crate::models::WatchPollRun>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let row: Option<(String, i64, i64, i64)> = conn
            .query_row(
                "SELECT finished_at, checked, queued, errors FROM watchlist_poll_state WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        Ok(row.map(
            |(finished_at, checked, queued, errors)| crate::models::WatchPollRun {
                finished_at,
                checked: checked.max(0) as u32,
                queued: queued.max(0) as u32,
                errors: errors.max(0) as u32,
            },
        ))
    }

    /// Reset a search's new-match badge after the user has seen the items.
    pub fn dismiss_saved_search_news(&self, id: &str) -> AppResult<bool> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let changed = conn.execute(
            "UPDATE saved_searches SET new_count = 0 WHERE id = ?1",
            rusqlite::params![id],
        )?;
        Ok(changed > 0)
    }

    pub fn delete_saved_search(&self, id: &str) -> AppResult<bool> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let changed = conn.execute(
            "DELETE FROM saved_searches WHERE id = ?1",
            rusqlite::params![id],
        )?;
        Ok(changed > 0)
    }

    /// Persist a check snapshot. Returns the previous key set for diffing.
    pub fn update_saved_search_check(
        &self,
        id: &str,
        keys_json: &str,
        new_count: u32,
        checked_at: &str,
    ) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "UPDATE saved_searches SET last_item_keys = ?2, new_count = ?3, last_checked_at = ?4 WHERE id = ?1",
            rusqlite::params![id, keys_json, new_count as i64, checked_at],
        )?;
        Ok(())
    }

    pub fn saved_search_keys(&self, id: &str) -> AppResult<Vec<String>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT last_item_keys FROM saved_searches WHERE id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        let parsed = raw.as_deref().map(serde_json::from_str::<Vec<String>>);
        Ok(match parsed {
            None => Vec::new(),
            Some(Ok(keys)) => keys,
            Some(Err(e)) => {
                // Review: previously swallowed silently, which caused a full
                // re-baseline badge spike. Log and treat as empty.
                tracing::warn!("[watchlist] corrupt snapshot for {id}: {e}");
                Vec::new()
            }
        })
    }

    /// Clear every scene's thumbnail reference (sidecar files on disk are kept;
    /// use the orphan-sidecar cleaner to remove leftovers). Returns rows cleared.
    pub fn clear_all_thumbs(&self) -> AppResult<u64> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let changed = conn.execute(
            "UPDATE scenes SET thumb = NULL WHERE thumb IS NOT NULL AND thumb != ''",
            [],
        )?;
        Ok(changed as u64)
    }

    /// Scenes whose `thumb` path points to a file that no longer exists on disk.
    #[allow(dead_code)]
    pub fn list_orphan_thumbs(&self) -> AppResult<Vec<(String, String)>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt = conn.prepare(
            "SELECT id, thumb FROM scenes
             WHERE thumb IS NOT NULL AND thumb != ''
             AND COALESCE(is_vaulted, 0) = 0",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, thumb): (String, String) = row?;
            if !std::path::Path::new(&thumb).is_file() {
                out.push((id, thumb));
            }
        }
        Ok(out)
    }

    fn attach_content_ratings(&self, scenes: &mut [Scene]) -> AppResult<()> {
        if scenes.is_empty() {
            return Ok(());
        }
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        for scene in scenes.iter_mut() {
            let raw: Option<String> = conn
                .query_row(
                    "SELECT content_rating FROM scenes WHERE id = ?1",
                    params![scene.id],
                    |row| row.get(0),
                )
                .optional()?;
            scene.content_rating =
                crate::models::ContentRating::parse(raw.as_deref().unwrap_or("nsfw"));
        }
        Ok(())
    }

    fn settings_max_content_rating(&self) -> crate::models::ContentRating {
        self.get_settings()
            .map(|s| s.default_max_content_rating)
            .unwrap_or_default()
    }

    pub fn set_scene_content_rating(
        &self,
        id: &str,
        rating: crate::models::ContentRating,
    ) -> AppResult<Scene> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let changed = conn.execute(
            "UPDATE scenes SET content_rating = ?2 WHERE id = ?1",
            params![id, rating.as_str()],
        )?;
        drop(conn);
        if changed == 0 {
            return Err(AppError::NotFound(format!("scene {id}")));
        }
        self.get_scene(id)
    }

    /// List scenes matching a filter (used by the library UI filter bar).
    pub fn list_scenes_with_filter(
        &self,
        filter: &crate::models::SceneFilter,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> AppResult<Vec<Scene>> {
        // Resolve the rating ceiling before taking the connection lock —
        // `get_settings` needs the same mutex.
        let max_rating = filter
            .max_content_rating
            .unwrap_or_else(|| self.settings_max_content_rating());
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;

        // Build dynamic WHERE clause (only SQL-level filters; file-level checks are post-filtered).
        let mut conditions = Vec::new();
        let mut joins = Vec::new();

        // Vaulted scenes never appear in normal listings; the vault UI uses
        // its own query (`list_vaulted_scenes`) while unlocked.
        conditions.push("COALESCE(scenes.is_vaulted, 0) = 0".to_string());
        conditions.push("scenes.deleted_at IS NULL".to_string());

        if filter.missing_duration {
            conditions.push("(scenes.duration IS NULL OR scenes.duration = 0)".to_string());
        }
        if filter.hide_watched {
            conditions.push(
                "NOT EXISTS (SELECT 1 FROM watch_history w WHERE w.scene_id = scenes.id AND w.watched = 1)"
                    .to_string(),
            );
        }
        if let Some(min_dur) = filter.min_duration {
            conditions.push(format!("scenes.duration >= {min_dur}"));
        }
        if let Some(max_dur) = filter.max_duration {
            conditions.push(format!("scenes.duration <= {max_dur}"));
        }
        if let Some(min_rating) = filter.min_rating {
            conditions.push(format!("scenes.rating >= {min_rating}"));
        }
        conditions.push(max_rating.sql_at_most("scenes.content_rating"));
        if let Some(min_file_size) = filter.min_file_size {
            conditions.push(format!("scenes.file_size >= {min_file_size}"));
        }
        if let Some(cid) = &filter.collection_id {
            joins.push("JOIN collection_scenes cs ON scenes.id = cs.scene_id".to_string());
            conditions.push(format!("cs.collection_id = '{cid}'"));
        }
        if !filter.performer_names.is_empty() {
            let in_clause = filter
                .performer_names
                .iter()
                .map(|n| format!("'{}'", n.replace('\'', "''")))
                .collect::<Vec<_>>()
                .join(", ");
            joins.push("JOIN scene_performers spf ON scenes.id = spf.scene_id".to_string());
            joins.push("JOIN performers pf ON spf.performer_id = pf.id".to_string());
            conditions.push(format!("pf.name IN ({in_clause})"));
        }
        if !filter.tag_names.is_empty() {
            let in_clause = filter
                .tag_names
                .iter()
                .map(|n| format!("'{}'", n.replace('\'', "''")))
                .collect::<Vec<_>>()
                .join(", ");
            joins.push("JOIN scene_tags stf ON scenes.id = stf.scene_id".to_string());
            joins.push("JOIN tags tf ON stf.tag_id = tf.id".to_string());
            conditions.push(format!("tf.name IN ({in_clause})"));
        }
        // V2 BodyMatch: scenes with at least one performer matching cup/hair.
        // EXISTS avoids disturbing the performer_names/tag_names JOIN + HAVING logic above.
        if let Some(cup) = normalize_cup_size(filter.performer_cup.as_deref())? {
            conditions.push(format!(
                "EXISTS (SELECT 1 FROM scene_performers spc JOIN performers pc ON pc.id = spc.performer_id WHERE spc.scene_id = scenes.id AND pc.cup_size = '{}')",
                cup.replace('\'', "''")
            ));
        }
        if let Some(hair) = normalize_hair_color(filter.performer_hair.as_deref())? {
            conditions.push(format!(
                "EXISTS (SELECT 1 FROM scene_performers sph JOIN performers ph ON ph.id = sph.performer_id WHERE sph.scene_id = scenes.id AND ph.hair_color = '{}')",
                hair.replace('\'', "''")
            ));
        }

        let where_clause = if conditions.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", conditions.join(" AND "))
        };

        let joins_sql = if joins.is_empty() {
            String::new()
        } else {
            format!("\n             {}", joins.join("\n             "))
        };

        let mut group_by = String::new();
        if !filter.performer_names.is_empty() || !filter.tag_names.is_empty() {
            let mut conditions = Vec::new();
            if !filter.performer_names.is_empty() {
                conditions.push(format!(
                    "COUNT(DISTINCT pf.name) = {}",
                    filter.performer_names.len()
                ));
            }
            if !filter.tag_names.is_empty() {
                conditions.push(format!(
                    "COUNT(DISTINCT tf.name) = {}",
                    filter.tag_names.len()
                ));
            }
            group_by = format!(" GROUP BY scenes.id HAVING {}", conditions.join(" AND "));
        }

        let limit_val = limit.unwrap_or(200).min(200).max(1);
        let offset_val = offset.unwrap_or(0).min(limit_val * 100);

        let sql = format!(
            "SELECT scenes.id, scenes.title, scenes.path, scenes.thumb, scenes.source_url, scenes.duration, scenes.channel, scenes.file_size, scenes.width, scenes.height, scenes.rating
             FROM scenes{joins_sql}
             {where_clause}{group_by}
             ORDER BY scenes.created_at DESC
             LIMIT ? OFFSET ?"
        );

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![limit_val, offset_val], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<u32>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<i64>>(7)?,
                row.get::<_, Option<u32>>(8)?,
                row.get::<_, Option<u32>>(9)?,
                row.get::<_, Option<u8>>(10)?,
            ))
        })?;

        let mut result = Vec::new();
        for row in rows {
            let (
                id,
                title,
                path,
                thumb,
                source_url,
                duration,
                channel,
                file_size,
                width,
                height,
                rating,
            ) = row?;

            // Post-filter: missing_thumb (file-level check not possible in SQL)
            if filter.missing_thumb {
                let needs_thumb = match &thumb {
                    None => true,
                    Some(t) if t.is_empty() => true,
                    Some(t) => !std::path::Path::new(t).is_file(),
                };
                if !needs_thumb {
                    continue;
                }
            }

            // Post-filter: hash_named (GLOB-based pre-filter in SQL is unreliable across platforms)
            if filter.hash_named {
                let is_hash = title.len() > 15
                    && title.starts_with('-')
                    && title[1..].chars().all(|c| c.is_ascii_digit())
                    && title.contains('_');
                if !is_hash {
                    continue;
                }
            }

            let performers = self.scene_performers(&conn, &id)?;
            let tags = self.scene_tags(&conn, &id)?;
            result.push(Scene {
                id,
                title,
                path,
                duration,
                thumb,
                source_url,
                studio_id: None,
                studio_name: None,
                date: None,
                stash_id: None,
                stashdb_updated_at: None,
                content_rating: crate::models::ContentRating::Nsfw,
                rating,
                performers,
                tags,
                channel,
                phash: None,
                oshash: None,
                file_size: file_size.map(|v| v as u64),
                notes: None,
                width,
                height,
            });
        }
        drop(stmt);
        drop(conn);
        self.attach_content_ratings(&mut result)?;
        Ok(result)
    }

    /// Shared library image walk (jpg/jpeg, max_depth 5) used by orphan scan
    /// and thumb-cache totals so the WalkDir scaffolding lives in one place.
    fn walk_library_images(
        library_path: &std::path::Path,
    ) -> Vec<(std::path::PathBuf, u64, String)> {
        use walkdir::WalkDir;

        if !library_path.exists() {
            return Vec::new();
        }

        let mut out = Vec::new();
        for entry in WalkDir::new(library_path)
            .max_depth(5)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            if ext != "jpg" && ext != "jpeg" {
                continue;
            }
            let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
            out.push((p.to_path_buf(), size, ext));
        }
        out
    }

    /// Image paths owned by library scenes (thumb / stem.jpg / LQ / storyboard).
    fn owned_sidecar_paths(&self) -> AppResult<std::collections::HashSet<String>> {
        use crate::library::thumbnail::{lq_path_for_thumb, storyboard_path_for_video};
        use std::path::Path;

        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt =
            conn.prepare("SELECT path, thumb FROM scenes WHERE path IS NOT NULL AND path != ''")?;
        let mut owned = std::collections::HashSet::new();
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?;
        for row in rows {
            let (path, thumb) = row?;
            let video = Path::new(&path);
            let stem_jpg = video.with_extension("jpg");
            owned.insert(stem_jpg.to_string_lossy().to_string());
            owned.insert(lq_path_for_thumb(&stem_jpg).to_string_lossy().to_string());
            owned.insert(
                storyboard_path_for_video(video)
                    .to_string_lossy()
                    .to_string(),
            );
            if let Some(t) = thumb.filter(|s| !s.trim().is_empty()) {
                let thumb_path = Path::new(&t);
                owned.insert(t.clone());
                owned.insert(lq_path_for_thumb(thumb_path).to_string_lossy().to_string());
            }
        }
        Ok(owned)
    }

    /// Find jpg sidecars under the library that are not owned by any scene (R26).
    pub fn list_orphan_sidecars(
        &self,
        library_path: &str,
    ) -> AppResult<Vec<crate::models::OrphanSidecar>> {
        let lib = std::path::Path::new(library_path);
        if !lib.exists() {
            return Ok(Vec::new());
        }

        let owned = self.owned_sidecar_paths()?;

        let mut orphans = Vec::new();
        for (path, size, _) in Self::walk_library_images(lib) {
            let p_str = path.to_string_lossy().to_string();
            if !owned.contains(&p_str) {
                orphans.push(crate::models::OrphanSidecar { path: p_str, size });
            }
        }
        Ok(orphans)
    }

    /// Q43: total sidecar thumbnail cache (all jpg/jpeg under the library
    /// root, orphan or not). Same walk bounds as `list_orphan_sidecars`.
    pub fn thumb_cache_stats(
        &self,
        library_path: &str,
    ) -> AppResult<crate::models::ThumbCacheStats> {
        let images = Self::walk_library_images(std::path::Path::new(library_path));
        Ok(crate::models::ThumbCacheStats {
            file_count: images.len() as u64,
            total_bytes: images.iter().map(|(_, size, _)| *size).sum(),
        })
    }

    /// Single-pass orphan list + thumb-cache totals (Settings → Library storage card).
    pub fn library_storage_stats(
        &self,
        library_path: &str,
    ) -> AppResult<crate::models::LibraryStorageStats> {
        let lib = std::path::Path::new(library_path);
        if !lib.exists() {
            return Ok(crate::models::LibraryStorageStats {
                orphans: Vec::new(),
                thumb_cache: crate::models::ThumbCacheStats {
                    file_count: 0,
                    total_bytes: 0,
                },
            });
        }

        let owned = self.owned_sidecar_paths()?;

        let images = Self::walk_library_images(lib);
        let mut orphans = Vec::new();
        let mut total_bytes: u64 = 0;
        for (path, size, _) in &images {
            total_bytes += size;
            let p_str = path.to_string_lossy().to_string();
            if !owned.contains(&p_str) {
                orphans.push(crate::models::OrphanSidecar {
                    path: p_str,
                    size: *size,
                });
            }
        }
        Ok(crate::models::LibraryStorageStats {
            orphans,
            thumb_cache: crate::models::ThumbCacheStats {
                file_count: images.len() as u64,
                total_bytes,
            },
        })
    }

    /// Clear a scene's thumb reference (set to NULL) — used when cleaning orphan thumbs.
    pub fn clear_scene_thumb(&self, id: &str) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute("UPDATE scenes SET thumb = NULL WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn set_scene_thumb(&self, id: &str, thumb: &str) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "UPDATE scenes SET thumb = ?2 WHERE id = ?1",
            params![id, thumb],
        )?;
        Ok(())
    }

    // ---- Media vault -----------------------------------------------------

    /// Point a scene at its new in-vault location and flag it as hidden.
    pub fn mark_scene_vaulted(
        &self,
        scene_id: &str,
        vault_path: &str,
        original_path: Option<&str>,
    ) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let now = Utc::now().to_rfc3339();
        let changed = conn.execute(
            "UPDATE scenes SET path = ?2, is_vaulted = 1,
                vault_original_path = COALESCE(?3, vault_original_path),
                vaulted_at = ?4
             WHERE id = ?1",
            params![scene_id, vault_path, original_path, now],
        )?;
        if changed == 0 {
            return Err(AppError::NotFound(format!("scene {scene_id}")));
        }
        Ok(())
    }

    /// Put a scene back in the library and clear its vault flags.
    pub fn mark_scene_unvaulted(&self, scene_id: &str, restored_path: &str) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let changed = conn.execute(
            "UPDATE scenes SET path = ?2, is_vaulted = 0,
                vault_original_path = NULL, vaulted_at = NULL
             WHERE id = ?1",
            params![scene_id, restored_path],
        )?;
        if changed == 0 {
            return Err(AppError::NotFound(format!("scene {scene_id}")));
        }
        Ok(())
    }

    /// `(is_vaulted, path, thumb, original_path, vaulted_at)`
    pub fn scene_vault_meta(
        &self,
        scene_id: &str,
    ) -> AppResult<(
        bool,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    )> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.query_row(
            "SELECT COALESCE(is_vaulted, 0), path, thumb, vault_original_path, vaulted_at
             FROM scenes WHERE id = ?1",
            params![scene_id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)? != 0,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("scene {scene_id}")))
    }

    pub fn list_vaulted_scenes(
        &self,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> AppResult<Vec<VaultScene>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let limit_val = limit.unwrap_or(200).clamp(1, 500);
        let offset_val = offset.unwrap_or(0).max(0);
        let mut stmt = conn.prepare(
            "SELECT id, title, duration, thumb, file_size, vault_original_path, vaulted_at
             FROM scenes WHERE COALESCE(is_vaulted, 0) = 1
             ORDER BY vaulted_at DESC, created_at DESC
             LIMIT ?1 OFFSET ?2",
        )?;
        let rows = stmt.query_map(params![limit_val, offset_val], |row| {
            Ok(VaultScene {
                id: row.get(0)?,
                title: row.get(1)?,
                duration: row.get(2)?,
                thumb: row.get(3)?,
                file_size: row.get::<_, Option<i64>>(4)?.map(|v| v as u64),
                original_path: row.get(5)?,
                vaulted_at: row.get(6)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    pub fn count_vaulted_scenes(&self) -> AppResult<u32> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM scenes WHERE COALESCE(is_vaulted, 0) = 1",
            [],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as u32)
    }

    /// True when the scene is flagged as vaulted (the file itself may or may
    /// not still exist - callers must check).
    pub fn is_scene_vaulted(&self, scene_id: &str) -> AppResult<bool> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let flag: Option<i64> = conn
            .query_row(
                "SELECT COALESCE(is_vaulted, 0) FROM scenes WHERE id = ?1",
                params![scene_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(flag.unwrap_or(0) != 0)
    }

    pub fn list_scenes(
        &self,
        query: Option<&str>,
        sort: crate::models::SceneSort,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> AppResult<Vec<Scene>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let order_by_plain = match sort {
            crate::models::SceneSort::Newest => "created_at DESC",
            crate::models::SceneSort::Name => "title COLLATE NOCASE ASC",
            // Q2: no separate downloaded_at column exists; `downloaded` is
            // intentionally an alias of `newest` (import order). A real
            // download-completion sort would need a migration — see WS4-B.
            crate::models::SceneSort::Downloaded => "created_at DESC",
        };
        let limit_val = limit.unwrap_or(100).min(200).max(1);
        let offset_val = offset.unwrap_or(0).min(limit_val * 100);
        let scenes: Vec<SceneRow> = if let Some(q) = query.filter(|s| !s.is_empty()) {
            let fts_q = format!("\"{}*\"", q.replace('"', ""));
            let like_q = format!("%{}%", q.replace('\'', "''"));
            let order_direction = match sort {
                crate::models::SceneSort::Newest | crate::models::SceneSort::Downloaded => "DESC",
                crate::models::SceneSort::Name => "COLLATE NOCASE ASC",
            };
            let sql = format!(
                "SELECT * FROM (
                      SELECT s.id, s.title, s.path, s.thumb, s.source_url, s.duration, s.channel, s.file_size, s.width, s.height, s.rating, s.created_at
                      FROM scenes s JOIN scenes_fts fts ON s.rowid = fts.rowid
                      WHERE scenes_fts MATCH ?1 AND COALESCE(s.is_vaulted, 0) = 0 AND s.deleted_at IS NULL
                      ORDER BY s.created_at DESC LIMIT 100
                  )
                  UNION
                  SELECT * FROM (
                      SELECT s.id, s.title, s.path, s.thumb, s.source_url, s.duration, s.channel, s.file_size, s.width, s.height, s.rating, s.created_at
                      FROM scenes s
                      JOIN scene_performers sp ON s.id = sp.scene_id
                      JOIN performers p ON sp.performer_id = p.id
                      WHERE p.name LIKE ?2 AND COALESCE(s.is_vaulted, 0) = 0 AND s.deleted_at IS NULL
                      ORDER BY s.created_at DESC LIMIT 100
                  )
                  UNION
                   SELECT * FROM (
                      SELECT s.id, s.title, s.path, s.thumb, s.source_url, s.duration, s.channel, s.file_size, s.width, s.height, s.rating, s.created_at
                      FROM scenes s
                      JOIN scene_tags st ON s.id = st.scene_id
                      JOIN tags t ON st.tag_id = t.id
                      WHERE t.name LIKE ?2 AND COALESCE(s.is_vaulted, 0) = 0 AND s.deleted_at IS NULL
                      ORDER BY s.created_at DESC LIMIT 100
                  )
                  ORDER BY created_at {order_direction}
                  LIMIT ?3 OFFSET ?4"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![fts_q, like_q, limit_val, offset_val], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                    row.get(9)?,
                    row.get(10)?, // rating
                ))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        } else {
            let sql = format!(
                "SELECT id, title, path, thumb, source_url, duration, channel, file_size, width, height, rating FROM scenes WHERE COALESCE(is_vaulted, 0) = 0 AND deleted_at IS NULL ORDER BY {order_by_plain} LIMIT ? OFFSET ?"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![limit_val, offset_val], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                    row.get(9)?,
                    row.get(10)?, // rating
                ))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        let mut result = Vec::new();
        for (
            id,
            title,
            path,
            thumb,
            source_url,
            duration,
            channel,
            file_size,
            width,
            height,
            rating,
        ) in scenes
        {
            let performers = self.scene_performers(&conn, &id)?;
            let tags = self.scene_tags(&conn, &id)?;
            result.push(Scene {
                id,
                title,
                path,
                duration,
                thumb,
                source_url,
                studio_id: None,
                studio_name: None,
                date: None,
                stash_id: None,
                stashdb_updated_at: None,
                content_rating: crate::models::ContentRating::Nsfw,
                rating,
                performers,
                tags,
                channel,
                phash: None,
                oshash: None,
                file_size: file_size.map(|v| v as u64),
                notes: None,
                width,
                height,
            });
        }
        drop(conn);
        self.attach_content_ratings(&mut result)?;
        let max = self.settings_max_content_rating();
        result.retain(|scene| scene.content_rating.rank() <= max.rank());
        Ok(result)
    }

    pub fn scene_by_path(&self, path: &str) -> AppResult<Option<Scene>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let row = conn
            .query_row(
                "SELECT id, title, path, thumb, source_url, duration, channel, file_size, width, height, rating FROM scenes WHERE path = ?1",
                params![path],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, Option<u32>>(5)?,
                        row.get::<_, Option<String>>(6)?,
                        row.get::<_, Option<i64>>(7)?,
                        row.get::<_, Option<u32>>(8)?,
                        row.get::<_, Option<u32>>(9)?,
                        row.get::<_, Option<u8>>(10)?,
                    ))
                },
            )
            .optional()?;
        Ok(row.map(
            |(
                id,
                title,
                path,
                thumb,
                source_url,
                duration,
                channel,
                file_size,
                width,
                height,
                rating,
            )| {
                let performers = self.scene_performers(&conn, &id).unwrap_or_default();
                let tags = self.scene_tags(&conn, &id).unwrap_or_default();
                Scene {
                    id,
                    title,
                    path,
                    duration,
                    thumb,
                    source_url,
                    studio_id: None,
                    studio_name: None,
                    date: None,
                    stash_id: None,
                    stashdb_updated_at: None,
                    content_rating: crate::models::ContentRating::Nsfw,
                    rating,
                    performers,
                    tags,
                    channel,
                    phash: None,
                    oshash: None,
                    file_size: file_size.map(|v| v as u64),
                    notes: None,
                    width,
                    height,
                }
            },
        ))
    }

    fn scene_performers(&self, conn: &Connection, scene_id: &str) -> AppResult<Vec<String>> {
        let mut stmt = conn.prepare(
            "SELECT p.name FROM performers p
             JOIN scene_performers sp ON sp.performer_id = p.id
             WHERE sp.scene_id = ?1",
        )?;
        let rows = stmt.query_map(params![scene_id], |row| row.get(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    fn scene_tags(&self, conn: &Connection, scene_id: &str) -> AppResult<Vec<String>> {
        let mut stmt = conn.prepare(
            "SELECT t.name FROM tags t
             JOIN scene_tags st ON st.tag_id = t.id
             WHERE st.scene_id = ?1",
        )?;
        let rows = stmt.query_map(params![scene_id], |row| row.get(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    pub fn update_performer_attributes(
        &self,
        id: &str,
        cup_size: Option<&str>,
        hair_color: Option<&str>,
    ) -> AppResult<()> {
        let cup = normalize_cup_size(cup_size)?;
        let hair = normalize_hair_color(hair_color)?;
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let changed = conn.execute(
            "UPDATE performers SET cup_size = ?2, hair_color = ?3 WHERE id = ?1",
            params![id, cup, hair],
        )?;
        if changed == 0 {
            return Err(AppError::InvalidInput("performer not found".into()));
        }
        Ok(())
    }

    pub fn list_performers(
        &self,
        query: Option<&str>,
        cup_size: Option<&str>,
        hair_color: Option<&str>,
    ) -> AppResult<Vec<Performer>> {
        let cup = normalize_cup_size(cup_size)?;
        let hair = normalize_hair_color(hair_color)?;
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut sql = String::from(
            "SELECT p.id, p.name, p.aliases, p.image, p.favorite, p.cup_size, p.hair_color, p.stash_id,
                    (SELECT COUNT(*) FROM scene_performers sp WHERE sp.performer_id = p.id) as scene_count
             FROM performers p",
        );
        let mut conditions: Vec<String> = Vec::new();
        let mut params: Vec<String> = Vec::new();
        if let Some(q) = query.filter(|s| !s.is_empty()) {
            // Name or aliases JSON blob (R20): aliases stay a TEXT JSON array.
            conditions.push("(p.name LIKE ? OR p.aliases LIKE ?)".to_string());
            let like = format!("%{q}%");
            params.push(like.clone());
            params.push(like);
        }
        if let Some(c) = cup {
            conditions.push("p.cup_size = ?".to_string());
            params.push(c);
        }
        if let Some(h) = hair {
            conditions.push("p.hair_color = ?".to_string());
            params.push(h);
        }
        if !conditions.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&conditions.join(" AND "));
        }
        sql.push_str(" ORDER BY p.name LIMIT 200");
        let mut stmt = conn.prepare(&sql)?;
        let param_refs: Vec<&dyn rusqlite::ToSql> =
            params.iter().map(|p| p as &dyn rusqlite::ToSql).collect();
        let rows = stmt.query_map(param_refs.as_slice(), map_performer)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    pub fn list_tags(&self) -> AppResult<Vec<Tag>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt = conn.prepare(
            "SELECT t.id, t.name, t.parent_id,
                    (SELECT COUNT(*) FROM scene_tags st WHERE st.tag_id = t.id) as scene_count
             FROM tags t ORDER BY t.name",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Tag {
                id: row.get(0)?,
                name: row.get(1)?,
                parent_id: row.get(2)?,
                scene_count: row.get(3)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    /// Load all known scene paths into a HashSet for O(1) lookups during scan.
    pub fn all_scene_paths(&self) -> AppResult<std::collections::HashSet<String>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt =
            conn.prepare("SELECT path FROM scenes WHERE path IS NOT NULL AND path != ''")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut set = std::collections::HashSet::new();
        for row in rows {
            set.insert(row?);
        }
        Ok(set)
    }

    pub fn list_collections(&self) -> AppResult<Vec<Collection>> {
        let mut collections = {
            let conn = self
                .conn
                .lock()
                .map_err(|e| AppError::Other(e.to_string()))?;
            let mut stmt = conn.prepare(
                "SELECT c.id, c.name, c.type, c.description, c.filter_json, c.created_at, c.updated_at,
                        COUNT(cs.scene_id) as scene_count
                 FROM collections c
                 LEFT JOIN collection_scenes cs ON cs.collection_id = c.id
                 GROUP BY c.id
                 ORDER BY c.type, c.name",
            )?;
            let rows = stmt.query_map([], |row| {
                let collection_type_str: String = row.get(2)?;
                let collection_type = match collection_type_str.as_str() {
                    "watchlist" => CollectionType::Watchlist,
                    "smart" => CollectionType::Smart,
                    _ => CollectionType::Collection,
                };
                Ok(Collection {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    collection_type,
                    description: row.get(3)?,
                    filter_json: row.get(4)?,
                    scene_count: row.get::<_, i64>(7)? as u32,
                    cover_thumbs: Vec::new(),
                    created_at: row.get(5)?,
                    updated_at: row.get(6)?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(AppError::from)?
        };

        for col in &mut collections {
            col.cover_thumbs = self.collection_cover_thumbs(&col.id, &col.collection_type, 4)?;
            if col.collection_type == CollectionType::Smart {
                // Manual JOIN count is always 0 for smart collections; use filter result size.
                if let Some(json) = &col.filter_json {
                    if let Ok(filter) = serde_json::from_str::<SceneFilter>(json) {
                        col.scene_count = self
                            .list_scenes_with_filter(&filter, Some(200), None)?
                            .len() as u32;
                    }
                }
            }
        }
        Ok(collections)
    }

    fn collection_cover_thumbs(
        &self,
        collection_id: &str,
        collection_type: &CollectionType,
        limit: usize,
    ) -> AppResult<Vec<crate::models::CollectionCoverThumb>> {
        if *collection_type == CollectionType::Smart {
            let filter = {
                let conn = self
                    .conn
                    .lock()
                    .map_err(|e| AppError::Other(e.to_string()))?;
                let json: Option<String> = conn
                    .query_row(
                        "SELECT filter_json FROM collections WHERE id = ?1",
                        params![collection_id],
                        |row| row.get(0),
                    )
                    .optional()?;
                json.and_then(|j| serde_json::from_str::<SceneFilter>(&j).ok())
            };
            if let Some(filter) = filter {
                let scenes = self.list_scenes_with_filter(&filter, Some(limit as i64), None)?;
                return Ok(scenes
                    .into_iter()
                    .take(limit)
                    .map(|s| crate::models::CollectionCoverThumb {
                        scene_id: s.id,
                        thumb: s.thumb,
                    })
                    .collect());
            }
            return Ok(Vec::new());
        }

        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt = conn.prepare(
            "SELECT s.id, s.thumb FROM collection_scenes cs
             JOIN scenes s ON s.id = cs.scene_id
             WHERE cs.collection_id = ?1
               AND COALESCE(s.is_vaulted, 0) = 0 AND s.deleted_at IS NULL
             ORDER BY cs.position
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![collection_id, limit as i64], |row| {
            Ok(crate::models::CollectionCoverThumb {
                scene_id: row.get(0)?,
                thumb: row.get(1)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    pub fn reorder_collection_scenes(
        &self,
        collection_id: &str,
        scene_ids: &[String],
    ) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let coll_type: String = conn
            .query_row(
                "SELECT type FROM collections WHERE id = ?1",
                params![collection_id],
                |row| row.get(0),
            )
            .map_err(|_| AppError::NotFound(format!("collection not found: {collection_id}")))?;
        if coll_type == "smart" {
            return Err(AppError::InvalidInput(
                "smart collections cannot be reordered".into(),
            ));
        }
        let tx = conn
            .unchecked_transaction()
            .map_err(|e| AppError::Other(e.to_string()))?;
        for (idx, scene_id) in scene_ids.iter().enumerate() {
            tx.execute(
                "UPDATE collection_scenes SET position = ?1
                 WHERE collection_id = ?2 AND scene_id = ?3",
                params![idx as i64 + 1, collection_id, scene_id],
            )?;
        }
        let now = Utc::now().to_rfc3339();
        tx.execute(
            "UPDATE collections SET updated_at = ?1 WHERE id = ?2",
            params![now, collection_id],
        )?;
        tx.commit().map_err(|e| AppError::Other(e.to_string()))?;
        Ok(())
    }

    pub fn create_collection(
        &self,
        name: &str,
        collection_type: CollectionType,
        description: Option<&str>,
        filter: Option<&SceneFilter>,
    ) -> AppResult<String> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let type_str = match collection_type {
            CollectionType::Watchlist => "watchlist",
            CollectionType::Smart => "smart",
            CollectionType::Collection => "collection",
        };
        let filter_json = filter.map(|f| serde_json::to_string(f).unwrap_or_default());
        conn.execute(
            "INSERT INTO collections (id, name, type, description, filter_json, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, name, type_str, description, filter_json, now, now],
        )?;
        Ok(id)
    }

    pub fn delete_collection(&self, id: &str) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute("DELETE FROM collections WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn update_collection(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
        filter: Option<&SceneFilter>,
    ) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let now = Utc::now().to_rfc3339();
        if let Some(name) = name {
            conn.execute(
                "UPDATE collections SET name = ?1, updated_at = ?2 WHERE id = ?3",
                params![name, now, id],
            )?;
        }
        if let Some(desc) = description {
            conn.execute(
                "UPDATE collections SET description = ?1, updated_at = ?2 WHERE id = ?3",
                params![desc, now, id],
            )?;
        }
        if let Some(f) = filter {
            let filter_json = serde_json::to_string(f).unwrap_or_default();
            conn.execute(
                "UPDATE collections SET filter_json = ?1, updated_at = ?2 WHERE id = ?3",
                params![filter_json, now, id],
            )?;
        }
        Ok(())
    }

    pub fn add_scene_to_collection(&self, scene_id: &str, collection_id: &str) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let now = Utc::now().to_rfc3339();
        let max_pos: Option<i64> = conn
            .query_row(
                "SELECT MAX(position) FROM collection_scenes WHERE collection_id = ?1",
                params![collection_id],
                |row| row.get(0),
            )
            .optional()?;
        let position = max_pos.unwrap_or(0) + 1;
        conn.execute(
            "INSERT OR IGNORE INTO collection_scenes (collection_id, scene_id, position, added_at) VALUES (?1, ?2, ?3, ?4)",
            params![collection_id, scene_id, position, now],
        )?;
        Ok(())
    }

    pub fn remove_scene_from_collection(
        &self,
        scene_id: &str,
        collection_id: &str,
    ) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "DELETE FROM collection_scenes WHERE collection_id = ?1 AND scene_id = ?2",
            params![collection_id, scene_id],
        )?;
        Ok(())
    }

    pub fn list_collection_scenes(&self, collection_id: &str) -> AppResult<Vec<Scene>> {
        // First, check if this is a Smart collection with a filter
        let collection_opt: Option<(String, Option<String>)> = {
            let conn = self
                .conn
                .lock()
                .map_err(|e| AppError::Other(e.to_string()))?;
            conn.query_row(
                "SELECT type, filter_json FROM collections WHERE id = ?1",
                params![collection_id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
            )
            .optional()
            .map_err(AppError::from)?
        };

        if let Some((coll_type, filter_json)) = collection_opt {
            if coll_type == "smart" {
                if let Some(json) = filter_json {
                    if let Ok(filter) = serde_json::from_str::<SceneFilter>(&json) {
                        return self.list_scenes_with_filter(&filter, None, None);
                    }
                }
            }
        }

        // Fallback: manual collection (Collection or Watchlist) - use existing JOIN logic
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let sql = "SELECT s.id, s.title, s.path, s.thumb, s.source_url, s.duration, s.channel, s.file_size, s.width, s.height, s.rating, s.created_at
             FROM scenes s
             JOIN collection_scenes cs ON s.id = cs.scene_id
             WHERE cs.collection_id = ?1 AND COALESCE(s.is_vaulted, 0) = 0 AND s.deleted_at IS NULL
             ORDER BY cs.position";
        let mut stmt = conn.prepare(sql)?;
        let rows: Vec<SceneRow> = stmt
            .query_map(params![collection_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<u32>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<i64>>(7)?,
                    row.get::<_, Option<u32>>(8)?,
                    row.get::<_, Option<u32>>(9)?,
                    row.get::<_, Option<u8>>(10)?,
                ))
            })
            .map_err(AppError::from)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(AppError::from)?;

        let mut result = Vec::new();
        for (
            id,
            title,
            path,
            thumb,
            source_url,
            duration,
            channel,
            file_size,
            width,
            height,
            rating,
        ) in rows
        {
            let performers = self.scene_performers(&conn, &id)?;
            let tags = self.scene_tags(&conn, &id)?;
            result.push(Scene {
                id,
                title,
                path,
                duration,
                thumb,
                source_url,
                studio_id: None,
                studio_name: None,
                date: None,
                stash_id: None,
                stashdb_updated_at: None,
                content_rating: crate::models::ContentRating::Nsfw,
                rating,
                performers,
                tags,
                channel,
                phash: None,
                oshash: None,
                file_size: file_size.map(|v| v as u64),
                notes: None,
                width,
                height,
            });
        }
        drop(stmt);
        drop(conn);
        self.attach_content_ratings(&mut result)?;
        let max = self.settings_max_content_rating();
        result.retain(|scene| scene.content_rating.rank() <= max.rank());
        Ok(result)
    }

    pub fn scene_collection_ids(&self, scene_id: &str) -> AppResult<Vec<String>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt =
            conn.prepare("SELECT collection_id FROM collection_scenes WHERE scene_id = ?1")?;
        let rows = stmt.query_map(params![scene_id], |row| row.get::<_, String>(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    pub fn find_duplicate_groups(&self, phash_threshold: u8) -> AppResult<Vec<DuplicateGroup>> {
        // Phase 1: Load all data under lock, then release.
        let (phash_entries, oshash_groups) = {
            let conn = self
                .conn
                .lock()
                .map_err(|e| AppError::Other(e.to_string()))?;

            let mut phash_entries: Vec<(String, String)> = Vec::new();
            {
                let mut stmt = conn.prepare(
                    "SELECT id, phash FROM scenes WHERE phash IS NOT NULL AND phash != '' AND COALESCE(is_vaulted, 0) = 0",
                )?;
                let rows = stmt.query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?;
                for row in rows {
                    phash_entries.push(row?);
                }
            }

            let mut oshash_groups: Vec<(String, String)> = Vec::new();
            {
                let mut stmt = conn.prepare(
                    "SELECT oshash, GROUP_CONCAT(id) FROM scenes
                     WHERE oshash IS NOT NULL AND oshash != ''
                     AND COALESCE(is_vaulted, 0) = 0
                     GROUP BY oshash HAVING COUNT(*) > 1",
                )?;
                let rows = stmt.query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?;
                for row in rows {
                    oshash_groups.push(row?);
                }
            }

            (phash_entries, oshash_groups)
        };

        // Phase 2: Compute duplicates without holding the lock.
        let mut groups = Vec::new();

        let clusters =
            crate::library::duplicates::cluster_phash_ids(&phash_entries, phash_threshold);
        for ids in clusters {
            let ids_csv = ids.join(",");
            let scenes = self.scenes_by_ids_from_csv(&ids_csv)?;
            if scenes.len() < 2 {
                continue;
            }
            groups.push(crate::library::duplicates::build_phash_group(
                &phash_entries,
                &ids,
                scenes,
            )?);
        }

        for (oshash, ids_csv) in oshash_groups {
            let scenes = self.scenes_by_ids_from_csv(&ids_csv)?;
            groups.push(DuplicateGroup {
                match_type: "oshash".to_string(),
                hash: oshash,
                scenes,
                max_distance: None,
            });
        }

        Ok(groups)
    }

    pub fn get_scene(&self, scene_id: &str) -> AppResult<Scene> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let row = conn
            .query_row(
                "SELECT id, title, path, thumb, source_url, phash, oshash, duration, channel, notes, width, height, rating, date, studio_name, stash_id, stashdb_updated_at FROM scenes WHERE id = ?1",
                params![scene_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        row.get::<_, Option<String>>(6)?,
                        row.get::<_, Option<u32>>(7)?,
                        row.get::<_, Option<String>>(8)?,
                        row.get::<_, Option<String>>(9)?,
                    row.get::<_, Option<u32>>(10)?,
                    row.get::<_, Option<u32>>(11)?,
                    row.get::<_, Option<u8>>(12)?,
                    row.get::<_, Option<String>>(13)?,
                    row.get::<_, Option<String>>(14)?,
                    row.get::<_, Option<String>>(15)?,
                    row.get::<_, Option<String>>(16)?,
                ))
                },
            )
            .optional()?;
        let Some((
            id,
            title,
            path,
            thumb,
            source_url,
            phash,
            oshash,
            duration,
            channel,
            notes,
            width,
            height,
            rating,
            date,
            studio_name,
            stash_id,
            stashdb_updated_at,
        )) = row
        else {
            return Err(AppError::NotFound(format!("scene {scene_id}")));
        };
        let performers = self.scene_performers(&conn, &id)?;
        let tags = self.scene_tags(&conn, &id)?;
        let file_size = path
            .as_deref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| m.len());
        let content_rating = {
            let raw: Option<String> = conn
                .query_row(
                    "SELECT content_rating FROM scenes WHERE id = ?1",
                    params![id],
                    |row| row.get(0),
                )
                .optional()?;
            crate::models::ContentRating::parse(raw.as_deref().unwrap_or("nsfw"))
        };
        Ok(Scene {
            id,
            title,
            path,
            duration,
            thumb,
            source_url,
            studio_id: None,
            studio_name,
            date,
            rating,
            performers,
            tags,
            channel,
            phash,
            oshash,
            file_size,
            notes,
            width,
            height,
            stash_id,
            stashdb_updated_at,
            content_rating,
        })
    }

    /// Virtual studios derived from `studio_name` falling back to `channel`.
    pub fn list_studios(&self, query: Option<&str>) -> AppResult<Vec<crate::models::Studio>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt = conn.prepare(
            "SELECT name, COUNT(*) as scene_count FROM (
                SELECT TRIM(COALESCE(NULLIF(studio_name, ''), NULLIF(channel, ''))) AS name
                FROM scenes
                WHERE COALESCE(is_vaulted, 0) = 0
             )
             WHERE name IS NOT NULL AND name != ''
             GROUP BY name
             ORDER BY scene_count DESC, name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], |row| {
            let name: String = row.get(0)?;
            let scene_count: i64 = row.get(1)?;
            Ok((name, scene_count))
        })?;
        let q = query
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty());
        let mut out = Vec::new();
        for row in rows {
            let (name, scene_count) = row?;
            if let Some(ref q) = q {
                if !name.to_lowercase().contains(q) {
                    continue;
                }
            }
            out.push(crate::models::Studio {
                id: studio_slug(&name),
                name,
                url: None,
                scene_count: scene_count as u32,
            });
        }
        Ok(out)
    }

    pub fn list_scenes_for_studio(&self, studio_id: &str) -> AppResult<Vec<Scene>> {
        let studios = self.list_studios(None)?;
        let studio = studios
            .into_iter()
            .find(|s| s.id == studio_id)
            .ok_or_else(|| AppError::NotFound(format!("studio not found: {studio_id}")))?;
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt = conn.prepare(
            "SELECT id, title, path, thumb, source_url, duration, channel, file_size, width, height, rating
             FROM scenes
             WHERE COALESCE(is_vaulted, 0) = 0
               AND TRIM(COALESCE(NULLIF(studio_name, ''), NULLIF(channel, ''))) = ?1
             ORDER BY created_at DESC",
        )?;
        let rows: Vec<SceneRow> = stmt
            .query_map(params![studio.name], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                    row.get(9)?,
                    row.get(10)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        let mut scenes = Vec::with_capacity(rows.len());
        for (
            id,
            title,
            path,
            thumb,
            source_url,
            duration,
            channel,
            file_size,
            width,
            height,
            rating,
        ) in rows
        {
            let performers = self.scene_performers(&conn, &id)?;
            let tags = self.scene_tags(&conn, &id)?;
            scenes.push(Scene {
                id,
                title,
                path,
                duration,
                thumb,
                source_url,
                studio_id: Some(studio.id.clone()),
                studio_name: Some(studio.name.clone()),
                date: None,
                rating,
                performers,
                tags,
                channel,
                phash: None,
                oshash: None,
                file_size: file_size.map(|v| v as u64),
                notes: None,
                width,
                height,
                stash_id: None,
                stashdb_updated_at: None,
                content_rating: crate::models::ContentRating::Nsfw,
            });
        }
        Ok(scenes)
    }

    /// Fingerprints + duration for stash-box matching (no filesystem access).
    /// Tuple is (phash, oshash, md5, duration). Only MD5 + OSHASH go over the
    /// wire: our thumbnail phash is Stash-incompatible (base64 vs int64).
    pub fn scene_fingerprints(
        &self,
        scene_id: &str,
    ) -> AppResult<(Option<String>, Option<String>, Option<String>, Option<u32>)> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let row: Option<(Option<String>, Option<String>, Option<String>, Option<u32>)> = conn
            .query_row(
                "SELECT phash, oshash, md5, duration FROM scenes WHERE id = ?1",
                params![scene_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        row.ok_or_else(|| AppError::NotFound(format!("scene {scene_id}")))
    }

    /// Scenes with a file on disk that still need MD5/OSHASH computed
    /// (e.g. hashed by the old SHA-256 implementation, since purged).
    pub fn list_scenes_missing_hashes(&self) -> AppResult<Vec<(String, String)>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt = conn.prepare(
            "SELECT id, path FROM scenes
             WHERE (stash_id IS NULL OR stash_id = '')
             AND path IS NOT NULL AND path != ''
             AND (md5 IS NULL OR oshash IS NULL OR length(oshash) != 16)
             AND COALESCE(is_vaulted, 0) = 0",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    /// Count of the above, for the library banner.
    pub fn count_scenes_missing_hashes(&self) -> AppResult<u32> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM scenes
             WHERE (stash_id IS NULL OR stash_id = '')
             AND path IS NOT NULL AND path != ''
             AND (md5 IS NULL OR oshash IS NULL OR length(oshash) != 16)
             AND COALESCE(is_vaulted, 0) = 0",
            [],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as u32)
    }

    /// Set `studio_name` only when both studio_name and channel are empty (R20).
    pub fn set_scene_studio_if_empty(&self, scene_id: &str, studio: &str) -> AppResult<bool> {
        let studio = studio.trim();
        if studio.is_empty() {
            return Ok(false);
        }
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let changed = conn.execute(
            "UPDATE scenes SET studio_name = ?2
             WHERE id = ?1
               AND (studio_name IS NULL OR TRIM(studio_name) = '')
               AND (channel IS NULL OR TRIM(channel) = '')",
            params![scene_id, studio],
        )?;
        Ok(changed > 0)
    }

    /// Lightweight catalog for alias-aware suggestions (no scene_count / limit).
    pub fn list_performer_alias_catalog(&self) -> AppResult<Vec<(String, Vec<String>)>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt = conn.prepare("SELECT name, aliases FROM performers ORDER BY name")?;
        let rows = stmt.query_map([], |row| {
            let name: String = row.get(0)?;
            let aliases_json: String = row.get(1)?;
            let aliases: Vec<String> = serde_json::from_str(&aliases_json).unwrap_or_default();
            Ok((name, aliases))
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)
    }

    /// Record a StashDB match on a scene (id + denormalized studio/date).
    pub fn set_scene_stash_match(
        &self,
        scene_id: &str,
        stash_id: &str,
        studio_name: Option<&str>,
        date: Option<&str>,
    ) -> AppResult<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let changed = conn.execute(
            "UPDATE scenes SET stash_id = ?2, stashdb_updated_at = ?3,
             studio_name = COALESCE(?4, studio_name), date = COALESCE(?5, date)
             WHERE id = ?1",
            params![scene_id, stash_id, now, studio_name, date],
        )?;
        if changed == 0 {
            return Err(AppError::NotFound(format!("scene {scene_id}")));
        }
        Ok(())
    }

    pub fn set_performer_stash_id(&self, performer_id: &str, stash_id: &str) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "UPDATE performers SET stash_id = ?2 WHERE id = ?1",
            params![performer_id, stash_id],
        )?;
        Ok(())
    }

    /// Upsert a studio row by name; returns the studio id.
    pub fn upsert_studio(
        &self,
        name: &str,
        stash_id: Option<&str>,
        url: Option<&str>,
        image: Option<&str>,
    ) -> AppResult<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(AppError::InvalidInput("studio name is required".into()));
        }
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        if let Some(id) = conn
            .query_row(
                "SELECT id FROM studios WHERE name = ?1",
                params![name],
                |row| row.get::<_, String>(0),
            )
            .optional()?
        {
            conn.execute(
                "UPDATE studios SET stash_id = COALESCE(?2, stash_id), url = COALESCE(?3, url), image = COALESCE(?4, image) WHERE id = ?1",
                params![id, stash_id, url, image],
            )?;
            return Ok(id);
        }
        let id = Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO studios (id, name, stash_id, url, image) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, name, stash_id, url, image],
        )?;
        Ok(id)
    }

    #[allow(dead_code)]
    pub fn performer_stash_id(&self, performer_id: &str) -> AppResult<Option<String>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let stash_id: Option<String> = conn
            .query_row(
                "SELECT stash_id FROM performers WHERE id = ?1",
                params![performer_id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        Ok(stash_id)
    }

    pub fn get_performer(&self, performer_id: &str) -> AppResult<Performer> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let row = conn
            .query_row(
                "SELECT p.id, p.name, p.aliases, p.image, p.favorite, p.cup_size, p.hair_color, p.stash_id,
                        (SELECT COUNT(*) FROM scene_performers sp WHERE sp.performer_id = p.id) as scene_count
                 FROM performers p WHERE p.id = ?1",
                params![performer_id],
                map_performer,
            )
            .optional()?;
        row.ok_or_else(|| AppError::NotFound(format!("performer {performer_id}")))
    }

    /// Merge `source_id` into `keep_id`: reassign scene links, union aliases
    /// (including the source display name), then delete the source performer.
    pub fn merge_performers(
        &self,
        keep_id: &str,
        source_id: &str,
    ) -> AppResult<crate::models::MergePerformersResult> {
        if keep_id == source_id {
            return Err(AppError::InvalidInput(
                "keep and source performer must differ".into(),
            ));
        }
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;

        let keep_exists: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM performers WHERE id = ?1",
                params![keep_id],
                |row| row.get::<_, i64>(0),
            )
            .map(|c| c > 0)?;
        if !keep_exists {
            return Err(AppError::NotFound(format!("performer {keep_id}")));
        }

        let source: Option<(String, Option<String>)> = conn
            .query_row(
                "SELECT name, aliases FROM performers WHERE id = ?1",
                params![source_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((source_name, source_aliases_json)) = source else {
            return Err(AppError::NotFound(format!("performer {source_id}")));
        };

        let scenes_reassigned: u32 = {
            let mut stmt =
                conn.prepare("SELECT scene_id FROM scene_performers WHERE performer_id = ?1")?;
            let scene_ids: Vec<String> = stmt
                .query_map(params![source_id], |row| row.get(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let count = scene_ids.len() as u32;
            for scene_id in &scene_ids {
                conn.execute(
                    "INSERT OR IGNORE INTO scene_performers (scene_id, performer_id) VALUES (?1, ?2)",
                    params![scene_id, keep_id],
                )?;
            }
            conn.execute(
                "DELETE FROM scene_performers WHERE performer_id = ?1",
                params![source_id],
            )?;
            count
        };

        let mut extra_aliases: Vec<String> =
            serde_json::from_str(source_aliases_json.as_deref().unwrap_or("[]"))
                .unwrap_or_default();
        if !source_name.trim().is_empty() {
            extra_aliases.push(source_name);
        }
        drop(conn);
        self.merge_performer_aliases(keep_id, &extra_aliases)?;

        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute("DELETE FROM performers WHERE id = ?1", params![source_id])?;

        Ok(crate::models::MergePerformersResult {
            keep_id: keep_id.to_string(),
            removed_id: source_id.to_string(),
            scenes_reassigned,
        })
    }

    /// Set or clear a tag's parent. Rejects self-parent and missing parents.
    pub fn set_tag_parent(&self, tag_id: &str, parent_id: Option<&str>) -> AppResult<Tag> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;

        let exists: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM tags WHERE id = ?1",
                params![tag_id],
                |row| row.get::<_, i64>(0),
            )
            .map(|c| c > 0)?;
        if !exists {
            return Err(AppError::NotFound(format!("tag {tag_id}")));
        }

        if let Some(pid) = parent_id {
            if pid == tag_id {
                return Err(AppError::InvalidInput(
                    "a tag cannot be its own parent".into(),
                ));
            }
            let parent_exists: bool = conn
                .query_row(
                    "SELECT COUNT(*) FROM tags WHERE id = ?1",
                    params![pid],
                    |row| row.get::<_, i64>(0),
                )
                .map(|c| c > 0)?;
            if !parent_exists {
                return Err(AppError::NotFound(format!("parent tag {pid}")));
            }
            // Reject one-level cycles: parent already points at this tag.
            let parent_of_parent: Option<String> = conn
                .query_row(
                    "SELECT parent_id FROM tags WHERE id = ?1",
                    params![pid],
                    |row| row.get(0),
                )
                .optional()?
                .flatten();
            if parent_of_parent.as_deref() == Some(tag_id) {
                return Err(AppError::InvalidInput(
                    "setting this parent would create a cycle".into(),
                ));
            }
            conn.execute(
                "UPDATE tags SET parent_id = ?2 WHERE id = ?1",
                params![tag_id, pid],
            )?;
        } else {
            conn.execute(
                "UPDATE tags SET parent_id = NULL WHERE id = ?1",
                params![tag_id],
            )?;
        }
        drop(conn);
        self.list_tags()?
            .into_iter()
            .find(|t| t.id == tag_id)
            .ok_or_else(|| AppError::NotFound(format!("tag {tag_id}")))
    }

    /// Normalize alias list: trim, drop empties, case-insensitive dedupe, cap 50.
    fn normalize_alias_list(aliases: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for alias in aliases {
            let alias = alias.trim();
            if alias.is_empty() || out.iter().any(|e| e.eq_ignore_ascii_case(alias)) {
                continue;
            }
            out.push(alias.to_string());
            if out.len() >= 50 {
                break;
            }
        }
        out
    }

    /// Union new aliases into a performer (case-insensitive, ordered, capped).
    pub fn merge_performer_aliases(&self, performer_id: &str, aliases: &[String]) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let current: Option<String> = conn
            .query_row(
                "SELECT aliases FROM performers WHERE id = ?1",
                params![performer_id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        let mut merged: Vec<String> =
            serde_json::from_str(current.as_deref().unwrap_or("[]")).unwrap_or_default();
        for alias in Self::normalize_alias_list(aliases) {
            if merged.iter().any(|e| e.eq_ignore_ascii_case(&alias)) {
                continue;
            }
            merged.push(alias);
            if merged.len() >= 50 {
                break;
            }
        }
        let json = serde_json::to_string(&merged)
            .map_err(|e| AppError::Other(format!("aliases serialize: {e}")))?;
        conn.execute(
            "UPDATE performers SET aliases = ?2 WHERE id = ?1",
            params![performer_id, json],
        )?;
        Ok(())
    }

    /// Replace performer aliases (R24). Empty list clears. Missing performer → NotFound.
    pub fn set_performer_aliases(
        &self,
        performer_id: &str,
        aliases: &[String],
    ) -> AppResult<Vec<String>> {
        let cleaned = Self::normalize_alias_list(aliases);
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let exists: bool = conn
            .query_row(
                "SELECT 1 FROM performers WHERE id = ?1",
                params![performer_id],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if !exists {
            return Err(AppError::NotFound(format!("performer {performer_id}")));
        }
        let json = serde_json::to_string(&cleaned)
            .map_err(|e| AppError::Other(format!("aliases serialize: {e}")))?;
        conn.execute(
            "UPDATE performers SET aliases = ?2 WHERE id = ?1",
            params![performer_id, json],
        )?;
        Ok(cleaned)
    }

    /// Scenes not yet enriched from StashDB that have matchable fingerprints
    /// (MD5/OSHASH — the only hashes stash-box accepts from us). Ordered
    /// newest-first, capped so batch Identify stays bounded.
    pub fn list_unenriched_scenes(&self, limit: u32) -> AppResult<Vec<Scene>> {
        let limit = limit.clamp(1, 100) as i64;
        let ids: Vec<String> = {
            let conn = self
                .conn
                .lock()
                .map_err(|e| AppError::Other(e.to_string()))?;
            let mut stmt = conn.prepare(
                "SELECT id FROM scenes
                 WHERE (stash_id IS NULL OR stash_id = '')
                 AND (md5 IS NOT NULL OR oshash IS NOT NULL)
                 AND COALESCE(is_vaulted, 0) = 0
                 ORDER BY created_at DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit], |row| row.get::<_, String>(0))?;
            let ids: Vec<String> = rows.collect::<Result<Vec<_>, _>>()?;
            ids
        };
        let mut out = Vec::with_capacity(ids.len());
        for id in &ids {
            // Scene may vanish mid-batch (user delete); skip, don't fail.
            if let Ok(scene) = self.get_scene(id) {
                out.push(scene);
            }
        }
        Ok(out)
    }

    /// Count of enrichable scenes (for the library Identify banner).
    pub fn count_unenriched_scenes(&self) -> AppResult<u32> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM scenes
             WHERE (stash_id IS NULL OR stash_id = '')
             AND (md5 IS NOT NULL OR oshash IS NOT NULL)
             AND COALESCE(is_vaulted, 0) = 0",
            [],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as u32)
    }

    pub fn batch_update_scenes(
        &self,
        ids: &[String],
        performers_add: Option<&[String]>,
        tags_add: Option<&[String]>,
        performers_remove: Option<&[String]>,
        tags_remove: Option<&[String]>,
    ) -> AppResult<u32> {
        let mut updated = 0u32;
        for id in ids {
            let scene = self.get_scene(id)?;
            let mut performers = scene.performers;
            if let Some(add) = performers_add {
                for name in add {
                    let name = name.trim();
                    if name.is_empty() {
                        continue;
                    }
                    if !performers.iter().any(|p| p.eq_ignore_ascii_case(name)) {
                        performers.push(name.to_string());
                    }
                }
            }
            if let Some(remove) = performers_remove {
                performers.retain(|p| {
                    !remove
                        .iter()
                        .any(|r| !r.trim().is_empty() && p.eq_ignore_ascii_case(r.trim()))
                });
            }
            let mut tags = scene.tags;
            if let Some(add) = tags_add {
                for name in add {
                    let name = name.trim();
                    if name.is_empty() {
                        continue;
                    }
                    if !tags.iter().any(|t| t.eq_ignore_ascii_case(name)) {
                        tags.push(name.to_string());
                    }
                }
            }
            if let Some(remove) = tags_remove {
                tags.retain(|t| {
                    !remove
                        .iter()
                        .any(|r| !r.trim().is_empty() && t.eq_ignore_ascii_case(r.trim()))
                });
            }
            self.update_scene(
                id,
                None,
                Some(&performers),
                Some(&tags),
                false,
                None,
                None,
                None,
            )?;
            updated += 1;
        }
        Ok(updated)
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
    ) -> AppResult<Scene> {
        let existing = self.get_scene(id)?;
        let new_title = title.unwrap_or(&existing.title);
        let new_notes = notes.unwrap_or(existing.notes.as_deref().unwrap_or(""));
        let new_studio_name = match studio_name {
            None => existing.studio_name.clone(),
            Some(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            }
        };
        let mut new_path = existing.path.clone();

        let mut new_thumb: Option<String> = None;
        if rename_file {
            let old_path = existing
                .path
                .as_deref()
                .ok_or_else(|| AppError::InvalidInput("scene has no file to rename".into()))?;
            let old = std::path::Path::new(old_path);
            if !old.is_file() {
                return Err(AppError::NotFound(format!("file not found: {old_path}")));
            }
            let ext = old.extension().and_then(|e| e.to_str()).unwrap_or("mp4");
            let target = old.with_file_name(format!("{}.{ext}", safe_file_stem(new_title)));
            if target != old {
                // fs::rename silently replaces an existing file; never clobber
                // another video that already has this name.
                if target.exists() {
                    return Err(AppError::InvalidInput(format!(
                        "a file named {} already exists",
                        target.file_name().and_then(|n| n.to_str()).unwrap_or("")
                    )));
                }
                std::fs::rename(old, &target)
                    .map_err(|e| AppError::Other(format!("could not rename {old_path}: {e}")))?;
                new_path = Some(target.to_string_lossy().to_string());
                let _ = crate::library::subtitles::relocate_sidecars(old, &target, false);
                // Keep the `<stem>.jpg` thumbnail sidecar next to the video.
                if let Some(thumb) = existing.thumb.as_deref() {
                    let thumb = std::path::Path::new(thumb);
                    if thumb.parent() == old.parent()
                        && thumb.file_stem() == old.file_stem()
                        && thumb.is_file()
                    {
                        let thumb_ext = thumb.extension().and_then(|e| e.to_str()).unwrap_or("jpg");
                        let thumb_target = target.with_extension(thumb_ext);
                        if !thumb_target.exists() && std::fs::rename(thumb, &thumb_target).is_ok() {
                            new_thumb = Some(thumb_target.to_string_lossy().to_string());
                        }
                    }
                }
            }
        }

        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "UPDATE scenes SET title = ?2, path = COALESCE(?3, path), notes = ?4, rating = COALESCE(?5, rating), thumb = COALESCE(?6, thumb), studio_name = ?7 WHERE id = ?1",
            params![
                id,
                new_title,
                new_path,
                new_notes,
                rating,
                new_thumb,
                new_studio_name
            ],
        )?;
        drop(conn);

        if let Some(p) = performers {
            {
                let conn = self
                    .conn
                    .lock()
                    .map_err(|e| AppError::Other(e.to_string()))?;
                conn.execute(
                    "DELETE FROM scene_performers WHERE scene_id = ?1",
                    params![id],
                )?;
            }
            let conn = self
                .conn
                .lock()
                .map_err(|e| AppError::Other(e.to_string()))?;
            for name in p {
                let pid = Self::upsert_performer_with_conn(&conn, name)?;
                conn.execute(
                    "INSERT OR IGNORE INTO scene_performers (scene_id, performer_id) VALUES (?1, ?2)",
                    params![id, pid],
                )?;
            }
        }

        if let Some(t) = tags {
            {
                let conn = self
                    .conn
                    .lock()
                    .map_err(|e| AppError::Other(e.to_string()))?;
                conn.execute("DELETE FROM scene_tags WHERE scene_id = ?1", params![id])?;
            }
            let conn = self
                .conn
                .lock()
                .map_err(|e| AppError::Other(e.to_string()))?;
            for name in t {
                let tid = Self::upsert_tag_with_conn(&conn, name)?;
                conn.execute(
                    "INSERT OR IGNORE INTO scene_tags (scene_id, tag_id) VALUES (?1, ?2)",
                    params![id, tid],
                )?;
            }
        }

        self.get_scene(id)
    }

    pub fn delete_scene(&self, id: &str, delete_files: bool) -> AppResult<()> {
        let (path, thumb) = {
            let conn = self
                .conn
                .lock()
                .map_err(|e| AppError::Other(e.to_string()))?;
            let row: Option<(Option<String>, Option<String>)> = conn
                .query_row(
                    "SELECT path, thumb FROM scenes WHERE id = ?1",
                    params![id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let Some(row) = row else {
                return Err(AppError::NotFound(format!("scene {id}")));
            };

            let now = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            conn.execute(
                "UPDATE scenes SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
                params![id, now],
            )?;
            row
        };

        let _ = (delete_files, thumb);
        Ok(())
    }

    pub fn restore_scene(&self, id: &str) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let changed = conn.execute(
            "UPDATE scenes SET deleted_at = NULL WHERE id = ?1 AND deleted_at IS NOT NULL",
            params![id],
        )?;
        if changed == 0 {
            return Err(AppError::NotFound(format!("trashed scene {id}")));
        }
        Ok(())
    }

    pub fn scene_deleted_at(&self, id: &str) -> AppResult<Option<String>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let raw: Option<Option<String>> = conn
            .query_row(
                "SELECT deleted_at FROM scenes WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw.flatten())
    }

    pub fn expired_trash_ids(&self, cutoff_rfc3339: &str) -> AppResult<Vec<String>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let mut stmt =
            conn.prepare("SELECT id FROM scenes WHERE deleted_at IS NOT NULL AND deleted_at < ?1")?;
        let rows = stmt.query_map(params![cutoff_rfc3339], |row| row.get::<_, String>(0))?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row?);
        }
        Ok(ids)
    }

    pub fn hard_delete_scene(&self, id: &str) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        conn.execute(
            "DELETE FROM scene_performers WHERE scene_id = ?1",
            params![id],
        )?;
        conn.execute("DELETE FROM scene_tags WHERE scene_id = ?1", params![id])?;
        conn.execute("DELETE FROM watch_history WHERE scene_id = ?1", params![id])?;
        conn.execute("DELETE FROM scenes WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn merge_duplicates(
        &self,
        keep_id: &str,
        remove_ids: &[String],
        delete_files: bool,
    ) -> AppResult<u32> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        let exists: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM scenes WHERE id = ?1",
                params![keep_id],
                |row| row.get::<_, i64>(0),
            )
            .map(|c| c > 0)?;
        if !exists {
            return Err(AppError::NotFound(format!("scene {keep_id}")));
        }

        let mut removed = 0u32;
        drop(conn);
        for id in remove_ids {
            if id == keep_id {
                continue;
            }
            self.delete_scene(id, delete_files)?;
            removed += 1;
        }
        Ok(removed)
    }

    fn scenes_by_ids(&self, conn: &Connection, ids_csv: &str) -> AppResult<Vec<Scene>> {
        let mut scenes = Vec::new();
        for id in ids_csv.split(',') {
            let id = id.trim();
            if id.is_empty() {
                continue;
            }
            if let Some(row) = conn
                .query_row(
                    "SELECT id, title, path, thumb, source_url, channel, file_size, width, height, duration FROM scenes WHERE id = ?1 AND COALESCE(is_vaulted, 0) = 0",
                    params![id],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, Option<String>>(2)?,
                            row.get::<_, Option<String>>(3)?,
                            row.get::<_, Option<String>>(4)?,
                            row.get::<_, Option<String>>(5)?,
                            row.get::<_, Option<i64>>(6)?,
                            row.get::<_, Option<u32>>(7)?,
                            row.get::<_, Option<u32>>(8)?,
                            row.get::<_, Option<u32>>(9)?,
                        ))
                    },
                )
                .optional()?
            {
                let (id, title, path, thumb, source_url, channel, file_size, width, height, duration) =
                    row;
                let performers = self.scene_performers(conn, &id)?;
                let tags = self.scene_tags(conn, &id)?;
                scenes.push(Scene {
                    id,
                    title,
                    path,
                    duration,
                    thumb,
                    source_url,
                    studio_id: None,
                    studio_name: None,
                    date: None,
                    stash_id: None,
                    stashdb_updated_at: None,
                content_rating: crate::models::ContentRating::Nsfw,
                    rating: None,
                    performers,
                    tags,
                    channel,
                    phash: None,
                    oshash: None,
                    file_size: file_size.map(|v| v as u64),
                    notes: None,
                    width,
                    height,
                });
            }
        }
        Ok(scenes)
    }

    /// Like `scenes_by_ids` but acquires the lock internally — for use outside the lock.
    fn scenes_by_ids_from_csv(&self, ids_csv: &str) -> AppResult<Vec<Scene>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| AppError::Other(e.to_string()))?;
        self.scenes_by_ids(&conn, ids_csv)
    }
}

fn map_performer(row: &rusqlite::Row<'_>) -> rusqlite::Result<Performer> {
    let aliases_json: String = row.get(2)?;
    let aliases: Vec<String> = serde_json::from_str(&aliases_json).unwrap_or_default();
    Ok(Performer {
        id: row.get(0)?,
        name: row.get(1)?,
        aliases,
        image: row.get(3)?,
        favorite: row.get::<_, i32>(4)? != 0,
        cup_size: row.get(5)?,
        hair_color: row.get(6)?,
        stash_id: row.get(7).unwrap_or(None),
        scene_count: row.get(8)?,
    })
}

fn map_download_job_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DownloadJob> {
    let status_str: String = row.get(3)?;
    Ok(DownloadJob {
        id: row.get(0)?,
        url: row.get(1)?,
        adapter: row.get(2)?,
        status: parse_status(&status_str),
        progress: row.get(4)?,
        output_path: row.get(5)?,
        error: row.get(6)?,
        title: row.get(7)?,
        created_at: row.get(8)?,
        retry_count: row.get(9)?,
        last_retry_at: row.get(10)?,
        sort_order: row.get(11)?,
        start_after: row.get(12)?,
        queue_position: None,
    })
}

fn parse_status(s: &str) -> DownloadStatus {
    match s.to_lowercase().as_str() {
        "active" => DownloadStatus::Active,
        "paused" => DownloadStatus::Paused,
        // Debug-lowercase writes "waitingforwifi"; accept snake_case too.
        "waitingforwifi" | "waiting_for_wifi" => DownloadStatus::WaitingForWifi,
        "completed" => DownloadStatus::Completed,
        "failed" => DownloadStatus::Failed,
        "cancelled" => DownloadStatus::Cancelled,
        _ => DownloadStatus::Pending,
    }
}

/// File-name stem for "rename file to match title": ASCII letters, digits,
/// `-` and `_` kept, everything else `_`, spaces collapsed to `_`.
fn safe_file_stem(title: &str) -> String {
    let safe: String = title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe = safe.trim().replace(' ', "_");
    if safe.is_empty() {
        "untitled".to_string()
    } else {
        safe
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::SceneSort;
    use tempfile::tempdir;

    fn test_scene(db: &Database, title: &str, source_url: Option<&str>) -> String {
        db.insert_scene(
            title,
            None,
            source_url,
            &[],
            &[],
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    }

    #[test]
    fn vaulted_scenes_are_hidden_from_listings() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let visible = test_scene(&db, "Visible clip", None);
        let hidden = test_scene(&db, "Secret clip", None);
        assert_eq!(
            db.list_scenes(None, SceneSort::Newest, None, None)
                .unwrap()
                .len(),
            2
        );

        let vault_path = dir.path().join("vault_media").join("secret.mp4");
        db.mark_scene_vaulted(
            &hidden,
            vault_path.to_str().unwrap(),
            Some("/library/secret.mp4"),
        )
        .unwrap();

        // Plain listing, FTS search and id lookup all skip vaulted rows.
        let scenes = db.list_scenes(None, SceneSort::Newest, None, None).unwrap();
        assert_eq!(scenes.len(), 1);
        assert_eq!(scenes[0].id, visible);
        assert!(db
            .list_scenes(Some("Secret"), SceneSort::Newest, None, None)
            .unwrap()
            .is_empty());

        // The vault listing sees it, with the original location for restore.
        assert_eq!(db.count_vaulted_scenes().unwrap(), 1);
        let vaulted = db.list_vaulted_scenes(None, None).unwrap();
        assert_eq!(vaulted.len(), 1);
        assert_eq!(vaulted[0].id, hidden);
        assert_eq!(
            vaulted[0].original_path.as_deref(),
            Some("/library/secret.mp4")
        );
        assert!(db.is_scene_vaulted(&hidden).unwrap());

        // Restoring brings it back into normal listings.
        db.mark_scene_unvaulted(&hidden, "/library/secret.mp4")
            .unwrap();
        assert_eq!(
            db.list_scenes(None, SceneSort::Newest, None, None)
                .unwrap()
                .len(),
            2
        );
        assert!(!db.is_scene_vaulted(&hidden).unwrap());
        assert_eq!(db.count_vaulted_scenes().unwrap(), 0);
    }

    #[test]
    fn rename_file_moves_thumb_and_never_overwrites() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let video = dir.path().join("abc123.mp4");
        let thumb = dir.path().join("abc123.jpg");
        std::fs::write(&video, b"v").unwrap();
        std::fs::write(&thumb, b"t").unwrap();
        let id = db
            .insert_scene(
                "abc123",
                Some(video.to_str().unwrap()),
                None,
                &[],
                &[],
                Some(thumb.to_str().unwrap()),
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();

        let scene = db
            .update_scene(&id, Some("My Clip!"), None, None, true, None, None, None)
            .unwrap();
        let renamed = dir.path().join("My_Clip_.mp4");
        assert_eq!(scene.path.as_deref(), renamed.to_str());
        assert!(renamed.is_file() && !video.exists());
        assert!(dir.path().join("My_Clip_.jpg").is_file());

        // A second scene renamed to the same title must not clobber the first.
        let other = dir.path().join("other.mp4");
        std::fs::write(&other, b"o").unwrap();
        let id2 = db
            .insert_scene(
                "other",
                Some(other.to_str().unwrap()),
                None,
                &[],
                &[],
                None,
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();
        let err = db
            .update_scene(&id2, Some("My Clip!"), None, None, true, None, None, None)
            .unwrap_err();
        assert!(err.to_string().contains("already exists"));
        assert_eq!(std::fs::read(&renamed).unwrap(), b"v");
        assert!(other.is_file());
    }

    #[test]
    fn watch_progress_round_trip() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let id = test_scene(&db, "s1", None);

        assert!(db.get_watch_progress(&id).unwrap().is_none());
        db.record_watch_progress(&id, 42.5, 100.0, false, "2026-09-06T00:00:00Z")
            .unwrap();
        let got = db.get_watch_progress(&id).unwrap().unwrap();
        assert_eq!(got.scene_id, id);
        assert!((got.position_secs - 42.5).abs() < f64::EPSILON);
        assert!(!got.watched);

        // Upsert overwrites.
        db.record_watch_progress(&id, 95.0, 100.0, true, "2026-09-06T00:01:00Z")
            .unwrap();
        let got = db.get_watch_progress(&id).unwrap().unwrap();
        assert!((got.position_secs - 95.0).abs() < f64::EPSILON);
        assert!(got.watched);

        let all = db.list_watch_progress().unwrap();
        assert_eq!(all.len(), 1);
    }

    #[test]
    fn mark_watched_resets_position_on_unwatch() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let id = test_scene(&db, "s1", None);
        let now = "2026-09-06T00:00:00Z";

        db.record_watch_progress(&id, 50.0, 100.0, false, now)
            .unwrap();
        assert_eq!(db.mark_watched(&[id.clone()], true, now).unwrap(), 1);
        let got = db.get_watch_progress(&id).unwrap().unwrap();
        assert!(got.watched);
        // Marking watched keeps the stored position.
        assert!((got.position_secs - 50.0).abs() < f64::EPSILON);

        assert_eq!(db.mark_watched(&[id.clone()], false, now).unwrap(), 1);
        let got = db.get_watch_progress(&id).unwrap().unwrap();
        assert!(!got.watched);
        assert!((got.position_secs - 0.0).abs() < f64::EPSILON);

        // Unknown ids are simply not counted.
        assert_eq!(
            db.mark_watched(&["nope".to_string()], true, now).unwrap(),
            0
        );
    }

    #[test]
    fn scene_exists_and_bulk_filter() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let id = test_scene(&db, "s1", None);

        assert!(db.scene_exists(&id).unwrap());
        assert!(!db.scene_exists("missing").unwrap());
        assert!(db.existing_scene_ids(&[]).unwrap().is_empty());
        let found = db
            .existing_scene_ids(&[id.clone(), "missing".to_string()])
            .unwrap();
        assert_eq!(found, vec![id]);
    }

    #[test]
    fn saved_search_crud_and_snapshot() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let saved = db
            .create_saved_search(&crate::models::SaveSearchRequest {
                name: "  test  ".to_string(),
                site_id: "pornhub".to_string(),
                kind: crate::models::BrowseKind::Tag,
                slug: "abc".to_string(),
                orientation: None,
                filters: crate::models::BrowseFilters {
                    sort: Some("mv".into()),
                    exclude: Some("35".into()),
                    period: Some("  ".into()),
                    ..Default::default()
                },
            })
            .unwrap();
        assert_eq!(saved.name, "test");
        // Filters round-trip (blank values dropped).
        let stored = db.get_saved_search(&saved.id).unwrap().unwrap();
        assert_eq!(stored.filters.sort.as_deref(), Some("mv"));
        assert_eq!(stored.filters.exclude.as_deref(), Some("35"));
        assert_eq!(stored.filters.period, None);
        assert!(!saved.auto_queue);
        assert_eq!(saved.new_count, 0);

        // Blank names are rejected.
        assert!(db
            .create_saved_search(&crate::models::SaveSearchRequest {
                name: "   ".to_string(),
                site_id: "pornhub".to_string(),
                kind: crate::models::BrowseKind::Tag,
                slug: "abc".to_string(),
                orientation: None,
                filters: Default::default(),
            })
            .is_err());

        assert_eq!(db.list_saved_searches().unwrap().len(), 1);
        assert!(db.saved_search_keys(&saved.id).unwrap().is_empty());

        db.update_saved_search_check(&saved.id, r#"["u1","u2"]"#, 2, "2026-09-06T00:00:00Z")
            .unwrap();
        assert_eq!(
            db.saved_search_keys(&saved.id).unwrap(),
            vec!["u1".to_string(), "u2".to_string()]
        );

        // Corrupt snapshots degrade to empty (logged, not fatal).
        db.update_saved_search_check(&saved.id, "not-json", 0, "2026-09-06T00:00:00Z")
            .unwrap();
        assert!(db.saved_search_keys(&saved.id).unwrap().is_empty());

        assert!(db.set_saved_search_auto_queue(&saved.id, true).unwrap());
        assert!(db.get_saved_search(&saved.id).unwrap().unwrap().auto_queue);

        assert!(db.dismiss_saved_search_news(&saved.id).unwrap());
        assert_eq!(
            db.get_saved_search(&saved.id).unwrap().unwrap().new_count,
            0
        );

        assert!(db.delete_saved_search(&saved.id).unwrap());
        assert!(!db.delete_saved_search(&saved.id).unwrap());
        assert!(db.list_saved_searches().unwrap().is_empty());
    }

    #[test]
    fn fts5_notes_index_rebuild_m013() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();

        let id = test_scene(&db, "Scene A", None);
        db.update_scene(
            &id,
            None,
            None,
            None,
            false,
            Some("custom notes here"),
            None,
            None,
        )
        .unwrap();

        let results = db
            .list_scenes(
                Some("custom notes"),
                crate::models::SceneSort::Newest,
                None,
                None,
            )
            .unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Scene A");

        let missing = db
            .list_scenes(
                Some("nonexistent_term_xyz"),
                crate::models::SceneSort::Newest,
                None,
                None,
            )
            .unwrap();
        assert!(missing.is_empty());
    }

    #[test]
    fn fts5_notes_index_synced_after_update() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();

        let id = test_scene(&db, "Scene B", None);
        db.update_scene(&id, None, None, None, false, Some("alpha note"), None, None)
            .unwrap();

        let found = db
            .list_scenes(Some("alpha"), crate::models::SceneSort::Newest, None, None)
            .unwrap();
        assert_eq!(found.len(), 1);

        db.update_scene(&id, None, None, None, false, Some("beta note"), None, None)
            .unwrap();

        let found = db
            .list_scenes(Some("alpha"), crate::models::SceneSort::Newest, None, None)
            .unwrap();
        assert!(found.is_empty());

        let found = db
            .list_scenes(Some("beta"), crate::models::SceneSort::Newest, None, None)
            .unwrap();
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn update_scene_studio_name_set_and_clear() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let id = test_scene(&db, "Studio Clip", None);

        let set = db
            .update_scene(
                &id,
                None,
                None,
                None,
                false,
                None,
                None,
                Some("  Brazzers  "),
            )
            .unwrap();
        assert_eq!(set.studio_name.as_deref(), Some("Brazzers"));

        let studios = db.list_studios(None).unwrap();
        assert!(
            studios.iter().any(|s| s.name == "Brazzers"),
            "virtual studios should include set studio_name"
        );

        // None leaves studio_name unchanged.
        let left = db
            .update_scene(
                &id,
                Some("Studio Clip Renamed"),
                None,
                None,
                false,
                None,
                None,
                None,
            )
            .unwrap();
        assert_eq!(left.studio_name.as_deref(), Some("Brazzers"));

        // Empty / whitespace clears.
        let cleared = db
            .update_scene(&id, None, None, None, false, None, None, Some("   "))
            .unwrap();
        assert!(cleared.studio_name.is_none());
        assert!(!db
            .list_studios(None)
            .unwrap()
            .iter()
            .any(|s| s.name == "Brazzers"));
    }

    #[test]
    fn poll_run_record_and_watched_urls() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        assert!(db.last_poll_run().unwrap().is_none());

        db.record_poll_run("2026-09-06T00:00:00Z", 2, 5, 1).unwrap();
        let run = db.last_poll_run().unwrap().unwrap();
        assert_eq!(run.checked, 2);
        assert_eq!(run.queued, 5);
        assert_eq!(run.errors, 1);

        // Only watched scenes with a source URL are listed.
        let watched = test_scene(&db, "w", Some("https://example.com/v/1"));
        let unwatched = test_scene(&db, "u", Some("https://example.com/v/2"));
        let now = "2026-09-06T00:00:00Z";
        db.record_watch_progress(&watched, 95.0, 100.0, true, now)
            .unwrap();
        db.record_watch_progress(&unwatched, 10.0, 100.0, false, now)
            .unwrap();
        assert_eq!(
            db.list_watched_source_urls().unwrap(),
            vec!["https://example.com/v/1".to_string()]
        );
    }

    #[test]
    fn thumb_cache_stats_counts_sidecars() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let lib = dir.path().join("library");
        std::fs::create_dir_all(&lib).unwrap();

        // Missing library dir → zeros, no error.
        let empty = db
            .thumb_cache_stats(lib.join("nope").to_str().unwrap())
            .unwrap();
        assert_eq!(empty.file_count, 0);
        assert_eq!(empty.total_bytes, 0);

        std::fs::write(lib.join("a.jpg"), vec![0u8; 100]).unwrap();
        std::fs::write(lib.join("b.jpeg"), vec![0u8; 50]).unwrap();
        std::fs::write(lib.join("c.mp4"), vec![0u8; 1000]).unwrap();

        let stats = db.thumb_cache_stats(lib.to_str().unwrap()).unwrap();
        assert_eq!(stats.file_count, 2);
        assert_eq!(stats.total_bytes, 150);

        let combined = db.library_storage_stats(lib.to_str().unwrap()).unwrap();
        assert_eq!(combined.thumb_cache.file_count, 2);
        assert_eq!(combined.thumb_cache.total_bytes, 150);
        assert_eq!(combined.orphans.len(), 2);
    }

    #[test]
    fn performer_attributes_round_trip_and_filter() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();

        let alice = db.upsert_performer("Alice").unwrap();
        let betty = db.upsert_performer("Betty").unwrap();

        // Unset by default.
        let all = db.list_performers(None, None, None).unwrap();
        assert_eq!(all.len(), 2);
        assert!(all
            .iter()
            .all(|p| p.cup_size.is_none() && p.hair_color.is_none()));

        db.update_performer_attributes(&alice, Some("DD"), Some("brunette"))
            .unwrap();
        db.update_performer_attributes(&betty, Some("C"), Some("blonde"))
            .unwrap();

        // Alias normalization: E and DD/E map to DD.
        let carol = db.upsert_performer("Carol").unwrap();
        db.update_performer_attributes(&carol, Some("E"), Some("Black"))
            .unwrap();

        let dd = db.list_performers(None, Some("DD"), None).unwrap();
        assert_eq!(dd.len(), 2);

        let brunettes = db.list_performers(None, None, Some("brunette")).unwrap();
        assert_eq!(brunettes.len(), 1);
        assert_eq!(brunettes[0].name, "Alice");

        // Clearing works (empty string -> NULL).
        db.update_performer_attributes(&alice, Some(""), Some(""))
            .unwrap();
        let cleared = db
            .list_performers(Some("Alice"), None, None)
            .unwrap()
            .pop()
            .unwrap();
        assert!(cleared.cup_size.is_none() && cleared.hair_color.is_none());

        // Invalid values are rejected, unknown ids too.
        assert!(db
            .update_performer_attributes(&alice, Some("ZZZ"), None)
            .is_err());
        assert!(db
            .update_performer_attributes(&alice, None, Some("green"))
            .is_err());
        assert!(db
            .update_performer_attributes("missing-id", Some("D"), None)
            .is_err());
    }

    #[test]
    fn scene_filter_by_performer_cup_and_hair() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();

        let alice = db.upsert_performer("Alice").unwrap();
        let betty = db.upsert_performer("Betty").unwrap();
        db.update_performer_attributes(&alice, Some("DD"), Some("brunette"))
            .unwrap();
        db.update_performer_attributes(&betty, Some("C"), Some("blonde"))
            .unwrap();

        db.insert_scene(
            "scene-alice",
            None,
            None,
            &["Alice".to_string()],
            &[],
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        db.insert_scene(
            "scene-betty",
            None,
            None,
            &["Betty".to_string()],
            &[],
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();

        let dd = db
            .list_scenes_with_filter(
                &crate::models::SceneFilter {
                    performer_cup: Some("DD".to_string()),
                    ..Default::default()
                },
                None,
                None,
            )
            .unwrap();
        assert_eq!(dd.len(), 1);
        assert_eq!(dd[0].title, "scene-alice");

        let blonde = db
            .list_scenes_with_filter(
                &crate::models::SceneFilter {
                    performer_hair: Some("blonde".to_string()),
                    ..Default::default()
                },
                None,
                None,
            )
            .unwrap();
        assert_eq!(blonde.len(), 1);
        assert_eq!(blonde[0].title, "scene-betty");

        // Combined cup + hair narrows to one; mismatched combo is empty.
        let both = db
            .list_scenes_with_filter(
                &crate::models::SceneFilter {
                    performer_cup: Some("DD".to_string()),
                    performer_hair: Some("brunette".to_string()),
                    ..Default::default()
                },
                None,
                None,
            )
            .unwrap();
        assert_eq!(both.len(), 1);

        let mismatch = db
            .list_scenes_with_filter(
                &crate::models::SceneFilter {
                    performer_cup: Some("DD".to_string()),
                    performer_hair: Some("blonde".to_string()),
                    ..Default::default()
                },
                None,
                None,
            )
            .unwrap();
        assert!(mismatch.is_empty());
    }

    #[test]
    fn batch_update_add_and_remove_is_idempotent() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let id = db
            .insert_scene(
                "bulk-clip",
                None,
                None,
                &["Alice".into(), "Bob".into()],
                &["tagA".into(), "tagB".into()],
                None,
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();

        let add = vec!["alice".to_string(), "Carol".to_string()];
        let tags_add = vec!["TagA".to_string(), "tagC".to_string()];
        assert_eq!(
            db.batch_update_scenes(&[id.clone()], Some(&add), Some(&tags_add), None, None)
                .unwrap(),
            1
        );
        let scene = db.get_scene(&id).unwrap();
        assert_eq!(scene.performers.len(), 3);
        assert!(scene.performers.iter().any(|p| p == "Carol"));
        assert_eq!(scene.tags.len(), 3);
        assert!(scene.tags.iter().any(|t| t == "tagC"));

        let remove = vec!["BOB".to_string(), "missing".to_string()];
        let tags_remove = vec!["taga".to_string()];
        assert_eq!(
            db.batch_update_scenes(&[id.clone()], None, None, Some(&remove), Some(&tags_remove),)
                .unwrap(),
            1
        );
        let scene = db.get_scene(&id).unwrap();
        assert!(!scene
            .performers
            .iter()
            .any(|p| p.eq_ignore_ascii_case("bob")));
        assert!(scene.performers.iter().any(|p| p == "Alice"));
        assert!(scene.performers.iter().any(|p| p == "Carol"));
        assert!(!scene.tags.iter().any(|t| t.eq_ignore_ascii_case("taga")));
        assert!(scene.tags.iter().any(|t| t == "tagB"));

        // Second remove is a no-op (idempotent).
        assert_eq!(
            db.batch_update_scenes(&[id.clone()], None, None, Some(&remove), Some(&tags_remove),)
                .unwrap(),
            1
        );
        let again = db.get_scene(&id).unwrap();
        assert_eq!(again.performers.len(), scene.performers.len());
        assert_eq!(again.tags.len(), scene.tags.len());
    }

    #[test]
    fn merge_performers_and_set_tag_parent() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let keep_id = db.upsert_performer("Keep Me").unwrap();
        let source_id = db.upsert_performer("Merge Away").unwrap();
        let scene_id = db
            .insert_scene(
                "Shared",
                None,
                None,
                &["Merge Away".into()],
                &["child".into()],
                None,
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();
        let _ = db
            .insert_scene(
                "ParentTagScene",
                None,
                None,
                &[],
                &["parent".into()],
                None,
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();
        let tags = db.list_tags().unwrap();
        let child = tags.iter().find(|t| t.name == "child").unwrap().clone();
        let parent = tags.iter().find(|t| t.name == "parent").unwrap().clone();

        let result = db.merge_performers(&keep_id, &source_id).unwrap();
        assert_eq!(result.scenes_reassigned, 1);
        let scene = db.get_scene(&scene_id).unwrap();
        assert!(scene.performers.iter().any(|p| p == "Keep Me"));
        assert!(!scene.performers.iter().any(|p| p == "Merge Away"));
        assert!(db.get_performer(&source_id).is_err());

        let updated = db.set_tag_parent(&child.id, Some(&parent.id)).unwrap();
        assert_eq!(updated.parent_id.as_deref(), Some(parent.id.as_str()));
        let cleared = db.set_tag_parent(&child.id, None).unwrap();
        assert!(cleared.parent_id.is_none());
    }

    #[test]
    fn set_performer_aliases_replaces_and_clears() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let id = db.upsert_performer("Jane Doe").unwrap();

        let set = db
            .set_performer_aliases(
                &id,
                &[
                    "  Jane  ".into(),
                    "jane".into(),
                    "JD".into(),
                    "".into(),
                    "  ".into(),
                ],
            )
            .unwrap();
        assert_eq!(set, vec!["Jane".to_string(), "JD".to_string()]);
        let performer = db.get_performer(&id).unwrap();
        assert_eq!(performer.aliases, set);

        let cleared = db.set_performer_aliases(&id, &[]).unwrap();
        assert!(cleared.is_empty());
        assert!(db.get_performer(&id).unwrap().aliases.is_empty());

        let err = db
            .set_performer_aliases("missing", &["x".into()])
            .unwrap_err();
        assert!(err.to_string().contains("missing"));
    }

    #[test]
    fn set_scene_resolution_overwrites_existing() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let id = test_scene(&db, "Res clip", None);
        db.set_scene_resolution(&id, 1920, 1080).unwrap();
        let scene = db.get_scene(&id).unwrap();
        assert_eq!(scene.width, Some(1920));
        assert_eq!(scene.height, Some(1080));

        db.set_scene_resolution(&id, 1280, 720).unwrap();
        let updated = db.get_scene(&id).unwrap();
        assert_eq!(updated.width, Some(1280));
        assert_eq!(updated.height, Some(720));

        // Fill-only helper must not clobber a downscale.
        db.update_scene_resolution(&id, 640, 360).unwrap();
        let still = db.get_scene(&id).unwrap();
        assert_eq!(still.width, Some(1280));
        assert_eq!(still.height, Some(720));
    }

    #[test]
    fn orphan_sidecars_skip_owned_thumbs() {
        use crate::library::thumbnail::{lq_path_for_thumb, storyboard_path_for_video};
        use std::fs;

        let dir = tempdir().unwrap();
        let lib = dir.path().join("lib");
        fs::create_dir_all(&lib).unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();

        let video = lib.join("clip.mp4");
        fs::write(&video, b"vid").unwrap();
        let thumb = video.with_extension("jpg");
        fs::write(&thumb, b"jpg").unwrap();
        let lq = lq_path_for_thumb(&thumb);
        fs::write(&lq, b"lq").unwrap();
        let board = storyboard_path_for_video(&video);
        fs::write(&board, b"board").unwrap();
        let stray = lib.join("stray.jpg");
        fs::write(&stray, b"orphan").unwrap();

        let _id = db
            .insert_scene(
                "Owned",
                Some(video.to_str().unwrap()),
                None,
                &[],
                &[],
                Some(thumb.to_str().unwrap()),
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();

        let orphans = db.list_orphan_sidecars(lib.to_str().unwrap()).unwrap();
        let paths: Vec<_> = orphans.iter().map(|o| o.path.as_str()).collect();
        assert!(!paths.iter().any(|p| p.ends_with("clip.jpg")));
        assert!(!paths.iter().any(|p| p.contains("clip.lq.jpg")));
        assert!(!paths.iter().any(|p| p.contains("storyboard")));
        assert!(
            paths.iter().any(|p| p.ends_with("stray.jpg")),
            "stray orphan missing: {paths:?}"
        );
    }

    #[test]
    fn start_after_due_respects_future_and_past() {
        let now = DateTime::parse_from_rfc3339("2026-06-01T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert!(download_start_after_due(None, now));
        assert!(download_start_after_due(Some(""), now));
        assert!(download_start_after_due(Some("not-a-timestamp"), now));
        assert!(download_start_after_due(Some("2026-06-01T11:59:00Z"), now));
        assert!(!download_start_after_due(Some("2026-06-01T12:00:01Z"), now));
    }

    #[test]
    fn deferred_job_is_skipped_until_due() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let deferred = db
            .insert_download_job(
                "https://example.com/later",
                "generic_ytdlp",
                Some("later"),
                None,
                None,
            )
            .unwrap();
        let ready = db
            .insert_download_job(
                "https://example.com/now",
                "generic_ytdlp",
                Some("now"),
                None,
                None,
            )
            .unwrap();
        let future = (Utc::now() + chrono::Duration::hours(2))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        db.set_download_start_after(&deferred.id, Some(&future))
            .unwrap();

        let claimed = db.claim_next_pending_download().unwrap().unwrap();
        assert_eq!(
            claimed.id, ready.id,
            "a deferred front-of-queue job must not block a later due job"
        );

        db.set_download_start_after(&deferred.id, None).unwrap();
        let claimed2 = db.claim_next_pending_download().unwrap().unwrap();
        assert_eq!(claimed2.id, deferred.id);
        assert!(claimed2.start_after.is_none());
    }

    #[test]
    fn past_start_after_is_claimable() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let job = db
            .insert_download_job(
                "https://example.com/due",
                "generic_ytdlp",
                Some("due"),
                None,
                None,
            )
            .unwrap();
        let past = (Utc::now() - chrono::Duration::minutes(1))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        db.set_download_start_after(&job.id, Some(&past)).unwrap();
        let claimed = db.claim_next_pending_download().unwrap().unwrap();
        assert_eq!(claimed.id, job.id);
    }

    #[test]
    fn content_rating_filter_hides_higher_ratings() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let sfw = test_scene(&db, "safe", None);
        let explicit = test_scene(&db, "hard", None);
        db.set_scene_content_rating(&sfw, crate::models::ContentRating::Sfw)
            .unwrap();
        db.set_scene_content_rating(&explicit, crate::models::ContentRating::Explicit)
            .unwrap();

        let only_sfw = db
            .list_scenes_with_filter(
                &crate::models::SceneFilter {
                    max_content_rating: Some(crate::models::ContentRating::Sfw),
                    ..Default::default()
                },
                None,
                None,
            )
            .unwrap();
        assert_eq!(only_sfw.len(), 1);
        assert_eq!(only_sfw[0].id, sfw);
        assert_eq!(
            db.get_scene(&explicit).unwrap().content_rating,
            crate::models::ContentRating::Explicit
        );
    }

    #[test]
    fn soft_delete_hides_scene_until_restore() {
        let dir = tempdir().unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let id = test_scene(&db, "gone", None);
        db.delete_scene(&id, false).unwrap();
        let listed = db.list_scenes(None, SceneSort::Newest, None, None).unwrap();
        assert!(listed.iter().all(|scene| scene.id != id));
        db.restore_scene(&id).unwrap();
        let listed = db.list_scenes(None, SceneSort::Newest, None, None).unwrap();
        assert!(listed.iter().any(|scene| scene.id == id));
    }
}
