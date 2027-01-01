# Supported Sites

## Tier A — yt-dlp (browse + download)

| Site ID   | Display Name | Browse kinds                                 | Cookies                                                        |
| --------- | ------------ | -------------------------------------------- | -------------------------------------------------------------- |
| youtube   | YouTube      | channel, search, video                       | Optional                                                       |
| tiktok    | TikTok       | channel, search, video                       | No                                                             |
| twitter   | Twitter / X  | channel, video                               | Recommended                                                    |
| instagram | Instagram    | channel, video                               | Yes                                                            |
| thisvid   | ThisVid      | tag, search, video                           | Yes                                                            |
| thothub   | ThotHub      | tag, model, search, video                    | Yes for gated videos (`thethothub.com`)                        |
| pornhub   | PornHub      | category, tag, search, channel, model, video | Yes                                                            |
| youporn   | YouPorn      | category, model, search, video               | Optional                                                       |
| xnxx      | XNXX         | search, tag, channel, video                  | Optional                                                       |
| xhamster  | xHamster     | tag, search, channel, video                  | Yes                                                            |
| xvideos   | XVIDEOS      | tag, search, channel, video                  | Yes                                                            |
| reddit    | Reddit       | channel, search, video                       | Login cookies (Reddit hides listings from logged-out visitors) |
| eporner   | Eporner      | search, tag, category, video                 | No                                                             |

## Tier B — Live Cam Sites (scraping + webview bridge)

| Site ID       | Display Name  | Browse kinds                   | Cookies |
| ------------- | ------------- | ------------------------------ | ------- |
| chaturbate    | Chaturbate    | livestream, tag, search, model | Yes     |
| stripchat     | Stripchat     | livestream, tag, search, model | Yes     |
| camsfinder    | CamsFinder    | livestream, tag, search        | No      |
| camgirlfinder | CamGirlFinder | livestream, tag, search        | No      |

Stripchat livestream listings use `https://go.septaent.com/api/models` first.
That feed returns currently public rooms with a direct 480p HLS URL and accepts
`tag=girls|men` plus `modelsCountry` (the Live tab country and category filters).
The official `/api/front/models` API, HTML scrape, and desktop webview bridge
remain fallbacks. Username search still uses the official Stripchat search API.
Room playback prefers the listing HLS URL, then the room-page
`__PRELOADED_STATE__` parser (numeric model id; public and group shows stay
playable; only an active private show is rejected).

### CamsFinder (aggregator)

CamsFinder aggregates rooms from many cam sites. ArcHive scrapes its
server-rendered listing (`/girl`, `/girl/{tag}`, `/models?search={q}`) natively —
no cookies needed. In-app playback works for rooms hosted on Chaturbate and
Stripchat (delegated to their resolvers); other underlying sites (BongaCams,
LiveJasmin, Jerkmate, ...) are affiliate-walled and open on camsfinder.com
instead. CamsFinder blocks iframe embedding (`X-Frame-Options: SAMEORIGIN` on
the site and its `/embed/` endpoint), so embed-iframe playback is unavailable
for this source.

### CamGirlFinder (Explore — not a live grid)

[CamGirlFinder](https://api.camgirlfinder.net/) is a free face/model database
API used by the **Explore** tab (`/explore`): name search, face search, random
accounts, and similar faces. It does **not** list currently live rooms
(`lastSeen` is hourly and often stale). Prefer `externalProfile` affiliate
links when opening rooms outside ArcHive, and send the ArcHive User-Agent.
In-app playback is delegated for `cb` (Chaturbate) and `sc` (Stripchat) only.

## Tier C — gallery-dl

| Site ID | Display Name | Notes                                                                |
| ------- | ------------ | -------------------------------------------------------------------- |
| redgifs | RedGifs      | Browse via the RedGifs v2 API (temporary token); direct MP4 download |

## Cookie Requirements

Sites marked **Yes** for cookies typically need exported browser cookies for full access. See [SCrawler Settings wiki](https://github.com/AAndyProgram/SCrawler/wiki/Settings) for per-site guidance.

## Tools

- **ffmpeg** — remux/merge for some sites (install separately)
- **yt-dlp** — primary video downloader (must be on PATH)
- **gallery-dl** — RedGifs and gallery content

## Metadata Enrichment (StashDB)

Library scenes and performers can be enriched from [StashDB](https://stashdb.org)
via any configured stash-box endpoint (`https://stashdb.org/graphql` is
pre-seeded — setup is just paste-key). Works on desktop and Android
(pure `reqwest` + rustls, no Python); Remote LAN mode proxies through the
desktop host.

### Setup

1. **Settings → Metadata** — the StashDB endpoint is already listed.
2. Paste a StashDB API key (generate at `stashdb.org → Settings → API Key`)
   and **Test** — expect "Connected as …".
3. Keys are stored in the encrypted vault (`vault_secrets`), never in
   settings JSON or backups.

### Flows

- **Per-scene Enrich** — Scene Details → _Enrich from StashDB_. Matches by
  file fingerprint (full-file MD5 + OpenSubtitlesHash, sent with explicit
  algorithms); title search is offered only when no fingerprint matches.
  The title box is pre-cleaned (`STUDIO - Watch …` → lookup title) but stays
  editable. Pick a candidate, toggle which fields to merge
  (title/date/studio/performers/tags; cover download defaults **off** to
  spare mobile data), Apply. Enriched scenes show a StashDB badge, and
  fingerprints can be submitted back to StashDB from the same dialog.
- **Batch Identify** — Library → Scenes shows an Identify banner with the
  count of enrichable scenes (have MD5/OSHASH, no `stash_id` yet). Files
  hashed before the fingerprint fix show a separate amber banner with a
  **Compute hashes** button (one-shot MD5 + OSHASH repair; new files are
  hashed at import time). Matching is **fingerprint-only** (no title
  fallback) to avoid mismatches; verify per row (Apply / Apply all), cancel
  anytime. Our thumbnail pHash is _not_ sent — Stash uses an incompatible
  int64 pHash format, so only MD5/OSHASH go over the wire.
- **Performer linking** — Performer page → _Search StashDB_ → Apply links
  the StashDB id, merges aliases (deduped, capped), and sets the portrait
  only when none is stored.

## Sorting, filters and categories

What each site can strictly combine (tags, categories, search + category,
exclusions) is documented in [tag-combining.md](tag-combining.md).

Adapters advertise what they support via `SiteAdapter::browse_options()`
(returned in `SiteInfo.browse_options`); the browse page shows matching
Sort / Date / Length / Quality selects and passes the chosen ids as
`BrowseQuery.filters`. Unknown ids are dropped before they reach a URL.
Every page also has on-device filters (words, `-exclude`, length) over
loaded results. Category / tag indexes come from `list_categories()`
(`list_site_categories` command, `GET /api/sites/{id}/categories`).

| Site       | Sort                                    | Date / Length / Quality      | Categories            |
| ---------- | --------------------------------------- | ---------------------------- | --------------------- |
| PornHub    | newest, views, rating, longest, hottest | period, duration, HD         | JSON-embedded catalog |
| XVIDEOS    | relevance, date, rating, views, length  | period, duration, HD/1080p   | `/tags` (top 400)     |
| XNXX       | views, random                           | period, duration, HD/Full HD | `/tags` (top 400)     |
| xHamster   | search: 5 sorts; category: newest/best  | duration, 720p/1080p/4K      | `/categories`         |
| YouPorn    | relevance, date, views, rating, length  | —                            | `/categories/`        |
| Eporner    | 7 API `order` values                    | —                            | `/cats/`              |
| ThotHub    | KVS `sort_by` (5)                       | —                            | —                     |
| ThisVid    | KVS `sort_by` (5)                       | —                            | `/categories/`        |
| Reddit     | hot, new, top, rising                   | period (top)                 | —                     |
| RedGifs    | trending, latest, top                   | —                            | —                     |
| Chaturbate | —                                       | —                            | top hashtags API      |

## All-sites ranking

Auto-detect keyword search (`/browse/all/$slug`) still fans out page 1, then
ranks locally:

- Source routing sends JAV codes to tube sites, live queries to cam sites
  first, and `r/` queries to Reddit first. Default keywords search tubes,
  then YouTube and Reddit. Cam sites stay on their own Browse pages unless
  the query looks live.
- Empty keyword searches retry once with a local synonym (`bj` → `blowjob`).
- Titles, performers, and tags are scored against the query so Best matches
  and each site group put closer hits first.

## Find tools (outbound)

Browse → **Find** (`/browse/find`) hands a text query or a screenshot/clip to
third-party search sites in the system browser. ArcHive does not scrape or
embed these sites, and it does not upload the file.

- [Murmur](https://askmurmur.ai/) — copies the query and opens the homepage
  (keyword search is a SPA). Community Find uses
  `https://askmurmur.ai/find/new?q=…`.
- [SauceMatch](https://saucematch.com/) — reverse screenshot/clip search.
  ArcHive opens the homepage; paste or drop the file there.
- [whos.tv](https://whos.tv/en) — image search on the homepage; text search
  uses `https://whos.tv/en/result?search=…`.

## SCrawler Parity Roadmap

Future adapters: Threads, Pinterest, OnlyFans (cookie + DRM limitations), Bluesky, LPSG.

Port site logic from SCrawler as reference; do not bundle the .NET SCrawler binary.
