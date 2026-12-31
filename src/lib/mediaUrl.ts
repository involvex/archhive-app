import { convertFileSrc } from "@tauri-apps/api/core";
import { getAppRuntime, hasLocalBackend, shouldUseRemoteApi } from "./runtime";
import { useSettingsStore } from "./stores/settings";
import type { Scene, VaultScene } from "./types";

const VIDEO_EXT = /\.(mp4|m4v|webm|mkv|avi|mov|wmv|flv)$/i;
const PLAYABLE_IN_WEBVIEW = /\.(mp4|m4v|webm)$/i;

/** Token for remote API clients (phone / browser → desktop). */
function remoteAuthToken(): string | undefined {
  const { settings } = useSettingsStore.getState();
  return settings.remote_token?.trim() || settings.lan_token?.trim() || undefined;
}

/** Token for desktop loopback LAN (must match the local server's lan_token). */
function lanAuthToken(): string | undefined {
  const { settings } = useSettingsStore.getState();
  return settings.lan_token?.trim() || undefined;
}

function tokenQuery(token: string | undefined): string {
  return token ? `?token=${encodeURIComponent(token)}` : "";
}

function mediaApiQuery(token: string | undefined): string {
  const parts: string[] = [];
  if (token) parts.push(`token=${encodeURIComponent(token)}`);
  if (wantsDataSaverThumbs()) parts.push("quality=low");
  return parts.length ? `?${parts.join("&")}` : "";
}

/** Drop `quality=low` so playback can fall back to the original stream (R38). */
export function withoutLowQuality(url: string): string {
  try {
    const parsed = new URL(url);
    if (parsed.searchParams.get("quality") !== "low") return url;
    parsed.searchParams.delete("quality");
    const qs = parsed.searchParams.toString();
    return `${parsed.origin}${parsed.pathname}${qs ? `?${qs}` : ""}`;
  } catch {
    return url
      .replace(/([?&])quality=low&/, "$1")
      .replace(/[?&]quality=low$/, "")
      .replace(/\?$/, "");
  }
}

function tokenAmp(token: string | undefined): string {
  return token ? `&token=${encodeURIComponent(token)}` : "";
}

/** Client-side metered detection (mirrors useNetworkMonitor heuristics). */
function isClientMetered(): boolean {
  if (typeof navigator === "undefined" || !navigator.onLine) return true;
  const nav = navigator as Navigator & {
    connection?: { type?: string; effectiveType?: string; saveData?: boolean };
    mozConnection?: { type?: string; effectiveType?: string; saveData?: boolean };
  };
  const conn = nav.connection ?? nav.mozConnection;
  if (!conn) {
    // Desktop without Network Information API → treat as unmetered.
    return false;
  }
  const rawType = (conn.type || conn.effectiveType || "unknown").toLowerCase();
  const cellular =
    rawType === "cellular" ||
    rawType === "wimax" ||
    rawType.startsWith("2g") ||
    rawType.startsWith("3g") ||
    rawType.startsWith("4g") ||
    rawType.startsWith("5g") ||
    rawType === "slow-2g";
  return Boolean(conn.saveData) || cellular || rawType === "none" || rawType === "unknown";
}

/** True when library thumbs should prefer the data-saver `{stem}.lq.jpg` sidecar (R09). */
export function wantsDataSaverThumbs(): boolean {
  const { settings } = useSettingsStore.getState();
  const mode = settings.data_saver ?? "off";
  if (mode === "always") return true;
  if (mode === "on_metered") return isClientMetered();
  return false;
}

/** Query string for `/api/scenes/{id}/thumb` (token + optional `quality=low`). */
function thumbApiQuery(token: string | undefined): string {
  const parts: string[] = [];
  if (token) parts.push(`token=${encodeURIComponent(token)}`);
  if (wantsDataSaverThumbs()) parts.push("quality=low");
  return parts.length ? `?${parts.join("&")}` : "";
}

/** Rewrite a local thumb path to the `.lq.jpg` sidecar when data-saver is active. */
export function dataSaverLocalThumbPath(thumb: string): string {
  if (!wantsDataSaverThumbs()) return thumb;
  if (/\.lq\.jpe?g$/i.test(thumb)) return thumb;
  return thumb.replace(/\.[^.\\/]+$/, ".lq.jpg");
}

function remoteMediaUrl(path: string, tokenQs: string): string | undefined {
  const { settings } = useSettingsStore.getState();
  const base = settings.remote_host?.replace(/\/$/, "");
  if (!base) return undefined;
  return `${base}${path}${tokenQs}`;
}

/**
 * Absolute path of the media vault, learned from `vault_status`.
 *
 * Vault files live outside the library root, so the LAN listener refuses them
 * unless the user opted into LAN exposure. The local UI must therefore bypass
 * the LAN listener for vault media; this is how it recognises it.
 */
let vaultRoot: string | undefined;
/**
 * Whether the current session has the vault open. Scenes keep vault paths in
 * the row, so a stale UI (Continue watching, an open player, a cached list)
 * could otherwise ask for a thumbnail of locked content.
 */
let vaultUnlocked = false;

export function setVaultMediaRoot(root?: string): void {
  vaultRoot = root ? root.replace(/\\/g, "/").replace(/\/+$/, "") : undefined;
}

export function setVaultMediaUnlocked(unlocked: boolean): void {
  vaultUnlocked = unlocked;
}

export function isVaultMediaPath(path?: string): boolean {
  if (!path || !vaultRoot) return false;
  return path.replace(/\\/g, "/").startsWith(vaultRoot);
}

export function sceneThumbUrl(scene: Scene): string | undefined {
  if (!scene.thumb) return undefined;

  const { settings } = useSettingsStore.getState();

  if (shouldUseRemoteApi()) {
    return remoteMediaUrl(`/api/scenes/${scene.id}/thumb`, thumbApiQuery(remoteAuthToken()));
  }

  if (isVaultMediaPath(scene.thumb)) {
    // Locked vault: never hand out a URL for vaulted content, even from a
    // stale list that still holds the row.
    if (!vaultUnlocked) return undefined;
    if (getAppRuntime() === "mobile-tauri" && hasLocalBackend()) {
      return `http://127.0.0.1:${settings.lan_port}/api/scenes/${scene.id}/thumb${thumbApiQuery(lanAuthToken())}`;
    }
    return convertFileSrc(dataSaverLocalThumbPath(scene.thumb));
  }

  if (getAppRuntime() === "desktop-tauri") {
    if (settings.lan_enabled) {
      return `http://127.0.0.1:${settings.lan_port}/api/scenes/${scene.id}/thumb${thumbApiQuery(lanAuthToken())}`;
    }
    return convertFileSrc(dataSaverLocalThumbPath(scene.thumb));
  }

  if (getAppRuntime() === "mobile-tauri" && hasLocalBackend()) {
    return `http://127.0.0.1:${settings.lan_port}/api/scenes/${scene.id}/thumb${thumbApiQuery(lanAuthToken())}`;
  }

  return dataSaverLocalThumbPath(scene.thumb);
}

/** Local path of the `{stem}.storyboard.jpg` contact sheet beside a video/thumb. */
export function storyboardPathBeside(filePath: string): string {
  return (
    filePath
      .replace(/\.storyboard\.jpe?g$/i, "")
      .replace(/\.lq\.jpe?g$/i, "")
      .replace(/\.[^.\\/]+$/i, "") + ".storyboard.jpg"
  );
}

/**
 * Contact-sheet URL for SceneCard hover scrub (R15).
 * Returns undefined when the scene has no id, vault is locked, or we cannot
 * resolve a media URL (browse MediaItems never call this).
 */
export function sceneStoryboardUrl(scene: Scene): string | undefined {
  if (!scene.id) return undefined;
  const { settings } = useSettingsStore.getState();

  if (shouldUseRemoteApi()) {
    return remoteMediaUrl(`/api/scenes/${scene.id}/storyboard`, tokenQuery(remoteAuthToken()));
  }

  const localPath = scene.path
    ? storyboardPathBeside(scene.path)
    : scene.thumb
      ? storyboardPathBeside(scene.thumb)
      : undefined;

  if (localPath && isVaultMediaPath(localPath)) {
    if (!vaultUnlocked) return undefined;
    if (getAppRuntime() === "mobile-tauri" && hasLocalBackend()) {
      return `http://127.0.0.1:${settings.lan_port}/api/scenes/${scene.id}/storyboard${tokenQuery(lanAuthToken())}`;
    }
    return convertFileSrc(localPath);
  }

  if (getAppRuntime() === "desktop-tauri") {
    if (settings.lan_enabled) {
      return `http://127.0.0.1:${settings.lan_port}/api/scenes/${scene.id}/storyboard${tokenQuery(lanAuthToken())}`;
    }
    return localPath ? convertFileSrc(localPath) : undefined;
  }

  if (getAppRuntime() === "mobile-tauri" && hasLocalBackend()) {
    return `http://127.0.0.1:${settings.lan_port}/api/scenes/${scene.id}/storyboard${tokenQuery(lanAuthToken())}`;
  }

  return localPath;
}

/** Resolve playable media URL for a library scene (video/audio).
 *  On the phone the 127.0.0.1 loopback server always runs, so it does not
 *  depend on `lan_enabled` (which can still read false while it starts). */
export function sceneMediaUrl(scene: Scene): string | undefined {
  if (!scene.path) return undefined;

  const { settings } = useSettingsStore.getState();

  if (shouldUseRemoteApi()) {
    return remoteMediaUrl(`/api/scenes/${scene.id}/media`, mediaApiQuery(remoteAuthToken()));
  }

  // Vault files sit outside the library: the LAN listener only serves them
  // when the user opted in, so the local UI reads them directly (desktop) or
  // through the on-device loopback server (phone).
  if (isVaultMediaPath(scene.path)) {
    if (!vaultUnlocked) return undefined;
    if (getAppRuntime() === "mobile-tauri" && hasLocalBackend()) {
      return `http://127.0.0.1:${settings.lan_port}/api/scenes/${scene.id}/media${mediaApiQuery(lanAuthToken())}`;
    }
    return convertFileSrc(scene.path);
  }

  if (getAppRuntime() === "desktop-tauri") {
    if (settings.lan_enabled) {
      return `http://127.0.0.1:${settings.lan_port}/api/scenes/${scene.id}/media${mediaApiQuery(lanAuthToken())}`;
    }
    return convertFileSrc(scene.path);
  }

  if (getAppRuntime() === "mobile-tauri" && hasLocalBackend()) {
    return `http://127.0.0.1:${settings.lan_port}/api/scenes/${scene.id}/media${mediaApiQuery(lanAuthToken())}`;
  }

  return undefined;
}

/** Thumbnail for a vaulted scene.
 *
 * The vault grid only renders while the session is unlocked, and every read
 * path re-checks the lock. Phones go through the on-device loopback server (so
 * `vault_lan_exposed` cannot matter); the desktop reads the sidecar directly
 * because its LAN server is a real network listener.
 */
export function vaultThumbUrl(item: VaultScene): string | undefined {
  if (!item.thumb) return undefined;
  if (!vaultUnlocked) return undefined;
  const { settings } = useSettingsStore.getState();
  if (getAppRuntime() === "mobile-tauri" && hasLocalBackend()) {
    return `http://127.0.0.1:${settings.lan_port}/api/scenes/${item.id}/thumb${thumbApiQuery(lanAuthToken())}`;
  }
  return convertFileSrc(dataSaverLocalThumbPath(item.thumb));
}

export function isVideoScene(scene: Scene): boolean {
  if (!scene.path) return false;
  return VIDEO_EXT.test(scene.path);
}

/** Formats the in-app WebView/LAN player can usually decode. */
export function isWebPlayableScene(scene: Scene): boolean {
  if (!scene.path) return false;
  return PLAYABLE_IN_WEBVIEW.test(scene.path);
}

/** Stream URL for a file path relative to library root (folder browser). */
export function fileStreamUrl(relativePath: string): string | undefined {
  const { settings } = useSettingsStore.getState();
  const pathParam = encodeURIComponent(relativePath.replace(/\\/g, "/"));

  if (shouldUseRemoteApi()) {
    const base = settings.remote_host?.replace(/\/$/, "");
    if (!base) return undefined;
    return `${base}/api/files/stream?path=${pathParam}${tokenAmp(remoteAuthToken())}`;
  }

  if (getAppRuntime() === "desktop-tauri" && settings.lan_enabled) {
    return `http://127.0.0.1:${settings.lan_port}/api/files/stream?path=${pathParam}${tokenAmp(lanAuthToken())}`;
  }

  if (getAppRuntime() === "mobile-tauri" && hasLocalBackend()) {
    const root = settings.library_path;
    if (root)
      return `http://127.0.0.1:${settings.lan_port}/api/files/stream?path=${pathParam}${tokenAmp(lanAuthToken())}`;
  }

  return undefined;
}

export function isVideoFilePath(name: string): boolean {
  return VIDEO_EXT.test(name);
}

export function isImageFilePath(name: string): boolean {
  return /\.(jpg|jpeg|png|webp|gif)$/i.test(name);
}

/** True when the media URL needs CORS credentials mode (HTTP(S) only). */
export function isHttpMediaSrc(src: string | undefined): boolean {
  if (!src) return false;
  return /^https?:\/\//i.test(src);
}

/**
 * Explain why a library file failed to play: probes the stream URL (one
 * byte) so a missing file or a path outside the library folder isn't
 * reported as a codec problem.
 */
export async function describePlaybackFailure(src: string | undefined): Promise<string> {
  if (!src) return "No playable URL for this file.";
  if (!/^https?:/i.test(src)) return "The in-app player could not play this file.";
  try {
    const res = await fetch(src, { headers: { Range: "bytes=0-0" } });
    if (res.status === 404) return "The file is missing on disk (moved or deleted?).";
    if (res.status === 403) {
      return "This file is outside the library folder, so the app will not stream it. Check Settings → Library.";
    }
    if (!res.ok) return `The media server returned HTTP ${res.status}.`;
    return "The file is reachable, but its video/audio format can't play in the in-app player.";
  } catch {
    return "The on-device media server is not reachable. Restart the app and try again.";
  }
}
