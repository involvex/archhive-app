// @vitest-environment jsdom
import { renderHook, waitFor } from "@testing-library/react";
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

// vitest.setup stubs document.createElement for download helpers; restore
// real DOM creation so renderHook can mount (SwipeFeed.test.tsx pattern).
const createElementStub = document.createElement;
beforeAll(() => {
  document.createElement = Document.prototype.createElement.bind(document);
});
afterAll(() => {
  document.createElement = createElementStub as typeof document.createElement;
});
import {
  interleaveRoundRobin,
  isPlayableResolved,
  swipeItemKey,
  useSwipeFeed,
  SWIPE_LOAD_MORE_AHEAD,
} from "./useSwipeFeed";
import { api } from "@/lib/api/client";
import type { MediaItem } from "@/lib/types";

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

const mockedApi = vi.mocked(api);

function liveItem(siteId: string, n: number, extra: Partial<MediaItem> = {}): MediaItem {
  return {
    id: `${siteId}-${n}`,
    title: `${siteId} room ${n}`,
    url: `https://${siteId}.com/room${n}/`,
    site_id: siteId,
    performers: [`model${n}`],
    tags: [],
    is_live: true,
    channel: `model${n}`,
    ...extra,
  };
}

function page(items: MediaItem[], hasMore = false) {
  return { items, has_more: hasMore, page: 1, total: items.length };
}

beforeEach(() => {
  vi.clearAllMocks();
});

describe("interleaveRoundRobin", () => {
  it("takes one item per source in turn", () => {
    const a = [liveItem("chaturbate", 1), liveItem("chaturbate", 2), liveItem("chaturbate", 3)];
    const b = [liveItem("stripchat", 1), liveItem("stripchat", 2)];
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
    expect(interleaveRoundRobin([[liveItem("x", 1)], []]).map((i) => i.id)).toEqual(["x-1"]);
  });
});

describe("swipeItemKey", () => {
  it("prefers site_id + url, falls back to id", () => {
    expect(swipeItemKey(liveItem("chaturbate", 1))).toBe(
      "chaturbate:https://chaturbate.com/room1/",
    );
    expect(swipeItemKey({ ...liveItem("x", 1), url: "" })).toBe("x:x-1");
  });
});

describe("constants", () => {
  it("load-more lookahead stays small", () => {
    expect(SWIPE_LOAD_MORE_AHEAD).toBeGreaterThanOrEqual(3);
    expect(SWIPE_LOAD_MORE_AHEAD).toBeLessThanOrEqual(10);
  });
});

describe("isPlayableResolved", () => {
  it("treats hls/embed as playable, dead kinds as not", () => {
    expect(isPlayableResolved({ kind: "hls" })).toBe(true);
    expect(isPlayableResolved({ kind: "embed" })).toBe(true);
    expect(isPlayableResolved({ kind: "offline" })).toBe(false);
    expect(isPlayableResolved({ kind: "unplayable" })).toBe(false);
    expect(isPlayableResolved({ kind: "error" })).toBe(false);
    expect(isPlayableResolved(undefined)).toBe(false);
  });
});

describe("useSwipeFeed gender filter", () => {
  it("hides non-matching and unknown-gender rooms when a gender is selected", async () => {
    const female = liveItem("chaturbate", 1, { gender: "f" });
    const trans = liveItem("chaturbate", 2, { gender: "t" });
    const unknown = liveItem("chaturbate", 3);
    mockedApi.browse.mockResolvedValue(page([female, trans, unknown]) as never);
    mockedApi.resolveLivestream.mockResolvedValue({
      stream_url: "https://cdn.example.com/live.m3u8",
      audio_url: "",
      embed_url: "",
      stream_error: "",
    });

    const { result } = renderHook(() =>
      useSwipeFeed({ sources: ["chaturbate-live"], excludeCategories: [], genders: ["female"] }),
    );

    await waitFor(() => expect(result.current.items.length).toBe(1));
    expect(result.current.items[0]?.id).toBe(female.id);
  });

  it("shows every gender under the default any filter", async () => {
    const female = liveItem("chaturbate", 1, { gender: "f" });
    const trans = liveItem("stripchat", 2, { gender: "T" });
    mockedApi.browse.mockResolvedValue(page([female, trans]) as never);
    mockedApi.resolveLivestream.mockResolvedValue({
      stream_url: "https://cdn.example.com/live.m3u8",
      audio_url: "",
      embed_url: "",
      stream_error: "",
    });

    const { result } = renderHook(() =>
      useSwipeFeed({
        sources: ["chaturbate-live", "stripchat-live"],
        excludeCategories: [],
      }),
    );

    await waitFor(() => expect(result.current.items.length).toBe(2));
  });

  it("keeps couple and female rooms when both genders are selected", async () => {
    const female = liveItem("chaturbate", 1, { gender: "f" });
    const couple = liveItem("chaturbate", 2, { gender: "c" });
    const trans = liveItem("chaturbate", 3, { gender: "t" });
    mockedApi.browse.mockResolvedValue(page([female, couple, trans]) as never);
    mockedApi.resolveLivestream.mockResolvedValue({
      stream_url: "https://cdn.example.com/live.m3u8",
      audio_url: "",
      embed_url: "",
      stream_error: "",
    });

    const { result } = renderHook(() =>
      useSwipeFeed({
        sources: ["chaturbate-live"],
        excludeCategories: [],
        genders: ["female", "couple"],
      }),
    );

    await waitFor(() => expect(result.current.items.length).toBe(2));
    expect(result.current.items.map((i) => i.id)).toEqual([female.id, couple.id]);
  });
});

describe("useSwipeFeed auto-skip", () => {
  it("removes offline rooms from the feed instead of rendering dead cards", async () => {
    const dead = liveItem("chaturbate", 1);
    const alive = liveItem("chaturbate", 2);
    mockedApi.browse.mockResolvedValue(page([dead, alive]) as never);
    mockedApi.resolveLivestream.mockImplementation(async (url: string) => {
      if (url === dead.url) {
        return {
          stream_url: "",
          audio_url: "",
          embed_url: "",
          stream_error: "Room is currently offline",
        };
      }
      return {
        stream_url: "https://cdn.example.com/live.m3u8",
        audio_url: "",
        embed_url: "",
        stream_error: "",
      };
    });

    const { result } = renderHook(() =>
      useSwipeFeed({ sources: ["chaturbate-live"], excludeCategories: [] }),
    );

    await waitFor(() => expect(result.current.items.length).toBe(1));
    expect(result.current.items[0]?.id).toBe(alive.id);
    expect(result.current.currentIndex).toBe(0);
  });

  it("keeps currentIndex on the same card when a later item is skipped", async () => {
    const a = liveItem("chaturbate", 1);
    const dead = liveItem("chaturbate", 2);
    const c = liveItem("chaturbate", 3);
    mockedApi.browse.mockResolvedValue(page([a, dead, c]) as never);
    mockedApi.resolveLivestream.mockImplementation(async (url: string) => {
      if (url === dead.url) {
        return {
          stream_url: "",
          audio_url: "",
          embed_url: "",
          stream_error: "Model is in a private show",
        };
      }
      return {
        stream_url: `https://cdn.example.com/${url}.m3u8`,
        audio_url: "",
        embed_url: "",
        stream_error: "",
      };
    });

    const { result } = renderHook(() =>
      useSwipeFeed({ sources: ["chaturbate-live"], excludeCategories: [] }),
    );

    await waitFor(() => expect(result.current.items.length).toBe(2));
    expect(result.current.items.map((i) => i.id)).toEqual([a.id, c.id]);
    expect(result.current.currentIndex).toBe(0);
    expect(result.current.items[result.current.currentIndex]?.id).toBe(a.id);
  });

  it("uses the Stripchat listing hlsPlaylist without a resolve round-trip", async () => {
    const sc = liveItem("stripchat", 1, {
      stream_url: "https://edge-hls.example/hls/1/master/1_auto.m3u8",
    });
    mockedApi.browse.mockResolvedValue(page([sc]) as never);

    const { result } = renderHook(() =>
      useSwipeFeed({ sources: ["stripchat-live"], excludeCategories: [] }),
    );

    await waitFor(() => expect(result.current.items.length).toBe(1));
    await waitFor(() => {
      const res = result.current.resolved.get(swipeItemKey(sc));
      expect(res?.kind).toBe("hls");
      expect(res?.streamUrl).toBe("https://edge-hls.example/hls/1/master/1_auto.m3u8");
    });
    expect(mockedApi.resolveLivestream).not.toHaveBeenCalled();
  });

  it("stops paging a source that returns only duplicate pages", async () => {
    const item = liveItem("chaturbate", 1);
    // Every page returns the same single item with has_more=true: page 1
    // adds it, pages 2+ add nothing (duplicates) → emptyStreak exhausts
    // the source and hasMore flips false without an 80px-threshold swipe.
    mockedApi.browse.mockResolvedValue(page([item], true) as never);
    mockedApi.resolveLivestream.mockResolvedValue({
      stream_url: "https://cdn.example.com/a.m3u8",
      audio_url: "",
      embed_url: "",
      stream_error: "",
    });

    const { result } = renderHook(() =>
      useSwipeFeed({ sources: ["chaturbate-live"], excludeCategories: [] }),
    );

    await waitFor(() => expect(result.current.items.length).toBe(1));
    await waitFor(() => expect(result.current.hasMore).toBe(false), { timeout: 4000 });
    expect(mockedApi.browse.mock.calls.length).toBeGreaterThanOrEqual(3);
  });
});
