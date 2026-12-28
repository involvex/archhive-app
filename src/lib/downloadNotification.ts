import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "./tauri";
import type { PendingDownloadNotification } from "./types";

const EMPTY: PendingDownloadNotification = {
  action: "",
  jobIds: "",
  openDownloads: false,
};

/**
 * Pull the pending Android download-notification tap or Pause/Cancel action.
 * Native take+clear; applying Pause/Cancel happens in the same command via
 * the existing `pause_download` / `cancel_download` queue paths.
 */
export async function pollPendingDownloadNotification(): Promise<PendingDownloadNotification> {
  if (!isTauri()) return EMPTY;
  try {
    const pending = await invoke<PendingDownloadNotification>("consume_download_notification");
    return {
      action: pending.action?.trim() ?? "",
      jobIds: pending.jobIds?.trim() ?? "",
      openDownloads: Boolean(pending.openDownloads),
    };
  } catch {
    return EMPTY;
  }
}
