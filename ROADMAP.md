# ArcHive Roadmap

> **Status:** Curated, verified backlog — Wave 0–2 items through R40 were checked against the code on **2026-11-28** (repo at `v0.9.4`). R41–R51 were added **2026-12-13** from a Hentai-Park inspiration pass (repo at `v0.9.6`); R33, R34, R35, and R41–R50 are shipped; R51 is not yet.
> **Rule:** Code is the source of truth for status. `suggestions.md` is a historical idea list and is intentionally left unchanged; several of its status labels are stale (see [Stale claims](#stale-claims-in-suggestionsmd)).
> **Scope:** "Realistically shippable" means no new dependency, no native/Kotlin work, and no DB migration unless the item says so explicitly in its blocker column.

`/ship-roadmap` takes the first unchecked item under **Now**. Wave tables below are the detailed catalog.

## Now

_No unchecked Wave 1 items. Next shippable work is under Later._

## Later

- [x] R33 Subtitle fetch + `<track>` display (Wave 2)
- [x] R36 Pause/cancel actions on FG notification (Wave 2)
- [x] R49 Read-only comments (Wave 2)
- [x] R50 Optional encrypted cookie bundle (Wave 2)
- [ ] R51 Android screenshot block (Wave 2) — code is in the Android batch; device check still open
- [ ] Docker: headless feature-gate without GTK/WebKit link (smaller image). `ldd archhive-serve` still shows `libwebkit2gtk-4.1`, `libgtk-3`, and `libjavascriptcoregtk-4.1`; dropping them needs a Tauri crate split, not a Cargo flag.

## Done

- [x] Chaturbate Direct HLS on headless/self-host — native edge AJAX (`wreq`) + media proxy; aggregator CamsFinder/CamGirlFinder rooms map to `chaturbate.com` and wrap mmcdn
- [x] Docker self-host — `archhive-serve` + Dockerfile/Compose + DOCKER.md; Remote LAN clients; same-origin SPA bootstrap
- [x] R32 "Start after HH:MM" on pending jobs — `download_jobs.start_after` (MIGRATION_023); claim skips not-yet-due jobs; Downloads picker stores a resolved local timestamp
- [x] R33 Subtitle fetch + `<track>` display — yt-dlp `--write-subs` sidecar fetch; Scene/URL player language picker; LAN `/api/scenes/{id}/subtitles`
- [x] R36 Pause/cancel actions on FG notification — Pause/Cancel actions, Downloads tap, grouped summary (PR #65)
- [x] R34 Save to Movies / Gallery — on-device scene copies into public Movies/Pictures via MediaStore, then the share sheet opens (PR #75; device check passed)
- [x] R35 ACTION_VIEW share intent — manifest VIEW filters for http(s) and video files; shared videos copy into the library; on-device open still a user check
- [x] R37 LAN rate limiting + audit log — queue mutations token-bucket limited (429 + Retry-After); mutating LAN calls logged to LogBuffer
- [x] R31 SFW / NSFW / Explicit content rating — `MIGRATION_024` `scenes.content_rating`; filter + settings default; Explicit needs unlocked App Lock
- [x] R38 On-the-fly low-bandwidth LAN transcode — `?quality=low` serves cached `{stem}.low.mp4`; first request returns 503 while encoding
- [x] R39 Trash-with-restore + undo for bulk ops — `MIGRATION_025` `deleted_at`; files stash under `{data_dir}/trash`; Undo restores; 30-day purge
- [x] R40 Scheduled / auto-record favorited models — windowed watcher queues `record_livestream` for listed room URLs
- [x] API 24-28 runtime storage permission request (R34 follow-up) — Save to Movies asks for `WRITE_EXTERNAL_STORAGE` on tap, resumes on grant, and reports denial; API 29+ unchanged
- [x] R50 Optional encrypted cookie bundle — password-wrapped settings cookie export; refuses without password; library zip unchanged; legacy schema 1 plaintext still imports
- [x] R46 Cross-site search — Auto-detect non-URL queries open `/browse/all/$slug`; results grouped by site with ok / empty / needs login / failed; one failure keeps others; newer search drops late responses
- [x] R45 Incognito session — session-only toggle + banner; skips watch progress / browse recents / Cup & Color recent; queue + saved searches still work
- [x] R44 Tag blocklist — `blocked_tags` on settings; Settings → Privacy editor; SceneCard hides matches with session-only Show this item
- [x] R49 Read-only comments — opt-in per site (Settings → Privacy); scrape for pornhub/xvideos/xnxx/thothub/thisvid, yt-dlp `--write-comments` elsewhere; browse + scene details show plain-text comments, no post API
- [x] R48 Site status badges — SitePicker + site hub show cookie presence (ids only) and session last-error class (auth / network / other)
- [x] R47 Follow from a browse page — model/channel Follow seeds saved-search baseline via `checkSavedSearch`; later hits show on Feed
- [x] R43 Cover placeholder — missing or failed thumbs show a film icon (not an empty box) on SceneCard / browse cards
- [x] R42 Continue from real progress — Home, Library, and Feed rails list started-and-unfinished scenes (newest first), link to `/library/history`, empty state points at Browse
- [x] R41 Playback speed — 0.75×–2× in ScenePlayerDialog + UrlPlayerDialog; rate survives next/prev
- [x] R29 Migration runner + integrity check — `run_migrations` + `schema_migrations` ledger + `archhive-db` CLI (`status`/`migrate`/`check`)
- [x] R30 Embedded per-site cookie import in wizard — shared cookie import panel reused by Settings → Cookies and the first-run wizard
- [x] R28 LAN scoped read-only tokens — `read`/`admin` labeled tokens + revoke list in Settings → LAN
- [x] R27 Manual "Record live" (capped + cancellable) — `record_livestream` + ffmpeg `-t` + cancel kills + partial import
- [x] R26 Bulk rename/move + orphan cleaner in Files UI — apply naming + orphan multi-select delete
- [x] R25 Optimize / transcode action — `FfmpegProcessor::transcode` + per-scene/bulk Optimize + keep-original
- [x] R24 Alias editor + tag reparent + bulk retag — set_performer_aliases + tag DnD + SceneBulkEditBar
- [x] R23 Configurable shortcuts + fuzzy palette jump — Settings map + Ctrl+K library jumps
- [x] R22 Per-site naming template overrides — `naming_template_overrides` map + download/organize resolve
- [x] R21 Studio editing + browse-side studio browser — Scene Edit `studio_name` + `/browse/studios`
- [x] R20 Fuzzy alias suggestions + studio from URL — alias-aware suggest + domain studio (aggregate allowlist)
- [x] R19 Post-download auto-organize (move/copy) — `render_naming_template` + move/copy sidecars
- [x] R18 Performance dashboard subset — library / duplicates / download-queue / storage cards on Diagnostics
- [x] R17 Scheduled backup with retention — interval/retention settings + prune under `{data_dir}/backups`
- [x] R15 Storyboard thumbnails + hover scrub — `{stem}.storyboard.jpg` + SceneCard CSS sprite scrub
- [x] R14 Custom thumbnail from URL / image upload — `set_scene_thumb_from_url` + upload → `{stem}.jpg`
- [x] R16 GET `/api/scenes` query-param aliases — `page`/`per_page` + filter aliases on GET
- [x] R09 Data-saver-aware thumbnails — `{stem}.lq.jpg` sidecar + `?quality=low` + `sceneThumbUrl`
- [x] R13 Player "select frame" scrubber UI — dedicated scrubber writes `{stem}.jpg`
- [x] R12 Offline outbox for Remote LAN — localStorage queue + flush on reconnect
- [x] R11 App Lock / Private Mode — PIN gate + blur
- [x] R08 Auto-suggest landscape on rotate + 44px player targets
- [x] R07 Post-wizard Home checklist
- [x] R06 Saved-search JSON export / import
- [x] R02 Naming-template presets + token chip picker
- [x] R01 Fix backup manifest schema id (021 → 022) — `CURRENT_MIGRATION_ID` is now `"023"` after R32
- [x] R03 Bulk suggest-and-apply tags
- [x] R04 Re-queue failed URLs
- [x] R05 Copy/Open HLS stream URL

---

## Legend

| Symbol        | Meaning                                                                 |
| ------------- | ----------------------------------------------------------------------- |
| **Wave 0**    | Pure frontend or one-line fixes — no migration, native code, or new dep |
| **Wave 1**    | Small Rust + TS change, no new dep and no migration                     |
| **Wave 2**    | Needs a migration, native code, or a larger design — not a quick win    |
| **Evidence**  | Existing file/symbol that makes the item cheap to ship                  |
| **Done when** | Concrete acceptance criterion that can be verified                      |

Effort is a rough guide: **S** (< 1 day), **M** (1–3 days), **L** (> 3 days / multi-file subsystem).

---

## Hentai-Park inspiration (2026-12-13)

Source: local fork `E:\repos\Hentai-Park` / upstream [twobirdsfly/Hentai-Park](https://github.com/twobirdsfly/Hentai-Park). Take discover / follow / privacy ideas that fit ArcHive’s Stash-style library. Do **not** re-add capabilities already shipped (R11 app lock + blur, saved-search baseline, Feed trending/new matches/live, grid/list toggle, or Wave 2 R31/R33/R39/R40).

**Leave out** (different product): manga/novel readers, read-aloud, online games, tavern chat, danmaku, CBZ/PDF export, tag-translation dictionaries, and reverse image search (third-party upload; ArcHive already has attribute body-match).

---

## Wave 0 — Pure frontend / one-line fixes

No DB migration, no native code, no new dependency. Each of these can ship independently.

| ID  | Item                                     | Source      | Effort | Evidence (why doable) | Done when                                                                                                                          |
| --- | ---------------------------------------- | ----------- | ------ | --------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| R01 | _(shipped — see Done)_                   |             |        |                       |                                                                                                                                    |
| R02 | _(shipped — see Done)_                   |             |        |                       |                                                                                                                                    |
| R03 | _(shipped — see Done)_                   |             |        |                       |                                                                                                                                    |
| R04 | _(shipped — see Done)_                   |             |        |                       |                                                                                                                                    |
| R05 | _(shipped — see Done)_                   |             |        |                       |                                                                                                                                    |
| R06 | _(shipped — see Done)_                   |             |        |                       |                                                                                                                                    |
| R07 | _(shipped — see Done)_                   |             |        |                       |                                                                                                                                    |
| R08 | _(shipped — see Done)_                   |             |        |                       |                                                                                                                                    |
| R09 | _(moved to Wave 1 — see note below)_     |             |        |                       |                                                                                                                                    |
| R10 | _(already shipped — moved to appendix)_  |             |        |                       |                                                                                                                                    |
| R11 | _(shipped — see Done)_                   |             |        |                       |                                                                                                                                    |
| R12 | _(shipped — see Done)_                   |             |        |                       |                                                                                                                                    |
| R13 | _(shipped — see Done)_                   |             |        |                       |                                                                                                                                    |
| R41 | ~~Playback speed~~ **done**              | Hentai-Park | S      | —                     | 0.75 / 1 / 1.25 / 1.5 / 2 in Scene + URL players; rate survives next/prev inside open dialog                                       |
| R42 | ~~Continue from real progress~~ **done** | Hentai-Park | S      | —                     | Rail lists scenes with progress started and not finished (newest first) + link to `/library/history`; empty state points at Browse |
| R43 | ~~Cover placeholder~~ **done**           | Hentai-Park | S      | —                     | Missing or failed thumb shows a film/image icon (not an empty box); same placeholder on browse cards                               |

---

## Wave 1 — Small Rust + TS, no new dependency or migration

| ID  | Item                                                       | Source      | Effort | Evidence (why doable) | Done when                                                                                                                                                           |
| --- | ---------------------------------------------------------- | ----------- | ------ | --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| R14 | ~~Custom thumbnail from URL / image upload~~ **done**      | #16         | S      | —                     | URL + data-URL upload write `{stem}.jpg` (+ LQ); Scene Details UI                                                                                                   |
| R15 | ~~Storyboard thumbnails + hover scrub~~ **done**           | #31         | M      | —                     | `{stem}.storyboard.jpg` (5×5) on import/probe/download; `GET /storyboard`; SceneCard hover CSS sprite                                                               |
| R16 | ~~GET `/api/scenes` query-param aliases~~ **done**         | #25         | S      | —                     | `page`/`per_page` + `min_duration`/`tag`/`performer`/`min_rating`/`hide_watched` on GET `/api/scenes`                                                               |
| R17 | ~~Scheduled backup with retention~~ **done**               | #22/#32     | M      | —                     | Configurable interval/retention; old backups pruned under `{data_dir}/backups`; no new dependency                                                                   |
| R18 | ~~Performance dashboard subset~~ **done**                  | #23         | S      | —                     | Settings → Diagnostics shows library, duplicate, download-queue and storage cards                                                                                   |
| R19 | ~~Post-download auto-organize (move/copy)~~ **done**       | #13         | M      | —                     | Shared `render_naming_template(scene)`; optional move/copy into `{performer}/{title}.{ext}` with sidecars                                                           |
| R20 | ~~Fuzzy alias suggestions + studio from URL~~ **done**     | #1/#7       | M      | —                     | Suggestions match normalized aliases; completion pipeline fills studio from domain with aggregate-site allowlist                                                    |
| R21 | ~~Studio editing + browse-side studio browser~~ **done**   | #7          | S      | —                     | Scene Edit sets/clears `studio_name`; Browse `/browse/studios` lists tube brands + Library studios link                                                             |
| R22 | ~~Per-site naming template overrides~~ **done**            | #9          | M      | —                     | `naming_template_overrides[site]` in Settings; download + organize resolve via `job.adapter`                                                                        |
| R23 | ~~Configurable shortcuts + fuzzy palette jump~~ **done**   | #10         | M      | —                     | Settings → Desktop shortcut map (enable/rebind); Ctrl+K fuzzy jumps to scenes/performers/tags                                                                       |
| R24 | ~~Alias editor + tag reparent + bulk retag~~ **done**      | #29         | S      | —                     | Performer aliases editable; tag tree drag-to-reparent; bulk retag via SceneBulkEditBar                                                                              |
| R25 | ~~Optimize / transcode action~~ **done**                   | #38         | M      | —                     | `FfmpegProcessor::transcode` + progress; per-scene/bulk Optimize; keep-original `{stem}.orig.{ext}`                                                                 |
| R26 | ~~Bulk rename/move + orphan cleaner in Files UI~~ **done** | #40         | M      | —                     | Apply naming template to Files selection; orphan multi-select delete + size totals; owned-thumb matching fix                                                        |
| R27 | ~~Manual "Record live" (capped + cancellable)~~ **done**   | #30 manual  | M      | —                     | `record_livestream` builds HLS plan; `-t` cap; cancel kills ffmpeg; partial file imports                                                                            |
| R28 | ~~LAN scoped read-only tokens~~ **done**                   | #37 core    | M      | —                     | `read`/`admin` tokens with labels + revoke list in Settings → LAN                                                                                                   |
| R29 | ~~Migration runner + integrity check~~ **done**            | #21         | M      | —                     | `run_migrations` + ledger; `archhive-db status` / `migrate` / `check`; `PRAGMA integrity_check`                                                                     |
| R30 | ~~Embedded per-site cookie import in wizard~~ **done**     | #40         | M      | —                     | Wizard step imports cookies without linking out                                                                                                                     |
| R09 | ~~Data-saver-aware thumbnails~~ **done**                   | #54 rem.    | M      | —                     | `{stem}.lq.jpg` via `thumb_quality`; `/thumb?quality=low`; `sceneThumbUrl` when data-saver on                                                                       |
| R44 | ~~Tag blocklist~~ **done**                                 | Hentai-Park | M      | —                     | `blocked_tags` on settings; Settings → Privacy hides matching library/browse items; session-only “show this item” does not write the rule                           |
| R45 | ~~Incognito session~~ **done**                             | Hentai-Park | S      | —                     | In-memory toggle + visible banner; stops writes to recently viewed, watch progress, and browse recents; queue + favorites still work                                |
| R46 | ~~Cross-site search~~ **done**                             | Hentai-Park | M      | —                     | “All sites” search returns results grouped by site; each site marked ok / empty / needs login / failed; one failure keeps others; newer search drops late responses |
| R47 | ~~Follow from a browse page~~ **done**                     | Hentai-Park | S      | —                     | model/channel Follow creates saved search + immediate baseline check; Feed shows later hits                                                                         |
| R48 | ~~Site status badges~~ **done**                            | Hentai-Park | S      | —                     | SitePicker + site hub show cookie presence + session last-error class; cookie values never surfaced                                                                 |

---

## Wave 2 — Migration, native code, or larger design

These are deliberately **not** promised as quick wins. Each needs the named blocker resolved first.

| ID  | Item                                                  | Source      | Effort | Blocker                                                   | Done when                                                             |
| --- | ----------------------------------------------------- | ----------- | ------ | --------------------------------------------------------- | --------------------------------------------------------------------- |
| R31 | ~~SFW / NSFW / Explicit content rating~~ **done**     | #24         | L      | —                                                         | Content rating set/filtered; per-session default; PIN enforcement     |
| R32 | ~~"Start after HH:MM" on pending jobs~~ **done**      | #19         | M      | —                                                         | Scheduled job stays deferred until its time, then starts              |
| R33 | ~~Subtitle fetch + `<track>` display~~ **done**       | #38         | M      | —                                                         | `.vtt` sidecar fetched; player language picker; LAN serves it         |
| R34 | ~~Save to Movies / Gallery~~ **done**                 | #51         | M      | —                                                         | On-device scene exported to public Movies with share                  |
| R35 | ~~`ACTION_VIEW` share intent~~ **done**               | #47         | S      | —                                                         | Shared media URL/file opens ArcHive                                   |
| R36 | ~~Pause/cancel actions on FG notification~~ **done**  | #55 polish  | M      | —                                                         | Ongoing notification has pause/cancel; grouped summary                |
| R37 | ~~LAN rate limiting + audit log~~ **done**            | #37 tail    | M      | —                                                         | Queue endpoints rate-limited; remote actions auditable                |
| R38 | ~~On-the-fly low-bandwidth LAN transcode~~ **done**   | #35 tail    | L      | —                                                         | `?quality=low` serves a cached rendition                              |
| R39 | ~~Trash-with-restore + undo for bulk ops~~ **done**   | #39 tail    | L      | —                                                         | 30-day restore and undo toast for last bulk op                        |
| R40 | ~~Scheduled / auto-record favorited models~~ **done** | #30 tail    | L      | —                                                         | Favorited model recorded automatically when online in window          |
| R49 | ~~Read-only comments~~ **done**                       | Hentai-Park | L      | —                                                         | Opt-in per adapter; browse detail shows comments when enabled         |
| R50 | ~~Optional encrypted cookie bundle~~ **done**         | Hentai-Park | M      | —                                                         | Default library zip unchanged; cookie export refuses without password |
| R51 | Android screenshot block                              | Hentai-Park | S      | Native `FLAG_SECURE` while app lock or private mode is on | Screenshots blocked when lock/private mode active (user device check) |

---

## Already shipped — not roadmap

Recorded here so planning stops re-litigating them. Evidence lives in code and the in-app changelog (`src/lib/changelog.ts`).

- Collections + Watchlists (#2, #6, #27, #42), Watch history / resume (#4, #26)
- Download queue reorder, concurrent cap, retry/backoff, global rate limit (#3)
- Improvements to duplicates UI (#5), notes + timestamp seek (#15)
- Keyboard shortcuts / command palette (#10 base), notifications + quiet hours (#11, #43)
- Advanced scene filters + FTS (#12), watch-folder auto-import (#14)
- Tag hierarchy + performer merge (#29 base), live browse + HLS playback (#30 base)
- Log viewer / diagnostics (#33), binary update manager (#34)
- Full DB backup/restore (#32 base), first-run wizard (#40 base), smart collections (#41 base)
- AMOLED theme + Data-Saver core (#54), Android FG service + notification channels (#55 core)
- Share-sheet `SEND` intent + one-tap queue from prefill (`BulkImportPanel.tsx:31–39`, `151–159`) (#47 core/delta), "Open with system player" (#51 core)
- PiP, gestures, wake-lock, fullscreen (#44 core), duplicate count badge (#23 partial)
- Pagination base + thumb quality (#25 base, #49 Phase 1)
- Wi-Fi-only / battery-aware downloads (#45), LAN history + QR pairing (#46, Q35/Q36)
- **Shipped from this roadmap (v0.9.4 dev):** R01 backup manifest `022`, R02 naming-template presets + token chips (`NamingTemplateEditor.tsx`), R03 bulk suggest-and-apply tags (`SceneBulkEditBar.tsx` + test), R04 re-queue failed URLs (`downloads/index.tsx`), R05 copy/Open HLS stream URL (`live/$site/$slug.tsx`), R06 saved-search JSON export/import (`savedSearchBackup.ts` + Diagnostics Backup card), R12 offline outbox for Remote LAN (`offlineOutbox.ts` + ConnectionStatusChip badge + flush on reconnect), R13 player select-frame scrubber (`FrameThumbScrubber.tsx`)

---

## Stale claims in `suggestions.md`

Documented, not edited. The roadmap above supersedes these.

| `suggestions.md` location | Claim                                 | Reality                                                                    |
| ------------------------- | ------------------------------------- | -------------------------------------------------------------------------- |
| #21                       | "MIGRATION_001–007"                   | Now `MIGRATION_001`–`022`                                                  |
| #23                       | "duplicate count — surface the count" | Sidebar badge already shipped (Q14)                                        |
| #25                       | "some attribute filters" on GET       | `cup_size`/`hair_color` belong to `list_performers`, not `GET /api/scenes` |
| #41 body                  | rating "never written or displayed"   | Implemented via Q27                                                        |
| #53                       | "needs a native biometric plugin"     | `@tauri-apps/plugin-biometric` already wired for the vault                 |
| #54                       | AMOLED + Data-Saver "Not started"     | Both shipped (`src/lib/amoled.ts`, `AppSettings.data_saver`)               |
| #55                       | FG notifications "Partial"            | Foreground service + channels shipped; only pause/cancel actions remain    |
| #44/#47/#51               | "Not started" / "Partial"             | PiP/gestures, `SEND` intent, and open-with are shipped                     |

---

## Verification

Before marking any item complete, run the full local gate:

```powershell
bun run typecheck
bun run lint
bun run test          # Vitest — NOT `bun test` (no jsdom / vi.* helpers)
bun run format:check
cd src-tauri && cargo test   # requires a built dist/ (already present)
```

For Wave 2 items, also run:

```powershell
bun run android:validate
bun run build:apk:fast
```

Physical-device testing is done by the user; do not install APKs or launch activities on their device.

---

## Maintenance

- Move an item to **Already shipped** only after its **Done when** criterion passes.
- When a new dependency or migration becomes unavoidable during implementation, move the item to **Wave 2** and record the reason.
- Keep `models.rs` and `src/lib/types.ts` in sync for every new field; add settings with `#[serde(default)]` to avoid migrations where possible.
- Never edit `src/routeTree.gen.ts`.

_Last verified: 2026-11-28 (v0.9.4). Hentai-Park items R41–R51 added 2026-12-13 (v0.9.6). R32, R33, R34, R35, R36, and R41–R50 shipped. API 24-28 Save to Movies now requests storage permission at tap time. R35 closed on code evidence (`android:validate`, `build:apk:fast`); on-device open remains a user check. R51 stays open until the user device check._
