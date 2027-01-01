import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "react-hot-toast";
import { api } from "@/lib/api/client";
import { getAppRuntime, getCapabilities } from "@/lib/runtime";
import { useSettingsStore } from "@/lib/stores/settings";
import { countPendingOfflineOutbox, flushOfflineOutbox } from "@/lib/offlineOutbox";
import type { HealthResponse } from "@/lib/types";

export type LanConnectionState = "idle" | "checking" | "connected" | "error";

/** Cap reconnect probes at two minutes so a down host is not hammered forever. */
export const LAN_POLL_MAX_MS = 120_000;

/**
 * Next health-check delay after `failedAttempts` consecutive failures.
 * 0 attempts keeps the base poll; each failure doubles until the cap.
 */
export function lanPollDelayMs(pollMs: number, failedAttempts: number): number {
  const attempts = Number.isFinite(failedAttempts) ? Math.max(0, Math.floor(failedAttempts)) : 0;
  const delay = pollMs * 2 ** attempts;
  if (!Number.isFinite(delay) || delay > LAN_POLL_MAX_MS) return LAN_POLL_MAX_MS;
  return delay;
}

export interface LanConnectionStatus {
  state: LanConnectionState;
  health: HealthResponse | null;
  message: string;
  /** Epoch ms of the last successful health check (null = never). */
  lastConnectedAt: number | null;
  /** Consecutive failed checks since the last success (auto-reconnect attempts). */
  failedAttempts: number;
  refresh: () => Promise<void>;
}

async function flushOutboxAfterReconnect(): Promise<void> {
  if (countPendingOfflineOutbox() === 0) return;
  try {
    const receipts = await flushOfflineOutbox({
      listDownloads: () => api.listDownloads(),
      queueDownload: (url, adapter) =>
        api.queueDownload(url, adapter, undefined, { bypassOutbox: true }),
    });
    if (receipts.length === 0) return;
    const queued = receipts.filter((r) => r.kind === "queued").length;
    const conflicts = receipts.filter((r) => r.kind === "conflict").length;
    const failed = receipts.filter((r) => r.kind === "failed").length;
    const parts: string[] = [];
    if (queued > 0) parts.push(`${queued} sent`);
    if (conflicts > 0) parts.push(`${conflicts} already queued`);
    if (failed > 0) parts.push(`${failed} failed`);
    toast.success(`Offline outbox: ${parts.join(" · ")}`);
  } catch (e) {
    console.error("offline outbox flush failed", e);
  }
}

export function useLanConnection(pollMs = 15000): LanConnectionStatus {
  const remoteHost = useSettingsStore((s) => s.settings.remote_host);
  const engineMode = useSettingsStore((s) => s.settings.engine_mode);
  const caps = getCapabilities();
  const needsRemote =
    caps.showBrowserBanner || (engineMode === "remote_lan" && Boolean(remoteHost?.trim()));

  const [state, setState] = useState<LanConnectionState>("idle");
  const [health, setHealth] = useState<HealthResponse | null>(null);
  const [message, setMessage] = useState("");
  const [lastConnectedAt, setLastConnectedAt] = useState<number | null>(null);
  const [failedAttempts, setFailedAttempts] = useState(0);
  const attemptsRef = useRef(0);
  const lastOkRef = useRef<number | null>(null);
  /** Last settled LAN state used to detect error → connected transitions. */
  const prevSettledRef = useRef<LanConnectionState>("idle");
  /** Restarts the backoff timer after a manual refresh resets attempts. */
  const rescheduleRef = useRef<(() => void) | null>(null);

  const refresh = useCallback(async () => {
    if (!needsRemote) {
      setState("connected");
      setHealth(null);
      setMessage(getAppRuntime() === "mobile-tauri" ? "On-device engine" : "Local desktop engine");
      prevSettledRef.current = "connected";
      return;
    }
    if (!remoteHost?.trim()) {
      setState("error");
      setHealth(null);
      setMessage("No remote host — open Settings and pick a discovered LAN host.");
      prevSettledRef.current = "error";
      return;
    }
    setState("checking");
    try {
      const h = await api.health();
      setHealth(h);
      setState("connected");
      attemptsRef.current = 0;
      lastOkRef.current = Date.now();
      setFailedAttempts(0);
      setLastConnectedAt(lastOkRef.current);
      const authNote =
        h.loopback === true
          ? " (on-device)"
          : h.auth_required === true
            ? " (token required)"
            : h.auth_required === false
              ? " (open)"
              : "";
      setMessage(`Connected to ArcHive v${h.version}${authNote}`);
      // R12: only flush after a real reconnect (error → connected), not every poll.
      if (prevSettledRef.current === "error") {
        void flushOutboxAfterReconnect();
      }
      prevSettledRef.current = "connected";
      rescheduleRef.current?.();
    } catch (e) {
      setHealth(null);
      setState("error");
      attemptsRef.current += 1;
      setFailedAttempts(attemptsRef.current);
      const lastOk =
        lastOkRef.current != null
          ? ` — last connected ${new Date(lastOkRef.current).toLocaleTimeString()}`
          : "";
      setMessage(
        `${e instanceof Error ? e.message : "Connection failed"} — retrying automatically (attempt ${attemptsRef.current})${lastOk}`,
      );
      prevSettledRef.current = "error";
    }
  }, [needsRemote, remoteHost]);

  useEffect(() => {
    let cancelled = false;
    let timerId: number | undefined;

    const clearTimer = () => {
      if (timerId !== undefined) {
        window.clearTimeout(timerId);
        timerId = undefined;
      }
    };

    const scheduleNext = () => {
      if (cancelled) return;
      clearTimer();
      const delay = lanPollDelayMs(pollMs, attemptsRef.current);
      timerId = window.setTimeout(() => {
        void refresh().finally(() => {
          if (!cancelled) scheduleNext();
        });
      }, delay);
    };

    rescheduleRef.current = scheduleNext;
    attemptsRef.current = 0;

    void queueMicrotask(() => {
      void refresh().finally(() => {
        if (cancelled) return;
        if (!needsRemote || !remoteHost?.trim()) return;
        scheduleNext();
      });
    });

    return () => {
      cancelled = true;
      rescheduleRef.current = null;
      clearTimer();
    };
  }, [refresh, needsRemote, remoteHost, pollMs]);

  return { state, health, message, lastConnectedAt, failedAttempts, refresh };
}
