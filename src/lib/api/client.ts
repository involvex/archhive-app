import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AppSettings,
  BinaryVersions,
  BinaryLatestVersions,
  BinaryUpdateResult,
  BrowseKind,
  BrowseOrientation,
  BrowsePage,
  BulkImportResult,
  ClearThumbsResult,
  ThumbCacheStats,
  LibraryStorageStats,
  DownloadJob,
  DuplicateGroup,
  BrowseFilters,
  CookieLoginResult,
  CookieSiteInfo,
  CookieHarvestPoll,
  TermuxStatus,
  FilesListResponse,
  DirBrowseResponse,
  SidecarProbe,
  FfmpegStatus,
  HealthResponse,
  LanHost,
  MediaItem,
  MediaCommentsResult,
  MergeDuplicatesResult,
  OrphanSidecar,
  LibraryStats,
  MarkWatchedResult,
  SavedSearch,
  CheckSavedSearchResult,
  WatchlistPollResult,
  WatchlistStatus,
  Performer,
  Scene,
  SceneFilter,
  SubtitleTrack,
  Studio,
  Collection,
  CreateCollectionRequest,
  UpdateCollectionRequest,
  SiteCategory,
  SiteInfo,
  Tag,
  UpdateSceneRequest,
  BatchUpdateScenesRequest,
  BatchUpdateScenesResult,
  DurationProbeResult,
  PornhubCategoryEntry,
  SceneSort,
  ThumbGenResult,
  TranscodeProgress,
  TranscodeScenesRequest,
  TranscodeScenesResult,
  ApplyNamingRequest,
  ApplyNamingResult,
  WatchProgress,
  DiagnosticsData,
  LogEntry,
  SettingsBackup,
  SettingsBackupImportOptions,
  SettingsBackupImportResult,
  LibraryBackupExportResult,
  LibraryBackupDryRun,
  LibraryBackupRestoreOptions,
  LibraryBackupRestoreResult,
  LibraryMetadataExport,
  MergePerformersResult,
  StashBoxEndpoint,
  StashSceneMatch,
  StashPerformerMatch,
  ApplyStashMatchRequest,
  SubmitFingerprintsResult,
  UnenrichedScenesResult,
  RehashResult,
  CamgirlfinderProfile,
  SaveToGalleryResult,
  VaultActionResult,
  VaultScene,
  VaultStatus,
  WatchFolderStatus,
  WatchImportEvent,
  ScheduledBackupStatus,
  LanTokenInfo,
  LanTokenCreated,
  LanTokenScope,
} from "../types";
import { getAppRuntime, shouldUseRemoteApi } from "../runtime";
import { vibrateTick } from "../haptics";
import { useSettingsStore } from "../stores/settings";
import { contentRatingRank, useContentRatingStore } from "../stores/contentRating";
import { isDesktopTauri, isTauri } from "../tauri";
import {
  appendOfflineOutbox,
  countPendingOfflineOutbox,
  isOfflineQueuedError,
  OfflineQueuedError,
} from "../offlineOutbox";

/**
 * True when a livestream failure means the room isn't watchable right now
 * (offline, private show, deleted) rather than a resolvable stream issue.
 * Callers show a friendly offline message instead of the embed iframe.
 */
export function isRoomOfflineError(msg: string): boolean {
  return /private show|room is offline|\boffline\b|not broadcasting|user not found|no longer live|stream has ended|room.+not found|could not find room/i.test(
    msg,
  );
}

/**
 * Guard scraped/resolved media URLs before they reach `<video src>` or
 * `<iframe src>`. Only absolute `http(s)` URLs are allowed; anything else
 * (`javascript:`, `data:`, `file:`, relative paths, empty) becomes `""` so
 * callers treat it as "no stream" and fall back to the embed/error path.
 * Non-web protocols (e.g. `blob:`, `data:media`) are rejected by design.
 */
export function safeMediaUrl(value: unknown): string {
  if (typeof value !== "string") return "";
  const trimmed = value.trim();
  if (!/^https?:\/\//i.test(trimmed)) return "";
  return trimmed;
}

function getRemoteBase(): string | null {
  const { settings } = useSettingsStore.getState();
  const host = settings.remote_host?.replace(/\/$/, "");
  if (!host) return null;
  return host;
}

function remoteHeaders(includeToken = true): HeadersInit {
  const { settings } = useSettingsStore.getState();
  const headers: HeadersInit = { "Content-Type": "application/json" };
  const token = settings.remote_token?.trim();
  if (includeToken && token) {
    headers["Authorization"] = `Bearer ${token}`;
  }
  return headers;
}

/** True when Remote LAN failed because the host was unreachable (not HTTP 4xx/5xx). */
export function isRemoteHostUnreachable(e: unknown): boolean {
  if (!(e instanceof Error)) return false;
  const cause = e.cause;
  if (cause instanceof TypeError) return true;
  if (cause instanceof DOMException && cause.name === "AbortError") return true;
  // remoteFetch message shapes when cause is preserved across rethrows
  return (
    /timed out\. Check PC IP/i.test(e.message) || /^Cannot reach .+\. Check PC IP/i.test(e.message)
  );
}

async function remoteFetch<T>(path: string, init?: RequestInit): Promise<T> {
  const base = getRemoteBase();
  if (!base) {
    throw new Error(
      "Remote host not configured. Open Settings → Engine and pick a discovered LAN host.",
    );
  }
  const controller = new AbortController();
  const timeoutId = setTimeout(() => controller.abort(), 15_000);
  const doFetch = (headers: HeadersInit) =>
    fetch(`${base}${path}`, {
      ...init,
      headers: { ...headers, ...init?.headers },
      signal: controller.signal,
    });
  const host = base.replace(/^https?:\/\//, "");
  const networkError = (e: unknown): never => {
    const hint =
      e instanceof DOMException && e.name === "AbortError"
        ? `Request to ${host} timed out. Check PC IP and network.`
        : e instanceof TypeError
          ? `Cannot reach ${host}. Check PC IP, Windows Firewall (TCP 8787), same Wi‑Fi, and cleartext HTTP on Android.`
          : e instanceof Error
            ? e.message
            : "Network error";
    throw new Error(hint, e instanceof Error ? { cause: e } : undefined);
  };

  try {
    let res = await doFetch(remoteHeaders(true)).catch(networkError);
    if (res.status === 401) {
      const text = await res.text();
      const hadToken = Boolean(useSettingsStore.getState().settings.remote_token?.trim());
      if (hadToken) {
        useSettingsStore.getState().updateSettings({ remote_token: undefined });
        res = await doFetch(remoteHeaders(false));
        if (res.ok) {
          return res.status === 204 ? (undefined as T) : ((await res.json()) as T);
        }
      }
      throw new Error(
        text.includes("invalid token")
          ? "Invalid token — cleared saved token. Retry without a token in Settings."
          : text || "Unauthorized",
      );
    }
    if (!res.ok) {
      const text = await res.text();
      throw new Error(text || res.statusText);
    }
    if (res.status === 204) return undefined as T;
    const contentType = res.headers.get("content-type") ?? "";
    if (!contentType.includes("application/json")) {
      const text = await res.text();
      if (text.startsWith("<!")) {
        throw new Error(
          "Received HTML instead of JSON. Use port 8787 (LAN API), not 1420 (Vite dev UI).",
        );
      }
      throw new Error(text || "Invalid response from remote host");
    }
    return (await res.json()) as T;
  } catch (e) {
    if ((e instanceof DOMException && e.name === "AbortError") || e instanceof TypeError) {
      networkError(e);
    }
    throw e;
  } finally {
    clearTimeout(timeoutId);
  }
}

async function remoteFetchText(path: string): Promise<string> {
  const base = getRemoteBase();
  if (!base) {
    throw new Error(
      "Remote host not configured. Open Settings → Engine and pick a discovered LAN host.",
    );
  }
  const res = await fetch(`${base}${path}`, { headers: remoteHeaders(true) });
  if (!res.ok) {
    const text = await res.text();
    throw new Error(text || res.statusText);
  }
  return res.text();
}

async function localInvoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (getAppRuntime() === "browser") {
    throw new Error("This action requires the app runtime.");
  }
  return invoke(command, args) as Promise<T>;
}

/** The vault lock lives in the local backend; remote hosts keep their own. */
function requireLocalVault(): void {
  if (getAppRuntime() === "browser") {
    throw new Error("The vault requires the app runtime.");
  }
  if (shouldUseRemoteApi()) {
    throw new Error(
      "The vault is only available on the local library. Switch Engine to Local (or use the desktop app).",
    );
  }
}

function shouldUseDeviceCookieVault(): boolean {
  const runtime = getAppRuntime();
  const { settings } = useSettingsStore.getState();
  if (runtime === "mobile-tauri") {
    return settings.engine_mode === "local" || settings.engine_mode === "standalone";
  }
  return !shouldUseRemoteApi();
}

async function localOrRemote<T>(
  command: string,
  args: Record<string, unknown> | undefined,
  remotePath: string,
  init?: RequestInit,
): Promise<T> {
  if (shouldUseRemoteApi()) {
    return remoteFetch<T>(remotePath, init);
  }
  return localInvoke<T>(command, args);
}

/** Mirrors `BrowseFilters::cache_key` in models.rs. */
export function browseFiltersKey(filters?: BrowseFilters): string {
  if (
    !filters ||
    !(
      filters.sort ||
      filters.period ||
      filters.duration ||
      filters.quality ||
      filters.include ||
      filters.exclude ||
      filters.tag ||
      filters.country
    )
  ) {
    return "";
  }
  const base = `|s=${filters.sort ?? ""}|p=${filters.period ?? ""}|d=${filters.duration ?? ""}|q=${filters.quality ?? ""}`;
  const withCats =
    filters.include || filters.exclude
      ? `${base}|i=${filters.include ?? ""}|x=${filters.exclude ?? ""}`
      : base;
  const withTag = filters.tag ? `${withCats}|t=${filters.tag}` : withCats;
  return filters.country ? `${withTag}|c=${filters.country}` : withTag;
}

export interface ScanProgress {
  scanned: number;
  added: number;
  updated: number;
}

export const api = {
  async health(): Promise<HealthResponse> {
    return localOrRemote("health", undefined, "/api/health");
  },

  async listSites(): Promise<SiteInfo[]> {
    return localOrRemote("list_sites", undefined, "/api/sites");
  },

  async browse(
    siteId: string,
    kind: BrowseKind,
    slug: string,
    page = 1,
    orientation?: BrowseOrientation,
    filters?: BrowseFilters,
  ): Promise<BrowsePage> {
    const orientParam = orientation ? `&orientation=${orientation}` : "";
    const filterParams = Object.entries(filters ?? {})
      .filter(([, v]) => Boolean(v))
      .map(([k, v]) => `&${k}=${encodeURIComponent(String(v))}`)
      .join("");
    const cacheArgs = {
      siteId,
      // Keep sorted/filtered pages apart in the offline cache.
      kind: `${kind}${browseFiltersKey(filters)}`,
      slug,
      page,
      orientation: orientation ?? null,
    };

    try {
      const result = await localOrRemote<BrowsePage>(
        "browse",
        { siteId, kind, slug, page, orientation, filters: filters ?? null },
        `/api/sites/${siteId}/browse?kind=${kind}&slug=${encodeURIComponent(slug)}&page=${page}${orientParam}${filterParams}`,
      );
      // Dual-write to device SQLite so Remote LAN listings survive going offline.
      if (isTauri() && !result.from_cache) {
        void invoke("put_browse_cache", {
          ...cacheArgs,
          payload: result,
          ttlSecs: 86_400,
        }).catch(() => {
          /* best-effort */
        });
      }
      return result;
    } catch (err) {
      if (isTauri()) {
        try {
          const cached = await invoke<BrowsePage | null>("get_browse_cache", {
            ...cacheArgs,
            allowStale: true,
          });
          if (cached?.items?.length) {
            return cached;
          }
        } catch {
          /* fall through */
        }
      }
      throw err;
    }
  },

  /** A site's category / tag index (empty when the site has none). */
  async listSiteCategories(siteId: string, group?: string): Promise<SiteCategory[]> {
    const qs = group ? `?group=${encodeURIComponent(group)}` : "";
    return localOrRemote<SiteCategory[]>(
      "list_site_categories",
      { siteId, group: group ?? null },
      `/api/sites/${encodeURIComponent(siteId)}/categories${qs}`,
    );
  },

  async queueDownload(
    url: string,
    adapter?: string,
    title?: string,
    opts?: { bypassOutbox?: boolean },
  ): Promise<DownloadJob> {
    try {
      const job = await localOrRemote<DownloadJob>(
        "queue_download",
        { url, adapter, title },
        "/api/downloads",
        {
          method: "POST",
          body: JSON.stringify({ url, adapter, title }),
        },
      );
      // Centralized haptic feedback for all queue-download paths (Q38/Q39).
      vibrateTick(10);
      return job;
    } catch (e) {
      // R12: park only when the Remote LAN host is unreachable (timeout /
      // network), not on HTTP 4xx/5xx from a reachable host.
      if (!opts?.bypassOutbox && shouldUseRemoteApi() && isRemoteHostUnreachable(e)) {
        const stored = appendOfflineOutbox({ url, adapter });
        if (stored) {
          throw new OfflineQueuedError(url, countPendingOfflineOutbox());
        }
      }
      throw e;
    }
  },

  async queueDownloads(urls: string[]): Promise<{ jobs: DownloadJob[]; offlineQueued: number }> {
    if (isDesktopTauri() && !shouldUseRemoteApi()) {
      const jobs = await invoke<DownloadJob[]>("queue_downloads", { urls });
      // Single vibrate per batch call (not per URL).
      vibrateTick(10);
      return { jobs, offlineQueued: 0 };
    }
    const jobs: DownloadJob[] = [];
    let offlineQueued = 0;
    for (const url of urls) {
      try {
        jobs.push(await this.queueDownload(url));
      } catch (e) {
        if (isOfflineQueuedError(e)) {
          offlineQueued += 1;
          continue;
        }
        console.error("queue failed", url, e);
      }
    }
    // Vibrate once for the whole batch (non-desktop path), including offline park.
    if (jobs.length > 0 || offlineQueued > 0) vibrateTick(10);
    return { jobs, offlineQueued };
  },

  async listDownloads(): Promise<DownloadJob[]> {
    return localOrRemote("list_downloads", undefined, "/api/downloads");
  },

  async reorderDownloads(jobIds: string[]): Promise<void> {
    return localOrRemote("reorder_downloads", { jobIds }, "/api/downloads/reorder", {
      method: "POST",
      body: JSON.stringify({ job_ids: jobIds }),
    });
  },

  async setDownloadStartAfter(id: string, startAfter: string | null): Promise<DownloadJob> {
    return localOrRemote(
      "set_download_start_after",
      { id, startAfter },
      `/api/downloads/${id}/start-after`,
      {
        method: "POST",
        body: JSON.stringify({ start_after: startAfter }),
      },
    );
  },

  async cancelDownload(id: string): Promise<void> {
    return localOrRemote("cancel_download", { id }, `/api/downloads/${id}/cancel`, {
      method: "POST",
    });
  },

  async pauseDownload(id: string): Promise<void> {
    return localOrRemote("pause_download", { id }, `/api/downloads/${id}/pause`, {
      method: "POST",
    });
  },

  async resumeDownload(id: string): Promise<void> {
    return localOrRemote("resume_download", { id }, `/api/downloads/${id}/resume`, {
      method: "POST",
    });
  },

  async retryDownload(id: string): Promise<void> {
    return localOrRemote("retry_download", { id }, `/api/downloads/${id}/retry`, {
      method: "POST",
    });
  },

  async updateNetworkState(connectionType: string, metered: boolean): Promise<void> {
    return localOrRemote(
      "update_network_state",
      { connection_type: connectionType, metered },
      "/api/network/state",
      {
        method: "POST",
        body: JSON.stringify({ connection_type: connectionType, metered }),
      },
    );
  },

  async getNetworkInfo(): Promise<{ connection_type: string; metered: boolean }> {
    return localOrRemote("get_network_info", undefined, "/api/network/info");
  },

  async deleteDownload(id: string): Promise<void> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<void>(`/api/downloads/${id}`, { method: "DELETE" });
    }
    return localInvoke("delete_download", { id });
  },

  async queueBulkImport(
    urls: string[],
    expandBrowse = true,
    importAll = false,
  ): Promise<BulkImportResult> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<BulkImportResult>("/api/downloads/bulk", {
        method: "POST",
        body: JSON.stringify({ urls, expand_browse: expandBrowse, import_all: importAll }),
      });
    }
    return localInvoke<BulkImportResult>("queue_bulk_import", {
      urls,
      expandBrowse,
      importAll,
    });
  },

  async listScenes(
    query?: string,
    sort: SceneSort = "newest",
    limit?: number,
    offset?: number,
    /** Optional GET aliases for Remote LAN / third-party clients (R16). */
    aliases?: {
      page?: number;
      perPage?: number;
      minDuration?: number;
      maxDuration?: number;
      tag?: string;
      performer?: string;
      minRating?: number;
      hideWatched?: boolean;
    },
  ): Promise<Scene[]> {
    const params = new URLSearchParams();
    if (query) params.set("q", query);
    if (sort && sort !== "newest") params.set("sort", sort);
    if (limit != null) params.set("limit", String(limit));
    if (offset != null) params.set("offset", String(offset));
    if (aliases?.page != null) params.set("page", String(aliases.page));
    if (aliases?.perPage != null) params.set("per_page", String(aliases.perPage));
    if (aliases?.minDuration != null) params.set("min_duration", String(aliases.minDuration));
    if (aliases?.maxDuration != null) params.set("max_duration", String(aliases.maxDuration));
    if (aliases?.tag) params.set("tag", aliases.tag);
    if (aliases?.performer) params.set("performer", aliases.performer);
    if (aliases?.minRating != null) params.set("min_rating", String(aliases.minRating));
    if (aliases?.hideWatched) params.set("hide_watched", "true");
    const maxRating = useContentRatingStore.getState().effectiveMax();
    params.set("max_content_rating", maxRating);
    const qs = params.toString() ? `?${params}` : "";
    // Filter aliases only apply on the HTTP path; local IPC keeps the classic signature.
    if (shouldUseRemoteApi()) {
      return remoteFetch<Scene[]>(`/api/scenes${qs}`);
    }
    const scenes = await localOrRemote<Scene[]>(
      "list_scenes",
      { query, sort, limit, offset },
      `/api/scenes${qs}`,
    );
    return scenes.filter(
      (scene) => contentRatingRank(scene.content_rating) <= contentRatingRank(maxRating),
    );
  },

  async restoreScene(id: string): Promise<void> {
    if (shouldUseRemoteApi()) {
      await remoteFetch(`/api/scenes/${id}/restore`, { method: "POST" });
      return;
    }
    return localInvoke("restore_scene", { id });
  },

  async deleteScene(id: string, deleteFiles = false): Promise<void> {
    if (shouldUseRemoteApi()) {
      const qs = deleteFiles ? "?delete_files=true" : "?delete_files=false";
      return remoteFetch<void>(`/api/scenes/${id}${qs}`, { method: "DELETE" });
    }
    return localInvoke("delete_scene", { id, deleteFiles });
  },

  // ---- Media vault ------------------------------------------------------
  // Vault state is a session lock held by the *local* backend, so these are
  // deliberately local-only: a remote host has its own lock and its own
  // biometric prompt.

  async vaultStatus(): Promise<VaultStatus> {
    requireLocalVault();
    return localInvoke<VaultStatus>("vault_status");
  },

  /** Opens the vault session. Call `requestVaultBiometricUnlock()` first. */
  async prepareVaultUnlock(pin?: string): Promise<string> {
    requireLocalVault();
    return localInvoke<string>("prepare_vault_unlock", { pin: pin ?? null });
  },

  async vaultUnlock(token: string): Promise<VaultStatus> {
    requireLocalVault();
    return localInvoke<VaultStatus>("vault_unlock", { token });
  },

  async setVaultPin(pin: string): Promise<VaultStatus> {
    requireLocalVault();
    return localInvoke<VaultStatus>("set_vault_pin", { pin });
  },

  async clearVaultPin(): Promise<VaultStatus> {
    requireLocalVault();
    return localInvoke<VaultStatus>("clear_vault_pin");
  },

  /** Verify vault / App Lock PIN without opening a vault session (R11). */
  async verifyVaultPin(pin: string): Promise<void> {
    requireLocalVault();
    return localInvoke<void>("verify_vault_pin", { pin });
  },

  async vaultLock(): Promise<VaultStatus> {
    requireLocalVault();
    return localInvoke<VaultStatus>("vault_lock");
  },

  async vaultScene(id: string): Promise<VaultActionResult> {
    requireLocalVault();
    return localInvoke<VaultActionResult>("vault_scene", { id });
  },

  async vaultScenes(ids: string[]): Promise<VaultActionResult> {
    requireLocalVault();
    return localInvoke<VaultActionResult>("vault_scenes", { ids });
  },

  async unvaultScene(id: string): Promise<Scene> {
    requireLocalVault();
    return localInvoke<Scene>("unvault_scene", { id });
  },

  async listVaultScenes(limit?: number, offset?: number): Promise<VaultScene[]> {
    requireLocalVault();
    return localInvoke<VaultScene[]>("vault_list", { limit, offset });
  },

  /** CamGirlFinder face search — `imageBase64` is raw image bytes (not a data URL). */
  async camgirlfinderFaceSearch(imageBase64: string): Promise<MediaItem[]> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<MediaItem[]>("/api/camgirlfinder/face-search", {
        method: "POST",
        body: JSON.stringify({ image_base64: imageBase64 }),
      });
    }
    return localInvoke<MediaItem[]>("camgirlfinder_face_search", {
      imageBase64,
    });
  },

  async camgirlfinderGetModel(platform: string, model: string): Promise<CamgirlfinderProfile> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<CamgirlfinderProfile>(
        `/api/camgirlfinder/models/${encodeURIComponent(platform)}/${encodeURIComponent(model)}`,
      );
    }
    return localInvoke<CamgirlfinderProfile>("camgirlfinder_get_model", {
      platform,
      model,
    });
  },

  async camgirlfinderSimilar(platform: string, model: string): Promise<MediaItem[]> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<MediaItem[]>(
        `/api/camgirlfinder/models/${encodeURIComponent(platform)}/${encodeURIComponent(model)}/similar`,
      );
    }
    return localInvoke<MediaItem[]>("camgirlfinder_similar", { platform, model });
  },

  async generateMissingThumbs(): Promise<ThumbGenResult> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<ThumbGenResult>("/api/library/thumbs", {
        method: "POST",
      });
    }
    return localInvoke<ThumbGenResult>("generate_missing_thumbs");
  },

  /** (Re)compute MD5 + OSHASH for files missing them (post-fingerprint-fix repair). */
  async rehashSceneHashes(): Promise<RehashResult> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<RehashResult>("/api/library/rehash", {
        method: "POST",
      });
    }
    return localInvoke<RehashResult>("rehash_scene_hashes");
  },

  async probeSceneMetadata(sceneId: string): Promise<Scene> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<Scene>(`/api/scenes/${sceneId}/probe`, { method: "POST" });
    }
    return localInvoke<Scene>("probe_scene_metadata", { sceneId });
  },

  async transcodeScenes(request: TranscodeScenesRequest): Promise<TranscodeScenesResult> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<TranscodeScenesResult>("/api/scenes/transcode", {
        method: "POST",
        body: JSON.stringify(request),
      });
    }
    return localInvoke<TranscodeScenesResult>("transcode_scenes", { request });
  },

  async probeLibraryDurations(concurrency = 2): Promise<DurationProbeResult> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<DurationProbeResult>("/api/library/probe-durations", {
        method: "POST",
      });
    }
    return localInvoke<DurationProbeResult>("probe_library_durations", { concurrency });
  },

  async ffmpegStatus(): Promise<FfmpegStatus> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<FfmpegStatus>("/api/library/ffmpeg-status");
    }
    return localInvoke<FfmpegStatus>("ffmpeg_status");
  },

  async binaryVersions(): Promise<BinaryVersions> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<BinaryVersions>("/api/system/versions");
    }
    return localInvoke<BinaryVersions>("binary_versions");
  },

  async clearAllThumbs(): Promise<ClearThumbsResult> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<ClearThumbsResult>("/api/library/thumbs", {
        method: "DELETE",
      });
    }
    return localInvoke<ClearThumbsResult>("clear_all_thumbs");
  },

  async recordWatchProgress(
    sceneId: string,
    positionSecs: number,
    durationSecs: number,
  ): Promise<WatchProgress> {
    const body = { position_secs: positionSecs, duration_secs: durationSecs };
    if (shouldUseRemoteApi()) {
      return remoteFetch<WatchProgress>(`/api/scenes/${sceneId}/watch`, {
        method: "POST",
        body: JSON.stringify(body),
      });
    }
    return localInvoke<WatchProgress>("record_watch_progress", {
      sceneId,
      positionSecs,
      durationSecs,
    });
  },

  async getWatchProgress(sceneId: string): Promise<WatchProgress | null> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<WatchProgress | null>(`/api/scenes/${sceneId}/watch`);
    }
    return localInvoke<WatchProgress | null>("get_watch_progress", { sceneId });
  },

  async listWatchProgress(): Promise<WatchProgress[]> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<WatchProgress[]>("/api/watch-progress");
    }
    if (getAppRuntime() === "browser") return [];
    return localInvoke<WatchProgress[]>("list_watch_progress");
  },

  async markWatched(sceneIds: string[], watched: boolean): Promise<MarkWatchedResult> {
    const body = { scene_ids: sceneIds, watched };
    if (shouldUseRemoteApi()) {
      return remoteFetch<MarkWatchedResult>("/api/scenes/watch", {
        method: "POST",
        body: JSON.stringify(body),
      });
    }
    return localInvoke<MarkWatchedResult>("mark_watched", { body });
  },

  async listWatchedSourceUrls(): Promise<string[]> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<string[]>("/api/library/watched-urls");
    }
    if (getAppRuntime() === "browser") return [];
    return localInvoke<string[]>("list_watched_source_urls");
  },

  async saveSearch(body: {
    name: string;
    site_id: string;
    kind: BrowseKind;
    slug: string;
    orientation?: BrowseOrientation;
    filters?: BrowseFilters;
  }): Promise<SavedSearch> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<SavedSearch>("/api/saved-searches", {
        method: "POST",
        body: JSON.stringify(body),
      });
    }
    return localInvoke<SavedSearch>("save_search", { body });
  },

  async listSavedSearches(): Promise<SavedSearch[]> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<SavedSearch[]>("/api/saved-searches");
    }
    if (getAppRuntime() === "browser") return [];
    return localInvoke<SavedSearch[]>("list_saved_searches");
  },

  async deleteSavedSearch(id: string): Promise<boolean> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<boolean>(`/api/saved-searches/${id}`, { method: "DELETE" });
    }
    return localInvoke<boolean>("delete_saved_search", { id });
  },

  async checkSavedSearch(id: string): Promise<CheckSavedSearchResult> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<CheckSavedSearchResult>(`/api/saved-searches/${id}/check`, {
        method: "POST",
      });
    }
    return localInvoke<CheckSavedSearchResult>("check_saved_search", { id });
  },

  async setSavedSearchAutoQueue(id: string, autoQueue: boolean): Promise<boolean> {
    const body = { auto_queue: autoQueue };
    if (shouldUseRemoteApi()) {
      return remoteFetch<boolean>(`/api/saved-searches/${id}`, {
        method: "PATCH",
        body: JSON.stringify(body),
      });
    }
    return localInvoke<boolean>("update_saved_search", { id, body });
  },

  async pollWatchlist(): Promise<WatchlistPollResult> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<WatchlistPollResult>("/api/watchlist/poll", { method: "POST" });
    }
    return localInvoke<WatchlistPollResult>("poll_watchlist");
  },

  async watchlistStatus(): Promise<WatchlistStatus> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<WatchlistStatus>("/api/watchlist/status");
    }
    if (getAppRuntime() === "browser") {
      return { auto_queue_count: 0, due_count: 0 };
    }
    return localInvoke<WatchlistStatus>("watchlist_status");
  },

  async dismissSavedSearchNews(id: string): Promise<boolean> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<boolean>(`/api/saved-searches/${id}/dismiss`, { method: "POST" });
    }
    return localInvoke<boolean>("dismiss_saved_search_news", { id });
  },

  async listScenesWithFilter(
    filter: SceneFilter,
    limit?: number,
    offset?: number,
  ): Promise<Scene[]> {
    const maxRating = useContentRatingStore.getState().effectiveMax();
    const capped = { ...filter, max_content_rating: filter.max_content_rating ?? maxRating };
    if (shouldUseRemoteApi()) {
      return remoteFetch<Scene[]>("/api/library/filter", {
        method: "POST",
        body: JSON.stringify({ ...capped, limit, offset }),
      });
    }
    return localInvoke<Scene[]>("list_scenes_with_filter", {
      filter: capped,
      limit,
      offset,
    });
  },

  async listCollections(): Promise<Collection[]> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<Collection[]>("/api/collections");
    }
    return localInvoke<Collection[]>("list_collections");
  },

  async createCollection(req: CreateCollectionRequest): Promise<string> {
    if (shouldUseRemoteApi()) {
      const res = await remoteFetch<{ id: string }>("/api/collections", {
        method: "POST",
        body: JSON.stringify(req),
      });
      return res.id;
    }
    // Local IPC returns the bare id string (see commands::create_collection).
    return localInvoke<string>("create_collection", { req });
  },

  async deleteCollection(id: string): Promise<void> {
    if (shouldUseRemoteApi()) {
      await remoteFetch(`/api/collections/${id}`, { method: "DELETE" });
      return;
    }
    return localInvoke("delete_collection", { id });
  },

  async updateCollection(id: string, req: UpdateCollectionRequest): Promise<void> {
    if (shouldUseRemoteApi()) {
      await remoteFetch(`/api/collections/${id}`, {
        method: "PATCH",
        body: JSON.stringify(req),
      });
      return;
    }
    return localInvoke("update_collection", { id, req });
  },

  async listCollectionScenes(collectionId: string): Promise<Scene[]> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<Scene[]>(`/api/collections/${collectionId}/scenes`);
    }
    return localInvoke<Scene[]>("list_collection_scenes", { collection_id: collectionId });
  },

  async addSceneToCollection(sceneId: string, collectionId: string): Promise<void> {
    if (shouldUseRemoteApi()) {
      await remoteFetch(`/api/collections/${collectionId}/scenes/${sceneId}`, {
        method: "POST",
      });
      return;
    }
    return localInvoke("add_scene_to_collection", {
      scene_id: sceneId,
      collection_id: collectionId,
    });
  },

  async removeSceneFromCollection(sceneId: string, collectionId: string): Promise<void> {
    if (shouldUseRemoteApi()) {
      await remoteFetch(`/api/collections/${collectionId}/scenes/${sceneId}`, {
        method: "DELETE",
      });
      return;
    }
    return localInvoke("remove_scene_from_collection", {
      scene_id: sceneId,
      collection_id: collectionId,
    });
  },

  async reorderCollectionScenes(collectionId: string, sceneIds: string[]): Promise<void> {
    if (shouldUseRemoteApi()) {
      await remoteFetch(`/api/collections/${collectionId}/scenes/reorder`, {
        method: "POST",
        body: JSON.stringify({ scene_ids: sceneIds }),
      });
      return;
    }
    return localInvoke("reorder_collection_scenes", {
      collection_id: collectionId,
      scene_ids: sceneIds,
    });
  },

  async sceneCollectionIds(sceneId: string): Promise<string[]> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<string[]>(`/api/scenes/${sceneId}/collections`);
    }
    return localInvoke<string[]>("scene_collection_ids", { scene_id: sceneId });
  },

  async exportCollection(
    collectionId: string,
    format: "m3u" = "m3u",
  ): Promise<{ content: string; filename: string }> {
    if (shouldUseRemoteApi()) {
      const response = await fetch(`/api/collections/${collectionId}/export?format=${format}`, {
        method: "GET",
      });
      if (!response.ok) {
        throw new Error("Export failed");
      }
      const blob = await response.blob();
      const content = await blob.text();
      const filename =
        response.headers.get("content-disposition")?.match(/filename="(.+)"/)?.[1] ||
        `${collectionId}.m3u`;
      return { content, filename };
    }
    return localInvoke<{ content: string; filename: string }>("export_collection", {
      collection_id: collectionId,
      req: { format },
    });
  },

  async listOrphanSidecars(): Promise<OrphanSidecar[]> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<OrphanSidecar[]>("/api/library/orphans");
    }
    return localInvoke<OrphanSidecar[]>("list_orphan_sidecars");
  },

  /** Q43: thumbnail sidecar cache totals for the Settings storage row. */
  async thumbCacheStats(): Promise<ThumbCacheStats> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<ThumbCacheStats>("/api/library/thumb-cache");
    }
    return localInvoke<ThumbCacheStats>("thumb_cache_stats");
  },

  /** Single-pass orphan + thumb-cache scan for Settings → Library. */
  async libraryStorageStats(): Promise<LibraryStorageStats> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<LibraryStorageStats>("/api/library/storage-stats");
    }
    return localInvoke<LibraryStorageStats>("library_storage_stats");
  },

  async deleteOrphanSidecar(path: string): Promise<void> {
    if (shouldUseRemoteApi()) {
      await remoteFetch<void>(`/api/library/orphans?path=${encodeURIComponent(path)}`, {
        method: "DELETE",
      });
      return;
    }
    return localInvoke<void>("delete_orphan_sidecar", { path });
  },

  /** R26: apply naming template (Move) to selected scenes from Files UI. */
  async applyNamingTemplate(request: ApplyNamingRequest): Promise<ApplyNamingResult> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<ApplyNamingResult>("/api/library/apply-naming", {
        method: "POST",
        body: JSON.stringify(request),
      });
    }
    return localInvoke<ApplyNamingResult>("apply_naming_template", { request });
  },

  async clearSceneThumb(sceneId: string): Promise<void> {
    if (shouldUseRemoteApi()) {
      await remoteFetch<void>(`/api/scenes/${sceneId}/thumb`, { method: "DELETE" });
      return;
    }
    return localInvoke<void>("clear_scene_thumb", { sceneId });
  },

  async setSceneThumbFromFrame(sceneId: string, positionSecs: number): Promise<Scene> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<Scene>(`/api/scenes/${sceneId}/thumb/frame`, {
        method: "POST",
        body: JSON.stringify({ position_secs: positionSecs }),
      });
    }
    return localInvoke<Scene>("set_scene_thumb_from_frame", {
      sceneId,
      positionSecs,
    });
  },

  /** Download a remote image into `{stem}.jpg` next to the scene file (R14). */
  async setSceneThumbFromUrl(sceneId: string, url: string): Promise<Scene> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<Scene>(`/api/scenes/${sceneId}/thumb/url`, {
        method: "POST",
        body: JSON.stringify({ url }),
      });
    }
    return localInvoke<Scene>("set_scene_thumb_from_url", { sceneId, url });
  },

  /** Write a data-URL / base64 image into `{stem}.jpg` (R14). */
  async setSceneThumbFromImage(sceneId: string, image: string): Promise<Scene> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<Scene>(`/api/scenes/${sceneId}/thumb/upload`, {
        method: "POST",
        body: JSON.stringify({ image }),
      });
    }
    return localInvoke<Scene>("set_scene_thumb_from_image", { sceneId, image });
  },

  async listSceneSubtitles(sceneId: string): Promise<SubtitleTrack[]> {
    return localOrRemote(
      "list_scene_subtitles",
      { sceneId },
      `/api/scenes/${encodeURIComponent(sceneId)}/subtitles`,
    );
  },

  async readSceneSubtitle(sceneId: string, trackId: string): Promise<string> {
    if (shouldUseRemoteApi()) {
      return remoteFetchText(
        `/api/scenes/${encodeURIComponent(sceneId)}/subtitles/${encodeURIComponent(trackId)}`,
      );
    }
    return localInvoke<string>("read_scene_subtitle", { sceneId, trackId });
  },

  async listUrlSubtitles(url: string): Promise<SubtitleTrack[]> {
    const qs = `?url=${encodeURIComponent(url)}`;
    return localOrRemote("list_url_subtitles", { url }, `/api/media/subtitles${qs}`);
  },

  async readUrlSubtitle(url: string, lang: string): Promise<string> {
    if (shouldUseRemoteApi()) {
      return remoteFetchText(
        `/api/media/subtitles/vtt?url=${encodeURIComponent(url)}&lang=${encodeURIComponent(lang)}`,
      );
    }
    return localInvoke<string>("read_url_subtitle", { url, lang });
  },

  async resolveMediaDetails(url: string): Promise<MediaItem> {
    return localOrRemote("resolve_media_details", { url }, "/api/media/resolve", {
      method: "POST",
      body: JSON.stringify({ url }),
    });
  },

  /**
   * Read-only site comments for a media URL (R49). Pure read — no writes on
   * either side, so it is safe during incognito sessions. The host returns
   * `supported: false` (without fetching) when the feature or site is not
   * opted in. Remote LAN uses GET so read-scoped tokens may call it.
   */
  async resolveMediaComments(url: string): Promise<MediaCommentsResult> {
    return localOrRemote(
      "resolve_media_comments",
      { url },
      `/api/media/comments?url=${encodeURIComponent(url)}`,
    );
  },

  async resolveStreamUrl(url: string): Promise<string> {
    const raw = shouldUseRemoteApi()
      ? (
          await remoteFetch<{ stream_url: string }>("/api/media/stream-url", {
            method: "POST",
            body: JSON.stringify({ url }),
          })
        ).stream_url
      : await localInvoke<string>("resolve_stream_url", { url });
    return safeMediaUrl(raw);
  },

  async resolveLivestream(url: string): Promise<{
    stream_url: string;
    audio_url: string;
    embed_url: string;
    stream_error: string;
  }> {
    const raw = shouldUseRemoteApi()
      ? await remoteFetch<{
          stream_url: string;
          audio_url?: string | null;
          embed_url: string;
          stream_error?: string;
        }>("/api/media/livestream", {
          method: "POST",
          body: JSON.stringify({ url }),
        })
      : await localInvoke<{
          stream_url: string;
          audio_url?: string | null;
          embed_url: string;
          stream_error?: string;
        }>("resolve_livestream", {
          url,
        });
    // Security: embed/stream URLs land in <iframe src> / <video src>.
    return {
      stream_url: safeMediaUrl(raw.stream_url),
      audio_url: safeMediaUrl(raw.audio_url ?? ""),
      embed_url: safeMediaUrl(raw.embed_url),
      stream_error: typeof raw.stream_error === "string" ? raw.stream_error : "",
    };
  },

  /** Queue a capped live HLS recording (R27). Cancel via existing download cancel. */
  async recordLivestream(url: string, durationSecs?: number): Promise<DownloadJob> {
    const job = await localOrRemote<DownloadJob>(
      "record_livestream",
      { url, durationSecs },
      "/api/media/record-livestream",
      {
        method: "POST",
        body: JSON.stringify({
          url,
          duration_secs: durationSecs,
        }),
      },
    );
    vibrateTick(10);
    return job;
  },

  /**
   * Open a URL in a native secondary webview window ("in-app viewer").
   * Top-level webview loads ignore X-Frame-Options, so sites that block
   * embedding (CamsFinder, most cam sites) render with their own player,
   * cookies and age gates. Local-only (needs the Rust command, no LAN
   * equivalent) but works in any engine mode on a Tauri host. Callers
   * should fall back to the external browser when this rejects (e.g.
   * Android < 12L without multi-window support).
   */
  async openInAppViewer(url: string): Promise<void> {
    await localInvoke("open_in_app_viewer", { url });
  },

  async ensurePerformer(name: string): Promise<Performer> {
    return localOrRemote("ensure_performer", { name }, "/api/performers/ensure", {
      method: "POST",
      body: JSON.stringify({ name }),
    });
  },

  async listPerformers(
    query?: string,
    opts?: { cup_size?: string; hair_color?: string },
  ): Promise<Performer[]> {
    const params = new URLSearchParams();
    if (query) params.set("q", query);
    if (opts?.cup_size) params.set("cup_size", opts.cup_size);
    if (opts?.hair_color) params.set("hair_color", opts.hair_color);
    const qs = params.toString();
    const suffix = qs ? `?${qs}` : "";
    return localOrRemote(
      "list_performers",
      { query, cup_size: opts?.cup_size, hair_color: opts?.hair_color },
      `/api/performers${suffix}`,
    );
  },

  async updatePerformerAttributes(
    id: string,
    attrs: { cup_size?: string | null; hair_color?: string | null },
  ): Promise<void> {
    // `null`/empty clears the attribute (stored as NULL). Undefined leaves it out.
    const body = {
      cup_size: attrs.cup_size ?? undefined,
      hair_color: attrs.hair_color ?? undefined,
    };
    if (shouldUseRemoteApi()) {
      await remoteFetch(`/api/performers/${id}/attributes`, {
        method: "PUT",
        body: JSON.stringify(body),
      });
      return;
    }
    await localInvoke("update_performer_attributes", { id, ...body });
  },

  /** Replace performer aliases (empty array clears). Returns the normalized list. */
  async setPerformerAliases(id: string, aliases: string[]): Promise<string[]> {
    if (shouldUseRemoteApi()) {
      const res = await remoteFetch<{ aliases: string[] }>(
        `/api/performers/${encodeURIComponent(id)}/aliases`,
        {
          method: "PUT",
          body: JSON.stringify({ aliases }),
        },
      );
      return res.aliases ?? [];
    }
    return localInvoke<string[]>("set_performer_aliases", { id, aliases });
  },

  async listTags(): Promise<Tag[]> {
    return localOrRemote("list_tags", undefined, "/api/tags");
  },

  async suggestSceneTags(sceneId: string): Promise<{ performers: string[]; tags: string[] }> {
    if (shouldUseRemoteApi()) {
      return remoteFetch(`/api/scenes/${encodeURIComponent(sceneId)}/suggest-tags`);
    }
    return localInvoke("suggest_scene_tags", { scene_id: sceneId });
  },

  async listStudios(query?: string): Promise<Studio[]> {
    const qs = query ? `?q=${encodeURIComponent(query)}` : "";
    return localOrRemote("list_studios", { query: query || null }, `/api/studios${qs}`);
  },

  async listScenesForStudio(studioId: string): Promise<Scene[]> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<Scene[]>(`/api/studios/${encodeURIComponent(studioId)}/scenes`);
    }
    return localInvoke<Scene[]>("list_scenes_for_studio", { studio_id: studioId });
  },

  /** Always reads on-device SQLite (ignores Remote LAN routing). */
  async getDeviceSettings(): Promise<AppSettings> {
    if (getAppRuntime() === "browser") {
      return useSettingsStore.getState().settings;
    }
    return localInvoke<AppSettings>("get_settings");
  },

  /** Always writes on-device SQLite (ignores Remote LAN routing). */
  async saveDeviceSettings(settings: AppSettings): Promise<void> {
    if (getAppRuntime() === "browser") {
      useSettingsStore.getState().updateSettings(settings);
      return;
    }
    await localInvoke("save_settings", { settings });
  },

  async getSettings(): Promise<AppSettings> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<AppSettings>("/api/settings");
    }
    if (getAppRuntime() === "browser") {
      return useSettingsStore.getState().settings;
    }
    return localInvoke<AppSettings>("get_settings");
  },

  async getHostSettings(): Promise<AppSettings> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<AppSettings>("/api/settings");
    }
    return api.getSettings();
  },

  async saveSettings(settings: AppSettings): Promise<void> {
    if (shouldUseRemoteApi()) {
      await remoteFetch<void>("/api/settings", {
        method: "PUT",
        body: JSON.stringify(settings),
      });
      return;
    }
    if (getAppRuntime() === "browser") {
      useSettingsStore.getState().updateSettings(settings);
      return;
    }
    await localInvoke("save_settings", { settings });
  },

  async saveHostSettings(settings: AppSettings): Promise<void> {
    if (shouldUseRemoteApi()) {
      await remoteFetch<void>("/api/settings", {
        method: "PUT",
        body: JSON.stringify(settings),
      });
      return;
    }
    await api.saveSettings(settings);
  },

  async testRemoteConnection(host: string, token?: string): Promise<HealthResponse> {
    const trimmed = token?.trim();
    const res = await fetch(`${host.replace(/\/$/, "")}/api/health`, {
      headers: trimmed ? { Authorization: `Bearer ${trimmed}` } : {},
    });
    if (res.status === 401 && trimmed) {
      const retry = await fetch(`${host.replace(/\/$/, "")}/api/health`, { headers: {} });
      if (retry.ok) {
        useSettingsStore.getState().updateSettings({ remote_token: undefined });
        return retry.json() as Promise<HealthResponse>;
      }
    }
    if (!res.ok) throw new Error("Connection failed");
    const health = (await res.json()) as HealthResponse;
    if (health.auth_required === false) {
      useSettingsStore.getState().updateSettings({ remote_token: undefined });
    }
    return health;
  },

  async discoverLanHosts(timeoutMs = 6000): Promise<LanHost[]> {
    if (getAppRuntime() === "browser") {
      return [];
    }
    return localInvoke<LanHost[]>("discover_lan_hosts", { timeoutMs });
  },

  async startLanServer(port: number): Promise<{ token: string }> {
    const runtime = getAppRuntime();
    if (runtime !== "desktop-tauri" && runtime !== "mobile-tauri") {
      throw new Error("Enable the LAN server in the ArcHive app (Settings → LAN).");
    }
    return localInvoke("start_lan_server", { port });
  },

  async stopLanServer(): Promise<void> {
    const runtime = getAppRuntime();
    if (runtime !== "desktop-tauri" && runtime !== "mobile-tauri") return;
    await localInvoke("stop_lan_server");
  },

  async regenerateLanServer(port: number): Promise<{ token: string }> {
    const runtime = getAppRuntime();
    if (runtime !== "desktop-tauri" && runtime !== "mobile-tauri") {
      throw new Error("Regenerate the LAN token in the ArcHive app (Settings → LAN).");
    }
    return localInvoke("regenerate_lan_server", { port });
  },

  async listLanTokens(): Promise<LanTokenInfo[]> {
    return localInvoke("list_lan_tokens");
  },

  async createLanToken(label: string, scope: LanTokenScope): Promise<LanTokenCreated> {
    return localInvoke("create_lan_token", { label, scope });
  },

  async revokeLanToken(id: string): Promise<void> {
    return localInvoke("revoke_lan_token", { id });
  },

  async getScene(id: string): Promise<Scene> {
    return localOrRemote("get_scene", { id }, `/api/scenes/${id}`);
  },

  async updateScene(id: string, body: UpdateSceneRequest): Promise<Scene> {
    return localOrRemote("update_scene", { id, body }, `/api/scenes/${id}`, {
      method: "PATCH",
      body: JSON.stringify(body),
    });
  },

  async openSceneInExplorer(id: string): Promise<void> {
    return localInvoke("open_scene_in_explorer", { id });
  },

  async openSceneWithDefault(id: string): Promise<void> {
    return localInvoke("open_scene_with_default", { id });
  },

  async saveSceneToGallery(id: string): Promise<SaveToGalleryResult> {
    if (shouldUseRemoteApi()) {
      throw new Error("Save to Movies is available for on-device scenes only.");
    }
    return localInvoke("save_scene_to_gallery", { id });
  },

  async batchUpdateScenes(body: BatchUpdateScenesRequest): Promise<BatchUpdateScenesResult> {
    return localOrRemote("batch_update_scenes", { body }, "/api/scenes/batch", {
      method: "POST",
      body: JSON.stringify(body),
    });
  },

  async listPornhubCategories(
    orientation: BrowseOrientation = "straight",
  ): Promise<PornhubCategoryEntry[]> {
    return localOrRemote(
      "list_pornhub_categories",
      { orientation },
      `/api/sites/pornhub/categories?orientation=${orientation}`,
    );
  },

  async listFiles(path = ""): Promise<FilesListResponse> {
    const q = path ? `?path=${encodeURIComponent(path)}` : "";
    if (shouldUseRemoteApi()) {
      return remoteFetch<FilesListResponse>(`/api/files${q}`);
    }
    if (getAppRuntime() === "browser") {
      throw new Error("File browsing requires the app runtime.");
    }
    return localInvoke<FilesListResponse>("list_files", { path });
  },

  async scanLibrary(): Promise<{ added: number; updated: number }> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<{ added: number; updated: number }>("/api/library/scan", {
        method: "POST",
      });
    }
    if (getAppRuntime() === "browser") {
      throw new Error("Library scan requires the app runtime.");
    }
    return localInvoke("scan_library");
  },

  async getWatchFolderStatus(): Promise<WatchFolderStatus> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<WatchFolderStatus>("/api/library/watch-folder");
    }
    if (getAppRuntime() === "browser") {
      return { enabled: false, watching: false, watch_path: null, last_message: null };
    }
    return localInvoke("get_watch_folder_status");
  },

  async getScheduledBackupStatus(): Promise<ScheduledBackupStatus> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<ScheduledBackupStatus>("/api/library/scheduled-backup");
    }
    if (getAppRuntime() === "browser") {
      return {
        enabled: false,
        interval_hours: 24,
        retention_count: 7,
        backups_dir: "",
        last_at: null,
        last_message: null,
        running: false,
      };
    }
    return localInvoke("get_scheduled_backup_status");
  },

  async subscribeWatchImport(onImport: (event: WatchImportEvent) => void): Promise<() => void> {
    if (!isTauri() || shouldUseRemoteApi()) {
      return () => {};
    }
    const unlisten = await listen<WatchImportEvent>("library:watch-import", (event) => {
      onImport(event.payload);
    });
    return unlisten;
  },

  async findDuplicates(): Promise<DuplicateGroup[]> {
    return localOrRemote("find_duplicates", undefined, "/api/duplicates");
  },

  async mergeDuplicates(
    keepId: string,
    removeIds: string[],
    deleteFiles = false,
  ): Promise<MergeDuplicatesResult> {
    return localOrRemote(
      "merge_duplicates",
      { keepId, removeIds, deleteFiles },
      "/api/duplicates/merge",
      {
        method: "POST",
        body: JSON.stringify({
          keep_id: keepId,
          remove_ids: removeIds,
          delete_files: deleteFiles,
        }),
      },
    );
  },

  async listCookieSites(): Promise<CookieSiteInfo[]> {
    // Local/Standalone on mobile always use the on-device vault.
    if (shouldUseDeviceCookieVault()) {
      return localInvoke<CookieSiteInfo[]>("list_cookie_sites");
    }
    return remoteFetch<CookieSiteInfo[]>("/api/cookies");
  },

  async saveSiteCookies(siteId: string, cookies: string): Promise<void> {
    if (shouldUseDeviceCookieVault()) {
      await localInvoke("save_site_cookies", { siteId, cookies });
      return;
    }
    await remoteFetch<void>(`/api/cookies/${siteId}`, {
      method: "POST",
      body: JSON.stringify({ cookies }),
    });
  },

  /**
   * Open the in-app login browser for `siteId` and store the captured cookies
   * (on this device, or on the LAN host in Remote LAN mode). Resolves once the
   * user saves; rejects with "Login cancelled." when they back out.
   */
  async loginForCookies(siteId: string): Promise<CookieLoginResult> {
    const result = await localInvoke<CookieLoginResult>("cookie_login", { siteId });
    await api.saveSiteCookies(siteId, result.netscape);
    return result;
  },

  /** Desktop: save (`true`) or cancel (`false`) the open login window. */
  async finishCookieLogin(save: boolean): Promise<void> {
    await localInvoke("cookie_login_finish", { save });
  },

  async deleteSiteCookies(siteId: string): Promise<void> {
    if (shouldUseDeviceCookieVault()) {
      await localInvoke("delete_site_cookies", { siteId });
      return;
    }
    await remoteFetch<void>(`/api/cookies/${siteId}`, { method: "DELETE" });
  },

  /**
   * Open the in-app login window that harvests a site's session cookies from an
   * Android WebView. Android only — desktop throws a clear error. The caller then
   * polls {@link pollCookieHarvest} until it returns a terminal state.
   */
  async openCookieLogin(siteId: string): Promise<void> {
    await localInvoke("catch_login_cookies", { siteId });
  },

  /**
   * Poll the in-app login window. `state: "pending"` while it is still open;
   * `"harvest"` carries the jar, `"cancelled"`/`"timeout"` are terminal with no
   * cookies (so a cancel stops the caller's poll loop immediately).
   */
  async pollCookieHarvest(): Promise<CookieHarvestPoll> {
    return localInvoke<CookieHarvestPoll>("poll_cookie_harvest");
  },

  /** Availability of the Termux RUN_COMMAND bridge (Android only). */
  async termuxStatus(): Promise<TermuxStatus> {
    return localInvoke<TermuxStatus>("termux_status");
  },

  /**
   * Push the stored cookie jar for a site into Termux (`$HOME/arc-hive/<site>.cookies`)
   * via the RUN_COMMAND intent (Android only).
   */
  async termuxPushCookies(siteId: string): Promise<void> {
    await localInvoke("termux_push_cookies", { siteId });
  },

  async resolveStandalone(url: string): Promise<MediaItem> {
    return localInvoke<MediaItem>("resolve_standalone", { url });
  },

  async subscribeDownloadProgress(onProgress: (job: DownloadJob) => void): Promise<() => void> {
    if (shouldUseRemoteApi()) {
      return () => {};
    }
    if (getAppRuntime() === "browser") {
      return () => {};
    }
    const unlisten = await listen<DownloadJob>("download:progress", (event) => {
      onProgress(event.payload);
    });
    return unlisten;
  },

  async subscribeScanProgress(onProgress: (progress: ScanProgress) => void): Promise<() => void> {
    if (shouldUseRemoteApi()) {
      return () => {};
    }
    if (getAppRuntime() === "browser") {
      return () => {};
    }
    const unlisten = await listen<ScanProgress>("library:scan-progress", (event) => {
      onProgress(event.payload);
    });
    return unlisten;
  },

  async subscribeTranscodeProgress(
    onProgress: (progress: TranscodeProgress) => void,
  ): Promise<() => void> {
    if (shouldUseRemoteApi()) {
      return () => {};
    }
    if (getAppRuntime() === "browser") {
      return () => {};
    }
    const unlisten = await listen<TranscodeProgress>("library:transcode-progress", (event) => {
      onProgress(event.payload);
    });
    return unlisten;
  },

  async getLibraryStats(): Promise<LibraryStats> {
    return localInvoke<LibraryStats>("get_library_stats");
  },

  async getDiagnostics(): Promise<DiagnosticsData> {
    // Mobile always reports the device (engine mode + on-device cookie vault).
    if (getAppRuntime() === "mobile-tauri") {
      return localInvoke<DiagnosticsData>("get_diagnostics");
    }
    if (shouldUseRemoteApi()) {
      return remoteFetch<DiagnosticsData>("/api/diagnostics");
    }
    if (getAppRuntime() === "browser") {
      throw new Error("Diagnostics require the app runtime.");
    }
    return localInvoke<DiagnosticsData>("get_diagnostics");
  },

  /** Export settings without cookies (cross-device portable, no secrets). */
  async exportSettingsBackup(): Promise<SettingsBackup> {
    // In browser mode with a remote host, use the LAN API endpoint.
    // In Tauri mode, use local IPC (which accesses the local device's vault).
    return localOrRemote<SettingsBackup>(
      "export_settings_backup",
      undefined,
      "/api/settings/backup",
    );
  },

  /**
   * Export settings plus a password-encrypted cookie bundle (R50).
   * Refuses empty passwords on the host.
   */
  async exportSettingsBackupWithCookies(password: string): Promise<SettingsBackup> {
    return localOrRemote<SettingsBackup>(
      "export_settings_backup_with_cookies",
      { password },
      "/api/settings/backup/export",
      {
        method: "POST",
        body: JSON.stringify({ password }),
      },
    );
  },

  /** Full SQLite library backup to `.archhive-backup.zip` (local device only). */
  async exportLibraryBackup(path?: string | null): Promise<LibraryBackupExportResult> {
    if (getAppRuntime() === "browser") {
      throw new Error("Library backup requires the app runtime.");
    }
    return localInvoke<LibraryBackupExportResult>("export_library_backup", {
      path: path ?? null,
    });
  },

  async dryRunLibraryBackup(path: string): Promise<LibraryBackupDryRun> {
    if (getAppRuntime() === "browser") {
      throw new Error("Library restore requires the app runtime.");
    }
    return localInvoke<LibraryBackupDryRun>("dry_run_library_backup", { path });
  },

  async restoreLibraryBackup(
    path: string,
    options?: LibraryBackupRestoreOptions,
  ): Promise<LibraryBackupRestoreResult> {
    if (getAppRuntime() === "browser") {
      throw new Error("Library restore requires the app runtime.");
    }
    return localInvoke<LibraryBackupRestoreResult>("restore_library_backup", {
      path,
      options: options ?? { library_path_remap: null },
    });
  },

  async exportLibraryMetadata(): Promise<LibraryMetadataExport> {
    return localOrRemote("export_library_metadata", undefined, "/api/library/metadata-export");
  },

  async mergePerformers(keepId: string, sourceId: string): Promise<MergePerformersResult> {
    return localOrRemote("merge_performers", { keepId, sourceId }, "/api/performers/merge", {
      method: "POST",
      body: JSON.stringify({ keep_id: keepId, source_id: sourceId }),
    });
  },

  async setTagParent(tagId: string, parentId: string | null): Promise<Tag> {
    return localOrRemote(
      "set_tag_parent",
      { tagId, parentId },
      `/api/tags/${encodeURIComponent(tagId)}/parent`,
      {
        method: "PUT",
        body: JSON.stringify({ parent_id: parentId }),
      },
    );
  },

  /**
   * Share a text file via the Android system share sheet. Android-only:
   * Web Share with files and `<a download>` are unreliable in the WebView.
   */
  async shareTextFile(filename: string, text: string, title?: string): Promise<void> {
    if (getAppRuntime() !== "mobile-tauri") {
      throw new Error("File sharing requires the Android app runtime.");
    }
    await localInvoke<void>("share_text_file", {
      filename,
      text,
      mime: "application/json",
      title: title ?? "Share backup",
    });
  },

  async importSettingsBackup(
    backup: SettingsBackup,
    options?: SettingsBackupImportOptions,
  ): Promise<SettingsBackupImportResult> {
    // In browser mode with a remote host, use the LAN API endpoint.
    // In Tauri mode, use local IPC (which accesses the local device's vault).
    return localOrRemote<SettingsBackupImportResult>(
      "import_settings_backup",
      {
        backup,
        options: options ?? { include_remote_credentials: false },
      },
      "/api/settings/backup",
      {
        method: "POST",
        body: JSON.stringify({
          backup,
          options: options ?? { include_remote_credentials: false },
        }),
      },
    );
  },

  async getRecentLogs(limit?: number): Promise<LogEntry[]> {
    if (shouldUseRemoteApi()) {
      const qs = limit ? `?limit=${limit}` : "";
      return remoteFetch<LogEntry[]>(`/api/logs${qs}`);
    }
    return localInvoke<LogEntry[]>("get_recent_logs", { limit });
  },

  async clearLogs(): Promise<void> {
    if (shouldUseRemoteApi()) {
      return remoteFetch("/api/logs/clear", { method: "POST" });
    }
    return localInvoke("clear_logs");
  },

  async exportPerformers(): Promise<Performer[]> {
    return localOrRemote("export_performers", undefined, "/api/performers");
  },

  async setPerformerImage(id: string, image: string | null): Promise<void> {
    return localOrRemote("set_performer_image", { id, image }, `/api/performers/${id}/image`, {
      method: "PUT",
      body: JSON.stringify({ image }),
    });
  },

  async installYtDlp(): Promise<{ installed: boolean; path?: string }> {
    if (shouldUseRemoteApi()) {
      throw new Error("Install binaries on the local device, not via Remote LAN.");
    }
    return localInvoke("install_yt_dlp");
  },

  async installGalleryDl(): Promise<{ installed: boolean; path?: string }> {
    if (shouldUseRemoteApi()) {
      throw new Error("Install binaries on the local device, not via Remote LAN.");
    }
    return localInvoke("install_gallery_dl");
  },

  async getInstalledBinaries(): Promise<BinaryVersions> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<BinaryVersions>("/api/system/installed-binaries");
    }
    return localInvoke<BinaryVersions>("get_installed_binaries");
  },

  async uninstallBinary(name: string): Promise<boolean> {
    if (shouldUseRemoteApi()) {
      throw new Error("Uninstall binaries on the local device, not via Remote LAN.");
    }
    return localInvoke<boolean>("uninstall_binary", { name });
  },

  async updateYtDlp(): Promise<string> {
    if (shouldUseRemoteApi()) {
      throw new Error("Update the yt-dlp engine on the local device, not via Remote LAN.");
    }
    return localInvoke<string>("update_yt_dlp");
  },

  async defaultLibraryDir(): Promise<string> {
    if (shouldUseRemoteApi()) {
      throw new Error("Pick the library folder on the host device, not via Remote LAN.");
    }
    if (getAppRuntime() === "browser") {
      throw new Error("Folder picking requires the app runtime.");
    }
    return localInvoke<string>("default_library_dir");
  },

  async browseDirs(path?: string): Promise<DirBrowseResponse> {
    if (shouldUseRemoteApi()) {
      throw new Error("Browse folders on the local device, not via Remote LAN.");
    }
    if (getAppRuntime() === "browser") {
      throw new Error("Folder browsing requires the app runtime.");
    }
    return localInvoke("browse_dirs", { path: path ?? null });
  },

  async probeSidecar(name: string): Promise<SidecarProbe> {
    if (shouldUseRemoteApi()) {
      throw new Error("Probe sidecars on the local device, not via Remote LAN.");
    }
    if (getAppRuntime() === "browser") {
      throw new Error("Sidecar probing requires the app runtime.");
    }
    return localInvoke("probe_sidecar", { name });
  },

  async checkBinaryUpdates(): Promise<BinaryLatestVersions> {
    if (getAppRuntime() === "browser") {
      throw new Error("Binary update checks require the app runtime.");
    }
    return localInvoke("check_binary_updates", {});
  },

  async updateBinary(name: string): Promise<BinaryUpdateResult> {
    if (getAppRuntime() === "browser") {
      throw new Error("Binary updates require the app runtime.");
    }
    return localInvoke("update_binary", { name });
  },

  async rollbackBinary(name: string): Promise<BinaryUpdateResult> {
    if (getAppRuntime() === "browser") {
      throw new Error("Binary rollback requires the app runtime.");
    }
    return localInvoke("rollback_binary", { name });
  },

  async loadDemoScene(): Promise<string> {
    if (shouldUseRemoteApi()) {
      throw new Error("Load the demo scene on the local device, not via Remote LAN.");
    }
    return localInvoke<string>("load_demo_scene");
  },

  // ---- StashDB / stash-box enrichment (vault-backed API keys) ----

  /** Endpoints only expose has_key — keys never leave the host vault. */
  async listStashboxEndpoints(): Promise<StashBoxEndpoint[]> {
    return localOrRemote("list_stashbox_endpoints", undefined, "/api/stashbox/endpoints");
  },

  async saveStashboxEndpoint(args: {
    id?: string;
    name: string;
    endpoint: string;
    apiKey?: string;
  }): Promise<StashBoxEndpoint> {
    const { id, name, endpoint, apiKey } = args;
    if (shouldUseRemoteApi()) {
      return remoteFetch<StashBoxEndpoint>("/api/stashbox/endpoints", {
        method: "POST",
        body: JSON.stringify({ id, name, endpoint, api_key: apiKey }),
      });
    }
    return localInvoke<StashBoxEndpoint>("save_stashbox_endpoint", {
      id: id ?? null,
      name,
      endpoint,
      apiKey: apiKey ?? null,
    });
  },

  async deleteStashboxEndpoint(id: string): Promise<void> {
    if (shouldUseRemoteApi()) {
      await remoteFetch<void>(`/api/stashbox/endpoints/${id}`, { method: "DELETE" });
      return;
    }
    await localInvoke("delete_stashbox_endpoint", { id });
  },

  async testStashboxEndpoint(id: string): Promise<string> {
    if (shouldUseRemoteApi()) {
      const res = await remoteFetch<{ account: string }>(`/api/stashbox/endpoints/${id}/test`, {
        method: "POST",
      });
      return res.account;
    }
    return localInvoke<string>("test_stashbox_endpoint", { id });
  },

  /** Fingerprint-first, title fallback. Works local + Remote LAN. */
  async queryStashdbForScene(
    sceneId: string,
    endpointId?: string,
    fingerprintOnly = false,
  ): Promise<StashSceneMatch[]> {
    const body = {
      scene_id: sceneId,
      endpoint_id: endpointId ?? null,
      fingerprint_only: fingerprintOnly,
    };
    if (shouldUseRemoteApi()) {
      return remoteFetch<StashSceneMatch[]>("/api/stashbox/query", {
        method: "POST",
        body: JSON.stringify(body),
      });
    }
    return localInvoke<StashSceneMatch[]>("query_stashdb_for_scene", {
      sceneId,
      endpointId: endpointId ?? null,
      fingerprintOnly,
    });
  },

  /** Scenes with fingerprints but no StashDB link yet (batch Identify). */
  async listUnenrichedScenes(limit = 25): Promise<UnenrichedScenesResult> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<UnenrichedScenesResult>(`/api/stashbox/unenriched?limit=${limit}`);
    }
    return localInvoke<UnenrichedScenesResult>("list_unenriched_scenes", { limit });
  },

  async searchStashdbScenes(title: string, endpointId?: string): Promise<StashSceneMatch[]> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<StashSceneMatch[]>("/api/stashbox/search-scenes", {
        method: "POST",
        body: JSON.stringify({ title, endpoint_id: endpointId ?? null }),
      });
    }
    return localInvoke<StashSceneMatch[]>("search_stashdb_scenes", {
      title,
      endpointId: endpointId ?? null,
    });
  },

  async searchStashdbPerformers(name: string, endpointId?: string): Promise<StashPerformerMatch[]> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<StashPerformerMatch[]>("/api/stashbox/search-performers", {
        method: "POST",
        body: JSON.stringify({ name, endpoint_id: endpointId ?? null }),
      });
    }
    return localInvoke<StashPerformerMatch[]>("search_stashdb_performers", {
      name,
      endpointId: endpointId ?? null,
    });
  },

  async applyStashdbMatch(body: ApplyStashMatchRequest): Promise<Scene> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<Scene>("/api/stashbox/apply", {
        method: "POST",
        body: JSON.stringify(body),
      });
    }
    return localInvoke<Scene>("apply_stashdb_match", { body });
  },

  async submitStashdbFingerprints(
    sceneId: string,
    endpointId?: string,
  ): Promise<SubmitFingerprintsResult> {
    if (shouldUseRemoteApi()) {
      return remoteFetch<SubmitFingerprintsResult>("/api/stashbox/submit", {
        method: "POST",
        body: JSON.stringify({ scene_id: sceneId, endpoint_id: endpointId ?? null }),
      });
    }
    return localInvoke<SubmitFingerprintsResult>("submit_stashdb_fingerprints", {
      sceneId,
      endpointId: endpointId ?? null,
    });
  },

  /** Link a performer to a StashDB id (merges aliases, sets portrait if empty). */
  async linkPerformerStash(args: {
    performerId: string;
    stashId: string;
    image?: string;
    aliases?: string[];
  }): Promise<Performer> {
    const { performerId, stashId, image, aliases } = args;
    if (shouldUseRemoteApi()) {
      return remoteFetch<Performer>("/api/stashbox/link-performer", {
        method: "POST",
        body: JSON.stringify({
          performer_id: performerId,
          stash_id: stashId,
          image: image ?? null,
          aliases: aliases ?? [],
        }),
      });
    }
    return localInvoke<Performer>("link_performer_stash", {
      performerId,
      stashId,
      image: image ?? null,
      aliases: aliases ?? [],
    });
  },
};
