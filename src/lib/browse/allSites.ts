import { classifySiteError } from "@/lib/sites/status";
import type { BrowseKind, BrowsePage, MediaItem, SiteInfo } from "@/lib/types";
import { browseSlugForQuery } from "./queryIntent";
import { routedSearchableSites } from "./sourceRoute";
import { synonymBrowseSlug } from "./synonyms";

/** Max concurrent site searches. Matches trending so All sites cannot flood hosts. */
export const ALL_SITES_CONCURRENCY = 3;

export { ALL_SITES_SKIP_IDS } from "./sourceRoute";

export type AllSitesQueryKind = "search" | "tag";

export type AllSitesStatus = "pending" | "ok" | "empty" | "needs login" | "failed";

export interface AllSitesGroup {
  siteId: string;
  displayName: string;
  status: AllSitesStatus;
  items: MediaItem[];
  error?: string;
}

export type AllSitesBrowseFn = (
  siteId: string,
  kind: BrowseKind,
  slug: string,
  page?: number,
) => Promise<BrowsePage>;

export { searchableSites } from "./sourceRoute";

/** Tag queries use `tag` when the site supports it; otherwise fall back to `search`. */
export function browseKindForAllSites(site: SiteInfo, kind: AllSitesQueryKind): BrowseKind {
  if (kind === "tag" && site.supported_kinds.includes("tag")) return "tag";
  return "search";
}

export function statusFromBrowseResult(
  items: MediaItem[],
): Extract<AllSitesStatus, "ok" | "empty"> {
  return items.length > 0 ? "ok" : "empty";
}

export function statusFromBrowseError(
  message: string,
): Extract<AllSitesStatus, "needs login" | "failed"> {
  return classifySiteError(message) === "auth" ? "needs login" : "failed";
}

export function pendingGroups(sites: SiteInfo[]): AllSitesGroup[] {
  return sites.map((site) => ({
    siteId: site.id,
    displayName: site.display_name,
    status: "pending",
    items: [],
  }));
}

export function replaceGroup(groups: AllSitesGroup[], next: AllSitesGroup): AllSitesGroup[] {
  return groups.map((group) => (group.siteId === next.siteId ? next : group));
}

/** True when a later search started and this load must not publish results. */
export function isStaleRequest(startedId: number, currentId: number): boolean {
  return startedId !== currentId;
}

function errorMessage(err: unknown): string {
  if (err instanceof Error) return err.message;
  return String(err ?? "Search failed");
}

export interface RunAllSitesSearchOptions {
  sites: SiteInfo[];
  slug: string;
  kind: AllSitesQueryKind;
  browse: AllSitesBrowseFn;
  concurrency?: number;
  /** When this returns false, callers should discard the result. */
  isCurrent?: () => boolean;
  onGroup?: (group: AllSitesGroup) => void;
}

export interface RunAllSitesSearchResult {
  stale: boolean;
  groups: AllSitesGroup[];
}

/**
 * Fan out page-1 browse calls with a worker pool. One site failure does not
 * abort the others. `onGroup` fires as each site settles so the UI can fill in.
 */
export async function runAllSitesSearch(
  options: RunAllSitesSearchOptions,
): Promise<RunAllSitesSearchResult> {
  const rawSlug = options.slug.trim();
  const slug = browseSlugForQuery(rawSlug, options.kind);
  const targets = routedSearchableSites(options.sites, rawSlug, options.kind);
  const groups = pendingGroups(targets);
  const byId = new Map(groups.map((group) => [group.siteId, group]));
  const isCurrent = options.isCurrent ?? (() => true);

  if (!slug || targets.length === 0) {
    return { stale: !isCurrent(), groups };
  }

  const searchWave = async (waveSlug: string) => {
    const queue = [...targets];
    const concurrency = Math.max(1, options.concurrency ?? ALL_SITES_CONCURRENCY);

    const worker = async () => {
      for (;;) {
        if (!isCurrent()) return;
        const site = queue.shift();
        if (!site) return;
        const kind = browseKindForAllSites(site, options.kind);
        let next: AllSitesGroup;
        try {
          const page = await options.browse(site.id, kind, waveSlug, 1);
          next = {
            siteId: site.id,
            displayName: site.display_name,
            status: statusFromBrowseResult(page.items),
            items: page.items,
          };
        } catch (err) {
          const message = errorMessage(err).replace(/^site error:\s*/i, "");
          next = {
            siteId: site.id,
            displayName: site.display_name,
            status: statusFromBrowseError(message),
            items: [],
            error: message,
          };
        }
        byId.set(site.id, next);
        if (isCurrent()) options.onGroup?.(next);
      }
    };

    await Promise.all(
      Array.from({ length: Math.min(concurrency, targets.length) }, () => worker()),
    );
  };

  await searchWave(slug);

  const hitCount = targets.reduce((sum, site) => sum + (byId.get(site.id)?.items.length ?? 0), 0);
  const retrySlug = hitCount === 0 && options.kind === "search" ? synonymBrowseSlug(rawSlug) : null;
  if (retrySlug && retrySlug !== slug && isCurrent()) {
    await searchWave(retrySlug);
  }

  return {
    stale: !isCurrent(),
    groups: targets.map((site) => byId.get(site.id) ?? pendingGroups([site])[0]),
  };
}

export function flattenAllSitesItems(groups: AllSitesGroup[]): MediaItem[] {
  return groups.flatMap((group) => group.items);
}
