import { incognitoBlocks } from "@/lib/incognito";

export const FIND_RECENT_KEY = "findtools:recent";
export const FIND_RECENT_MAX = 10;

export interface FindRecentEntry {
  query: string;
  at: string;
}

export function loadFindRecent(
  storage: Pick<Storage, "getItem"> | null = typeof localStorage !== "undefined"
    ? localStorage
    : null,
): FindRecentEntry[] {
  try {
    const raw = storage?.getItem(FIND_RECENT_KEY);
    const parsed: unknown = raw ? JSON.parse(raw) : [];
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter(
        (row): row is FindRecentEntry =>
          Boolean(row) &&
          typeof row === "object" &&
          typeof (row as FindRecentEntry).query === "string" &&
          typeof (row as FindRecentEntry).at === "string",
      )
      .slice(0, FIND_RECENT_MAX);
  } catch {
    return [];
  }
}

/** Append a Find recent, or leave unchanged while incognito (R45). */
export function appendFindRecent(
  prev: FindRecentEntry[],
  entry: FindRecentEntry,
  storage: Pick<Storage, "setItem"> | null = typeof localStorage !== "undefined"
    ? localStorage
    : null,
): FindRecentEntry[] {
  if (incognitoBlocks("recently-viewed")) return prev;
  const query = entry.query.trim();
  if (!query) return prev;
  const filtered = prev.filter((row) => row.query !== query);
  const next = [{ query, at: entry.at }, ...filtered].slice(0, FIND_RECENT_MAX);
  try {
    storage?.setItem(FIND_RECENT_KEY, JSON.stringify(next));
  } catch {
    /* private mode / quota */
  }
  return next;
}
