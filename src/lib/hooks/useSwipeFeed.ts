import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, isRoomOfflineError, safeMediaUrl } from "@/lib/api/client";
import { useSiteStatusStore } from "@/lib/stores/siteStatus";
import { matchingBlockedTag } from "@/lib/tagBlocklist";
import { normalizeSwipeGender, SWIPE_SOURCES, type SwipeGenderId } from "./useSwipeFeedPrefs";
import type { MediaItem } from "@/lib/types";

/** How close to the end of the loaded list `loadMore` kicks in. */
export const SWIPE_LOAD_MORE_AHEAD = 5;
/** Cards mounted around the current index (current ±1). */
export const SWIPE_WINDOW_RADIUS = 1;
/** Consecutive dead resolutions tolerated before paging further. */
export const SWIPE_MAX_CONSECUTIVE_DEAD = 8;
/** Lookahead: resolve until this many playable items sit at/after current. */
export const SWIPE_LOOKAHEAD_PLAYABLE = 2;

export type ResolvedKind = "hls" | "embed" | "offline" | "unplayable" | "error";

/**
 * Result of resolving a MediaItem to something playable, mirroring the
 * cascade in `UrlPlayerDialog` / the `/live/$site/$slug` page:
 * direct HLS first, site embed iframe as fallback, friendly offline state
 * for private/offline rooms, and `unplayable` when neither works.
 *
 * Dead kinds (`offline` / `unplayable` / `error`) are auto-skipped by the
 * hook — they never render as poster cards while playable items exist.
 */
export interface ResolvedStream {
  kind: ResolvedKind;
  streamUrl?: string;
  audioUrl?: string;
  embedUrl?: string;
  streamError?: string;
}

/** Playable = has a surface the user can actually watch. */
export function isPlayableResolved(r: ResolvedStream | undefined): boolean {
  return r?.kind === "hls" || r?.kind === "embed";
}

/** Stable identity for feed items and like/resolve bookkeeping. */
export function swipeItemKey(item: Pick<MediaItem, "site_id" | "url" | "id">): string {
  const url = item.url?.trim();
  return url ? `${item.site_id}:${url}` : `${item.site_id}:${item.id}`;
}

/**
 * Round-robin interleave per-source lists: one item from each source in
 * turn, skipping exhausted sources. Pure + exported for tests.
 */
export function interleaveRoundRobin<T>(lists: readonly (readonly T[])[]): T[] {
  const out: T[] = [];
  const maxLen = lists.reduce((m, l) => Math.max(m, l.length), 0);
  for (let i = 0; i < maxLen; i++) {
    for (const list of lists) {
      const entry = list[i];
      if (entry !== undefined) out.push(entry);
    }
  }
  return out;
}

function isAllowed(
  item: MediaItem,
  excludeCategories: readonly string[],
  genders: readonly SwipeGenderId[] = [],
): boolean {
  if (matchingBlockedTag(item.tags, excludeCategories)) return false;
  if (genders.length > 0) {
    const bucket = normalizeSwipeGender(item.gender);
    if (!bucket || bucket === "any" || !genders.includes(bucket)) return false;
  }
  return true;
}

interface SourceState {
  sourceId: string;
  siteId: string;
  /** Next page to fetch (1-based). */
  nextPage: number;
  /** False once the source returned has_more=false or an empty page. */
  hasMore: boolean;
  /** Items served from this source (for "fewest served first" loadMore). */
  served: number;
  /** Raw items fetched so far from this source, in page order. */
  items: MediaItem[];
  /** Consecutive pages that added zero new items (paging exhaustion). */
  emptyStreak: number;
  /** True while a page fetch for this source is in flight. */
  fetching: boolean;
}

export interface UseSwipeFeedOptions {
  sources: string[];
  excludeCategories: string[];
  /** Selected gender buckets. Empty / omitted = no gender filter. */
  genders?: readonly SwipeGenderId[];
  /** Flip to false to suspend fetching (e.g. grid mode in Explore). */
  enabled?: boolean;
}

export interface UseSwipeFeedResult {
  items: MediaItem[];
  currentIndex: number;
  /** Mount window: current ±1 (≤3 cards). */
  windowItems: { item: MediaItem; index: number }[];
  loading: boolean;
  loadingMore: boolean;
  error: string;
  hasMore: boolean;
  failedSourceIds: string[];
  /** Resolved stream cache, keyed by {@link swipeItemKey}. */
  resolved: ReadonlyMap<string, ResolvedStream>;
  resolveItem: (item: MediaItem) => Promise<ResolvedStream>;
  /** Drop the cached resolution for an item so the next resolve refetches. */
  evictResolved: (item: MediaItem) => void;
  goNext: () => void;
  goPrev: () => void;
  goTo: (index: number) => void;
  reload: () => Promise<void>;
}

/**
 * Feed orchestration for the Explore swipe mode.
 *
 * Fetches `livestream` pages for each selected source, interleaves them
 * round-robin, applies the global exclude list, keeps a small mount
 * window around the current item, and auto-skips dead rooms: a lookahead
 * resolver walks forward until `SWIPE_LOOKAHEAD_PLAYABLE` playable items
 * sit at/after the current index, removing offline/private/unplayable
 * items from the list (bounded by `SWIPE_MAX_CONSECUTIVE_DEAD`, then it
 * pages further). Guards (copied from `useTrending`): monotonic request
 * id discards stale responses when sources/excludes change, and identical
 * in-flight browse calls are deduped so the offset-less refetch storm
 * cannot repeat.
 */
export function useSwipeFeed({
  sources,
  excludeCategories,
  genders = [],
  enabled = true,
}: UseSwipeFeedOptions): UseSwipeFeedResult {
  const sourcesKey = sources.join(",");
  const excludesKey = [...excludeCategories].sort().join(",");
  const gendersKey = [...genders].sort().join(",");

  const [items, setItems] = useState<MediaItem[]>([]);
  const [currentIndex, setCurrentIndex] = useState(0);
  const [loading, setLoading] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState("");
  const [hasMore, setHasMore] = useState(false);
  const [failedSourceIds, setFailedSourceIds] = useState<string[]>([]);
  const [resolved, setResolved] = useState<ReadonlyMap<string, ResolvedStream>>(() => new Map());

  const requestIdRef = useRef(0);
  const sourcesRef = useRef<SourceState[]>([]);
  const seenKeysRef = useRef<Set<string>>(new Set());
  const loadingMoreRef = useRef(false);
  const initialLoadDoneRef = useRef(false);
  const browseInFlightRef = useRef<Map<string, Promise<unknown>>>(new Map());
  const resolvingRef = useRef<Set<string>>(new Set());

  const resolvedRef = useRef<Map<string, ResolvedStream>>(new Map());
  useEffect(() => {
    resolvedRef.current = new Map(resolved);
  }, [resolved]);

  const itemsRef = useRef<MediaItem[]>([]);
  useEffect(() => {
    itemsRef.current = items;
  }, [items]);
  const currentIndexRef = useRef(0);
  useEffect(() => {
    currentIndexRef.current = currentIndex;
  }, [currentIndex]);

  /**
   * Keys auto-skipped as dead. Kept in state (derived filtering during
   * render) rather than splicing `items` in place: removals from the
   * async lookahead walk then never fight the index updater, and the
   * visible index is clamped declaratively below.
   */
  const [deadKeys, setDeadKeys] = useState<ReadonlySet<string>>(() => new Set());
  const deadKeysRef = useRef<Set<string>>(new Set());

  const visibleItems = useMemo(
    () => (deadKeys.size === 0 ? items : items.filter((i) => !deadKeys.has(swipeItemKey(i)))),
    [deadKeys, items],
  );

  // Clamp the visible index whenever items shrink under it (a dead
  // current card was skipped, or the raw list was replaced).
  useEffect(() => {
    if (currentIndex > Math.max(0, visibleItems.length - 1)) {
      // eslint-disable-next-line react-hooks/set-state-in-effect -- index clamp when the list shrinks
      setCurrentIndex(Math.max(0, visibleItems.length - 1));
    }
  }, [currentIndex, visibleItems.length]);

  /**
   * Mark one item dead so it disappears from the feed. Does not splice
   * `items`; `visibleItems` filters it out and the clamp effect above
   * keeps `currentIndex` valid. Idempotent — the lookahead walk can
   * safely re-mark an already-dead key.
   */
  const removeItemByKey = useCallback((key: string) => {
    if (deadKeysRef.current.has(key)) return;
    deadKeysRef.current.add(key);
    setDeadKeys(new Set(deadKeysRef.current));
  }, []);

  /** Resolve one item to a playable surface (cached). */
  const resolveItem = useCallback(async (item: MediaItem): Promise<ResolvedStream> => {
    const key = swipeItemKey(item);
    const cached = resolvedRef.current.get(key);
    if (cached) return cached;

    const store = (res: ResolvedStream): ResolvedStream => {
      resolvedRef.current.set(key, res);
      setResolved(new Map(resolvedRef.current));
      return res;
    };

    try {
      // Stripchat listings already carry a muxed `hlsPlaylist` — use it
      // directly instead of a resolve round-trip.
      const listingStream = item.site_id === "stripchat" ? safeMediaUrl(item.stream_url) : "";
      if (listingStream) return store({ kind: "hls", streamUrl: listingStream });

      if (item.is_live) {
        const live = await api.resolveLivestream(item.url);
        if (live.stream_url?.trim()) {
          return store({
            kind: "hls",
            streamUrl: live.stream_url.trim(),
            audioUrl: live.audio_url?.trim() ? live.audio_url.trim() : undefined,
            embedUrl: live.embed_url?.trim() ? live.embed_url.trim() : undefined,
            streamError: live.stream_error || undefined,
          });
        }
        if (live.stream_error && isRoomOfflineError(live.stream_error)) {
          return store({ kind: "offline", streamError: live.stream_error });
        }
        if (live.embed_url?.trim()) {
          return store({
            kind: "embed",
            embedUrl: live.embed_url.trim(),
            streamError: live.stream_error || undefined,
          });
        }
        return store({ kind: "unplayable", streamError: live.stream_error || undefined });
      }
      const anyListingStream = safeMediaUrl(item.stream_url);
      if (anyListingStream) return store({ kind: "hls", streamUrl: anyListingStream });
      const resolvedUrl = await api.resolveStreamUrl(item.url);
      if (resolvedUrl) return store({ kind: "hls", streamUrl: resolvedUrl });
      return store({ kind: "unplayable" });
    } catch (e) {
      const msg = e instanceof Error ? e.message : "Failed to resolve stream";
      return store({ kind: "error", streamError: msg });
    }
  }, []);

  // Keyed on the joined excludes string + gender (not array identities) so
  // a caller passing fresh literals each render cannot churn fetchPage →
  // loadInitial identities and retrigger the initial-load effect forever.
  const appendFiltered = useCallback(
    (source: SourceState, fresh: MediaItem[]): MediaItem[] => {
      const excludes = excludesKey ? excludesKey.split(",") : [];
      const survivors: MediaItem[] = [];
      for (const item of fresh) {
        const key = swipeItemKey(item);
        if (seenKeysRef.current.has(key)) continue;
        seenKeysRef.current.add(key);
        const selectedGenders = gendersKey ? (gendersKey.split(",") as SwipeGenderId[]) : [];
        if (!isAllowed(item, excludes, selectedGenders)) continue;
        source.items.push(item);
        survivors.push(item);
      }
      source.served += survivors.length;
      return survivors;
    },
    [excludesKey, gendersKey],
  );

  /** Browse with in-flight dedupe keyed by site/kind/slug/page. */
  const browseDeduped = useCallback(
    (siteId: string, page: number): Promise<Awaited<ReturnType<typeof api.browse>>> => {
      const key = `${siteId}:livestream::${page}`;
      const existing = browseInFlightRef.current.get(key);
      if (existing) return existing as Promise<Awaited<ReturnType<typeof api.browse>>>;
      const promise = api.browse(siteId, "livestream", "", page).finally(() => {
        browseInFlightRef.current.delete(key);
      });
      browseInFlightRef.current.set(key, promise);
      return promise;
    },
    [],
  );

  const fetchPage = useCallback(
    async (source: SourceState): Promise<{ added: MediaItem[]; failed: boolean }> => {
      // Per-source lock: concurrent loadMore/prefetch triggers must not
      // fan out into parallel page fetches for the same source.
      if (source.fetching) return { added: [], failed: false };
      source.fetching = true;
      try {
        const page = await browseDeduped(source.siteId, source.nextPage);
        source.nextPage += 1;
        const rawItems = page.items ?? [];
        if (!page.has_more || rawItems.length === 0) source.hasMore = false;
        useSiteStatusStore.getState().clearError(source.siteId);
        const added = appendFiltered(source, rawItems);
        // A page that adds nothing new twice in a row means the source is
        // repeating itself (stale cache / no offset support) — stop paging it.
        if (added.length === 0) {
          source.emptyStreak += 1;
          if (source.emptyStreak >= 2) source.hasMore = false;
        } else {
          source.emptyStreak = 0;
        }
        return { added, failed: false };
      } catch (e) {
        source.hasMore = false;
        const msg = e instanceof Error ? e.message : String(e ?? "Feed failed");
        useSiteStatusStore.getState().recordError(source.siteId, msg);
        return { added: [], failed: true };
      } finally {
        source.fetching = false;
      }
    },
    [appendFiltered, browseDeduped],
  );

  const loadInitial = useCallback(async () => {
    const selected = sourcesKey ? sourcesKey.split(",") : [];
    const defs = SWIPE_SOURCES.filter((s) => selected.includes(s.id));
    const requestId = ++requestIdRef.current;

    sourcesRef.current = defs.map((d) => ({
      sourceId: d.id,
      siteId: d.siteId,
      nextPage: 1,
      hasMore: true,
      served: 0,
      items: [],
      emptyStreak: 0,
      fetching: false,
    }));
    seenKeysRef.current = new Set();
    browseInFlightRef.current.clear();
    resolvingRef.current.clear();
    deadKeysRef.current = new Set();
    setDeadKeys(new Set());
    setCurrentIndex(0);
    setItems([]);
    setError("");
    setFailedSourceIds([]);
    setResolved(new Map());
    resolvedRef.current = new Map();
    initialLoadDoneRef.current = false;

    if (defs.length === 0) {
      setHasMore(false);
      setLoading(false);
      return;
    }

    setLoading(true);
    const states = sourcesRef.current;
    const results = await Promise.all(states.map((s) => fetchPage(s)));
    if (requestId !== requestIdRef.current) return;

    const failed = states.filter((_, i) => results[i]?.failed).map((s) => s.sourceId);
    setFailedSourceIds(failed);
    setItems(interleaveRoundRobin(states.map((s) => s.items)));
    setHasMore(states.some((s) => s.hasMore));
    setLoading(false);
    initialLoadDoneRef.current = true;

    if (failed.length === states.length) {
      setError("Could not load any live feed. Check cookies in Settings → Cookies.");
    }
  }, [fetchPage, sourcesKey]);

  const loadMore = useCallback(async () => {
    if (loadingMoreRef.current) return;
    const requestId = requestIdRef.current;
    loadingMoreRef.current = true;
    setLoadingMore(true);
    try {
      // Loop (bounded) while pages add nothing new: a duplicate/stale page
      // must not stall the feed — fetchPage's emptyStreak exhausts the
      // source after two empty pages, then we move to the next source.
      for (let attempt = 0; attempt < 4; attempt++) {
        if (requestId !== requestIdRef.current) return;
        const states = sourcesRef.current.filter((s) => s.hasMore && !s.fetching);
        if (states.length === 0) return;
        // Fewest-served first so sources stay balanced in the append order.
        states.sort((a, b) => a.served - b.served);
        const target = states[0];
        if (!target) return;

        const { added, failed } = await fetchPage(target);
        if (requestId !== requestIdRef.current) return;
        if (failed) {
          setFailedSourceIds((prev) =>
            prev.includes(target.sourceId) ? prev : [...prev, target.sourceId],
          );
        }
        if (added.length > 0) {
          setItems((prev) => {
            const seen = new Set(prev.map((i) => swipeItemKey(i)));
            const fresh = added.filter((i) => !seen.has(swipeItemKey(i)));
            return [...prev, ...fresh];
          });
          break;
        }
        // Nothing new from this source right now; loop to retry/next source
        // unless fetchPage just exhausted it — the filter above re-checks.
        if (!target.hasMore) continue;
      }
    } finally {
      setHasMore(sourcesRef.current.some((s) => s.hasMore));
      loadingMoreRef.current = false;
      setLoadingMore(false);
    }
  }, [fetchPage]);

  // (Re)load when the enabled flag, sources, or excludes change.
  useEffect(() => {
    if (!enabled) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- fetch-on-input-change pattern
    void loadInitial();
  }, [enabled, sourcesKey, excludesKey, gendersKey, loadInitial]);

  const goTo = useCallback(
    (index: number) => {
      const max = Math.max(0, visibleItems.length - 1);
      setCurrentIndex(Math.min(Math.max(0, index), max));
    },
    [visibleItems.length],
  );

  const goNext = useCallback(() => {
    setCurrentIndex((prev) => {
      const max = Math.max(0, visibleItems.length - 1);
      return Math.min(prev + 1, max);
    });
  }, [visibleItems.length]);

  const goPrev = useCallback(() => {
    setCurrentIndex((prev) => Math.max(0, prev - 1));
  }, []);

  // Prefetch more pages when approaching the end of what's loaded.
  // Guarded by loadingMoreRef (not just state) so rapid re-renders while a
  // fetch is in flight cannot stack duplicate page requests.
  useEffect(() => {
    if (!enabled || !initialLoadDoneRef.current) return;
    if (!hasMore || loadingMore || loadingMoreRef.current) return;
    if (visibleItems.length === 0) return;
    if (currentIndex >= visibleItems.length - SWIPE_LOAD_MORE_AHEAD) {
      void loadMore();
    }
  }, [enabled, currentIndex, visibleItems.length, hasMore, loadingMore, loadMore]);

  /**
   * Lookahead resolver: walk forward from the current index, resolving
   * items until `SWIPE_LOOKAHEAD_PLAYABLE` playable ones sit at/after
   * current (or the loaded list ends), auto-skipping dead rooms. When the
   * runway runs out, page further instead of rendering dead cards.
   */
  useEffect(() => {
    if (!enabled || !initialLoadDoneRef.current) return;
    const list = visibleItems;
    const start = Math.min(currentIndex, Math.max(0, list.length - 1));
    if (list.length === 0) return;

    let cancelled = false;
    void (async () => {
      let playableCount = 0;
      let deadStreak = 0;
      for (let i = start; i < list.length && playableCount < SWIPE_LOOKAHEAD_PLAYABLE; i++) {
        if (cancelled) return;
        const item = list[i];
        if (!item) break;
        const key = swipeItemKey(item);
        if (deadKeysRef.current.has(key)) continue;
        let res = resolvedRef.current.get(key);
        if (!res) {
          if (resolvingRef.current.has(key)) {
            // Already resolving elsewhere; count it optimistically and move on.
            playableCount += 1;
            continue;
          }
          resolvingRef.current.add(key);
          try {
            res = await resolveItem(item);
          } finally {
            resolvingRef.current.delete(key);
          }
          if (cancelled) return;
        }
        if (isPlayableResolved(res)) {
          playableCount += 1;
          deadStreak = 0;
        } else {
          deadStreak += 1;
          removeItemByKey(key);
          if (deadStreak >= SWIPE_MAX_CONSECUTIVE_DEAD) break;
        }
      }
      if (cancelled) return;
      // Ran out of playable runway — page further if possible.
      const visibleNow = itemsRef.current.filter(
        (i) => !deadKeysRef.current.has(swipeItemKey(i)),
      ).length;
      const remaining = visibleNow - currentIndexRef.current;
      if (
        (playableCount < SWIPE_LOOKAHEAD_PLAYABLE && remaining <= 1) ||
        deadStreak >= SWIPE_MAX_CONSECUTIVE_DEAD
      ) {
        if (hasMore && !loadingMoreRef.current) void loadMore();
      }
    })();

    return () => {
      cancelled = true;
    };
  }, [enabled, visibleItems, currentIndex, hasMore, loadMore, removeItemByKey, resolveItem]);

  const windowItems = useMemo(() => {
    const start = Math.max(0, currentIndex - SWIPE_WINDOW_RADIUS);
    const end = Math.min(visibleItems.length - 1, currentIndex + SWIPE_WINDOW_RADIUS);
    const out: { item: MediaItem; index: number }[] = [];
    for (let i = start; i <= end; i++) {
      const item = visibleItems[i];
      if (item) out.push({ item, index: i });
    }
    return out;
  }, [visibleItems, currentIndex]);

  const evictResolved = useCallback((item: MediaItem) => {
    const key = swipeItemKey(item);
    if (!resolvedRef.current.has(key)) return;
    const next = new Map(resolvedRef.current);
    next.delete(key);
    resolvedRef.current = next;
    setResolved(next);
  }, []);

  const reload = useCallback(async () => {
    await loadInitial();
  }, [loadInitial]);

  return {
    items: visibleItems,
    currentIndex,
    windowItems,
    loading,
    loadingMore,
    error,
    hasMore,
    failedSourceIds,
    resolved,
    resolveItem,
    evictResolved,
    goNext,
    goPrev,
    goTo,
    reload,
  };
}
