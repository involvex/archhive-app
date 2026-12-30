//! Android screenshot / recents block (R51).
//!
//! The Kotlin `ScreenshotGuardPlugin` (installed by
//! `scripts/patch-android-screenshot.ps1`) sets or clears `FLAG_SECURE` on the
//! main activity. The frontend turns it on while App Lock or Private Mode is
//! enabled, and off otherwise. Desktop and iOS are no-ops.

#[cfg(target_os = "android")]
use crate::error::AppError;
use crate::error::AppResult;
#[cfg(target_os = "android")]
use serde::Deserialize;
#[cfg(target_os = "android")]
use tauri::plugin::PluginHandle;
use tauri::plugin::{Builder, TauriPlugin};
#[cfg(target_os = "android")]
use tauri::Manager;
use tauri::{AppHandle, Runtime};

#[cfg(target_os = "android")]
const PLUGIN_UNAVAILABLE: &str =
    "Screenshot guard unavailable (ScreenshotGuardPlugin not registered). Re-run bun run android:patches and rebuild the APK.";

pub struct ScreenshotGuardState<R: Runtime> {
    #[cfg(target_os = "android")]
    handle: Option<PluginHandle<R>>,
    #[cfg(not(target_os = "android"))]
    _marker: std::marker::PhantomData<R>,
}

#[cfg(target_os = "android")]
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GuardResponse {
    #[allow(dead_code)]
    ok: Option<bool>,
    #[allow(dead_code)]
    enabled: Option<bool>,
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("screenshot-guard")
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            {
                match api.register_android_plugin("com.archhive.app", "ScreenshotGuardPlugin") {
                    Ok(handle) => {
                        app.manage(ScreenshotGuardState {
                            handle: Some(handle),
                        });
                    }
                    Err(e) => {
                        tracing::warn!(
                            "Screenshot guard registration failed (screenshots stay allowed): {e}"
                        );
                        app.manage(ScreenshotGuardState::<R> { handle: None });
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

/// Set or clear FLAG_SECURE. No-op off Android.
pub fn set_enabled(app: &AppHandle, enabled: bool) -> AppResult<()> {
    #[cfg(target_os = "android")]
    {
        let state = app
            .try_state::<ScreenshotGuardState<tauri::Wry>>()
            .ok_or_else(|| AppError::Other(PLUGIN_UNAVAILABLE.into()))?;
        let handle = state
            .handle
            .as_ref()
            .ok_or_else(|| AppError::Other(PLUGIN_UNAVAILABLE.into()))?;
        let _: GuardResponse = handle
            .run_mobile_plugin("setSecure", serde_json::json!({ "enabled": enabled }))
            .map_err(|e| AppError::Other(format!("screenshot guard invoke failed: {e}")))?;
        Ok(())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, enabled);
        Ok(())
    }
}

#[cfg(all(test, target_os = "android"))]
mod tests {
    use super::*;

    #[test]
    fn plugin_unavailable_message_mentions_patch_step() {
        assert!(PLUGIN_UNAVAILABLE.contains("android:patches"));
    }
}
