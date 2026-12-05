import { useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { SiteInfo } from "@/lib/types";

export interface SiteNamingOverridesProps {
  sites: SiteInfo[];
  globalTemplate: string;
  overrides: Record<string, string>;
  onChange: (overrides: Record<string, string>) => void;
  disabled?: boolean;
}

export function SiteNamingOverrides({
  sites,
  globalTemplate,
  overrides,
  onChange,
  disabled = false,
}: SiteNamingOverridesProps) {
  const sortedSites = useMemo(
    () => [...sites].sort((a, b) => a.display_name.localeCompare(b.display_name)),
    [sites],
  );
  const overrideEntries = useMemo(
    () =>
      Object.entries(overrides)
        .filter(([, v]) => v.trim().length > 0)
        .sort(([a], [b]) => a.localeCompare(b)),
    [overrides],
  );

  const [selectedSite, setSelectedSite] = useState(() => sortedSites[0]?.id ?? "");
  const activeSite = selectedSite || sortedSites[0]?.id || "";
  const draft = overrides[activeSite] ?? "";

  function setOverride(siteId: string, template: string) {
    if (!siteId) return;
    const next = { ...overrides };
    const trimmed = template.trim();
    if (!trimmed) {
      delete next[siteId];
    } else {
      next[siteId] = template;
    }
    onChange(next);
  }

  function clearOverride(siteId: string) {
    if (!overrides[siteId]) return;
    const next = { ...overrides };
    delete next[siteId];
    onChange(next);
  }

  const siteLabel = (id: string) => sortedSites.find((s) => s.id === id)?.display_name ?? id;

  return (
    <div className="space-y-3 rounded-md border border-[var(--color-border)] p-3">
      <div>
        <p className="text-sm font-medium">Per-site naming overrides</p>
        <p className="text-xs text-[var(--color-muted-foreground)]">
          Empty uses the global template. Downloads (and auto-organize when its own template is
          empty) pick the override for that site.
        </p>
      </div>

      {sortedSites.length === 0 ? (
        <p className="text-xs text-[var(--color-muted-foreground)]">Loading sites…</p>
      ) : (
        <>
          <div>
            <label className="text-xs text-[var(--color-muted-foreground)]">Site</label>
            <select
              className="mt-1 w-full rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-2 py-1.5 text-sm"
              value={activeSite}
              onChange={(e) => setSelectedSite(e.target.value)}
              disabled={disabled}
            >
              {sortedSites.map((site) => (
                <option key={site.id} value={site.id}>
                  {site.display_name}
                  {overrides[site.id]?.trim() ? " • override" : ""}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label className="text-xs text-[var(--color-muted-foreground)]">
              Template for {siteLabel(activeSite) || "site"}
            </label>
            <Input
              value={draft}
              onChange={(e) => setOverride(activeSite, e.target.value)}
              placeholder={globalTemplate || "{performer}/{title}.{ext}"}
              className="mt-1 font-mono text-sm"
              disabled={disabled || !activeSite}
            />
          </div>
          <div className="flex flex-wrap gap-2">
            <Button
              type="button"
              size="sm"
              variant="outline"
              onClick={() => clearOverride(activeSite)}
              disabled={disabled || !activeSite || !overrides[activeSite]?.trim()}
            >
              Clear override
            </Button>
          </div>
        </>
      )}

      {overrideEntries.length > 0 && (
        <ul className="space-y-1 border-t border-[var(--color-border)] pt-2 text-xs">
          {overrideEntries.map(([id, template]) => (
            <li key={id} className="flex items-start justify-between gap-2">
              <span className="min-w-0">
                <span className="font-medium">{siteLabel(id)}</span>
                <span className="ml-2 break-all font-mono text-[var(--color-muted-foreground)]">
                  {template}
                </span>
              </span>
              <button
                type="button"
                className="shrink-0 text-[var(--color-muted-foreground)] hover:text-[var(--color-foreground)]"
                onClick={() => clearOverride(id)}
                disabled={disabled}
              >
                Remove
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
