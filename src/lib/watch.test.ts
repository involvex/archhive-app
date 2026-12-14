import { describe, expect, it } from "vitest";
import { selectContinueWatching, toWatchMap, watchFor } from "./watch";
import type { WatchProgress } from "./types";

function row(partial: Partial<WatchProgress> & { scene_id: string }): WatchProgress {
  return {
    position_secs: 0,
    duration_secs: 100,
    watched: false,
    updated_at: "2026-10-01T00:00:00Z",
    ...partial,
  };
}

describe("selectContinueWatching", () => {
  it("keeps started, unfinished rows newest-first and caps", () => {
    const all = [
      row({ scene_id: "old", position_secs: 20, updated_at: "2026-10-01T00:00:00Z" }),
      row({ scene_id: "new", position_secs: 40, updated_at: "2026-10-03T00:00:00Z" }),
      row({ scene_id: "mid", position_secs: 10, updated_at: "2026-10-02T00:00:00Z" }),
      row({
        scene_id: "done",
        position_secs: 95,
        watched: true,
        updated_at: "2026-10-04T00:00:00Z",
      }),
      row({ scene_id: "zero", position_secs: 0, updated_at: "2026-10-05T00:00:00Z" }),
    ];
    expect(selectContinueWatching(all, 2).map((w) => w.scene_id)).toEqual(["new", "mid"]);
  });

  it("returns empty when nothing is resumable", () => {
    expect(
      selectContinueWatching([
        row({ scene_id: "a", position_secs: 0 }),
        row({ scene_id: "b", position_secs: 50, watched: true }),
      ]),
    ).toEqual([]);
  });

  it("defaults to a max of 12", () => {
    const all = Array.from({ length: 15 }, (_, i) =>
      row({
        scene_id: `s${i}`,
        position_secs: 5,
        updated_at: `2026-10-${String(i + 1).padStart(2, "0")}T00:00:00Z`,
      }),
    );
    expect(selectContinueWatching(all)).toHaveLength(12);
    expect(selectContinueWatching(all)[0]?.scene_id).toBe("s14");
  });

  it("treats unparseable updated_at as oldest", () => {
    const all = [
      row({ scene_id: "bad", position_secs: 10, updated_at: "not-a-date" }),
      row({ scene_id: "good", position_secs: 10, updated_at: "2026-10-02T00:00:00Z" }),
    ];
    expect(selectContinueWatching(all).map((w) => w.scene_id)).toEqual(["good", "bad"]);
  });
});

describe("watch helpers", () => {
  it("maps progress into card overlay state", () => {
    const map = toWatchMap([row({ scene_id: "a", position_secs: 12, duration_secs: 60 })]);
    expect(watchFor(map, "a")).toEqual({ position: 12, duration: 60, watched: false });
    expect(watchFor(map, "missing")).toBeNull();
  });
});
