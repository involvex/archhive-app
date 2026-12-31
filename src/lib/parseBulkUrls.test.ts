import { describe, expect, it } from "vitest";
import { classifyBulkUrls, isLocalMediaUrl, parseBulkUrls } from "./parseBulkUrls";

describe("parseBulkUrls", () => {
  it("extracts http(s) and Android ACTION_VIEW file URLs", () => {
    const text = [
      "https://example.com/watch/123",
      "file:///data/user/0/com.archhive.app/cache/view-share/clip.mp4",
      "content://media/external/video/42",
    ].join("\n");
    expect(parseBulkUrls(text)).toEqual([
      "https://example.com/watch/123",
      "file:///data/user/0/com.archhive.app/cache/view-share/clip.mp4",
      "content://media/external/video/42",
    ]);
  });

  it("classifies shared local videos as queueable", () => {
    const fileUrl = "file:///cache/view-share/clip.webm";
    expect(isLocalMediaUrl(fileUrl)).toBe(true);
    expect(classifyBulkUrls(fileUrl).videos).toEqual([fileUrl]);
  });

  it("does not treat a local text file as a video", () => {
    expect(isLocalMediaUrl("file:///cache/view-share/notes.txt")).toBe(false);
  });
});
