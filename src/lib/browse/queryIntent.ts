import type { AllSitesQueryKind } from "./allSites";

/** Coarse query shape used to pick All-sites sources. */
export type QueryIntent = "jav" | "live" | "reddit" | "tag" | "tube";

const JAV_CODE = /\b([a-z]{2,6})-?(\d{2,5})\b/i;
const FC2_CODE = /\bfc2(?:-?ppv)?-?(\d{5,8})\b/i;
const LIVE_HINT = /\b(live|cam|cams|chaturbate|stripchat|camsfinder)\b/i;
const REDDIT_HINT = /^(?:r\/|\/r\/)/i;

export function normalizeQuery(query: string): string {
  return query.trim().replace(/\s+/g, " ");
}

/** Canonical hyphenated JAV / FC2 code, or null when the query is not a code. */
export function javCodeFromQuery(query: string): string | null {
  const text = normalizeQuery(query);
  if (!text) return null;
  const fc2 = text.match(FC2_CODE);
  if (fc2?.[1] && text.replace(FC2_CODE, "").trim() === "") {
    return `FC2-PPV-${fc2[1]}`;
  }
  const jav = text.match(JAV_CODE);
  if (!jav?.[1] || !jav[2]) return null;
  const leftover = text.replace(JAV_CODE, "").trim();
  if (leftover) return null;
  return `${jav[1].toUpperCase()}-${jav[2]}`;
}

export function classifyQuery(query: string, kind: AllSitesQueryKind): QueryIntent {
  const text = normalizeQuery(query);
  if (kind === "tag") return "tag";
  if (!text) return "tube";
  if (REDDIT_HINT.test(text)) return "reddit";
  if (javCodeFromQuery(text)) return "jav";
  if (LIVE_HINT.test(text)) return "live";
  return "tube";
}

/** Slug sent to site adapters. JAV codes are hyphenated; other queries stay as typed. */
export function browseSlugForQuery(query: string, kind: AllSitesQueryKind): string {
  const text = normalizeQuery(query);
  if (kind === "tag") return text;
  return javCodeFromQuery(text) ?? text;
}
