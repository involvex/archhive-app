import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "@/lib/api/client";
import {
  flattenAllSitesItems,
  pendingGroups,
  replaceGroup,
  runAllSitesSearch,
  type AllSitesGroup,
  type AllSitesQueryKind,
} from "@/lib/browse/allSites";
import { rankAllSitesGroups } from "@/lib/browse/rank";
import { routedSearchableSites } from "@/lib/browse/sourceRoute";
import { useSiteStatusStore } from "@/lib/stores/siteStatus";
import type { MediaItem, SiteInfo } from "@/lib/types";

export interface UseAllSitesSearchResult {
  groups: AllSitesGroup[];
  items: MediaItem[];
  loading: boolean;
  load: () => Promise<void>;
}

/**
 * Cross-site search (R46). Routes sources from the query, fans out `api.browse`
 * with the same concurrency cap and stale-request drop as trending, then ranks
 * titles locally.
 */
export function useAllSitesSearch(
  sites: SiteInfo[],
  slug: string,
  kind: AllSitesQueryKind,
  enabled = true,
): UseAllSitesSearchResult {
  const targets = routedSearchableSites(sites, slug, kind);
  const [groups, setGroups] = useState<AllSitesGroup[]>(() => pendingGroups(targets));
  const [loading, setLoading] = useState(false);
  const requestIdRef = useRef(0);

  const load = useCallback(async () => {
    const query = slug.trim();
    const currentTargets = routedSearchableSites(sites, query, kind);
    if (!enabled || !query || currentTargets.length === 0) {
      setGroups(pendingGroups(currentTargets));
      setLoading(false);
      return;
    }

    const requestId = ++requestIdRef.current;
    setGroups(pendingGroups(currentTargets));
    setLoading(true);

    const result = await runAllSitesSearch({
      sites,
      slug: query,
      kind,
      browse: (siteId, browseKind, browseSlug, page) =>
        api.browse(siteId, browseKind, browseSlug, page ?? 1),
      isCurrent: () => requestId === requestIdRef.current,
      onGroup: (group) => {
        if (requestId !== requestIdRef.current) return;
        if (group.status === "ok" || group.status === "empty") {
          useSiteStatusStore.getState().clearError(group.siteId);
        } else if (group.error) {
          useSiteStatusStore.getState().recordError(group.siteId, group.error);
        }
        setGroups((prev) => rankAllSitesGroups(replaceGroup(prev, group), query));
      },
    });

    if (result.stale || requestId !== requestIdRef.current) return;

    setGroups(rankAllSitesGroups(result.groups, query));
    setLoading(false);
  }, [enabled, kind, slug, sites]);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void load();
  }, [load]);

  return { groups, items: flattenAllSitesItems(groups), loading, load };
}
