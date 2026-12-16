import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  DEFAULT_SWIPE_FEED_PREFS,
  normalizeSwipeGender,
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
      gender: "female",
      viewMode: "swipe",
      likedIds: ["chaturbate:https://a.example/1"],
    });
    const loaded = loadSwipeFeedPrefs();
    expect(loaded.viewMode).toBe("swipe");
    expect(loaded.sources).toEqual(["stripchat-live"]);
    expect(loaded.gender).toBe("female");
    // Normalized: trimmed, case-insensitive dedupe, blanks dropped.
    expect(loaded.excludeCategories).toEqual(["Solo"]);
    expect(loaded.likedIds).toEqual(["chaturbate:https://a.example/1"]);
    expect(localStorage.getItem(SWIPE_FEED_PREFS_KEY)).toContain("stripchat-live");
  });

  it("falls back to defaults on corrupt JSON", () => {
    localStorage.setItem(SWIPE_FEED_PREFS_KEY, "not-json");
    expect(loadSwipeFeedPrefs()).toEqual(DEFAULT_SWIPE_FEED_PREFS);
  });

  it("sanitizes unknown sources, bad viewMode, bad gender, and junk likes", () => {
    const prefs = sanitizeSwipeFeedPrefs({
      sources: ["camsfinder-live", "bogus", 42],
      excludeCategories: "nope",
      gender: "everything",
      viewMode: "cinema",
      likedIds: ["ok", "", 7, "ok"],
    });
    expect(prefs.sources).toEqual(DEFAULT_SWIPE_FEED_PREFS.sources);
    expect(prefs.excludeCategories).toEqual([]);
    expect(prefs.gender).toBe("any");
    expect(prefs.viewMode).toBe("grid");
    expect(prefs.likedIds).toEqual(["ok"]);
  });

  it("defaults gender to any for pre-gender stored blobs", () => {
    localStorage.setItem(
      SWIPE_FEED_PREFS_KEY,
      JSON.stringify({ sources: ["chaturbate-live"], viewMode: "swipe" }),
    );
    expect(loadSwipeFeedPrefs().gender).toBe("any");
  });

  it("sanitizeSwipeFeedPrefs tolerates null/array input", () => {
    expect(sanitizeSwipeFeedPrefs(null)).toEqual(DEFAULT_SWIPE_FEED_PREFS);
    expect(sanitizeSwipeFeedPrefs([1, 2, 3])).toEqual(DEFAULT_SWIPE_FEED_PREFS);
  });
});

describe("normalizeSwipeGender", () => {
  it("maps Chaturbate single-letter codes", () => {
    expect(normalizeSwipeGender("f")).toBe("female");
    expect(normalizeSwipeGender("m")).toBe("male");
    expect(normalizeSwipeGender("c")).toBe("couple");
    expect(normalizeSwipeGender("t")).toBe("trans");
  });

  it("maps Stripchat genderGroup values and words", () => {
    expect(normalizeSwipeGender("F")).toBe("female");
    expect(normalizeSwipeGender("Transgender")).toBe("trans");
    expect(normalizeSwipeGender("female")).toBe("female");
    expect(normalizeSwipeGender("Couple")).toBe("couple");
  });

  it("returns null for unknown or missing values", () => {
    expect(normalizeSwipeGender(undefined)).toBeNull();
    expect(normalizeSwipeGender(null)).toBeNull();
    expect(normalizeSwipeGender("")).toBeNull();
    expect(normalizeSwipeGender("unknown")).toBeNull();
  });
});
