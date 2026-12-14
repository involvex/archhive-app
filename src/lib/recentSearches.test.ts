// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { appendRecentSearch, RECENT_SEARCHES_KEY, type RecentSearchEntry } from "./recentSearches";
import { useIncognitoStore } from "./stores/incognito";

afterEach(() => {
  useIncognitoStore.getState().setEnabled(false);
  localStorage.clear();
});

const entry: RecentSearchEntry = { site: "pornhub", kind: "search", slug: "demo" };

describe("appendRecentSearch (R45)", () => {
  it("appends and persists when incognito is off", () => {
    const storage = { setItem: vi.fn() };
    const next = appendRecentSearch([], entry, storage);
    expect(next).toEqual([entry]);
    expect(storage.setItem).toHaveBeenCalledWith(RECENT_SEARCHES_KEY, JSON.stringify([entry]));
  });

  it("returns the previous list and skips storage while incognito", () => {
    useIncognitoStore.getState().setEnabled(true);
    const prev = [{ site: "xvideos", kind: "search", slug: "old" }];
    const storage = { setItem: vi.fn() };
    const next = appendRecentSearch(prev, entry, storage);
    expect(next).toBe(prev);
    expect(storage.setItem).not.toHaveBeenCalled();
  });
});
