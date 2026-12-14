import { describe, expect, it } from "vitest";
import { continueWatchingScenes } from "./watch";
import type { Scene, WatchProgress } from "./types";

function scene(id: string): Scene {
  return { id, title: id, performers: [], tags: [] };
}

function row(partial: Partial<WatchProgress> & { scene_id: string }): WatchProgress {
  return {
    position_secs: 30,
    duration_secs: 100,
    watched: false,
    updated_at: "2026-10-01T00:00:00Z",
    ...partial,
  };
}

describe("continueWatchingScenes", () => {
  it("keeps started unfinished scenes newest first", () => {
    const scenes = [scene("old"), scene("new"), scene("done"), scene("zero")];
    const progress = [
      row({ scene_id: "old", updated_at: "2026-10-01T00:00:00Z" }),
      row({ scene_id: "new", updated_at: "2026-10-02T00:00:00Z" }),
      row({
        scene_id: "done",
        watched: true,
        position_secs: 90,
        updated_at: "2026-10-03T00:00:00Z",
      }),
      row({ scene_id: "zero", position_secs: 0, updated_at: "2026-10-04T00:00:00Z" }),
    ];
    expect(continueWatchingScenes(scenes, progress).map((s) => s.id)).toEqual(["new", "old"]);
  });

  it("drops missing scenes before applying the cap", () => {
    const scenes = [scene("a"), scene("b")];
    const progress = [
      row({ scene_id: "ghost", updated_at: "2026-10-05T00:00:00Z" }),
      row({ scene_id: "b", updated_at: "2026-10-02T00:00:00Z" }),
      row({ scene_id: "a", updated_at: "2026-10-03T00:00:00Z" }),
    ];
    expect(continueWatchingScenes(scenes, progress, 1).map((s) => s.id)).toEqual(["a"]);
  });
});
