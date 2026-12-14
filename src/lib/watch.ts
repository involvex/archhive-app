import type { CardWatchState } from "@/components/SceneCard";
import type { Scene, WatchProgress } from "./types";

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

function progressTime(iso: string): number {
  const t = Date.parse(iso);
  return Number.isNaN(t) ? 0 : t;
}

/**
 * Scenes with playback started and not finished, newest `updated_at` first.
 * Finished rows stay off (`watched` latches at the playback threshold).
 * Rows whose scene is missing from `scenes` are dropped before the cap.
 */
export function continueWatchingScenes(
  scenes: Scene[],
  progress: WatchProgress[],
  limit = 12,
): Scene[] {
  const byId = new Map(scenes.map((scene) => [scene.id, scene]));
  const cap = limit > 0 ? limit : 0;
  return [...progress]
    .filter((row) => row.position_secs > 0 && !row.watched && byId.has(row.scene_id))
    .sort((a, b) => progressTime(b.updated_at) - progressTime(a.updated_at))
    .slice(0, cap)
    .flatMap((row) => {
      const scene = byId.get(row.scene_id);
      return scene ? [scene] : [];
    });
}
