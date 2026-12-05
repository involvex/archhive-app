import { Link, createFileRoute, useNavigate } from "@tanstack/react-router";
import { useEffect, useMemo, useState } from "react";
import { api } from "@/lib/api/client";
import { getPluginBrowseSites } from "@/lib/plugins/loader";
import { mergeSiteLists, studioBrandSites } from "@/lib/sites/catalog";
import type { SiteInfo } from "@/lib/types";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/EmptyState";
import { Clapperboard, Library } from "lucide-react";

export const Route = createFileRoute("/browse/studios")({
  component: BrowseStudiosPage,
});

function BrowseStudiosPage() {
  const navigate = useNavigate();
  const [sites, setSites] = useState<SiteInfo[]>(() =>
    studioBrandSites(mergeSiteLists([], getPluginBrowseSites())),
  );
  const [query, setQuery] = useState("");

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const apiSites = await api.listSites();
        if (cancelled) return;
        setSites(studioBrandSites(mergeSiteLists(apiSites, getPluginBrowseSites())));
      } catch {
        if (!cancelled) {
          setSites(studioBrandSites(mergeSiteLists([], getPluginBrowseSites())));
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return sites;
    return sites.filter(
      (s) =>
        s.display_name.toLowerCase().includes(q) ||
        s.id.toLowerCase().includes(q) ||
        s.base_url.toLowerCase().includes(q),
    );
  }, [sites, query]);

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="text-2xl font-bold">Studios</h2>
          <p className="text-sm text-[var(--color-muted-foreground)]">
            Browse tube site brands, or jump to studios already in your library
          </p>
        </div>
        <Button size="sm" variant="outline" onClick={() => navigate({ to: "/library/studios" })}>
          <Library className="mr-1.5 h-4 w-4" />
          Library studios
        </Button>
      </div>

      <Input
        placeholder="Search studios…"
        value={query}
        onChange={(e) => setQuery(e.target.value)}
        className="max-w-md"
      />

      {filtered.length === 0 ? (
        <EmptyState
          icon={<Clapperboard className="h-12 w-12" />}
          title="No studio brands match"
          description="Try a different search, or open Library studios for names already on your scenes."
        />
      ) : (
        <div className="space-y-2">
          {filtered.map((site) => (
            <Link
              key={site.id}
              to="/browse/$site"
              params={{ site: site.id }}
              className="flex items-center justify-between rounded-md border border-[var(--color-border)] p-3 hover:bg-[var(--color-muted)]/30"
            >
              <div>
                <div className="font-medium">{site.display_name}</div>
                <div className="text-xs text-[var(--color-muted-foreground)]">{site.base_url}</div>
              </div>
              <span className="text-xs text-[var(--color-muted-foreground)]">{site.id}</span>
            </Link>
          ))}
        </div>
      )}
    </div>
  );
}
