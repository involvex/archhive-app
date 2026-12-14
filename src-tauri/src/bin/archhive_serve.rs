//! Headless ArcHive LAN host for Docker / self-hosting.
//!
//! Starts the same Axum API + SPA as desktop LAN sharing on `0.0.0.0:PORT`,
//! without a Tauri GUI. Android/desktop clients connect via Remote LAN.
//!
//! Environment:
//!   ARCHHIVE_DATA_DIR       App data (DB, vault.key, cookies) — default `/data`
//!   ARCHHIVE_LIBRARY_PATH   Media library root — default `/library`
//!   ARCHHIVE_LAN_PORT       Listen port — default `8787`
//!   ARCHHIVE_LAN_TOKEN      Bearer admin token (generated + printed if unset)
//!   ARCHHIVE_PUBLIC_URL     Optional advertised base URL for `/api/health` `lan_url`
//!   ARCHHIVE_STATIC_UI_DIR  Path to built SPA (`index.html`) — optional
//!   ARCHHIVE_LAN_AUTH       `true`/`false` — default `true` (forced on in practice)

use archhive_app_lib::db::Database;
use archhive_app_lib::runtime::AppRuntime;
use archhive_app_lib::state::AppState;
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

fn env_path(key: &str, default: &str) -> PathBuf {
    env::var(key)
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(default))
}

fn env_u16(key: &str, default: u16) -> u16 {
    env::var(key)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

fn env_bool(key: &str, default: bool) -> bool {
    match env::var(key) {
        Ok(s) => matches!(
            s.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => default,
    }
}

fn resolve_static_ui(explicit: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        if p.join("index.html").is_file() {
            return Some(p);
        }
        tracing::warn!(
            "ARCHHIVE_STATIC_UI_DIR set but index.html missing at {}",
            p.display()
        );
    }
    // Common image layout: /app/lan-ui next to the binary.
    for candidate in [
        PathBuf::from("/app/lan-ui"),
        PathBuf::from("./lan-ui"),
        PathBuf::from("./dist"),
    ] {
        if candidate.join("index.html").is_file() {
            return Some(candidate);
        }
    }
    None
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    // DownloadManager / AppState use tauri::async_runtime::spawn.
    tauri::async_runtime::set(tokio::runtime::Handle::current());

    let data_dir = env_path("ARCHHIVE_DATA_DIR", "/data");
    let library_path = env_path("ARCHHIVE_LIBRARY_PATH", "/library");
    let port = env_u16("ARCHHIVE_LAN_PORT", 8787);
    let auth_enabled = env_bool("ARCHHIVE_LAN_AUTH", true);
    let token_env = env::var("ARCHHIVE_LAN_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let static_ui = resolve_static_ui(env::var("ARCHHIVE_STATIC_UI_DIR").ok().map(PathBuf::from));

    if let Err(e) = std::fs::create_dir_all(&data_dir) {
        eprintln!("error: create data dir {}: {e}", data_dir.display());
        return ExitCode::from(1);
    }
    if let Err(e) = std::fs::create_dir_all(&library_path) {
        eprintln!("error: create library dir {}: {e}", library_path.display());
        return ExitCode::from(1);
    }

    let db = match Database::new(data_dir.clone()) {
        Ok(db) => Arc::new(db),
        Err(e) => {
            eprintln!("error: open database: {e}");
            return ExitCode::from(1);
        }
    };

    let runtime = AppRuntime::headless(data_dir.clone());
    let state = match AppState::with_runtime(db, data_dir.clone(), runtime, static_ui.clone()) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            eprintln!("error: init AppState: {e}");
            return ExitCode::from(1);
        }
    };

    // Seed settings for self-host: library path, LAN on, auth on, token.
    {
        let mut settings = match state.get_settings() {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: load settings: {e}");
                return ExitCode::from(1);
            }
        };
        settings.library_path = library_path
            .canonicalize()
            .unwrap_or(library_path.clone())
            .to_string_lossy()
            .to_string();
        settings.lan_enabled = true;
        settings.lan_port = port;
        settings.lan_auth_enabled = auth_enabled;
        if let Some(ref t) = token_env {
            settings.lan_token = Some(t.clone());
        } else if settings
            .lan_token
            .as_ref()
            .map(|t| t.is_empty())
            .unwrap_or(true)
        {
            // ensure_lan_server will mint one when auth is on.
            settings.lan_token = None;
        }
        if let Err(e) = state.save_settings(&settings) {
            eprintln!("error: save settings: {e}");
            return ExitCode::from(1);
        }
    }

    state.spawn_watchlist_poller();
    state.spawn_scheduled_backup_loop();
    state.sync_watch_folder();

    let token = match state.ensure_lan_server(port).await {
        Ok(t) => t,
        Err(e) => {
            eprintln!("error: start LAN server: {e}");
            return ExitCode::from(1);
        }
    };

    tracing::info!(
        port,
        data_dir = %data_dir.display(),
        library = %library_path.display(),
        static_ui = ?static_ui.as_ref().map(|p| p.display().to_string()),
        auth = auth_enabled,
        "ArcHive self-host listening"
    );
    println!("ArcHive self-host ready on http://0.0.0.0:{port}/");
    println!("Health: http://127.0.0.1:{port}/api/health");
    if auth_enabled {
        if token.is_empty() {
            eprintln!("warning: auth enabled but token is empty");
        } else {
            println!("Admin token: {token}");
            println!("Web link: http://127.0.0.1:{port}/?token={token}");
            println!(
                "Clients: Settings → Engine → Remote LAN → http://<host-ip>:{port} + token above"
            );
        }
    } else {
        println!("Auth disabled (ARCHHIVE_LAN_AUTH=false) — not recommended outside a private LAN");
    }

    // Block until SIGINT / SIGTERM.
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sigterm = signal(SignalKind::terminate()).expect("sigterm handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                tracing::info!("received Ctrl-C, shutting down");
            }
            _ = sigterm.recv() => {
                tracing::info!("received SIGTERM, shutting down");
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
        tracing::info!("received Ctrl-C, shutting down");
    }

    if let Err(e) = state.stop_lan_server().await {
        tracing::warn!("stop LAN server: {e}");
    }
    ExitCode::SUCCESS
}
