import type {
  DownloadJob,
  DownloadStatus,
  DuplicateGroup,
  LibraryStats,
  LibraryStorageStats,
} from "@/lib/types";

export function formatBytesShort(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(1)} GB`;
}

export interface DuplicateSummary {
  groups: number;
  scenes: number;
  /** Scenes beyond the first in each group (likely reclaimable). */
  extra_scenes: number;
  oshash_groups: number;
  phash_groups: number;
}

export function summarizeDuplicates(groups: DuplicateGroup[]): DuplicateSummary {
  let scenes = 0;
  let extra = 0;
  let oshash = 0;
  let phash = 0;
  for (const g of groups) {
    const n = g.scenes.length;
    scenes += n;
    if (n > 1) extra += n - 1;
    const kind = g.match_type.toLowerCase();
    if (kind.includes("phash")) phash += 1;
    else if (kind.includes("oshash") || kind.includes("os_hash")) oshash += 1;
  }
  return {
    groups: groups.length,
    scenes,
    extra_scenes: extra,
    oshash_groups: oshash,
    phash_groups: phash,
  };
}

export type DownloadQueueCounts = Record<DownloadStatus, number> & { total: number };

const EMPTY_COUNTS: DownloadQueueCounts = {
  pending: 0,
  active: 0,
  paused: 0,
  waiting_for_wifi: 0,
  completed: 0,
  failed: 0,
  cancelled: 0,
  total: 0,
};

export function summarizeDownloads(jobs: DownloadJob[]): DownloadQueueCounts {
  const counts: DownloadQueueCounts = { ...EMPTY_COUNTS };
  for (const job of jobs) {
    counts.total += 1;
    if (job.status in counts) {
      counts[job.status] += 1;
    }
  }
  return counts;
}

export interface StorageSummary {
  library_bytes: number | null;
  free_bytes: number | null;
  thumb_bytes: number;
  thumb_files: number;
  orphan_bytes: number;
  orphan_count: number;
}

export function summarizeStorage(
  library: LibraryStats | null | undefined,
  storage: LibraryStorageStats | null | undefined,
): StorageSummary {
  const orphans = storage?.orphans ?? [];
  return {
    library_bytes: library?.total_size_bytes ?? null,
    free_bytes: library?.free_space_bytes ?? null,
    thumb_bytes: storage?.thumb_cache.total_bytes ?? 0,
    thumb_files: storage?.thumb_cache.file_count ?? 0,
    orphan_bytes: orphans.reduce((sum, o) => sum + o.size, 0),
    orphan_count: orphans.length,
  };
}
