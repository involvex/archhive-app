import { useState } from "react";
import * as Switch from "@radix-ui/react-switch";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { YTDLP_COMMENT_SITES, SCRAPED_COMMENT_SITES } from "@/lib/commentSites";

interface ReadonlyCommentsSettingsProps {
  enabled: boolean;
  sites: string[];
  onChange: (enabled: boolean, sites: string[]) => void | Promise<void>;
}

function parseSiteLines(text: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of text.split("\n")) {
    const id = raw.trim().toLowerCase();
    if (!id || seen.has(id)) continue;
    seen.add(id);
    out.push(id);
  }
  return out;
}

/**
 * R49 opt-in card (Settings → Privacy): a master switch plus the per-site
 * allowlist (one site id per line). Both must allow a site before ArcHive
 * fetches its comments; the backend re-normalizes on save.
 */
export function ReadonlyCommentsSettings({
  enabled,
  sites,
  onChange,
}: ReadonlyCommentsSettingsProps) {
  const [draft, setDraft] = useState(sites.join("\n"));

  return (
    <Card>
      <CardHeader>
        <CardTitle className="text-base">Read-only comments</CardTitle>
      </CardHeader>
      <CardContent className="space-y-3">
        <p className="text-xs text-[var(--color-muted-foreground)]">
          Browse and scene details can list comments fetched from the source site. Comments are
          read-only — ArcHive never posts, votes, or replies. Off by default; enabling also needs
          the site id below.
        </p>

        <div className="flex items-center gap-3">
          <Switch.Root
            checked={enabled}
            onCheckedChange={(checked) => void onChange(checked, sites)}
            className="h-5 w-9 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)]"
            aria-label="Show read-only comments"
          >
            <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
          </Switch.Root>
          <span className="text-sm">Show read-only comments</span>
        </div>

        <label className="block space-y-1 text-sm">
          <span className="text-[var(--color-muted-foreground)]">
            Sites to enable (one site id per line)
          </span>
          <textarea
            className="w-full rounded-md border border-[var(--color-input)] bg-[var(--color-input)] p-2 text-sm"
            rows={3}
            placeholder={"pornhub\nyoutube"}
            value={draft}
            disabled={!enabled}
            onChange={(e) => setDraft(e.target.value)}
            onBlur={(e) => void onChange(enabled, parseSiteLines(e.target.value))}
            aria-label="Read-only comment sites"
          />
        </label>
        <p className="text-xs text-[var(--color-muted-foreground)]">
          Supported sites: {[...SCRAPED_COMMENT_SITES, ...YTDLP_COMMENT_SITES].join(", ")}. Fetches
          happen only for listed sites; incognito sessions and App Lock write nothing.
        </p>
      </CardContent>
    </Card>
  );
}
