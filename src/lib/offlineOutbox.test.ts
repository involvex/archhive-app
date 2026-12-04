import { describe, it, expect, beforeEach, vi } from "vitest";
import {
  OFFLINE_OUTBOX_MAX,
  appendOfflineOutbox,
  clearLastFlushReceipts,
  clearOfflineOutbox,
  countPendingOfflineOutbox,
  flushOfflineOutbox,
  getLastFlushReceipts,
  isOfflineQueuedError,
  isValidQueueUrl,
  loadOfflineOutbox,
  OfflineQueuedError,
} from "@/lib/offlineOutbox";
import type { DownloadJob } from "@/lib/types";

function job(partial: Partial<DownloadJob> & Pick<DownloadJob, "id" | "url">): DownloadJob {
  return {
    adapter: "generic",
    status: "pending",
    progress: 0,
    created_at: new Date().toISOString(),
    ...partial,
  };
}

describe("offlineOutbox (R12)", () => {
  beforeEach(() => {
    localStorage.clear();
    clearLastFlushReceipts();
  });

  it("starts empty", () => {
    expect(loadOfflineOutbox()).toEqual([]);
    expect(countPendingOfflineOutbox()).toBe(0);
  });

  it("appends a valid http(s) URL", () => {
    const item = appendOfflineOutbox({ url: "https://example.com/v", adapter: "ph" });
    expect(item).not.toBeNull();
    expect(item?.url).toBe("https://example.com/v");
    expect(item?.adapter).toBe("ph");
    expect(item?.status).toBe("pending");
    expect(countPendingOfflineOutbox()).toBe(1);
  });

  it("rejects blank and non-http URLs", () => {
    expect(isValidQueueUrl("   ")).toBe(false);
    expect(isValidQueueUrl("ftp://x")).toBe(false);
    expect(isValidQueueUrl("not-a-url")).toBe(false);
    expect(appendOfflineOutbox({ url: "   " })).toBeNull();
    expect(appendOfflineOutbox({ url: "javascript:alert(1)" })).toBeNull();
    expect(loadOfflineOutbox()).toEqual([]);
  });

  it("dedupes pending URLs and keeps the newer entry", () => {
    appendOfflineOutbox({ url: "https://a.example/1" });
    const second = appendOfflineOutbox({ url: "https://a.example/1", adapter: "x" });
    expect(loadOfflineOutbox()).toHaveLength(1);
    expect(second?.adapter).toBe("x");
  });

  it("caps at OFFLINE_OUTBOX_MAX by dropping oldest", () => {
    for (let i = 0; i < OFFLINE_OUTBOX_MAX + 5; i++) {
      appendOfflineOutbox({ url: `https://example.com/${i}` });
    }
    const items = loadOfflineOutbox();
    expect(items).toHaveLength(OFFLINE_OUTBOX_MAX);
    expect(items[0]?.url).toBe("https://example.com/5");
    expect(items.at(-1)?.url).toBe(`https://example.com/${OFFLINE_OUTBOX_MAX + 4}`);
  });

  it("clears", () => {
    appendOfflineOutbox({ url: "https://example.com/v" });
    clearOfflineOutbox();
    expect(loadOfflineOutbox()).toEqual([]);
  });

  it("falls back to empty on corrupt storage", () => {
    localStorage.setItem("archhive.offlineOutbox", "not-json");
    expect(loadOfflineOutbox()).toEqual([]);
  });

  it("OfflineQueuedError is detectable", () => {
    const err = new OfflineQueuedError("https://x", 2);
    expect(isOfflineQueuedError(err)).toBe(true);
    expect(err.message).toContain("Queued offline (2)");
    expect(isOfflineQueuedError(new Error("nope"))).toBe(false);
  });

  it("flush queues new URLs and reports conflicts for active jobs", async () => {
    appendOfflineOutbox({ url: "https://new.example/a" });
    appendOfflineOutbox({ url: "https://dup.example/b" });

    const queueDownload = vi.fn(async (url: string) =>
      job({ id: `job-${url}`, url, status: "pending" }),
    );

    const receipts = await flushOfflineOutbox({
      listDownloads: async () => [
        job({ id: "existing", url: "https://dup.example/b", status: "active" }),
      ],
      queueDownload,
    });

    expect(queueDownload).toHaveBeenCalledTimes(1);
    expect(queueDownload).toHaveBeenCalledWith("https://new.example/a", undefined);
    expect(receipts).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ url: "https://new.example/a", kind: "queued" }),
        expect.objectContaining({ url: "https://dup.example/b", kind: "conflict" }),
      ]),
    );
    expect(countPendingOfflineOutbox()).toBe(0);
    expect(getLastFlushReceipts()).toHaveLength(2);
  });

  it("flush keeps failed items pending", async () => {
    appendOfflineOutbox({ url: "https://fail.example/a" });
    const receipts = await flushOfflineOutbox({
      listDownloads: async () => [],
      queueDownload: async () => {
        throw new Error("host down");
      },
    });
    expect(receipts).toEqual([
      expect.objectContaining({ url: "https://fail.example/a", kind: "failed" }),
    ]);
    expect(countPendingOfflineOutbox()).toBe(1);
  });

  it("shares one in-flight flush promise", async () => {
    appendOfflineOutbox({ url: "https://once.example/a" });
    let resolveList!: (jobs: DownloadJob[]) => void;
    const listDownloads = () =>
      new Promise<DownloadJob[]>((resolve) => {
        resolveList = resolve;
      });
    const queueDownload = vi.fn(async (url: string) => job({ id: "1", url }));

    const a = flushOfflineOutbox({ listDownloads, queueDownload });
    const b = flushOfflineOutbox({ listDownloads, queueDownload });
    expect(a).toBe(b);
    resolveList([]);
    await a;
    expect(queueDownload).toHaveBeenCalledTimes(1);
  });

  it("preserves URLs appended while a flush is in flight", async () => {
    appendOfflineOutbox({ url: "https://flush.example/a" });
    let resolveList!: (jobs: DownloadJob[]) => void;
    const listDownloads = () =>
      new Promise<DownloadJob[]>((resolve) => {
        resolveList = resolve;
      });
    const queueDownload = vi.fn(async (url: string) => job({ id: "1", url }));

    const flushPromise = flushOfflineOutbox({ listDownloads, queueDownload });

    // Mid-flush append (while awaiting listDownloads) must survive final persist.
    appendOfflineOutbox({ url: "https://flush.example/new" });
    resolveList([]);
    await flushPromise;

    expect(countPendingOfflineOutbox()).toBe(1);
    expect(loadOfflineOutbox().map((i) => i.url)).toEqual(["https://flush.example/new"]);
  });
});
