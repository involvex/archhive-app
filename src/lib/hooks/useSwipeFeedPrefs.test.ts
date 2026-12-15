import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  DEFAULT_SWIPE_FEED_PREFS,
  SWIPE_SOURCES,
  loadSwipeFeedPrefs,
  sanitizeSwipeFeedPrefs,
  saveSwipeFeedPrefs,
  SWIPE_FEED_PREFS_KEY,
} from "./useSwipeFeedPrefs";

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  localStorage.clear();
});

describe("swipe feed prefs", () => {
  it("returns defaults when nothing is stored", () => {
    const prefs = loadSwipeFeedPrefs();
    expect(prefs.viewMode).toBe("grid");
    expect(prefs.sources).toEqual(SWIPE_SOURCES.map((s) => s.id));
    expect(prefs.excludeCategories).toEqual([]);
    expect(prefs.likedIds).toEqual([]);
  });

  it("round-trips through localStorage", () => {
    saveSwipeFeedPrefs({
      sources: ["stripchat-live"],
      excludeCategories: ["Solo", " solo ", ""],
      viewMode: "swipe",
      likedIds: ["chaturbate:https://a.example/1"],
    });
    const loaded = loadSwipeFeedPrefs();
    expect(loaded.viewMode).toBe("swipe");
    expect(loaded.sources).toEqual(["stripchat-live"]);
    // Normalized: trimmed, case-insensitive dedupe, blanks dropped.
    expect(loaded.excludeCategories).toEqual(["Solo"]);
    expect(loaded.likedIds).toEqual(["chaturbate:https://a.example/1"]);
    expect(localStorage.getItem(SWIPE_FEED_PREFS_KEY)).toContain("stripchat-live");
  });

  it("falls back to defaults on corrupt JSON", () => {
    localStorage.setItem(SWIPE_FEED_PREFS_KEY, "not-json");
    expect(loadSwipeFeedPrefs()).toEqual(DEFAULT_SWIPE_FEED_PREFS);
  });

  it("sanitizes unknown sources, bad viewMode, and junk likes", () => {
    const prefs = sanitizeSwipeFeedPrefs({
      sources: ["camsfinder-live", "bogus", 42],
      excludeCategories: "nope",
      viewMode: "cinema",
      likedIds: ["ok", "", 7, "ok"],
    });
    expect(prefs.sources).toEqual(DEFAULT_SWIPE_FEED_PREFS.sources);
    expect(prefs.excludeCategories).toEqual([]);
    expect(prefs.viewMode).toBe("grid");
    expect(prefs.likedIds).toEqual(["ok"]);
  });

  it("sanitizeSwipeFeedPrefs tolerates null/array input", () => {
    expect(sanitizeSwipeFeedPrefs(null)).toEqual(DEFAULT_SWIPE_FEED_PREFS);
    expect(sanitizeSwipeFeedPrefs([1, 2, 3])).toEqual(DEFAULT_SWIPE_FEED_PREFS);
  });
});
