export interface ParsedBulkUrls {
  videos: string[];
  browse: string[];
  other: string[];
}

const URL_RE = /(?:https?:\/\/|file:(?:\/\/)?\/|content:\/\/)[^\s<>"')\]]+/gi;

const VIDEO_EXTS = [".mp4", ".mkv", ".webm", ".mov", ".avi", ".m4v"];

/** Extract unique HTTP(S), file, and content URLs from numbered lists, plain text, or newline-separated paste. */
export function parseBulkUrls(text: string): string[] {
  const matches = text.match(URL_RE) ?? [];
  const cleaned = matches.map((u) => u.replace(/[.,;]+$/g, "").trim()).filter(Boolean);
  return [...new Set(cleaned)];
}

/** True when the share/paste target is a local video file (Android ACTION_VIEW). */
export function isLocalMediaUrl(url: string): boolean {
  const trimmed = url.trim();
  const lower = trimmed.toLowerCase();
  if (lower.startsWith("content://")) return true;
  if (!lower.startsWith("file:")) return false;
  const path = lower.split("?")[0] ?? lower;
  return VIDEO_EXTS.some((ext) => path.endsWith(ext));
}

/** Channel, search, or playlist listing pages (expand via yt-dlp flat-playlist). */
export function isBrowseUrl(url: string): boolean {
  try {
    const u = new URL(url);
    if (u.protocol !== "http:" && u.protocol !== "https:") return false;
    const path = u.pathname.toLowerCase();
    if (path.includes("/search") || path.includes("/channel/") || path.includes("/channels/")) {
      return true;
    }
    if (u.searchParams.has("query")) return true;
    return false;
  } catch {
    return false;
  }
}

/** True when hostname is the domain or a subdomain (blocks `notyoutube.com`, `youtube.com.evil.tld`). */
function hostMatches(host: string, domain: string): boolean {
  return host === domain || host.endsWith(`.${domain}`);
}

/** True when URL looks like a single video/watch page. */
export function isLikelyVideoUrl(url: string): boolean {
  if (isLocalMediaUrl(url)) return true;
  if (isBrowseUrl(url)) return false;
  try {
    const u = new URL(url);
    const path = u.pathname.toLowerCase();
    const host = u.hostname.toLowerCase();
    if (path.includes("/watch") || path.includes("/video")) return true;
    if (hostMatches(host, "youtu.be")) return true;
    if (hostMatches(host, "youtube.com") && u.searchParams.has("v")) return true;
    if (hostMatches(host, "redgifs.com") && path.length > 1) return true;
    return false;
  } catch {
    return false;
  }
}

export function classifyBulkUrls(text: string, importAll = false): ParsedBulkUrls {
  const all = parseBulkUrls(text);
  const videos: string[] = [];
  const browse: string[] = [];
  const other: string[] = [];

  for (const url of all) {
    if (isBrowseUrl(url)) {
      browse.push(url);
    } else if (isLikelyVideoUrl(url) || importAll) {
      videos.push(url);
    } else {
      other.push(url);
    }
  }

  return { videos, browse, other };
}
