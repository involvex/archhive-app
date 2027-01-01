export interface ChangelogEntry {
  version: string;
  date: string;
  changes: { type: "added" | "fixed" | "changed"; text: string }[];
}

export const CHANGELOG: ChangelogEntry[] = [
  {
    version: "0.9.12",
    date: "2027-01-01",
    changes: [
      {
        type: "added",
        text: "Read-only comments: opt in per site under Settings → Privacy, then browse and scene details list comments fetched from the source site as plain text — no posting, voting, or replies",
      },
      {
        type: "changed",
        text: "LAN reconnect: health checks back off from 15s toward a 2-minute cap after consecutive failures, then return to the base interval once the host answers",
      },
    ],
  },
  {
    version: "0.9.11",
    date: "2026-12-30",
    changes: [
      {
        type: "added",
        text: "Android Save to Movies / Gallery: on-device scenes copy into public Movies or Pictures via MediaStore, then the system share sheet opens",
      },
      {
        type: "fixed",
        text: "Android 7-9 (API 24-28): Save to Movies asks for the storage permission first and reports a denial clearly",
      },
      {
        type: "added",
        text: "Deferred downloads: set a local start-after time on a queued job; later due jobs still start, and the deferred job begins once that time arrives",
      },
      {
        type: "added",
        text: "All-sites ranking: Auto-detect picks tube, live, or Reddit sources from the query, retries empty searches with local synonyms, and sorts hits by title match",
      },
      {
        type: "added",
        text: "Find tools: Browse can hand a query or screenshot to Murmur, SauceMatch, or whos.tv in the system browser",
      },
      {
        type: "added",
        text: "Subtitle sidecars: downloads fetch VTT captions when the site provides them; Scene and URL players offer a language picker; LAN serves scene subtitle tracks",
      },
      {
        type: "added",
        text: "Android download notification: Pause and Cancel actions, tap opens Downloads, and the ongoing notice stays up for Wi-Fi or battery waits with a grouped summary for batch queues",
      },
      {
        type: "added",
        text: "Android screenshot block: App Lock or Private Mode sets FLAG_SECURE so screenshots and the recents thumbnail stay blank until both are off",
      },
      {
        type: "added",
        text: "Android ACTION_VIEW: opening an http(s) link or a video file offers Add to ArcHive; links prefill Downloads bulk import and local videos copy into the library",
      },
      {
        type: "added",
        text: "LAN rate limit and audit: download-queue mutations are token-bucket limited per client, and remote writes appear in the in-app log",
      },
      {
        type: "added",
        text: "Content ratings: scenes can be marked SFW, NSFW, or Explicit; library lists honor a settings ceiling, and Explicit stays hidden while App Lock is engaged",
      },
      {
        type: "added",
        text: "LAN data-saver playback: `?quality=low` serves a cached 480p rendition and starts a single encode when the cache is missing",
      },
      {
        type: "added",
        text: "Trash: deleted scenes stay recoverable for 30 days, with Undo on single and bulk library deletes and restore over LAN",
      },
      {
        type: "added",
        text: "Auto-record: watched live room URLs start a capped recording when they come online inside the configured window",
      },
    ],
  },
  {
    version: "0.9.10",
    date: "2026-12-27",
    changes: [
      {
        type: "added",
        text: "Optional encrypted cookie export: Settings → Diagnostics can write a password-wrapped cookie bundle; export refuses without a password, and library zip backups stay cookie-free",
      },
      {
        type: "added",
        text: "Swipe feed: multi-select gender filters, live-room subject and tags on the card, and tag exclusions that use listing tags",
      },
      {
        type: "fixed",
        text: "Swipe and live playback recover after a brief app switch; library VOD resumes at the current time instead of jumping to the end",
      },
      {
        type: "fixed",
        text: "An explicit swipe-card pause stays paused after returning to the foreground; metadata padding no longer blocks tap-to-play",
      },
      {
        type: "fixed",
        text: "Chaturbate HLS on Docker/headless self-host resolves through native edge AJAX and the media proxy; CamsFinder and CamGirlFinder rooms map to chaturbate.com",
      },
    ],
  },
  {
    version: "0.9.9",
    date: "2026-12-21",
    changes: [
      {
        type: "added",
        text: "All sites search: Browse Auto-detect runs a cross-site query, groups results by site, and marks each site OK, empty, needs login, or failed",
      },
    ],
  },
  {
    version: "0.9.8",
    date: "2026-12-20",
    changes: [
      {
        type: "fixed",
        text: "Swipe and live streams unfreeze after the proxy token / mmcdn gating regression; local resolves stay proxy-wrapped",
      },
      {
        type: "fixed",
        text: "Chaturbate HLS playback on Explore uses native streams, swipe auto-skip, centering, and a gender filter",
      },
      {
        type: "fixed",
        text: "Docker self-host import/export settings and Chaturbate stream fallback",
      },
    ],
  },
  {
    version: "0.9.7",
    date: "2026-12-14",
    changes: [
      {
        type: "added",
        text: "Docker self-host: archhive-serve + Compose image runs the full LAN API, SPA, downloads, and library; clients use Settings → Engine → Remote LAN (see DOCKER.md)",
      },
      {
        type: "fixed",
        text: "Browser LAN UI uses same-origin for API calls instead of Docker bridge / mDNS lan_url (stops timeouts when the published host port differs)",
      },
    ],
  },
  {
    version: "0.9.6",
    date: "2026-12-09",
    changes: [
      {
        type: "added",
        text: "Incognito session (sidebar + Settings → Privacy): session-only banner that skips watch progress and recent-search writes; downloads and saved searches still work",
      },
      {
        type: "added",
        text: "Tag blocklist in Settings → Privacy: hide library and browse cards by tag, with session-only Show this item",
      },
      {
        type: "added",
        text: "Site status badges: cookie presence and session last-error class (auth / network / other) on the site picker and site hub — cookie values stay hidden",
      },
      {
        type: "added",
        text: "Follow on model/channel browse pages creates a saved search and runs the first baseline check so new posts can show on Feed",
      },
      {
        type: "fixed",
        text: "Missing or broken cover thumbs show a film icon on library and browse cards (and browse item details) instead of an empty tile",
      },
      {
        type: "changed",
        text: "Continue watching on Home, Library, and Feed lists scenes with playback started and not finished (newest first), links to History, and points an empty rail at Browse",
      },

      {
        type: "changed",
        text: "Continue watching resolves the top unfinished rows via getScene so older library items are not dropped by the newest-100 listScenes page",
      },
      {
        type: "changed",
        text: "Continue watching drops the local recently-opened store; missing scenes are skipped when getScene fails",
      },
      {
        type: "added",
        text: "First-run wizard cookie step: import site cookies without leaving setup, with the same shared browser login / JSON / Netscape flows used by Settings → Cookies",
      },
      {
        type: "fixed",
        text: "Android builds on NDK 30: use API-24 clang wrappers, set per-target CFLAGS, and disable sccache so aws-lc-sys cross-compiles instead of exiting 101",
      },
    ],
  },
  {
    version: "0.9.4",
    date: "2026-11-27",
    changes: [
      {
        type: "added",
        text: "Offline DB tool `archhive-db` (status / migrate / check) plus shared `run_migrations` with a `schema_migrations` ledger and SQLite integrity_check",
      },
      {
        type: "added",
        text: "LAN scoped API tokens: create labeled read (browse/stream) or admin tokens and revoke them in Settings → LAN; read tokens get 403 on mutations",
      },
      {
        type: "added",
        text: "Manual Record live on the live room page: capped ffmpeg HLS capture (5–60 min), cancellable with partial import into the library",
      },
      {
        type: "added",
        text: "Files UI: multi-select Apply naming template (move + sidecars) and orphan sidecar scan/select/delete with size totals; orphan matching no longer treats live thumbs as reclaimable",
      },
      {
        type: "added",
        text: "Optimize / transcode action: H.264+AAC MP4 at 720p/480p with progress, keep-original option, per-scene and bulk (context menu, Scene Details, SceneBulkEditBar)",
      },
      {
        type: "added",
        text: "Performer alias editor, drag-to-reparent on the Tags tree, and bulk retag from library selection (SceneBulkEditBar)",
      },
      {
        type: "added",
        text: "Configurable keyboard shortcuts (Settings → Desktop) plus Ctrl+K command palette fuzzy jump to scenes, performers, and tags",
      },
      {
        type: "added",
        text: "Per-site naming template overrides (Settings → Library): downloads use the site override when set; auto-organize falls back to it when its own template is empty",
      },
      {
        type: "added",
        text: "Scene Edit studio field (set/clear `studio_name`) and Browse → Studios browser for tube site brands with a jump to Library studios",
      },
      {
        type: "added",
        text: "Fuzzy performer alias suggestions and studio-from-URL on download (skips YouTube/Reddit/TikTok and other aggregate sites)",
      },
      {
        type: "added",
        text: "Post-download auto-organize (Settings → Library): optional move/copy into the naming-template path with thumb/LQ/storyboard sidecars",
      },
      {
        type: "added",
        text: "Performance dashboard on Settings → Diagnostics: library, duplicates, download-queue, and storage cards",
      },
      {
        type: "added",
        text: "Scheduled library DB backup with retention (Settings → Diagnostics): interval hours + keep-newest prune under `{data_dir}/backups`",
      },
      {
        type: "added",
        text: "Storyboard contact sheets (`{stem}.storyboard.jpg`, 5×5) on import/probe/download; SceneCard hover scrub uses the CSS sprite",
      },
      {
        type: "added",
        text: "Custom scene thumbnail from URL or image upload in Scene Details — writes `{stem}.jpg` (+ data-saver LQ) beside the video",
      },
      {
        type: "added",
        text: "GET `/api/scenes` query aliases: `page`/`per_page` pagination plus `min_duration`, `tag`, `performer`, `min_rating`, and `hide_watched` (same filters as POST `/api/library/filter`)",
      },
      {
        type: "added",
        text: "Data-saver thumbnails: import/probe writes a `{stem}.lq.jpg` sidecar sized by Thumb quality; when Data saver is on, the library grid requests `?quality=low` (falls back to the original)",
      },
      {
        type: "added",
        text: "Player Select frame scrubber — pause, scrub to any position, and save that frame as the scene thumbnail sidecar",
      },
      {
        type: "added",
        text: "Remote LAN offline outbox: queue downloads while the desktop host is unreachable; badge shows count; auto-flush on reconnect with per-URL receipts (including already-queued conflicts)",
      },
      {
        type: "added",
        text: "App Lock (Privacy PIN on cold start / after background) and Private Mode (blur thumbnails); Settings → Privacy",
      },
      {
        type: "added",
        text: "Player offers fullscreen when rotating to landscape; Prev/Next and overlay controls use ≥44px touch targets",
      },
      {
        type: "added",
        text: "Post-wizard Home checklist with deep links to Settings (library, engine, cookies, LAN); dismissible until complete",
      },
      {
        type: "added",
        text: "Saved-search JSON export/import in Settings → Diagnostics (restore watchlist listings with validation; skip identical rows)",
      },
      {
        type: "added",
        text: "Naming-template presets and token chip picker in Settings → Library (save/load/rename local presets; click a chip to insert {token})",
      },
      {
        type: "added",
        text: "Quiet hours in Settings → Downloads → Notifications: mute OS and in-app alerts on a schedule (overnight windows supported)",
      },
      {
        type: "added",
        text: "Optional pause of watchlist auto-queue during quiet hours (manual Check now still runs)",
      },
      {
        type: "added",
        text: "Notification toggles for watch-folder auto-import and library scan finished",
      },
    ],
  },
  {
    version: "0.9.3",
    date: "2026-11-26",
    changes: [
      {
        type: "added",
        text: "Watch folder auto-import (desktop): opt-in Settings → Library toggle watches the library (or a subfolder) and imports settled video files with filename tags + thumbnails",
      },
    ],
  },
  {
    version: "0.9.2",
    date: "2026-11-26",
    changes: [
      {
        type: "added",
        text: "Drag (or arrow) reorder for pending and waiting-for-Wi-Fi downloads; scheduler starts the front of the queue",
      },
      {
        type: "added",
        text: "Global yt-dlp download speed limit in Settings → Downloads (e.g. 500K / 2M)",
      },
    ],
  },
  {
    version: "0.9.0",
    date: "2026-11-22",
    changes: [
      {
        type: "added",
        text: "Click-to-seek [mm:ss] / [h:mm:ss] timestamps in scene notes from the library player",
      },
      {
        type: "added",
        text: "Naming template live preview with unknown-token and illegal-path warnings",
      },
      {
        type: "added",
        text: "Use this frame — set a scene thumbnail from the current player position",
      },
      {
        type: "added",
        text: "Side-by-side muted preview on Duplicate Keep/Remove cards",
      },
      {
        type: "added",
        text: "Watchlist poller notifications plus Settings toggles for download and match alerts",
      },
      {
        type: "added",
        text: "Watchlist auto-queue poller on Android (skips when Wi-Fi-only and offline Wi-Fi)",
      },
      {
        type: "fixed",
        text: "RedGifs no longer queues gallery-dl on Android when a direct URL is unavailable",
      },
    ],
  },
  {
    version: "0.8.0",
    date: "2026-11-22",
    changes: [
      {
        type: "added",
        text: "Full library database backup/restore (.archhive-backup.zip) with path remap and safety copy",
      },
      {
        type: "added",
        text: "JSON export of scenes, performers, and tags (Settings → Diagnostics)",
      },
      {
        type: "added",
        text: "Duplicate Keep best (resolution → size) per group and apply-all, with size/resolution/duration badges",
      },
      {
        type: "added",
        text: "Merge performers from the detail page; tag parent editor with indented tag tree",
      },
      {
        type: "added",
        text: "Configurable concurrent downloads (1–4) in Settings → Downloads",
      },
    ],
  },
  {
    version: "0.7.0",
    date: "2026-11-15",
    changes: [
      {
        type: "added",
        text: "Batch remove performers/tags from the library multi-select bar",
      },
      {
        type: "added",
        text: "Collection cover mosaics, drag-to-reorder, and bulk Add to collection",
      },
      {
        type: "added",
        text: "Studios browser (virtual studios from studio name / channel)",
      },
      {
        type: "added",
        text: "Auto-tag from yt-dlp metadata (toggle in Settings) plus suggested tags in scene edit",
      },
      {
        type: "added",
        text: "Vault unlock gate: one-shot backend token + optional/desktop PIN",
      },
      {
        type: "changed",
        text: "Vaulted media reads refuse access while locked (path + is_vaulted flag)",
      },
    ],
  },
  {
    version: "0.6.6",
    date: "2026-11-01",
    changes: [
      {
        type: "added",
        text: "Media vault with biometric lock, gallery hiding, and Android MediaStore cleanup",
      },
      {
        type: "added",
        text: "CamGirlFinder Explore (search / face / random / profile)",
      },
      {
        type: "added",
        text: "In-app cam viewer improvements and Stripchat availability fixes",
      },
      {
        type: "fixed",
        text: "Android vault original-file deletion and ProGuard/yt-dlp packaging overlays",
      },
    ],
  },
  {
    version: "0.6.5",
    date: "2026-10-20",
    changes: [
      {
        type: "added",
        text: "Native Stripchat HLS resolver and CamsFinder Live tab source",
      },
      {
        type: "fixed",
        text: "Fullscreen player invoke import on Android",
      },
    ],
  },
  {
    version: "0.6.4",
    date: "2026-10-12",
    changes: [
      {
        type: "added",
        text: "In-app cookie capture on Android, ThotHub session fixes, optional Termux handoff",
      },
      {
        type: "added",
        text: "Browse filters, tag indexes, and category browsers across major tube sites",
      },
      {
        type: "changed",
        text: "Standalone engine mode retired; phones default to on-device local engine",
      },
      {
        type: "fixed",
        text: "Mobile library playback without LAN hosting, ThotHub/KVS watch paths",
      },
    ],
  },
  {
    version: "0.6.3",
    date: "2026-10-01",
    changes: [
      {
        type: "fixed",
        text: "Android release packaging and plugin Args retention for Jackson",
      },
    ],
  },
  {
    version: "0.6.2",
    date: "2026-09-28",
    changes: [
      {
        type: "fixed",
        text: "Legacy native-lib packaging so Chaquopy finds libpython on Android",
      },
    ],
  },
  {
    version: "0.6.1",
    date: "2026-09-25",
    changes: [
      {
        type: "changed",
        text: "Tauri CSP enabled for desktop/Android webviews",
      },
      {
        type: "fixed",
        text: "Android release boot crash from R8 stripping commons-compress",
      },
    ],
  },
  {
    version: "0.6.0",
    date: "2026-09-20",
    changes: [
      {
        type: "added",
        text: "Recommendations Phase 1–2: library picks rail, ranked live/feed slices",
      },
      {
        type: "added",
        text: "Auto-sign release APK helper for local builds",
      },
    ],
  },
  {
    version: "0.5.3",
    date: "2026-10-05",
    changes: [
      {
        type: "added",
        text: "Cup & Color Finder in Browse with per-site external search links, recent searches, and library matches",
      },
      {
        type: "added",
        text: "Performer cup size / hair color attributes with library filtering, detail editor, and LAN API",
      },
      {
        type: "fixed",
        text: "External Open links now open in the system browser via the opener plugin on desktop and Android",
      },
    ],
  },
  {
    version: "0.5.2",
    date: "2026-09-23",
    changes: [
      {
        type: "fixed",
        text: "Settings no longer walks the library on every open — storage/orphan scans run only on the Library tab",
      },
      {
        type: "changed",
        text: "Orphan and thumb-cache totals share one filesystem walk via library_storage_stats",
      },
    ],
  },
  {
    version: "0.5.1",
    date: "2026-09-15",
    changes: [
      {
        type: "fixed",
        text: "In-app video player loads media again (library, live, and browse) with working volume controls",
      },
      {
        type: "fixed",
        text: "ThotHub Watch works on Android via on-device KVS stream extraction (no Remote LAN required)",
      },
      {
        type: "changed",
        text: "Clearer stream-resolve errors when a site cannot play on-device",
      },
    ],
  },
  {
    version: "0.5.0",
    date: "2026-09-11",
    changes: [
      {
        type: "added",
        text: "Dark mode schedule (sunrise-to-sunset or custom hours) in Settings → Appearance",
      },
      { type: "added", text: "CSV export for performers in Library → Performers" },
      { type: "added", text: "Clear completed downloads button in the Downloads page" },
      { type: "added", text: "1-5 star rating system for scenes, editable from Scene Details" },
      { type: "added", text: "Watched/unwatched count badge in the Scenes filter bar" },
      {
        type: "added",
        text: "Spacebar play/pause and arrow-seek keyboard controls in the video player",
      },
      { type: "added", text: "Auto-advance to next scene on playback end (Settings → Player)" },
      { type: "added", text: "Mark watched / unwatched toggle in the video player dialog" },
      { type: "added", text: "Source-site badge on scene cards" },
      { type: "added", text: "'W' keyboard shortcut to toggle watched status on selected scenes" },
      { type: "added", text: "Dark mode schedule theme option" },
      { type: "added", text: "Searchable notes field for scenes (FTS5 indexed)" },
      { type: "added", text: "Changelog dialog (shows on first launch after an update)" },
      { type: "fixed", text: "Video player no longer steals focus from the dialog container" },
      {
        type: "changed",
        text: "Refactored player dialog to lift videoRef for reliable playback control",
      },
    ],
  },
  {
    version: "0.4.0",
    date: "2026-06-01",
    changes: [
      {
        type: "added",
        text: "Initial release: browse, download, and organize media from 15+ sites",
      },
      { type: "added", text: "Local library with SQLite + FTS5 full-text search" },
      { type: "added", text: "Optional LAN REST API for mobile clients" },
    ],
  },
];

export const LAST_VERSION_KEY = "archhive:changelog:lastVersion";

export function getLatestVersion(): string {
  return CHANGELOG[0].version;
}

export function isNewVersion(appVersion: string): boolean {
  if (appVersion === "dev" || appVersion === "…") return false;
  const seen = localStorage.getItem(LAST_VERSION_KEY);
  return seen !== appVersion;
}

export function markVersionAsSeen(appVersion: string): void {
  localStorage.setItem(LAST_VERSION_KEY, appVersion);
}

export function getChangelogEntriesForVersion(version: string): ChangelogEntry[] {
  const entry = CHANGELOG.find((c) => c.version === version);
  return entry ? [entry] : [];
}
