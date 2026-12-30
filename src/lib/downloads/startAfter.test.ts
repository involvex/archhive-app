import { describe, expect, it } from "vitest";
import { formatStartAfterLabel, isStartAfterPending, resolveStartAfterIso } from "./startAfter";

describe("resolveStartAfterIso", () => {
  it("schedules a later clock time on the same local day", () => {
    const now = new Date(2026, 5, 1, 15, 0, 0, 0);
    const iso = resolveStartAfterIso("16:30", now);
    expect(iso).toBeTruthy();
    const resolved = new Date(iso!);
    expect(resolved.getFullYear()).toBe(2026);
    expect(resolved.getMonth()).toBe(5);
    expect(resolved.getDate()).toBe(1);
    expect(resolved.getHours()).toBe(16);
    expect(resolved.getMinutes()).toBe(30);
  });

  it("rolls a past clock time to the next local day", () => {
    const now = new Date(2026, 5, 1, 15, 0, 0, 0);
    const iso = resolveStartAfterIso("14:00", now);
    expect(iso).toBeTruthy();
    const resolved = new Date(iso!);
    expect(resolved.getDate()).toBe(2);
    expect(resolved.getHours()).toBe(14);
    expect(resolved.getMinutes()).toBe(0);
  });

  it("rejects malformed HH:MM values", () => {
    expect(resolveStartAfterIso("9:00")).toBeNull();
    expect(resolveStartAfterIso("24:00")).toBeNull();
    expect(resolveStartAfterIso("")).toBeNull();
  });
});

describe("isStartAfterPending", () => {
  it("is true only while the instant is still ahead", () => {
    const now = new Date("2026-06-01T12:00:00.000Z");
    expect(isStartAfterPending("2026-06-01T13:00:00.000Z", now)).toBe(true);
    expect(isStartAfterPending("2026-06-01T11:00:00.000Z", now)).toBe(false);
    expect(isStartAfterPending(null, now)).toBe(false);
  });
});

describe("formatStartAfterLabel", () => {
  it("returns a non-empty local label", () => {
    expect(formatStartAfterLabel("2026-06-01T16:30:00.000Z").length).toBeGreaterThan(0);
  });
});
