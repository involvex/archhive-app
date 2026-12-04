import { describe, it, expect } from "vitest";
import { clampFrameSeek, resolveFramePickerDuration } from "@/lib/frameThumbScrubber";

describe("frameThumbScrubber (R13)", () => {
  it("clamps seeks into [0, duration]", () => {
    expect(clampFrameSeek(-1, 100)).toBe(0);
    expect(clampFrameSeek(50, 100)).toBe(50);
    expect(clampFrameSeek(150, 100)).toBe(100);
    expect(clampFrameSeek(NaN, 100)).toBe(0);
    expect(clampFrameSeek(10, 0)).toBe(0);
  });

  it("prefers video duration over scene metadata", () => {
    expect(resolveFramePickerDuration(120, 90)).toBe(120);
    expect(resolveFramePickerDuration(NaN, 90)).toBe(90);
    expect(resolveFramePickerDuration(undefined, undefined)).toBe(0);
  });
});
