//! Shared migration runner, applied ledger, and SQLite integrity check.
//!
//! `Database::new` and the `archhive-db` CLI both call [`run_migrations`].

use super::migrations::{
    MIGRATION_001, MIGRATION_002, MIGRATION_003, MIGRATION_004, MIGRATION_005, MIGRATION_006,
    MIGRATION_007, MIGRATION_008, MIGRATION_009, MIGRATION_010, MIGRATION_011, MIGRATION_012,
    MIGRATION_013, MIGRATION_014, MIGRATION_015, MIGRATION_016, MIGRATION_017, MIGRATION_018,
    MIGRATION_019, MIGRATION_020, MIGRATION_021, MIGRATION_022, MIGRATION_023, MIGRATION_024,
    MIGRATION_025,
};
use crate::error::{AppError, AppResult};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashSet;
use std::path::PathBuf;

/// Latest schema migration id (backup manifests + CLI status).
pub const CURRENT_MIGRATION_ID: &str = "025";

const LEDGER_DDL: &str = r#"
CREATE TABLE IF NOT EXISTS schema_migrations (
    id TEXT PRIMARY KEY,
    applied_at TEXT NOT NULL
);
"#;

/// How we detect that a migration is already present on a pre-ledger database.
#[derive(Debug, Clone, Copy)]
pub enum AppliedIf {
    /// `CREATE … IF NOT EXISTS` batch — detect via table presence.
    TableExists(&'static str),
    /// `ALTER TABLE … ADD COLUMN` — detect via column presence.
    ColumnExists {
        table: &'static str,
        column: &'static str,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub id: &'static str,
    pub sql: &'static str,
    pub applied_if: AppliedIf,
    /// Extra Rust work after the SQL batch when this migration newly applies.
    pub post_apply: PostApply,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostApply {
    None,
    /// Backfill `download_jobs.sort_order` by `created_at` (MIGRATION_022).
    BackfillDownloadSortOrder,
}

#[derive(Debug, Clone)]
pub struct MigrationReport {
    pub applied: Vec<String>,
    pub skipped: Vec<String>,
    pub current: String,
    pub ledger_bootstrapped: bool,
}

#[derive(Debug, Clone)]
pub struct MigrationStatus {
    pub db_path: Option<PathBuf>,
    pub applied: Vec<String>,
    pub pending: Vec<String>,
    pub current: String,
    /// Ledger table is empty while schema heuristics already look applied —
    /// run `migrate` once to record ids without re-running SQL.
    pub needs_ledger_bootstrap: bool,
}

pub fn migrations() -> &'static [Migration] {
    static MIGRATIONS: &[Migration] = &[
        Migration {
            id: "001",
            sql: MIGRATION_001,
            applied_if: AppliedIf::TableExists("app_settings"),
            post_apply: PostApply::None,
        },
        Migration {
            id: "002",
            sql: MIGRATION_002,
            applied_if: AppliedIf::TableExists("site_cookies"),
            post_apply: PostApply::None,
        },
        Migration {
            id: "003",
            sql: MIGRATION_003,
            applied_if: AppliedIf::ColumnExists {
                table: "download_jobs",
                column: "metadata",
            },
            post_apply: PostApply::None,
        },
        Migration {
            id: "004",
            sql: MIGRATION_004,
            applied_if: AppliedIf::ColumnExists {
                table: "scenes",
                column: "channel",
            },
            post_apply: PostApply::None,
        },
        Migration {
            id: "005",
            sql: MIGRATION_005,
            applied_if: AppliedIf::ColumnExists {
                table: "scenes",
                column: "file_size",
            },
            post_apply: PostApply::None,
        },
        Migration {
            id: "006",
            sql: MIGRATION_006,
            applied_if: AppliedIf::ColumnExists {
                table: "scenes",
                column: "notes",
            },
            post_apply: PostApply::None,
        },
        Migration {
            id: "007",
            sql: MIGRATION_007,
            applied_if: AppliedIf::ColumnExists {
                table: "download_jobs",
                column: "retry_count",
            },
            post_apply: PostApply::None,
        },
        Migration {
            id: "008",
            sql: MIGRATION_008,
            applied_if: AppliedIf::ColumnExists {
                table: "scenes",
                column: "width",
            },
            post_apply: PostApply::None,
        },
        Migration {
            id: "009",
            sql: MIGRATION_009,
            applied_if: AppliedIf::TableExists("watch_history"),
            post_apply: PostApply::None,
        },
        Migration {
            id: "010",
            sql: MIGRATION_010,
            applied_if: AppliedIf::TableExists("saved_searches"),
            post_apply: PostApply::None,
        },
        Migration {
            id: "011",
            sql: MIGRATION_011,
            applied_if: AppliedIf::ColumnExists {
                table: "saved_searches",
                column: "auto_queue",
            },
            post_apply: PostApply::None,
        },
        Migration {
            id: "012",
            sql: MIGRATION_012,
            applied_if: AppliedIf::TableExists("watchlist_poll_state"),
            post_apply: PostApply::None,
        },
        Migration {
            id: "013",
            sql: MIGRATION_013,
            applied_if: AppliedIf::ColumnExists {
                table: "scenes_fts",
                column: "notes",
            },
            post_apply: PostApply::None,
        },
        Migration {
            id: "014",
            sql: MIGRATION_014,
            applied_if: AppliedIf::TableExists("collections"),
            post_apply: PostApply::None,
        },
        Migration {
            id: "015",
            sql: MIGRATION_015,
            applied_if: AppliedIf::ColumnExists {
                table: "collections",
                column: "filter_json",
            },
            post_apply: PostApply::None,
        },
        Migration {
            id: "016",
            sql: MIGRATION_016,
            applied_if: AppliedIf::TableExists("browse_cache"),
            post_apply: PostApply::None,
        },
        Migration {
            id: "017",
            sql: MIGRATION_017,
            applied_if: AppliedIf::ColumnExists {
                table: "performers",
                column: "cup_size",
            },
            post_apply: PostApply::None,
        },
        Migration {
            id: "018",
            sql: MIGRATION_018,
            applied_if: AppliedIf::ColumnExists {
                table: "scenes",
                column: "stash_id",
            },
            post_apply: PostApply::None,
        },
        Migration {
            id: "019",
            sql: MIGRATION_019,
            applied_if: AppliedIf::ColumnExists {
                table: "scenes",
                column: "md5",
            },
            post_apply: PostApply::None,
        },
        Migration {
            id: "020",
            sql: MIGRATION_020,
            applied_if: AppliedIf::ColumnExists {
                table: "saved_searches",
                column: "filters",
            },
            post_apply: PostApply::None,
        },
        Migration {
            id: "021",
            sql: MIGRATION_021,
            applied_if: AppliedIf::ColumnExists {
                table: "scenes",
                column: "is_vaulted",
            },
            post_apply: PostApply::None,
        },
        Migration {
            id: "022",
            sql: MIGRATION_022,
            applied_if: AppliedIf::ColumnExists {
                table: "download_jobs",
                column: "sort_order",
            },
            post_apply: PostApply::BackfillDownloadSortOrder,
        },
        Migration {
            id: "023",
            sql: MIGRATION_023,
            applied_if: AppliedIf::ColumnExists {
                table: "download_jobs",
                column: "start_after",
            },
            post_apply: PostApply::None,
        },
        Migration {
            id: "024",
            sql: MIGRATION_024,
            applied_if: AppliedIf::ColumnExists {
                table: "scenes",
                column: "content_rating",
            },
            post_apply: PostApply::None,
        },
        Migration {
            id: "025",
            sql: MIGRATION_025,
            applied_if: AppliedIf::ColumnExists {
                table: "scenes",
                column: "deleted_at",
            },
            post_apply: PostApply::None,
        },
    ];
    MIGRATIONS
}

pub fn column_exists(conn: &Connection, table: &str, column: &str) -> bool {
    let sql = format!("PRAGMA table_info('{table}')");
    let mut stmt = match conn.prepare(&sql) {
        Ok(s) => s,
        Err(_) => return false,
    };
    let names: Vec<String> = match stmt.query_map([], |row| row.get::<_, String>(1)) {
        Ok(rows) => rows.filter_map(|r| r.ok()).collect(),
        Err(_) => return false,
    };
    names.iter().any(|name| name == column)
}

fn table_exists(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type IN ('table','view') AND name = ?1",
        params![table],
        |_| Ok(()),
    )
    .optional()
    .ok()
    .flatten()
    .is_some()
}

fn is_already_present(conn: &Connection, applied_if: AppliedIf) -> bool {
    match applied_if {
        AppliedIf::TableExists(table) => table_exists(conn, table),
        AppliedIf::ColumnExists { table, column } => column_exists(conn, table, column),
    }
}

fn ensure_ledger(conn: &Connection) -> AppResult<()> {
    conn.execute_batch(LEDGER_DDL)?;
    Ok(())
}

fn ledger_ids(conn: &Connection) -> AppResult<HashSet<String>> {
    let mut stmt = conn.prepare("SELECT id FROM schema_migrations")?;
    let ids = stmt
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<HashSet<_>, _>>()?;
    Ok(ids)
}

fn record_applied(conn: &Connection, id: &str) -> AppResult<()> {
    conn.execute(
        "INSERT OR IGNORE INTO schema_migrations (id, applied_at) VALUES (?1, ?2)",
        params![id, Utc::now().to_rfc3339()],
    )?;
    Ok(())
}

fn backfill_download_sort_order(conn: &Connection) -> AppResult<()> {
    let mut stmt = conn.prepare("SELECT id FROM download_jobs ORDER BY created_at ASC, id ASC")?;
    let ids: Vec<String> = stmt
        .query_map([], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for (idx, id) in ids.into_iter().enumerate() {
        conn.execute(
            "UPDATE download_jobs SET sort_order = ?1 WHERE id = ?2",
            params![(idx as i64) + 1, id],
        )?;
    }
    Ok(())
}

fn backfill_stashbox_endpoints(conn: &Connection) -> AppResult<()> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = 'settings'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let mut settings: crate::models::AppSettings = match raw {
        Some(json) => serde_json::from_str(&json).unwrap_or_default(),
        None => crate::models::AppSettings::default(),
    };
    if settings.stashbox_endpoints.is_empty() {
        settings.stashbox_endpoints = crate::models::default_stashbox_endpoints();
        let json = serde_json::to_string(&settings)
            .map_err(|e| AppError::Other(format!("settings serialize: {e}")))?;
        conn.execute(
            "INSERT INTO app_settings (key, value) VALUES ('settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![json],
        )?;
    }
    Ok(())
}

/// Bootstrap the ledger for databases created before `schema_migrations` existed.
/// Marks each migration whose schema heuristic already holds, without re-running SQL.
fn bootstrap_ledger_from_schema(
    conn: &Connection,
    ledger: &mut HashSet<String>,
) -> AppResult<bool> {
    if !ledger.is_empty() {
        return Ok(false);
    }
    // Empty DB (no app_settings yet) — apply normally, no bootstrap.
    if !table_exists(conn, "app_settings") {
        return Ok(false);
    }
    let mut any = false;
    for m in migrations() {
        if is_already_present(conn, m.applied_if) {
            record_applied(conn, m.id)?;
            ledger.insert(m.id.to_string());
            any = true;
        }
    }
    Ok(any)
}

/// Apply pending migrations and maintain the `schema_migrations` ledger.
pub fn run_migrations(conn: &Connection) -> AppResult<MigrationReport> {
    ensure_ledger(conn)?;
    let mut ledger = ledger_ids(conn)?;
    let ledger_bootstrapped = bootstrap_ledger_from_schema(conn, &mut ledger)?;

    let mut applied = Vec::new();
    let mut skipped = Vec::new();

    for m in migrations() {
        if ledger.contains(m.id) {
            skipped.push(m.id.to_string());
            continue;
        }

        // Schema already has the change (partial ledger / race) — record only.
        if is_already_present(conn, m.applied_if) {
            record_applied(conn, m.id)?;
            ledger.insert(m.id.to_string());
            skipped.push(m.id.to_string());
            continue;
        }

        conn.execute_batch(m.sql)?;
        if m.post_apply == PostApply::BackfillDownloadSortOrder {
            backfill_download_sort_order(conn)?;
        }
        record_applied(conn, m.id)?;
        ledger.insert(m.id.to_string());
        applied.push(m.id.to_string());
    }

    backfill_stashbox_endpoints(conn)?;

    Ok(MigrationReport {
        applied,
        skipped,
        current: CURRENT_MIGRATION_ID.to_string(),
        ledger_bootstrapped,
    })
}

/// Report applied vs pending. Creates the ledger table if missing but does not
/// insert rows (bootstrap writes happen in [`run_migrations`]).
pub fn migration_status(conn: &Connection) -> AppResult<MigrationStatus> {
    ensure_ledger(conn)?;
    let ledger = ledger_ids(conn)?;
    let ledger_empty = ledger.is_empty() && table_exists(conn, "app_settings");

    let mut applied = Vec::new();
    let mut pending = Vec::new();
    for m in migrations() {
        if ledger.contains(m.id) || is_already_present(conn, m.applied_if) {
            applied.push(m.id.to_string());
        } else {
            pending.push(m.id.to_string());
        }
    }

    Ok(MigrationStatus {
        db_path: None,
        applied,
        pending,
        current: CURRENT_MIGRATION_ID.to_string(),
        needs_ledger_bootstrap: ledger_empty,
    })
}

/// `PRAGMA integrity_check` — Ok when the single result row is `"ok"`.
pub fn integrity_check(conn: &Connection) -> AppResult<()> {
    let mut stmt = conn.prepare("PRAGMA integrity_check")?;
    let rows: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if rows.len() == 1 && rows[0].eq_ignore_ascii_case("ok") {
        return Ok(());
    }
    Err(AppError::Other(format!(
        "integrity_check failed: {}",
        rows.join("; ")
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn fresh_db_applies_all_and_is_idempotent() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("archhive.db");
        let conn = Connection::open(&path).unwrap();

        let report = run_migrations(&conn).unwrap();
        // 001 already creates scenes_fts with `notes`, so 013 is recorded as
        // already-present (same as the old Database::new gate) rather than re-run.
        assert_eq!(
            report.applied.len() + report.skipped.len(),
            migrations().len()
        );
        assert!(!report.applied.is_empty());
        assert!(!report.ledger_bootstrapped);
        assert_eq!(report.current, CURRENT_MIGRATION_ID);
        assert!(column_exists(&conn, "download_jobs", "sort_order"));
        assert!(column_exists(&conn, "download_jobs", "start_after"));
        assert!(column_exists(&conn, "scenes", "content_rating"));
        assert!(column_exists(&conn, "scenes", "deleted_at"));
        assert!(table_exists(&conn, "schema_migrations"));
        let ledger = ledger_ids(&conn).unwrap();
        assert_eq!(ledger.len(), migrations().len());

        let again = run_migrations(&conn).unwrap();
        assert!(again.applied.is_empty());
        assert_eq!(again.skipped.len(), migrations().len());

        let status = migration_status(&conn).unwrap();
        assert!(status.pending.is_empty());
        assert_eq!(status.applied.len(), migrations().len());
        assert!(!status.needs_ledger_bootstrap);
        integrity_check(&conn).unwrap();
    }

    #[test]
    fn bootstraps_ledger_on_preexisting_schema() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("archhive.db");
        let conn = Connection::open(&path).unwrap();
        // Simulate a fully migrated pre-ledger DB (run SQL without ledger).
        for m in migrations() {
            if !is_already_present(&conn, m.applied_if) {
                conn.execute_batch(m.sql).unwrap();
                if m.post_apply == PostApply::BackfillDownloadSortOrder {
                    backfill_download_sort_order(&conn).unwrap();
                }
            }
        }
        assert!(!table_exists(&conn, "schema_migrations"));

        let report = run_migrations(&conn).unwrap();
        assert!(report.ledger_bootstrapped);
        assert!(report.applied.is_empty());
        assert_eq!(report.skipped.len(), migrations().len());

        let status = migration_status(&conn).unwrap();
        assert!(status.pending.is_empty());
        integrity_check(&conn).unwrap();
    }
}
