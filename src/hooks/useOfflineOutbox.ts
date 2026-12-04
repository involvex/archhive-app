import { useSyncExternalStore } from "react";
import {
  getFlushReceiptsSnapshot,
  getOfflineOutboxPendingSnapshot,
  subscribeFlushReceipts,
  subscribeOfflineOutbox,
  type FlushReceipt,
} from "@/lib/offlineOutbox";

/** Pending offline-queue count for Remote LAN badge UI. */
export function useOfflineOutboxCount(): number {
  return useSyncExternalStore(subscribeOfflineOutbox, getOfflineOutboxPendingSnapshot, () => 0);
}

/** Last reconnect flush receipts (in-memory; clears when dismissed). */
export function useLastFlushReceipts(): FlushReceipt[] {
  return useSyncExternalStore(subscribeFlushReceipts, getFlushReceiptsSnapshot, () => []);
}
