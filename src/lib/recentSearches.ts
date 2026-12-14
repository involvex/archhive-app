import { incognitoBlocks } from "@/lib/incognito";

export const RECENT_SEARCHES_KEY = "archhive_recent_searches";
export const RECENT_SEARCHES_MAX = 10;

export interface RecentSearchEntry {
  site: string;
  kind: string;
  slug: string;
}

/**
 * Append a browse recent entry, or leave the list unchanged while incognito
 * (R45). Persistence is optional so tests can inject a no-op storage.
 */
export function appendRecentSearch(
  prev: RecentSearchEntry[],
  entry: RecentSearchEntry,
  storage: Pick<Storage, "setItem"> | null = typeof localStorage !== "undefined"
    ? localStorage
    : null,
): RecentSearchEntry[] {
  if (incognitoBlocks("browse-recent")) return prev;

  const filtered = prev.filter((r) => r.slug !== entry.slug || r.site !== entry.site);
  const next = [entry, ...filtered].slice(0, RECENT_SEARCHES_MAX);
  try {
    storage?.setItem(RECENT_SEARCHES_KEY, JSON.stringify(next));
  } catch {
    /* private mode / quota */
  }
  return next;
}

export function loadRecentSearches(
  storage: Pick<Storage, "getItem"> | null = typeof localStorage !== "undefined"
    ? localStorage
    : null,
): RecentSearchEntry[] {
  try {
    const raw = storage?.getItem(RECENT_SEARCHES_KEY);
    return raw ? (JSON.parse(raw) as RecentSearchEntry[]) : [];
  } catch {
    return [];
  }
}

export function clearRecentSearchesStorage(
  storage: Pick<Storage, "removeItem"> | null = typeof localStorage !== "undefined"
    ? localStorage
    : null,
): void {
  try {
    storage?.removeItem(RECENT_SEARCHES_KEY);
  } catch {
    /* ignore */
  }
}
