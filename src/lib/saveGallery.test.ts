import { afterEach, describe, expect, it } from "vitest";
import { canSaveSceneToGallery, gallerySaveLabel, isAndroidRuntime } from "./saveGallery";
import type { Scene } from "./types";

function setUserAgent(ua: string) {
  Object.defineProperty(window.navigator, "userAgent", { value: ua, configurable: true });
}

afterEach(() => {
  setUserAgent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)");
});

describe("saveGallery", () => {
  it("detects Android from the user agent when TAURI_ENV_PLATFORM is unset", () => {
    setUserAgent("Mozilla/5.0 (Linux; Android 14; Pixel 8) Mobile");
    expect(isAndroidRuntime()).toBe(true);
  });

  it("hides Save to Movies on desktop", () => {
    setUserAgent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)");
    expect(isAndroidRuntime()).toBe(false);
    expect(canSaveSceneToGallery()).toBe(false);
  });

  it("labels videos as Movies and other files as Gallery", () => {
    const video = { id: "1", title: "Clip", path: "/lib/clip.mp4" } as Scene;
    const image = { id: "2", title: "Still", path: "/lib/still.jpg" } as Scene;
    expect(gallerySaveLabel(video)).toBe("Save to Movies");
    expect(gallerySaveLabel(image)).toBe("Save to Gallery");
  });
});
