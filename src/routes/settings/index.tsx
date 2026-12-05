import { createFileRoute, Link } from "@tanstack/react-router";
import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "@/lib/api/client";
import { resolveAppVersion } from "@/lib/appVersion";
import { ConnectionStatusChip } from "@/components/ConnectionStatusChip";
import {
  buildCookieBookmarklet,
  COOKIE_EXTENSION_URL,
  COOKIE_IMPORT_STEPS,
  cookieHeaderToNetscape,
  importCookiesFromJson,
  importCookiesFromDevToolsTable,
  DEVTOOLS_COOKIE_CONSOLE_SNIPPET,
} from "@/lib/cookies/import";
import { useUnifiedSettings } from "@/hooks/useUnifiedSettings";
import { useSettingsStore } from "@/lib/stores/settings";
import { hasLocalBackend } from "@/lib/runtime";
import { open, save } from "@tauri-apps/plugin-dialog";
import { isAndroidTauri, mergeDiscoveredHosts } from "@/lib/lan-discovery";
import { enginePluginStatus } from "@/lib/engineHealth";
import {
  clearLanHistory,
  loadLanHistory,
  recordLanHost,
  type LanHistoryEntry,
} from "@/lib/lanHistory";
import QRCode from "react-qr-code";
import { getPluginSettingsPanels } from "@/lib/plugins/loader";
import { NamingTemplateEditor } from "@/components/NamingTemplateEditor";
import { SiteNamingOverrides } from "@/components/SiteNamingOverrides";
import { ShortcutMapSettings } from "@/components/ShortcutMapSettings";
import {
  buildSavedSearchBackup,
  parseSavedSearchBackup,
  savedSearchIdentityKey,
} from "@/lib/savedSearchBackup";
import { SETTINGS_TABS, visibleSettingsTabs, type SettingsTab } from "@/lib/settings/capabilities";
import type {
  BinaryLatestVersions,
  BinaryVersions,
  CookieSiteInfo,
  DiagnosticsData,
  DuplicateGroup,
  EngineMode,
  FfmpegStatus,
  LanHost,
  LogEntry,
  OrphanSidecar,
  SiteInfo,
  SidecarProbe,
  TermuxStatus,
  ThumbCacheStats,
  AppSettings,
  AppTheme,
  VaultStatus,
  WatchFolderStatus,
  ScheduledBackupStatus,
  LanTokenInfo,
  LanTokenScope,
} from "@/lib/types";
import { DuplicateGroupCard } from "@/components/DuplicateGroupCard";
import { DirectoryPickerDialog } from "@/components/DirectoryPickerDialog";
import { PerformanceDashboard } from "@/components/PerformanceDashboard";
import { StashboxSettingsCard } from "@/components/StashboxSettingsCard";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import * as Tabs from "@radix-ui/react-tabs";
import * as Switch from "@radix-ui/react-switch";
import { useTheme } from "@/lib/hooks/useTheme";
import { isAmoled, setAmoled } from "@/lib/amoled";
import { Sun, Moon, Monitor, Clock, Book, Contrast } from "lucide-react";
import { ChangelogDialog, useChangelogDialog } from "@/components/ChangelogDialog";
import { ExtLink } from "@/components/ExtLink";
import { CookieLoginButton } from "@/components/CookieLoginButton";

function parseSettingsTab(value: unknown): SettingsTab | undefined {
  if (typeof value !== "string") return undefined;
  return (SETTINGS_TABS as readonly string[]).includes(value) ? (value as SettingsTab) : undefined;
}

export const Route = createFileRoute("/settings/")({
  validateSearch: (search: Record<string, unknown>): { tab?: SettingsTab } => ({
    tab: parseSettingsTab(search.tab),
  }),
  component: SettingsPage,
});

function groupKey(group: DuplicateGroup) {
  return `${group.match_type}:${group.hash}`;
}

function formatBytesShort(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(1)} GB`;
}

// yt-dlp versions are dates (YYYY.MM.DD). Flag builds older than 90 days —
// yt-dlp itself warns and sites start blocking stale clients.
function isStaleYtDlp(version?: string): boolean {
  if (!version) return false;
  const m = version.match(/(\d{4})\.(\d{2})\.(\d{2})/);
  if (!m) return false;
  const released = Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
  return Date.now() - released > 90 * 24 * 60 * 60 * 1000;
}

const ENGINE_LABELS: Record<EngineMode, string> = {
  local: "Local (Desktop)",
  remote_lan: "Remote LAN",
  standalone: "Standalone (direct URLs only)",
};

const THEME_OPTIONS: { value: AppTheme; icon: typeof Sun; label: string }[] = [
  { value: "dark", icon: Moon, label: "Dark" },
  { value: "light", icon: Sun, label: "Light" },
  { value: "system", icon: Monitor, label: "System" },
  { value: "scheduled", icon: Clock, label: "Schedule" },
];

function AppearanceSection() {
  const { theme, setTheme } = useTheme();
  const { settings, updateSettings } = useUnifiedSettings();
  // Q44: local AMOLED overlay state (persisted in localStorage, see lib/amoled).
  const [amoled, setAmoledState] = useState(() => isAmoled());
  return (
    <div className="space-y-2">
      <p className="text-sm font-medium">Theme</p>
      <div className="flex flex-wrap gap-2">
        {THEME_OPTIONS.map(({ value, icon: Icon, label }) => (
          <Button
            key={value}
            size="sm"
            variant={theme === value ? "default" : "outline"}
            onClick={() => setTheme(value)}
          >
            <Icon className="mr-1 h-3.5 w-3.5" />
            {label}
          </Button>
        ))}
        <Button
          size="sm"
          variant={amoled ? "default" : "outline"}
          onClick={() => {
            const next = !amoled;
            setAmoled(next);
            setAmoledState(next);
          }}
          title="Pure-black backgrounds for AMOLED screens (dark themes only)"
          aria-pressed={amoled}
        >
          <Contrast className="mr-1 h-3.5 w-3.5" />
          AMOLED
        </Button>
      </div>
      {theme === "scheduled" && (
        <div className="flex flex-col gap-3 pt-1">
          <div className="flex items-center gap-3">
            <label className="text-xs text-[var(--color-muted-foreground)]">Dark from</label>
            <Input
              type="time"
              value={settings.theme_schedule_from ?? "19:00"}
              onChange={(e) => updateSettings({ theme_schedule_from: e.target.value })}
              className="w-32"
            />
          </div>
          <div className="flex items-center gap-3">
            <label className="text-xs text-[var(--color-muted-foreground)]">Light from</label>
            <Input
              type="time"
              value={settings.theme_schedule_to ?? "07:00"}
              onChange={(e) => updateSettings({ theme_schedule_to: e.target.value })}
              className="w-32"
            />
          </div>
          <p className="text-xs text-[var(--color-muted-foreground)]">
            Switch to dark at the dark time, light at the light time. Times are in your local
            timezone.
          </p>
        </div>
      )}
    </div>
  );
}

function SettingsPage() {
  const {
    runtime,
    caps,
    settings,
    updateSettings,
    hostSettings,
    setHostSettings,
    patchHostSettings,
    saveHostSettings,
    loading,
    error,
  } = useUnifiedSettings();

  const [runtimeLanToken, setRuntimeLanToken] = useState("");
  const displayLanToken = settings.lan_token ?? runtimeLanToken;
  const [testStatus, setTestStatus] = useState("");
  const [sites, setSites] = useState<SiteInfo[]>([]);
  const [cookieSites, setCookieSites] = useState<CookieSiteInfo[]>([]);
  const [selectedSite, setSelectedSite] = useState("");
  const [cookieText, setCookieText] = useState("");
  const [cookieJson, setCookieJson] = useState("");
  const [cookieTable, setCookieTable] = useState("");
  const [cookieStatus, setCookieStatus] = useState("");
  const [catchingCookies, setCatchingCookies] = useState(false);
  const [termux, setTermux] = useState<TermuxStatus | null>(null);
  const [termuxStatus, setTermuxStatus] = useState("");
  const [duplicates, setDuplicates] = useState<DuplicateGroup[]>([]);
  const [dupSelections, setDupSelections] = useState<Record<string, string>>({});
  const [deleteDupFiles, setDeleteDupFiles] = useState(false);
  const [mergingKey, setMergingKey] = useState<string | null>(null);
  const [dupStatus, setDupStatus] = useState("");
  const [scanning, setScanning] = useState(false);
  const [generatingThumbs, setGeneratingThumbs] = useState(false);
  const [probingDurations, setProbingDurations] = useState(false);
  const [scanProgress, setScanProgress] = useState("");
  const [scanResult, setScanResult] = useState("");
  const [watchFolderStatus, setWatchFolderStatus] = useState<WatchFolderStatus | null>(null);
  const [scheduledBackupStatus, setScheduledBackupStatus] = useState<ScheduledBackupStatus | null>(
    null,
  );
  const [ffmpegAvail, setFfmpegAvail] = useState<FfmpegStatus | null>(null);
  // Q13: binary versions card.
  const [binaryVersions, setBinaryVersions] = useState<BinaryVersions | null>(null);
  const [sidecarProbe, setSidecarProbe] = useState<Record<string, SidecarProbe> | null>(null);
  const [versionsLoading, setVersionsLoading] = useState(false);
  // Q17: clear thumbnail cache.
  const [clearingThumbs, setClearingThumbs] = useState(false);
  // Q19: orphan sidecar cleanup.
  const [orphans, setOrphans] = useState<OrphanSidecar[] | null>(null);
  const [orphansLoading, setOrphansLoading] = useState(false);
  const [orphanStatus, setOrphanStatus] = useState("");
  // Q43: thumbnail cache totals for the storage summary row.
  const [thumbStats, setThumbStats] = useState<ThumbCacheStats | null>(null);
  const [thumbStatsLoading, setThumbStatsLoading] = useState(false);
  // Issue #2: gate library walks on the Library tab (default Engine = no walk).
  // R07: deep links from Home checklist / first-run wizard use ?tab=.
  const navigateSettings = Route.useNavigate();
  const { tab: tabFromSearch } = Route.useSearch();
  const settingsTab: SettingsTab = tabFromSearch ?? "engine";
  function setSettingsTab(value: string) {
    const next = parseSettingsTab(value) ?? "engine";
    void navigateSettings({ search: (prev) => ({ ...prev, tab: next }), replace: true });
  }
  // Media vault: status shown on the Privacy tab, refreshed when it opens.
  const [vaultStatus, setVaultStatus] = useState<VaultStatus | null>(null);
  const [discoveredHosts, setDiscoveredHosts] = useState<LanHost[]>([]);
  const [discovering, setDiscovering] = useState(false);
  const [discoverStatus, setDiscoverStatus] = useState("");
  // Q35: recent LAN hosts (last successfully-used remote_host values).
  const [recentHosts, setRecentHosts] = useState<LanHistoryEntry[]>(() => loadLanHistory());
  // Q36: QR payload for the desktop LAN web link (computed on demand).
  const [webQrUrl, setWebQrUrl] = useState<string | null>(null);
  const [webQrLoading, setWebQrLoading] = useState(false);
  // QR pairing health check: resolved LAN base URL + last health/latency probe.
  const [lanBaseUrl, setLanBaseUrl] = useState<string | null>(null);
  const [lanHealth, setLanHealth] = useState("");
  const [checkingLanHealth, setCheckingLanHealth] = useState(false);
  // R28: labeled scoped LAN tokens
  const [lanScopedTokens, setLanScopedTokens] = useState<LanTokenInfo[]>([]);
  const [lanTokenLabel, setLanTokenLabel] = useState("");
  const [lanTokenScope, setLanTokenScope] = useState<LanTokenScope>("read");
  const [lanTokenCreating, setLanTokenCreating] = useState(false);
  const [createdLanSecret, setCreatedLanSecret] = useState<string | null>(null);
  const [appVersion, setAppVersion] = useState("…");
  const { open: showChangelog, setOpen: setShowChangelog } = useChangelogDialog(appVersion);
  const [installingBinary, setInstallingBinary] = useState<string | null>(null);
  const [binaryInstallStatus, setBinaryInstallStatus] = useState<string>("");
  const [updatingYtDlp, setUpdatingYtDlp] = useState(false);
  // #69: Binary update manager state.
  const [latestVersions, setLatestVersions] = useState<BinaryLatestVersions | null>(null);
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [updatingBinary, setUpdatingBinary] = useState<string | null>(null);
  const [updateStatus, setUpdateStatus] = useState<string>("");
  const [rollbackBinary, setRollbackBinary] = useState<string | null>(null);
  // Android: GitHub latest yt-dlp tag vs the embedded engine version. The
  // embedded engine can't self-update to an arbitrary tag, but it *can* be
  // stale relative to upstream — surface that as a hint next to Update.
  const [mobileLatestYtDlp, setMobileLatestYtDlp] = useState<string | null>(null);
  const [checkingEngineUpdate, setCheckingEngineUpdate] = useState(false);
  const [engineUpdateStatus, setEngineUpdateStatus] = useState<string>("");
  const [diagnosticsCopyStatus, setDiagnosticsCopyStatus] = useState<string | null>(null);
  const [backupStatus, setBackupStatus] = useState<string | null>(null);
  const [backupBusy, setBackupBusy] = useState(false);
  const [libraryBackupStatus, setLibraryBackupStatus] = useState<string | null>(null);
  const [libraryBackupBusy, setLibraryBackupBusy] = useState(false);
  const [savedSearchBackupStatus, setSavedSearchBackupStatus] = useState<string | null>(null);
  const [savedSearchBackupBusy, setSavedSearchBackupBusy] = useState(false);
  const [includeRemoteCreds, setIncludeRemoteCreds] = useState(false);
  const [pickingFolder, setPickingFolder] = useState(false);
  const [folderPickerOpen, setFolderPickerOpen] = useState(false);
  const [libraryPickerStatus, setLibraryPickerStatus] = useState("");
  const [diagnostics, setDiagnostics] = useState<DiagnosticsData | null>(null);
  const [diagnosticsLoading, setDiagnosticsLoading] = useState(false);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [logsLoading, setLogsLoading] = useState(false);
  const [clearingLogs, setClearingLogs] = useState(false);

  useEffect(() => {
    void resolveAppVersion().then(setAppVersion);
  }, []);

  useEffect(() => {
    if (!caps.lanServer || !settings.lan_enabled) return;
    if (displayLanToken) return;
    void api
      .startLanServer(settings.lan_port)
      .then((r) => {
        setRuntimeLanToken(r.token);
        updateSettings({ lan_token: r.token || undefined });
      })
      .catch(console.error);
  }, [caps.lanServer, settings.lan_enabled, settings.lan_port, displayLanToken, updateSettings]);

  const runLanDiscovery = useCallback(
    async (autoSelect = false) => {
      setDiscovering(true);
      setDiscoverStatus("Searching LAN for ArcHive on port 8787…");
      try {
        const found = mergeDiscoveredHosts(await api.discoverLanHosts(6000));
        setDiscoveredHosts(found);
        if (found.length === 0) {
          setDiscoverStatus(
            "No hosts found. Ensure desktop is running (bun run android:dev starts it on :8787).",
          );
        } else {
          setDiscoverStatus(`Found ${found.length} host(s). Tap one to connect.`);
          if (autoSelect && !settings.remote_host?.trim() && found[0]) {
            updateSettings({ remote_host: found[0].url, remote_token: undefined });
          }
        }
      } catch (e) {
        setDiscoverStatus(e instanceof Error ? e.message : "Discovery failed");
        setDiscoveredHosts(mergeDiscoveredHosts([]));
      } finally {
        setDiscovering(false);
      }
    },
    [settings.remote_host, updateSettings],
  );

  useEffect(() => {
    if (settings.engine_mode !== "remote_lan" || !caps.lanDiscovery) return;
    const timer = window.setTimeout(() => {
      void runLanDiscovery(true);
    }, 0);
    return () => window.clearTimeout(timer);
  }, [settings.engine_mode, caps.lanDiscovery, runLanDiscovery]);

  useEffect(() => {
    if (!caps.libraryScanLocal) return;
    let unlisten: (() => void) | undefined;
    void api
      .subscribeScanProgress((p) => {
        setScanProgress(`Scanned ${p.scanned} — added ${p.added}, updated ${p.updated}`);
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => unlisten?.();
  }, [caps.libraryScanLocal]);

  const refreshWatchFolderStatus = useCallback(() => {
    void api
      .getWatchFolderStatus()
      .then(setWatchFolderStatus)
      .catch(() => setWatchFolderStatus(null));
  }, []);

  useEffect(() => {
    if (settingsTab !== "library") return;
    refreshWatchFolderStatus();
    let unlisten: (() => void) | undefined;
    void api
      .subscribeWatchImport((ev) => {
        setWatchFolderStatus((prev) => ({
          enabled: prev?.enabled ?? true,
          watching: prev?.watching ?? true,
          watch_path: prev?.watch_path,
          last_message: `Imported "${ev.title}"`,
        }));
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => unlisten?.();
  }, [settingsTab, refreshWatchFolderStatus]);

  async function refreshCookies() {
    try {
      setCookieSites(await api.listCookieSites());
    } catch {
      /* remote not configured yet */
    }
  }

  useEffect(() => {
    void api.listSites().then(setSites).catch(console.error);
    void api
      .listCookieSites()
      .then(setCookieSites)
      .catch(() => {});
  }, []);

  async function copyLanToken() {
    if (!displayLanToken) return;
    await navigator.clipboard.writeText(displayLanToken);
    setTestStatus("LAN token copied — paste into mobile Settings → Engine → Remote token.");
  }

  /** Shared by "Copy web link" and the QR code (Q36): same URL, one code path. */
  async function resolveLanWebUrl(): Promise<string> {
    const port = settings.lan_port;
    const token = displayLanToken?.trim();
    let base = `http://127.0.0.1:${port}`;
    if (settings.lan_enabled) {
      try {
        const headers: HeadersInit = token ? { Authorization: `Bearer ${token}` } : {};
        const res = await fetch(`http://127.0.0.1:${port}/api/health`, { headers });
        if (res.ok) {
          const health = (await res.json()) as { lan_url?: string };
          if (health.lan_url) base = health.lan_url;
        }
      } catch {
        // fall back to localhost
      }
    }
    return token ? `${base}/?token=${encodeURIComponent(token)}` : `${base}/`;
  }

  async function copyWebLink() {
    const url = await resolveLanWebUrl();
    const base = url.split("/?")[0];
    await navigator.clipboard.writeText(url);
    setTestStatus(`Web UI link copied. Open on phone: ${base}/ — folder browser at ${base}/files`);
  }

  async function showWebQr() {
    if (webQrLoading) return;
    if (webQrUrl) {
      setWebQrUrl(null);
      return;
    }
    setWebQrLoading(true);
    try {
      setWebQrUrl(await resolveLanWebUrl());
    } finally {
      setWebQrLoading(false);
    }
  }

  /** Probe the local LAN server health endpoint and report latency. */
  async function testLanServer() {
    if (checkingLanHealth) return;
    setCheckingLanHealth(true);
    setLanHealth("Probing LAN server…");
    try {
      const token = displayLanToken?.trim();
      const headers: HeadersInit = token ? { Authorization: `Bearer ${token}` } : {};
      const started = performance.now();
      const res = await fetch(`http://127.0.0.1:${settings.lan_port}/api/health`, {
        headers,
      });
      const ms = Math.round(performance.now() - started);
      if (!res.ok) {
        setLanHealth(`LAN server responded with HTTP ${res.status} (${ms} ms).`);
        return;
      }
      const health = (await res.json()) as { lan_url?: string; version?: string };
      if (health.lan_url) setLanBaseUrl(health.lan_url);
      setLanHealth(`LAN server OK (${ms} ms)${health.version ? ` — v${health.version}` : ""}.`);
    } catch (e) {
      setLanHealth(
        e instanceof Error ? `LAN server unreachable: ${e.message}` : "LAN server unreachable",
      );
    } finally {
      setCheckingLanHealth(false);
    }
  }

  async function regenerateLanToken() {
    const result = await api.regenerateLanServer(settings.lan_port);
    setRuntimeLanToken(result.token);
    updateSettings({ lan_enabled: true, lan_token: result.token || undefined });
    setTestStatus("LAN token regenerated. Update mobile clients with the new token.");
  }

  const refreshLanScopedTokens = useCallback(async () => {
    if (!caps.lanServer) return;
    try {
      setLanScopedTokens(await api.listLanTokens());
    } catch (e) {
      console.error("[settings] listLanTokens failed:", e);
    }
  }, [caps.lanServer]);

  useEffect(() => {
    if (!settings.lan_enabled || !caps.lanServer) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- load token list when LAN is on
    void refreshLanScopedTokens();
  }, [settings.lan_enabled, caps.lanServer, refreshLanScopedTokens]);

  async function createScopedLanToken() {
    const label = lanTokenLabel.trim();
    if (!label) {
      setTestStatus("Enter a label for the new LAN token.");
      return;
    }
    setLanTokenCreating(true);
    try {
      const created = await api.createLanToken(label, lanTokenScope);
      setCreatedLanSecret(created.token);
      setLanTokenLabel("");
      await refreshLanScopedTokens();
      setTestStatus(`Created ${created.info.scope} token “${created.info.label}” — copy it now.`);
    } catch (e) {
      setTestStatus(e instanceof Error ? e.message : "Failed to create LAN token");
    } finally {
      setLanTokenCreating(false);
    }
  }

  async function revokeScopedLanToken(id: string, label: string) {
    if (!window.confirm(`Revoke token “${label}”? Devices using it will lose access.`)) return;
    try {
      await api.revokeLanToken(id);
      await refreshLanScopedTokens();
      setTestStatus(`Revoked token “${label}”.`);
    } catch (e) {
      setTestStatus(e instanceof Error ? e.message : "Failed to revoke LAN token");
    }
  }

  async function enableLan() {
    const result = await api.startLanServer(settings.lan_port);
    setRuntimeLanToken(result.token);
    updateSettings({ lan_enabled: true, lan_token: result.token });
  }

  function selectDiscoveredHost(host: LanHost) {
    updateSettings({ remote_host: host.url, remote_token: undefined });
    setRecentHosts(recordLanHost(host.url, { name: host.name, hasToken: false }));
    setDiscoverStatus(`Selected ${host.url} (no token)`);
    if (hostSettings) {
      void persistBackendSettings({
        remote_host: host.url,
        remote_token: undefined,
        engine_mode: "remote_lan",
      }).catch(() => {});
    }
  }

  /** Q35: one-tap reconnect to a previously-used host. */
  function connectRecentHost(entry: LanHistoryEntry) {
    updateSettings({ remote_host: entry.url, engine_mode: "remote_lan" });
    setRecentHosts(
      recordLanHost(entry.url, {
        name: entry.name,
        hasToken: Boolean(useSettingsStore.getState().settings.remote_token?.trim()),
      }),
    );
    if (hostSettings) {
      const s = useSettingsStore.getState().settings;
      void persistBackendSettings({
        remote_host: entry.url,
        remote_token: s.remote_token?.trim() || undefined,
        engine_mode: "remote_lan",
      }).catch(() => {});
    }
    setTestStatus(`Reconnecting to ${entry.url}…`);
  }

  function forgetRecentHosts() {
    clearLanHistory();
    setRecentHosts([]);
  }

  async function testRemote() {
    try {
      const health = await api.testRemoteConnection(
        settings.remote_host || "",
        settings.remote_token,
      );
      const authNote =
        health.auth_required === false ? " — no token required" : " — token required";
      setTestStatus(`Connected to ArcHive v${health.version}${authNote}`);
      // Q35: only successful connections earn a history entry.
      const host = (settings.remote_host || "").trim();
      if (host) {
        setRecentHosts(recordLanHost(host, { hasToken: Boolean(settings.remote_token?.trim()) }));
      }
    } catch {
      setTestStatus("Connection failed");
    }
  }

  async function runLibraryScan() {
    setScanning(true);
    setScanProgress("Starting scan…");
    setScanResult("");
    try {
      const result = await api.scanLibrary();
      setScanResult(`Done — added ${result.added}, updated ${result.updated}`);
      setScanProgress("");
    } catch (e) {
      setScanResult(e instanceof Error ? e.message : "Scan failed");
    } finally {
      setScanning(false);
    }
  }

  async function runGenerateThumbs() {
    setGeneratingThumbs(true);
    setScanResult("");
    try {
      const result = await api.generateMissingThumbs();
      const parts = [`Generated ${result.generated} thumbnail${result.generated === 1 ? "" : "s"}`];
      if (result.errors > 0) {
        parts.push(`${result.errors} failed`);
      }
      setScanResult(parts.join(", "));
    } catch (e) {
      setScanResult(e instanceof Error ? e.message : "Thumb generation failed");
    } finally {
      setGeneratingThumbs(false);
    }
  }

  async function runProbeDurations() {
    setProbingDurations(true);
    setScanResult("");
    try {
      const result = await api.probeLibraryDurations(2);
      const parts = [`Probed ${result.probed} duration${result.probed === 1 ? "" : "s"}`];
      if (result.errors > 0) {
        parts.push(`${result.errors} failed`);
      }
      setScanResult(parts.join(", "));
    } catch (e) {
      setScanResult(e instanceof Error ? e.message : "Probe failed");
    } finally {
      setProbingDurations(false);
    }
  }

  useEffect(() => {
    void api
      .ffmpegStatus()
      .then(setFfmpegAvail)
      .catch(() => setFfmpegAvail({ ffmpeg_available: false, ffprobe_available: false }));
  }, []);

  // Q13: binary version card (yt-dlp / gallery-dl / ffmpeg / ffprobe).
  const refreshVersions = useCallback(async () => {
    setVersionsLoading(true);
    try {
      const v = await api.binaryVersions();
      setBinaryVersions(v);
      // On mobile, a missing ffmpeg/ffprobe needs a reason, not just
      // "not found": probe whether the sidecar is bundled at all.
      if (runtime === "mobile-tauri" && (!v.ffmpeg_version || !v.ffprobe_version)) {
        try {
          const [ffmpeg, ffprobe] = await Promise.all([
            api.probeSidecar("ffmpeg"),
            api.probeSidecar("ffprobe"),
          ]);
          setSidecarProbe({ ffmpeg, ffprobe });
          // Promote successful probe version lines into the version cards.
          const next = { ...v };
          if (!next.ffmpeg_version && ffmpeg.detail.toLowerCase().includes("ffmpeg version")) {
            next.ffmpeg_version = ffmpeg.detail;
          }
          if (!next.ffprobe_version && ffprobe.detail.toLowerCase().includes("ffprobe version")) {
            next.ffprobe_version = ffprobe.detail;
          }
          setBinaryVersions(next);
        } catch {
          setSidecarProbe(null);
        }
      } else {
        setSidecarProbe(null);
      }
    } catch {
      setBinaryVersions(null);
      setSidecarProbe(null);
    } finally {
      setVersionsLoading(false);
    }
  }, [runtime]);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void refreshVersions();
  }, [refreshVersions]);

  // Media vault status (Privacy tab). Cheap local call; the vault is a
  // session lock in the backend, so this also reports the item count.
  const refreshVaultStatus = useCallback(async () => {
    try {
      setVaultStatus(await api.vaultStatus());
    } catch {
      setVaultStatus(null);
    }
  }, []);

  // #33: In-app diagnostics log viewer + export.
  const loadDiagnostics = useCallback(async () => {
    setDiagnosticsLoading(true);
    try {
      const data = await api.getDiagnostics();
      setDiagnostics(data);
    } catch (e) {
      void e;
    } finally {
      setDiagnosticsLoading(false);
    }
  }, []);

  const loadLogs = useCallback(async () => {
    setLogsLoading(true);
    try {
      const entries = await api.getRecentLogs(200);
      setLogs(entries);
    } catch (e) {
      void e;
    } finally {
      setLogsLoading(false);
    }
  }, []);

  const refreshScheduledBackupStatus = useCallback(() => {
    void api
      .getScheduledBackupStatus()
      .then(setScheduledBackupStatus)
      .catch(() => setScheduledBackupStatus(null));
  }, []);

  // #33: Load diagnostics + logs on mount.
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void loadDiagnostics();
    void loadLogs();
  }, [loadDiagnostics, loadLogs]);

  useEffect(() => {
    if (settingsTab !== "diagnostics") return;
    refreshScheduledBackupStatus();
    const id = window.setInterval(refreshScheduledBackupStatus, 15_000);
    return () => window.clearInterval(id);
  }, [settingsTab, refreshScheduledBackupStatus]);

  // Q17: clear all thumbnail references (sidecar files stay on disk; the
  // orphan cleaner below removes leftovers). Regenerate via "Generate missing
  // thumbs" afterwards.
  async function runClearThumbs() {
    if (!window.confirm("Clear all scene thumbnails? You can regenerate them afterwards.")) {
      return;
    }
    setClearingThumbs(true);
    setScanResult("");
    try {
      const result = await api.clearAllThumbs();
      setScanResult(
        `Cleared ${result.cleared} thumbnail${result.cleared === 1 ? "" : "s"}. Run "Generate missing thumbs" to rebuild.`,
      );
    } catch (e) {
      setScanResult(e instanceof Error ? e.message : "Clear failed");
    } finally {
      setClearingThumbs(false);
    }
  }

  // Q19: orphan sidecar scan + cleanup with count/size totals.
  async function loadOrphans() {
    setOrphansLoading(true);
    setOrphanStatus("");
    try {
      setOrphans(await api.listOrphanSidecars());
    } catch (e) {
      setOrphanStatus(e instanceof Error ? e.message : "Orphan scan failed");
      setOrphans(null);
    } finally {
      setOrphansLoading(false);
    }
  }

  async function deleteOneOrphan(path: string) {
    try {
      await api.deleteOrphanSidecar(path);
      setOrphans((prev) => prev?.filter((o) => o.path !== path) ?? prev);
    } catch (e) {
      setOrphanStatus(e instanceof Error ? e.message : "Delete failed");
    }
  }

  async function deleteAllOrphans() {
    if (!orphans || orphans.length === 0) return;
    if (!window.confirm(`Delete all ${orphans.length} orphan sidecars?`)) return;
    setOrphansLoading(true);
    try {
      for (const o of orphans) {
        await api.deleteOrphanSidecar(o.path);
      }
      setOrphans([]);
      setOrphanStatus("All orphan sidecars deleted.");
    } catch (e) {
      setOrphanStatus(e instanceof Error ? e.message : "Bulk delete failed");
      await loadOrphans();
    } finally {
      setOrphansLoading(false);
    }
  }

  // Issue #2: single-pass orphan + thumb totals for the Library storage card.
  const loadStorageStats = useCallback(async () => {
    setOrphansLoading(true);
    setThumbStatsLoading(true);
    setOrphanStatus("");
    try {
      const stats = await api.libraryStorageStats();
      setOrphans(stats.orphans);
      setThumbStats(stats.thumb_cache);
    } catch (e) {
      setOrphanStatus(e instanceof Error ? e.message : "Storage scan failed");
      setOrphans(null);
      setThumbStats(null);
    } finally {
      setOrphansLoading(false);
      setThumbStatsLoading(false);
    }
  }, []);

  // Issue #2: pre-load only when Library tab is active (not on every Settings mount).
  useEffect(() => {
    if (settingsTab !== "library") return;
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void loadStorageStats();
  }, [settingsTab, loadStorageStats]);

  // Vault status is only needed on the Privacy tab.
  useEffect(() => {
    if (settingsTab !== "privacy") return;
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void refreshVaultStatus();
  }, [settingsTab, refreshVaultStatus]);

  async function saveCookies() {
    if (!selectedSite || !cookieText.trim()) return;
    try {
      await api.saveSiteCookies(selectedSite, cookieText);
      setCookieText("");
      const where =
        runtime === "mobile-tauri" &&
        (settings.engine_mode === "local" || settings.engine_mode === "standalone")
          ? "on this device"
          : settings.engine_mode === "remote_lan"
            ? "on the LAN host"
            : "";
      setCookieStatus(where ? `Cookies saved ${where}.` : "Cookies saved.");
      await refreshCookies();
    } catch (e) {
      setCookieStatus(e instanceof Error ? e.message : "Failed to save cookies");
    }
  }

  async function importDevToolsCookies() {
    if (!selectedSite || !cookieTable.trim()) return;
    try {
      const netscape = importCookiesFromDevToolsTable(cookieTable, selectedSite);
      setCookieText(netscape);
      await api.saveSiteCookies(selectedSite, netscape);
      setCookieTable("");
      setCookieStatus(`Imported ${netscape.split("\n").length - 4} cookies from DevTools table.`);
      await refreshCookies();
    } catch (e) {
      setCookieStatus(e instanceof Error ? e.message : "Import failed");
    }
  }

  async function copyConsoleSnippet() {
    await navigator.clipboard.writeText(DEVTOOLS_COOKIE_CONSOLE_SNIPPET);
    setCookieStatus(
      "Console snippet copied. Run it on the logged-in site tab, then paste JSON below. Note: httpOnly cookies need DevTools table import.",
    );
  }

  async function importJsonCookies() {
    if (!selectedSite || !cookieJson.trim()) return;
    try {
      const netscape = importCookiesFromJson(cookieJson, selectedSite);
      setCookieText(netscape);
      await api.saveSiteCookies(selectedSite, netscape);
      setCookieJson("");
      setCookieStatus(`Imported ${netscape.split("\n").length - 4} cookie lines.`);
      await refreshCookies();
    } catch (e) {
      setCookieStatus(e instanceof Error ? e.message : "Import failed");
    }
  }

  function copyBookmarklet() {
    const site = cookieSitesList.find((s) => s.id === selectedSite);
    if (!site) {
      setCookieStatus("Select a site first.");
      return;
    }
    const bookmarklet = buildCookieBookmarklet(site.base_url);
    void navigator.clipboard.writeText(bookmarklet);
    setCookieStatus("Bookmarklet copied. Create a browser bookmark with the pasted URL.");
  }

  async function removeCookies(siteId: string) {
    await api.deleteSiteCookies(siteId);
    await refreshCookies();
  }

  // ---- Android in-app cookie harvest (manual "Save cookies") ----
  const catchCancelledRef = useRef(false);
  useEffect(
    () => () => {
      catchCancelledRef.current = true;
    },
    [],
  );

  function hostOf(url: string): string {
    try {
      return new URL(url).hostname;
    } catch {
      return "";
    }
  }

  async function catchLoginCookies() {
    if (!selectedSite) {
      setCookieStatus("Select a site first.");
      return;
    }
    setCookieStatus("Opening the in-app login window — log in there, then tap “Save cookies”.");
    try {
      await api.openCookieLogin(selectedSite);
    } catch (e) {
      setCookieStatus(e instanceof Error ? e.message : "Could not open the login window.");
      return;
    }

    const site = selectedSite;
    const fallbackDomain = hostOf(cookieSitesList.find((s) => s.id === site)?.base_url ?? "");
    // ~11 minutes at 2s intervals — a poll counter avoids impure Date.now() in render scope.
    const maxAttempts = 330;
    let attempts = 0;
    catchCancelledRef.current = false;
    setCatchingCookies(true);

    const poll = async () => {
      if (catchCancelledRef.current) return;
      try {
        const result = await api.pollCookieHarvest();
        if (result.state === "harvest" && result.harvest) {
          const domain = result.harvest.domain || fallbackDomain;
          const netscape = cookieHeaderToNetscape(result.harvest.cookie_header, domain);
          const count = netscape.split("\n").filter((l) => l && !l.startsWith("#")).length;
          await api.saveSiteCookies(site, netscape);
          setCookieText(netscape);
          setCookieStatus(`Saved ${count} cookies for ${site}.`);
          setCatchingCookies(false);
          await refreshCookies();
          return;
        }
        if (result.state === "cancelled") {
          setCookieStatus(`Cookie capture for ${site} was cancelled — nothing saved.`);
          setCatchingCookies(false);
          return;
        }
        if (result.state === "timeout") {
          setCookieStatus(`Cookie capture for ${site} timed out after 10 minutes — nothing saved.`);
          setCatchingCookies(false);
          return;
        }
      } catch (e) {
        setCookieStatus(e instanceof Error ? e.message : "Cookie capture failed.");
        setCatchingCookies(false);
        return;
      }
      if (attempts++ >= maxAttempts) {
        setCookieStatus(
          "Cookie capture timed out. Try again and tap “Save cookies” within 10 minutes.",
        );
        setCatchingCookies(false);
        return;
      }
      window.setTimeout(poll, 2000);
    };
    window.setTimeout(poll, 2000);
  }

  // ---- Termux handoff (custom fork RUN_COMMAND bridge) ----
  useEffect(() => {
    if (runtime !== "mobile-tauri") return;
    void api
      .termuxStatus()
      .then(setTermux)
      .catch(() => setTermux(null));
  }, [runtime]);

  async function pushCookiesToTermux(siteId: string) {
    setTermuxStatus(`Sending ${siteId} cookies to Termux…`);
    try {
      await api.termuxPushCookies(siteId);
      setTermuxStatus(
        `Wrote ~/arc-hive/${siteId}.cookies in Termux. If nothing happens, set allow-external-apps = true in Termux's termux.properties.`,
      );
    } catch (e) {
      setTermuxStatus(e instanceof Error ? e.message : "Termux handoff failed.");
    }
  }

  async function installBinary(name: "yt-dlp" | "gallery-dl") {
    setInstallingBinary(name);
    setBinaryInstallStatus(`Installing ${name}…`);
    try {
      const result = name === "yt-dlp" ? await api.installYtDlp() : await api.installGalleryDl();
      setBinaryInstallStatus(
        `${name} installed${result.path ? ` to ${result.path}` : ""}. Refresh versions to verify.`,
      );
    } catch (e) {
      setBinaryInstallStatus(e instanceof Error ? e.message : `Failed to install ${name}`);
    } finally {
      setInstallingBinary(null);
      void refreshVersions();
    }
  }

  async function uninstallBinary(name: "yt-dlp" | "gallery-dl") {
    setInstallingBinary(name);
    setBinaryInstallStatus(`Uninstalling ${name}…`);
    try {
      await api.uninstallBinary(name);
      setBinaryInstallStatus(`${name} removed. Refresh versions to verify.`);
    } catch (e) {
      setBinaryInstallStatus(e instanceof Error ? e.message : `Failed to uninstall ${name}`);
    } finally {
      setInstallingBinary(null);
      void refreshVersions();
    }
  }

  // Standalone/mobile: update the embedded yt-dlp engine in place.
  // The download can take several minutes — nudge the status text if the
  // backend hasn't answered after 60s (the backend itself times out at 10m).
  async function updateYtDlpEngine() {
    if (updatingYtDlp) return;
    setUpdatingYtDlp(true);
    setBinaryInstallStatus("Updating yt-dlp engine… (downloads ~30–60 MB)");
    const nudge = setTimeout(() => {
      setBinaryInstallStatus(
        "Still updating… the engine download can take several minutes on slow networks.",
      );
    }, 60_000);
    try {
      const msg = await api.updateYtDlp();
      setBinaryInstallStatus(msg || "yt-dlp engine updated. Refresh versions to verify.");
    } catch (e) {
      setBinaryInstallStatus(e instanceof Error ? e.message : "yt-dlp update failed");
    } finally {
      clearTimeout(nudge);
      setUpdatingYtDlp(false);
      void refreshVersions();
    }
  }

  // Android: check whether the embedded yt-dlp engine is behind upstream.
  // The engine can't update to an arbitrary GitHub tag, but a stale engine
  // gets blocked by sites — so compare and nudge the user to Update.
  async function checkEngineUpdate() {
    if (checkingEngineUpdate) return;
    setCheckingEngineUpdate(true);
    setEngineUpdateStatus("");
    try {
      const latest = await api.checkBinaryUpdates();
      setMobileLatestYtDlp(latest.ytdlp_latest ?? null);
      const current = binaryVersions?.ytdlp_version;
      if (latest.ytdlp_latest && current && latest.ytdlp_latest !== current) {
        setEngineUpdateStatus(
          `Embedded yt-dlp v${current} is behind upstream v${latest.ytdlp_latest} — tap Update below.`,
        );
      } else if (latest.ytdlp_latest && !current) {
        setEngineUpdateStatus("Could not read the embedded yt-dlp version.");
      } else {
        setEngineUpdateStatus("Embedded yt-dlp engine is up to date.");
      }
    } catch (e) {
      setEngineUpdateStatus(e instanceof Error ? e.message : "Failed to check for engine updates");
    } finally {
      setCheckingEngineUpdate(false);
    }
  }

  // #69: Check GitHub for the latest release versions of yt-dlp and gallery-dl.
  async function checkForBinaryUpdates() {
    if (checkingUpdates) return;
    setCheckingUpdates(true);
    setUpdateStatus("");
    try {
      const latest = await api.checkBinaryUpdates();
      setLatestVersions(latest);
      const available: string[] = [];
      if (latest.ytdlp_latest && latest.ytdlp_latest !== binaryVersions?.ytdlp_version) {
        available.push(`yt-dlp v${latest.ytdlp_latest}`);
      }
      if (
        latest.gallery_dl_latest &&
        latest.gallery_dl_latest !== binaryVersions?.gallery_dl_version
      ) {
        available.push(`gallery-dl v${latest.gallery_dl_latest}`);
      }
      if (available.length > 0) {
        setUpdateStatus(`Updates available: ${available.join(", ")}`);
      } else {
        setUpdateStatus("All binaries are up to date.");
      }
    } catch (e) {
      setUpdateStatus(e instanceof Error ? e.message : "Failed to check for updates");
    } finally {
      setCheckingUpdates(false);
    }
  }

  // #69: Update a desktop binary with rollback support.
  async function updateDesktopBinary(name: "yt-dlp" | "gallery-dl") {
    if (updatingBinary) return;
    setUpdatingBinary(name);
    setUpdateStatus(`Updating ${name}…`);
    try {
      const result = await api.updateBinary(name);
      setUpdateStatus(result.message);
      if (result.updated) {
        void refreshVersions();
      }
    } catch (e) {
      setUpdateStatus(e instanceof Error ? e.message : `Failed to update ${name}`);
    } finally {
      setUpdatingBinary(null);
    }
  }

  // #69: Rollback a binary to its .bak backup, if one exists.
  async function rollbackDesktopBinary(name: "yt-dlp" | "gallery-dl") {
    if (rollbackBinary) return;
    setRollbackBinary(name);
    setUpdateStatus(`Rolling back ${name}…`);
    try {
      const result = await api.rollbackBinary(name);
      setUpdateStatus(result.message);
      void refreshVersions();
    } catch (e) {
      setUpdateStatus(e instanceof Error ? e.message : `Failed to rollback ${name}`);
    } finally {
      setRollbackBinary(null);
    }
  }

  // Folder picker for the download output path (on-device backends).
  // Mobile uses the in-app browser: the native dialog plugin can only pick
  // files (ACTION_GET_CONTENT) on Android, not directories.
  async function pickLibraryFolder() {
    if (!hostSettings || pickingFolder) return;
    if (runtime === "mobile-tauri") {
      setFolderPickerOpen(true);
      return;
    }
    setPickingFolder(true);
    setLibraryPickerStatus("");
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: "Choose download folder",
        defaultPath: hostSettings.library_path || undefined,
      });
      if (typeof selected === "string" && selected.trim()) {
        patchHostSettings({ library_path: selected });
        setLibraryPickerStatus("Folder selected — press Save to apply.");
      }
    } catch (e) {
      setLibraryPickerStatus(
        e instanceof Error ? e.message : "Folder picker failed — type the path manually.",
      );
    } finally {
      setPickingFolder(false);
    }
  }

  async function resetLibraryFolder() {
    setLibraryPickerStatus("");
    try {
      const dir = await api.defaultLibraryDir();
      patchHostSettings({ library_path: dir });
      setLibraryPickerStatus("Reset to app default — press Save to apply.");
    } catch (e) {
      setLibraryPickerStatus(e instanceof Error ? e.message : "Reset failed");
    }
  }

  // Library-card save with visible feedback: backend validation (e.g. an
  // unwritable picked folder) rejects here instead of failing silently.
  async function saveLibrarySettings() {
    if (!hostSettings) return;
    setLibraryPickerStatus("Saving…");
    try {
      await saveHostSettings();
      setLibraryPickerStatus("Saved.");
      refreshWatchFolderStatus();
    } catch (e) {
      setLibraryPickerStatus(e instanceof Error ? e.message : "Save failed");
    }
  }

  // #33: In-app diagnostics log viewer + export (callbacks declared above).
  async function handleClearLogs() {
    if (!window.confirm("Clear all log entries? This cannot be undone.")) return;
    setClearingLogs(true);
    try {
      await api.clearLogs();
      setLogs([]);
    } finally {
      setClearingLogs(false);
    }
  }

  async function handleExportDiagnostics() {
    setDiagnosticsCopyStatus(null);
    try {
      const data = diagnostics ?? (await api.getDiagnostics());
      const text = JSON.stringify(data, null, 2);
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(text);
        setDiagnosticsCopyStatus("Copied diagnostics JSON to clipboard.");
        return;
      }
      // Fallback for environments without Clipboard API (some WebViews).
      const blob = new Blob([text], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `archhive-diagnostics-${Date.now()}.json`;
      document.body.appendChild(a);
      a.click();
      a.remove();
      URL.revokeObjectURL(url);
      setDiagnosticsCopyStatus("Downloaded diagnostics JSON (clipboard unavailable).");
    } catch (e) {
      setDiagnosticsCopyStatus(e instanceof Error ? e.message : "Failed to copy diagnostics JSON.");
    }
  }

  async function handleExportSettingsBackup() {
    setBackupStatus(null);
    setBackupBusy(true);
    try {
      const backup = await api.exportSettingsBackup();
      const text = JSON.stringify(backup, null, 2);
      const filename = `archhive-settings-backup-${Date.now()}.json`;

      // Android WebView: neither Web Share with files nor <a download>
      // reliably surfaces the file — share it through the system sheet
      // (FileProvider) so it can be saved to Drive/Files.
      if (runtime === "mobile-tauri") {
        await api.shareTextFile(filename, text, "ArcHive settings backup");
        setBackupStatus(
          `Shared ${backup.cookies.length} cookie site(s). Save the file from the share sheet.`,
        );
        return;
      }
      const file = new File([text], filename, { type: "application/json" });

      // Android WebView: <a download> often does nothing useful — use Share sheet.
      const nav = navigator as Navigator & {
        canShare?: (data: ShareData) => boolean;
        share?: (data: ShareData) => Promise<void>;
      };
      if (typeof nav.share === "function") {
        const shareData: ShareData = { files: [file], title: "ArcHive settings backup" };
        if (!nav.canShare || nav.canShare(shareData)) {
          await nav.share(shareData);
          setBackupStatus(
            `Shared ${backup.cookies.length} cookie site(s). Save the file to Drive/Files from the share sheet.`,
          );
          return;
        }
      }

      const blob = new Blob([text], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = filename;
      document.body.appendChild(a);
      a.click();
      a.remove();
      URL.revokeObjectURL(url);
      setBackupStatus(
        `Exported settings + ${backup.cookies.length} cookie site(s). Keep this file private — it contains secrets.`,
      );
    } catch (e) {
      if (e instanceof Error && e.name === "AbortError") {
        setBackupStatus("Share cancelled.");
        return;
      }
      setBackupStatus(e instanceof Error ? e.message : "Export failed");
    } finally {
      setBackupBusy(false);
    }
  }

  async function handleImportSettingsBackup() {
    setBackupStatus(null);
    setBackupBusy(true);
    try {
      const text = await new Promise<string | null>((resolve) => {
        const input = document.createElement("input");
        input.type = "file";
        input.accept = "application/json,.json";
        input.onchange = () => {
          const file = input.files?.[0];
          if (!file) {
            resolve(null);
            return;
          }
          const reader = new FileReader();
          reader.onload = () => resolve(typeof reader.result === "string" ? reader.result : null);
          reader.onerror = () => resolve(null);
          reader.readAsText(file);
        };
        // User cancelled without picking
        input.oncancel = () => resolve(null);
        input.click();
      });
      if (!text) {
        setBackupStatus("Import cancelled.");
        return;
      }
      const backup = JSON.parse(text) as import("@/lib/types").SettingsBackup;
      if (!backup || backup.schema_version !== 1 || !backup.settings) {
        throw new Error("Invalid backup file (expected schema_version 1).");
      }
      if (
        !window.confirm(
          `Import settings and ${backup.cookies?.length ?? 0} cookie site(s)? This overwrites local settings and cookies on this device.`,
        )
      ) {
        setBackupStatus("Import cancelled.");
        return;
      }
      const result = await api.importSettingsBackup(backup, {
        include_remote_credentials: includeRemoteCreds,
      });
      const device = await api.getDeviceSettings();
      updateSettings(device);
      setHostSettings(device);
      await refreshCookies();
      void loadDiagnostics();
      setBackupStatus(
        `Imported ${result.cookies_imported} cookie site(s)${
          result.library_path_skipped ? " (library path kept — backup path invalid here)" : ""
        }.`,
      );
    } catch (e) {
      setBackupStatus(e instanceof Error ? e.message : "Import failed");
    } finally {
      setBackupBusy(false);
    }
  }

  async function downloadJsonFile(filename: string, text: string) {
    if (runtime === "mobile-tauri") {
      await api.shareTextFile(filename, text, filename);
      return "shared";
    }
    const file = new File([text], filename, { type: "application/json" });
    const nav = navigator as Navigator & {
      canShare?: (data: ShareData) => boolean;
      share?: (data: ShareData) => Promise<void>;
    };
    if (typeof nav.share === "function") {
      const shareData: ShareData = { files: [file], title: filename };
      if (!nav.canShare || nav.canShare(shareData)) {
        await nav.share(shareData);
        return "shared";
      }
    }
    const blob = new Blob([text], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = filename;
    document.body.appendChild(a);
    a.click();
    a.remove();
    URL.revokeObjectURL(url);
    return "downloaded";
  }

  async function handleExportSavedSearches() {
    setSavedSearchBackupStatus(null);
    setSavedSearchBackupBusy(true);
    try {
      const searches = await api.listSavedSearches();
      const backup = buildSavedSearchBackup(searches);
      const text = JSON.stringify(backup, null, 2);
      const filename = `archhive-saved-searches-${Date.now()}.json`;
      const mode = await downloadJsonFile(filename, text);
      setSavedSearchBackupStatus(
        mode === "shared"
          ? `Shared ${searches.length} saved search(es). Save from the share sheet.`
          : `Exported ${searches.length} saved search(es).`,
      );
    } catch (e) {
      if (e instanceof Error && e.name === "AbortError") {
        setSavedSearchBackupStatus("Share cancelled.");
        return;
      }
      setSavedSearchBackupStatus(e instanceof Error ? e.message : "Export failed");
    } finally {
      setSavedSearchBackupBusy(false);
    }
  }

  async function handleImportSavedSearches() {
    setSavedSearchBackupStatus(null);
    setSavedSearchBackupBusy(true);
    try {
      const text = await new Promise<string | null>((resolve) => {
        const input = document.createElement("input");
        input.type = "file";
        input.accept = "application/json,.json";
        input.onchange = () => {
          const file = input.files?.[0];
          if (!file) {
            resolve(null);
            return;
          }
          const reader = new FileReader();
          reader.onload = () => resolve(typeof reader.result === "string" ? reader.result : null);
          reader.onerror = () => resolve(null);
          reader.readAsText(file);
        };
        input.oncancel = () => resolve(null);
        input.click();
      });
      if (!text) {
        setSavedSearchBackupStatus("Import cancelled.");
        return;
      }
      let parsed: unknown;
      try {
        parsed = JSON.parse(text);
      } catch {
        throw new Error("Invalid JSON file.");
      }
      const backup = parseSavedSearchBackup(parsed);
      if (
        !window.confirm(
          `Import ${backup.searches.length} saved search(es)? Existing identical listings (same site, kind, slug, and name) are skipped.`,
        )
      ) {
        setSavedSearchBackupStatus("Import cancelled.");
        return;
      }

      const existing = await api.listSavedSearches();
      const keys = new Set(existing.map((s) => savedSearchIdentityKey(s)));
      let created = 0;
      let skipped = 0;
      const errors: string[] = [];

      for (const entry of backup.searches) {
        const key = savedSearchIdentityKey(entry);
        if (keys.has(key)) {
          skipped += 1;
          continue;
        }
        try {
          const saved = await api.saveSearch({
            name: entry.name,
            site_id: entry.site_id,
            kind: entry.kind,
            slug: entry.slug,
            orientation: entry.orientation,
            filters: entry.filters,
          });
          if (entry.auto_queue) {
            await api.setSavedSearchAutoQueue(saved.id, true);
          }
          keys.add(key);
          created += 1;
        } catch (err) {
          errors.push(`${entry.name}: ${err instanceof Error ? err.message : "failed to save"}`);
        }
      }

      const parts = [`Created ${created}`, `skipped ${skipped}`];
      if (errors.length) parts.push(`${errors.length} error(s)`);
      setSavedSearchBackupStatus(
        errors.length ? `${parts.join(", ")}. First error: ${errors[0]}` : `${parts.join(", ")}.`,
      );
    } catch (e) {
      setSavedSearchBackupStatus(e instanceof Error ? e.message : "Import failed");
    } finally {
      setSavedSearchBackupBusy(false);
    }
  }

  async function handleExportLibraryBackup() {
    setLibraryBackupStatus(null);
    setLibraryBackupBusy(true);
    try {
      let path: string | null = null;
      if (runtime !== "mobile-tauri") {
        const selected = await save({
          title: "Save library backup",
          defaultPath: `archhive-backup-${Date.now()}.archhive-backup.zip`,
          filters: [{ name: "ArcHive backup", extensions: ["archhive-backup.zip", "zip"] }],
        });
        if (!selected) {
          setLibraryBackupStatus("Export cancelled.");
          return;
        }
        path = selected;
      }
      const result = await api.exportLibraryBackup(path);
      setLibraryBackupStatus(
        `Saved DB backup (${result.manifest.scene_count} scenes) to ${result.path}`,
      );
    } catch (e) {
      setLibraryBackupStatus(e instanceof Error ? e.message : "Library backup failed");
    } finally {
      setLibraryBackupBusy(false);
    }
  }

  async function handleRestoreLibraryBackup() {
    setLibraryBackupStatus(null);
    setLibraryBackupBusy(true);
    try {
      let path: string | null = null;
      if (runtime === "mobile-tauri") {
        setLibraryBackupStatus(
          "Pick a .archhive-backup.zip from Files (desktop restore is easier).",
        );
        const picked = await open({
          multiple: false,
          title: "Choose library backup",
          filters: [{ name: "ArcHive backup", extensions: ["zip", "archhive-backup.zip"] }],
        });
        path = typeof picked === "string" ? picked : null;
      } else {
        const picked = await open({
          multiple: false,
          title: "Choose library backup",
          filters: [{ name: "ArcHive backup", extensions: ["zip", "archhive-backup.zip"] }],
        });
        path = typeof picked === "string" ? picked : null;
      }
      if (!path) {
        setLibraryBackupStatus("Restore cancelled.");
        return;
      }

      const dry = await api.dryRunLibraryBackup(path);
      let remap: string | null = null;
      if (dry.library_path_needs_remap) {
        const suggestion = dry.current_library_path || hostSettings?.library_path || "";
        const answer = window.prompt(
          `Backup library path is missing on this device:\n${dry.manifest.library_path}\n\nEnter the library folder to use after restore:`,
          suggestion,
        );
        if (answer === null) {
          setLibraryBackupStatus("Restore cancelled.");
          return;
        }
        remap = answer.trim() || null;
        if (!remap) {
          setLibraryBackupStatus("Restore cancelled — library path required.");
          return;
        }
      }

      if (
        !window.confirm(
          `Restore library DB from backup?\n${dry.manifest.scene_count} scenes · ${dry.manifest.performer_count} performers\nApp ${dry.manifest.app_version} · migration ${dry.manifest.migration_id}\n\nA safety copy of the current database will be kept.`,
        )
      ) {
        setLibraryBackupStatus("Restore cancelled.");
        return;
      }

      const result = await api.restoreLibraryBackup(path, {
        library_path_remap: remap,
      });
      const device = await api.getDeviceSettings();
      updateSettings(device);
      setHostSettings(device);
      void loadDiagnostics();
      setLibraryBackupStatus(
        `Restored. Safety copy: ${result.safety_copy_path}${
          result.library_path_remapped ? " (library path remapped)" : ""
        }`,
      );
    } catch (e) {
      setLibraryBackupStatus(e instanceof Error ? e.message : "Library restore failed");
    } finally {
      setLibraryBackupBusy(false);
    }
  }

  async function handleExportLibraryMetadata() {
    setLibraryBackupStatus(null);
    setLibraryBackupBusy(true);
    try {
      const data = await api.exportLibraryMetadata();
      const text = JSON.stringify(data, null, 2);
      const filename = `archhive-library-metadata-${Date.now()}.json`;
      if (runtime === "mobile-tauri") {
        await api.shareTextFile(filename, text, "ArcHive library metadata");
        setLibraryBackupStatus(
          `Shared metadata (${data.scenes.length} scenes). Save from the share sheet.`,
        );
        return;
      }
      const blob = new Blob([text], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = filename;
      a.click();
      URL.revokeObjectURL(url);
      setLibraryBackupStatus(
        `Exported ${data.scenes.length} scenes, ${data.performers.length} performers, ${data.tags.length} tags.`,
      );
    } catch (e) {
      setLibraryBackupStatus(e instanceof Error ? e.message : "Metadata export failed");
    } finally {
      setLibraryBackupBusy(false);
    }
  }

  async function scanDuplicates() {
    const groups = await api.findDuplicates();
    setDuplicates(groups);
    const defaults: Record<string, string> = {};
    for (const group of groups) {
      defaults[groupKey(group)] = group.scenes[0]?.id ?? "";
    }
    setDupSelections(defaults);
  }

  async function mergeGroup(group: DuplicateGroup) {
    const key = groupKey(group);
    const keepId = dupSelections[key] ?? group.scenes[0]?.id;
    if (!keepId) return;
    const removeIds = group.scenes.map((s) => s.id).filter((id) => id !== keepId);
    if (removeIds.length === 0) return;

    setMergingKey(key);
    try {
      const result = await api.mergeDuplicates(keepId, removeIds, deleteDupFiles);
      setDuplicates((prev) => prev.filter((g) => groupKey(g) !== key));
      setDupStatus(`Removed ${result.removed} duplicate scene(s).`);
    } finally {
      setMergingKey(null);
    }
  }

  // Every site can use cookies (logged-in listings, age gates, premium);
  // sites that need them to work at all are listed first.
  const cookieSitesList = [...sites]
    .filter((s) => s.id !== "custom")
    .sort((a, b) => Number(b.requires_cookies) - Number(a.requires_cookies));
  // #48: Android engine-plugin signal for the Media tools card.
  const engineStatus =
    runtime === "mobile-tauri" && !versionsLoading ? enginePluginStatus(binaryVersions) : null;
  const canScan = caps.libraryScanLocal || caps.libraryScanRemote;
  const pluginPanels = getPluginSettingsPanels();
  const pluginPanelsByTab = (tab: string) => pluginPanels.filter((p) => p.tab === tab);
  const settingsTabs = visibleSettingsTabs(caps);

  async function persistBackendSettings(partial: Partial<AppSettings>) {
    if (!hostSettings) return;

    // Update Zustand first so shouldUseRemoteApi / cookie vault routing match intent.
    updateSettings(partial);

    if (runtime === "mobile-tauri") {
      const device = await api.getDeviceSettings();
      // Never adopt a desktop library_path when only changing engine/remote fields.
      const mergedDevice: AppSettings = {
        ...device,
        ...partial,
        library_path: partial.library_path ?? device.library_path,
      };
      await api.saveDeviceSettings(mergedDevice);

      const mode = useSettingsStore.getState().settings.engine_mode;
      const deviceOnlyKeys = new Set(["engine_mode", "remote_host", "remote_token"]);
      const hasHostFields = Object.keys(partial).some((k) => !deviceOnlyKeys.has(k));

      if (mode === "local" || mode === "standalone") {
        setHostSettings(mergedDevice);
        return;
      }

      if (mode === "remote_lan" && hasHostFields && settings.remote_host?.trim()) {
        try {
          const remote = await api.getHostSettings();
          const mergedHost = { ...remote, ...partial };
          // Do not push device library_path to the desktop host unless explicit.
          if (!partial.library_path) {
            mergedHost.library_path = remote.library_path;
          }
          await api.saveHostSettings(mergedHost);
          patchHostSettings(partial);
        } catch {
          patchHostSettings(partial);
        }
        return;
      }

      patchHostSettings(partial);
      return;
    }

    const merged = { ...hostSettings, ...partial };
    patchHostSettings(partial);
    await api.saveSettings(merged);
  }

  /** @deprecated Use persistBackendSettings — kept for call-site clarity on Desktop tab. */
  async function persistTraySettings(partial: Partial<AppSettings>) {
    await persistBackendSettings(partial);
  }

  return (
    <div className="space-y-6 max-w-2xl">
      <h2 className="text-2xl font-bold">Settings</h2>

      {caps.showBrowserBanner && (
        <Card className="border-[var(--color-primary)]">
          <CardContent className="p-4 text-sm">
            Browser mode — connect via <strong>Engine → Remote LAN</strong> (
            <code>http://&lt;host-ip&gt;:8787</code> + token). Enable LAN sharing on the desktop app
            or on an Android phone (Settings → LAN).
          </CardContent>
        </Card>
      )}

      {error && <p className="text-sm text-yellow-400">{error}</p>}

      {loading && <p className="text-sm text-[var(--color-muted-foreground)]">Loading settings…</p>}

      <Tabs.Root value={settingsTab} onValueChange={setSettingsTab}>
        <Tabs.List className="flex flex-wrap gap-2 border-b border-[var(--color-border)] pb-2">
          {settingsTabs.map((tab) => (
            <Tabs.Trigger
              key={tab}
              value={tab}
              className="rounded-md px-3 py-1.5 text-sm capitalize data-[state=active]:bg-[var(--color-primary)] data-[state=active]:text-[var(--color-primary-foreground)]"
            >
              {tab}
            </Tabs.Trigger>
          ))}
        </Tabs.List>

        <Tabs.Content value="engine" className="mt-4 space-y-4">
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Engine Mode</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3">
              {caps.engineModes.map((mode) => (
                <label key={mode} className="flex items-center gap-2 text-sm">
                  <input
                    type="radio"
                    name="engine"
                    checked={settings.engine_mode === mode}
                    onChange={() => {
                      // Must persist to SQLite — Zustand-only updates are overwritten
                      // when Settings remounts and reloads from the backend.
                      if (hostSettings) {
                        void persistBackendSettings({ engine_mode: mode }).catch((e: unknown) =>
                          setTestStatus(
                            e instanceof Error ? e.message : "Failed to save engine mode",
                          ),
                        );
                      } else {
                        updateSettings({ engine_mode: mode });
                      }
                    }}
                  />
                  {mode === "local" && runtime === "mobile-tauri"
                    ? "On-device (this phone)"
                    : ENGINE_LABELS[mode]}
                  {mode === "local" && runtime === "mobile-tauri" && " (recommended)"}
                  {mode === "remote_lan" && runtime === "browser" && " (recommended)"}
                </label>
              ))}
              {caps.lanServer && settings.lan_enabled && displayLanToken && !isAndroidTauri() && (
                <Card className="border-[var(--color-primary)]">
                  <CardContent className="p-4 text-sm space-y-2">
                    <p>
                      <strong>Mobile LAN token</strong> (copy to Android Settings → Engine):
                    </p>
                    <code className="block break-all text-xs">{displayLanToken}</code>
                    <Button variant="outline" size="sm" onClick={() => void copyLanToken()}>
                      Copy token
                    </Button>
                  </CardContent>
                </Card>
              )}
              {settings.engine_mode === "remote_lan" && (
                <div className="space-y-2 pt-2">
                  <ConnectionStatusChip />
                  {runtime === "mobile-tauri" && (
                    <p className="rounded-md border border-[var(--color-border)] bg-[var(--color-muted)] p-3 text-xs">
                      Remote host LAN runs on port <strong>8787</strong> (not 1420). Use a desktop
                      or another phone that has Settings → LAN sharing enabled.
                    </p>
                  )}
                  {caps.lanDiscovery && (
                    <div className="space-y-2 rounded-md border border-[var(--color-border)] p-3">
                      <div className="flex items-center justify-between gap-2">
                        <p className="text-xs font-medium">LAN discovery (mDNS)</p>
                        <Button
                          variant="outline"
                          size="sm"
                          onClick={() => void runLanDiscovery()}
                          disabled={discovering}
                        >
                          {discovering ? "Searching…" : "Scan again"}
                        </Button>
                      </div>
                      {discoveredHosts.length > 0 ? (
                        <ul className="space-y-1">
                          {discoveredHosts.map((host) => (
                            <li key={host.url}>
                              <button
                                type="button"
                                className="w-full rounded-md border border-[var(--color-border)] px-3 py-2 text-left text-xs hover:bg-[var(--color-muted)]"
                                onClick={() => selectDiscoveredHost(host)}
                              >
                                <span className="font-medium">{host.name}</span>
                                <span className="block text-[var(--color-muted-foreground)]">
                                  {host.url}
                                </span>
                              </button>
                            </li>
                          ))}
                        </ul>
                      ) : (
                        <p className="text-xs text-[var(--color-muted-foreground)]">
                          {discovering
                            ? "Searching…"
                            : "No hosts yet. Start desktop ArcHive with LAN enabled."}
                        </p>
                      )}
                      {discoverStatus && (
                        <p className="text-xs text-[var(--color-muted-foreground)]">
                          {discoverStatus}
                        </p>
                      )}
                    </div>
                  )}
                  <Input
                    placeholder="http://192.168.178.69:8787"
                    value={settings.remote_host || ""}
                    onChange={(e) => updateSettings({ remote_host: e.target.value })}
                    onBlur={() => {
                      if (!hostSettings) return;
                      const s = useSettingsStore.getState().settings;
                      void persistBackendSettings({
                        remote_host: s.remote_host?.trim() || undefined,
                        remote_token: s.remote_token?.trim() || undefined,
                      }).catch(() => {});
                    }}
                  />
                  <Input
                    placeholder="API token (optional if desktop LAN has no token)"
                    type="password"
                    value={settings.remote_token || ""}
                    onChange={(e) => updateSettings({ remote_token: e.target.value })}
                    onBlur={() => {
                      if (!hostSettings) return;
                      const s = useSettingsStore.getState().settings;
                      void persistBackendSettings({
                        remote_host: s.remote_host?.trim() || undefined,
                        remote_token: s.remote_token?.trim() || undefined,
                      }).catch(() => {});
                    }}
                  />
                  <Button variant="outline" onClick={() => void testRemote()}>
                    Test Connection
                  </Button>
                  {recentHosts.length > 0 && (
                    <div className="space-y-1 rounded-md border border-[var(--color-border)] p-3">
                      <div className="flex items-center justify-between gap-2">
                        <p className="text-xs font-medium">Recent hosts</p>
                        <button
                          type="button"
                          onClick={forgetRecentHosts}
                          className="text-xs text-[var(--color-muted-foreground)] underline hover:text-[var(--color-foreground)]"
                        >
                          Clear
                        </button>
                      </div>
                      <ul className="space-y-1">
                        {recentHosts.map((entry) => (
                          <li key={entry.url}>
                            <button
                              type="button"
                              className="flex w-full items-center gap-2 rounded-md border border-[var(--color-border)] px-3 py-2 text-left text-xs hover:bg-[var(--color-muted)]"
                              onClick={() => connectRecentHost(entry)}
                              title={`Reconnect to ${entry.url}`}
                            >
                              <span
                                className={`h-2 w-2 shrink-0 rounded-full ${entry.hasToken ? "bg-green-500" : "bg-[var(--color-muted-foreground)]"}`}
                                title={entry.hasToken ? "Token configured" : "No token"}
                              />
                              <span className="min-w-0 flex-1">
                                <span className="block truncate font-medium">
                                  {entry.name ?? entry.url}
                                </span>
                                {entry.name && (
                                  <span className="block truncate text-[var(--color-muted-foreground)]">
                                    {entry.url}
                                  </span>
                                )}
                              </span>
                            </button>
                          </li>
                        ))}
                      </ul>
                    </div>
                  )}
                  {testStatus && (
                    <p className="text-xs text-[var(--color-muted-foreground)]">{testStatus}</p>
                  )}
                </div>
              )}
            </CardContent>
          </Card>
          {pluginPanelsByTab("engine").map((panel) => (
            <Card key={panel.id}>
              <CardHeader>
                <CardTitle className="text-base">{panel.title}</CardTitle>
              </CardHeader>
              <CardContent>{panel.render()}</CardContent>
            </Card>
          ))}
        </Tabs.Content>

        <Tabs.Content value="library" className="mt-4 space-y-4">
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Library</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3">
              {!hasLocalBackend(runtime) && (
                <p className="text-xs text-[var(--color-muted-foreground)]">
                  Library path is managed on the desktop host. Scan runs on the host when connected.
                </p>
              )}
              <div>
                <label className="text-xs text-[var(--color-muted-foreground)]">Library path</label>
                <Input
                  value={hostSettings?.library_path || ""}
                  onChange={(e) => patchHostSettings({ library_path: e.target.value })}
                />
                {hasLocalBackend(runtime) && (
                  <div className="mt-2 flex flex-wrap gap-2">
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => void pickLibraryFolder()}
                      disabled={pickingFolder || !hostSettings}
                    >
                      {pickingFolder ? "Opening…" : "Browse…"}
                    </Button>
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => void resetLibraryFolder()}
                      disabled={!hostSettings}
                    >
                      Reset to default
                    </Button>
                  </div>
                )}
                {libraryPickerStatus && (
                  <p className="mt-1 text-[10px] text-[var(--color-muted-foreground)]">
                    {libraryPickerStatus}
                  </p>
                )}
                <DirectoryPickerDialog
                  open={folderPickerOpen}
                  initialPath={hostSettings?.library_path || ""}
                  onSelect={(path) => {
                    patchHostSettings({ library_path: path });
                    setLibraryPickerStatus("Folder selected — press Save to apply.");
                    setFolderPickerOpen(false);
                  }}
                  onClose={() => setFolderPickerOpen(false)}
                />
              </div>
              <NamingTemplateEditor
                value={hostSettings?.naming_template || ""}
                onChange={(template) => patchHostSettings({ naming_template: template })}
                disabled={!hostSettings}
              />
              <SiteNamingOverrides
                sites={sites}
                globalTemplate={hostSettings?.naming_template || "{performer}/{title}.{ext}"}
                overrides={hostSettings?.naming_template_overrides ?? {}}
                onChange={(naming_template_overrides) =>
                  patchHostSettings({ naming_template_overrides })
                }
                disabled={!hostSettings}
              />
              <div className="space-y-3 rounded-md border border-[var(--color-border)] p-3">
                <div className="flex items-center justify-between gap-3">
                  <div>
                    <p className="text-sm font-medium">Auto-organize after download</p>
                    <p className="text-xs text-[var(--color-muted-foreground)]">
                      Move or copy the imported file (and thumb / LQ / storyboard sidecars) into the
                      naming-template path under the library.
                    </p>
                  </div>
                  <Switch.Root
                    checked={hostSettings?.auto_organize_enabled ?? false}
                    onCheckedChange={(checked) =>
                      patchHostSettings({ auto_organize_enabled: checked })
                    }
                    className="h-5 w-9 shrink-0 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                    aria-label="Enable auto-organize after download"
                    disabled={!hostSettings}
                  >
                    <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                  </Switch.Root>
                </div>
                <div>
                  <label className="text-xs text-[var(--color-muted-foreground)]">Mode</label>
                  <select
                    className="mt-1 w-full rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-2 py-1.5 text-sm"
                    value={hostSettings?.auto_organize_mode ?? "move"}
                    onChange={(e) =>
                      patchHostSettings({
                        auto_organize_mode: e.target.value === "copy" ? "copy" : "move",
                      })
                    }
                    disabled={!hostSettings?.auto_organize_enabled}
                  >
                    <option value="move">Move</option>
                    <option value="copy">Copy</option>
                  </select>
                </div>
                <div>
                  <label className="text-xs text-[var(--color-muted-foreground)]">
                    Organize template override (optional)
                  </label>
                  <Input
                    value={hostSettings?.auto_organize_template ?? ""}
                    onChange={(e) =>
                      patchHostSettings({
                        auto_organize_template: e.target.value.trim() ? e.target.value : null,
                      })
                    }
                    placeholder={
                      hostSettings?.naming_template ||
                      "{performer}/{title}.{ext} (or per-site override)"
                    }
                    className="mt-1 font-mono text-sm"
                    disabled={!hostSettings?.auto_organize_enabled}
                  />
                </div>
              </div>
              <div>
                <label className="text-xs text-[var(--color-muted-foreground)]">
                  phash Hamming threshold (0 = exact, 10 = near-duplicate)
                </label>
                <Input
                  type="number"
                  min={0}
                  max={32}
                  value={hostSettings?.phash_threshold ?? 10}
                  onChange={(e) => patchHostSettings({ phash_threshold: Number(e.target.value) })}
                />
              </div>
              <div>
                <label
                  className="text-xs text-[var(--color-muted-foreground)]"
                  htmlFor="watched-threshold"
                >
                  Watched threshold ({Math.round((hostSettings?.watched_threshold ?? 0.9) * 100)}%
                  of duration counts as watched)
                </label>
                <input
                  id="watched-threshold"
                  type="range"
                  min={50}
                  max={100}
                  step={5}
                  value={Math.round((hostSettings?.watched_threshold ?? 0.9) * 100)}
                  onChange={(e) =>
                    patchHostSettings({ watched_threshold: Number(e.target.value) / 100 })
                  }
                  className="w-full max-w-xs accent-[var(--color-primary)]"
                />
              </div>
              <div className="flex items-center justify-between gap-3">
                <div>
                  <p className="text-sm font-medium">Auto-advance to next scene</p>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    Automatically play the next scene in the playlist when playback ends.
                  </p>
                </div>
                <Switch.Root
                  checked={hostSettings?.auto_advance_next ?? false}
                  onCheckedChange={(checked) => patchHostSettings({ auto_advance_next: checked })}
                  className="h-5 w-9 shrink-0 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                >
                  <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                </Switch.Root>
              </div>
              <div className="flex items-center justify-between gap-3">
                <div>
                  <p className="text-sm font-medium">Keep screen on while playing</p>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    Hold a screen wake lock in the player by default (toggleable per session).
                  </p>
                </div>
                <Switch.Root
                  checked={hostSettings?.keep_screen_on ?? false}
                  onCheckedChange={(checked) => patchHostSettings({ keep_screen_on: checked })}
                  className="h-5 w-9 shrink-0 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                >
                  <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                </Switch.Root>
              </div>
              <div className="flex items-center justify-between gap-3">
                <div>
                  <p className="text-sm font-medium">Download on Wi-Fi only</p>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    When enabled, downloads are queued but wait for a Wi-Fi connection before
                    starting.
                  </p>
                </div>
                <Switch.Root
                  checked={hostSettings?.download_on_wifi_only ?? true}
                  onCheckedChange={(checked) =>
                    patchHostSettings({ download_on_wifi_only: checked })
                  }
                  className="h-5 w-9 shrink-0 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                >
                  <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                </Switch.Root>
              </div>
              <div className="flex items-center justify-between gap-3">
                <div>
                  <p className="text-sm font-medium">Data saver</p>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    Cap download quality to 480p on metered connections (or always).
                  </p>
                </div>
                <select
                  className="h-8 rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-2 text-xs"
                  value={hostSettings?.data_saver ?? "off"}
                  onChange={(e) =>
                    patchHostSettings({
                      data_saver: e.target.value as "off" | "on_metered" | "always",
                    })
                  }
                  aria-label="Data saver mode"
                >
                  <option value="off">Off</option>
                  <option value="on_metered">On metered</option>
                  <option value="always">Always</option>
                </select>
              </div>
              <div className="flex items-center justify-between gap-3">
                <div>
                  <p className="text-sm font-medium">Pause on battery saver</p>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    When enabled, active downloads pause when battery saver mode is active.
                  </p>
                </div>
                <Switch.Root
                  checked={hostSettings?.pause_on_battery_saver ?? true}
                  onCheckedChange={(checked) =>
                    patchHostSettings({ pause_on_battery_saver: checked })
                  }
                  className="h-5 w-9 shrink-0 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                >
                  <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                </Switch.Root>
              </div>
              <div className="flex items-center justify-between gap-3">
                <div>
                  <p className="text-sm font-medium">Thumb quality</p>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    Controls the data-saver {"{stem}"}.lq.jpg sidecar written on import/probe. When
                    Data saver is on, the library grid loads that smaller copy.
                  </p>
                </div>
                <select
                  className="h-8 rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-2 text-xs"
                  value={hostSettings?.thumb_quality ?? "original"}
                  onChange={(e) =>
                    patchHostSettings({
                      thumb_quality: e.target.value as "original" | "low" | "medium" | "high",
                    })
                  }
                  aria-label="Thumbnail quality"
                >
                  <option value="original">Original</option>
                  <option value="low">Low</option>
                  <option value="medium">Medium</option>
                  <option value="high">High</option>
                </select>
              </div>
              <div>
                <label className="flex items-center gap-2 text-sm">
                  <input
                    type="checkbox"
                    checked={hostSettings?.auto_tag_from_ytdlp !== false}
                    onChange={(e) => patchHostSettings({ auto_tag_from_ytdlp: e.target.checked })}
                  />
                  Auto-tag from yt-dlp metadata on download
                </label>
                <p className="mt-1 text-[10px] text-[var(--color-muted-foreground)]">
                  Merge tags, categories, and uploader from yt-dlp dump-json (capped at 20 tags).
                </p>
              </div>
              <div>
                <label className="text-xs text-[var(--color-muted-foreground)]">
                  Auto-tag rules (one regex per line)
                </label>
                <textarea
                  value={(hostSettings?.auto_tag_rules ?? []).join("\n")}
                  onChange={(e) =>
                    patchHostSettings({
                      auto_tag_rules: e.target.value
                        .split("\n")
                        .map((l) => l.trim())
                        .filter(Boolean),
                    })
                  }
                  rows={3}
                  className="w-full rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-3 py-2 text-sm font-mono outline-none focus:border-[var(--color-primary)]"
                />
                <p className="mt-1 text-[10px] text-[var(--color-muted-foreground)]">
                  Named captures: {"(?<performer>...)"} and {"(?<tag>...)"}. Used during library
                  scan and download import.
                </p>
              </div>
              <div className="space-y-3 rounded-md border border-[var(--color-border)] p-3">
                <div className="flex items-center justify-between gap-3">
                  <div>
                    <p className="text-sm font-medium">Watch folder auto-import</p>
                    <p className="text-xs text-[var(--color-muted-foreground)]">
                      Desktop only: import new videos that appear under the library (or a
                      subfolder). Incomplete downloads (`.part`, etc.) are skipped until the file
                      settles.
                    </p>
                  </div>
                  <Switch.Root
                    checked={hostSettings?.watch_folder_enabled ?? false}
                    onCheckedChange={(checked) =>
                      patchHostSettings({ watch_folder_enabled: checked })
                    }
                    className="h-5 w-9 shrink-0 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                    aria-label="Enable watch folder auto-import"
                  >
                    <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                  </Switch.Root>
                </div>
                <div>
                  <label className="text-xs text-[var(--color-muted-foreground)]">
                    Watch path (optional, under library)
                  </label>
                  <Input
                    value={hostSettings?.watch_folder_path ?? ""}
                    onChange={(e) =>
                      patchHostSettings({
                        watch_folder_path: e.target.value.trim() ? e.target.value : null,
                      })
                    }
                    placeholder="Leave empty for library root (e.g. inbox)"
                    className="mt-1 font-mono text-sm"
                    disabled={!hostSettings?.watch_folder_enabled}
                  />
                </div>
                <div>
                  <label className="text-xs text-[var(--color-muted-foreground)]">
                    Extensions (comma-separated)
                  </label>
                  <Input
                    value={(hostSettings?.watch_folder_extensions ?? []).join(", ")}
                    onChange={(e) =>
                      patchHostSettings({
                        watch_folder_extensions: e.target.value
                          .split(/[,\s]+/)
                          .map((s) => s.trim().replace(/^\./, "").toLowerCase())
                          .filter(Boolean),
                      })
                    }
                    placeholder="mp4, mkv, webm, mov, avi, m4v"
                    className="mt-1 font-mono text-sm"
                    disabled={!hostSettings?.watch_folder_enabled}
                  />
                </div>
                {(watchFolderStatus?.last_message || watchFolderStatus?.watching) && (
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    {watchFolderStatus.watching ? "● Watching — " : ""}
                    {watchFolderStatus.last_message ||
                      (watchFolderStatus.watch_path ? `Path: ${watchFolderStatus.watch_path}` : "")}
                  </p>
                )}
              </div>
              <Button onClick={() => void saveLibrarySettings()} disabled={!hostSettings}>
                Save
              </Button>
              {canScan && (
                <>
                  <Button
                    variant="outline"
                    onClick={() => void runLibraryScan()}
                    disabled={scanning}
                  >
                    {scanning
                      ? "Scanning…"
                      : caps.libraryScanRemote
                        ? "Scan on host"
                        : "Scan Library"}
                  </Button>
                  <Button
                    variant="outline"
                    onClick={() => void runGenerateThumbs()}
                    disabled={generatingThumbs}
                  >
                    {generatingThumbs ? "Generating thumbs…" : "Generate missing thumbs"}
                  </Button>
                  <Button
                    variant="outline"
                    onClick={() => void runClearThumbs()}
                    disabled={clearingThumbs}
                  >
                    {clearingThumbs ? "Clearing…" : "Clear thumbnail cache"}
                  </Button>
                  <Button
                    variant="outline"
                    onClick={() => void runProbeDurations()}
                    disabled={probingDurations}
                  >
                    {probingDurations ? "Probing…" : "Probe durations + resolutions"}
                  </Button>
                  {ffmpegAvail && (
                    <span className="inline-flex items-center gap-1 rounded-full border border-[var(--color-border)] px-2 py-0.5 text-[10px]">
                      <span
                        className={ffmpegAvail.ffmpeg_available ? "text-green-500" : "text-red-500"}
                      >
                        ffmpeg {ffmpegAvail.ffmpeg_available ? "✓" : "✗"}
                      </span>
                      <span
                        className={
                          ffmpegAvail.ffprobe_available ? "text-green-500" : "text-red-500"
                        }
                      >
                        ffprobe {ffmpegAvail.ffprobe_available ? "✓" : "✗"}
                      </span>
                    </span>
                  )}
                  {scanProgress && (
                    <p className="text-xs text-[var(--color-muted-foreground)]">{scanProgress}</p>
                  )}
                  {scanResult && (
                    <p className="text-xs text-[var(--color-muted-foreground)]">{scanResult}</p>
                  )}
                </>
              )}
            </CardContent>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Media tools</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3">
              <p className="text-xs text-[var(--color-muted-foreground)]">
                {runtime === "mobile-tauri"
                  ? "Bundled media tools. yt-dlp runs via the embedded Android engine."
                  : "Versions of the bundled sidecars (desktop) or PATH tools. Missing entries mean the tool was not found."}
              </p>
              {engineStatus && (
                <p className="flex items-center gap-2 text-xs">
                  <span
                    className={`h-2 w-2 shrink-0 rounded-full ${
                      engineStatus === "ready"
                        ? "bg-green-500"
                        : engineStatus === "degraded"
                          ? "bg-yellow-500"
                          : "bg-red-500"
                    }`}
                  />
                  {engineStatus === "ready" &&
                    "Engine plugin registered — yt-dlp + media tools ready."}
                  {engineStatus === "degraded" &&
                    "Engine plugin registered — media tools not ready yet."}
                  {engineStatus === "missing" &&
                    "Engine plugin not registered — no versions reported."}
                </p>
              )}
              <dl className="grid grid-cols-2 gap-2 text-sm">
                {(runtime === "mobile-tauri"
                  ? ([
                      ["yt-dlp", binaryVersions?.ytdlp_version],
                      ["ffmpeg", binaryVersions?.ffmpeg_version],
                      ["ffprobe", binaryVersions?.ffprobe_version],
                    ] as const)
                  : ([
                      ["yt-dlp", binaryVersions?.ytdlp_version],
                      ["gallery-dl", binaryVersions?.gallery_dl_version],
                      ["ffmpeg", binaryVersions?.ffmpeg_version],
                      ["ffprobe", binaryVersions?.ffprobe_version],
                    ] as const)
                ).map(([name, version]) => (
                  <div
                    key={name}
                    className="rounded-md border border-[var(--color-border)] px-3 py-2"
                  >
                    <dt className="text-xs text-[var(--color-muted-foreground)]">{name}</dt>
                    <dd className="truncate font-mono text-xs">
                      {versionsLoading ? "…" : (version ?? "not found")}
                    </dd>
                  </div>
                ))}
              </dl>
              <Button variant="outline" size="sm" onClick={() => void refreshVersions()}>
                Refresh versions
              </Button>
              {/* #69: Binary update manager — desktop only. */}
              {runtime === "desktop-tauri" && (
                <div className="mt-2 space-y-2">
                  <div className="flex flex-wrap items-center gap-2">
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => void checkForBinaryUpdates()}
                      disabled={checkingUpdates}
                    >
                      {checkingUpdates ? "Checking…" : "Check for updates"}
                    </Button>
                    {latestVersions && (
                      <p className="text-xs text-[var(--color-muted-foreground)]">
                        Latest: yt-dlp {latestVersions.ytdlp_latest ?? "—"} · gallery-dl{" "}
                        {latestVersions.gallery_dl_latest ?? "—"}
                      </p>
                    )}
                  </div>
                  {updateStatus && (
                    <p className="text-xs text-[var(--color-muted-foreground)]">{updateStatus}</p>
                  )}
                  <div className="flex items-center justify-between gap-3">
                    <div>
                      <p className="text-sm font-medium">Auto-check on launch</p>
                      <p className="text-xs text-[var(--color-muted-foreground)]">
                        Check GitHub for new yt-dlp / gallery-dl releases weekly.
                      </p>
                    </div>
                    <Switch.Root
                      checked={hostSettings?.auto_check_binaries ?? true}
                      onCheckedChange={(checked) =>
                        patchHostSettings({ auto_check_binaries: checked })
                      }
                      className="h-5 w-9 shrink-0 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                    >
                      <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                    </Switch.Root>
                  </div>
                  <div className="space-y-2">
                    {(["yt-dlp", "gallery-dl"] as const).map((name) => {
                      const currentVersion =
                        name === "yt-dlp"
                          ? binaryVersions?.ytdlp_version
                          : binaryVersions?.gallery_dl_version;
                      const latestVersion =
                        name === "yt-dlp"
                          ? latestVersions?.ytdlp_latest
                          : latestVersions?.gallery_dl_latest;
                      const isUpToDate = latestVersion && currentVersion === latestVersion;
                      const isUpdating = updatingBinary === name;
                      const isRolling = rollbackBinary === name;
                      return (
                        <div
                          key={name}
                          className="flex items-center justify-between gap-3 rounded-md border border-[var(--color-border)] px-3 py-2"
                        >
                          <div>
                            <p className="text-sm font-medium">{name}</p>
                            <p className="text-xs text-[var(--color-muted-foreground)]">
                              {isUpToDate
                                ? `Up to date (v${currentVersion})`
                                : `Current: ${currentVersion ?? "not installed"} · Latest: ${latestVersion ?? "—"}`}
                            </p>
                          </div>
                          <div className="flex gap-2">
                            {isUpToDate ? (
                              <span className="text-xs text-green-500 self-center">✓</span>
                            ) : (
                              <Button
                                variant="default"
                                size="sm"
                                onClick={() => void updateDesktopBinary(name)}
                                disabled={isUpdating || isRolling}
                              >
                                {isUpdating ? "Updating…" : "Update"}
                              </Button>
                            )}
                            <Button
                              variant="ghost"
                              size="sm"
                              onClick={() => void rollbackDesktopBinary(name)}
                              disabled={isUpdating || isRolling}
                              title="Rollback to previous version"
                            >
                              {isRolling ? "Rolling…" : "Rollback"}
                            </Button>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>
              )}
              {runtime === "mobile-tauri" &&
                (!binaryVersions?.ffmpeg_version || !binaryVersions?.ffprobe_version) &&
                !versionsLoading && (
                  <>
                    {engineStatus === "missing" && (
                      <p className="text-xs text-red-400">
                        No versions reported at all — youtubedl-android did not initialize. Usually
                        the YtDlp overlay is missing from this APK (stale <code>gen/android</code>)
                        or the APK was packaged without extracted native libs (
                        <code>jniLibs.useLegacyPackaging</code>, set by the overlay patch). Run{" "}
                        <code>bun run android:regen</code>, then rebuild with{" "}
                        <code>bun run build:apk</code>. See docs/mobile-android.md.
                      </p>
                    )}
                    <p className="text-xs text-yellow-400">
                      ffmpeg/ffprobe are not ready yet — thumbnails, duration probes, and HLS
                      downloads need them. They ship inside the APK via youtubedl-android; try
                      Refresh versions, or reinstall after <code>bun run android:regen</code> +{" "}
                      <code>bun run build:apk</code> if the YtDlp overlay is missing.
                    </p>
                    {sidecarProbe &&
                      (["ffmpeg", "ffprobe"] as const).map((name) => {
                        const probe = sidecarProbe[name];
                        if (!probe) return null;
                        return (
                          <p
                            key={name}
                            className="font-mono text-[11px] break-all text-[var(--color-muted-foreground)]"
                          >
                            {name}: {probe.bundled ? "bundled" : "NOT bundled"} — {probe.detail}
                          </p>
                        );
                      })}
                  </>
                )}
            </CardContent>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Download engine</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3">
              {runtime === "mobile-tauri" ? (
                <>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    Standalone mode includes an embedded yt-dlp engine for direct streaming and
                    downloading on supported sites.
                  </p>
                  {isStaleYtDlp(binaryVersions?.ytdlp_version) && (
                    <p className="text-xs text-yellow-400">
                      yt-dlp {binaryVersions?.ytdlp_version} is older than 90 days — sites may block
                      it. Tap Update below.
                    </p>
                  )}
                  {mobileLatestYtDlp &&
                    binaryVersions?.ytdlp_version &&
                    mobileLatestYtDlp !== binaryVersions.ytdlp_version && (
                      <p className="text-xs text-yellow-400">
                        Embedded yt-dlp v{binaryVersions.ytdlp_version} is behind upstream v
                        {mobileLatestYtDlp} — tap Update below.
                      </p>
                    )}
                  <div className="flex flex-wrap items-center gap-2">
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => void checkEngineUpdate()}
                      disabled={checkingEngineUpdate}
                    >
                      {checkingEngineUpdate ? "Checking…" : "Check for engine update"}
                    </Button>
                    <Button
                      variant="default"
                      size="sm"
                      onClick={() => void updateYtDlpEngine()}
                      disabled={updatingYtDlp}
                    >
                      {updatingYtDlp ? "Updating…" : "Update yt-dlp engine"}
                    </Button>
                  </div>
                  {engineUpdateStatus && (
                    <p className="text-xs text-[var(--color-muted-foreground)]">
                      {engineUpdateStatus}
                    </p>
                  )}
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    For sites without native support (e.g. Chaturbate live streams), use{" "}
                    <strong>Remote LAN</strong> mode to connect to your desktop host.
                  </p>
                </>
              ) : (
                <>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    yt-dlp and gallery-dl enable full download support for all sites. On desktop
                    they are bundled.
                  </p>
                  <div className="space-y-2">
                    {(["yt-dlp", "gallery-dl"] as const).map((name) => {
                      const installed =
                        name === "yt-dlp"
                          ? Boolean(binaryVersions?.ytdlp_version)
                          : Boolean(binaryVersions?.gallery_dl_version);
                      const busy = installingBinary === name;
                      return (
                        <div
                          key={name}
                          className="flex items-center justify-between gap-3 rounded-md border border-[var(--color-border)] px-3 py-2"
                        >
                          <div>
                            <p className="text-sm font-medium">{name}</p>
                            <p className="text-xs text-[var(--color-muted-foreground)]">
                              {installed
                                ? `Installed — ${name === "yt-dlp" ? binaryVersions?.ytdlp_version : binaryVersions?.gallery_dl_version}`
                                : "Not installed"}
                            </p>
                          </div>
                          <div className="flex gap-2">
                            {installed ? (
                              <Button
                                variant="destructive"
                                size="sm"
                                onClick={() => void uninstallBinary(name)}
                                disabled={busy}
                              >
                                {busy ? "Removing…" : "Remove"}
                              </Button>
                            ) : (
                              <Button
                                variant="default"
                                size="sm"
                                onClick={() => void installBinary(name)}
                                disabled={busy}
                              >
                                {busy ? "Installing…" : "Install"}
                              </Button>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </>
              )}
              {binaryInstallStatus && (
                <p className="text-xs text-[var(--color-muted-foreground)]">
                  {binaryInstallStatus}
                </p>
              )}
            </CardContent>
          </Card>
          {/* Q43: storage summary — library size, thumb cache, reclaimable orphans. */}
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Storage</CardTitle>
            </CardHeader>
            <CardContent className="space-y-2">
              <div className="grid grid-cols-2 gap-2 text-sm sm:grid-cols-4">
                <div>
                  <p className="text-xs text-[var(--color-muted-foreground)]">Library</p>
                  <p className="font-medium tabular-nums">
                    {diagnostics?.library_stats
                      ? formatBytesShort(diagnostics.library_stats.total_size_bytes)
                      : "—"}
                  </p>
                </div>
                <div>
                  <p className="text-xs text-[var(--color-muted-foreground)]">Free space</p>
                  <p className="font-medium tabular-nums">
                    {diagnostics?.library_stats
                      ? formatBytesShort(diagnostics.library_stats.free_space_bytes)
                      : "—"}
                  </p>
                </div>
                <div>
                  <p className="text-xs text-[var(--color-muted-foreground)]">Thumb cache</p>
                  <p className="font-medium tabular-nums">
                    {thumbStatsLoading
                      ? "…"
                      : thumbStats
                        ? `${formatBytesShort(thumbStats.total_bytes)} (${thumbStats.file_count})`
                        : "—"}
                  </p>
                </div>
                <div>
                  <p className="text-xs text-[var(--color-muted-foreground)]">Reclaimable</p>
                  <p className="font-medium tabular-nums">
                    {orphansLoading
                      ? "…"
                      : orphans != null
                        ? formatBytesShort(orphans.reduce((sum, o) => sum + o.size, 0))
                        : "—"}
                  </p>
                </div>
              </div>
              <div className="flex flex-wrap gap-2">
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => {
                    void loadStorageStats();
                  }}
                  disabled={thumbStatsLoading || orphansLoading}
                >
                  {thumbStatsLoading || orphansLoading ? "Refreshing…" : "Refresh sizes"}
                </Button>
              </div>
            </CardContent>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Orphan sidecars</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3">
              <p className="text-xs text-[var(--color-muted-foreground)]">
                Thumbnail images in the library folder with no matching scene. Safe to delete.
              </p>
              <div className="flex flex-wrap gap-2">
                <Button variant="outline" size="sm" onClick={() => void loadOrphans()}>
                  {orphansLoading ? "Scanning…" : "Scan orphans"}
                </Button>
                {orphans != null && orphans.length > 0 && (
                  <Button
                    variant="destructive"
                    size="sm"
                    onClick={() => void deleteAllOrphans()}
                    disabled={orphansLoading}
                  >
                    Delete all
                  </Button>
                )}
              </div>
              {orphanStatus && (
                <p className="text-xs text-[var(--color-muted-foreground)]">{orphanStatus}</p>
              )}
              {orphans != null && (
                <div className="space-y-2">
                  <p className="text-sm">
                    {orphans.length} orphan{orphans.length === 1 ? "" : "s"} ·{" "}
                    {formatBytesShort(orphans.reduce((sum, o) => sum + o.size, 0))} reclaimable
                  </p>
                  {orphans.length > 0 && (
                    <ul className="max-h-48 space-y-1 overflow-y-auto text-xs">
                      {orphans.slice(0, 100).map((o) => (
                        <li
                          key={o.path}
                          className="flex items-center justify-between gap-2 rounded border border-[var(--color-border)] px-2 py-1"
                        >
                          <span className="min-w-0 flex-1 truncate font-mono" title={o.path}>
                            {o.path}
                          </span>
                          <span className="shrink-0 text-[var(--color-muted-foreground)]">
                            {formatBytesShort(o.size)}
                          </span>
                          <Button
                            variant="ghost"
                            size="sm"
                            className="h-6 px-2"
                            onClick={() => void deleteOneOrphan(o.path)}
                          >
                            Delete
                          </Button>
                        </li>
                      ))}
                    </ul>
                  )}
                  {orphans.length > 100 && (
                    <p className="text-xs text-[var(--color-muted-foreground)]">
                      Showing first 100 — use Delete all to clear the rest.
                    </p>
                  )}
                </div>
              )}
            </CardContent>
          </Card>
        </Tabs.Content>

        <Tabs.Content value="downloads" className="mt-4 space-y-4">
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Download quality</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3">
              <p className="text-xs text-[var(--color-muted-foreground)]">
                Controls yt-dlp format selection. Prefer MP4 for reliable in-app / LAN playback.
              </p>
              <div>
                <label className="text-xs text-[var(--color-muted-foreground)]">
                  Max resolution
                </label>
                <select
                  className="mt-1 flex h-9 w-full max-w-xs rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-2 text-sm"
                  value={hostSettings?.download_quality ?? "1080"}
                  onChange={(e) =>
                    patchHostSettings({
                      download_quality: e.target.value as "best" | "1080" | "720" | "480",
                    })
                  }
                >
                  <option value="best">Best available</option>
                  <option value="1080">1080p</option>
                  <option value="720">720p</option>
                  <option value="480">480p</option>
                </select>
              </div>
              <label className="flex items-center gap-2 text-sm">
                <input
                  type="checkbox"
                  checked={hostSettings?.prefer_mp4 ?? true}
                  onChange={(e) => patchHostSettings({ prefer_mp4: e.target.checked })}
                />
                Prefer MP4 for in-app playback
              </label>
              <Button onClick={() => void saveHostSettings()} disabled={!hostSettings}>
                Save
              </Button>
            </CardContent>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Retry on failure</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3">
              <p className="text-xs text-[var(--color-muted-foreground)]">
                Automatically retry failed downloads with a fixed delay. Retries are counted per job
                and reset on manual retry.
              </p>
              <div>
                <label className="text-xs text-[var(--color-muted-foreground)]">Max retries</label>
                <input
                  type="number"
                  min={0}
                  max={10}
                  className="mt-1 flex h-9 w-full max-w-xs rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-2 text-sm"
                  value={hostSettings?.download_max_retries ?? 2}
                  onChange={(e) =>
                    patchHostSettings({
                      download_max_retries: Number(e.target.value),
                    })
                  }
                />
              </div>
              <div>
                <label className="text-xs text-[var(--color-muted-foreground)]">
                  Delay before retry (seconds)
                </label>
                <input
                  type="number"
                  min={0}
                  max={3600}
                  step={5}
                  className="mt-1 flex h-9 w-full max-w-xs rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-2 text-sm"
                  value={hostSettings?.download_retry_delay_seconds ?? 30}
                  onChange={(e) =>
                    patchHostSettings({
                      download_retry_delay_seconds: Number(e.target.value),
                    })
                  }
                />
              </div>
              <div>
                <label className="text-xs text-[var(--color-muted-foreground)]">
                  Concurrent downloads (1–4)
                </label>
                <input
                  type="number"
                  min={1}
                  max={4}
                  className="mt-1 flex h-9 w-full max-w-xs rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-2 text-sm"
                  value={hostSettings?.download_max_concurrent ?? 2}
                  onChange={(e) =>
                    patchHostSettings({
                      download_max_concurrent: Number(e.target.value),
                    })
                  }
                />
                <p className="mt-1 text-[10px] text-[var(--color-muted-foreground)]">
                  Applies to newly started jobs. Default is 2.
                </p>
              </div>
              <div>
                <label className="text-xs text-[var(--color-muted-foreground)]">
                  Download speed limit (yt-dlp)
                </label>
                <input
                  type="text"
                  placeholder="e.g. 500K or 2M"
                  className="mt-1 flex h-9 w-full max-w-xs rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-2 text-sm"
                  value={hostSettings?.download_rate_limit ?? ""}
                  onChange={(e) =>
                    patchHostSettings({
                      download_rate_limit: e.target.value.trim() ? e.target.value : null,
                    })
                  }
                />
                <p className="mt-1 text-[10px] text-[var(--color-muted-foreground)]">
                  Global cap for yt-dlp jobs (desktop and Android). Leave blank for unlimited.
                </p>
              </div>
              <Button onClick={() => void saveHostSettings()} disabled={!hostSettings}>
                Save
              </Button>
            </CardContent>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Watchlist auto-queue</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3">
              <p className="text-xs text-[var(--color-muted-foreground)]">
                A background poller re-checks saved searches past this interval and queues new
                matches as downloads (max 25 per search per pass). Enable per search with the
                lightning toggle on the Browse page. On Android the poller skips a pass when
                Wi-Fi-only downloads are on and the network is metered.
              </p>
              <div>
                <label className="text-xs text-[var(--color-muted-foreground)]">
                  Check interval (minutes, 5–1440)
                </label>
                <input
                  type="number"
                  min={5}
                  max={1440}
                  step={5}
                  className="mt-1 flex h-9 w-full max-w-xs rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-2 text-sm"
                  value={hostSettings?.watch_poll_interval_mins ?? 60}
                  onChange={(e) =>
                    patchHostSettings({
                      watch_poll_interval_mins: Number(e.target.value),
                    })
                  }
                />
              </div>
              <Button onClick={() => void saveHostSettings()} disabled={!hostSettings}>
                Save
              </Button>
            </CardContent>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Notifications</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3">
              <p className="text-xs text-[var(--color-muted-foreground)]">
                Control system and in-app alerts for downloads, watchlist, watch-folder imports, and
                library scans. Quiet hours mute all of these on a schedule.
              </p>
              <label className="flex items-center gap-2 text-sm">
                <input
                  type="checkbox"
                  checked={hostSettings?.notify_download_complete ?? true}
                  onChange={(e) =>
                    patchHostSettings({ notify_download_complete: e.target.checked })
                  }
                />
                Download completed
              </label>
              <label className="flex items-center gap-2 text-sm">
                <input
                  type="checkbox"
                  checked={hostSettings?.notify_download_failed ?? true}
                  onChange={(e) => patchHostSettings({ notify_download_failed: e.target.checked })}
                />
                Download failed
              </label>
              <label className="flex items-center gap-2 text-sm">
                <input
                  type="checkbox"
                  checked={hostSettings?.notify_saved_search_matches ?? true}
                  onChange={(e) =>
                    patchHostSettings({ notify_saved_search_matches: e.target.checked })
                  }
                />
                Watchlist / saved-search matches
              </label>
              <label className="flex items-center gap-2 text-sm">
                <input
                  type="checkbox"
                  checked={hostSettings?.notify_watch_import ?? true}
                  onChange={(e) => patchHostSettings({ notify_watch_import: e.target.checked })}
                />
                Watch-folder auto-import
              </label>
              <label className="flex items-center gap-2 text-sm">
                <input
                  type="checkbox"
                  checked={hostSettings?.notify_library_scan ?? true}
                  onChange={(e) => patchHostSettings({ notify_library_scan: e.target.checked })}
                />
                Library scan finished
              </label>
              <div className="space-y-3 border-t border-[var(--color-border)] pt-3">
                <label className="flex items-center gap-2 text-sm">
                  <input
                    type="checkbox"
                    checked={hostSettings?.quiet_hours_enabled ?? false}
                    onChange={(e) => patchHostSettings({ quiet_hours_enabled: e.target.checked })}
                  />
                  Quiet hours
                </label>
                {(hostSettings?.quiet_hours_enabled ?? false) && (
                  <div className="flex flex-col gap-3 pl-6">
                    <div className="flex items-center gap-3">
                      <label className="text-xs text-[var(--color-muted-foreground)]">From</label>
                      <Input
                        type="time"
                        value={hostSettings?.quiet_hours_from ?? "22:00"}
                        onChange={(e) => patchHostSettings({ quiet_hours_from: e.target.value })}
                        className="w-32"
                      />
                    </div>
                    <div className="flex items-center gap-3">
                      <label className="text-xs text-[var(--color-muted-foreground)]">To</label>
                      <Input
                        type="time"
                        value={hostSettings?.quiet_hours_to ?? "08:00"}
                        onChange={(e) => patchHostSettings({ quiet_hours_to: e.target.value })}
                        className="w-32"
                      />
                    </div>
                    <label className="flex items-center gap-2 text-sm">
                      <input
                        type="checkbox"
                        checked={hostSettings?.quiet_hours_pause_auto_queue ?? false}
                        onChange={(e) =>
                          patchHostSettings({ quiet_hours_pause_auto_queue: e.target.checked })
                        }
                      />
                      Pause watchlist auto-queue during quiet hours
                    </label>
                    <p className="text-xs text-[var(--color-muted-foreground)]">
                      Overnight windows are supported (e.g. 22:00–08:00). Manual Check now still
                      runs; in-flight downloads are not paused.
                    </p>
                  </div>
                )}
              </div>
              <Button onClick={() => void saveHostSettings()} disabled={!hostSettings}>
                Save
              </Button>
            </CardContent>
          </Card>
        </Tabs.Content>

        <Tabs.Content value="cookies" className="mt-4 space-y-4">
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Cookie Vault</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3">
              <p className="text-xs text-[var(--color-muted-foreground)]">
                Easiest: pick a site and use <strong>Log in with browser</strong> — ArcHive opens
                the site, you log in, and the session cookies are saved automatically. You can also
                import Cookie-Editor JSON, a DevTools cookie table, or Netscape format.
              </p>
              <ol className="list-decimal space-y-1 pl-5 text-xs text-[var(--color-muted-foreground)]">
                {COOKIE_IMPORT_STEPS.map((step) => (
                  <li key={step}>{step}</li>
                ))}
              </ol>
              <ExtLink href={COOKIE_EXTENSION_URL} className="text-xs underline">
                Get Cookie-Editor extension
              </ExtLink>
              <select
                className="w-full rounded-md border border-[var(--color-border)] bg-transparent px-3 py-2 text-sm"
                value={selectedSite}
                onChange={(e) => setSelectedSite(e.target.value)}
              >
                <option value="">Select site…</option>
                {cookieSitesList.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.display_name}
                    {s.requires_cookies ? " (required)" : ""}
                  </option>
                ))}
              </select>
              {selectedSite && (
                <CookieLoginButton
                  key={selectedSite}
                  siteId={selectedSite}
                  siteName={cookieSitesList.find((s) => s.id === selectedSite)?.display_name}
                  onSaved={() => void refreshCookies()}
                />
              )}
              <div className="flex flex-wrap gap-2">
                <Button variant="outline" onClick={copyBookmarklet} disabled={!selectedSite}>
                  Copy login bookmarklet
                </Button>
                <Button variant="outline" onClick={() => void copyConsoleSnippet()}>
                  Copy console snippet
                </Button>
                {runtime === "mobile-tauri" && (
                  <Button
                    onClick={() => void catchLoginCookies()}
                    disabled={!selectedSite || catchingCookies}
                  >
                    {catchingCookies ? "Login window open…" : "Catch cookies in-app"}
                  </Button>
                )}
              </div>
              {runtime === "mobile-tauri" && (
                <p className="text-xs text-[var(--color-muted-foreground)]">
                  In-app capture opens the site login inside ArcHive; tap “Save cookies” there once
                  you are logged in (10 minute limit). Cancel/Back/timeout saves nothing, so a
                  half-finished login can never overwrite a good session. HttpOnly-only sessions
                  still need the DevTools / JSON import below.
                </p>
              )}
              <textarea
                className="min-h-20 w-full rounded-md border border-[var(--color-border)] bg-transparent px-3 py-2 text-xs font-mono"
                placeholder="Paste DevTools Application → Cookies table rows (Name, Value, Domain…)"
                value={cookieTable}
                onChange={(e) => setCookieTable(e.target.value)}
              />
              <Button onClick={() => void importDevToolsCookies()} disabled={!selectedSite}>
                Import DevTools table
              </Button>
              <textarea
                className="min-h-24 w-full rounded-md border border-[var(--color-border)] bg-transparent px-3 py-2 text-xs font-mono"
                placeholder='[{"name":"sess","value":"...","domain":".example.com"}]'
                value={cookieJson}
                onChange={(e) => setCookieJson(e.target.value)}
              />
              <Button onClick={() => void importJsonCookies()} disabled={!selectedSite}>
                Import JSON
              </Button>
              <textarea
                className="min-h-24 w-full rounded-md border border-[var(--color-border)] bg-transparent px-3 py-2 text-xs font-mono"
                placeholder="# Netscape HTTP Cookie File"
                value={cookieText}
                onChange={(e) => setCookieText(e.target.value)}
              />
              <Button onClick={() => void saveCookies()} disabled={!selectedSite}>
                Save Netscape Cookies
              </Button>
              {cookieStatus && (
                <p className="text-xs text-[var(--color-muted-foreground)]">{cookieStatus}</p>
              )}
              {runtime === "mobile-tauri" && termux && (
                <p className="text-xs text-[var(--color-muted-foreground)]">
                  Termux bridge: {termux.available ? "ready" : termux.message}
                </p>
              )}
              {termuxStatus && (
                <p className="text-xs text-[var(--color-muted-foreground)]">{termuxStatus}</p>
              )}
              {cookieSites.length > 0 && (
                <ul className="space-y-2 text-sm">
                  {cookieSites.map((c) => (
                    <li key={c.site_id} className="flex items-center justify-between gap-2">
                      <span>
                        {c.site_id}{" "}
                        <span className="text-xs text-[var(--color-muted-foreground)]">
                          ({c.updated_at})
                        </span>
                      </span>
                      <span className="flex gap-2">
                        {runtime === "mobile-tauri" && termux?.available && (
                          <Button
                            variant="outline"
                            onClick={() => void pushCookiesToTermux(c.site_id)}
                          >
                            → Termux
                          </Button>
                        )}
                        <Button variant="outline" onClick={() => void removeCookies(c.site_id)}>
                          Remove
                        </Button>
                      </span>
                    </li>
                  ))}
                </ul>
              )}
            </CardContent>
          </Card>
        </Tabs.Content>

        <Tabs.Content value="metadata" className="mt-4 space-y-4">
          <StashboxSettingsCard />
        </Tabs.Content>

        <Tabs.Content value="duplicates" className="mt-4 space-y-4">
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Duplicate Finder</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3">
              <p className="text-xs text-[var(--color-muted-foreground)]">
                Groups scenes by perceptual hash (Hamming ≤ threshold in Library settings) or exact
                oshash.
              </p>
              <label className="flex items-center gap-2 text-sm">
                <input
                  type="checkbox"
                  checked={deleteDupFiles}
                  onChange={(e) => setDeleteDupFiles(e.target.checked)}
                />
                Delete duplicate files from disk
              </label>
              <Button variant="outline" onClick={() => void scanDuplicates()}>
                Scan for Duplicates
              </Button>
              {dupStatus && (
                <p className="text-xs text-[var(--color-muted-foreground)]">{dupStatus}</p>
              )}
              {duplicates.length === 0 ? (
                <p className="text-sm text-[var(--color-muted-foreground)]">
                  No duplicate groups found.
                </p>
              ) : (
                <ul className="space-y-3 text-sm">
                  {duplicates.map((group) => {
                    const key = groupKey(group);
                    return (
                      <DuplicateGroupCard
                        key={key}
                        group={group}
                        groupKey={key}
                        selectedId={dupSelections[key]}
                        deleteFiles={deleteDupFiles}
                        merging={mergingKey === key}
                        onSelect={(sceneId: string) =>
                          setDupSelections((prev) => ({ ...prev, [key]: sceneId }))
                        }
                        onMerge={async () => {
                          await mergeGroup(group);
                        }}
                      />
                    );
                  })}
                </ul>
              )}
            </CardContent>
          </Card>
        </Tabs.Content>

        <Tabs.Content value="lan" className="mt-4 space-y-4">
          <Card>
            <CardHeader>
              <CardTitle className="text-base">LAN Web Server</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3">
              {!caps.lanServer ? (
                <p className="text-xs text-[var(--color-muted-foreground)]">
                  The LAN server runs on the desktop app, or on Android in <strong>Local</strong>{" "}
                  engine mode. Open ArcHive → Settings → LAN to enable sharing on port 8787.
                </p>
              ) : (
                <>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    {isAndroidTauri() ? (
                      <>
                        Serves the web UI and API on your Wi-Fi. Other devices open{" "}
                        <code>http://&lt;phone-ip&gt;:{settings.lan_port}/</code> in a browser.
                        Token is always required. A notification stays up while sharing (battery
                        cost). Guest Wi-Fi with client isolation will not work. Folder browser:{" "}
                        <code>/files</code>.
                      </>
                    ) : (
                      <>
                        Serves the web UI and API on your LAN. Open{" "}
                        <code>http://&lt;pc-ip&gt;:{settings.lan_port}/</code> in a phone browser,
                        or use Remote LAN in the mobile app. Folder browser: <code>/files</code>.
                      </>
                    )}
                  </p>
                  <div className="flex items-center gap-3">
                    <Switch.Root
                      checked={settings.lan_enabled}
                      onCheckedChange={(checked) => {
                        if (checked) void enableLan();
                        else
                          void api
                            .stopLanServer()
                            .then(() => updateSettings({ lan_enabled: false }));
                      }}
                      className="h-5 w-9 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                    >
                      <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                    </Switch.Root>
                    <span className="text-sm">
                      {isAndroidTauri() ? "Share library on Wi-Fi" : "Enable LAN server"}
                    </span>
                  </div>
                  {settings.lan_enabled && !isAndroidTauri() && (
                    <div className="ml-7 flex items-center gap-3">
                      <Switch.Root
                        checked={settings.lan_auth_enabled !== false}
                        onCheckedChange={(checked) => {
                          void (async () => {
                            try {
                              await persistBackendSettings({
                                lan_auth_enabled: checked,
                                ...(checked ? {} : { lan_token: undefined }),
                              });
                              if (settings.lan_enabled) {
                                await regenerateLanToken();
                              }
                              setTestStatus(
                                checked
                                  ? "LAN authentication enabled. Clients need a token."
                                  : "LAN authentication disabled. Clients can connect without a token.",
                              );
                            } catch (e) {
                              setTestStatus(
                                e instanceof Error ? e.message : "Failed to update LAN auth",
                              );
                            }
                          })();
                        }}
                        className="h-5 w-9 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                      >
                        <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                      </Switch.Root>
                      <div>
                        <span className="text-sm">Require authentication</span>
                        <p className="text-xs text-[var(--color-muted-foreground)]">
                          When disabled, any device on your LAN can access the API without a token.
                        </p>
                      </div>
                    </div>
                  )}
                  {settings.lan_enabled && isAndroidTauri() && (
                    <p className="ml-7 text-xs text-[var(--color-muted-foreground)]">
                      Authentication is always on for Android hosting. Use Copy web link to share
                      the URL with token.
                    </p>
                  )}
                  <Input
                    type="number"
                    value={settings.lan_port}
                    onChange={(e) => updateSettings({ lan_port: Number(e.target.value) })}
                  />
                  {displayLanToken && (
                    <div className="space-y-2">
                      <p className="text-xs break-all">
                        API Token: <code>{displayLanToken}</code>
                      </p>
                      <div className="flex flex-wrap gap-2">
                        <Button variant="outline" size="sm" onClick={() => void copyLanToken()}>
                          Copy token
                        </Button>
                        <Button variant="outline" size="sm" onClick={() => void copyWebLink()}>
                          Copy web link
                        </Button>
                        <Button variant="outline" size="sm" onClick={() => void showWebQr()}>
                          {webQrLoading ? "Loading…" : webQrUrl ? "Hide QR" : "Show QR"}
                        </Button>
                        <Button
                          variant="outline"
                          size="sm"
                          onClick={() => void regenerateLanToken()}
                        >
                          Regenerate
                        </Button>
                        <Button
                          variant="outline"
                          size="sm"
                          onClick={() => void testLanServer()}
                          disabled={checkingLanHealth}
                        >
                          {checkingLanHealth ? "Probing…" : "Test server"}
                        </Button>
                      </div>
                      {lanBaseUrl && (
                        <p className="text-xs break-all">
                          Server address: <code>{lanBaseUrl}/</code>
                        </p>
                      )}
                      {lanHealth && (
                        <p className="text-xs text-[var(--color-muted-foreground)]">{lanHealth}</p>
                      )}
                      {webQrUrl && (
                        <div className="space-y-1">
                          <div className="inline-block rounded-md bg-white p-3">
                            <QRCode value={webQrUrl} size={160} />
                          </div>
                          <p className="text-xs text-[var(--color-muted-foreground)] break-all">
                            Scan with your phone camera to open {webQrUrl.split("/?")[0]}/ (token
                            included when required).
                          </p>
                        </div>
                      )}
                      <p className="text-xs text-[var(--color-muted-foreground)]">
                        {isAndroidTauri()
                          ? "Other phones/PCs: open the copied web link on the same Wi-Fi. Keep the sharing notification until you turn this off."
                          : "Mobile app: Settings → Engine → paste token. Phone browser: use Copy web link (includes token in URL when required)."}
                      </p>
                    </div>
                  )}
                  {settings.lan_enabled && !isAndroidTauri() && (
                    <div className="space-y-3 border-t border-[var(--color-border)] pt-3">
                      <div>
                        <p className="text-sm font-medium">Scoped API tokens</p>
                        <p className="text-xs text-[var(--color-muted-foreground)]">
                          Create labeled <strong>read</strong> (browse/stream) or{" "}
                          <strong>admin</strong> (full API) tokens for devices. Use an admin token
                          for the mobile app; read tokens for players/kiosks. Primary token above
                          remains admin for QR / web link.
                        </p>
                      </div>
                      <div className="flex flex-wrap items-end gap-2">
                        <div className="min-w-[10rem] flex-1 space-y-1">
                          <label className="text-xs text-[var(--color-muted-foreground)]">
                            Label
                          </label>
                          <Input
                            value={lanTokenLabel}
                            onChange={(e) => setLanTokenLabel(e.target.value)}
                            placeholder="Living room TV"
                            maxLength={64}
                          />
                        </div>
                        <div className="space-y-1">
                          <label className="text-xs text-[var(--color-muted-foreground)]">
                            Scope
                          </label>
                          <select
                            className="h-9 rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-2 text-sm"
                            value={lanTokenScope}
                            onChange={(e) => setLanTokenScope(e.target.value as LanTokenScope)}
                          >
                            <option value="read">read</option>
                            <option value="admin">admin</option>
                          </select>
                        </div>
                        <Button
                          size="sm"
                          disabled={lanTokenCreating}
                          onClick={() => void createScopedLanToken()}
                        >
                          {lanTokenCreating ? "Creating…" : "Create token"}
                        </Button>
                      </div>
                      {createdLanSecret && (
                        <div className="space-y-2 rounded-md border border-amber-400/40 bg-amber-400/10 p-3">
                          <p className="text-xs font-medium text-amber-200">
                            Copy this token now — it won&apos;t be shown again.
                          </p>
                          <code className="block break-all text-xs">{createdLanSecret}</code>
                          <div className="flex flex-wrap gap-2">
                            <Button
                              size="sm"
                              variant="outline"
                              onClick={() => {
                                void navigator.clipboard
                                  ?.writeText(createdLanSecret)
                                  .then(() => setTestStatus("Scoped token copied"))
                                  .catch(() => setTestStatus("Clipboard unavailable"));
                              }}
                            >
                              Copy
                            </Button>
                            <Button
                              size="sm"
                              variant="ghost"
                              onClick={() => setCreatedLanSecret(null)}
                            >
                              Dismiss
                            </Button>
                          </div>
                        </div>
                      )}
                      {lanScopedTokens.length > 0 && (
                        <ul className="space-y-2 text-sm">
                          {lanScopedTokens.map((t) => (
                            <li
                              key={t.id}
                              className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-[var(--color-border)] px-3 py-2"
                            >
                              <div className="min-w-0">
                                <span
                                  className={
                                    t.revoked_at
                                      ? "line-through text-[var(--color-muted-foreground)]"
                                      : "font-medium"
                                  }
                                >
                                  {t.label}
                                </span>
                                <span className="ml-2 text-xs text-[var(--color-muted-foreground)]">
                                  {t.scope} · {t.token_prefix}… ·{" "}
                                  {t.revoked_at ? "revoked" : "active"}
                                </span>
                              </div>
                              {!t.revoked_at && (
                                <Button
                                  size="sm"
                                  variant="outline"
                                  onClick={() => void revokeScopedLanToken(t.id, t.label)}
                                >
                                  Revoke
                                </Button>
                              )}
                            </li>
                          ))}
                        </ul>
                      )}
                    </div>
                  )}
                </>
              )}
            </CardContent>
          </Card>
        </Tabs.Content>

        <Tabs.Content value="privacy" className="mt-4 space-y-4">
          <Card>
            <CardHeader>
              <CardTitle className="text-base">App Lock &amp; Private Mode</CardTitle>
            </CardHeader>
            <CardContent className="space-y-4">
              <p className="text-xs text-[var(--color-muted-foreground)]">
                App Lock gates the whole UI behind your Privacy PIN on cold start and after you
                leave the app. Private mode only blurs thumbnails. Both use the same PIN as the
                media vault.
              </p>

              <div className="flex flex-wrap items-center gap-2 text-sm">
                <span className="text-[var(--color-muted-foreground)]">
                  Privacy PIN:{" "}
                  {settings.vault_pin_hash?.trim() || vaultStatus?.pin_required ? "set" : "not set"}
                </span>
                <Button
                  size="sm"
                  variant="outline"
                  className="min-h-11"
                  onClick={() => {
                    const pin = window.prompt("New Privacy PIN (min 4 characters)");
                    if (!pin || pin.trim().length < 4) {
                      setTestStatus("PIN must be at least 4 characters");
                      return;
                    }
                    void api
                      .setVaultPin(pin.trim())
                      .then(async () => {
                        setTestStatus("Privacy PIN saved");
                        void refreshVaultStatus();
                        try {
                          const next =
                            runtime === "mobile-tauri"
                              ? await api.getDeviceSettings()
                              : await api.getSettings();
                          updateSettings({ vault_pin_hash: next.vault_pin_hash });
                          if (hostSettings) {
                            setHostSettings({
                              ...hostSettings,
                              vault_pin_hash: next.vault_pin_hash,
                            });
                          }
                        } catch {
                          /* pin is saved; UI may need a Settings re-open */
                        }
                      })
                      .catch((e: unknown) =>
                        setTestStatus(e instanceof Error ? e.message : "Failed to set PIN"),
                      );
                  }}
                >
                  {settings.vault_pin_hash?.trim() || vaultStatus?.pin_required
                    ? "Change PIN"
                    : "Set PIN"}
                </Button>
              </div>

              <div className="flex items-center gap-3">
                <Switch.Root
                  checked={settings.app_lock_enabled === true}
                  onCheckedChange={(checked) => {
                    if (
                      checked &&
                      !(settings.vault_pin_hash?.trim() || vaultStatus?.pin_required)
                    ) {
                      setTestStatus("Set a Privacy PIN before enabling App Lock");
                      return;
                    }
                    void persistBackendSettings({ app_lock_enabled: checked }).catch((e: unknown) =>
                      setTestStatus(e instanceof Error ? e.message : "Failed to update App Lock"),
                    );
                  }}
                  className="h-5 w-9 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                >
                  <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                </Switch.Root>
                <span className="text-sm">Enable App Lock</span>
              </div>

              {settings.app_lock_enabled && (
                <label className="ml-7 flex items-center gap-3 text-sm">
                  <span className="w-48 shrink-0 text-[var(--color-muted-foreground)]">
                    Lock after background (minutes)
                  </span>
                  <Input
                    type="number"
                    min={0}
                    max={240}
                    value={settings.app_lock_timeout_mins ?? 5}
                    onChange={(e) => {
                      const next = Math.max(0, Math.min(240, Number(e.target.value) || 0));
                      void persistBackendSettings({ app_lock_timeout_mins: next });
                    }}
                    className="w-24"
                  />
                </label>
              )}
              {settings.app_lock_enabled && (
                <p className="ml-7 text-xs text-[var(--color-muted-foreground)]">
                  0 locks as soon as ArcHive goes to the background. Cold start always locks when
                  App Lock is on.
                </p>
              )}

              <div className="flex items-center gap-3">
                <Switch.Root
                  checked={settings.private_mode === true}
                  onCheckedChange={(checked) =>
                    void persistBackendSettings({ private_mode: checked }).catch((e: unknown) =>
                      setTestStatus(
                        e instanceof Error ? e.message : "Failed to update Private Mode",
                      ),
                    )
                  }
                  className="h-5 w-9 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                >
                  <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                </Switch.Root>
                <span className="text-sm">Private mode (blur thumbnails)</span>
              </div>
            </CardContent>
          </Card>

          <Card>
            <CardHeader>
              <CardTitle className="text-base">Media Vault</CardTitle>
            </CardHeader>
            <CardContent className="space-y-4">
              <p className="text-xs text-[var(--color-muted-foreground)]">
                Vaulting <strong>moves</strong> a scene into ArcHive&apos;s private app storage and
                hides it from the library until you unlock. Files are not encrypted — they are moved
                somewhere only ArcHive can reach (on Android, private internal storage with a{" "}
                <code>.nomedia</code> marker, so gallery and file apps stop seeing them).
              </p>

              <div className="flex items-center gap-3">
                <Switch.Root
                  checked={settings.vault_enabled === true}
                  onCheckedChange={(checked) => {
                    void persistBackendSettings({ vault_enabled: checked }).catch((e: unknown) =>
                      setTestStatus(e instanceof Error ? e.message : "Failed to update vault"),
                    );
                    void refreshVaultStatus();
                  }}
                  className="h-5 w-9 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                >
                  <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                </Switch.Root>
                <span className="text-sm">Enable the vault</span>
              </div>

              {!settings.vault_enabled && (vaultStatus?.item_count ?? 0) > 0 && (
                <p className="ml-7 rounded-md border border-yellow-500/40 bg-yellow-500/10 p-2 text-xs text-yellow-300">
                  {vaultStatus?.item_count} scene(s) are still in the vault. Their files stay hidden
                  until you re-enable it and restore them from Library → Vault.
                </p>
              )}

              {settings.vault_enabled && (
                <>
                  <div className="ml-7 space-y-2">
                    <label className="flex items-center gap-3 text-sm">
                      <span className="w-48 shrink-0 text-[var(--color-muted-foreground)]">
                        Auto-lock after (minutes)
                      </span>
                      <Input
                        type="number"
                        min={0}
                        max={240}
                        value={settings.vault_auto_lock_mins ?? 5}
                        onChange={(e) => {
                          const next = Math.max(0, Math.min(240, Number(e.target.value) || 0));
                          void persistBackendSettings({ vault_auto_lock_mins: next });
                        }}
                        className="w-24"
                      />
                    </label>
                    <p className="text-xs text-[var(--color-muted-foreground)]">
                      0 keeps the vault unlocked until you lock it or quit.
                    </p>
                  </div>

                  <div className="ml-7 flex items-center gap-3">
                    <Switch.Root
                      checked={settings.vault_lock_on_background !== false}
                      onCheckedChange={(checked) =>
                        void persistBackendSettings({ vault_lock_on_background: checked })
                      }
                      className="h-5 w-9 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                    >
                      <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                    </Switch.Root>
                    <span className="text-sm">Lock when ArcHive goes to the background</span>
                  </div>

                  <div className="ml-7 flex flex-wrap items-center gap-2 text-sm">
                    <span className="text-[var(--color-muted-foreground)]">
                      Vault PIN: {vaultStatus?.pin_required ? "set" : "not set"}
                    </span>
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => {
                        const pin = window.prompt("New vault PIN (min 4 characters)");
                        if (!pin || pin.trim().length < 4) {
                          setTestStatus("PIN must be at least 4 characters");
                          return;
                        }
                        void api
                          .setVaultPin(pin.trim())
                          .then(() => {
                            setTestStatus("Vault PIN saved");
                            void refreshVaultStatus();
                          })
                          .catch((e: unknown) =>
                            setTestStatus(e instanceof Error ? e.message : "Failed to set PIN"),
                          );
                      }}
                    >
                      {vaultStatus?.pin_required ? "Change PIN" : "Set PIN"}
                    </Button>
                    {vaultStatus?.pin_required && (
                      <Button
                        size="sm"
                        variant="outline"
                        onClick={() => {
                          if (!confirm("Remove the vault PIN?")) return;
                          void api
                            .clearVaultPin()
                            .then(() => {
                              setTestStatus("Vault PIN cleared");
                              void refreshVaultStatus();
                            })
                            .catch((e: unknown) =>
                              setTestStatus(e instanceof Error ? e.message : "Failed to clear PIN"),
                            );
                        }}
                      >
                        Clear PIN
                      </Button>
                    )}
                  </div>
                  <p className="ml-7 text-xs text-[var(--color-muted-foreground)]">
                    Desktop requires a PIN. Unlock mints a one-shot backend token after PIN /
                    biometric attestation.
                  </p>

                  <div className="ml-7 flex items-center gap-3">
                    <Switch.Root
                      checked={settings.vault_lan_exposed === true}
                      onCheckedChange={(checked) =>
                        void persistBackendSettings({ vault_lan_exposed: checked })
                      }
                      className="h-5 w-9 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                    >
                      <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                    </Switch.Root>
                    <span className="text-sm">Expose vaulted items over the LAN server</span>
                  </div>
                  {settings.vault_lan_exposed && (
                    <p className="ml-7 text-xs text-yellow-400">
                      Vaulted titles and media become reachable with the LAN token only. Anyone with
                      the token can read them — keep this off on shared networks.
                    </p>
                  )}

                  <div className="ml-7 flex flex-wrap items-center gap-3 text-sm">
                    <span className="text-[var(--color-muted-foreground)]">
                      {vaultStatus
                        ? `${vaultStatus.item_count} item(s) in the vault`
                        : "Vault status unavailable"}
                    </span>
                    <Link to="/library/vault" className="underline">
                      Open vault
                    </Link>
                    {vaultStatus?.unlocked && (
                      <span className="text-xs text-green-400">Unlocked this session</span>
                    )}
                  </div>
                  {!caps.localIpc && !caps.libraryScanLocal && (
                    <p className="ml-7 text-xs text-yellow-400">
                      The vault runs in the app that owns the library. Switch Engine to Local to use
                      it.
                    </p>
                  )}
                </>
              )}
            </CardContent>
          </Card>
        </Tabs.Content>

        <Tabs.Content value="desktop" className="mt-4 space-y-4">
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Appearance</CardTitle>
            </CardHeader>
            <CardContent>
              <AppearanceSection />
            </CardContent>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Keyboard Shortcuts</CardTitle>
            </CardHeader>
            <CardContent>
              <ShortcutMapSettings />
            </CardContent>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle className="text-base">System Tray</CardTitle>
            </CardHeader>
            <CardContent className="space-y-4">
              <p className="text-xs text-[var(--color-muted-foreground)]">
                ArcHive stays in the system tray when hidden. Left-click the tray icon or use the
                hotkey to show or hide the window. Tray menu includes quick access to Settings.
              </p>
              <div className="flex items-center justify-between gap-3">
                <div>
                  <p className="text-sm font-medium">Close to tray</p>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    When enabled, the close button hides the app instead of quitting.
                  </p>
                </div>
                <Switch.Root
                  checked={hostSettings?.close_to_tray ?? true}
                  onCheckedChange={(checked) =>
                    void persistTraySettings({ close_to_tray: checked })
                  }
                  className="h-5 w-9 shrink-0 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                >
                  <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                </Switch.Root>
              </div>
              <div className="flex items-center justify-between gap-3">
                <div>
                  <p className="text-sm font-medium">Minimize to tray</p>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    When enabled, minimizing the window sends it to the tray.
                  </p>
                </div>
                <Switch.Root
                  checked={hostSettings?.minimize_to_tray ?? true}
                  onCheckedChange={(checked) =>
                    void persistTraySettings({ minimize_to_tray: checked })
                  }
                  className="h-5 w-9 shrink-0 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                >
                  <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                </Switch.Root>
              </div>
              <div className="space-y-2">
                <label className="text-sm font-medium" htmlFor="tray-hotkey">
                  Show / hide hotkey
                </label>
                <p className="text-xs text-[var(--color-muted-foreground)]">
                  Global shortcut to toggle the window. Leave empty to disable. Example:{" "}
                  <code>Ctrl+Shift+A</code>
                </p>
                <Input
                  id="tray-hotkey"
                  value={hostSettings?.tray_hotkey ?? ""}
                  placeholder="Ctrl+Shift+A"
                  onChange={(e) => patchHostSettings({ tray_hotkey: e.target.value || undefined })}
                  onBlur={() =>
                    void persistTraySettings({
                      tray_hotkey: hostSettings?.tray_hotkey?.trim() || undefined,
                    })
                  }
                />
              </div>
            </CardContent>
          </Card>
        </Tabs.Content>

        <Tabs.Content value="browse" className="mt-4 space-y-4">
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Browse Trending Rail</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3">
              <p className="text-xs text-[var(--color-muted-foreground)]">
                Choose which sites appear in the Trending rail on the Browse page.
              </p>
              <div className="flex gap-2">
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() =>
                    patchHostSettings({
                      trending_sites: sites.map((s) => s.id),
                    })
                  }
                >
                  Select all
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() => patchHostSettings({ trending_sites: [] })}
                >
                  Select none
                </Button>
              </div>
              <div className="flex flex-wrap gap-2">
                {sites.map((site) => {
                  const active = (hostSettings?.trending_sites ?? []).includes(site.id);
                  return (
                    <label
                      key={site.id}
                      htmlFor={`trending-${site.id}`}
                      className={`flex items-center gap-2 rounded-md border px-3 py-2 text-xs cursor-pointer transition ${
                        active
                          ? "border-[var(--color-primary)] bg-[var(--color-primary)]/10"
                          : "border-[var(--color-border)] hover:border-[var(--color-muted-foreground)]"
                      }`}
                    >
                      <input
                        id={`trending-${site.id}`}
                        type="checkbox"
                        checked={active}
                        onChange={(e) => {
                          const current = hostSettings?.trending_sites ?? [];
                          const next = e.target.checked
                            ? [...current, site.id]
                            : current.filter((id: string) => id !== site.id);
                          patchHostSettings({ trending_sites: next });
                        }}
                        className="rounded"
                      />
                      {site.display_name}
                    </label>
                  );
                })}
              </div>
              <Button
                size="sm"
                variant="outline"
                onClick={() =>
                  void persistTraySettings({
                    trending_sites: hostSettings?.trending_sites ?? [],
                  })
                }
              >
                Save trending sites
              </Button>
            </CardContent>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Recommended for you</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3">
              <p className="text-xs text-[var(--color-muted-foreground)]">
                Score unwatched library scenes from your watch history. Boost or exclude tags and
                performers with comma-separated lists.
              </p>
              <label className="flex items-center gap-2 text-sm cursor-pointer">
                <input
                  type="checkbox"
                  checked={hostSettings?.rec_enabled ?? true}
                  onChange={(e) => patchHostSettings({ rec_enabled: e.target.checked })}
                  className="rounded"
                />
                Show recommendations on the Dashboard
              </label>
              <label className="flex items-center gap-2 text-sm cursor-pointer">
                <input
                  type="checkbox"
                  checked={hostSettings?.rec_hide_watched ?? true}
                  onChange={(e) => patchHostSettings({ rec_hide_watched: e.target.checked })}
                  className="rounded"
                />
                Hide watched scenes
              </label>
              <label className="block text-sm">
                <span className="mb-1 block text-xs text-[var(--color-muted-foreground)]">
                  Preferred tags (boost)
                </span>
                <Input
                  value={(hostSettings?.rec_preferred_tags ?? []).join(", ")}
                  onChange={(e) =>
                    patchHostSettings({
                      rec_preferred_tags: e.target.value
                        .split(",")
                        .map((s) => s.trim())
                        .filter(Boolean),
                    })
                  }
                  placeholder="e.g. solo, hd"
                />
              </label>
              <label className="block text-sm">
                <span className="mb-1 block text-xs text-[var(--color-muted-foreground)]">
                  Preferred performers (boost)
                </span>
                <Input
                  value={(hostSettings?.rec_preferred_performers ?? []).join(", ")}
                  onChange={(e) =>
                    patchHostSettings({
                      rec_preferred_performers: e.target.value
                        .split(",")
                        .map((s) => s.trim())
                        .filter(Boolean),
                    })
                  }
                  placeholder="e.g. Ann, Bob"
                />
              </label>
              <label className="block text-sm">
                <span className="mb-1 block text-xs text-[var(--color-muted-foreground)]">
                  Excluded tags
                </span>
                <Input
                  value={(hostSettings?.rec_excluded_tags ?? []).join(", ")}
                  onChange={(e) =>
                    patchHostSettings({
                      rec_excluded_tags: e.target.value
                        .split(",")
                        .map((s) => s.trim())
                        .filter(Boolean),
                    })
                  }
                  placeholder="e.g. compilation"
                />
              </label>
              <label className="block text-sm">
                <span className="mb-1 block text-xs text-[var(--color-muted-foreground)]">
                  Max items ({hostSettings?.rec_max_items ?? 24})
                </span>
                <input
                  type="range"
                  min={6}
                  max={48}
                  step={6}
                  value={hostSettings?.rec_max_items ?? 24}
                  onChange={(e) => patchHostSettings({ rec_max_items: Number(e.target.value) })}
                  className="w-full"
                />
              </label>
            </CardContent>
          </Card>
        </Tabs.Content>

        <Tabs.Content value="diagnostics" className="mt-4 space-y-4">
          <Card>
            <CardHeader>
              <CardTitle className="text-base">Backup &amp; Restore</CardTitle>
            </CardHeader>
            <CardContent className="space-y-4 text-sm">
              <div className="space-y-3">
                <p className="font-medium">Settings + cookies</p>
                <p className="text-[var(--color-muted-foreground)]">
                  Export settings and site cookies to move them between desktop and Android. The
                  file contains secrets — do not share it publicly.
                </p>
                <label className="flex items-center gap-2 text-xs">
                  <input
                    type="checkbox"
                    checked={includeRemoteCreds}
                    onChange={(e) => setIncludeRemoteCreds(e.target.checked)}
                    className="rounded"
                  />
                  On import, also restore Remote LAN host / token
                </label>
                <div className="flex flex-wrap gap-2">
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={backupBusy || runtime === "browser"}
                    onClick={() => void handleExportSettingsBackup()}
                  >
                    Export settings
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={backupBusy || runtime === "browser"}
                    onClick={() => void handleImportSettingsBackup()}
                  >
                    Import settings
                  </Button>
                </div>
                {backupStatus && (
                  <p className="text-xs text-[var(--color-muted-foreground)]">{backupStatus}</p>
                )}
              </div>
              <div className="space-y-3 border-t border-[var(--color-border)] pt-3">
                <p className="font-medium">Saved searches</p>
                <p className="text-[var(--color-muted-foreground)]">
                  Export watchlist / saved browse listings as JSON (site, kind, slug, filters).
                  Import recreates missing listings; identical name+site+kind+slug rows are skipped.
                </p>
                <div className="flex flex-wrap gap-2">
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={savedSearchBackupBusy || runtime === "browser"}
                    onClick={() => void handleExportSavedSearches()}
                  >
                    Export saved searches
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={savedSearchBackupBusy || runtime === "browser"}
                    onClick={() => void handleImportSavedSearches()}
                  >
                    Import saved searches
                  </Button>
                </div>
                {savedSearchBackupStatus && (
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    {savedSearchBackupStatus}
                  </p>
                )}
              </div>
              <div className="space-y-3 border-t border-[var(--color-border)] pt-3">
                <p className="font-medium">Library database</p>
                <p className="text-[var(--color-muted-foreground)]">
                  Portable `.archhive-backup.zip` of the SQLite library (scenes, tags, collections,
                  watch history, encrypted cookie vault). Video files stay in your library folder —
                  remap the path on restore if needed.
                </p>
                <div className="flex flex-wrap gap-2">
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={libraryBackupBusy || runtime === "browser"}
                    onClick={() => void handleExportLibraryBackup()}
                  >
                    Export library DB
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={libraryBackupBusy || runtime === "browser"}
                    onClick={() => void handleRestoreLibraryBackup()}
                  >
                    Restore library DB
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={libraryBackupBusy}
                    onClick={() => void handleExportLibraryMetadata()}
                  >
                    Export metadata JSON
                  </Button>
                </div>
                {libraryBackupStatus && (
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    {libraryBackupStatus}
                  </p>
                )}
                <div className="space-y-3 rounded-md border border-[var(--color-border)] p-3">
                  <div className="flex items-center justify-between gap-3">
                    <div>
                      <p className="text-sm font-medium">Scheduled backup</p>
                      <p className="text-xs text-[var(--color-muted-foreground)]">
                        Auto-export into the app backups folder and prune older copies. First run
                        fires soon after enable when no prior backup time is stored.
                      </p>
                    </div>
                    <Switch.Root
                      checked={hostSettings?.scheduled_backup_enabled ?? false}
                      onCheckedChange={(checked) => {
                        void persistBackendSettings({ scheduled_backup_enabled: checked }).then(
                          () => refreshScheduledBackupStatus(),
                        );
                      }}
                      disabled={!hostSettings || runtime === "browser"}
                      className="h-5 w-9 shrink-0 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
                      aria-label="Enable scheduled library backup"
                    >
                      <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
                    </Switch.Root>
                  </div>
                  <div className="grid gap-3 sm:grid-cols-2">
                    <div>
                      <label className="text-xs text-[var(--color-muted-foreground)]">
                        Interval (hours, 1–168)
                      </label>
                      <Input
                        type="number"
                        min={1}
                        max={168}
                        value={hostSettings?.scheduled_backup_interval_hours ?? 24}
                        onChange={(e) =>
                          void persistBackendSettings({
                            scheduled_backup_interval_hours: Math.min(
                              168,
                              Math.max(1, Number(e.target.value) || 24),
                            ),
                          }).then(() => refreshScheduledBackupStatus())
                        }
                        className="mt-1 font-mono text-sm"
                        disabled={!hostSettings?.scheduled_backup_enabled || runtime === "browser"}
                      />
                    </div>
                    <div>
                      <label className="text-xs text-[var(--color-muted-foreground)]">
                        Keep newest (1–50)
                      </label>
                      <Input
                        type="number"
                        min={1}
                        max={50}
                        value={hostSettings?.scheduled_backup_retention_count ?? 7}
                        onChange={(e) =>
                          void persistBackendSettings({
                            scheduled_backup_retention_count: Math.min(
                              50,
                              Math.max(1, Number(e.target.value) || 7),
                            ),
                          }).then(() => refreshScheduledBackupStatus())
                        }
                        className="mt-1 font-mono text-sm"
                        disabled={!hostSettings?.scheduled_backup_enabled || runtime === "browser"}
                      />
                    </div>
                  </div>
                  {(scheduledBackupStatus || hostSettings?.scheduled_backup_last_at) && (
                    <p className="text-xs text-[var(--color-muted-foreground)]">
                      {scheduledBackupStatus?.running ? "● Running — " : ""}
                      {scheduledBackupStatus?.last_message ||
                        (scheduledBackupStatus?.last_at || hostSettings?.scheduled_backup_last_at
                          ? `Last backup: ${scheduledBackupStatus?.last_at ?? hostSettings?.scheduled_backup_last_at}`
                          : "No scheduled backup yet")}
                      {scheduledBackupStatus?.backups_dir
                        ? ` · ${scheduledBackupStatus.backups_dir}`
                        : ""}
                    </p>
                  )}
                </div>
              </div>
            </CardContent>
          </Card>

          <Card>
            <CardHeader>
              <CardTitle className="text-base">System Info</CardTitle>
            </CardHeader>
            <CardContent className="space-y-2 text-sm">
              {diagnosticsLoading ? (
                <p className="text-[var(--color-muted-foreground)]">Loading…</p>
              ) : diagnostics ? (
                <div className="grid grid-cols-[120px_1fr] gap-1">
                  <span className="text-[var(--color-muted-foreground)]">App version</span>
                  <span>{diagnostics.app_version}</span>
                  <span className="text-[var(--color-muted-foreground)]">Engine mode</span>
                  <span>
                    {diagnostics.engine_mode}
                    {runtime === "mobile-tauri" ? " (device)" : ""}
                  </span>
                  <span className="text-[var(--color-muted-foreground)]">Library configured</span>
                  <span>{diagnostics.library_path_set ? "Yes" : "No"}</span>
                  <span className="text-[var(--color-muted-foreground)]">Cookies configured</span>
                  <span>
                    {diagnostics.cookies_configured ? "Yes" : "No"}
                    {runtime === "mobile-tauri" ? " (device vault)" : ""}
                  </span>
                  <span className="text-[var(--color-muted-foreground)]">LAN enabled</span>
                  <span>
                    {diagnostics.lan_enabled ? `Yes (port ${diagnostics.lan_port})` : "No"}
                  </span>
                </div>
              ) : (
                <p className="text-[var(--color-muted-foreground)]">Failed to load diagnostics.</p>
              )}
            </CardContent>
          </Card>

          <Card>
            <CardHeader>
              <CardTitle className="text-base">Binaries</CardTitle>
            </CardHeader>
            <CardContent className="space-y-2 text-sm">
              {diagnostics?.binary_versions && (
                <div className="grid grid-cols-[120px_1fr] gap-1">
                  {diagnostics.binary_versions.ytdlp_version && (
                    <>
                      <span className="text-[var(--color-muted-foreground)]">yt-dlp</span>
                      <span>{diagnostics.binary_versions.ytdlp_version}</span>
                    </>
                  )}
                  {diagnostics.binary_versions.gallery_dl_version && (
                    <>
                      <span className="text-[var(--color-muted-foreground)]">gallery-dl</span>
                      <span>{diagnostics.binary_versions.gallery_dl_version}</span>
                    </>
                  )}
                  {diagnostics.binary_versions.ffmpeg_version && (
                    <>
                      <span className="text-[var(--color-muted-foreground)]">ffmpeg</span>
                      <span>{diagnostics.binary_versions.ffmpeg_version}</span>
                    </>
                  )}
                  {diagnostics.binary_versions.ffprobe_version && (
                    <>
                      <span className="text-[var(--color-muted-foreground)]">ffprobe</span>
                      <span>{diagnostics.binary_versions.ffprobe_version}</span>
                    </>
                  )}
                </div>
              )}
              {diagnostics?.ffmpeg_status && (
                <p className="text-xs text-[var(--color-muted-foreground)]">
                  ffmpeg: {diagnostics.ffmpeg_status.ffmpeg_available ? "available" : "missing"} ·
                  ffprobe: {diagnostics.ffmpeg_status.ffprobe_available ? "available" : "missing"}
                </p>
              )}
            </CardContent>
          </Card>

          <PerformanceDashboard
            libraryStats={diagnostics?.library_stats}
            libraryStatsLoading={diagnosticsLoading}
          />

          <Card>
            <CardHeader className="flex flex-row items-center justify-between">
              <CardTitle className="text-base">Recent Logs</CardTitle>
              <div className="flex gap-2">
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => void loadLogs()}
                  disabled={logsLoading}
                >
                  {logsLoading ? "Refreshing…" : "Refresh"}
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => void handleClearLogs()}
                  disabled={clearingLogs}
                >
                  {clearingLogs ? "Clearing…" : "Clear"}
                </Button>
              </div>
            </CardHeader>
            <CardContent>
              <div className="max-h-96 overflow-y-auto font-mono text-xs">
                {logs.map((entry, i) => (
                  <div key={`${entry.timestamp}-${i}`} className="whitespace-pre-wrap break-all">
                    <span
                      className={
                        entry.level === "WARN" || entry.level === "ERROR"
                          ? "text-red-400"
                          : entry.level === "INFO"
                            ? "text-blue-400"
                            : "text-[var(--color-muted-foreground)]"
                      }
                    >
                      [{entry.level}]
                    </span>{" "}
                    <span className="text-[var(--color-muted-foreground)]">
                      {new Date(entry.timestamp * 1000).toLocaleString()}
                    </span>{" "}
                    <span className="text-[var(--color-muted-foreground)]">[{entry.target}]</span>{" "}
                    {entry.message}
                  </div>
                ))}
                {logs.length === 0 && (
                  <p className="text-[var(--color-muted-foreground)]">No log entries.</p>
                )}
              </div>
            </CardContent>
          </Card>

          <Card>
            <CardHeader>
              <CardTitle className="text-base">Export</CardTitle>
            </CardHeader>
            <CardContent className="flex flex-col gap-2">
              <Button size="sm" variant="outline" onClick={() => void handleExportDiagnostics()}>
                Copy diagnostics (JSON)
              </Button>
              {diagnosticsCopyStatus && (
                <p className="text-xs text-[var(--color-muted-foreground)]">
                  {diagnosticsCopyStatus}
                </p>
              )}
            </CardContent>
          </Card>
        </Tabs.Content>
      </Tabs.Root>

      <div className="flex items-center justify-between">
        <p className="text-xs text-[var(--color-muted-foreground)]">
          ArcHive v{appVersion} · {runtime}
        </p>
        <Button
          variant="ghost"
          size="sm"
          onClick={() => setShowChangelog(true)}
          className="text-xs"
        >
          <Book className="mr-1 h-3 w-3" />
          View Changelog
        </Button>
      </div>

      <ChangelogDialog open={showChangelog} onOpenChange={setShowChangelog} />
    </div>
  );
}
