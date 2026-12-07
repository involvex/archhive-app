import { useEffect, useRef, useState } from "react";
import { api } from "@/lib/api/client";
import {
  buildCookieBookmarklet,
  COOKIE_EXTENSION_URL,
  COOKIE_IMPORT_STEPS,
  cookieHeaderToNetscape,
  DEVTOOLS_COOKIE_CONSOLE_SNIPPET,
  importCookiesFromDevToolsTable,
  importCookiesFromJson,
} from "@/lib/cookies/import";
import { getAppRuntime } from "@/lib/runtime";
import { useSettingsStore } from "@/lib/stores/settings";
import type { CookieSiteInfo, SiteInfo, TermuxStatus } from "@/lib/types";
import { CookieLoginButton } from "@/components/CookieLoginButton";
import { ExtLink } from "@/components/ExtLink";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

export interface CookieImportPanelProps {
  /**
   * Compact layout for the first-run wizard: prioritizes browser login +
   * paste import, hides Termux/DevTools extras, and shows a Settings fallback.
   */
  compact?: boolean;
  /** Extra classes on the root wrapper. */
  className?: string;
  /** Called after cookies were saved for a site. */
  onSaved?: (siteId: string) => void;
  /** Optional "open full settings" action (wizard fallback). */
  onOpenSettings?: () => void;
}

function hostOf(url: string): string {
  try {
    return new URL(url).hostname;
  } catch {
    return "";
  }
}

/**
 * Shared per-site cookie vault import UI used by Settings → Cookies and the
 * first-run wizard (R30).
 */
export function CookieImportPanel({
  compact = false,
  className,
  onSaved,
  onOpenSettings,
}: CookieImportPanelProps) {
  const runtime = getAppRuntime();
  const engineMode = useSettingsStore((s) => s.settings.engine_mode);

  const [sites, setSites] = useState<SiteInfo[]>([]);
  const [cookieSites, setCookieSites] = useState<CookieSiteInfo[]>([]);
  const [selectedSite, setSelectedSite] = useState("");
  const [cookieText, setCookieText] = useState("");
  const [cookieJson, setCookieJson] = useState("");
  const [cookieTable, setCookieTable] = useState("");
  const [cookieStatus, setCookieStatus] = useState("");
  const [catchingCookies, setCatchingCookies] = useState(false);
  const [termux, setTermux] = useState<TermuxStatus | null>(null);
  const [termuxStatus, setTermuxStatus] = useState("");

  const catchCancelledRef = useRef(false);
  useEffect(
    () => () => {
      catchCancelledRef.current = true;
    },
    [],
  );

  async function refreshCookies() {
    try {
      setCookieSites(await api.listCookieSites());
    } catch {
      /* remote not configured yet */
    }
  }

  useEffect(() => {
    void api.listSites().then(setSites).catch(console.error);
    void api
      .listCookieSites()
      .then(setCookieSites)
      .catch(() => {});
  }, []);

  useEffect(() => {
    if (compact || runtime !== "mobile-tauri") return;
    void api
      .termuxStatus()
      .then(setTermux)
      .catch(() => setTermux(null));
  }, [compact, runtime]);

  const cookieSitesList = [...sites]
    .filter((s) => s.id !== "custom")
    .sort((a, b) => Number(b.requires_cookies) - Number(a.requires_cookies));

  function savedWhereLabel(): string {
    if (runtime === "mobile-tauri" && (engineMode === "local" || engineMode === "standalone")) {
      return "on this device";
    }
    if (engineMode === "remote_lan") return "on the LAN host";
    return "";
  }

  async function saveCookies() {
    if (!selectedSite || !cookieText.trim()) return;
    try {
      await api.saveSiteCookies(selectedSite, cookieText);
      setCookieText("");
      const where = savedWhereLabel();
      setCookieStatus(where ? `Cookies saved ${where}.` : "Cookies saved.");
      await refreshCookies();
      onSaved?.(selectedSite);
    } catch (e) {
      setCookieStatus(e instanceof Error ? e.message : "Failed to save cookies");
    }
  }

  async function importDevToolsCookies() {
    if (!selectedSite || !cookieTable.trim()) return;
    try {
      const netscape = importCookiesFromDevToolsTable(cookieTable, selectedSite);
      setCookieText(netscape);
      await api.saveSiteCookies(selectedSite, netscape);
      setCookieTable("");
      setCookieStatus(`Imported ${netscape.split("\n").length - 4} cookies from DevTools table.`);
      await refreshCookies();
      onSaved?.(selectedSite);
    } catch (e) {
      setCookieStatus(e instanceof Error ? e.message : "Import failed");
    }
  }

  async function copyConsoleSnippet() {
    await navigator.clipboard.writeText(DEVTOOLS_COOKIE_CONSOLE_SNIPPET);
    setCookieStatus(
      "Console snippet copied. Run it on the logged-in site tab, then paste JSON below. Note: httpOnly cookies need DevTools table import.",
    );
  }

  async function importJsonCookies() {
    if (!selectedSite || !cookieJson.trim()) return;
    try {
      const netscape = importCookiesFromJson(cookieJson, selectedSite);
      setCookieText(netscape);
      await api.saveSiteCookies(selectedSite, netscape);
      setCookieJson("");
      setCookieStatus(`Imported ${netscape.split("\n").length - 4} cookie lines.`);
      await refreshCookies();
      onSaved?.(selectedSite);
    } catch (e) {
      setCookieStatus(e instanceof Error ? e.message : "Import failed");
    }
  }

  function copyBookmarklet() {
    const site = cookieSitesList.find((s) => s.id === selectedSite);
    if (!site) {
      setCookieStatus("Select a site first.");
      return;
    }
    const bookmarklet = buildCookieBookmarklet(site.base_url);
    void navigator.clipboard.writeText(bookmarklet);
    setCookieStatus("Bookmarklet copied. Create a browser bookmark with the pasted URL.");
  }

  async function removeCookies(siteId: string) {
    await api.deleteSiteCookies(siteId);
    await refreshCookies();
  }

  async function catchLoginCookies() {
    if (!selectedSite) {
      setCookieStatus("Select a site first.");
      return;
    }
    setCookieStatus("Opening the in-app login window — log in there, then tap “Save cookies”.");
    try {
      await api.openCookieLogin(selectedSite);
    } catch (e) {
      setCookieStatus(e instanceof Error ? e.message : "Could not open the login window.");
      return;
    }

    const site = selectedSite;
    const fallbackDomain = hostOf(cookieSitesList.find((s) => s.id === site)?.base_url ?? "");
    const maxAttempts = 330;
    let attempts = 0;
    catchCancelledRef.current = false;
    setCatchingCookies(true);

    const poll = async () => {
      if (catchCancelledRef.current) return;
      try {
        const result = await api.pollCookieHarvest();
        if (result.state === "harvest" && result.harvest) {
          const domain = result.harvest.domain || fallbackDomain;
          const netscape = cookieHeaderToNetscape(result.harvest.cookie_header, domain);
          const count = netscape.split("\n").filter((l) => l && !l.startsWith("#")).length;
          await api.saveSiteCookies(site, netscape);
          setCookieText(netscape);
          setCookieStatus(`Saved ${count} cookies for ${site}.`);
          setCatchingCookies(false);
          await refreshCookies();
          onSaved?.(site);
          return;
        }
        if (result.state === "cancelled") {
          setCookieStatus(`Cookie capture for ${site} was cancelled — nothing saved.`);
          setCatchingCookies(false);
          return;
        }
        if (result.state === "timeout") {
          setCookieStatus(`Cookie capture for ${site} timed out after 10 minutes — nothing saved.`);
          setCatchingCookies(false);
          return;
        }
      } catch (e) {
        setCookieStatus(e instanceof Error ? e.message : "Cookie capture failed.");
        setCatchingCookies(false);
        return;
      }
      if (attempts++ >= maxAttempts) {
        setCookieStatus(
          "Cookie capture timed out. Try again and tap “Save cookies” within 10 minutes.",
        );
        setCatchingCookies(false);
        return;
      }
      window.setTimeout(poll, 2000);
    };
    window.setTimeout(poll, 2000);
  }

  async function pushCookiesToTermux(siteId: string) {
    setTermuxStatus(`Sending ${siteId} cookies to Termux…`);
    try {
      await api.termuxPushCookies(siteId);
      setTermuxStatus(
        `Wrote ~/arc-hive/${siteId}.cookies in Termux. If nothing happens, set allow-external-apps = true in Termux's termux.properties.`,
      );
    } catch (e) {
      setTermuxStatus(e instanceof Error ? e.message : "Termux handoff failed.");
    }
  }

  return (
    <div className={cn("space-y-3", className)}>
      {!compact && (
        <>
          <p className="text-xs text-[var(--color-muted-foreground)]">
            Easiest: pick a site and use <strong>Log in with browser</strong> — ArcHive opens the
            site, you log in, and the session cookies are saved automatically. You can also import
            Cookie-Editor JSON, a DevTools cookie table, or Netscape format.
          </p>
          <ol className="list-decimal space-y-1 pl-5 text-xs text-[var(--color-muted-foreground)]">
            {COOKIE_IMPORT_STEPS.map((step) => (
              <li key={step}>{step}</li>
            ))}
          </ol>
          <ExtLink href={COOKIE_EXTENSION_URL} className="text-xs underline">
            Get Cookie-Editor extension
          </ExtLink>
        </>
      )}

      {compact && (
        <p className="text-xs text-[var(--color-muted-foreground)]">
          Optional — import cookies for sites that need a login. You can skip and finish this later
          in Settings → Cookies.
        </p>
      )}

      <select
        className="w-full rounded-md border border-[var(--color-border)] bg-transparent px-3 py-2 text-sm"
        value={selectedSite}
        onChange={(e) => setSelectedSite(e.target.value)}
        aria-label="Site for cookie import"
      >
        <option value="">Select site…</option>
        {cookieSitesList.map((s) => (
          <option key={s.id} value={s.id}>
            {s.display_name}
            {s.requires_cookies ? " (required)" : ""}
          </option>
        ))}
      </select>

      {selectedSite && (
        <CookieLoginButton
          key={selectedSite}
          siteId={selectedSite}
          siteName={cookieSitesList.find((s) => s.id === selectedSite)?.display_name}
          onSaved={() => {
            void refreshCookies();
            onSaved?.(selectedSite);
          }}
        />
      )}

      {!compact && (
        <div className="flex flex-wrap gap-2">
          <Button variant="outline" onClick={copyBookmarklet} disabled={!selectedSite}>
            Copy login bookmarklet
          </Button>
          <Button variant="outline" onClick={() => void copyConsoleSnippet()}>
            Copy console snippet
          </Button>
          {runtime === "mobile-tauri" && (
            <Button
              onClick={() => void catchLoginCookies()}
              disabled={!selectedSite || catchingCookies}
            >
              {catchingCookies ? "Login window open…" : "Catch cookies in-app"}
            </Button>
          )}
        </div>
      )}

      {!compact && runtime === "mobile-tauri" && (
        <p className="text-xs text-[var(--color-muted-foreground)]">
          In-app capture opens the site login inside ArcHive; tap “Save cookies” there once you are
          logged in (10 minute limit). Cancel/Back/timeout saves nothing, so a half-finished login
          can never overwrite a good session. HttpOnly-only sessions still need the DevTools / JSON
          import below.
        </p>
      )}

      {!compact && (
        <>
          <textarea
            className="min-h-20 w-full rounded-md border border-[var(--color-border)] bg-transparent px-3 py-2 text-xs font-mono"
            placeholder="Paste DevTools Application → Cookies table rows (Name, Value, Domain…)"
            value={cookieTable}
            onChange={(e) => setCookieTable(e.target.value)}
          />
          <Button onClick={() => void importDevToolsCookies()} disabled={!selectedSite}>
            Import DevTools table
          </Button>
        </>
      )}

      <textarea
        className={cn(
          "w-full rounded-md border border-[var(--color-border)] bg-transparent px-3 py-2 text-xs font-mono",
          compact ? "min-h-20" : "min-h-24",
        )}
        placeholder='[{"name":"sess","value":"...","domain":".example.com"}]'
        value={cookieJson}
        onChange={(e) => setCookieJson(e.target.value)}
        aria-label="Cookie JSON"
      />
      <Button
        onClick={() => void importJsonCookies()}
        disabled={!selectedSite}
        size={compact ? "sm" : "default"}
      >
        Import JSON
      </Button>

      <textarea
        className={cn(
          "w-full rounded-md border border-[var(--color-border)] bg-transparent px-3 py-2 text-xs font-mono",
          compact ? "min-h-20" : "min-h-24",
        )}
        placeholder="# Netscape HTTP Cookie File"
        value={cookieText}
        onChange={(e) => setCookieText(e.target.value)}
        aria-label="Netscape cookies"
      />
      <Button
        onClick={() => void saveCookies()}
        disabled={!selectedSite}
        size={compact ? "sm" : "default"}
      >
        Save Netscape Cookies
      </Button>

      {cookieStatus && (
        <p className="text-xs text-[var(--color-muted-foreground)]">{cookieStatus}</p>
      )}

      {compact && onOpenSettings && (
        <Button variant="outline" size="sm" onClick={onOpenSettings}>
          Open full Cookie settings
        </Button>
      )}

      {!compact && runtime === "mobile-tauri" && termux && (
        <p className="text-xs text-[var(--color-muted-foreground)]">
          Termux bridge: {termux.available ? "ready" : termux.message}
        </p>
      )}
      {!compact && termuxStatus && (
        <p className="text-xs text-[var(--color-muted-foreground)]">{termuxStatus}</p>
      )}

      {!compact && cookieSites.length > 0 && (
        <ul className="space-y-2 text-sm">
          {cookieSites.map((c) => (
            <li key={c.site_id} className="flex items-center justify-between gap-2">
              <span>
                {c.site_id}{" "}
                <span className="text-xs text-[var(--color-muted-foreground)]">
                  ({c.updated_at})
                </span>
              </span>
              <span className="flex gap-2">
                {runtime === "mobile-tauri" && termux?.available && (
                  <Button variant="outline" onClick={() => void pushCookiesToTermux(c.site_id)}>
                    → Termux
                  </Button>
                )}
                <Button variant="outline" onClick={() => void removeCookies(c.site_id)}>
                  Remove
                </Button>
              </span>
            </li>
          ))}
        </ul>
      )}

      {compact && cookieSites.length > 0 && (
        <p className="text-xs text-[var(--color-muted-foreground)]">
          Configured: {cookieSites.map((c) => c.site_id).join(", ")}
        </p>
      )}
    </div>
  );
}
