import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { toast } from "react-hot-toast";
import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "@/lib/api/client";
import { sceneThumbUrl, isVideoScene } from "@/lib/mediaUrl";
import type { Collection, Scene, SceneFilter, SceneSort } from "@/lib/types";
import { CollectionPickerDialog } from "@/components/CollectionPickerDialog";
import { CUP_OPTIONS, HAIR_OPTIONS } from "@/lib/body-match/queries";
import { toWatchMap, watchFor, type WatchMap } from "@/lib/watch";
import { applySceneQueryAndSort, isDurationRangeInvalid } from "@/lib/sceneList";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import { SceneEditDialog } from "@/components/SceneEditDialog";
import { SceneDetailsDialog } from "@/components/SceneDetailsDialog";
import { IdentifyDialog } from "@/components/IdentifyDialog";
import { ScenePlayerDialog } from "@/components/ScenePlayerDialog";
import { SceneBulkEditBar } from "@/components/SceneBulkEditBar";
import { SceneContextMenu, type SceneContextMenuState } from "@/components/SceneContextMenu";
import { OptimizeScenesDialog } from "@/components/OptimizeScenesDialog";
import { SceneCard } from "@/components/SceneCard";
import { SkeletonGrid } from "@/components/SkeletonGrid";
import { ErrorState } from "@/components/ErrorState";
import { EmptyState } from "@/components/EmptyState";
import { usePullToRefresh } from "@/lib/hooks/usePullToRefresh";
import { useVaultStore } from "@/lib/stores/vault";
import { useSettingsStore } from "@/lib/stores/settings";
import { useIsLandscape, useMediaQuery } from "@/lib/hooks/useMediaQuery";
import { BottomSheet } from "@/components/ui/bottom-sheet";
import { vibrateTick } from "@/lib/haptics";
import { registerShortcut, unregisterShortcut } from "@/lib/shortcuts/registry";
import {
  CheckSquare,
  Database,
  Film,
  LayoutGrid,
  List,
  RefreshCw,
  SlidersHorizontal,
  X,
  Zap,
} from "lucide-react";

/** Tauri rejects with plain strings; Error objects carry `.message`. */
function errorText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

export const Route = createFileRoute("/library/scenes/")({
  validateSearch: (
    search: Record<string, unknown>,
  ): { performers?: string[]; tags?: string[]; q?: string; cup?: string; hair?: string } => {
    const parseArray = (key: string): string[] | undefined => {
      const v = search[key];
      if (Array.isArray(v)) return v.filter((x): x is string => typeof x === "string");
      if (typeof v === "string") return [v];
      return undefined;
    };
    const q = search.q;
    const cup = search.cup;
    const hair = search.hair;
    return {
      performers: parseArray("performers"),
      tags: parseArray("tags"),
      q: typeof q === "string" && q.trim() ? q : undefined,
      cup: typeof cup === "string" && cup.trim() ? cup : undefined,
      hair: typeof hair === "string" && hair.trim() ? hair : undefined,
    };
  },
  component: ScenesPage,
});

const LONG_PRESS_MS = 480;

function FilterPill({ label, onRemove }: { label: string; onRemove: () => void }) {
  return (
    <span className="inline-flex items-center gap-1 rounded-full border border-[var(--color-border)] bg-[var(--color-card)] px-2 py-0.5 text-xs">
      {label}
      <button
        type="button"
        onClick={onRemove}
        className="hover:text-red-400"
        aria-label="Remove filter"
      >
        <X className="h-3 w-3" />
      </button>
    </span>
  );
}

function BodyMatchCupHairInline({
  cup,
  hair,
  onCup,
  onHair,
}: {
  cup?: string;
  hair?: string;
  onCup: (v: string | undefined) => void;
  onHair: (v: string | undefined) => void;
}) {
  return (
    <span className="inline-flex items-center gap-1">
      <select
        className="h-7 rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-1 text-xs"
        value={cup ?? ""}
        onChange={(e) => onCup(e.target.value || undefined)}
        aria-label="Filter scenes by performer cup size"
      >
        <option value="">Cup: all</option>
        {CUP_OPTIONS.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
      <select
        className="h-7 rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-1 text-xs"
        value={hair ?? ""}
        onChange={(e) => onHair(e.target.value || undefined)}
        aria-label="Filter scenes by performer hair color"
      >
        <option value="">Hair: all</option>
        {HAIR_OPTIONS.filter((o) => o.value !== "any").map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    </span>
  );
}

function ScenesPage() {
  const navigate = useNavigate();
  const urlSearch = Route.useSearch();
  const [scenes, setScenes] = useState<Scene[]>([]);
  // `q` search param (e.g. from the mobile search sheet) seeds the filter box.
  const [query, setQuery] = useState(urlSearch.q ?? "");
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    if (urlSearch.q) setQuery(urlSearch.q);
  }, [urlSearch.q]);
  const [sort, setSort] = useState<SceneSort>("newest");
  const [filter, setFilter] = useState<SceneFilter>({});
  const [performerInput, setPerformerInput] = useState("");
  const [tagInput, setTagInput] = useState("");
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    setFilter((prev) => {
      const next = { ...prev };
      let changed = false;
      const urlPerf = urlSearch.performers ?? [];
      const prevPerf = prev.performer_names ?? [];
      if (urlPerf.length !== prevPerf.length || !urlPerf.every((n, i) => n === prevPerf[i])) {
        next.performer_names = urlPerf;
        setPerformerInput(urlPerf.join(", "));
        changed = true;
      }
      const urlTagsArr = urlSearch.tags ?? [];
      const prevTags = prev.tag_names ?? [];
      if (urlTagsArr.length !== prevTags.length || !urlTagsArr.every((n, i) => n === prevTags[i])) {
        next.tag_names = urlTagsArr;
        setTagInput(urlTagsArr.join(", "));
        changed = true;
      }
      if ((urlSearch.cup ?? undefined) !== (prev.performer_cup ?? undefined)) {
        next.performer_cup = urlSearch.cup ?? undefined;
        changed = true;
      }
      if ((urlSearch.hair ?? undefined) !== (prev.performer_hair ?? undefined)) {
        next.performer_hair = urlSearch.hair ?? undefined;
        changed = true;
      }
      return changed ? next : prev;
    });
  }, [urlSearch.performers, urlSearch.tags, urlSearch.cup, urlSearch.hair]);
  const [editScene, setEditScene] = useState<Scene | null>(null);
  const [detailsScene, setDetailsScene] = useState<Scene | null>(null);
  const [playerScene, setPlayerScene] = useState<Scene | null>(null);
  const [playerIndex, setPlayerIndex] = useState(0);
  const [contextMenu, setContextMenu] = useState<SceneContextMenuState | null>(null);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [selectionMode, setSelectionMode] = useState(false);
  const [bulkCollectionOpen, setBulkCollectionOpen] = useState(false);
  const [collections, setCollections] = useState<Collection[]>([]);
  const [deleteTarget, setDeleteTarget] = useState<Scene | null>(null);
  const [optimizeIds, setOptimizeIds] = useState<string[]>([]);
  const [deleting, setDeleting] = useState(false);
  const [viewMode, setViewMode] = useState<"grid" | "list">("grid");
  // Media vault: only offer "Move to vault" when the feature is enabled.
  const vaultEnabled = useSettingsStore((s) => s.settings.vault_enabled === true);
  // Landscape phones get an extra column — portrait stays at 3 so thumbs
  // stay tappable. (useIsLandscape gates on width so tablets are unaffected.)
  const isLandscape = useIsLandscape();
  // Portrait phones: 2 columns so thumbnails and titles stay readable.
  const gridCols = isLandscape
    ? "grid grid-cols-4 sm:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 gap-3"
    : "grid grid-cols-2 gap-2.5 sm:grid-cols-3 md:grid-cols-4 md:gap-3 lg:grid-cols-5 xl:grid-cols-6";
  const isPhone = useMediaQuery("(max-width: 767px)");
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [page, setPage] = useState(1);
  const [hasMore, setHasMore] = useState(true);
  const [loadingMore, setLoadingMore] = useState(false);
  const PAGE_SIZE = 30;
  const longPressTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const longPressTriggered = useRef(false);

  const hasFilter =
    filter.missing_thumb ||
    filter.missing_duration ||
    filter.hash_named ||
    filter.hide_watched ||
    filter.min_duration != null ||
    filter.max_duration != null ||
    filter.min_rating != null ||
    filter.min_file_size != null ||
    filter.performer_cup != null ||
    filter.performer_hair != null ||
    (filter.performer_names?.length ?? 0) > 0 ||
    (filter.tag_names?.length ?? 0) > 0 ||
    filter.max_content_rating != null;

  const [genThumbsLoading, setGenThumbsLoading] = useState(false);
  const [genThumbsResult, setGenThumbsResult] = useState("");
  // #26 watch-history map (scene id → progress). Must be declared before any
  // render-time reads (TDZ: using watchMap above this line crashes Library).
  const [watchMap, setWatchMap] = useState<WatchMap>(new Map());
  const missingThumbCount = scenes.filter((s) => !s.thumb).length;
  const watchedCount = scenes.filter((s) => watchMap.get(s.id)?.watched).length;

  // Q30: refs for the `W` toggle-watched shortcut action.
  const selectedIdsRef = useRef(selectedIds);
  const watchMapRef = useRef(watchMap);
  useEffect(() => {
    selectedIdsRef.current = selectedIds;
    watchMapRef.current = watchMap;
  }, [selectedIds, watchMap]);

  const refreshWatch = useCallback(() => {
    void api
      .listWatchProgress()
      .then((all) => setWatchMap(toWatchMap(all)))
      .catch(() => {});
  }, [setWatchMap]);

  // StashDB Identify banner count (best-effort; endpoints/keys may be missing).
  const [unenrichedTotal, setUnenrichedTotal] = useState<number | null>(null);
  const [hashesMissing, setHashesMissing] = useState(0);
  const [rehashLoading, setRehashLoading] = useState(false);
  const [identifyOpen, setIdentifyOpen] = useState(false);
  const refreshUnenriched = useCallback(() => {
    void api
      .listUnenrichedScenes(1)
      .then((r) => {
        setUnenrichedTotal(r.total);
        setHashesMissing(r.hashes_missing ?? 0);
      })
      .catch(() => setUnenrichedTotal(null));
  }, []);

  /** One-shot repair: compute MD5 + OSHASH for files hashed before the fix. */
  const rehashAllHashes = useCallback(() => {
    setRehashLoading(true);
    void api
      .rehashSceneHashes()
      .then(() => refreshUnenriched())
      .catch((e) => {
        console.error(e);
      })
      .finally(() => setRehashLoading(false));
  }, [refreshUnenriched]);

  const refresh = useCallback(() => {
    // Q8 guard: contradictory range can never match — keep current results
    // and let the inline hint explain instead of flashing an empty grid.
    if (isDurationRangeInvalid(filter.min_duration, filter.max_duration)) {
      setLoading(false);
      return;
    }
    setLoading(true);
    setError(null);
    setPage(1);
    setHasMore(true);
    const fetchPromise = hasFilter
      ? api.listScenesWithFilter(filter, PAGE_SIZE, 0)
      : api.listScenes(query || undefined, sort, PAGE_SIZE, 0);
    fetchPromise
      .then((result) => {
        setScenes(result);
        setHasMore(result.length >= PAGE_SIZE);
        return applySceneQueryAndSort(result, query, sort);
      })
      .then((sorted) => setScenes(sorted))
      .catch((e) => {
        console.error(e);
        setError(e instanceof Error ? e.message : "Failed to load scenes");
      })
      .finally(() => setLoading(false));
    refreshWatch();
    refreshUnenriched();
  }, [query, sort, filter, hasFilter, refreshWatch, refreshUnenriched]);

  const loadMore = useCallback(() => {
    if (loadingMore || !hasMore) return;
    setLoadingMore(true);
    const nextPage = page + 1;
    const offset = nextPage * PAGE_SIZE;
    const fetchPromise = hasFilter
      ? api.listScenesWithFilter(filter, PAGE_SIZE, offset)
      : api.listScenes(query || undefined, sort, PAGE_SIZE, offset);
    fetchPromise
      .then((result) => {
        setScenes((prev) => [...prev, ...result]);
        setHasMore(result.length >= PAGE_SIZE);
        setPage(nextPage);
      })
      .catch((e) => {
        console.error(e);
        setError(e instanceof Error ? e.message : "Failed to load more scenes");
      })
      .finally(() => setLoadingMore(false));
  }, [query, sort, filter, hasFilter, hasMore, page, loadingMore]);

  function watchState(id: string) {
    return watchFor(watchMap, id);
  }

  async function handleMarkWatched(scene: Scene, watched: boolean) {
    try {
      await api.markWatched([scene.id], watched);
      refreshWatch();
    } catch (e) {
      console.error(e);
    }
  }

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    refresh();
  }, [refresh]);

  useEffect(() => {
    return () => {
      if (longPressTimer.current) clearTimeout(longPressTimer.current);
    };
  }, []);

  // Q30: register `W` to toggle watched state for selected scenes (desktop only).
  useEffect(() => {
    registerShortcut({
      id: "scenes-toggle-watched",
      label: "Toggle watched (W)",
      keys: "w",
      category: "actions",
      action: () => {
        const ids = Array.from(selectedIdsRef.current);
        if (ids.length === 0) return;
        const allWatched = ids.every((id) => watchMapRef.current.get(id)?.watched);
        void api.markWatched(ids, !allWatched).then(() => {
          refreshWatch();
          setSelectedIds(new Set());
        });
      },
    });
    return () => unregisterShortcut("scenes-toggle-watched");
  }, [refreshWatch]);

  const handleRefresh = useCallback(async () => {
    refresh();
  }, [refresh]);

  const { containerRef, pullDistance, refreshing } = usePullToRefresh({
    onRefresh: handleRefresh,
    disabled: false,
  });

  function handleSaved(scene: Scene) {
    setScenes((prev) => prev.map((s) => (s.id === scene.id ? scene : s)));
    setPlayerScene((prev) => (prev?.id === scene.id ? scene : prev));
  }

  function handleDeleted(id: string) {
    setScenes((prev) => prev.filter((s) => s.id !== id));
    setPlayerScene((prev) => (prev?.id === id ? null : prev));
    setSelectedIds((prev) => {
      const next = new Set(prev);
      next.delete(id);
      return next;
    });
  }

  /** Media vault: unlock (biometric) if needed, then move the file away. */
  async function moveToVault(scene: Scene) {
    const vault = useVaultStore.getState();
    try {
      if (!vault.status?.unlocked) {
        const ok = await vault.unlock();
        if (!ok) {
          if (vault.error) toast.error(vault.error);
          return;
        }
      }
      const result = await api.vaultScene(scene.id);
      handleDeleted(scene.id);
      toast.success(`"${scene.title}" moved to the vault.`);
      if (result.warning) {
        toast(result.warning, { icon: "⚠️", duration: 6000 });
      }
      void useVaultStore.getState().refreshStatus();
    } catch (e) {
      toast.error(errorText(e));
    }
  }

  /**
   * Media vault, bulk path: unlock once, then move every selected scene.
   *
   * The backend already moves what it can and reports per-scene failures, so
   * a partial move is normal; we surface the count and keep the bar open only
   * when nothing at all moved.
   */
  async function moveSelectionToVault(): Promise<boolean> {
    const vault = useVaultStore.getState();
    try {
      if (!vault.status?.unlocked) {
        const ok = await vault.unlock();
        if (!ok) {
          if (vault.error) toast.error(vault.error);
          return false;
        }
      }
      const result = await api.vaultScenes([...selectedIdsRef.current]);
      const moved = result.scenes ?? [];
      for (const scene of moved) {
        handleDeleted(scene.id);
      }
      if (moved.length === 0) {
        toast.error("Nothing could be moved to the vault.");
        return false;
      }
      toast.success(
        moved.length === 1
          ? `"${moved[0].title}" moved to the vault.`
          : `${moved.length} scenes moved to the vault.`,
      );
      if (result.warning) {
        toast(result.warning, { icon: "⚠️", duration: 6000 });
      }
      void useVaultStore.getState().refreshStatus();
      return true;
    } catch (e) {
      toast.error(errorText(e));
      return false;
    }
  }

  function openMenuAt(scene: Scene, x: number, y: number) {
    const maxX = typeof window !== "undefined" ? window.innerWidth - 200 : x;
    const maxY = typeof window !== "undefined" ? window.innerHeight - 260 : y;
    setContextMenu({
      scene,
      x: Math.max(8, Math.min(x, maxX)),
      y: Math.max(8, Math.min(y, maxY)),
    });
  }

  function clearLongPress() {
    if (longPressTimer.current) {
      clearTimeout(longPressTimer.current);
      longPressTimer.current = null;
    }
  }

  function onCardPointerDown(e: React.PointerEvent, scene: Scene) {
    if (selectionMode || e.pointerType === "mouse") return;
    longPressTriggered.current = false;
    clearLongPress();
    const { clientX, clientY } = e;
    longPressTimer.current = setTimeout(() => {
      longPressTriggered.current = true;
      // Q39: haptic tick as the long-press context menu engages.
      vibrateTick(15);
      openMenuAt(scene, clientX, clientY);
    }, LONG_PRESS_MS);
  }

  function onCardPointerUp() {
    clearLongPress();
  }

  function toggleSelect(id: string) {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  function selectAll() {
    setSelectedIds(new Set(scenes.map((s) => s.id)));
  }

  async function renameFileToTitle(scene: Scene) {
    try {
      const updated = await api.updateScene(scene.id, {
        title: scene.title,
        rename_file: true,
      });
      handleSaved(updated);
      toast.success("File renamed");
    } catch (e) {
      console.error(e);
      toast.error(`Rename failed: ${errorText(e)}`);
    }
  }

  async function regenerateThumb(scene: Scene) {
    try {
      const updated = await api.probeSceneMetadata(scene.id);
      handleSaved(updated);
      toast.success(
        updated.thumb ? "Thumbnail regenerated" : "Probed, but no thumbnail was produced",
      );
    } catch (e) {
      console.error(e);
      toast.error(`Thumbnail failed: ${errorText(e)}`);
    }
  }

  async function generateAllMissingThumbs() {
    setGenThumbsLoading(true);
    setGenThumbsResult("");
    try {
      const result = await api.generateMissingThumbs();
      setGenThumbsResult(
        `Generated ${result.generated} thumbnail${result.generated === 1 ? "" : "s"}`,
      );
      refresh();
    } catch (e) {
      setGenThumbsResult(e instanceof Error ? e.message : "Generation failed");
    } finally {
      setGenThumbsLoading(false);
    }
  }

  function showTrashUndo(ids: string[]) {
    toast(
      (t) => (
        <span className="flex items-center gap-2">
          Moved {ids.length === 1 ? "to trash" : `${ids.length} scenes to trash`}
          <button
            type="button"
            className="font-medium underline"
            onClick={() => {
              toast.dismiss(t.id);
              void Promise.all(ids.map((id) => api.restoreScene(id))).then(() => refresh());
            }}
          >
            Undo
          </button>
        </span>
      ),
      { duration: 8000 },
    );
  }

  async function deleteSelection() {
    const ids = [...selectedIds];
    if (ids.length === 0) return;
    try {
      for (const id of ids) {
        await api.deleteScene(id, true);
        handleDeleted(id);
      }
      setSelectedIds(new Set());
      showTrashUndo(ids);
    } catch (e) {
      console.error(e);
    }
  }

  async function confirmDelete(deleteFiles: boolean) {
    if (!deleteTarget) return;
    setDeleting(true);
    try {
      const deletedId = deleteTarget.id;
      await api.deleteScene(deletedId, deleteFiles);
      handleDeleted(deletedId);
      setDeleteTarget(null);
      showTrashUndo([deletedId]);
    } catch (e) {
      console.error(e);
    } finally {
      setDeleting(false);
    }
  }

  const sortSelect = (
    <select
      className="h-10 rounded-md md:h-9 border border-[var(--color-border)] bg-[var(--color-background)] px-2 text-sm"
      value={sort}
      onChange={(e) => setSort(e.target.value as SceneSort)}
      aria-label="Sort scenes"
    >
      <option value="newest">Latest</option>
      <option value="downloaded">Recently Downloaded</option>
      <option value="name">Name</option>
    </select>
  );

  const filterPanel = (
    <div className="flex flex-wrap gap-1.5">
      {[
        { key: "all", label: "All" },
        { key: "missing_thumb", label: "Missing thumb" },
        { key: "missing_duration", label: "Missing duration" },
        { key: "short", label: "\u2264 15s" },
        { key: "hash_named", label: "Hash-named" },
        { key: "hide_watched", label: "Hide watched" },
        { key: "rating-3", label: "\u2605\u2605\u2605+" },
        { key: "rating-4", label: "\u2605\u2605\u2605\u2605+" },
        { key: "rating-5", label: "\u2605\u2605\u2605\u2605\u2605" },
        { key: "rating-sfw", label: "SFW" },
        { key: "rating-nsfw", label: "NSFW" },
        { key: "rating-explicit", label: "Explicit" },
      ].map(({ key, label }) => {
        const active =
          key === "all"
            ? !hasFilter
            : key === "short"
              ? filter.max_duration === 15
              : key === "rating-sfw" || key === "rating-nsfw" || key === "rating-explicit"
                ? filter.max_content_rating === key.slice(7)
                : key.startsWith("rating-")
                  ? filter.min_rating === Number(key.slice(7))
                  : !!filter[key as keyof SceneFilter];
        return (
          <button
            key={key}
            type="button"
            onClick={() => {
              if (key === "all") setFilter({});
              else if (key === "short")
                setFilter((f) => ({
                  ...f,
                  max_duration: f.max_duration === 15 ? undefined : 15,
                }));
              else if (key === "rating-3") {
                if (filter.min_rating === 3) setFilter((f) => ({ ...f, min_rating: undefined }));
                else setFilter((f) => ({ ...f, min_rating: 3 }));
              } else if (key === "rating-4") {
                if (filter.min_rating === 4) setFilter((f) => ({ ...f, min_rating: undefined }));
                else setFilter((f) => ({ ...f, min_rating: 4 }));
              } else if (key === "rating-5") {
                if (filter.min_rating === 5) setFilter((f) => ({ ...f, min_rating: undefined }));
                else setFilter((f) => ({ ...f, min_rating: 5 }));
              } else if (
                key === "rating-sfw" ||
                key === "rating-nsfw" ||
                key === "rating-explicit"
              ) {
                const rating = key.slice(7) as "sfw" | "nsfw" | "explicit";
                setFilter((f) => ({
                  ...f,
                  max_content_rating: f.max_content_rating === rating ? undefined : rating,
                }));
              } else {
                setFilter((f) => ({ ...f, [key]: !f[key as keyof SceneFilter] }));
              }
            }}
            className={`rounded-full px-3 py-1 text-xs font-medium transition ${
              active
                ? "bg-[var(--color-primary)] text-[var(--color-primary-foreground)]"
                : "bg-[var(--color-secondary)] text-[var(--color-secondary-foreground)] hover:bg-[var(--color-muted)]"
            }`}
          >
            {label}
          </button>
        );
      })}
      {scenes.length > 0 && (
        <span className="text-xs text-[var(--color-muted-foreground)] ml-1 whitespace-nowrap">
          {watchedCount} watched / {scenes.length} total
        </span>
      )}
      <div className="flex items-center gap-1 ml-2">
        <Input
          type="number"
          placeholder="Min s"
          value={filter.min_duration ?? ""}
          onChange={(e) => {
            const v = e.target.value ? Number(e.target.value) : undefined;
            setFilter((f) => ({ ...f, min_duration: v }));
          }}
          className="h-9 w-20 text-sm md:h-7 md:w-16 md:text-xs"
          aria-label="Minimum duration in seconds"
        />
        <span className="text-xs text-[var(--color-muted-foreground)]">–</span>
        <Input
          type="number"
          placeholder="Max s"
          value={filter.max_duration ?? ""}
          onChange={(e) => {
            const v = e.target.value ? Number(e.target.value) : undefined;
            setFilter((f) => ({ ...f, max_duration: v }));
          }}
          className="h-9 w-20 text-sm md:h-7 md:w-16 md:text-xs"
          aria-label="Maximum duration in seconds"
        />
      </div>
      <div className="flex items-center gap-1">
        <Input
          type="number"
          placeholder="Min MB"
          value={filter.min_file_size ? Math.round(filter.min_file_size / 1048576) : ""}
          onChange={(e) => {
            const mb = e.target.value ? Number(e.target.value) : 0;
            setFilter((f) => ({
              ...f,
              min_file_size: mb > 0 ? mb * 1048576 : undefined,
            }));
          }}
          className="h-9 w-24 text-sm md:h-7 md:text-xs"
          aria-label="Minimum file size in MB"
        />
      </div>
      {isDurationRangeInvalid(filter.min_duration, filter.max_duration) && (
        <p className="w-full text-xs text-amber-400" role="alert">
          Min duration can&apos;t exceed max duration — adjust the range to see results.
        </p>
      )}
    </div>
  );

  return (
    <div ref={containerRef} className="space-y-3 md:space-y-4">
      {pullDistance > 0 && (
        <div
          className="flex items-center justify-center transition-height overflow-hidden"
          style={{ height: pullDistance }}
        >
          <div
            className={`text-xs transition-opacity ${pullDistance > 60 ? "text-[var(--color-primary)]" : "text-[var(--color-muted-foreground)]"}`}
          >
            {refreshing
              ? "Refreshing..."
              : pullDistance > 60
                ? "Release to refresh"
                : "Pull to refresh"}
          </div>
        </div>
      )}

      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-lg font-bold md:text-2xl">Library — Scenes</h2>
        <div className="flex gap-2">
          <Button size="sm" variant="ghost" onClick={refresh} title="Refresh">
            <RefreshCw className="h-4 w-4" />
          </Button>
          {scenes.length > 0 && (
            <div className="flex rounded-md border border-[var(--color-border)] overflow-hidden">
              <button
                type="button"
                onClick={() => setViewMode("grid")}
                className={`p-1.5 transition-colors ${viewMode === "grid" ? "bg-[var(--color-muted)] text-[var(--color-foreground)]" : "text-[var(--color-muted-foreground)] hover:text-[var(--color-foreground)]"}`}
                aria-label="Grid view"
              >
                <LayoutGrid className="h-4 w-4" />
              </button>
              <button
                type="button"
                onClick={() => setViewMode("list")}
                className={`p-1.5 transition-colors ${viewMode === "list" ? "bg-[var(--color-muted)] text-[var(--color-foreground)]" : "text-[var(--color-muted-foreground)] hover:text-[var(--color-foreground)]"}`}
                aria-label="List view"
              >
                <List className="h-4 w-4" />
              </button>
            </div>
          )}
          <Button
            size="sm"
            variant={selectionMode ? "default" : "outline"}
            onClick={() => {
              setSelectionMode((v) => !v);
              setSelectedIds(new Set());
            }}
          >
            <CheckSquare className="h-4 w-4 md:hidden" />
            <span className={selectionMode ? "" : "hidden md:inline"}>
              {selectionMode ? "Done" : "Select multiple"}
            </span>
          </Button>
          {selectionMode && (
            <Button size="sm" variant="outline" onClick={selectAll}>
              Select all
            </Button>
          )}
        </div>
      </div>

      <SceneBulkEditBar
        selectedIds={[...selectedIds]}
        onClear={() => setSelectedIds(new Set())}
        onApplied={refresh}
        canVault={vaultEnabled}
        onMoveToVault={moveSelectionToVault}
        onAddToCollection={() => {
          void api
            .listCollections()
            .then(setCollections)
            .catch(() => setCollections([]))
            .finally(() => setBulkCollectionOpen(true));
        }}
        onOptimize={() => setOptimizeIds([...selectedIds])}
        onDelete={() => void deleteSelection()}
      />

      <div className="flex items-center gap-2">
        <Input
          placeholder="Search scenes..."
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          className="h-10 flex-1 md:h-9 md:max-w-md"
        />
        {isPhone ? (
          <Button
            variant={hasFilter ? "default" : "outline"}
            className="h-10 shrink-0"
            onClick={() => setFiltersOpen(true)}
          >
            <SlidersHorizontal className="h-4 w-4" />
            Filters
          </Button>
        ) : (
          sortSelect
        )}
      </div>
      {isPhone ? (
        <BottomSheet
          open={filtersOpen}
          onClose={() => setFiltersOpen(false)}
          title="Sort & filter"
          footer={
            <Button className="h-11 w-full" onClick={() => setFiltersOpen(false)}>
              Show {scenes.length} {scenes.length === 1 ? "scene" : "scenes"}
            </Button>
          }
        >
          <div className="space-y-4">
            <label className="flex flex-col gap-1 text-xs text-[var(--color-muted-foreground)]">
              Sort
              {sortSelect}
            </label>
            {filterPanel}
          </div>
        </BottomSheet>
      ) : (
        filterPanel
      )}
      {hasFilter && (
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-xs text-[var(--color-muted-foreground)]">Active filters:</span>
          {filter.missing_thumb && (
            <FilterPill
              label="Missing thumb"
              onRemove={() => setFilter((f) => ({ ...f, missing_thumb: false }))}
            />
          )}
          {filter.missing_duration && (
            <FilterPill
              label="Missing duration"
              onRemove={() => setFilter((f) => ({ ...f, missing_duration: false }))}
            />
          )}
          {filter.hash_named && (
            <FilterPill
              label="Hash-named"
              onRemove={() => setFilter((f) => ({ ...f, hash_named: false }))}
            />
          )}
          {filter.max_duration != null && (
            <FilterPill
              label={`≤ ${filter.max_duration}s`}
              onRemove={() => setFilter((f) => ({ ...f, max_duration: undefined }))}
            />
          )}
          {filter.min_duration != null && (
            <FilterPill
              label={`≥ ${filter.min_duration}s`}
              onRemove={() => setFilter((f) => ({ ...f, min_duration: undefined }))}
            />
          )}
          {(filter.performer_names?.length ?? 0) > 0 ? (
            filter.performer_names!.map((name) => (
              <FilterPill
                key={name}
                label={`Performer: ${name}`}
                onRemove={() => {
                  setFilter((f) => {
                    const names = (f.performer_names ?? []).filter((n) => n !== name);
                    return { ...f, performer_names: names.length > 0 ? names : undefined };
                  });
                  setPerformerInput(filter.performer_names!.filter((n) => n !== name).join(", "));
                  const remaining = filter.performer_names!.filter((n) => n !== name);
                  navigate({
                    to: "/library/scenes",
                    search: remaining.length > 0 ? { performers: remaining } : {},
                  });
                }}
              />
            ))
          ) : (
            <form
              onSubmit={(e) => {
                e.preventDefault();
                const v = performerInput.trim();
                if (v) {
                  const names = [...(filter.performer_names ?? []), v];
                  setFilter((f) => ({ ...f, performer_names: names }));
                  navigate({
                    to: "/library/scenes",
                    search: { performers: names },
                  });
                }
              }}
              className="flex items-center gap-1"
            >
              <Input
                placeholder="Filter performer…"
                value={performerInput}
                onChange={(e) => setPerformerInput(e.target.value)}
                className="h-7 w-36 text-xs"
              />
            </form>
          )}
          <BodyMatchCupHairInline
            cup={filter.performer_cup}
            hair={filter.performer_hair}
            onCup={(performer_cup) => setFilter((f) => ({ ...f, performer_cup }))}
            onHair={(performer_hair) => setFilter((f) => ({ ...f, performer_hair }))}
          />
          {filter.performer_cup != null && (
            <FilterPill
              label={`Cup: ${filter.performer_cup}`}
              onRemove={() => setFilter((f) => ({ ...f, performer_cup: undefined }))}
            />
          )}
          {filter.performer_hair != null && (
            <FilterPill
              label={`Hair: ${filter.performer_hair}`}
              onRemove={() => setFilter((f) => ({ ...f, performer_hair: undefined }))}
            />
          )}
          {(filter.tag_names?.length ?? 0) > 0 ? (
            filter.tag_names!.map((name) => (
              <FilterPill
                key={name}
                label={`Tag: ${name}`}
                onRemove={() => {
                  setFilter((f) => {
                    const names = (f.tag_names ?? []).filter((n) => n !== name);
                    return { ...f, tag_names: names.length > 0 ? names : undefined };
                  });
                  setTagInput(filter.tag_names!.filter((n) => n !== name).join(", "));
                  const remaining = filter.tag_names!.filter((n) => n !== name);
                  navigate({
                    to: "/library/scenes",
                    search: remaining.length > 0 ? { tags: remaining } : {},
                  });
                }}
              />
            ))
          ) : (
            <form
              onSubmit={(e) => {
                e.preventDefault();
                const v = tagInput.trim();
                if (v) {
                  const names = [...(filter.tag_names ?? []), v];
                  setFilter((f) => ({ ...f, tag_names: names }));
                  navigate({
                    to: "/library/scenes",
                    search: { tags: names },
                  });
                }
              }}
              className="flex items-center gap-1"
            >
              <Input
                placeholder="Filter tag…"
                value={tagInput}
                onChange={(e) => setTagInput(e.target.value)}
                className="h-7 w-36 text-xs"
              />
            </form>
          )}
          {filter.min_rating != null && (
            <FilterPill
              label={`\u2605 ${filter.min_rating}+`}
              onRemove={() => setFilter((f) => ({ ...f, min_rating: undefined }))}
            />
          )}
          {filter.min_file_size != null && (
            <FilterPill
              label={`\u2265 ${Math.round(filter.min_file_size / 1048576)}MB`}
              onRemove={() => setFilter((f) => ({ ...f, min_file_size: undefined }))}
            />
          )}
          <button
            type="button"
            onClick={() => {
              setFilter({});
              setPerformerInput("");
              setTagInput("");
              navigate({ to: "/library/scenes", search: {} });
            }}
            className="text-xs text-[var(--color-muted-foreground)] underline hover:text-[var(--color-foreground)]"
          >
            Clear all
          </button>
          <Button
            type="button"
            size="sm"
            variant="secondary"
            onClick={() => {
              // Navigate to collections page with pre-filled Smart collection form
              // We'll use URL params to pass the filter
              const filterJson = encodeURIComponent(JSON.stringify(filter));
              navigate({
                to: "/library/collections",
                search: { newSmartFilter: filterJson },
              });
            }}
            className="h-7"
          >
            <Zap className="h-3.5 w-3.5 mr-1" />
            Save as Smart Collection
          </Button>
        </div>
      )}
      {genThumbsResult && (
        <p className="rounded-md border border-green-400/30 bg-green-400/10 px-3 py-2 text-sm text-green-400">
          {genThumbsResult}
        </p>
      )}
      {missingThumbCount > 0 && (
        <div className="flex flex-wrap items-center gap-3 rounded-md border border-amber-400/30 bg-amber-400/10 px-3 py-2">
          <p className="text-sm text-amber-400">
            {missingThumbCount} scene{missingThumbCount === 1 ? "" : "s"} missing thumbnail
            {missingThumbCount === 1 ? "" : "s"}.
          </p>
          <Button
            size="sm"
            variant="outline"
            onClick={() => void generateAllMissingThumbs()}
            disabled={genThumbsLoading}
          >
            {genThumbsLoading ? "Generating…" : "Generate now"}
          </Button>
        </div>
      )}
      {hashesMissing > 0 && (
        <div className="flex flex-wrap items-center gap-3 rounded-md border border-amber-400/30 bg-amber-400/10 px-3 py-2">
          <p className="text-sm text-amber-300">
            {hashesMissing} scene{hashesMissing === 1 ? "" : "s"} need
            {hashesMissing === 1 ? "s" : ""} file hashes (MD5 + OSHASH) before StashDB matching can
            work.
          </p>
          <Button
            size="sm"
            variant="outline"
            onClick={() => void rehashAllHashes()}
            disabled={rehashLoading}
          >
            {rehashLoading ? "Computing…" : "Compute hashes"}
          </Button>
        </div>
      )}
      {unenrichedTotal !== null && unenrichedTotal > 0 && (
        <div className="flex flex-wrap items-center gap-3 rounded-md border border-sky-400/30 bg-sky-400/10 px-3 py-2">
          <p className="text-sm text-sky-300">
            {unenrichedTotal} scene{unenrichedTotal === 1 ? "" : "s"} can be identified from
            StashDB.
          </p>
          <Button size="sm" variant="outline" onClick={() => setIdentifyOpen(true)}>
            <Database className="mr-1 h-3.5 w-3.5" />
            Identify
          </Button>
        </div>
      )}
      {loading ? (
        <SkeletonGrid count={12} cols={3} />
      ) : error ? (
        <ErrorState message={error} onRetry={refresh} />
      ) : scenes.length === 0 ? (
        <EmptyState
          icon={<Film className="h-12 w-12" />}
          title="No scenes found"
          description="Try adjusting your search or filter criteria."
        />
      ) : viewMode === "grid" ? (
        <div className={gridCols}>
          {scenes.map((scene) => {
            const thumbSrc = sceneThumbUrl(scene);
            const isSelected = selectedIds.has(scene.id);
            const canPlay = isVideoScene(scene);
            return (
              <button
                key={scene.id}
                type="button"
                className="w-full text-left [appearance:button] bg-transparent border-0 p-0"
                onPointerDown={(e) => onCardPointerDown(e, scene)}
                onPointerUp={onCardPointerUp}
                onPointerCancel={onCardPointerUp}
                onPointerLeave={onCardPointerUp}
                onClick={() => {
                  if (!selectionMode) return;
                  toggleSelect(scene.id);
                }}
              >
                <SceneCard
                  item={scene}
                  thumbSrc={thumbSrc}
                  selected={isSelected}
                  selectionMode={selectionMode}
                  watch={watchState(scene.id)}
                  onEdit={setEditScene}
                  onContextMenu={(item, x, y) => openMenuAt(item as Scene, x, y)}
                  onClick={(item) => {
                    const s = item as Scene;
                    if (longPressTriggered.current) {
                      longPressTriggered.current = false;
                      return;
                    }
                    if (canPlay) {
                      const videoScenes = scenes.filter(isVideoScene);
                      const idx = videoScenes.findIndex((v) => v.id === s.id);
                      if (idx >= 0) setPlayerIndex(idx);
                      setPlayerScene(s);
                    } else {
                      setDetailsScene(s);
                    }
                  }}
                />
              </button>
            );
          })}
        </div>
      ) : (
        <div className="flex flex-col gap-2">
          {scenes.map((scene) => {
            const thumbSrc = sceneThumbUrl(scene);
            const isSelected = selectedIds.has(scene.id);
            const canPlay = isVideoScene(scene);
            return (
              <button
                key={scene.id}
                type="button"
                className="w-full text-left [appearance:button] bg-transparent border-0 p-0"
                onPointerDown={(e) => onCardPointerDown(e, scene)}
                onPointerUp={onCardPointerUp}
                onPointerCancel={onCardPointerUp}
                onPointerLeave={onCardPointerUp}
                onClick={() => {
                  if (!selectionMode) return;
                  toggleSelect(scene.id);
                }}
              >
                <SceneCard
                  item={scene}
                  thumbSrc={thumbSrc}
                  selected={isSelected}
                  selectionMode={selectionMode}
                  listView
                  watch={watchState(scene.id)}
                  onEdit={setEditScene}
                  onContextMenu={(item, x, y) => openMenuAt(item as Scene, x, y)}
                  onClick={(item) => {
                    const s = item as Scene;
                    if (longPressTriggered.current) {
                      longPressTriggered.current = false;
                      return;
                    }
                    if (canPlay) {
                      const videoScenes = scenes.filter(isVideoScene);
                      const idx = videoScenes.findIndex((v) => v.id === s.id);
                      if (idx >= 0) setPlayerIndex(idx);
                      setPlayerScene(s);
                    } else {
                      setDetailsScene(s);
                    }
                  }}
                />
              </button>
            );
          })}
        </div>
      )}

      {hasMore && !loading && (
        <div className="flex justify-center py-4">
          <Button variant="outline" onClick={loadMore} disabled={loadingMore}>
            {loadingMore ? "Loading…" : "Load more"}
          </Button>
        </div>
      )}

      <SceneEditDialog
        scene={editScene}
        open={editScene !== null}
        onClose={() => setEditScene(null)}
        onSaved={handleSaved}
        onDeleted={handleDeleted}
      />

      <SceneDetailsDialog
        scene={detailsScene}
        open={detailsScene !== null}
        onClose={() => setDetailsScene(null)}
      />

      <IdentifyDialog
        open={identifyOpen}
        onClose={() => setIdentifyOpen(false)}
        onDone={() => {
          refresh();
          refreshUnenriched();
        }}
      />

      <ScenePlayerDialog
        scene={playerScene}
        scenes={scenes.filter(isVideoScene)}
        currentIndex={playerIndex}
        open={playerScene !== null}
        onClose={() => {
          setPlayerScene(null);
          refreshWatch();
        }}
        onEdit={(s) => {
          setPlayerScene(null);
          setEditScene(s);
        }}
        onNavigate={(s, i) => {
          setPlayerScene(s);
          setPlayerIndex(i);
        }}
      />

      <SceneContextMenu
        menu={contextMenu}
        onClose={() => setContextMenu(null)}
        onEdit={(s) => setEditScene(s)}
        onDetails={(s) => setDetailsScene(s)}
        watched={contextMenu ? (watchMap.get(contextMenu.scene.id)?.watched ?? false) : false}
        onMarkWatched={(s, watched) => void handleMarkWatched(s, watched)}
        onPlay={(s) => {
          const videoScenes = scenes.filter(isVideoScene);
          const idx = videoScenes.findIndex((v) => v.id === s.id);
          if (idx >= 0) setPlayerIndex(idx);
          setPlayerScene(s);
        }}
        onOpenExplorer={(s) =>
          void api.openSceneInExplorer(s.id).catch((e) => toast.error(errorText(e)))
        }
        onOpenDefault={(s) =>
          void api
            .openSceneWithDefault(s.id)
            .catch((e) => toast.error(`Could not open: ${errorText(e)}`))
        }
        onSaveToGallery={(s) =>
          void api
            .saveSceneToGallery(s.id)
            .then((result) => toast.success(`Saved ${result.display_name}`))
            .catch((e) => toast.error(`Could not save: ${errorText(e)}`))
        }
        onRenameFile={(s) => void renameFileToTitle(s)}
        onRegenThumb={(s) => void regenerateThumb(s)}
        onOptimize={(s) => setOptimizeIds([s.id])}
        onDelete={(s) => setDeleteTarget(s)}
        onMoveToVault={vaultEnabled ? (s) => void moveToVault(s) : undefined}
      />

      <OptimizeScenesDialog
        sceneIds={optimizeIds}
        open={optimizeIds.length > 0}
        onClose={() => setOptimizeIds([])}
        onDone={() => {
          refresh();
          setSelectedIds(new Set());
        }}
      />

      {deleteTarget && (
        <div className="fixed inset-0 z-[100] flex items-center justify-center bg-black/60 p-4">
          <div
            role="dialog"
            aria-modal="true"
            className="w-full max-w-md rounded-lg border border-[var(--color-border)] bg-[var(--color-card)] p-4 shadow-xl"
          >
            <h3 className="text-lg font-semibold">Delete scene</h3>
            <p className="mt-2 text-sm text-[var(--color-muted-foreground)]">
              Remove "{deleteTarget.title}" from the library?
            </p>
            <div className="mt-4 flex flex-col gap-2 sm:flex-row sm:justify-end">
              <Button variant="outline" onClick={() => setDeleteTarget(null)} disabled={deleting}>
                Cancel
              </Button>
              <Button
                variant="outline"
                onClick={() => void confirmDelete(false)}
                disabled={deleting}
              >
                Remove from library
              </Button>
              <Button
                variant="destructive"
                onClick={() => void confirmDelete(true)}
                disabled={deleting}
              >
                Also delete file
              </Button>
            </div>
          </div>
        </div>
      )}

      <CollectionPickerDialog
        sceneIds={[...selectedIds]}
        open={bulkCollectionOpen}
        onClose={() => setBulkCollectionOpen(false)}
        collections={collections}
        onBulkAdded={(collectionId, count) => {
          toast.success(`Added ${count} scene(s) to collection`);
          setSelectedIds(new Set());
          setBulkCollectionOpen(false);
          void collectionId;
        }}
      />
    </div>
  );
}
