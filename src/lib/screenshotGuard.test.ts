import { describe, expect, it } from "vitest";
import { shouldBlockScreenshots } from "./screenshotGuard";

describe("shouldBlockScreenshots (R51)", () => {
  it("blocks when App Lock or Private Mode is on", () => {
    expect(shouldBlockScreenshots(true, false)).toBe(true);
    expect(shouldBlockScreenshots(false, true)).toBe(true);
    expect(shouldBlockScreenshots(true, true)).toBe(true);
  });

  it("allows screenshots when both features are off", () => {
    expect(shouldBlockScreenshots(false, false)).toBe(false);
  });
});
