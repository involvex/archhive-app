import type { MediaItem } from "@/lib/types";
import type { AllSitesGroup } from "./allSites";
import { javCodeFromQuery, normalizeQuery } from "./queryIntent";
import { expandQueryTerms } from "./synonyms";

const BEST_MATCH_LIMIT = 12;

function haystack(item: MediaItem): string {
  return [item.title, item.channel, item.description, ...item.performers, ...item.tags]
    .filter(Boolean)
    .join(" ")
    .toLowerCase();
}

function includesTerm(text: string, term: string): boolean {
  if (!term) return false;
  if (term.includes(" ")) return text.includes(term);
  const escaped = term.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return new RegExp(`(?:^|[^a-z0-9])${escaped}(?:$|[^a-z0-9])`, "i").test(text);
}

/** Score one listing against the query, synonyms, and JAV code variants. */
export function scoreMediaItem(item: MediaItem, query: string): number {
  const text = haystack(item);
  const title = item.title.toLowerCase();
  const phrase = normalizeQuery(query).toLowerCase();
  if (!phrase) return 0;

  let score = 0;
  if (title.includes(phrase)) score += 100;
  else if (text.includes(phrase)) score += 60;

  const jav = javCodeFromQuery(query);
  if (jav) {
    const compact = jav.replace(/-/g, "").toLowerCase();
    const titleCompact = title.replace(/[^a-z0-9]/g, "");
    if (title.includes(jav.toLowerCase()) || titleCompact.includes(compact)) score += 80;
  }

  const terms = expandQueryTerms(query);
  let titleHits = 0;
  for (const term of terms) {
    if (term === phrase) continue;
    if (includesTerm(title, term) || title.includes(term)) {
      score += 12;
      titleHits += 1;
    } else if (item.performers.some((name) => name.toLowerCase().includes(term))) {
      score += 18;
    } else if (item.tags.some((tag) => tag.toLowerCase().includes(term))) {
      score += 10;
    } else if (includesTerm(text, term)) {
      score += 4;
    }
  }
  if (terms.length > 1 && titleHits >= Math.min(2, terms.length - 1)) score += 20;
  return score;
}

export function rankMediaItems(items: MediaItem[], query: string): MediaItem[] {
  return items
    .map((item, index) => ({ item, index, score: scoreMediaItem(item, query) }))
    .sort((a, b) => b.score - a.score || a.index - b.index)
    .map((row) => row.item);
}

function groupRank(group: AllSitesGroup): number {
  switch (group.status) {
    case "ok":
      return 0;
    case "pending":
      return 1;
    case "empty":
      return 2;
    case "needs login":
      return 3;
    case "failed":
      return 4;
    default: {
      const _exhaustive: never = group.status;
      return _exhaustive;
    }
  }
}

/** Rank items inside each site, then order sites by their best title match. */
export function rankAllSitesGroups(groups: AllSitesGroup[], query: string): AllSitesGroup[] {
  const ranked = groups.map((group) => ({
    ...group,
    items: rankMediaItems(group.items, query),
  }));
  return ranked
    .map((group, index) => ({
      group,
      index,
      best: group.items.reduce((max, item) => Math.max(max, scoreMediaItem(item, query)), 0),
    }))
    .sort((a, b) => {
      const status = groupRank(a.group) - groupRank(b.group);
      if (status !== 0) return status;
      if (b.best !== a.best) return b.best - a.best;
      if (b.group.items.length !== a.group.items.length) {
        return b.group.items.length - a.group.items.length;
      }
      return a.index - b.index;
    })
    .map((row) => row.group);
}

/** Mixed top hits across sites, de-duplicated by URL. */
export function bestAllSitesMatches(
  groups: AllSitesGroup[],
  query: string,
  limit = BEST_MATCH_LIMIT,
): MediaItem[] {
  const seen = new Set<string>();
  const scored: { item: MediaItem; score: number }[] = [];
  for (const group of groups) {
    for (const item of group.items) {
      const key = item.url.trim().toLowerCase() || `${item.site_id}:${item.id}`;
      if (seen.has(key)) continue;
      seen.add(key);
      scored.push({ item, score: scoreMediaItem(item, query) });
    }
  }
  return scored
    .sort((a, b) => b.score - a.score)
    .slice(0, Math.max(0, limit))
    .map((row) => row.item);
}
