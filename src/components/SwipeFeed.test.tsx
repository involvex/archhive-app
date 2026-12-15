// @vitest-environment jsdom
import "@testing-library/jest-dom";
import { render, screen, fireEvent, cleanup } from "@testing-library/react";
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { SwipeFeed, SWIPE_COMMIT_THRESHOLD_PX } from "./SwipeFeed";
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
    // Feed starts muted (autoplay policy) → button offers Unmute.
    expect(screen.getByLabelText("Unmute")).toBeTruthy();
    expect(screen.getByLabelText("Back to grid")).toBeTruthy();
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
});
