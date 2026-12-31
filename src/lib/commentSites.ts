/**
 * Site ids with a read-only comment source (R49). Mirrors
 * `SCRAPED_COMMENT_SITES` / `YTDLP_COMMENT_SITES` in
 * `src-tauri/src/sites/comments.rs` — keep both in sync.
 */

/** Video pages scraped directly for comments. */
export const SCRAPED_COMMENT_SITES = ["pornhub", "xvideos", "xnxx", "thothub", "thisvid"];

/** Resolved via yt-dlp `--write-comments` JSON. */
export const YTDLP_COMMENT_SITES = [
  "youtube",
  "tiktok",
  "twitter",
  "instagram",
  "reddit",
  "redgifs",
  "eporner",
  "xhamster",
  "youporn",
  "generic_ytdlp",
  "custom",
];
