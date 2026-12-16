# Explore Swipe Feed — Design (2026-12-15)

Reels-style full-screen vertical swipe mode inside the existing Explore
page (`src/routes/explore/index.tsx`). Grid and swipe are a persisted
view-mode toggle; the CamGirlFinder grid is untouched. Implementation
plan: `.cursor/plans/explore_swipe_feed_d5b29ad1.plan.md`.

## Files

| File                                 | Role                                                   |
| ------------------------------------ | ------------------------------------------------------ |
| `src/lib/hooks/useSwipeFeedPrefs.ts` | localStorage prefs + `SWIPE_SOURCES`                   |
| `src/lib/hooks/useSwipeFeed.ts`      | feed fetching, interleaving, stream pre-resolve        |
| `src/components/SwipeFeed.tsx`       | full-screen feed UI + gestures + card actions          |
| `src/routes/explore/index.tsx`       | Grid/Swipe toggle + source/exclude controls (modified) |

## Preferences (`archhive.swipeFeed.prefs.v1`)

```ts
{
  sources: string[],              // feed-level source ids, never empty
  excludeCategories: string[],    // global tag exclude list (max 100)
  viewMode: "grid" | "swipe",     // last chosen Explore mode
  likedIds: string[],             // local-only likes ("site_id:url"), max 500
}
```

Sanitized on load (unknown source ids dropped, bad `viewMode` → `"grid"`,
excludes normalized via `normalizeBlockedTags`). Likes are local-only:
there is no MediaItem favourite API in `src/lib/api/client.ts`, so the
heart persists ids on-device; no backend like exists yet.

## Sources (v1: live-first)

`chaturbate-live → api.browse("chaturbate", "livestream", "", page)`,
`stripchat-live → api.browse("stripchat", "livestream", "", page)`.
Pages are round-robin interleaved (`interleaveRoundRobin`) so sites mix;
`loadMore` fetches the next page of the fewest-served source when within
`SWIPE_LOAD_MORE_AHEAD` (5) of the end. A failing source is isolated
(recorded in `failedSourceIds`, feed continues with the rest).

Deliberately **not** in v1:

- **CamsFinder** — cannot stream in-app: its Rust resolver errors for
  most underlying sites (`src-tauri/src/sites/adapters/camsfinder.rs`)
  and `derive_embed_url` returns `""` for camsfinder.com
  (`src-tauri/src/sites/urls.rs`, X-Frame-Options SAMEORIGIN).
- **Tube VOD** (pornhub/xvideos/…) — hook keeps a per-source fetch map
  keyed by `SWIPE_SOURCES`; a `kind: "vod"` source slots in later
  without a prefs migration.

## Playback reality & card surfaces (revised 2026-12-15)

Resolution mirrors `UrlPlayerDialog` / `/live/$site/$slug`:
`api.resolveLivestream(item.url)` → HLS (`stream_url` + split
`audio_url`), else embed iframe, else `isRoomOfflineError` → offline.
Only the current card mounts a player/iframe.

**Why v1 didn't play (evidence):** every Chaturbate resolve 403'd in
yt-dlp (`Failed to download m3u8 information: HTTP Error 403`) on
Android — and reproduces on desktop. Root cause, verified live:
Chaturbate's edge CDN (mmcdn) fingerprint-checks TLS. Plain
reqwest/yt-dlp clients get `403 w3: Forbidden` on the playlist even
with the correct UA + Referer; a Chrome-impersonating client
(`curl_cffi` in Python, `wreq` in Rust) gets 200. The AJAX endpoint
`POST /get_edge_hls_url_ajax/` returns `room_status`
(`public`/`offline`/`private`/`away`/`password protected`/`hidden`)
plus a muxed master playlist URL (video renditions + EXT-X-MEDIA
audio) — a single `<video>` plays it, no split companion needed.

- **Chaturbate** — native resolver first
  (`resolve_livestream_urls_native` in `chaturbate.rs`, via a `wreq`
  Chrome137-emulating client + vault cookies). Offline/private/away
  verdicts are final; parse misses fall back to hardened yt-dlp
  (`--user-agent` + Referer headers in `urls.rs`/`yt_dlp.rs`).
- **Stripchat** — native `__PRELOADED_STATE__` resolver
  (`stripchat.rs`) first, then yt-dlp; the hook additionally uses the
  listing `hlsPlaylist` (`MediaItem.stream_url`) directly, no
  round-trip.
- **Delivery** — resolved cam URLs are proxy-wrapped at the command
  boundary (`AppState::proxied_livestream_url` →
  `/api/media/proxy?url=…&referer=<room>`): the loopback proxy replays
  with Referer + vault cookie (mmcdn via the impersonating client)
  and rewrites playlist URIs so segments follow the same path. IPC
  and LAN share `resolve_livestream_urls`, so desktop, Android-local,
  and Remote LAN all benefit.
- **Auto-skip (supersedes the v1 poster-card decision):** the hook's
  lookahead resolver walks forward until 2 playable items sit
  at/after current; `offline`/`unplayable`/`error` items are marked
  dead and filtered out of the visible feed (bounded by
  `SWIPE_MAX_CONSECUTIVE_DEAD`, then it pages further). Poster/error
  UI remains only as the feed-level empty state. Paging exhaustion:
  two consecutive zero-new pages mark a source exhausted; `loadMore`
  loops (bounded) past duplicate pages instead of stalling.

The swipe zone is rendered _before_ the transformed track so the
track (its own stacking context) paints above it — rail buttons stay
clickable where they overlap the zone, while touches over embed
iframes still land on the zone. A capture-phase click guard swallows
the synthetic click a drag fires after pointerup, so swiping never
toggles play/pause. Mute buttons mirror real element state via
`HlsVideoPlayer`'s `onMutedChange`.

## Gesture model (from the reference HTML prototype)

The working live-only prototype (standalone page, Chaturbate embed per
slide) defined the feel this ports. Mapping:

| Prototype                                           | Production `SwipeFeed`                                                                                                                                        |
| --------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `.swipe-zone` 65px right edge, `touch-action: none` | Same strip above media/iframe (iframe touches never reach parent); handlers on root receive bubbled events; rail buttons excluded via `closest("button,a,…")` |
| 80px commit threshold                               | `SWIPE_COMMIT_THRESHOLD_PX = 80` (+ flick not needed yet)                                                                                                     |
| `transition: none` while dragging                   | `dragOffset !== null` → `transition: "none"`, px offset from measured slide height                                                                            |
| `0.35s cubic-bezier(0.22, 1, 0.36, 1)` on release   | `SWIPE_TRANSITION`, same curve                                                                                                                                |
| Preload 2nd slide                                   | Hook pre-resolves current + next                                                                                                                              |
| Keep max 3 loaded (`innerHTML = ""` on old)         | Mount window current ±1 (≤3 cards); unmount on leave — but reversible (prototype blanks swipe-back)                                                           |
| Hint pill "Swipe right edge ↑↓"                     | Same pill, dismissed after first committed swipe                                                                                                              |
| `translateY(-index * 100vh)`                        | `translateY(-index * 100dvh)` (percentages would resolve against the multi-slide track)                                                                       |
| Same embed URL every slide (`&t=Date.now()`)        | Distinct per-item HLS-first resolution; embed only as fallback                                                                                                |
| Endless `addSlide()`                                | Hook paging (`hasMore`) + trailing "You're caught up" card                                                                                                    |

Intentional deviations: overshoot damping (0.35× past first/last),
keyboard ↑/↓ + debounced wheel parity, body scroll-lock + `fixed
inset-0 h-[100dvh]` takeover (AppShell `<main>` has page padding),
Pointer Events instead of touch events (mouse + touch unified).

## Card actions

Play/Pause (tap video or rail), Mute/Unmute (feed-level, starts muted
for autoplay policy, persists across swipes in-session), Like (local,
heart fills), Download (`api.queueDownload`) / Record-live
(`api.recordLivestream`, 15 min), Open source (`openExternal`) + Open
in in-app viewer (`api.openInAppViewer`, poster/error cards),
Performer link (`/live/$site/$slug` with `channel ?? performers[0]`),
Info/details dialog (same `BrowseItemDetailsDialog` as the grid).

## Exclusions

Swipe excludes are independent of `AppSettings.blocked_tags` (R44,
library/browse cards): this list only filters the swipe feed, via the
same exact-match semantics (`matchingBlockedTag` in
`src/lib/tagBlocklist.ts`). Editing happens in Explore's "Feed sources
& exclusions" disclosure; changes reset the feed to index 0.

## Deferred

Backend favourite for likes, CamsFinder/tube sources, per-source
excludes, Feed Profiles, seen-tracking withheld/unwatched rails.
