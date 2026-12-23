// @vitest-environment jsdom
import "@testing-library/jest-dom";
import { render, screen, fireEvent, cleanup } from "@testing-library/react";
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { SwipeFeed, SWIPE_COMMIT_THRESHOLD_PX, SWIPE_STALL_RETRY_MS } from "./SwipeFeed";
import { swipeItemKey, type UseSwipeFeedResult } from "@/lib/hooks/useSwipeFeed";
import type { MediaItem } from "@/lib/types";

// vitest.setup stubs document.createElement for download helpers; restore
// real DOM creation so cards mount correctly in this suite (SceneCard pattern).
const createElementStub = document.createElement;
beforeAll(() => {
  document.createElement = Document.prototype.createElement.bind(document);
});
afterAll(() => {
  document.createElement = createElementStub as typeof document.createElement;
});
afterEach(() => cleanup());

// jsdom lacks ResizeObserver + HTMLMediaElement.play() promises; stub both.
(globalThis as unknown as { ResizeObserver: unknown }).ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Object.defineProperty(HTMLMediaElement.prototype, "play", {
  configurable: true,
  value: vi.fn().mockResolvedValue(undefined),
});
Object.defineProperty(HTMLMediaElement.prototype, "pause", {
  configurable: true,
  value: vi.fn(),
});

vi.mock("@/lib/api/client", () => ({
  api: {
    resolveLivestream: vi.fn(),
    resolveStreamUrl: vi.fn(),
    queueDownload: vi.fn(),
    recordLivestream: vi.fn(),
    openInAppViewer: vi.fn(),
  },
}));

vi.mock("@tanstack/react-router", () => ({
  Link: ({
    children,
    to,
    className,
  }: {
    children?: React.ReactNode;
    to?: string;
    className?: string;
  }) => (
    <a href={String(to ?? "#")} className={className}>
      {children}
    </a>
  ),
}));

vi.mock("@/lib/external", () => ({
  openExternal: vi.fn().mockResolvedValue(undefined),
}));

vi.mock("react-hot-toast", () => ({
  toast: { success: vi.fn(), error: vi.fn() },
}));

function item(siteId: string, n: number): MediaItem {
  return {
    id: `${siteId}-${n}`,
    title: `${siteId} room ${n}`,
    url: `https://${siteId}.com/room${n}/`,
    thumbnail: "https://img.example.com/thumb.jpg",
    site_id: siteId,
    performers: [`model${n}`],
    tags: ["live"],
    is_live: true,
    channel: `model${n}`,
  };
}

function makeFeed(overrides: Partial<UseSwipeFeedResult> = {}): UseSwipeFeedResult {
  const items = [item("chaturbate", 1), item("stripchat", 1), item("chaturbate", 2)];
  const resolved = new Map([
    [swipeItemKey(items[0]), { kind: "hls" as const, streamUrl: "https://cdn.example.com/a.m3u8" }],
    [swipeItemKey(items[1]), { kind: "unplayable" as const }],
    [swipeItemKey(items[2]), { kind: "unplayable" as const }],
  ]);
  return {
    items,
    currentIndex: 0,
    windowItems: [
      { item: items[0], index: 0 },
      { item: items[1], index: 1 },
    ],
    loading: false,
    loadingMore: false,
    error: "",
    hasMore: true,
    failedSourceIds: [],
    resolved,
    resolveItem: vi.fn().mockResolvedValue({ kind: "unplayable" as const }),
    evictResolved: vi.fn(),
    goNext: vi.fn(),
    goPrev: vi.fn(),
    goTo: vi.fn(),
    reload: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  };
}

function renderFeed(feed: UseSwipeFeedResult) {
  const onToggleLike = vi.fn();
  const onClose = vi.fn();
  return {
    onToggleLike,
    onClose,
    ...render(
      <SwipeFeed feed={feed} likedIds={[]} onToggleLike={onToggleLike} onClose={onClose} />,
    ),
  };
}

describe("SwipeFeed", () => {
  it("renders the six-card actions for the current item", () => {
    renderFeed(makeFeed());
    expect(screen.getByLabelText("Play")).toBeTruthy();
    expect(screen.getByLabelText("Like")).toBeTruthy();
    expect(screen.getByLabelText("Record live stream")).toBeTruthy();
    expect(screen.getByLabelText("Open source page")).toBeTruthy();
    // Mute state starts undecided (null) → HLS cards offer Unmute, and the
    // feed doesn't force muted=true (which muted every stream permanently).
    expect(screen.getAllByLabelText("Unmute").length).toBeGreaterThan(0);
    expect(screen.getByLabelText("Back to grid")).toBeTruthy();
    expect(screen.getByLabelText("Next")).toBeTruthy();
    expect(screen.getByLabelText("Previous")).toBeTruthy();
  });

  it("does not show a dead mute toggle for embed/unplayable surfaces", () => {
    const items = [item("stripchat", 9)];
    const feed = makeFeed({
      items,
      currentIndex: 0,
      windowItems: [{ item: items[0], index: 0 }],
      resolved: new Map([
        [
          swipeItemKey(items[0]),
          { kind: "embed" as const, embedUrl: "https://chaturbate.com/embed/model9/" },
        ],
      ]),
    });
    renderFeed(feed);
    // Embed audio is controlled inside the cross-origin iframe, not our toggle.
    expect(screen.queryByLabelText("Unmute")).toBeNull();
    expect(screen.queryByLabelText("Mute")).toBeNull();
  });

  it("mounts at most the window cards (prototype keep-max-3)", () => {
    const { container } = renderFeed(makeFeed());
    // Window is current ±1 → index 0 and 1 only; index 2 not mounted.
    expect(container.querySelector("[data-swipe-index='0']")).not.toBeNull();
    expect(container.querySelector("[data-swipe-index='1']")).not.toBeNull();
    expect(container.querySelector("[data-swipe-index='2']")).toBeNull();
  });

  it("commits a swipe past the 80px threshold on the right-edge zone", () => {
    const feed = makeFeed();
    renderFeed(feed);
    const root = screen.getByTestId("swipe-feed");
    fireEvent.pointerDown(root, { pointerId: 1, clientY: 400 });
    fireEvent.pointerMove(root, { pointerId: 1, clientY: 400 - SWIPE_COMMIT_THRESHOLD_PX - 20 });
    fireEvent.pointerUp(root, { pointerId: 1, clientY: 400 - SWIPE_COMMIT_THRESHOLD_PX - 20 });
    expect(feed.goNext).toHaveBeenCalledTimes(1);
    expect(feed.goPrev).not.toHaveBeenCalled();
  });

  it("does not commit a below-threshold drag", () => {
    const feed = makeFeed();
    renderFeed(feed);
    const root = screen.getByTestId("swipe-feed");
    fireEvent.pointerDown(root, { pointerId: 1, clientY: 400 });
    fireEvent.pointerMove(root, { pointerId: 1, clientY: 360 });
    fireEvent.pointerUp(root, { pointerId: 1, clientY: 360 });
    expect(feed.goNext).not.toHaveBeenCalled();
    expect(feed.goPrev).not.toHaveBeenCalled();
  });

  it("shows hint pill until first swipe", () => {
    renderFeed(makeFeed());
    expect(screen.getByText(/Swipe right edge/)).toBeTruthy();
    const root = screen.getByTestId("swipe-feed");
    fireEvent.pointerDown(root, { pointerId: 1, clientY: 400 });
    fireEvent.pointerMove(root, { pointerId: 1, clientY: 200 });
    fireEvent.pointerUp(root, { pointerId: 1, clientY: 200 });
    expect(screen.queryByText(/Swipe right edge/)).toBeNull();
  });

  it("shows unplayable poster state with Open actions", () => {
    const items = [item("stripchat", 9)];
    const feed = makeFeed({
      items,
      currentIndex: 0,
      windowItems: [{ item: items[0], index: 0 }],
      resolved: new Map([[swipeItemKey(items[0]), { kind: "unplayable" as const }]]),
    });
    renderFeed(feed);
    expect(screen.getByText("Stream unavailable in-app")).toBeTruthy();
    expect(screen.getByText("Open in viewer")).toBeTruthy();
    // No dead play button for unplayable surfaces.
    expect(screen.queryByLabelText("Play")).toBeNull();
  });

  it("shows error state with retry", () => {
    const feed = makeFeed({ items: [], windowItems: [], error: "Could not load feed" });
    renderFeed(feed);
    expect(screen.getByText("Could not load feed")).toBeTruthy();
    expect(screen.getByText("Retry")).toBeTruthy();
  });

  it("rail buttons receive clicks even though they overlap the swipe zone", () => {
    const { onToggleLike } = renderFeed(makeFeed());
    // The rail lives inside the transformed track; the zone is a sibling
    // rendered before it, so the button is the topmost hit target.
    fireEvent.click(screen.getByLabelText("Like"));
    expect(onToggleLike).toHaveBeenCalledTimes(1);
  });

  it("renders the rail at the feed root, outside any card (Android hit-test fix)", () => {
    const feed = makeFeed();
    const { container, onToggleLike } = renderFeed(feed);
    const like = screen.getByLabelText("Like");
    // Hoisted: the button must NOT be inside a transformed slide/card —
    // Android WebView gave the zone/media the hit-test there and taps died.
    expect(like.closest("[data-swipe-index]")).toBeNull();
    expect(container.querySelector("[data-testid='swipe-feed']")).not.toBeNull();

    fireEvent.click(like);
    expect(onToggleLike).toHaveBeenCalledTimes(1);
    expect(onToggleLike.mock.calls[0][0]).toMatchObject({ id: "chaturbate-1" });

    fireEvent.click(screen.getByLabelText("Next"));
    expect(feed.goNext).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByLabelText("Record live stream"));
    // Download handler is wired at the root now (mocked api resolves).
    expect(screen.getByLabelText("Play")).toBeTruthy();
  });

  it("swallows the click a drag still fires so swiping cannot toggle play", () => {
    renderFeed(makeFeed());
    const root = screen.getByTestId("swipe-feed");
    const playSurface = screen.getByLabelText("Play video");
    const pauseSpy = vi.spyOn(HTMLMediaElement.prototype, "pause");

    fireEvent.pointerDown(root, { pointerId: 1, clientY: 400 });
    fireEvent.pointerMove(root, { pointerId: 1, clientY: 200 });
    fireEvent.pointerUp(root, { pointerId: 1, clientY: 200 });
    // Synthetic tail click from the drag — capture guard must stop it
    // before it reaches the video surface toggle.
    fireEvent.click(playSurface);

    expect(pauseSpy).not.toHaveBeenCalled();
    pauseSpy.mockRestore();
  });

  it("re-resolves once when an HLS card never starts playing (frozen poster)", async () => {
    vi.useFakeTimers();
    try {
      const feed = makeFeed();
      renderFeed(feed);
      // Card stays paused (no `play` event) — fast watchdog must fire.
      await vi.advanceTimersByTimeAsync(SWIPE_STALL_RETRY_MS + 100);
      expect(feed.resolveItem).toHaveBeenCalled();
      expect(feed.evictResolved).toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it("resumes HLS playback when the document becomes visible again", () => {
    renderFeed(makeFeed());
    const playSpy = vi.mocked(HTMLMediaElement.prototype.play);
    playSpy.mockClear();
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "visible",
    });
    fireEvent(document, new Event("visibilitychange"));
    expect(playSpy).toHaveBeenCalled();
  });

  it("keeps an explicit pause when returning to the foreground", () => {
    renderFeed(makeFeed());
    const video = document.querySelector("video");
    expect(video).not.toBeNull();
    let paused = false;
    Object.defineProperty(video!, "paused", {
      configurable: true,
      get: () => paused,
    });
    fireEvent.play(video!);
    fireEvent.click(screen.getByLabelText("Pause video"));
    paused = true;
    // jsdom's pause() stub does not emit a pause event; HlsVideoPlayer
    // records the user pause from that event (wantPlayingRef).
    fireEvent.pause(video!);
    const playSpy = vi.mocked(HTMLMediaElement.prototype.play);
    playSpy.mockClear();
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "visible",
    });
    fireEvent(document, new Event("visibilitychange"));
    expect(playSpy).not.toHaveBeenCalled();
  });

  it("resumes after a system pause while the document was hidden", () => {
    renderFeed(makeFeed());
    const video = document.querySelector("video");
    expect(video).not.toBeNull();
    fireEvent.play(video!);
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "hidden",
    });
    fireEvent.pause(video!);
    const playSpy = vi.mocked(HTMLMediaElement.prototype.play);
    playSpy.mockClear();
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "visible",
    });
    fireEvent(document, new Event("visibilitychange"));
    expect(playSpy).toHaveBeenCalled();
  });

  it("remounts the embed iframe with a cache-busting query after returning to foreground", () => {
    const items = [item("chaturbate", 9)];
    const feed = makeFeed({
      items,
      currentIndex: 0,
      windowItems: [{ item: items[0], index: 0 }],
      resolved: new Map([
        [
          swipeItemKey(items[0]),
          {
            kind: "embed" as const,
            embedUrl: "https://chaturbate.com/embed/model9/?embed_video_only=1",
          },
        ],
      ]),
    });
    renderFeed(feed);
    const iframe = document.querySelector("iframe");
    expect(iframe).not.toBeNull();
    const before = iframe!.getAttribute("src") ?? "";
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "visible",
    });
    fireEvent(document, new Event("visibilitychange"));
    const after = document.querySelector("iframe")?.getAttribute("src") ?? "";
    expect(after).toContain("_r=");
    expect(after).not.toBe(before);
  });

  it("keeps metadata padding from stealing card play/pause hits", () => {
    const items = [
      {
        ...item("chaturbate", 1),
        title: "model1",
        description: "Late night show #latina",
        tags: ["latina", "lovense"],
      },
    ];
    const feed = makeFeed({
      items,
      currentIndex: 0,
      windowItems: [{ item: items[0], index: 0 }],
      resolved: new Map([
        [
          swipeItemKey(items[0]),
          { kind: "hls" as const, streamUrl: "https://cdn.example.com/a.m3u8" },
        ],
      ]),
    });
    renderFeed(feed);
    const meta = screen.getByTestId("swipe-card-meta");
    expect(meta.className).toContain("pointer-events-none");
    expect(screen.getByText("@model1").className).toContain("pointer-events-auto");
    const expand = screen.getByLabelText("Show room details");
    expect(expand.className).toContain("pointer-events-auto");
    fireEvent.click(expand);
    expect(screen.getByLabelText("Collapse room details")).toBeTruthy();
  });

  it("shows the room subject and tags on the current card", () => {
    const items = [
      {
        ...item("chaturbate", 1),
        title: "model1",
        description: "Late night show #latina",
        tags: ["latina", "lovense"],
      },
    ];
    const feed = makeFeed({
      items,
      currentIndex: 0,
      windowItems: [{ item: items[0], index: 0 }],
      resolved: new Map([
        [
          swipeItemKey(items[0]),
          { kind: "hls" as const, streamUrl: "https://cdn.example.com/a.m3u8" },
        ],
      ]),
    });
    renderFeed(feed);
    expect(screen.getByText("Late night show #latina")).toBeTruthy();
    expect(screen.getByText("latina")).toBeTruthy();
    expect(screen.getByText("lovense")).toBeTruthy();
  });

  it("mirrors player-reported mute state onto the mute buttons", () => {
    renderFeed(makeFeed());
    // Initially undecided → "Unmute" offered.
    expect(screen.getAllByLabelText("Unmute").length).toBeGreaterThan(0);
    const video = document.querySelector("video");
    expect(video).not.toBeNull();
    // jsdom's element starts unmuted, so its volumechange reports
    // muted=false via onMutedChange — the buttons must flip to "Mute"
    // instead of lying with the stale undecided label.
    fireEvent.volumeChange(video as HTMLVideoElement);
    expect(screen.getAllByLabelText("Mute").length).toBeGreaterThan(0);
    expect(screen.queryByLabelText("Unmute")).toBeNull();
  });
});
