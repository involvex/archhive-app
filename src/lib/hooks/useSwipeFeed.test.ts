import { describe, expect, it, vi } from "vitest";
import { interleaveRoundRobin, swipeItemKey, SWIPE_LOAD_MORE_AHEAD } from "./useSwipeFeed";
import type { MediaItem } from "@/lib/types";

function item(siteId: string, n: number, tags: string[] = []): MediaItem {
  return {
    id: `${siteId}-${n}`,
    title: `${siteId} ${n}`,
    url: `https://${siteId}.example.com/room${n}`,
    site_id: siteId,
    performers: [],
    tags,
  };
}

describe("interleaveRoundRobin", () => {
  it("takes one item per source in turn", () => {
    const a = [item("chaturbate", 1), item("chaturbate", 2), item("chaturbate", 3)];
    const b = [item("stripchat", 1), item("stripchat", 2)];
    expect(interleaveRoundRobin([a, b]).map((i) => i.id)).toEqual([
      "chaturbate-1",
      "stripchat-1",
      "chaturbate-2",
      "stripchat-2",
      "chaturbate-3",
    ]);
  });

  it("handles empty lists", () => {
    expect(interleaveRoundRobin([])).toEqual([]);
    expect(interleaveRoundRobin([[], []])).toEqual([]);
    expect(interleaveRoundRobin([[item("x", 1)], []]).map((i) => i.id)).toEqual(["x-1"]);
  });
});

describe("swipeItemKey", () => {
  it("prefers site_id + url, falls back to id", () => {
    expect(swipeItemKey(item("chaturbate", 1))).toBe(
      "chaturbate:https://chaturbate.example.com/room1",
    );
    expect(swipeItemKey({ ...item("x", 1), url: "" })).toBe("x:x-1");
  });
});

describe("constants", () => {
  it("load-more lookahead stays small", () => {
    expect(SWIPE_LOAD_MORE_AHEAD).toBeGreaterThanOrEqual(3);
    expect(SWIPE_LOAD_MORE_AHEAD).toBeLessThanOrEqual(10);
  });
});

vi.mock("@/lib/api/client", () => ({
  api: { browse: vi.fn(), resolveLivestream: vi.fn(), resolveStreamUrl: vi.fn() },
  isRoomOfflineError: (m: string) => /offline|private show/i.test(m),
  safeMediaUrl: (v: unknown) =>
    typeof v === "string" && /^https?:\/\//i.test(v.trim()) ? v.trim() : "",
}));

vi.mock("@/lib/stores/siteStatus", () => ({
  useSiteStatusStore: {
    getState: () => ({ clearError: vi.fn(), recordError: vi.fn() }),
  },
}));
