import { invoke } from "@tauri-apps/api/core";
import { isMobileDevice, isTauri } from "./tauri";

/** FLAG_SECURE is on while App Lock or Private Mode is enabled (R51). */
export function shouldBlockScreenshots(appLockEnabled: boolean, privateMode: boolean): boolean {
  return appLockEnabled || privateMode;
}

/**
 * Ask the Android activity to set or clear FLAG_SECURE.
 * Desktop, iOS, and browsers no-op. Failures stay quiet so a missing overlay
 * cannot block the rest of the UI.
 */
export async function syncScreenshotGuard(enabled: boolean): Promise<void> {
  if (!isTauri() || !isMobileDevice()) return;
  try {
    await invoke("set_screenshot_guard", { enabled });
  } catch {
    // Overlay missing until the next APK rebuild — leave screenshots allowed.
  }
}
