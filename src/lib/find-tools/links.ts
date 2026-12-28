/** Outbound Find-tool URLs (frontend-only).
 *
 * ArcHive does not scrape or embed these sites. Murmur keyword search is a SPA
 * with no query string, so callers copy the text and open the homepage.
 * Murmur community Find and whos.tv text search accept a query in the URL.
 */

export const MURMUR_HOME_URL = "https://askmurmur.ai/";
export const SAUCEMATCH_HOME_URL = "https://saucematch.com/";
export const WHOS_HOME_URL = "https://whos.tv/en";

const MURMUR_FIND_QUERY_MAX = 600;

/** Encode a query for `?q=` / `?search=` params (spaces as %20). */
export function encodeFindQuery(query: string): string {
  return encodeURIComponent(query);
}

/** Trim a user query. Empty after trim means "no query". */
export function normalizeFindQuery(query: string): string {
  return query.trim();
}

export function murmurHomeUrl(): string {
  return MURMUR_HOME_URL;
}

/** Community Find request form. Returns null when the query is empty. */
export function murmurFindUrl(query: string): string | null {
  const q = normalizeFindQuery(query);
  if (!q) return null;
  return `https://askmurmur.ai/find/new?q=${encodeFindQuery(q.slice(0, MURMUR_FIND_QUERY_MAX))}`;
}

export function saucematchUrl(): string {
  return SAUCEMATCH_HOME_URL;
}

export function whosHomeUrl(): string {
  return WHOS_HOME_URL;
}

/**
 * whos.tv text search. Live site uses `?search=` (not the older `serach` typo).
 * Returns null when the query is empty.
 */
export function whosTextSearchUrl(query: string): string | null {
  const q = normalizeFindQuery(query);
  if (!q) return null;
  return `https://whos.tv/en/result?search=${encodeFindQuery(q)}`;
}

const IMAGE_EXT = /\.(avif|bmp|gif|jpe?g|png|webp)$/i;
const CLIP_EXT = /\.(avi|m4v|mkv|mov|mp4|webm|wmv)$/i;

export function isFindImageName(name: string, mime = ""): boolean {
  if (mime.startsWith("image/")) return true;
  return IMAGE_EXT.test(name);
}

export function isFindClipName(name: string, mime = ""): boolean {
  if (mime.startsWith("video/")) return true;
  return CLIP_EXT.test(name);
}
