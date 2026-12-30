import { createFileRoute } from "@tanstack/react-router";
import { useCallback, useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { toast } from "react-hot-toast";
import {
  BatteryCharging,
  CloudOff,
  HardDrive,
  Pause,
  Play,
  Plus,
  RotateCcw,
  Trash2,
  X,
} from "lucide-react";
import { api } from "@/lib/api/client";
import type { DownloadJob } from "@/lib/types";
import { isDesktopTauri, isMobileDevice, isTauri } from "@/lib/tauri";
import { pollPendingShare } from "@/lib/share";
import { useShareStore } from "@/lib/stores/share";
import { DownloadProgressRow } from "@/components/DownloadProgress";
import { BulkImportPanel } from "@/components/BulkImportPanel";
import { DownloadGuardDialog } from "@/components/DownloadGuardDialog";
import { Button } from "@/components/ui/button";
import { BottomSheet } from "@/components/ui/bottom-sheet";
import { useMediaQuery } from "@/lib/hooks/useMediaQuery";
import { useDownloadNotifications } from "@/lib/hooks/useDownloadNotifications";
import { useLastFlushReceipts, useOfflineOutboxCount } from "@/hooks/useOfflineOutbox";
import { clearLastFlushReceipts, isOfflineQueuedError } from "@/lib/offlineOutbox";
import { useSettingsStore } from "@/lib/stores/settings";
import {
  checkDownloadGuards,
  formatBytes,
  STORAGE_WARN_BYTES,
  type GuardBlock,
} from "@/lib/downloads/guards";

export const Route = createFileRoute("/downloads/")({
  component: DownloadsPage,
});

function DownloadsPage() {
  const [jobs, setJobs] = useState<DownloadJob[]>([]);
  const isPhone = useMediaQuery("(max-width: 767px)");
  const [importOpen, setImportOpen] = useState(false);
  const [freeBytes, setFreeBytes] = useState<number | null>(null);
  const [guard, setGuard] = useState<GuardBlock>(null);
  const [pendingAction, setPendingAction] = useState<(() => void) | null>(null);
  const wifiOnly = useSettingsStore((s) => s.settings.download_on_wifi_only ?? true);
  const pendingShare = useShareStore((s) => s.pendingShare);
  const clearPendingShare = useShareStore((s) => s.clearPendingShare);
  const offlineCount = useOfflineOutboxCount();
  const flushReceipts = useLastFlushReceipts();
  const handlePrefillConsumed = useCallback(() => {
    clearPendingShare();
    toast.success("Shared link loaded into Bulk import");
  }, [clearPendingShare]);

  // Backup poll: if the user lands on Downloads before the AppShell poll fires
  // (cold start), pick the pending share up directly.
  useEffect(() => {
    if (!isTauri()) return;
    let cancelled = false;
    void pollPendingShare().then((text) => {
      if (cancelled || !text) return;
      useShareStore.getState().setPendingShare(text);
    });
    return () => {
      cancelled = true;
    };
  }, []);

  // In-app complete/failed toasts (desktop also gets system notifications;
  // mobile relies on these plus the foreground-service channel).
  useDownloadNotifications(toast);

  const refreshJobs = useCallback(() => {
    void api.listDownloads().then(setJobs).catch(console.error);
  }, []);

  // After an offline-outbox flush, refresh the desktop queue list.
  useEffect(() => {
    if (flushReceipts.some((r) => r.kind === "queued")) {
      refreshJobs();
    }
  }, [flushReceipts, refreshJobs]);

  const refreshStorage = useCallback(() => {
    void api
      .getLibraryStats()
      .then((s) => setFreeBytes(s.free_space_bytes))
      .catch(() => setFreeBytes(null));
  }, []);

  const failedIds = useMemo(
    () => jobs.filter((j) => j.status === "failed" || j.status === "cancelled").map((j) => j.id),
    [jobs],
  );

  const completedIds = useMemo(
    () =>
      jobs
        .filter(
          (j) => j.status === "completed" || j.status === "failed" || j.status === "cancelled",
        )
        .map((j) => j.id),
    [jobs],
  );

  const pausableIds = useMemo(
    () => jobs.filter((j) => j.status === "pending" || j.status === "active").map((j) => j.id),
    [jobs],
  );

  const resumableIds = useMemo(
    () =>
      jobs.filter((j) => j.status === "paused" || j.status === "waiting_for_wifi").map((j) => j.id),
    [jobs],
  );

  const pendingCount = useMemo(
    () => jobs.filter((j) => j.status === "pending" || j.status === "waiting_for_wifi").length,
    [jobs],
  );

  const isReorderable = useCallback(
    (status: DownloadJob["status"]) => status === "pending" || status === "waiting_for_wifi",
    [],
  );

  const [dragId, setDragId] = useState<string | null>(null);

  const persistQueueOrder = useCallback(
    async (next: DownloadJob[]) => {
      const ids = next.filter((j) => isReorderable(j.status)).map((j) => j.id);
      if (ids.length < 2) return;
      setJobs(next);
      try {
        await api.reorderDownloads(ids);
        refreshJobs();
      } catch (e) {
        console.error("reorder failed", e);
        toast.error(e instanceof Error ? e.message : "Failed to reorder queue");
        refreshJobs();
      }
    },
    [isReorderable, refreshJobs],
  );

  const onDragStart = useCallback((id: string) => setDragId(id), []);

  const onDragOver = useCallback(
    (e: React.DragEvent, overId: string) => {
      e.preventDefault();
      if (!dragId || dragId === overId) return;
      const from = jobs.findIndex((j) => j.id === dragId);
      const to = jobs.findIndex((j) => j.id === overId);
      if (from < 0 || to < 0) return;
      if (!isReorderable(jobs[from].status) || !isReorderable(jobs[to].status)) return;
      const next = [...jobs];
      const [moved] = next.splice(from, 1);
      next.splice(to, 0, moved);
      setJobs(next);
    },
    [dragId, isReorderable, jobs],
  );

  const onDragEnd = useCallback(() => {
    if (dragId) void persistQueueOrder(jobs);
    setDragId(null);
  }, [dragId, jobs, persistQueueOrder]);

  const moveQueued = useCallback(
    (id: string, delta: -1 | 1) => {
      const queued = jobs.filter((j) => isReorderable(j.status));
      const idx = queued.findIndex((j) => j.id === id);
      const swapIdx = idx + delta;
      if (idx < 0 || swapIdx < 0 || swapIdx >= queued.length) return;
      const nextQueued = [...queued];
      const tmp = nextQueued[idx];
      nextQueued[idx] = nextQueued[swapIdx];
      nextQueued[swapIdx] = tmp;
      // Rebuild full list: reorderable block stays at the front (matches list order).
      const rest = jobs.filter((j) => !isReorderable(j.status));
      void persistQueueOrder([...nextQueued, ...rest]);
    },
    [isReorderable, jobs, persistQueueOrder],
  );

  /** Run a bulk action behind the metered/storage guards. */
  const guarded = useCallback(
    (actionLabel: string, run: () => void) => {
      const block = checkDownloadGuards({ wifiOnly, freeBytes });
      if (!block) {
        run();
        return;
      }
      setPendingAction(() => run);
      setGuard(block);
      void actionLabel;
    },
    [wifiOnly, freeBytes],
  );

  const runBulk = useCallback(
    async (ids: string[], fn: (id: string) => Promise<void>) => {
      for (const id of ids) {
        try {
          await fn(id);
        } catch (e) {
          console.error("bulk action failed", id, e);
        }
      }
      refreshJobs();
    },
    [refreshJobs],
  );

  const retryFailed = useCallback(async () => {
    await runBulk(failedIds, (id) => api.retryDownload(id));
  }, [failedIds, runBulk]);

  /**
   * Recovery path for jobs that exhausted their automatic retries: queue the
   * failed URLs as fresh jobs instead of reusing the old (capped) job.
   */
  const requeueFailed = useCallback(() => {
    guarded("Queue failed URLs", () => {
      const urls = [
        ...new Set(
          jobs
            .filter((j) => j.status === "failed" || j.status === "cancelled")
            .map((j) => j.url)
            .filter((url) => !!url?.trim()),
        ),
      ];
      if (urls.length === 0) return;
      if (
        !window.confirm(
          `Queue ${urls.length} failed URL${urls.length === 1 ? "" : "s"} again as new download${urls.length === 1 ? "" : "s"}?\nThe old job(s) stay in the list.`,
        )
      ) {
        return;
      }
      void api
        .queueDownloads(urls)
        .then(({ jobs: queued, offlineQueued: parked }) => {
          if (queued.length > 0 && parked > 0) {
            toast.success(
              `Queued ${queued.length} · ${parked} parked offline until LAN reconnects`,
            );
          } else if (queued.length > 0) {
            toast.success(`Queued ${queued.length} new download${queued.length === 1 ? "" : "s"}`);
          } else if (parked > 0) {
            toast.success(`Queued offline (${parked}) — will send when LAN reconnects`);
          } else {
            toast.error("Could not re-queue failed URLs");
          }
          refreshJobs();
        })
        .catch((e) => {
          if (isOfflineQueuedError(e)) {
            toast.success(e.message);
            return;
          }
          console.error("re-queue failed", e);
          toast.error("Could not re-queue failed URLs");
        });
    });
  }, [guarded, jobs, refreshJobs]);

  const pauseAll = useCallback(async () => {
    await runBulk(pausableIds, (id) => api.pauseDownload(id));
    toast.success(`Paused ${pausableIds.length} download${pausableIds.length === 1 ? "" : "s"}`);
  }, [pausableIds, runBulk]);

  const resumeAll = useCallback(async () => {
    guarded("Resume anyway", () => {
      void runBulk(resumableIds, (id) => api.resumeDownload(id)).then(() =>
        toast.success(
          `Resumed ${resumableIds.length} download${resumableIds.length === 1 ? "" : "s"}`,
        ),
      );
    });
  }, [guarded, resumableIds, runBulk]);

  const clearCompleted = useCallback(async () => {
    if (
      !window.confirm(
        `Remove ${completedIds.length} completed/failed/cancelled download(s) from the queue?\nThis does not delete the downloaded files.`,
      )
    ) {
      return;
    }
    for (const id of completedIds) {
      try {
        await api.deleteDownload(id);
      } catch (e) {
        console.error("delete failed", id, e);
      }
    }
    refreshJobs();
  }, [completedIds, refreshJobs]);

  useEffect(() => {
    refreshJobs();
    refreshStorage();
    const unsubs: Array<() => void> = [];
    // Track download:progress for live job list updates. Toast deduplication
    // lives in useDownloadNotifications (session-scoped seenStatus); this
    // listener only updates jobs state. Desktop gets native toasts from Rust.
    void api
      .subscribeDownloadProgress((job) => {
        setJobs((prev) => {
          const idx = prev.findIndex((j) => j.id === job.id);
          if (idx === -1) return [job, ...prev];
          const next = [...prev];
          next[idx] = job;
          return next;
        });
      })
      .then((fn) => unsubs.push(fn));
    if (isDesktopTauri()) {
      void listen<string>("download:deleted", (e) => {
        const id = e.payload;
        setJobs((prev) => prev.filter((j) => j.id !== id));
      }).then((fn) => unsubs.push(fn));
    }
    const storageTimer = window.setInterval(refreshStorage, 30000);
    const jobsTimer = window.setInterval(refreshJobs, 15000);
    return () => {
      for (const fn of unsubs) fn();
      window.clearInterval(storageTimer);
      window.clearInterval(jobsTimer);
    };
  }, [refreshJobs, refreshStorage]);

  const lowSpace = freeBytes != null && freeBytes < STORAGE_WARN_BYTES;

  // Battery-optimization guidance (mobile only): Android kills background
  // downloads unless the app is exempted. Dismissible, remembered per device.
  const [battDismissed, setBattDismissed] = useState(
    () =>
      typeof localStorage !== "undefined" &&
      localStorage.getItem("archhive:batt-opt-dismissed") === "1",
  );
  const hasBackgroundWork = useMemo(
    () =>
      jobs.some(
        (j) => j.status === "active" || j.status === "pending" || j.status === "waiting_for_wifi",
      ),
    [jobs],
  );
  const showBattBanner = isMobileDevice() && !battDismissed && hasBackgroundWork;
  const dismissBattBanner = useCallback(() => {
    try {
      localStorage.setItem("archhive:batt-opt-dismissed", "1");
    } catch {
      /* private mode — banner just reappears next visit */
    }
    setBattDismissed(true);
  }, []);

  return (
    <div className="space-y-4">
      <div className="flex items-center gap-2">
        <h2 className="min-w-0 flex-1 text-lg font-bold md:text-2xl">
          Downloads
          {pendingCount > 0 && (
            <span className="ml-2 align-middle text-sm font-medium text-[var(--color-muted-foreground)]">
              {pendingCount} queued
            </span>
          )}
          {offlineCount > 0 && (
            <span className="ml-2 align-middle text-sm font-medium text-amber-300">
              {offlineCount} offline
            </span>
          )}
        </h2>
        {isPhone && (
          <Button size="sm" className="h-9 shrink-0" onClick={() => setImportOpen(true)}>
            <Plus className="h-4 w-4" />
            Add URLs
          </Button>
        )}
      </div>
      <div className="-mx-4 overflow-x-auto px-4 scrollbar-hide md:mx-0 md:px-0">
        <div className="flex w-max gap-2 md:w-auto md:flex-wrap">
          {pausableIds.length > 0 && (
            <Button variant="outline" size="sm" onClick={() => void pauseAll()}>
              <Pause className="mr-1.5 h-4 w-4" />
              Pause all ({pausableIds.length})
            </Button>
          )}
          {resumableIds.length > 0 && (
            <Button variant="outline" size="sm" onClick={() => void resumeAll()}>
              <Play className="mr-1.5 h-4 w-4" />
              Resume all ({resumableIds.length})
            </Button>
          )}
          {failedIds.length > 0 && (
            <Button variant="outline" size="sm" onClick={() => void retryFailed()}>
              <RotateCcw className="mr-1.5 h-4 w-4" />
              Retry failed ({failedIds.length})
            </Button>
          )}
          {failedIds.length > 0 && (
            <Button variant="outline" size="sm" onClick={requeueFailed}>
              <Plus className="mr-1.5 h-4 w-4" />
              Re-queue URLs ({failedIds.length})
            </Button>
          )}
          {completedIds.length > 0 && (
            <Button variant="outline" size="sm" onClick={() => void clearCompleted()}>
              <Trash2 className="mr-1.5 h-4 w-4" />
              Clear finished ({completedIds.length})
            </Button>
          )}
        </div>
      </div>
      {offlineCount > 0 && (
        <div className="flex items-start gap-2 rounded-md border border-amber-400/30 bg-amber-400/10 px-3 py-2 text-sm text-amber-200">
          <CloudOff className="mt-0.5 h-4 w-4 shrink-0" />
          <span className="min-w-0 flex-1">
            {offlineCount} URL{offlineCount === 1 ? "" : "s"} parked offline. They will send to the
            desktop queue automatically when Remote LAN reconnects.
          </span>
        </div>
      )}
      {flushReceipts.length > 0 && (
        <div className="flex items-start gap-2 rounded-md border border-sky-400/30 bg-sky-400/10 px-3 py-2 text-sm text-sky-100">
          <span className="min-w-0 flex-1 space-y-1">
            <span className="block font-medium">Last offline flush</span>
            <ul className="list-inside list-disc text-xs text-sky-100/90">
              {flushReceipts.slice(0, 8).map((r) => (
                <li key={`${r.kind}-${r.url}`} className="truncate" title={r.url}>
                  {r.kind === "queued" && "Sent"}
                  {r.kind === "conflict" && "Already queued"}
                  {r.kind === "failed" && "Failed"}
                  {": "}
                  {r.url}
                  {r.message ? ` — ${r.message}` : ""}
                </li>
              ))}
              {flushReceipts.length > 8 && <li>…and {flushReceipts.length - 8} more</li>}
            </ul>
          </span>
          <button
            type="button"
            onClick={() => clearLastFlushReceipts()}
            aria-label="Dismiss flush receipts"
            className="rounded p-1.5 hover:bg-white/10"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      )}
      {showBattBanner && (
        <div className="flex items-start gap-2 rounded-md border border-emerald-400/30 bg-emerald-400/10 px-3 py-2 text-sm text-emerald-300">
          <BatteryCharging className="mt-0.5 h-4 w-4 shrink-0" />
          <span className="min-w-0 flex-1">
            Keep background downloads alive: Android Settings → Apps → ArcHive → Battery →
            Unrestricted. Otherwise the OS may pause downloads when the screen is off.
          </span>
          <button
            type="button"
            onClick={dismissBattBanner}
            aria-label="Dismiss battery tip"
            className="rounded p-1.5 hover:bg-white/10"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      )}
      {lowSpace && freeBytes != null && (
        <div className="flex items-center gap-2 rounded-md border border-amber-400/30 bg-amber-400/10 px-3 py-2 text-sm text-amber-400">
          <HardDrive className="h-4 w-4 shrink-0" />
          <span>
            Low storage — {formatBytes(freeBytes)} free. New downloads may fail; clear completed
            items or free up device space.
          </span>
        </div>
      )}
      {isPhone ? (
        <BottomSheet
          open={importOpen || Boolean(pendingShare)}
          onClose={() => setImportOpen(false)}
          title="Add URLs"
        >
          <BulkImportPanel
            onQueued={() => {
              setImportOpen(false);
              void refreshJobs();
            }}
            prefill={pendingShare}
            onPrefillConsumed={() => {
              setImportOpen(true);
              handlePrefillConsumed();
            }}
          />
        </BottomSheet>
      ) : (
        <BulkImportPanel
          onQueued={refreshJobs}
          prefill={pendingShare}
          onPrefillConsumed={handlePrefillConsumed}
        />
      )}
      <div className="space-y-2">
        {pendingCount > 1 && (
          <p className="text-[11px] text-[var(--color-muted-foreground)]">
            Drag queued items (or use the arrows) to change what downloads next.
          </p>
        )}
        {jobs.map((job) => {
          const canReorder = isReorderable(job.status) && pendingCount > 1;
          return (
            <DownloadProgressRow
              key={job.id}
              job={job}
              canReorder={canReorder}
              dragging={dragId === job.id}
              onDragStart={onDragStart}
              onDragOver={onDragOver}
              onDragEnd={onDragEnd}
              onMoveUp={canReorder ? (id) => moveQueued(id, -1) : undefined}
              onMoveDown={canReorder ? (id) => moveQueued(id, 1) : undefined}
              onPause={(id) => void api.pauseDownload(id).then(refreshJobs)}
              onResume={(id) => void api.resumeDownload(id).then(refreshJobs)}
              onRetry={(id) => void api.retryDownload(id).then(refreshJobs)}
              onCancel={(id) => void api.cancelDownload(id).then(refreshJobs)}
              onDelete={(id) => void api.deleteDownload(id).then(refreshJobs)}
              onSetStartAfter={(id, startAfter) =>
                void api
                  .setDownloadStartAfter(id, startAfter)
                  .then(() => refreshJobs())
                  .catch((e) => {
                    console.error("set start-after failed", e);
                    toast.error(e instanceof Error ? e.message : "Failed to set start time");
                  })
              }
            />
          );
        })}
        {jobs.length === 0 && (
          <p className="text-sm text-[var(--color-muted-foreground)]">
            No downloads yet.{" "}
            {isPhone
              ? "Tap Download on any video, or Add URLs to paste links."
              : "Queue videos from Browse or paste links above."}
          </p>
        )}
        {isPhone && jobs.length > 0 && (
          <p className="pt-1 text-center text-[11px] text-[var(--color-muted-foreground)]">
            Swipe a download right to pause or resume, left to cancel.
          </p>
        )}
      </div>
      {guard && (
        <DownloadGuardDialog
          block={guard}
          actionLabel={guard.kind === "cellular" ? "Download anyway" : "Continue anyway"}
          onConfirm={() => {
            const run = pendingAction;
            setGuard(null);
            setPendingAction(null);
            run?.();
          }}
          onCancel={() => {
            setGuard(null);
            setPendingAction(null);
          }}
        />
      )}
    </div>
  );
}
