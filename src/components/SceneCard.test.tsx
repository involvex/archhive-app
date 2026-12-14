// @vitest-environment jsdom
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import type { MediaItem, Scene } from "@/lib/types";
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
