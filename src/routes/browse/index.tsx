import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { useCallback, useEffect, useMemo, useState } from "react";
import { toast } from "react-hot-toast";
import { api } from "@/lib/api/client";
import { getCapabilities } from "@/lib/runtime";
import { getPluginBrowseSites } from "@/lib/plugins/loader";
import { mergeSiteLists, siteHasCategories } from "@/lib/sites/catalog";
import { useSettingsStore } from "@/lib/stores/settings";
import { isOfflineQueuedError } from "@/lib/offlineOutbox";
import type { BrowseOrientation, PornhubCategoryEntry, SiteInfo } from "@/lib/types";
import { SceneCard } from "@/components/SceneCard";
import { Skeleton } from "@/components/ui/skeleton";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import { ConnectionStatusChip } from "@/components/ConnectionStatusChip";
import {
  Link2,
  Search,
  Clock,
  Radio,
  ArrowRight,
  Tags,
  Heart,
  Newspaper,
  Flame,
  Bookmark,
  RefreshCw,
  Trash2,
  X,
  Zap,
  ZapOff,
  Clapperboard,
} from "lucide-react";
import { isMobileDevice } from "@/lib/tauri";
import { usePullToRefresh } from "@/lib/hooks/usePullToRefresh";
import { useSavedSearches } from "@/lib/hooks/useSavedSearches";
import { clearTrendingCache, useTrending } from "@/lib/hooks/useTrending";
import { useRefreshGuard } from "@/lib/hooks/useRefreshGuard";
import { NewMatchesCard } from "@/components/NewMatchesCard";
import { SitePicker } from "@/components/SitePicker";
import {
  appendRecentSearch,
  clearRecentSearchesStorage,
  loadRecentSearches,
  type RecentSearchEntry,
} from "@/lib/recentSearches";

const ORIENTATIONS: { value: BrowseOrientation; label: string }[] = [
  { value: "straight", label: "Straight" },
  { value: "gay", label: "Gay" },
  { value: "lesbian", label: "Lesbian" },
  { value: "transgender", label: "Trans" },
];

export const Route = createFileRoute("/browse/")({
  component: BrowsePage,
});

function useRecentSearches() {
  const [recent, setRecent] = useState<RecentSearchEntry[]>(() => loadRecentSearches());

  const addRecent = useCallback((entry: RecentSearchEntry) => {
    setRecent((prev) => appendRecentSearch(prev, entry));
  }, []);

  const clearRecent = useCallback(() => {
    setRecent([]);
    clearRecentSearchesStorage();
  }, []);

  return { recent, addRecent, clearRecent };
}

function BrowsePage() {
  const caps = getCapabilities();
  const navigate = useNavigate();
  const { settings } = useSettingsStore();
  const isMobile = isMobileDevice();
  const { recent, addRecent, clearRecent } = useRecentSearches();
  const [sites, setSites] = useState<SiteInfo[]>(() => mergeSiteLists([], getPluginBrowseSites()));

  const [selectedSite, setSelectedSite] = useState("auto");
  const [searchInput, setSearchInput] = useState("");
  const [urlInput, setUrlInput] = useState("");
  const [loadError, setLoadError] = useState("");
  const [urlError, setUrlError] = useState("");
  const [urlLoading, setUrlLoading] = useState(false);
  const needsRemoteSetup =
    caps.showBrowserBanner ||
    (settings.engine_mode === "remote_lan" && !settings.remote_host?.trim());

  // Q41: pull-to-refresh reloads sites + trending + saved searches.
  const reloadSites = useCallback(async () => {
    if (needsRemoteSetup && caps.showBrowserBanner) return;
    try {
      const apiSites = await api.listSites();
      setSites(mergeSiteLists(apiSites, getPluginBrowseSites()));
    } catch (e) {
      setLoadError(e instanceof Error ? e.message : "Failed to load sites");
      setSites(mergeSiteLists([], getPluginBrowseSites()));
    }
  }, [needsRemoteSetup, caps.showBrowserBanner]);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void reloadSites();
  }, [reloadSites]);

  const selectedSiteInfo = sites.find((s) => s.id === selectedSite);

  const handleSearch = useCallback(() => {
    let slug = searchInput.trim();
    if (!slug) return;

    const site = selectedSite;
    let kind: string = "search";

    if (slug.startsWith("#")) {
      slug = slug.slice(1).trim();
      if (!slug) return;
      kind = "tag";
    }

    if (site === "auto") {
      if (slug.startsWith("http")) {
        navigate({ to: "/browse/by-url", search: { url: slug } });
        return;
      }
      // R46: non-URL Auto-detect queries search every site that supports search.
      addRecent({ site: "all", kind, slug });
      navigate({
        to: "/browse/all/$slug",
        params: { slug },
        search: kind === "tag" ? { kind: "tag" } : {},
      });
      return;
    }

    const targetSite = sites.find((s) => s.id === site);
    if (targetSite) {
      if (kind === "search" && !targetSite.supported_kinds.includes("search")) {
        kind = targetSite.supported_kinds[0];
      }
      addRecent({ site: targetSite.id, kind, slug });
      navigate({
        to: "/browse/$site/$kind/$slug",
        params: { site: targetSite.id, kind, slug },
      });
    }
  }, [searchInput, selectedSite, sites, navigate, addRecent]);

  const handlePasteUrl = useCallback(async () => {
    const url = urlInput.trim();
    if (!url) return;
    setUrlLoading(true);
    setUrlError("");
    try {
      await api.queueDownload(url);
      setUrlInput("");
    } catch (e) {
      if (isOfflineQueuedError(e)) {
        setUrlInput("");
        toast.success(e.message);
        return;
      }
      setUrlError(e instanceof Error ? e.message : "Download failed");
    } finally {
      setUrlLoading(false);
    }
  }, [urlInput]);

  const [categories, setCategories] = useState<PornhubCategoryEntry[]>([]);
  const [catOrientation, setCatOrientation] = useState<BrowseOrientation>("straight");
  const [catLoading, setCatLoading] = useState(false);

  // #28 saved searches (watchlist). State + handlers live in the shared hook so
  // /browse and /feed cannot drift.
  const {
    saved,
    checkingId,
    queueing,
    pollStatus,
    newMatches,
    refresh: refreshSaved,
    check: handleCheck,
    dismissNewMatches: closeNewMatches,
    queueAllNewMatches,
    pollAll: handlePollAll,
    toggleAutoQueue: handleToggleAutoQueue,
  } = useSavedSearches();

  useEffect(() => {
    void refreshSaved();
  }, [refreshSaved]);

  async function handleDeleteSaved(id: string) {
    try {
      await api.deleteSavedSearch(id);
      void refreshSaved();
    } catch (e) {
      console.error(e);
    }
  }

  useEffect(() => {
    if (selectedSite !== "pornhub") {
      // eslint-disable-next-line react-hooks/set-state-in-effect
      setCategories([]);
      return;
    }
    setCatLoading(true);
    void api
      .listPornhubCategories(catOrientation)
      .then(setCategories)
      .catch(() => setCategories([]))
      .finally(() => setCatLoading(false));
  }, [selectedSite, catOrientation]);

  // Trending for enabled+known sites. Passes [] when remote setup is missing so
  // the hook skips fetching entirely (browser mode with no host configured).
  const trendingEnabled = useMemo(() => {
    if (needsRemoteSetup && caps.showBrowserBanner) return [];
    const enabled = new Set(settings.trending_sites ?? []);
    return sites.filter((s) => enabled.has(s.id)).map((s) => s.id);
  }, [needsRemoteSetup, caps.showBrowserBanner, settings.trending_sites, sites]);
  const { trending, trendingLoading, load: loadTrending } = useTrending(trendingEnabled);

  // Q41: pull-to-refresh (parity with library scenes + browse detail).
  // Guarded so rapid pulls can't stack duplicate scrape waves.
  const browseRefresh = useCallback(async () => {
    await Promise.allSettled([reloadSites(), loadTrending(), refreshSaved()]);
  }, [reloadSites, loadTrending, refreshSaved]);
  const { refresh: handleRefresh } = useRefreshGuard(browseRefresh);

  const { containerRef, pullDistance, refreshing } = usePullToRefresh({
    // An explicit pull bypasses the 10-minute trending cache.
    onRefresh: () => {
      clearTrendingCache();
      return handleRefresh();
    },
    disabled: false,
  });

  return (
    <div ref={containerRef} className="space-y-6">
      {pullDistance > 0 && (
        <div
          className="flex items-center justify-center transition-height overflow-hidden"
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
      <div>
        <h2 className="text-2xl font-bold">Browse</h2>
        <p className="text-sm text-[var(--color-muted-foreground)]">
          Search across sites or paste a URL
        </p>
      </div>

      {(isMobile || caps.showBrowserBanner) && <ConnectionStatusChip />}

      {caps.showBrowserBanner && !needsRemoteSetup && (
        <Card className="border-[var(--color-border)]">
          <CardContent className="p-3 text-xs text-[var(--color-muted-foreground)]">
            Browser mode — API calls go to your configured Remote LAN host.
          </CardContent>
        </Card>
      )}

      {needsRemoteSetup && (
        <Card className="border-[var(--color-primary)]">
          <CardContent className="space-y-2 p-4 text-sm">
            <p>
              Connect to your desktop ArcHive: open <strong>Settings → Engine → Remote LAN</strong>.
            </p>
            <p className="text-xs text-[var(--color-muted-foreground)]">
              Host: <code>http://192.168.178.69:8787</code> — enable LAN on the PC app first.
            </p>
          </CardContent>
        </Card>
      )}

      {loadError && (
        <Card className="border-yellow-600/50 bg-yellow-950/30">
          <CardContent className="p-3 text-sm text-yellow-200">
            {loadError} — showing offline site list.
          </CardContent>
        </Card>
      )}

      <Card>
        <CardContent className="p-4 space-y-3">
          <div className="flex flex-col gap-2 sm:flex-row">
            <SitePicker
              sites={sites}
              value={selectedSite}
              onChange={setSelectedSite}
              className="w-full sm:w-56 sm:shrink-0"
            />
            <div className="flex flex-1 gap-2">
              <Input
                placeholder="Search, #tag or paste a URL"
                value={searchInput}
                onChange={(e) => setSearchInput(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && handleSearch()}
                className="h-10 flex-1"
              />
              <Button
                onClick={handleSearch}
                disabled={!searchInput.trim()}
                className="h-10 shrink-0"
              >
                <Search className="h-4 w-4 sm:mr-2" />
                <span className="hidden sm:inline">Browse</span>
              </Button>
            </div>
          </div>

          {selectedSiteInfo && siteHasCategories(selectedSiteInfo) && (
            <Button
              size="sm"
              variant="outline"
              className="w-full sm:w-auto"
              onClick={() =>
                navigate({ to: "/browse/$site", params: { site: selectedSiteInfo.id } })
              }
            >
              <Tags className="h-4 w-4 mr-1.5" />
              {selectedSiteInfo.display_name} categories
            </Button>
          )}
        </CardContent>
      </Card>

      <div className="flex flex-wrap gap-2">
        <Button
          size="sm"
          variant="secondary"
          onClick={() =>
            navigate({
              to: "/browse/$site/$kind/$slug",
              params: { site: "pornhub", kind: "category", slug: "lesbian" },
            })
          }
        >
          <Heart className="h-4 w-4 mr-1.5" />
          PornHub Lesbian
        </Button>
        <Button size="sm" variant="secondary" onClick={() => navigate({ to: "/feed" })}>
          <Newspaper className="h-4 w-4 mr-1.5" />
          News / Feed
        </Button>
        <Button
          size="sm"
          variant="secondary"
          onClick={() => navigate({ to: "/browse/body-match" })}
        >
          <Search className="h-4 w-4 mr-1.5" />
          Cup &amp; Color
        </Button>
        <Button
          size="sm"
          variant="secondary"
          onClick={() => {
            const q = searchInput.trim();
            void navigate({
              to: "/browse/find",
              search: q ? { q } : {},
            });
          }}
        >
          <Search className="h-4 w-4 mr-1.5" />
          Find
        </Button>
        <Button size="sm" variant="secondary" onClick={() => navigate({ to: "/browse/studios" })}>
          <Clapperboard className="h-4 w-4 mr-1.5" />
          Studios
        </Button>
      </div>

      <Card>
        <CardContent className="p-4 space-y-3">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2 text-sm font-medium">
              <Flame className="h-4 w-4 text-orange-500" />
              <span>Trending</span>
            </div>
          </div>
          {trendingLoading ? (
            <div className="flex gap-3 overflow-hidden">
              {["a", "b", "c", "d", "e", "f", "g", "h"].map((k) => (
                <div key={k} className="shrink-0 w-44">
                  <Skeleton className="aspect-video w-full rounded-lg" />
                  <Skeleton className="mt-2 h-4 w-3/4" />
                  <Skeleton className="mt-1.5 h-3 w-1/2" />
                </div>
              ))}
            </div>
          ) : (
            <div className="flex gap-3 overflow-x-auto pb-2 -mx-1 px-1 snap-x snap-mandatory scrollbar-hide">
              {Object.values(trending).map((items) =>
                items.map((item) => (
                  <div key={item.id} className="shrink-0 w-44 snap-start">
                    <SceneCard
                      item={item}
                      listView={false}
                      onClick={() => {
                        navigate({
                          to: "/browse/$site/$kind/$slug",
                          params: {
                            site: item.site_id,
                            kind: "search",
                            slug: item.title,
                          },
                        });
                      }}
                    />
                  </div>
                )),
              )}
              {Object.values(trending).every((items) => items.length === 0) && (
                <p className="text-xs text-[var(--color-muted-foreground)]">
                  No trending content available yet.
                </p>
              )}
            </div>
          )}
        </CardContent>
      </Card>

      {selectedSite === "pornhub" && (
        <Card>
          <CardContent className="p-4 space-y-3">
            <div className="flex items-center gap-2 text-sm font-medium">
              <Tags className="h-4 w-4" />
              <span>PornHub Categories</span>
            </div>
            <div className="flex flex-wrap gap-1.5">
              {ORIENTATIONS.map((o) => (
                <button
                  key={o.value}
                  type="button"
                  onClick={() => setCatOrientation(o.value)}
                  className={`inline-flex items-center rounded-full px-3 py-1 text-xs font-medium transition ${
                    catOrientation === o.value
                      ? "bg-[var(--color-primary)] text-[var(--color-primary-foreground)]"
                      : "bg-[var(--color-secondary)] hover:bg-[var(--color-muted)]"
                  }`}
                >
                  {o.label}
                </button>
              ))}
            </div>
            {catLoading ? (
              <p className="text-xs text-[var(--color-muted-foreground)]">Loading categories…</p>
            ) : (
              <div className="flex flex-wrap gap-1.5 max-h-60 overflow-y-auto">
                {categories.map((cat) => (
                  <button
                    key={`${cat.orientation}:${cat.slug}`}
                    type="button"
                    onClick={() => {
                      navigate({
                        to: "/browse/$site/$kind/$slug",
                        params: {
                          site: "pornhub",
                          kind: "category",
                          slug: cat.slug,
                        },
                      });
                    }}
                    className="inline-flex items-center gap-1 rounded-full bg-[var(--color-secondary)] px-2.5 py-1 text-xs hover:bg-[var(--color-primary)]/30 hover:text-[var(--color-primary)] transition-colors"
                  >
                    {cat.name}
                    {cat.video_count !== undefined && (
                      <span className="text-[10px] opacity-60 tabular-nums">
                        {cat.video_count.toLocaleString()}
                      </span>
                    )}
                  </button>
                ))}
              </div>
            )}
          </CardContent>
        </Card>
      )}

      <Card>
        <CardContent className="p-4 space-y-3">
          <div className="flex items-center gap-2 text-sm font-medium">
            <Link2 className="h-4 w-4" />
            Quick paste URL
          </div>
          <div className="flex flex-col sm:flex-row gap-2">
            <Input
              placeholder="https://..."
              value={urlInput}
              onChange={(e) => setUrlInput(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && void handlePasteUrl()}
            />
            <Button
              onClick={() => void handlePasteUrl()}
              disabled={urlLoading || !urlInput.trim()}
              className="shrink-0"
            >
              Download
            </Button>
            <Button
              variant="outline"
              onClick={() =>
                urlInput.trim() &&
                navigate({ to: "/browse/by-url", search: { url: urlInput.trim() } })
              }
              disabled={!urlInput.trim()}
              className="shrink-0"
            >
              Browse URL
            </Button>
          </div>
          {urlError && <p className="text-xs text-red-400">{urlError}</p>}
        </CardContent>
      </Card>

      {recent.length > 0 && (
        <Card>
          <CardContent className="p-4 space-y-3">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-sm font-medium">
                <Clock className="h-4 w-4" />
                Recent searches
              </div>
              <button
                type="button"
                onClick={clearRecent}
                className="inline-flex items-center gap-1 rounded-full px-2 py-1 text-xs text-[var(--color-muted-foreground)] hover:text-[var(--color-foreground)]"
                title="Clear recent searches"
              >
                <X className="h-3 w-3" /> Clear
              </button>
            </div>
            <div className="grid grid-cols-1 gap-1">
              {recent.map((r) => (
                <button
                  key={`${r.site}-${r.kind}-${r.slug}`}
                  type="button"
                  className="flex min-w-0 items-center justify-between gap-2 rounded-md px-3 py-2 text-sm hover:bg-[var(--color-muted)] transition text-left"
                  onClick={() => {
                    setSelectedSite(r.site === "all" ? "auto" : r.site);
                    setSearchInput(r.kind === "tag" ? `#${r.slug}` : r.slug);
                    if (r.site === "all") {
                      navigate({
                        to: "/browse/all/$slug",
                        params: { slug: r.slug },
                        search: r.kind === "tag" ? { kind: "tag" } : {},
                      });
                      return;
                    }
                    navigate({
                      to: "/browse/$site/$kind/$slug",
                      params: { site: r.site, kind: r.kind, slug: r.slug },
                    });
                  }}
                >
                  <span className="flex min-w-0 items-center gap-2">
                    <span className="shrink-0 text-xs text-[var(--color-muted-foreground)] capitalize">
                      {r.site}
                    </span>
                    <span className="shrink-0 text-xs text-[var(--color-muted-foreground)]">
                      {r.kind}:
                    </span>
                    <span className="truncate">{r.slug}</span>
                  </span>
                  <ArrowRight className="h-3.5 w-3.5 shrink-0 text-[var(--color-muted-foreground)]" />
                </button>
              ))}
            </div>
          </CardContent>
        </Card>
      )}

      <Card>
        <CardContent className="p-4 space-y-3">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-sm font-medium">
              <Bookmark className="h-4 w-4" />
              Saved searches
            </div>
            <div className="flex items-center gap-2">
              {saved.length > 0 && (
                <span className="text-xs text-[var(--color-muted-foreground)]">
                  {saved.reduce((sum, s) => sum + s.new_count, 0)} new matches
                </span>
              )}
              {saved.some((s) => s.auto_queue) && (
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => void handlePollAll()}
                  disabled={checkingId === "all"}
                  title="Check due watchlists now and auto-queue new matches"
                >
                  <RefreshCw
                    className={`h-3.5 w-3.5 ${checkingId === "all" ? "animate-spin" : ""}`}
                  />
                  Check all
                </Button>
              )}
            </div>
          </div>
          {pollStatus && pollStatus.auto_queue_count > 0 && (
            <p className="text-xs text-[var(--color-muted-foreground)]">
              {pollStatus.last_run
                ? `Last poll ${new Date(pollStatus.last_run.finished_at).toLocaleString()} · ` +
                  `${pollStatus.last_run.checked} checked, ${pollStatus.last_run.queued} queued` +
                  (pollStatus.last_run.errors > 0 ? `, ${pollStatus.last_run.errors} errors` : "") +
                  (pollStatus.due_count > 0 ? ` · ${pollStatus.due_count} due` : "")
                : "Auto-queue on — poller hasn't run yet (first pass within a minute)."}
            </p>
          )}
          {saved.length === 0 ? (
            <p className="text-xs text-[var(--color-muted-foreground)]">
              No saved searches yet. Open any tag, model, channel, or search page and press Save to
              watch it for new content.
            </p>
          ) : (
            <div className="grid grid-cols-1 gap-1">
              {saved.map((s) => (
                <div
                  key={s.id}
                  // min-w-0: grid items default to their content width, so a
                  // long name pushed the action buttons off-screen on phones.
                  className="flex min-w-0 items-center justify-between gap-1 rounded-md py-2 pr-1 pl-3 text-sm hover:bg-[var(--color-muted)] transition"
                >
                  <button
                    type="button"
                    className="flex min-w-0 flex-1 items-center gap-2 text-left"
                    onClick={() => {
                      // The router encodes params itself; pre-encoding broke
                      // combined slugs ("milf,anal" → "milf%252Canal").
                      navigate({
                        to: "/browse/$site/$kind/$slug",
                        params: { site: s.site_id, kind: s.kind, slug: s.slug },
                        search: { orientation: s.orientation, ...s.filters },
                      });
                    }}
                  >
                    <span className="min-w-0 flex-1">
                      <span className="block truncate font-medium">{s.name}</span>
                      <span className="block truncate text-xs text-[var(--color-muted-foreground)]">
                        {s.last_checked_at
                          ? `Checked ${new Date(s.last_checked_at).toLocaleString()}`
                          : "Never checked"}
                      </span>
                    </span>
                    {s.new_count > 0 && (
                      <span className="shrink-0 rounded-full bg-[var(--color-primary)] px-2 py-0.5 text-[11px] font-semibold text-[var(--color-primary-foreground)] tabular-nums">
                        {s.new_count} new
                      </span>
                    )}
                  </button>
                  <div className="flex shrink-0 items-center gap-1">
                    <Button
                      size="sm"
                      variant="ghost"
                      onClick={() => void handleToggleAutoQueue(s)}
                      title={
                        s.auto_queue
                          ? "Auto-queue on: new matches download automatically"
                          : "Auto-queue off: queue new matches automatically"
                      }
                      aria-label={
                        s.auto_queue
                          ? `Disable auto-queue for ${s.name}`
                          : `Enable auto-queue for ${s.name}`
                      }
                      className={s.auto_queue ? "text-[var(--color-primary)]" : ""}
                    >
                      {s.auto_queue ? (
                        <Zap className="h-3.5 w-3.5" />
                      ) : (
                        <ZapOff className="h-3.5 w-3.5" />
                      )}
                    </Button>
                    <Button
                      size="sm"
                      variant="ghost"
                      onClick={() => void handleCheck(s.id)}
                      disabled={checkingId === s.id}
                      title="Check for new matches now"
                      aria-label={`Check ${s.name} for new matches now`}
                    >
                      <RefreshCw
                        className={`h-3.5 w-3.5 ${checkingId === s.id ? "animate-spin" : ""}`}
                      />
                    </Button>
                    <Button
                      size="sm"
                      variant="ghost"
                      onClick={() => void handleDeleteSaved(s.id)}
                      title="Delete saved search"
                      aria-label={`Delete saved search ${s.name}`}
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </Button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </CardContent>
      </Card>

      {newMatches && (
        <NewMatchesCard
          matches={newMatches}
          queueing={queueing}
          onQueueAll={queueAllNewMatches}
          onDismiss={closeNewMatches}
        />
      )}

      <div className="flex items-center gap-2 text-sm font-medium">
        <Radio className="h-4 w-4 text-red-500" />
        <span>Live Streams</span>
      </div>
      <Card>
        <CardContent className="p-4">
          <p className="text-sm text-[var(--color-muted-foreground)] mb-3">
            Browse live streams from Chaturbate and Stripchat.
          </p>
          <Button asChild variant="outline">
            <a
              href="/live"
              onClick={(e) => {
                e.preventDefault();
                navigate({ to: "/live" });
              }}
            >
              Open Live Streams
            </a>
          </Button>
        </CardContent>
      </Card>
    </div>
  );
}
