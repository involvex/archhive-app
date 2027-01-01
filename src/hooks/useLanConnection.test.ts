import { describe, expect, it, vi } from "vitest";

// goober (used by react-hot-toast) injects <style> tags via document.createElement,
// which vitest.setup replaces with a download-anchor stub for other suites.
vi.mock("react-hot-toast", () => ({
  toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }),
}));

import { LAN_POLL_MAX_MS, lanPollDelayMs } from "./useLanConnection";

describe("lanPollDelayMs", () => {
  it("uses the base poll when there have been no failures", () => {
    expect(lanPollDelayMs(15000, 0)).toBe(15000);
  });

  it("doubles the delay after each consecutive failure", () => {
    expect(lanPollDelayMs(15000, 1)).toBe(30000);
    expect(lanPollDelayMs(15000, 2)).toBe(60000);
    expect(lanPollDelayMs(15000, 3)).toBe(120000);
  });

  it("caps the delay at two minutes", () => {
    expect(lanPollDelayMs(15000, 4)).toBe(LAN_POLL_MAX_MS);
    expect(lanPollDelayMs(15000, 12)).toBe(120_000);
  });

  it("treats negative or non-finite attempt counts as zero", () => {
    expect(lanPollDelayMs(15000, -3)).toBe(15000);
    expect(lanPollDelayMs(15000, Number.NaN)).toBe(15000);
  });
});
