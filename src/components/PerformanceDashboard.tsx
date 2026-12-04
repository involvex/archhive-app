import { useCallback, useEffect, useState } from "react";
import { Link } from "@tanstack/react-router";
import { api } from "@/lib/api/client";
import {
  formatBytesShort,
  summarizeDownloads,
  summarizeDuplicates,
  summarizeStorage,
  type DownloadQueueCounts,
  type DuplicateSummary,
  type StorageSummary,
} from "@/lib/performanceDashboard";
import type { LibraryStats } from "@/lib/types";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";

export interface PerformanceDashboardProps {
  /** From diagnostics — avoids a second library walk for size/free space. */
  libraryStats: LibraryStats | null | undefined;
  /** True while diagnostics itself is still loading. */
  libraryStatsLoading?: boolean;
}

function StatGrid({ rows }: { rows: { label: string; value: string | number }[] }) {
  return (
    <div className="grid grid-cols-[120px_1fr] gap-1 text-sm">
      {rows.map((row) => (
        <div key={row.label} className="contents">
          <span className="text-[var(--color-muted-foreground)]">{row.label}</span>
          <span className="tabular-nums">{row.value}</span>
        </div>
      ))}
    </div>
  );
}

export function PerformanceDashboard({
  libraryStats,
  libraryStatsLoading = false,
}: PerformanceDashboardProps) {
  const [dupSummary, setDupSummary] = useState<DuplicateSummary | null>(null);
  const [queue, setQueue] = useState<DownloadQueueCounts | null>(null);
  const [storage, setStorage] = useState<StorageSummary | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const [groups, downloads, storageStats] = await Promise.all([
        api.findDuplicates(),
        api.listDownloads(),
        api.libraryStorageStats(),
      ]);
      setDupSummary(summarizeDuplicates(groups));
      setQueue(summarizeDownloads(downloads));
      setStorage(summarizeStorage(libraryStats, storageStats));
    } catch (e) {
      setError(e instanceof Error ? e.message : "Failed to load performance stats");
    } finally {
      setLoading(false);
    }
  }, [libraryStats]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // Keep storage library/free bytes in sync when diagnostics arrives after first load.
  useEffect(() => {
    setStorage((prev) =>
      prev
        ? {
            ...prev,
            library_bytes: libraryStats?.total_size_bytes ?? prev.library_bytes,
            free_bytes: libraryStats?.free_space_bytes ?? prev.free_bytes,
          }
        : prev,
    );
  }, [libraryStats]);

  const storageView = storage ?? summarizeStorage(libraryStats, null);

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-sm text-[var(--color-muted-foreground)]">
          Library, duplicates, download queue, and storage snapshot
        </p>
        <Button size="sm" variant="outline" onClick={() => void refresh()} disabled={loading}>
          {loading ? "Refreshing…" : "Refresh"}
        </Button>
      </div>
      {error && <p className="text-sm text-red-400">{error}</p>}

      <Card>
        <CardHeader>
          <CardTitle className="text-base">Library</CardTitle>
        </CardHeader>
        <CardContent>
          {libraryStatsLoading && !libraryStats ? (
            <p className="text-sm text-[var(--color-muted-foreground)]">Loading…</p>
          ) : libraryStats ? (
            <StatGrid
              rows={[
                { label: "Scenes", value: libraryStats.scene_count },
                { label: "Performers", value: libraryStats.performer_count },
                { label: "Tags", value: libraryStats.tag_count },
                { label: "Total size", value: formatBytesShort(libraryStats.total_size_bytes) },
                { label: "Free space", value: formatBytesShort(libraryStats.free_space_bytes) },
              ]}
            />
          ) : (
            <p className="text-sm text-[var(--color-muted-foreground)]">No library stats yet.</p>
          )}
        </CardContent>
      </Card>

      <Card>
        <CardHeader className="flex flex-row items-center justify-between space-y-0">
          <CardTitle className="text-base">Duplicates</CardTitle>
          <Link to="/duplicates" className="text-xs text-[var(--color-primary)] hover:underline">
            Open duplicates
          </Link>
        </CardHeader>
        <CardContent>
          {loading && !dupSummary ? (
            <p className="text-sm text-[var(--color-muted-foreground)]">Loading…</p>
          ) : dupSummary ? (
            <StatGrid
              rows={[
                { label: "Groups", value: dupSummary.groups },
                { label: "Scenes in groups", value: dupSummary.scenes },
                { label: "Extra scenes", value: dupSummary.extra_scenes },
                { label: "OSHash groups", value: dupSummary.oshash_groups },
                { label: "pHash groups", value: dupSummary.phash_groups },
              ]}
            />
          ) : (
            <p className="text-sm text-[var(--color-muted-foreground)]">—</p>
          )}
        </CardContent>
      </Card>

      <Card>
        <CardHeader className="flex flex-row items-center justify-between space-y-0">
          <CardTitle className="text-base">Download queue</CardTitle>
          <Link to="/downloads" className="text-xs text-[var(--color-primary)] hover:underline">
            Open downloads
          </Link>
        </CardHeader>
        <CardContent>
          {loading && !queue ? (
            <p className="text-sm text-[var(--color-muted-foreground)]">Loading…</p>
          ) : queue ? (
            <StatGrid
              rows={[
                { label: "Active", value: queue.active },
                { label: "Pending", value: queue.pending },
                { label: "Waiting (Wi-Fi)", value: queue.waiting_for_wifi },
                { label: "Paused", value: queue.paused },
                { label: "Failed", value: queue.failed },
                { label: "Completed", value: queue.completed },
                { label: "Total jobs", value: queue.total },
              ]}
            />
          ) : (
            <p className="text-sm text-[var(--color-muted-foreground)]">—</p>
          )}
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle className="text-base">Storage</CardTitle>
        </CardHeader>
        <CardContent className="space-y-2">
          {loading && !storage && !libraryStats ? (
            <p className="text-sm text-[var(--color-muted-foreground)]">Loading…</p>
          ) : (
            <div className="grid grid-cols-2 gap-2 text-sm sm:grid-cols-4">
              <div>
                <p className="text-xs text-[var(--color-muted-foreground)]">Library</p>
                <p className="font-medium tabular-nums">
                  {storageView.library_bytes != null
                    ? formatBytesShort(storageView.library_bytes)
                    : "—"}
                </p>
              </div>
              <div>
                <p className="text-xs text-[var(--color-muted-foreground)]">Free space</p>
                <p className="font-medium tabular-nums">
                  {storageView.free_bytes != null ? formatBytesShort(storageView.free_bytes) : "—"}
                </p>
              </div>
              <div>
                <p className="text-xs text-[var(--color-muted-foreground)]">Thumb cache</p>
                <p className="font-medium tabular-nums">
                  {loading && !storage
                    ? "…"
                    : `${formatBytesShort(storageView.thumb_bytes)} (${storageView.thumb_files})`}
                </p>
              </div>
              <div>
                <p className="text-xs text-[var(--color-muted-foreground)]">Reclaimable</p>
                <p className="font-medium tabular-nums">
                  {loading && !storage
                    ? "…"
                    : `${formatBytesShort(storageView.orphan_bytes)} (${storageView.orphan_count})`}
                </p>
              </div>
            </div>
          )}
          <p className="text-xs text-[var(--color-muted-foreground)]">
            Orphan cleanup stays on Settings → Library.
          </p>
        </CardContent>
      </Card>
    </div>
  );
}
