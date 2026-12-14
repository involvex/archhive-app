//! Host runtime abstraction: Tauri desktop/mobile vs headless `archhive-serve`.
//!
//! Sidecars, path resolution, and event emits go through this type so the LAN
//! server can run without a GUI / `AppHandle`.

use crate::error::{AppError, AppResult};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Clone)]
pub struct AppRuntime {
    inner: Arc<AppRuntimeInner>,
}

enum AppRuntimeInner {
    Tauri { app: AppHandle },
    Headless { data_dir: PathBuf },
}

impl AppRuntime {
    pub fn tauri(app: AppHandle) -> Self {
        Self {
            inner: Arc::new(AppRuntimeInner::Tauri { app }),
        }
    }

    pub fn headless(data_dir: PathBuf) -> Self {
        Self {
            inner: Arc::new(AppRuntimeInner::Headless { data_dir }),
        }
    }

    pub fn is_headless(&self) -> bool {
        matches!(*self.inner, AppRuntimeInner::Headless { .. })
    }

    pub fn app_handle(&self) -> Option<&AppHandle> {
        match &*self.inner {
            AppRuntimeInner::Tauri { app } => Some(app),
            AppRuntimeInner::Headless { .. } => None,
        }
    }

    /// Prefer for Tauri-only call sites (IPC commands, tray, webview bridges).
    pub fn require_app_handle(&self) -> AppResult<&AppHandle> {
        self.app_handle().ok_or_else(|| {
            AppError::Other("This operation requires the ArcHive desktop/mobile app".into())
        })
    }

    pub fn data_dir(&self) -> AppResult<PathBuf> {
        match &*self.inner {
            AppRuntimeInner::Tauri { app } => app
                .path()
                .app_data_dir()
                .map_err(|e| AppError::Other(format!("app data dir: {e}"))),
            AppRuntimeInner::Headless { data_dir } => Ok(data_dir.clone()),
        }
    }

    pub fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) {
        match &*self.inner {
            AppRuntimeInner::Tauri { app } => {
                let _ = app.emit(event, payload);
            }
            AppRuntimeInner::Headless { .. } => {
                tracing::trace!(event, "headless: suppress tauri emit");
            }
        }
    }

    /// Resolve a helper binary: `{data_dir}/bin/{name}` first, then PATH name.
    pub fn resolve_bin(&self, name: &str) -> Option<PathBuf> {
        let data_dir = self.data_dir().ok()?;
        let installed = data_dir.join("bin").join(name);
        if installed.exists() {
            return Some(installed);
        }
        None
    }

    pub fn bin_command(&self, name: &str) -> PathBuf {
        self.resolve_bin(name)
            .unwrap_or_else(|| PathBuf::from(name))
    }
}
