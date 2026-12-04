/**
 * Remote LAN offline outbox (R12 / #20 / #36).
 * Stores download URLs while the desktop host is unreachable, then flushes
 * on reconnect. Only URLs are persisted — never tokens.
 */

import type { DownloadJob } from "@/lib/types";

export type OfflineOutboxStatus = "pending" | "sending";

export interface OfflineOutboxItem {
  id: string;
  url: string;
  adapter?: string;
  createdAt: number;
  status: OfflineOutboxStatus;
}

export type FlushReceiptKind = "queued" | "conflict" | "failed";

export interface FlushReceipt {
  url: string;
  kind: FlushReceiptKind;
  message?: string;
  jobId?: string;
}

const STORAGE_KEY = "archhive.offlineOutbox";
/** Same spirit as the watchlist poller's 25-per-pass cap. */
export const OFFLINE_OUTBOX_MAX = 25;

const ACTIVE_JOB_STATUSES = new Set(["pending", "active", "paused", "waiting_for_wifi"]);

let version = 0;
let cachedVersion = -1;
let cachedPendingCount = 0;
const listeners = new Set<() => void>();

let lastFlushReceipts: FlushReceipt[] = [];
let flushReceiptsVersion = 0;
let cachedFlushReceiptsVersion = -1;
let cachedFlushReceipts: FlushReceipt[] = [];
const flushListeners = new Set<() => void>();

let flushInFlight: Promise<FlushReceipt[]> | null = null;

export class OfflineQueuedError extends Error {
  readonly name = "OfflineQueuedError";
  constructor(
    public readonly url: string,
    public readonly pendingCount: number,
  ) {
    super(
      pendingCount === 1
        ? "Queued offline — will send when LAN reconnects"
        : `Queued offline (${pendingCount}) — will send when LAN reconnects`,
    );
  }
}

export function isOfflineQueuedError(e: unknown): e is OfflineQueuedError {
  return (
    e instanceof OfflineQueuedError ||
    (typeof e === "object" && e !== null && (e as { name?: string }).name === "OfflineQueuedError")
  );
}

function emit(): void {
  version += 1;
  for (const listener of listeners) listener();
}

function emitFlushReceipts(): void {
  flushReceiptsVersion += 1;
  for (const listener of flushListeners) listener();
}

function normalizeUrl(url: string): string {
  return url.trim();
}

export function isValidQueueUrl(url: string): boolean {
  const trimmed = normalizeUrl(url);
  if (!trimmed) return false;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === "http:" || parsed.protocol === "https:";
  } catch {
    return false;
  }
}

function newId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `outbox-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}

function persist(items: OfflineOutboxItem[]): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(items));
  } catch {
    /* private mode / quota — callers still get the in-memory-ish next load as empty */
  }
  emit();
}

export function loadOfflineOutbox(): OfflineOutboxItem[] {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter((e): e is OfflineOutboxItem => {
        if (typeof e !== "object" || e === null) return false;
        const item = e as OfflineOutboxItem;
        return (
          typeof item.id === "string" &&
          typeof item.url === "string" &&
          Boolean(item.url.trim()) &&
          typeof item.createdAt === "number" &&
          (item.status === "pending" || item.status === "sending")
        );
      })
      .slice(0, OFFLINE_OUTBOX_MAX);
  } catch {
    return [];
  }
}

export function countPendingOfflineOutbox(): number {
  return loadOfflineOutbox().filter((i) => i.status === "pending").length;
}

/**
 * Append a URL for later flush. Dedupes pending URLs (keeps newer timestamp).
 * Returns the item when stored, or null when the URL is invalid.
 */
export function appendOfflineOutbox(input: {
  url: string;
  adapter?: string;
}): OfflineOutboxItem | null {
  if (!isValidQueueUrl(input.url)) return null;
  const url = normalizeUrl(input.url);
  const adapter = input.adapter?.trim() || undefined;
  const existing = loadOfflineOutbox();
  const withoutDup = existing.filter(
    (i) => !(i.status === "pending" && normalizeUrl(i.url) === url),
  );
  const item: OfflineOutboxItem = {
    id: newId(),
    url,
    adapter,
    createdAt: Date.now(),
    status: "pending",
  };
  const next = [...withoutDup, item]
    .sort((a, b) => a.createdAt - b.createdAt)
    .slice(-OFFLINE_OUTBOX_MAX);
  persist(next);
  return item;
}

export function clearOfflineOutbox(): void {
  try {
    localStorage.removeItem(STORAGE_KEY);
  } catch {
    /* ignore */
  }
  emit();
}

export function subscribeOfflineOutbox(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function getOfflineOutboxPendingSnapshot(): number {
  if (cachedVersion !== version) {
    cachedPendingCount = countPendingOfflineOutbox();
    cachedVersion = version;
  }
  return cachedPendingCount;
}

export function getLastFlushReceipts(): FlushReceipt[] {
  return lastFlushReceipts;
}

export function setLastFlushReceipts(receipts: FlushReceipt[]): void {
  lastFlushReceipts = receipts;
  emitFlushReceipts();
}

export function clearLastFlushReceipts(): void {
  if (lastFlushReceipts.length === 0) return;
  lastFlushReceipts = [];
  emitFlushReceipts();
}

export function subscribeFlushReceipts(listener: () => void): () => void {
  flushListeners.add(listener);
  return () => {
    flushListeners.delete(listener);
  };
}

export function getFlushReceiptsSnapshot(): FlushReceipt[] {
  if (cachedFlushReceiptsVersion !== flushReceiptsVersion) {
    cachedFlushReceipts = lastFlushReceipts;
    cachedFlushReceiptsVersion = flushReceiptsVersion;
  }
  return cachedFlushReceipts;
}

function urlKey(url: string): string {
  return normalizeUrl(url).toLowerCase();
}

/**
 * Flush pending outbox items once the Remote LAN host is reachable again.
 * Concurrent callers share one in-flight promise (health-flap safe).
 * Not `async` so the in-flight lock is set synchronously before the first await.
 */
export function flushOfflineOutbox(deps: {
  listDownloads: () => Promise<DownloadJob[]>;
  queueDownload: (url: string, adapter?: string) => Promise<DownloadJob>;
}): Promise<FlushReceipt[]> {
  if (flushInFlight) return flushInFlight;

  flushInFlight = (async () => {
    const items = loadOfflineOutbox().filter((i) => i.status === "pending");
    if (items.length === 0) {
      return [];
    }

    const sending = loadOfflineOutbox().map((i) =>
      i.status === "pending" ? { ...i, status: "sending" as const } : i,
    );
    persist(sending);

    let existing: DownloadJob[] = [];
    try {
      existing = await deps.listDownloads();
    } catch {
      // Cannot compare — still try to queue; failed items stay pending.
    }
    const activeUrls = new Set(
      existing.filter((j) => ACTIVE_JOB_STATUSES.has(j.status)).map((j) => urlKey(j.url)),
    );

    const receipts: FlushReceipt[] = [];
    const flushedIds = new Set(items.map((i) => i.id));
    const failed: OfflineOutboxItem[] = [];

    for (const item of items) {
      if (activeUrls.has(urlKey(item.url))) {
        receipts.push({
          url: item.url,
          kind: "conflict",
          message: "Already in the desktop download queue",
        });
        continue;
      }
      try {
        const job = await deps.queueDownload(item.url, item.adapter);
        activeUrls.add(urlKey(item.url));
        receipts.push({
          url: item.url,
          kind: "queued",
          jobId: job.id,
        });
      } catch (e) {
        receipts.push({
          url: item.url,
          kind: "failed",
          message: e instanceof Error ? e.message : "Queue failed",
        });
        failed.push({ ...item, status: "pending" });
      }
    }

    // Re-read storage so URLs appended during this flush are not overwritten.
    const latest = loadOfflineOutbox();
    const preserved = latest.filter((i) => !flushedIds.has(i.id));
    const failedUrls = new Set(failed.map((i) => urlKey(i.url)));
    const preservedWithoutFailedDup = preserved.filter(
      (i) => !(i.status === "pending" && failedUrls.has(urlKey(i.url))),
    );
    persist(
      [...preservedWithoutFailedDup, ...failed]
        .sort((a, b) => a.createdAt - b.createdAt)
        .slice(0, OFFLINE_OUTBOX_MAX),
    );
    setLastFlushReceipts(receipts);
    return receipts;
  })().finally(() => {
    flushInFlight = null;
  });

  return flushInFlight;
}
