import { createFileRoute, Link, useNavigate } from "@tanstack/react-router";
import { useCallback, useEffect, useMemo, useState } from "react";
import { ArrowLeft, Search } from "lucide-react";
import { toast } from "react-hot-toast";
import { api } from "@/lib/api/client";
import { getPluginBrowseSites } from "@/lib/plugins/loader";
import { mergeSiteLists } from "@/lib/sites/catalog";
import { useAllSitesSearch } from "@/lib/hooks/useAllSitesSearch";
import { useMediaQuery } from "@/lib/hooks/useMediaQuery";
import { usePullToRefresh } from "@/lib/hooks/usePullToRefresh";
import { isOfflineQueuedError } from "@/lib/offlineOutbox";
import type { AllSitesQueryKind, AllSitesStatus } from "@/lib/browse/allSites";
import { bestAllSitesMatches } from "@/lib/browse/rank";
import { classifyQuery } from "@/lib/browse/queryIntent";
import { routeAllSitesSources, sourceRouteNote } from "@/lib/browse/sourceRoute";
import type { MediaItem, SiteInfo } from "@/lib/types";
import { SceneCard, type CardItem } from "@/components/SceneCard";
import { BrowseItemDetailsDialog } from "@/components/BrowseItemDetailsDialog";
import { UrlPlayerDialog } from "@/components/UrlPlayerDialog";
import {
  applyLocalFilters,
  BrowseFilterBar,
  EMPTY_LOCAL_FILTERS,
  localFiltersActive,
  type LocalFilters,
} from "@/components/BrowseFilterBar";
import { SiteAvatar } from "@/components/SitePicker";
import { SiteStatusBadges } from "@/components/SiteStatusBadges";
import { SkeletonGrid } from "@/components/SkeletonGrid";
import { EmptyState } from "@/components/EmptyState";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useSiteStatusStore } from "@/lib/stores/siteStatus";

export const Route = createFileRoute("/browse/all/$slug")({
  component: AllSitesSearchPage,
  validateSearch: (search: Record<string, unknown>): { kind?: AllSitesQueryKind } => {
    return search.kind === "tag" ? { kind: "tag" } : {};
  },
});

function statusLabel(status: AllSitesStatus): string {
  switch (status) {
    case "pending":
      return "Searching";
    case "ok":
      return "OK";
    case "empty":
      return "Empty";
    case "needs login":
      return "Needs login";
    case "failed":
      return "Failed";
    default: {
      const _exhaustive: never = status;
      return _exhaustive;
    }
  }
}

function statusClass(status: AllSitesStatus): string {
  switch (status) {
    case "pending":
      return "bg-[var(--color-secondary)] text-[var(--color-muted-foreground)]";
    case "ok":
      return "bg-emerald-950/50 text-emerald-300";
    case "empty":
      return "bg-[var(--color-secondary)] text-[var(--color-muted-foreground)]";
    case "needs login":
      return "bg-amber-950/50 text-amber-200";
    case "failed":
      return "bg-rose-950/50 text-rose-300";
    default: {
      const _exhaustive: never = status;
      return _exhaustive;
    }
  }
}

function errorText(e: unknown): string {
  return e instanceof Error ? e.message : String(e ?? "");
}

function AllSitesSearchPage() {
  const { slug } = Route.useParams();
  const routeSearch = Route.useSearch();
  const kind: AllSitesQueryKind = routeSearch.kind === "tag" ? "tag" : "search";
  const navigate = useNavigate();
  const isPhone = useMediaQuery("(max-width: 767px)");
  const lastErrors = useSiteStatusStore((s) => s.lastErrors);

  const [sites, setSites] = useState<SiteInfo[]>(() => mergeSiteLists([], getPluginBrowseSites()));
  const [cookieSiteIds, setCookieSiteIds] = useState<Set<string>>(() => new Set());
  const routeQuery = kind === "tag" ? `#${slug}` : slug;
  const [queryInput, setQueryInput] = useState(routeQuery);
  const [querySeed, setQuerySeed] = useState(routeQuery);
  const [infoItem, setInfoItem] = useState<MediaItem | null>(null);
  const [watchItem, setWatchItem] = useState<MediaItem | null>(null);
  const [localFilters, setLocalFilters] = useState<LocalFilters>(EMPTY_LOCAL_FILTERS);

  const { groups, items, loading, load } = useAllSitesSearch(sites, slug, kind);

  if (querySeed !== routeQuery) {
    setQuerySeed(routeQuery);
    setQueryInput(routeQuery);
  }

  useEffect(() => {
    let cancelled = false;
    void api
      .listSites()
      .then((apiSites) => {
        if (!cancelled) setSites(mergeSiteLists(apiSites, getPluginBrowseSites()));
      })
      .catch(() => {
        if (!cancelled) setSites(mergeSiteLists([], getPluginBrowseSites()));
      });
    void api
      .listCookieSites()
      .then((rows) => {
        if (!cancelled) setCookieSiteIds(new Set(rows.map((row) => row.site_id)));
      })
      .catch(() => {
        if (!cancelled) setCookieSiteIds(new Set());
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const handleRefresh = useCallback(async () => {
    await load();
  }, [load]);

  const { containerRef, pullDistance, refreshing } = usePullToRefresh({
    onRefresh: handleRefresh,
    disabled: false,
  });

  const handleCardClick = useCallback((item: CardItem) => {
    if ("site_id" in item) setWatchItem(item);
  }, []);

  async function handleDownload(item: MediaItem) {
    try {
      await api.queueDownload(item.url, item.site_id, item.title);
      toast.success("Added to downloads");
    } catch (e) {
      if (isOfflineQueuedError(e)) {
        toast.success(e.message);
        return;
      }
      toast.error(`Download failed: ${errorText(e)}`);
    }
  }

  const submitQuery = useCallback(() => {
    let next = queryInput.trim();
    if (!next) return;
    let nextKind: AllSitesQueryKind = "search";
    if (next.startsWith("#")) {
      next = next.slice(1).trim();
      if (!next) return;
      nextKind = "tag";
    }
    if (next.startsWith("http")) {
      void navigate({ to: "/browse/by-url", search: { url: next } });
      return;
    }
    void navigate({
      to: "/browse/all/$slug",
      params: { slug: next },
      search: nextKind === "tag" ? { kind: "tag" } : {},
    });
  }, [navigate, queryInput]);

  const sitesById = useMemo(() => new Map(sites.map((site) => [site.id, site])), [sites]);
  const route = useMemo(() => routeAllSitesSources(sites, slug, kind), [sites, slug, kind]);
  const routeNote = sourceRouteNote(classifyQuery(slug, kind), route.skipped.length);
  const settled = groups.filter((group) => group.status !== "pending");
  const filteredGroups = useMemo(
    () =>
      groups.map((group) => ({
        ...group,
        items: applyLocalFilters(group.items, localFilters),
      })),
    [groups, localFilters],
  );
  const bestMatches = useMemo(
    () => applyLocalFilters(bestAllSitesMatches(filteredGroups, slug), localFilters),
    [filteredGroups, localFilters, slug],
  );
  const hitCount = filteredGroups.reduce((sum, group) => sum + group.items.length, 0);
  const loadedCount = items.length;
  const filteredOut = loadedCount - hitCount;
  const filtersActive = localFiltersActive(localFilters);
  const showEmpty = !loading && settled.length > 0 && hitCount === 0;

  return (
    <div ref={containerRef} className="space-y-4">
      {pullDistance > 0 && (
        <div
          className="flex items-center justify-center overflow-hidden transition-height"
          style={{ height: pullDistance }}
        >
          <div
            className={`text-xs transition-opacity ${pullDistance > 60 ? "text-[var(--color-primary)]" : "text-[var(--color-muted-foreground)]"}`}
          >
            {refreshing
              ? "Refreshing..."
              : pullDistance > 60
                ? "Release to refresh"
                : "Pull to refresh"}
          </div>
        </div>
      )}

      <div className="flex items-center gap-2">
        <Link
          to="/browse"
          aria-label="Back to Browse"
          className="-ml-1.5 shrink-0 rounded-full p-1.5 text-[var(--color-muted-foreground)] hover:bg-[var(--color-muted)] hover:text-[var(--color-foreground)]"
        >
          <ArrowLeft className="h-5 w-5" />
        </Link>
        <div className="min-w-0 flex-1">
          <h2 className="truncate text-lg font-bold leading-tight md:text-2xl">All sites</h2>
          <p className="truncate text-xs text-[var(--color-muted-foreground)]">
            {kind === "tag" ? "Tag" : "Search"} · {slug}
            {hitCount > 0 ? ` · ${hitCount} result${hitCount === 1 ? "" : "s"}` : ""}
          </p>
        </div>
      </div>

      <div className="flex gap-2">
        <Input
          placeholder="Search, #tag or paste a URL"
          value={queryInput}
          onChange={(e) => setQueryInput(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && submitQuery()}
          className="h-10 flex-1"
        />
        <Button onClick={submitQuery} disabled={!queryInput.trim()} className="h-10 shrink-0">
          <Search className="h-4 w-4 sm:mr-2" />
          <span className="hidden sm:inline">Search</span>
        </Button>
        <Button
          variant="outline"
          className="h-10 shrink-0"
          onClick={() =>
            void navigate({
              to: "/browse/find",
              search: { q: slug },
            })
          }
        >
          Find
        </Button>
      </div>

      <BrowseFilterBar
        kind={kind === "tag" ? "tag" : "search"}
        filters={{}}
        onFiltersChange={() => undefined}
        local={localFilters}
        onLocalChange={setLocalFilters}
      />
      {filtersActive && filteredOut > 0 && (
        <p className="text-xs text-[var(--color-muted-foreground)]">
          {filteredOut} loaded {filteredOut === 1 ? "result" : "results"} filtered out.
        </p>
      )}
      {routeNote && <p className="text-xs text-[var(--color-muted-foreground)]">{routeNote}</p>}

      {groups.length > 0 && (
        <div className="flex flex-wrap gap-1.5">
          {groups.map((group) => (
            <span
              key={group.siteId}
              className={`inline-flex items-center rounded-full px-2.5 py-1 text-[11px] font-medium ${statusClass(group.status)}`}
              title={group.error ?? statusLabel(group.status)}
            >
              {group.displayName}: {statusLabel(group.status)}
            </span>
          ))}
        </div>
      )}

      {loading && items.length === 0 && <SkeletonGrid count={12} cols={isPhone ? 2 : 3} />}

      {bestMatches.length > 0 && (
        <section className="space-y-2">
          <h3 className="text-sm font-semibold">Best matches</h3>
          <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-3 md:grid-cols-4 md:gap-3 lg:grid-cols-5 xl:grid-cols-6">
            {bestMatches.map((item) => (
              <SceneCard
                key={`best:${item.site_id}:${item.id}`}
                item={item}
                compactActions={isPhone}
                onDownload={(i) => void handleDownload(i)}
                onInfo={setInfoItem}
                onWatch={setWatchItem}
                onClick={handleCardClick}
              />
            ))}
          </div>
        </section>
      )}

      {filteredGroups.map((group) => {
        const original = groups.find((g) => g.siteId === group.siteId);
        const site = sitesById.get(group.siteId);
        if (group.status === "pending" && (original?.items.length ?? 0) === 0) return null;
        const hiddenByFilter =
          filtersActive && (original?.items.length ?? 0) > 0 && group.items.length === 0;
        return (
          <section key={group.siteId} className="space-y-2">
            <div className="flex flex-wrap items-center gap-2">
              {site && <SiteAvatar site={site} size="sm" />}
              <h3 className="text-sm font-semibold">{group.displayName}</h3>
              <span
                className={`rounded-full px-2 py-0.5 text-[10px] font-medium ${statusClass(group.status)}`}
              >
                {statusLabel(group.status)}
              </span>
              {site && (
                <SiteStatusBadges
                  compact
                  hasCookies={cookieSiteIds.has(site.id)}
                  requiresCookies={site.requires_cookies}
                  lastError={lastErrors[site.id] ?? null}
                />
              )}
              <Link
                to="/browse/$site/$kind/$slug"
                params={{
                  site: group.siteId,
                  kind: kind === "tag" && site?.supported_kinds.includes("tag") ? "tag" : "search",
                  slug,
                }}
                className="ml-auto text-xs text-[var(--color-muted-foreground)] hover:text-[var(--color-foreground)]"
              >
                Open on {group.displayName}
              </Link>
            </div>
            {group.status === "needs login" && (
              <p className="text-xs text-amber-200">
                {group.displayName} needs a login or cookies. Other sites still show below.
              </p>
            )}
            {group.status === "failed" && (
              <p className="text-xs text-rose-300">{group.error ?? "This site failed."}</p>
            )}
            {group.status === "empty" && (
              <p className="text-xs text-[var(--color-muted-foreground)]">
                No results on this site.
              </p>
            )}
            {hiddenByFilter && (
              <p className="text-xs text-[var(--color-muted-foreground)]">
                No matching results on this site.
              </p>
            )}
            {group.items.length > 0 && (
              <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-3 md:grid-cols-4 md:gap-3 lg:grid-cols-5 xl:grid-cols-6">
                {group.items.map((item) => (
                  <SceneCard
                    key={`${group.siteId}:${item.id}`}
                    item={item}
                    compactActions={isPhone}
                    onDownload={(i) => void handleDownload(i)}
                    onInfo={setInfoItem}
                    onWatch={setWatchItem}
                    onClick={handleCardClick}
                  />
                ))}
              </div>
            )}
          </section>
        );
      })}

      {showEmpty && (
        <EmptyState
          icon={<Search className="h-8 w-8" />}
          title="No items found"
          description={
            filtersActive && loadedCount > 0
              ? "No loaded results match the current filters. Reset filters or try a different search."
              : "Try a different search term. Sites that failed or need login are listed above."
          }
        />
      )}

      <BrowseItemDetailsDialog
        item={infoItem}
        open={infoItem !== null}
        onClose={() => setInfoItem(null)}
      />

      <UrlPlayerDialog
        item={watchItem}
        playlist={filteredGroups.flatMap((group) => group.items)}
        open={watchItem !== null}
        onClose={() => setWatchItem(null)}
        onSelectItem={setWatchItem}
      />
    </div>
  );
}
