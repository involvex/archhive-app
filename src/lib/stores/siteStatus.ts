import { create } from "zustand";
import { classifySiteError, type SiteErrorClass } from "@/lib/sites/status";

interface SiteStatusState {
  /** Session-only last error class per site id. */
  lastErrors: Record<string, SiteErrorClass>;
  recordError: (siteId: string, message: string) => void;
  clearError: (siteId: string) => void;
}

/**
 * In-memory site status for R48 badges. Not persisted — clears on reload.
 * Cookie presence is loaded separately via `listCookieSites` (ids only).
 */
export const useSiteStatusStore = create<SiteStatusState>((set) => ({
  lastErrors: {},
  recordError: (siteId, message) => {
    const id = siteId.trim();
    if (!id) return;
    const cls = classifySiteError(message);
    set((s) => ({ lastErrors: { ...s.lastErrors, [id]: cls } }));
  },
  clearError: (siteId) => {
    const id = siteId.trim();
    if (!id) return;
    set((s) => {
      if (!(id in s.lastErrors)) return s;
      const next = { ...s.lastErrors };
      delete next[id];
      return { lastErrors: next };
    });
  },
}));
