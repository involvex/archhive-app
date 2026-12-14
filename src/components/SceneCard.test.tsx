// @vitest-environment jsdom
import { afterAll, afterEach, beforeAll, describe, expect, it } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import type { MediaItem, Scene } from "@/lib/types";
import { useSettingsStore } from "@/lib/stores/settings";
import { useTagBlockRevealStore } from "@/lib/stores/tagBlockReveal";
import { SceneCard } from "./SceneCard";

// vitest.setup stubs document.createElement for download helpers; restore real DOM
// creation so cards mount correctly in this suite.
const createElementStub = document.createElement;

beforeAll(() => {
  document.createElement = Document.prototype.createElement.bind(document);
});

afterAll(() => {
  document.createElement = createElementStub as typeof document.createElement;
});

afterEach(() => {
  useTagBlockRevealStore.getState().clear();
  useSettingsStore.getState().updateSettings({ blocked_tags: [] });
});

function scene(partial: Partial<Scene> = {}): Scene {
  return {
    id: "scene-1",
    title: "Library scene",
    performers: [],
    tags: [],
    ...partial,
  };
}

function mediaItem(partial: Partial<MediaItem> = {}): MediaItem {
  return {
    id: "media-1",
    title: "Browse item",
    url: "https://example.com/watch/1",
    site_id: "pornhub",
    performers: [],
    tags: [],
    ...partial,
  };
}

describe("SceneCard — cover placeholder (R43)", () => {
  it("shows a No preview icon when a scene has no thumb", () => {
    render(<SceneCard item={scene()} />);

    expect(screen.getByRole("img", { name: "No preview" })).toBeTruthy();
    expect(document.querySelector("img")).toBeNull();
  });

  it("shows a No preview icon when a browse item has no thumbnail", () => {
    render(<SceneCard item={mediaItem()} />);

    expect(screen.getByRole("img", { name: "No preview" })).toBeTruthy();
    expect(document.querySelector("img")).toBeNull();
  });

  it("replaces a failed thumb image with the No preview icon", () => {
    render(<SceneCard item={scene({ thumb: "https://example.com/broken.jpg" })} />);

    const img = screen.getByRole("img", { name: "Library scene" });
    expect(img.tagName).toBe("IMG");

    fireEvent.error(img);

    expect(screen.queryByRole("img", { name: "Library scene" })).toBeNull();
    expect(screen.getByRole("img", { name: "No preview" })).toBeTruthy();
  });
});

describe("SceneCard — tag blocklist (R44)", () => {
  it("hides a blocked library scene behind a placeholder", () => {
    useSettingsStore.getState().updateSettings({ blocked_tags: ["compilation"] });
    render(<SceneCard item={scene({ tags: ["Compilation", "hd"] })} />);

    expect(screen.getByTestId("blocked-tag-placeholder")).toBeTruthy();
    expect(screen.queryByText("Library scene")).toBeNull();
    expect(screen.getByText(/Hidden by tag/)).toBeTruthy();
  });

  it("hides a blocked browse item behind a placeholder", () => {
    useSettingsStore.getState().updateSettings({ blocked_tags: ["solo"] });
    render(<SceneCard item={mediaItem({ tags: ["solo"] })} />);

    expect(screen.getByTestId("blocked-tag-placeholder")).toBeTruthy();
    expect(screen.queryByText("Browse item")).toBeNull();
  });

  it("Show this item reveals the card without changing blocked_tags", () => {
    useSettingsStore.getState().updateSettings({ blocked_tags: ["compilation"] });
    render(<SceneCard item={scene({ tags: ["compilation"] })} />);

    fireEvent.click(screen.getByRole("button", { name: "Show this item" }));

    expect(screen.queryByTestId("blocked-tag-placeholder")).toBeNull();
    expect(screen.getByText("Library scene")).toBeTruthy();
    expect(useSettingsStore.getState().settings.blocked_tags).toEqual(["compilation"]);
  });
});
