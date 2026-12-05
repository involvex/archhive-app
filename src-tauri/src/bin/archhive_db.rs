//! Offline SQLite migration runner and integrity check (no Tauri app start).
//!
//! Usage:
//!   archhive-db status  --db <path/to/archhive.db>
//!   archhive-db migrate --db <path>
//!   archhive-db check   --db <path>
//!   archhive-db <cmd>   --data-dir <dir>   # uses <dir>/archhive.db

use archhive_app_lib::db::{integrity_check, migration_status, run_migrations};
use rusqlite::Connection;
use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!(
        "Usage: archhive-db <status|migrate|check> (--db <file> | --data-dir <dir>)\n\n\
         status   Show applied / pending migrations\n\
         migrate  Apply pending migrations (creates ledger if needed)\n\
         check    Run PRAGMA integrity_check (exit 1 on failure)"
    );
    ExitCode::from(2)
}

fn resolve_db_path(args: &[String]) -> Result<PathBuf, String> {
    let mut db: Option<PathBuf> = None;
    let mut data_dir: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--db" => {
                i += 1;
                let p = args
                    .get(i)
                    .ok_or_else(|| "missing value for --db".to_string())?;
                db = Some(PathBuf::from(p));
            }
            "--data-dir" => {
                i += 1;
                let p = args
                    .get(i)
                    .ok_or_else(|| "missing value for --data-dir".to_string())?;
                data_dir = Some(PathBuf::from(p));
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown flag: {other}"));
            }
            _ => return Err(format!("unexpected argument: {}", args[i])),
        }
        i += 1;
    }
    match (db, data_dir) {
        (Some(p), None) => Ok(p),
        (None, Some(dir)) => Ok(dir.join("archhive.db")),
        (Some(_), Some(_)) => Err("pass only one of --db or --data-dir".into()),
        (None, None) => Err("required: --db <file> or --data-dir <dir>".into()),
    }
}

fn open_db(path: &Path) -> Result<Connection, String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create_dir_all {}: {e}", parent.display()))?;
        }
    }
    Connection::open(path).map_err(|e| format!("open {}: {e}", path.display()))
}

fn main() -> ExitCode {
    let mut args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        return usage();
    }
    let cmd = args.remove(0);
    let db_path = match resolve_db_path(&args) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            return usage();
        }
    };

    let conn = match open_db(&db_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };

    match cmd.as_str() {
        "status" => match migration_status(&conn) {
            Ok(mut status) => {
                status.db_path = Some(db_path.clone());
                println!("db: {}", db_path.display());
                println!("current: {}", status.current);
                println!("applied: {}", status.applied.join(", "));
                println!(
                    "pending: {}",
                    if status.pending.is_empty() {
                        "(none)".to_string()
                    } else {
                        status.pending.join(", ")
                    }
                );
                if status.needs_ledger_bootstrap {
                    println!("note: ledger empty — run migrate to record applied ids");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("status failed: {e}");
                ExitCode::from(1)
            }
        },
        "migrate" => match run_migrations(&conn) {
            Ok(report) => {
                println!("db: {}", db_path.display());
                println!("current: {}", report.current);
                println!(
                    "applied: {}",
                    if report.applied.is_empty() {
                        "(none)".to_string()
                    } else {
                        report.applied.join(", ")
                    }
                );
                println!("skipped: {}", report.skipped.len());
                if report.ledger_bootstrapped {
                    println!("note: ledger bootstrapped from existing schema");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("migrate failed: {e}");
                ExitCode::from(1)
            }
        },
        "check" => match integrity_check(&conn) {
            Ok(()) => {
                println!("ok");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::from(1)
            }
        },
        _ => {
            eprintln!("unknown command: {cmd}");
            usage()
        }
    }
}
