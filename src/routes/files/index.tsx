import { createFileRoute, Link } from "@tanstack/react-router";
import { useCallback, useEffect, useMemo, useState } from "react";
import { toast } from "react-hot-toast";
import { api } from "@/lib/api/client";
import { fileStreamUrl, isImageFilePath, isVideoFilePath } from "@/lib/mediaUrl";
import { formatBytesShort } from "@/lib/performanceDashboard";
import { HlsVideoPlayer } from "@/components/HlsVideoPlayer";
import type { FileEntry, OrphanSidecar } from "@/lib/types";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { ChevronRight, File, Folder, Film } from "lucide-react";

export const Route = createFileRoute("/files/")({
  component: FilesPage,
});

function formatBytes(bytes?: number): string {
  if (bytes == null) return "";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(1)} GB`;
}

function FilesPage() {
  const [currentPath, setCurrentPath] = useState("");
  const [entries, setEntries] = useState<FileEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [playing, setPlaying] = useState<FileEntry | null>(null);
  const [selectedSceneIds, setSelectedSceneIds] = useState<Set<string>>(new Set());
  const [applying, setApplying] = useState(false);

  const [orphans, setOrphans] = useState<OrphanSidecar[]>([]);
  const [orphanScanBusy, setOrphanScanBusy] = useState(false);
  const [selectedOrphans, setSelectedOrphans] = useState<Set<string>>(new Set());
  const [orphanDeleting, setOrphanDeleting] = useState(false);

  const refresh = useCallback(() => {
    setLoading(true);
    setError("");
    void api
      .listFiles(currentPath)
      .then((res) => setEntries(res.entries))
      .catch((e) => setError(e instanceof Error ? e.message : "Failed to list files"))
      .finally(() => setLoading(false));
  }, [currentPath]);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    refresh();
    setSelectedSceneIds(new Set());
  }, [refresh]);

  const crumbs = currentPath ? ["", ...currentPath.split("/").filter(Boolean)] : [""];

  const selectableEntries = useMemo(
    () => entries.filter((e) => !e.is_dir && e.scene_id && isVideoFilePath(e.name)),
    [entries],
  );

  function navigateToCrumb(index: number) {
    if (index === 0) {
      setCurrentPath("");
      setPlaying(null);
      return;
    }
    const parts = currentPath.split("/").filter(Boolean).slice(0, index);
    setCurrentPath(parts.join("/"));
    setPlaying(null);
  }

  function openEntry(entry: FileEntry) {
    if (entry.is_dir) {
      setCurrentPath(entry.path);
      setPlaying(null);
      return;
    }
    if (isVideoFilePath(entry.name)) {
      setPlaying(entry);
    }
  }

  function toggleScene(sceneId: string) {
    setSelectedSceneIds((prev) => {
      const next = new Set(prev);
      if (next.has(sceneId)) next.delete(sceneId);
      else next.add(sceneId);
      return next;
    });
  }

  async function applyNaming() {
    if (selectedSceneIds.size === 0 || applying) return;
    if (
      !window.confirm(
        `Apply the library naming template to ${selectedSceneIds.size} scene(s)? Files will be moved (with sidecars).`,
      )
    ) {
      return;
    }
    setApplying(true);
    try {
      const result = await api.applyNamingTemplate({
        scene_ids: [...selectedSceneIds],
      });
      if (result.failed === 0) {
        toast.success(`Moved ${result.succeeded}, skipped ${result.skipped}`);
      } else {
        toast.error(
          `Moved ${result.succeeded}, failed ${result.failed}${
            result.errors[0] ? `: ${result.errors[0]}` : ""
          }`,
        );
      }
      setSelectedSceneIds(new Set());
      refresh();
    } catch (e) {
      toast.error(e instanceof Error ? e.message : "Apply naming failed");
    } finally {
      setApplying(false);
    }
  }

  async function scanOrphans() {
    setOrphanScanBusy(true);
    try {
      const stats = await api.libraryStorageStats();
      setOrphans(stats.orphans);
      setSelectedOrphans(new Set());
      toast.success(
        stats.orphans.length === 0
          ? "No orphan sidecars found"
          : `Found ${stats.orphans.length} orphan sidecar(s)`,
      );
    } catch (e) {
      toast.error(e instanceof Error ? e.message : "Orphan scan failed");
    } finally {
      setOrphanScanBusy(false);
    }
  }

  function toggleOrphan(path: string) {
    setSelectedOrphans((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  }

  const orphanSelectedBytes = useMemo(
    () => orphans.filter((o) => selectedOrphans.has(o.path)).reduce((sum, o) => sum + o.size, 0),
    [orphans, selectedOrphans],
  );
  const orphanTotalBytes = useMemo(() => orphans.reduce((sum, o) => sum + o.size, 0), [orphans]);

  async function deleteSelectedOrphans() {
    if (selectedOrphans.size === 0 || orphanDeleting) return;
    if (
      !window.confirm(
        `Delete ${selectedOrphans.size} orphan sidecar(s) (${formatBytesShort(orphanSelectedBytes)})?`,
      )
    ) {
      return;
    }
    setOrphanDeleting(true);
    let ok = 0;
    let fail = 0;
    try {
      for (const path of selectedOrphans) {
        try {
          await api.deleteOrphanSidecar(path);
          ok += 1;
        } catch {
          fail += 1;
        }
      }
      if (fail === 0) toast.success(`Deleted ${ok} orphan(s)`);
      else toast.error(`Deleted ${ok}, failed ${fail}`);
      await scanOrphans();
    } finally {
      setOrphanDeleting(false);
    }
  }

  const playUrl = playing ? fileStreamUrl(playing.path) : undefined;

  return (
    <div className="space-y-4">
      <div>
        <h2 className="text-2xl font-bold">Files</h2>
        <p className="text-sm text-[var(--color-muted-foreground)]">
          Browse your library folder on the desktop host (like a local network file server).
        </p>
      </div>

      <nav className="flex flex-wrap items-center gap-1 text-sm text-[var(--color-muted-foreground)]">
        {crumbs.map((_, index) => {
          const label = index === 0 ? "Library" : crumbs[index];
          return (
            <span key={index} className="flex items-center gap-1">
              {index > 0 && <ChevronRight className="h-3 w-3" />}
              <button
                type="button"
                className="hover:text-[var(--color-foreground)] hover:underline"
                onClick={() => navigateToCrumb(index)}
              >
                {label}
              </button>
            </span>
          );
        })}
      </nav>

      {selectedSceneIds.size > 0 && (
        <div className="flex flex-wrap items-center gap-2 rounded-lg border border-[var(--color-border)] bg-[var(--color-card)] p-3">
          <p className="text-sm font-medium">{selectedSceneIds.size} scene(s) selected</p>
          <div className="flex-1" />
          <Button
            size="sm"
            variant="outline"
            onClick={() => setSelectedSceneIds(new Set())}
            disabled={applying}
          >
            Clear
          </Button>
          <Button size="sm" onClick={() => void applyNaming()} disabled={applying}>
            {applying ? "Applying…" : "Apply naming template"}
          </Button>
        </div>
      )}

      {playUrl && playing && (
        <Card>
          <CardContent className="space-y-2 p-4">
            <p className="text-sm font-medium">{playing.name}</p>
            <HlsVideoPlayer
              key={playUrl}
              src={playUrl}
              controls
              playsInline
              className="aspect-video w-full max-h-[50vh] rounded-md bg-black"
            />
            <Button size="sm" variant="outline" onClick={() => setPlaying(null)}>
              Close player
            </Button>
          </CardContent>
        </Card>
      )}

      {error && <p className="text-sm text-red-500">{error}</p>}
      {loading && <p className="text-sm text-[var(--color-muted-foreground)]">Loading…</p>}

      {!loading && !error && (
        <ul className="divide-y divide-[var(--color-border)] rounded-md border border-[var(--color-border)]">
          {entries.map((entry) => {
            const stream = !entry.is_dir ? fileStreamUrl(entry.path) : undefined;
            const canSelect = Boolean(
              entry.scene_id && !entry.is_dir && isVideoFilePath(entry.name),
            );
            return (
              <li key={entry.path} className="flex items-stretch gap-1">
                {canSelect && entry.scene_id && (
                  <label className="flex items-center px-2">
                    <input
                      type="checkbox"
                      checked={selectedSceneIds.has(entry.scene_id)}
                      onChange={() => toggleScene(entry.scene_id!)}
                      aria-label={`Select ${entry.name}`}
                    />
                  </label>
                )}
                <button
                  type="button"
                  className="flex min-w-0 flex-1 items-center gap-3 px-3 py-2 text-left text-sm hover:bg-[var(--color-muted)]"
                  onClick={() => openEntry(entry)}
                >
                  {entry.is_dir ? (
                    <Folder className="h-4 w-4 shrink-0 text-[var(--color-primary)]" />
                  ) : isVideoFilePath(entry.name) ? (
                    <Film className="h-4 w-4 shrink-0" />
                  ) : (
                    <File className="h-4 w-4 shrink-0" />
                  )}
                  <span className="min-w-0 flex-1 truncate">{entry.name}</span>
                  {!entry.is_dir && entry.size != null && (
                    <span className="shrink-0 text-xs text-[var(--color-muted-foreground)]">
                      {formatBytes(entry.size)}
                    </span>
                  )}
                </button>
                {stream && isImageFilePath(entry.name) && (
                  <div className="px-3 pb-2">
                    <img
                      src={stream}
                      alt={entry.name}
                      className="max-h-32 rounded object-contain"
                      loading="lazy"
                    />
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}

      {entries.length === 0 && !loading && !error && (
        <p className="text-sm text-[var(--color-muted-foreground)]">This folder is empty.</p>
      )}

      {selectableEntries.length > 0 && selectedSceneIds.size === 0 && (
        <p className="text-xs text-[var(--color-muted-foreground)]">
          Select library videos with the checkboxes to apply the naming template (move + sidecars).
        </p>
      )}

      <section className="space-y-3 rounded-lg border border-[var(--color-border)] bg-[var(--color-card)] p-4">
        <div className="flex flex-wrap items-center gap-2">
          <h3 className="text-base font-semibold">Orphan sidecars</h3>
          <div className="flex-1" />
          <Button
            size="sm"
            variant="outline"
            onClick={() => void scanOrphans()}
            disabled={orphanScanBusy}
          >
            {orphanScanBusy ? "Scanning…" : orphans.length ? "Refresh" : "Scan"}
          </Button>
          {orphans.length > 0 && (
            <>
              <Button
                size="sm"
                variant="outline"
                onClick={() =>
                  setSelectedOrphans(
                    selectedOrphans.size === orphans.length
                      ? new Set()
                      : new Set(orphans.map((o) => o.path)),
                  )
                }
              >
                {selectedOrphans.size === orphans.length ? "Clear all" : "Select all"}
              </Button>
              <Button
                size="sm"
                variant="destructive"
                onClick={() => void deleteSelectedOrphans()}
                disabled={selectedOrphans.size === 0 || orphanDeleting}
              >
                {orphanDeleting
                  ? "Deleting…"
                  : `Delete selected (${formatBytesShort(orphanSelectedBytes)})`}
              </Button>
            </>
          )}
        </div>
        <p className="text-xs text-[var(--color-muted-foreground)]">
          Thumb / LQ / storyboard jpg files with no matching scene. Reclaimable:{" "}
          {formatBytesShort(orphanTotalBytes)}
          {orphans.length ? ` across ${orphans.length} file(s)` : ""}.
        </p>
        {orphans.length > 0 && (
          <ul className="max-h-64 divide-y divide-[var(--color-border)] overflow-y-auto rounded-md border border-[var(--color-border)]">
            {orphans.slice(0, 200).map((o) => (
              <li key={o.path} className="flex items-center gap-2 px-3 py-2 text-sm">
                <input
                  type="checkbox"
                  checked={selectedOrphans.has(o.path)}
                  onChange={() => toggleOrphan(o.path)}
                  aria-label={`Select orphan ${o.path}`}
                />
                <span className="min-w-0 flex-1 truncate font-mono text-xs">{o.path}</span>
                <span className="shrink-0 text-xs text-[var(--color-muted-foreground)]">
                  {formatBytesShort(o.size)}
                </span>
              </li>
            ))}
          </ul>
        )}
      </section>

      <p className="text-xs text-[var(--color-muted-foreground)]">
        On your phone browser, open{" "}
        <Link to="/files" className="text-[var(--color-primary)] hover:underline">
          /files
        </Link>{" "}
        on the same LAN host (port 8787).
      </p>
    </div>
  );
}
