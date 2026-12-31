import { isAndroidTauri } from "./lan-discovery";
import { hasLocalBackend, shouldUseRemoteApi } from "./runtime";
import { isMobileDevice } from "./tauri";
import { isVideoScene } from "./mediaUrl";
import type { Scene } from "./types";

/** True on Android Tauri, or in tests that only stub the Android user agent. */
export function isAndroidRuntime(): boolean {
  if (isAndroidTauri()) return true;
  if (typeof navigator === "undefined") return false;
  return isMobileDevice() && navigator.userAgent.toLowerCase().includes("android");
}

/**
 * Save to Movies / Gallery is an on-device Android action (R34).
 * Remote LAN, desktop, iOS, and browser clients stay hidden.
 */
export function canSaveSceneToGallery(): boolean {
  return isAndroidRuntime() && hasLocalBackend() && !shouldUseRemoteApi();
}

export function gallerySaveLabel(scene: Scene): string {
  return isVideoScene(scene) ? "Save to Movies" : "Save to Gallery";
}
