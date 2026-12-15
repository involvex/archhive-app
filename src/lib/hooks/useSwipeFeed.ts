import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, isRoomOfflineError, safeMediaUrl } from "@/lib/api/client";
import { useSiteStatusStore } from "@/lib/stores/siteStatus";
import { matchingBlockedTag } from "@/lib/tagBlocklist";
import { SWIPE_SOURCES } from "./useSwipeFeedPrefs";
import type { MediaItem } from "@/lib/types";

/** How close to the end of the loaded list `loadMore` kicks in. */
export const SWIPE_LOAD_MORE_AHEAD = 5;
/** Cards mounted around the current index (current ±1). */
export const SWIPE_WINDOW_RADIUS = 1;

export type ResolvedKind = "hls" | "embed" | "offline" | "unplayable" | "error";

/**
 * Result of resolving a MediaItem to something playable, mirroring the
 * cascade in `UrlPlayerDialog` / the `/live/$site/$slug` page:
 * direct HLS first, site embed iframe as fallback, friendly offline state
 * for private/offline rooms, and `unplayable` when neither works
 * (the expected Stripchat outcome today — resolver exists, in-app
 * playback doesn't) so the card can degrade to poster + Open actions.
 */
export interface ResolvedStream {
  kind: ResolvedKind;
  streamUrl?: string;
  audioUrl?: string;
  embedUrl?: string;
  streamError?: string;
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

function isAllowed(item: MediaItem, excludeCategories: readonly string[]): boolean {
  return !matchingBlockedTag(item.tags, excludeCategories);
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
}

export interface UseSwipeFeedOptions {
  sources: string[];
  excludeCategories: string[];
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
 * window around the current item, and pre-resolves the *next* item's
 * stream (HLS/embed) so swipes mount instantly. Resolved results are
 * cached per item key; failures cache as `unplayable`/`error` rather
 * than retry-looping. Guards (copied from `useTrending`): monotonic
 * request id discards stale responses when sources/excludes change.
 */
export function useSwipeFeed({
  sources,
  excludeCategories,
  enabled = true,
}: UseSwipeFeedOptions): UseSwipeFeedResult {
  const sourcesKey = sources.join(",");
  const excludesKey = [...excludeCategories].sort().join(",");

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

  const resolvedRef = useRef<Map<string, ResolvedStream>>(new Map());
  useEffect(() => {
    resolvedRef.current = new Map(resolved);
  }, [resolved]);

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
      const listingStream = safeMediaUrl(item.stream_url);
      if (listingStream) return store({ kind: "hls", streamUrl: listingStream });
      const resolvedUrl = await api.resolveStreamUrl(item.url);
      if (resolvedUrl) return store({ kind: "hls", streamUrl: resolvedUrl });
      return store({ kind: "unplayable" });
    } catch (e) {
      const msg = e instanceof Error ? e.message : "Failed to resolve stream";
      return store({ kind: "error", streamError: msg });
    }
  }, []);

  const appendFiltered = useCallback(
    (source: SourceState, fresh: MediaItem[]): MediaItem[] => {
      const survivors: MediaItem[] = [];
      for (const item of fresh) {
        const key = swipeItemKey(item);
        if (seenKeysRef.current.has(key)) continue;
        seenKeysRef.current.add(key);
        if (!isAllowed(item, excludeCategories)) continue;
        source.items.push(item);
        survivors.push(item);
      }
      source.served += survivors.length;
      return survivors;
    },
    [excludeCategories],
  );

  const fetchPage = useCallback(
    async (source: SourceState): Promise<{ added: MediaItem[]; failed: boolean }> => {
      try {
        const page = await api.browse(source.siteId, "livestream", "", source.nextPage);
        source.nextPage += 1;
        const rawItems = page.items ?? [];
        if (!page.has_more || rawItems.length === 0) source.hasMore = false;
        useSiteStatusStore.getState().clearError(source.siteId);
        return { added: appendFiltered(source, rawItems), failed: false };
      } catch (e) {
        source.hasMore = false;
        const msg = e instanceof Error ? e.message : String(e ?? "Feed failed");
        useSiteStatusStore.getState().recordError(source.siteId, msg);
        return { added: [], failed: true };
      }
    },
    [appendFiltered],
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
    }));
    seenKeysRef.current = new Set();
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
    const states = sourcesRef.current.filter((s) => s.hasMore);
    if (states.length === 0) return;
    // Fewest-served first so sources stay balanced in the append order.
    states.sort((a, b) => a.served - b.served);
    const target = states[0];
    if (!target) return;

    const requestId = requestIdRef.current;
    loadingMoreRef.current = true;
    setLoadingMore(true);
    try {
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
      }
      setHasMore(sourcesRef.current.some((s) => s.hasMore));
    } finally {
      loadingMoreRef.current = false;
      setLoadingMore(false);
    }
  }, [fetchPage]);

  // (Re)load when the enabled flag, sources, or excludes change.
  useEffect(() => {
    if (!enabled) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- fetch-on-input-change pattern
    void loadInitial();
  }, [enabled, sourcesKey, excludesKey, loadInitial]);

  const goTo = useCallback(
    (index: number) => {
      const max = Math.max(0, items.length - 1);
      setCurrentIndex(Math.min(Math.max(0, index), max));
    },
    [items.length],
  );

  const goNext = useCallback(() => {
    setCurrentIndex((prev) => {
      const max = Math.max(0, items.length - 1);
      return Math.min(prev + 1, max);
    });
  }, [items.length]);

  const goPrev = useCallback(() => {
    setCurrentIndex((prev) => Math.max(0, prev - 1));
  }, []);

  // Prefetch more pages when approaching the end of what's loaded.
  useEffect(() => {
    if (!enabled || !initialLoadDoneRef.current) return;
    if (!hasMore || loadingMore) return;
    if (items.length === 0) return;
    if (currentIndex >= items.length - SWIPE_LOAD_MORE_AHEAD) {
      void loadMore();
    }
  }, [enabled, currentIndex, items.length, hasMore, loadingMore, loadMore]);

  // Pre-resolve current + next so the next swipe mounts instantly.
  useEffect(() => {
    if (!enabled) return;
    const current = items[currentIndex];
    const next = items[currentIndex + 1];
    if (current) void resolveItem(current);
    if (next) void resolveItem(next);
  }, [enabled, items, currentIndex, resolveItem]);

  const windowItems = useMemo(() => {
    const start = Math.max(0, currentIndex - SWIPE_WINDOW_RADIUS);
    const end = Math.min(items.length - 1, currentIndex + SWIPE_WINDOW_RADIUS);
    const out: { item: MediaItem; index: number }[] = [];
    for (let i = start; i <= end; i++) {
      const item = items[i];
      if (item) out.push({ item, index: i });
    }
    return out;
  }, [items, currentIndex]);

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
    items,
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
