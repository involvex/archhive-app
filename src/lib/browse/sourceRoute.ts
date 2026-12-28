import type { SiteInfo } from "@/lib/types";
import type { AllSitesQueryKind } from "./allSites";
import { classifyQuery, type QueryIntent } from "./queryIntent";

/** Sites the All sites fan-out never queries, even if they advertise search. */
export const ALL_SITES_SKIP_IDS = new Set([
  "tiktok",
  "instagram",
  "twitter",
  "custom",
  "generic_ytdlp",
]);

/** Listed sites that support search, minus All-sites skip ids. */
export function searchableSites(sites: SiteInfo[]): SiteInfo[] {
  return sites.filter(
    (site) => site.supported_kinds.includes("search") && !ALL_SITES_SKIP_IDS.has(site.id),
  );
}

export const TUBE_SITE_IDS = [
  "pornhub",
  "xvideos",
  "xnxx",
  "xhamster",
  "youporn",
  "eporner",
  "thothub",
  "thisvid",
  "redgifs",
] as const;

export const LIVE_SITE_IDS = ["chaturbate", "stripchat", "camsfinder"] as const;
export const SOCIAL_SITE_IDS = ["youtube", "reddit"] as const;

const TUBE_SET = new Set<string>(TUBE_SITE_IDS);
const LIVE_SET = new Set<string>(LIVE_SITE_IDS);

export interface RoutedSources {
  intent: QueryIntent;
  sites: SiteInfo[];
  skipped: SiteInfo[];
}

function orderByIds(sites: SiteInfo[], ids: readonly string[]): SiteInfo[] {
  const byId = new Map(sites.map((site) => [site.id, site]));
  return ids.flatMap((id) => {
    const site = byId.get(id);
    return site ? [site] : [];
  });
}

function extras(sites: SiteInfo[], known: Set<string>): SiteInfo[] {
  return sites.filter((site) => !known.has(site.id));
}

function partition(
  sites: SiteInfo[],
  keep: (site: SiteInfo) => boolean,
): { kept: SiteInfo[]; skipped: SiteInfo[] } {
  const kept: SiteInfo[] = [];
  const skipped: SiteInfo[] = [];
  for (const site of sites) {
    if (keep(site)) kept.push(site);
    else skipped.push(site);
  }
  return { kept, skipped };
}

/** Pick and order All-sites sources from the query shape. */
export function routeAllSitesSources(
  sites: SiteInfo[],
  query: string,
  kind: AllSitesQueryKind,
): RoutedSources {
  const searchable = searchableSites(sites);
  const intent = classifyQuery(query, kind);
  const known = new Set<string>([...TUBE_SITE_IDS, ...LIVE_SITE_IDS, ...SOCIAL_SITE_IDS]);
  const tubes = orderByIds(searchable, TUBE_SITE_IDS);
  const live = orderByIds(searchable, LIVE_SITE_IDS);
  const social = orderByIds(searchable, SOCIAL_SITE_IDS);
  const plugins = extras(searchable, known);

  if (intent === "jav") {
    const { skipped } = partition(
      searchable,
      (site) => TUBE_SET.has(site.id) || !known.has(site.id),
    );
    return { intent, sites: [...tubes, ...plugins], skipped };
  }

  if (intent === "live") {
    return { intent, sites: [...live, ...tubes, ...plugins, ...social], skipped: [] };
  }

  if (intent === "reddit") {
    const reddit = searchable.filter((site) => site.id === "reddit");
    const { skipped } = partition(
      searchable,
      (site) => site.id === "reddit" || TUBE_SET.has(site.id),
    );
    return { intent, sites: [...reddit, ...tubes], skipped };
  }

  if (intent === "tag") {
    return { intent, sites: [...tubes, ...live, ...plugins, ...social], skipped: [] };
  }

  // Default keyword search: tubes first, then unknown/plugin sites, then social.
  // Live cams stay available from SitePicker; they rarely match tube titles.
  const { skipped } = partition(searchable, (site) => !LIVE_SET.has(site.id));
  return {
    intent,
    sites: [...tubes, ...plugins, ...social],
    skipped,
  };
}

export function routedSearchableSites(
  sites: SiteInfo[],
  query: string,
  kind: AllSitesQueryKind,
): SiteInfo[] {
  return routeAllSitesSources(sites, query, kind).sites;
}

export function sourceRouteNote(intent: QueryIntent, skippedCount: number): string | null {
  if (intent === "jav") {
    return skippedCount > 0
      ? "JAV code search is limited to tube sites so live and social sources stay out of the way."
      : null;
  }
  if (intent === "tube" && skippedCount > 0) {
    return "Keyword search starts with tube sites. Live cam results stay on each cam site Browse page.";
  }
  if (intent === "reddit") {
    return "Subreddit queries search Reddit first, then tube sites.";
  }
  if (intent === "live") {
    return "Live queries search cam sites first.";
  }
  return null;
}
