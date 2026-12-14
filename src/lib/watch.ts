import type { CardWatchState } from "@/components/SceneCard";
import type { WatchProgress } from "./types";

/** Scene id → progress map, as returned by `api.listWatchProgress`. */
export type WatchMap = Map<string, WatchProgress>;

/** Shared #26 mapper: watch row → card overlay state (review: was duplicated). */
export function watchFor(watchMap: WatchMap, id: string): CardWatchState | null {
  const w = watchMap.get(id);
  if (!w) return null;
  return { position: w.position_secs, duration: w.duration_secs, watched: w.watched };
}

/** Build a WatchMap from a progress list. */
export function toWatchMap(all: WatchProgress[]): WatchMap {
  return new Map(all.map((w) => [w.scene_id, w]));
}

export const CONTINUE_WATCHING_MAX = 12;

function progressTime(iso: string): number {
  const t = Date.parse(iso);
  return Number.isNaN(t) ? 0 : t;
}

/**
 * R42: scenes with real resume progress — started (`position_secs > 0`) and
 * not finished (`watched === false`), newest `updated_at` first.
 * Cap before resolving scenes so callers only fetch what the rail shows.
 */
export function selectContinueWatching(
  all: WatchProgress[],
  max: number = CONTINUE_WATCHING_MAX,
): WatchProgress[] {
  return [...all]
    .filter((w) => !w.watched && w.position_secs > 0)
    .sort((a, b) => progressTime(b.updated_at) - progressTime(a.updated_at))
    .slice(0, Math.max(0, max));
}
