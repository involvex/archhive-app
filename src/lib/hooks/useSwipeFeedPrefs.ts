import { useCallback, useEffect, useState } from "react";
import { normalizeBlockedTags } from "@/lib/tagBlocklist";

/**
 * Persistent preferences for the Explore swipe feed (Reels-style mode).
 *
 * Stored in localStorage (same pattern as `src/lib/shortcuts/prefs.ts` —
 * frontend-only, no AppSettings migration): selected sources, the global
 * category/tag exclude list, the last chosen Explore view mode, and the
 * local-only "liked" item ids (there is no MediaItem favourite API yet).
 */
export const SWIPE_FEED_PREFS_KEY = "archhive.swipeFeed.prefs.v1";

/** Max liked ids retained so the blob can't grow unbounded. */
export const SWIPE_LIKED_CAP = 500;

export type SwipeViewMode = "grid" | "swipe";

/**
 * Gender buckets the swipe feed can be restricted to. `any` = no filter.
 * Items whose listing has no gender pass only under `any`.
 */
export type SwipeGender = "any" | "female" | "male" | "couple" | "trans";
/** Gender buckets that can be selected together. Empty list = any. */
export type SwipeGenderId = Exclude<SwipeGender, "any">;

export const SWIPE_GENDERS: readonly { id: SwipeGender; label: string }[] = [
  { id: "any", label: "Any" },
  { id: "female", label: "Female" },
  { id: "male", label: "Male" },
  { id: "couple", label: "Couple" },
  { id: "trans", label: "Trans" },
];

export const SWIPE_GENDER_IDS: readonly SwipeGenderId[] = ["female", "male", "couple", "trans"];

/**
 * Normalize a site's raw gender value (`MediaItem.gender`) to a bucket.
 * Chaturbate roomlist sends single letters (`f`/`m`/`c`/`t`); Stripchat
 * sends `genderGroup` values like `"F"`/`"M"`/`"C"`/`"T"` (also parsed
 * into the same field). Returns `null` when unknown.
 */
export function normalizeSwipeGender(raw: string | null | undefined): SwipeGender | null {
  if (!raw) return null;
  const g = raw.trim().toLowerCase();
  if (
    g === "f" ||
    g === "female" ||
    g === "woman" ||
    g === "women" ||
    g === "girl" ||
    g === "girls"
  ) {
    return "female";
  }
  if (g === "m" || g === "male" || g === "man" || g === "men" || g === "guy" || g === "guys") {
    return "male";
  }
  if (g === "c" || g === "couple" || g === "couples") return "couple";
  if (g === "t" || g === "trans" || g === "transgender" || g === "shemale" || g === "transsexual") {
    return "trans";
  }
  return null;
}

export interface SwipeFeedPrefs {
  /** Feed-level source ids (see {@link SWIPE_SOURCES}); never empty. */
  sources: string[];
  /** Global exclude list — items carrying any of these tags are hidden. */
  excludeCategories: string[];
  /** Selected gender buckets. Empty = no gender filter (any). */
  genders: SwipeGenderId[];
  viewMode: SwipeViewMode;
  /** Local-only liked MediaItem ids (`site_id:url` keys, see useSwipeFeed). */
  likedIds: string[];
}

export interface SwipeSource {
  id: string;
  label: string;
  /** Real site adapter id passed to `api.browse`. */
  siteId: string;
  kind: "live" | "vod";
}

/**
 * Sources offered in the swipe feed picker, in display order.
 *
 * v1 is live-only: Chaturbate + Stripchat. CamsFinder is intentionally
 * absent — it cannot stream or embed in-app today (its resolver errors for
 * most underlying sites and `derive_embed_url` returns ""), so it would
 * only ever render poster cards. Tube VOD sources slot in here later
 * (`kind: "vod"`) without a prefs migration; the sanitizer drops any
 * persisted id that is not in this list, so stale ids self-heal.
 */
export const SWIPE_SOURCES: readonly SwipeSource[] = [
  { id: "chaturbate-live", label: "Chaturbate Live", siteId: "chaturbate", kind: "live" },
  { id: "stripchat-live", label: "Stripchat Live", siteId: "stripchat", kind: "live" },
];

export const DEFAULT_SWIPE_FEED_PREFS: SwipeFeedPrefs = {
  sources: SWIPE_SOURCES.map((s) => s.id),
  excludeCategories: [],
  genders: [],
  viewMode: "grid",
  likedIds: [],
};

const KNOWN_SOURCE_IDS = new Set(SWIPE_SOURCES.map((s) => s.id));
const KNOWN_GENDER_IDS = new Set<SwipeGenderId>(SWIPE_GENDER_IDS);

function isGenderId(raw: unknown): raw is SwipeGenderId {
  return typeof raw === "string" && KNOWN_GENDER_IDS.has(raw as SwipeGenderId);
}

/** Bitmask for persisted feed-bucket selection (not gender metadata). */
const FEED_BUCKET_MASK = {
  female: 1,
  male: 2,
  couple: 4,
  trans: 8,
} as const satisfies Record<SwipeGenderId, number>;

const FEED_BUCKET_MASK_MAX =
  FEED_BUCKET_MASK.female |
  FEED_BUCKET_MASK.male |
  FEED_BUCKET_MASK.couple |
  FEED_BUCKET_MASK.trans;

function storageMaskFromFeedBuckets(ids: readonly SwipeGenderId[]): number {
  let mask = 0;
  for (const id of ids) {
    mask |= FEED_BUCKET_MASK[id];
  }
  return mask;
}

function feedBucketsFromStorageMask(mask: unknown): SwipeGenderId[] | undefined {
  if (
    typeof mask !== "number" ||
    !Number.isInteger(mask) ||
    mask < 0 ||
    mask > FEED_BUCKET_MASK_MAX
  ) {
    return undefined;
  }
  if (mask === 0) return [];
  const out: SwipeGenderId[] = [];
  if (mask & FEED_BUCKET_MASK.female) out.push("female");
  if (mask & FEED_BUCKET_MASK.male) out.push("male");
  if (mask & FEED_BUCKET_MASK.couple) out.push("couple");
  if (mask & FEED_BUCKET_MASK.trans) out.push("trans");
  return out;
}

/** Coerce stored genders; migrate the old single `gender` field. */
export function sanitizeGenders(raw: unknown, legacyGender?: unknown): SwipeGenderId[] {
  const out: SwipeGenderId[] = [];
  const seen = new Set<SwipeGenderId>();
  const push = (id: SwipeGenderId) => {
    if (seen.has(id)) return;
    seen.add(id);
    out.push(id);
  };
  if (Array.isArray(raw)) {
    for (const entry of raw) {
      if (isGenderId(entry)) push(entry);
    }
    return SWIPE_GENDER_IDS.filter((id) => seen.has(id));
  }
  if (isGenderId(legacyGender)) return [legacyGender];
  return [];
}

function sanitizeSources(raw: unknown): string[] {
  if (!Array.isArray(raw)) return [...DEFAULT_SWIPE_FEED_PREFS.sources];
  const valid = raw.filter(
    (id): id is string => typeof id === "string" && KNOWN_SOURCE_IDS.has(id),
  );
  const deduped = [...new Set(valid)];
  return deduped.length > 0 ? deduped : [...DEFAULT_SWIPE_FEED_PREFS.sources];
}

function sanitizeLikedIds(raw: unknown): string[] {
  if (!Array.isArray(raw)) return [];
  const out: string[] = [];
  const seen = new Set<string>();
  for (const id of raw) {
    if (typeof id !== "string" || !id.trim()) continue;
    const key = id.trim();
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(key);
    if (out.length >= SWIPE_LIKED_CAP) break;
  }
  return out;
}

/** Coerce an untrusted parsed value into a valid prefs object. */
export function sanitizeSwipeFeedPrefs(raw: unknown): SwipeFeedPrefs {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
    return { ...DEFAULT_SWIPE_FEED_PREFS };
  }
  const obj = raw as Record<string, unknown>;
  return {
    sources: sanitizeSources(obj.sources),
    excludeCategories: normalizeBlockedTags(
      Array.isArray(obj.excludeCategories)
        ? obj.excludeCategories.filter((t): t is string => typeof t === "string")
        : [],
    ),
    genders: feedBucketsFromStorageMask(obj.genderMask) ?? sanitizeGenders(obj.genders, obj.gender),
    viewMode: obj.viewMode === "swipe" ? "swipe" : "grid",
    likedIds: sanitizeLikedIds(obj.likedIds),
  };
}

export function loadSwipeFeedPrefs(): SwipeFeedPrefs {
  if (typeof window === "undefined" || typeof localStorage === "undefined") {
    return { ...DEFAULT_SWIPE_FEED_PREFS };
  }
  try {
    const raw = localStorage.getItem(SWIPE_FEED_PREFS_KEY);
    if (!raw) return { ...DEFAULT_SWIPE_FEED_PREFS };
    return sanitizeSwipeFeedPrefs(JSON.parse(raw) as unknown);
  } catch {
    return { ...DEFAULT_SWIPE_FEED_PREFS };
  }
}

export function saveSwipeFeedPrefs(prefs: SwipeFeedPrefs): void {
  if (typeof window === "undefined" || typeof localStorage === "undefined") return;
  try {
    // Persist feed UI prefs as a bitmask for bucket filters (not profile gender).
    const payload = {
      sources: sanitizeSources(prefs.sources),
      excludeCategories: normalizeBlockedTags(
        Array.isArray(prefs.excludeCategories)
          ? prefs.excludeCategories.filter((t): t is string => typeof t === "string")
          : [],
      ),
      genderMask: storageMaskFromFeedBuckets(prefs.genders),
      viewMode: prefs.viewMode === "swipe" ? "swipe" : "grid",
      likedIds: sanitizeLikedIds(prefs.likedIds),
    };
    localStorage.setItem(SWIPE_FEED_PREFS_KEY, JSON.stringify(payload));
  } catch {
    /* storage unavailable */
  }
}

export interface UseSwipeFeedPrefsResult {
  prefs: SwipeFeedPrefs;
  setViewMode: (mode: SwipeViewMode) => void;
  setSources: (sources: string[]) => void;
  toggleSource: (id: string) => void;
  setExcludeCategories: (tags: string[]) => void;
  setGenders: (genders: SwipeGenderId[]) => void;
  toggleGender: (id: SwipeGender) => void;
  toggleLike: (id: string) => void;
  isLiked: (id: string) => boolean;
}

export function useSwipeFeedPrefs(): UseSwipeFeedPrefsResult {
  const [prefs, setPrefs] = useState<SwipeFeedPrefs>(() => loadSwipeFeedPrefs());

  useEffect(() => {
    saveSwipeFeedPrefs(prefs);
  }, [prefs]);

  const setViewMode = useCallback((viewMode: SwipeViewMode) => {
    setPrefs((prev) => (prev.viewMode === viewMode ? prev : { ...prev, viewMode }));
  }, []);

  const setSources = useCallback((sources: string[]) => {
    setPrefs((prev) => ({ ...prev, sources: sanitizeSources(sources) }));
  }, []);

  const toggleSource = useCallback((id: string) => {
    if (!KNOWN_SOURCE_IDS.has(id)) return;
    setPrefs((prev) => {
      const has = prev.sources.includes(id);
      // Keep at least one source selected — an empty feed is a dead end.
      if (has && prev.sources.length <= 1) return prev;
      const next = has ? prev.sources.filter((s) => s !== id) : [...prev.sources, id];
      return { ...prev, sources: SWIPE_SOURCES.map((s) => s.id).filter((s) => next.includes(s)) };
    });
  }, []);

  const setExcludeCategories = useCallback((tags: string[]) => {
    setPrefs((prev) => ({ ...prev, excludeCategories: normalizeBlockedTags(tags) }));
  }, []);

  const setGenders = useCallback((genders: SwipeGenderId[]) => {
    setPrefs((prev) => ({ ...prev, genders: sanitizeGenders(genders) }));
  }, []);

  const toggleGender = useCallback((id: SwipeGender) => {
    setPrefs((prev) => {
      if (id === "any") {
        return prev.genders.length === 0 ? prev : { ...prev, genders: [] };
      }
      if (!isGenderId(id)) return prev;
      const has = prev.genders.includes(id);
      const next = has ? prev.genders.filter((g) => g !== id) : [...prev.genders, id];
      return { ...prev, genders: sanitizeGenders(next) };
    });
  }, []);

  const toggleLike = useCallback((id: string) => {
    const key = id.trim();
    if (!key) return;
    setPrefs((prev) => {
      if (prev.likedIds.includes(key)) {
        return { ...prev, likedIds: prev.likedIds.filter((x) => x !== key) };
      }
      // Newest first; cap keeps the blob bounded.
      return { ...prev, likedIds: [key, ...prev.likedIds].slice(0, SWIPE_LIKED_CAP) };
    });
  }, []);

  const isLiked = useCallback((id: string) => prefs.likedIds.includes(id.trim()), [prefs.likedIds]);

  return {
    prefs,
    setViewMode,
    setSources,
    toggleSource,
    setExcludeCategories,
    setGenders,
    toggleGender,
    toggleLike,
    isLiked,
  };
}
