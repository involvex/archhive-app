import { create } from "zustand";
import type { ContentRating } from "@/lib/types";
import { useAppLockStore } from "@/lib/stores/appLock";
import { useSettingsStore } from "@/lib/stores/settings";

const RANK: Record<ContentRating, number> = { sfw: 0, nsfw: 1, explicit: 2 };

interface ContentRatingState {
  /** Session ceiling. Resets on restart, like incognito. */
  sessionMax: ContentRating | null;
  setSessionMax: (rating: ContentRating) => boolean;
  effectiveMax: () => ContentRating;
}

export function contentRatingRank(rating: ContentRating | undefined): number {
  return RANK[rating ?? "nsfw"];
}

/** Explicit is visible only when App Lock is off or the session is unlocked. */
export function explicitAllowed(): boolean {
  const settings = useSettingsStore.getState().settings;
  if (settings.app_lock_enabled !== true) return true;
  return useAppLockStore.getState().locked !== true;
}

export const useContentRatingStore = create<ContentRatingState>((set, get) => ({
  sessionMax: null,
  setSessionMax: (rating) => {
    if (rating === "explicit" && !explicitAllowed()) {
      return false;
    }
    set({ sessionMax: rating });
    return true;
  },
  effectiveMax: () => {
    const settingsMax = useSettingsStore.getState().settings.default_max_content_rating ?? "nsfw";
    const session = get().sessionMax ?? settingsMax;
    const capped = explicitAllowed() ? session : session === "explicit" ? "nsfw" : session;
    return contentRatingRank(capped) <= contentRatingRank(settingsMax) ? capped : settingsMax;
  },
}));
