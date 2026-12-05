import type { BrowseKind, SiteInfo } from "../types";

/** Static fallback when LAN/API is unavailable — mirrors SiteRegistry in Rust. */
export const SITE_CATALOG: SiteInfo[] = [
  {
    id: "chaturbate",
    display_name: "Chaturbate",
    base_url: "https://chaturbate.com",
    supported_kinds: ["livestream", "tag", "search", "model"] as BrowseKind[],
    requires_cookies: true,
  },
  {
    id: "stripchat",
    display_name: "Stripchat",
    base_url: "https://stripchat.com",
    supported_kinds: ["livestream", "tag", "search", "model"] as BrowseKind[],
    requires_cookies: true,
  },
  {
    id: "thothub",
    display_name: "ThotHub",
    base_url: "https://thethothub.com",
    supported_kinds: ["search", "tag"] as BrowseKind[],
    requires_cookies: false,
  },
  {
    id: "pornhub",
    display_name: "PornHub",
    base_url: "https://www.pornhub.com",
    supported_kinds: ["category", "search", "model", "channel", "tag"] as BrowseKind[],
    requires_cookies: true,
  },
  {
    id: "youporn",
    display_name: "YouPorn",
    base_url: "https://www.youporn.com",
    supported_kinds: ["category", "search", "model", "channel", "tag"] as BrowseKind[],
    requires_cookies: false,
  },
  {
    id: "xnxx",
    display_name: "XNXX",
    base_url: "https://www.xnxx.com",
    supported_kinds: ["search", "tag", "channel"] as BrowseKind[],
    requires_cookies: false,
  },
  {
    id: "xhamster",
    display_name: "xHamster",
    base_url: "https://xhamster.com",
    supported_kinds: ["search", "channel", "tag"] as BrowseKind[],
    requires_cookies: false,
  },
  {
    id: "xvideos",
    display_name: "XVIDEOS",
    base_url: "https://www.xvideos.com",
    supported_kinds: ["search", "channel", "tag"] as BrowseKind[],
    requires_cookies: false,
  },
  {
    id: "reddit",
    display_name: "Reddit",
    base_url: "https://www.reddit.com",
    supported_kinds: ["search", "channel"] as BrowseKind[],
    requires_cookies: false,
  },
  {
    id: "redgifs",
    display_name: "RedGifs",
    base_url: "https://www.redgifs.com",
    supported_kinds: ["search", "tag"] as BrowseKind[],
    requires_cookies: false,
  },
  {
    id: "eporner",
    display_name: "Eporner",
    base_url: "https://www.eporner.com",
    supported_kinds: ["search", "tag", "category", "video"] as BrowseKind[],
    requires_cookies: false,
  },
  {
    id: "youtube",
    display_name: "YouTube",
    base_url: "https://www.youtube.com",
    supported_kinds: ["search", "channel"] as BrowseKind[],
    requires_cookies: false,
  },
  {
    id: "tiktok",
    display_name: "TikTok",
    base_url: "https://www.tiktok.com",
    supported_kinds: ["channel", "video"] as BrowseKind[],
    requires_cookies: false,
  },
  {
    id: "instagram",
    display_name: "Instagram",
    base_url: "https://www.instagram.com",
    supported_kinds: ["channel", "video"] as BrowseKind[],
    requires_cookies: true,
  },
  {
    id: "twitter",
    display_name: "Twitter / X",
    base_url: "https://x.com",
    supported_kinds: ["channel", "video"] as BrowseKind[],
    requires_cookies: false,
  },
  {
    id: "thisvid",
    display_name: "ThisVid",
    base_url: "https://thisvid.com",
    supported_kinds: ["search", "tag"] as BrowseKind[],
    requires_cookies: true,
  },
];

/** Sites with a category / tag index (fallback when the backend list is unavailable). */
const CATEGORY_SITE_IDS = new Set([
  "pornhub",
  "xvideos",
  "xnxx",
  "xhamster",
  "youporn",
  "eporner",
  "thisvid",
  "chaturbate",
]);

export function siteHasCategories(site: SiteInfo): boolean {
  return site.browse_options?.has_categories ?? CATEGORY_SITE_IDS.has(site.id);
}

export function mergeSiteLists(
  apiSites: SiteInfo[],
  pluginSites: SiteInfo[] = [],
  fallback = SITE_CATALOG,
): SiteInfo[] {
  const base = apiSites.length === 0 ? fallback : apiSites;
  const byId = new Map(fallback.map((s) => [s.id, s]));
  for (const site of base) {
    byId.set(site.id, site);
  }
  for (const site of pluginSites) {
    byId.set(site.id, site);
  }
  return [...byId.values()];
}

/**
 * Site ids that are multi-uploader / live / custom — not useful as a studio brand.
 * Mirrors `AGGREGATE_SITE_ALLOWLIST` in `src-tauri/src/library/studio_from_url.rs`.
 */
export const AGGREGATE_SITE_IDS = new Set([
  "youtube",
  "tiktok",
  "twitter",
  "instagram",
  "reddit",
  "redgifs",
  "chaturbate",
  "stripchat",
  "camsfinder",
  "camgirlfinder",
  "custom",
  "generic_ytdlp",
]);

/** Tube-style site brands suitable for the Browse studio browser. */
export function studioBrandSites(sites: SiteInfo[]): SiteInfo[] {
  return sites
    .filter((s) => !AGGREGATE_SITE_IDS.has(s.id) && s.base_url.trim().length > 0)
    .slice()
    .sort((a, b) => a.display_name.localeCompare(b.display_name));
}
