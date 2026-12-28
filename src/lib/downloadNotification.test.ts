import { describe, expect, it } from "vitest";
import type { PendingDownloadNotification } from "./types";

function hasPendingWork(pending: PendingDownloadNotification): boolean {
  return pending.openDownloads || pending.action === "pause" || pending.action === "cancel";
}

describe("pending download notification", () => {
  it("treats a tap as work even without an action", () => {
    expect(hasPendingWork({ action: "", jobIds: "", openDownloads: true })).toBe(true);
  });

  it("treats pause and cancel as work", () => {
    expect(hasPendingWork({ action: "pause", jobIds: "abc", openDownloads: true })).toBe(true);
    expect(hasPendingWork({ action: "cancel", jobIds: "abc,def", openDownloads: true })).toBe(true);
  });

  it("ignores an empty payload", () => {
    expect(hasPendingWork({ action: "", jobIds: "", openDownloads: false })).toBe(false);
  });
});
