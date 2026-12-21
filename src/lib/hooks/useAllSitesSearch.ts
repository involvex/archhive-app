import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "@/lib/api/client";
import {
  flattenAllSitesItems,
  pendingGroups,
  replaceGroup,
  runAllSitesSearch,
  searchableSites,
  type AllSitesGroup,
  type AllSitesQueryKind,
} from "@/lib/browse/allSites";
import { useSiteStatusStore } from "@/lib/stores/siteStatus";
import type { MediaItem, SiteInfo } from "@/lib/types";

export interface UseAllSitesSearchResult {
  groups: AllSitesGroup[];
  items: MediaItem[];
  loading: boolean;
  load: () => Promise<void>;
}

/**
 * Cross-site search (R46). Fans out `api.browse` with the same concurrency cap
 * and stale-request drop as trending.
 */
export function useAllSitesSearch(
  sites: SiteInfo[],
  slug: string,
  kind: AllSitesQueryKind,
  enabled = true,
): UseAllSitesSearchResult {
  const targets = searchableSites(sites);
  const [groups, setGroups] = useState<AllSitesGroup[]>(() => pendingGroups(targets));
  const [loading, setLoading] = useState(false);
  const requestIdRef = useRef(0);

  const load = useCallback(async () => {
    const currentTargets = searchableSites(sites);
    const query = slug.trim();
    if (!enabled || !query || currentTargets.length === 0) {
      setGroups(pendingGroups(currentTargets));
      setLoading(false);
      return;
    }

    const requestId = ++requestIdRef.current;
    setGroups(pendingGroups(currentTargets));
    setLoading(true);

    const result = await runAllSitesSearch({
      sites: currentTargets,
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
        setGroups((prev) => replaceGroup(prev, group));
      },
    });

    if (result.stale || requestId !== requestIdRef.current) return;

    setGroups(result.groups);
    setLoading(false);
  }, [enabled, kind, slug, sites]);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void load();
  }, [load]);

  return { groups, items: flattenAllSitesItems(groups), loading, load };
}
