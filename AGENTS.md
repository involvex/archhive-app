# ArcHive — AI Agent Instructions

Cross-platform media browser, downloader, and personal library built with **Tauri v2 + React 19 + Rust**. Use this document as the authoritative reference when working in this codebase.

**Workspace:** `D:\repos\archhive-app` — run all scripts, builds, and edits here. The old `I:\dev\scrawler-app` clone is deprecated.

---

## Project Overview

ArcHive is a desktop and mobile application that lets users browse, download, and organize media from multiple sites (YouTube, TikTok, Reddit, PornHub, xHamster, XVIDEOS, RedGifs, ThotHub, and more). It uses **yt-dlp** and **gallery-dl** as download engines, stores a local library in **SQLite**, and exposes an optional **LAN REST API** for mobile clients.

**Key files to read first:**

- `Plan.md` — full architecture, site adapter docs, library model
- `README.md` — quick start, scripts, feature overview
- `docs/sites.md` — supported sites, cookie requirements, adapter tiers
- `docs/custom-sites.md` — how to add new site adapters
- `docs/mobile-android.md` — Android dev setup, Remote LAN testing
- `docs/cookie-import.md` — cookie vault import workflow

---

## Useful Commands

### Development

```bash
bun install                  # install JS dependencies
bun run dev                  # Vite dev server (localhost:1420)
bun run tauri dev            # Desktop app with hot reload
bun run tauri:android:dev    # Same as android:dev (LAN IP + separate cargo target)
bun run android:dev          # Preferred Android hot-reload helper
bun run android:dev:lan      # Android + desktop LAN host (:8787)
```

### Build & Production

```bash
bun run build                # TypeScript check + Vite production build
bun run tauri build          # Full Tauri desktop bundle
bun run tauri android build  # Release APK/AAB
```

### Code Quality

```bash
bun run lint                 # ESLint (TypeScript + React rules)
bun run format               # Prettier write (all files)
bun run format:check         # Prettier check (CI-friendly)
```

### Rust Backend

```bash
cd src-tauri && cargo test   # Run Rust unit/integration tests
cd src-tauri && cargo clippy # Lint Rust code
cd src-tauri && cargo fmt    # Format Rust code
cd src-tauri && cargo run --bin archhive-db -- status --db <path/to/archhive.db>
cd src-tauri && cargo run --bin archhive-db -- migrate --data-dir <app-data-dir>
cd src-tauri && cargo run --bin archhive-db -- check --db <path/to/archhive.db>
```

### Binary Setup

```bash
bun run setup:binaries       # Download yt-dlp + ffmpeg sidecars
# Windows: .\scripts\setup-binaries.ps1
# macOS/Linux: ./scripts/setup-binaries.sh
```

### Android

```bash
bun run tauri android init   # One-time Android project setup
.\scripts\patch-android-lan.ps1  # Enable cleartext HTTP for LAN (release)
```

### Self-host (Docker)

```bash
cp .env.example .env         # set ARCHHIVE_LAN_TOKEN + library path
docker compose up -d --build # archhive-serve on :8787
# Guide: DOCKER.md — clients use Settings → Engine → Remote LAN
cd src-tauri && cargo run --release --bin archhive-serve
```

---

## Tech Stack

| Layer               | Technology                                  | Notes                                                |
| ------------------- | ------------------------------------------- | ---------------------------------------------------- |
| **Shell**           | Tauri v2                                    | Desktop (Windows/macOS/Linux) + mobile (iOS/Android) |
| **Backend**         | Rust 2021 edition                           | IPC commands, downloads, DB, LAN server              |
| **Frontend**        | React 19 + TypeScript 5.8                   | Strict mode enabled                                  |
| **Routing**         | TanStack Router                             | File-based routes in `src/routes/`                   |
| **Styling**         | Tailwind CSS v4                             | Dark-first, oklch color tokens                       |
| **Components**      | Radix UI primitives + shadcn-style wrappers | `src/components/ui/`                                 |
| **State**           | Zustand 5                                   | Global stores in `src/lib/stores/`                   |
| **Package manager** | Bun (>=1.3.0)                               | Do not use npm/yarn/pnpm                             |
| **Build**           | Vite 7                                      | With React + TanStack Router plugins                 |
| **Database**        | SQLite (rusqlite, bundled) + FTS5           | Embedded in app data dir                             |
| **HTTP**            | reqwest 0.12                                | For site scraping and yt-dlp integration             |
| **HTML parsing**    | scraper 0.22                                | CSS selector-based DOM parsing                       |
| **LAN server**      | Axum 0.8 + tower-http                       | CORS, static file serving, mDNS                      |
| **Encryption**      | AES-256-GCM (aes-gcm)                       | Cookie vault at rest                                 |
| **Perceptual hash** | image_hasher                                | Duplicate detection                                  |

### Rust Dependencies (key crates)

| Crate                         | Purpose                                      |
| ----------------------------- | -------------------------------------------- |
| `tauri`                       | App shell, IPC, window management            |
| `serde` / `serde_json`        | Serialization for IPC and API                |
| `tokio`                       | Async runtime (full features)                |
| `rusqlite`                    | SQLite with bundled driver                   |
| `reqwest`                     | HTTP client for scraping                     |
| `scraper`                     | HTML parsing                                 |
| `axum`                        | LAN REST API server                          |
| `tower-http`                  | CORS, static files, tracing                  |
| `mdns-sd`                     | LAN service discovery                        |
| `thiserror` / `anyhow`        | Error handling                               |
| `async-trait`                 | Async trait methods (site adapters)          |
| `aes-gcm` + `base64` + `sha2` | Cookie vault encryption                      |
| `walkdir`                     | Recursive directory traversal (library scan) |
| `image` + `image_hasher`      | Thumbnail processing, pHash                  |

---

## Project Structure

```
archhive-app/
├── src/                        # React frontend
│   ├── routes/                 # TanStack file-based routes
│   │   ├── __root.tsx          # Root layout (AppShell wrapper)
│   │   ├── index.tsx           # Home page
│   │   ├── browse/             # Site browsing
│   │   ├── downloads/          # Download queue
│   │   ├── library/            # Local library (scenes, performers, tags)
│   │   └── settings/           # App settings, cookies, LAN
│   ├── components/             # Shared UI components
│   │   ├── ui/                 # Base UI (button, card, input, progress)
│   │   ├── AppShell.tsx        # Main layout shell
│   │   ├── SceneCard.tsx       # Scene display card
│   │   ├── DownloadProgress.tsx# Download progress indicator
│   │   └── DuplicateGroupCard.tsx
│   ├── lib/
│   │   ├── api/client.ts       # IPC + LAN client abstraction
│   │   ├── stores/             # Zustand stores (downloads, settings)
│   │   ├── cookies/            # Cookie import utilities
│   │   ├── types.ts            # Shared TypeScript types
│   │   └── utils.ts            # cn() helper (clsx + tailwind-merge)
│   ├── styles/globals.css      # Tailwind + theme tokens
│   └── main.tsx                # App entry point
├── src-tauri/                  # Rust backend
│   ├── src/
│   │   ├── lib.rs              # Tauri builder + plugin setup
│   │   ├── main.rs             # Desktop entry point
│   │   ├── commands.rs         # All #[tauri::command] handlers
│   │   ├── models.rs           # Shared data structures
│   │   ├── state.rs            # AppState (central coordinator)
│   │   ├── error.rs            # AppError enum + AppResult type
│   │   ├── db/                 # SQLite schema, queries, migrations
│   │   ├── downloads/          # Download manager + queue
│   │   ├── sites/              # Site adapter registry + adapters
│   │   │   └── adapters/       # Per-site adapter implementations
│   │   ├── library/            # Library scanner + auto-tagger
│   │   ├── server/             # Axum LAN server + mDNS
│   │   ├── vault/              # Encrypted cookie vault
│   │   ├── media/              # Media processing
│   │   └── mobile/             # Mobile-specific code (standalone mode)
│   ├── Cargo.toml
│   ├── tauri.conf.json
│   └── capabilities/           # Tauri v2 capability permissions
├── docs/                       # Documentation
├── scripts/                    # Setup and utility scripts
├── public/                     # Static assets
├── Plan.md                     # Architecture plan
├── package.json
├── vite.config.ts
├── tsconfig.json
├── eslint.config.js
└── .prettierrc
```

---

## Architecture Patterns

### Frontend (React/TypeScript)

- **File-based routing**: Routes live in `src/routes/`. The route tree is auto-generated by `@tanstack/router-plugin/vite` into `src/routeTree.gen.ts`. Never edit `routeTree.gen.ts` manually.
- **IPC abstraction**: All backend calls go through `src/lib/api/client.ts`. The `api` object provides typed methods that transparently switch between local Tauri `invoke()` and remote LAN `fetch()` based on the current engine mode.
- **State management**: Zustand stores in `src/lib/stores/` for global state (downloads, settings). Keep stores minimal and focused.
- **Component organization**: Shared UI primitives in `src/components/ui/` (shadcn-style). Feature components directly in `src/components/`.
- **Styling**: Tailwind CSS v4 with custom theme tokens in `globals.css`. Use `cn()` from `src/lib/utils.ts` for conditional classes.
- **Type safety**: TypeScript strict mode is enabled. All types shared with the Rust backend are defined in `src/lib/types.ts` and must stay in sync with `src-tauri/src/models.rs`.

### Backend (Rust/Tauri)

- **Command pattern**: All IPC endpoints are `#[tauri::command]` functions in `commands.rs`. They delegate to `AppState` methods which coordinate between subsystems.
- **State management**: `AppState` (in `state.rs`) holds `Arc`-wrapped references to Database, SiteRegistry, DownloadManager, CookieVault, and LanServer.
- **Error handling**: Use `AppError` enum (in `error.rs`) with `thiserror`. Convert to `String` at the command boundary via `map_err()`.
- **Site adapters**: Implement the `SiteAdapter` trait (`async_trait`) for each site. Register in `SiteRegistry`. See `docs/custom-sites.md` for the full pattern.
- **Database**: SQLite with rusqlite. Schema and migrations in `src-tauri/src/db/`. Uses FTS5 for full-text search.
- **LAN server**: Axum-based REST API in `src-tauri/src/server/`. Bearer token auth. Advertises via mDNS (`_archhive._tcp`).

### Data Flow

```
User Action → React Component → api.client.ts
  ├─ Local mode → Tauri invoke("command_name") → commands.rs → AppState → subsystem
  └─ Remote LAN mode → fetch("http://desktop:8787/api/...") → Axum handlers → AppState
```

### Key Data Flows

#### Download → Library Metadata Pipeline

When a download completes, site adapters pass metadata through to the SQLite library:

```
SiteAdapter.search() → MediaItem { thumbnail_url, duration, performers, tags }
  → DownloadPlan { thumbnail_url, duration, performers, tags, title }
  → download_jobs.metadata (JSON blob, survives restarts)
  → on complete: download_remote_thumbnail() writes {stem}.jpg sidecar
  → import_download() creates scene row with duration + thumb path
  → LibraryScanner::post_process_file() generates pHash + OSHash
```

- **`DownloadPlan.thumbnail_url`**: Set by all 11 site adapters (Pornhub, RedGifs, ThotHub, Reddit, Chaturbate, XVIDEOS, xHamster, XNXX, YouPorn, generic_ytdlp, custom). Streamed down as a sidecar `.jpg` next to the video file.
- **`DownloadPlan.duration`**: Set by adapters that scrape it, stored in `scenes.duration` column.
- **`DownloadPlan.performers` / `tags`**: Serialized to `download_jobs.metadata` JSON so they survive app restarts. Re-applied when the download completes.
- **`DownloadPlan.title`**: Used as the scene title (not filename stem). Falls back to URL if no title is available.

#### Thumbnail Pipeline

Thumbnails follow a three-tier priority:

1. **Remote download** (best): `DownloadPlan.thumbnail_url` → `download_remote_thumbnail()` writes `{video_filename_stem}.jpg` as a sidecar during download completion.
2. **Probe-generated** (fallback): `ffprobe` extracts a frame from the video. Triggered manually via:
   - "Probe durations" in Settings
   - "Probe metadata" in Scene Details dialog
   - "Regenerate thumbnail" in Scene context menu
   - "Generate now" banner on Library Scenes page when thumbnails are missing
3. **Missing** (empty state): Library Scenes page shows a "Generate now" banner when any scenes lack thumbnails.

Thumbnails are stored as sidecar files (`{stem}.jpg`) next to the video, not in the database.
Import/probe also writes a data-saver `{stem}.lq.jpg` sized by `AppSettings.thumb_quality`.
When Data saver is active, `sceneThumbUrl()` requests `/api/scenes/{id}/thumb?quality=low`
(falls back to the original if the sidecar is missing).
Custom thumbs: `set_scene_thumb_from_url` / `set_scene_thumb_from_image` (Scene Details
URL field or file upload) write the same `{stem}.jpg` (+ LQ) sidecars.
Import/probe/download also soft-write a 5×5 contact sheet `{stem}.storyboard.jpg`
(`FfmpegProcessor::extract_storyboard`); `GET /api/scenes/{id}/storyboard` +
`sceneStoryboardUrl()` feed SceneCard CSS-sprite hover scrub.

#### LAN Streaming Architecture

The LAN server (`src-tauri/src/server/streaming.rs`) streams media files directly from disk with HTML5-compatible HTTP Range support:

- **Path security**: `resolve_under_library()` canonicalizes paths and rejects `..` traversal — all streams must be within the library root.
- **HTTP Range**: `serve_file_with_range()` parses `Range: bytes=` headers (both `start-end` and suffix `-length`) for video seeking.
- **MIME detection**: `mime_from_path()` maps file extensions to MIME types (mp4→video/mp4, webm→video/webm, mkv→video/x-matroska, etc.).
- **Streaming**: Uses `tokio_util::io::ReaderStream` with 256KB chunks for low latency.
- **Routes**: `/api/scenes/{id}/media` for scenes, `/api/files/stream` for arbitrary library files.
- **Live streaming**: `/api/media/livestream` resolves yt-dlp stream URLs for live content (Chaturbate). Returns both a `stream_url` (direct HLS) and `embed_url` (embed page fallback).

#### Desktop System Tray

The tray implementation (`src-tauri/src/desktop/tray.rs`):

- **Close-to-tray** (default ON): Prevents window close, hides to tray instead (persistent background operation).
- **Minimize-to-tray** (default ON): Hides window to tray when minimized. **Uses a transition guard (`was_minimized` Mutex)** to avoid spurious hides from DPI changes, virtual desktop switches, and other `Resized` events.
- **Global hotkey** (default `Ctrl+Shift+A`): Toggles the main window visibility. Hotkey is unregistered/re-registered on settings change.
- **Tray menu**: Show ArcHive, Settings, Quit. Left-click toggles visibility.
- **Window label guard**: Only the `"main"` window triggers tray behavior — secondary webview windows (Chaturbate bridge) are ignored.
- **State**: `TrayHotkeyState` (registered shortcut + tracked minimize state) is managed via Tauri state.

### Site Adapters

17. **Implement `SiteAdapter` trait** from `src-tauri/src/sites/adapters/`. See existing adapters for patterns.
18. **Register new adapters** in `src-tauri/src/sites/registry.rs`.
19. **Download strategy**: Most sites resolve to yt-dlp. Use `DownloadTool::GalleryDl` for image galleries. Use `DownloadTool::DirectHttp` for direct media URLs.
20. **Cookie handling**: Access cookies via `SiteContext` and `CookieVault`. Never store cookies in plaintext outside the vault.

#### Chaturbate HTTP Scraping

Chaturbate uses a three-tier scraping strategy (no webview bridge required for browse/search):

1. **Primary — HTTP + scraper**: `fetch_html(url)` gets the raw HTML, `scraper` crate parses it with CSS selectors for room listings (username, thumbnail, viewer count, tags).
2. **Fallback — API endpoint**: If HTML parsing fails, tries JSON API endpoints the page uses internally.
3. **Desktop fallback — webview bridge** (`chaturbate_webview.rs`): On desktop only, opens a hidden secondary webview window to execute JS and extract data. This is the nuclear option when HTML+API both fail.
4. **Error**: All three failing returns a descriptive error.

Key files:

- `src-tauri/src/sites/adapters/chaturbate.rs` — primary scraping (browse + search)
- `src-tauri/src/sites/adapters/chaturbate_webview.rs` — desktop-only webview bridge fallback

### Runtime Modes & Feature Gating

| Mode           | Platform         | Capability                        | yt-dlp/ffmpeg | Chaturbate  | LAN Server | Tray | Global Hotkey |
| -------------- | ---------------- | --------------------------------- | ------------- | ----------- | ---------- | ---- | ------------- |
| **Local**      | Desktop          | Full yt-dlp / gallery-dl / ffmpeg | ✓ (sidecar)   | HTTP+WV     | ✓ (serve)  | ✓    | ✓             |
| **Standalone** | Mobile           | YouTube + direct media URLs only  | ✗             | API only    | ✗          | ✗    | ✗             |
| **Remote LAN** | Mobile → desktop | Full parity via REST API          | Via desktop   | Via desktop | ✓ (client) | ✗    | ✗             |

Configure in **Settings → Engine**. The frontend client (`api/client.ts`) automatically switches between local IPC and remote HTTP based on this setting.

- **Mobile defaults to `Local`**: `bootstrap_mobile_settings` in `src-tauri/src/lib.rs` forces `EngineMode::RemoteLan` → `Local` and sets a library path under app data. Remote LAN remains available when the user configures a desktop host.
- **Desktop-only code paths**: Webview bridge (`chaturbate_webview.rs`), tray (`desktop/tray.rs`), system tray hotkey, LAN server hosting.
- **Mobile standalone**: `src-tauri/src/mobile/standalone.rs` — limited to `resolve_standalone()` which handles YouTube + direct URLs only.

---

## Best Practices & Guidelines

### General

1. **Never hardcode secrets, tokens, or API keys**. The cookie vault uses AES-256-GCM encryption. LAN tokens are generated randomly.
2. **Keep TypeScript types and Rust models in sync**. `src/lib/types.ts` and `src-tauri/src/models.rs` must mirror each other. When adding a new model, update both files.
3. **Use the `@/` path alias** for all imports from `src/` (e.g., `import { api } from "@/lib/api/client"`). The alias is configured in `tsconfig.json` and `vite.config.ts`.
4. **Run lint and format before committing**:
   ```bash
   bun run lint && bun run format:check
   cd src-tauri && cargo clippy && cargo fmt --check
   ```

### Frontend (React/TypeScript)

5. **Strict TypeScript**: `noUnusedLocals`, `noUnusedParameters`, `noFallthroughCasesInSwitch` are all enabled. Fix all errors before committing.
6. **React hooks rules**: ESLint enforces `react-hooks` rules. Do not disable them.
7. **Prefer composition over prop drilling**. Use Zustand stores for shared state, React context for local scope.
8. **Route components are lazy-loaded** by default via TanStack Router. Do not add manual `React.lazy()` unless necessary.
9. **UI components**: Extend or create components in `src/components/ui/` using Radix primitives. Follow the shadcn pattern: accept `className`, merge with `cn()`, forward refs.
10. **Dark-first design**: The app defaults to dark mode (`class="dark"` on `<html>`). Always design for dark backgrounds first. Use oklch color tokens from the theme.

### Backend (Rust)

11. **Async everywhere**: All network and IO operations must be async (tokio). Use `block_on` only in Tauri command handlers when needed.
12. **Error propagation**: Use `?` operator with `AppError`. Never use `.unwrap()` in production code paths. Use `.ok_or()` or `.ok_or_else()` with descriptive messages.
13. **Thread safety**: Use `Arc<T>` for shared state, `Mutex`/`parking_lot::Mutex` for interior mutability. Never hold locks across `.await` points.
14. **Serde serialization**: Use `#[serde(rename_all = "snake_case")]` on enums and structs that cross the IPC boundary. This matches the frontend's camelCase convention via Tauri's default serde rename.
15. **Command handlers**: Keep `commands.rs` thin — delegate to `AppState` methods. The command layer is only responsible for type conversion and error mapping.
16. **Testing**: Write unit tests in-module (`#[cfg(test)]` mod tests). Use `tempfile` for filesystem tests. Test site adapters with saved HTML fixtures.

### Security

21. **Cookie vault**: Cookies are encrypted at rest with AES-256-GCM. Plaintext cookie files are written only temporarily for yt-dlp `--cookies` usage.
22. **LAN server**: Requires bearer token for all endpoints except `/api/health`. Tokens are randomly generated 32-byte hex strings.
23. **CSP**: Enabled in `tauri.conf.json` (`app.security.csp`) with allowlists for IPC, asset protocol, loopback media, and HTTPS media/CDNs. Tighten further only with care for player/proxy needs.
24. **No user input in shell commands**: When invoking yt-dlp or gallery-dl, sanitize URLs and never interpolate untrusted input into shell commands. Use `Command::new()` with proper argument arrays.

### Performance

25. **Lazy loading**: Route components are code-split by TanStack Router. Do not import heavy dependencies at the top level.
26. **Database queries**: Use FTS5 for search queries. Add indexes for frequently filtered columns.
27. **Image processing**: Use `image` crate for thumbnails. Perceptual hashing (`image_hasher`) for duplicate detection runs on a configurable threshold (default pHash distance: 10).
28. **Vite dev server**: Runs on port 1420 with strict port. HMR on port 1421 when using remote dev host. The `src-tauri/` directory is excluded from file watching.

### File Operations

29. **Windows paths**: Use backslashes in file paths but forward slashes work in most tools. When cross-platform compatibility matters, use `path::PathBuf` (Rust) or `path` module (Node).
30. **Binary sidecars**: Bundled binaries (`yt-dlp`, `ffmpeg`) live in `src-tauri/binaries/`. The `.gitignore` excludes them except for `.gitkeep` and `README.md`. Run `bun run setup:binaries` to download.
31. **Generated files**: Never edit `src/routeTree.gen.ts` manually. It is auto-generated by the TanStack Router Vite plugin.

---

## Testing

```bash
# Rust tests
cd src-tauri && cargo test

# Frontend lint
bun run lint

# Format check
bun run format:check

# Frontend tests — vitest run (NOT `bun test`)
bun run test
```

- Rust tests use `tempfile` for filesystem isolation.
- Site adapter tests should use saved HTML fixtures in `src-tauri/tests/fixtures/`.
- Frontend tests run on **Vitest + jsdom** (`vitest.config.ts`). Use `bun run test`
  (or `bun run test:watch`): `bun test` invokes Bun's built-in runner instead, which
  has no jsdom and no `vi.*` helpers, so it fails on this suite.
- `cargo test` / `cargo check` need a built `dist/`: `tauri::generate_context!` embeds
  the frontend at compile time and fails with ``resource path `..\dist` doesn't exist``.
  On a fresh clone run `bunx vite build` (or `bun run build`) before touching Rust.

---

## Common Tasks

### Adding a new site adapter

1. Create `src-tauri/src/sites/adapters/mysite.rs`
2. Implement `SiteAdapter` trait (see `docs/custom-sites.md`)
3. Register in `src-tauri/src/sites/registry.rs`
4. Add TypeScript types if needed in `src/lib/types.ts`
5. Update `docs/sites.md`

### Adding a new Tauri command

1. Define the function in `src-tauri/src/commands.rs` with `#[tauri::command]`
2. Register in `lib.rs` invoke handler: `commands::my_command`
3. Add the TypeScript wrapper in `src/lib/api/client.ts`
4. Add TypeScript types in `src/lib/types.ts` (mirror Rust model)

### Adding a new UI route

1. Create a file in `src/routes/myroute.tsx`
2. Export a `Route` using TanStack Router's `createFileRoute`
3. The route tree auto-registers on next `bun run dev`

### Modifying the database schema

1. Add migration SQL in `src-tauri/src/db/migrations.rs` as a new `MIGRATION_00X` constant.
2. Register it in the `migrations()` array in `src-tauri/src/db/migrate.rs` with an `AppliedIf` heuristic (`TableExists` or `ColumnExists`). Bump `CURRENT_MIGRATION_ID` there (backup manifests import it).
3. Prefer `run_migrations(&conn)` — `Database::new` and `archhive-db migrate` both call it. Do not re-inline gated `execute_batch` in `Database::new`. The bundled SQLite may not support `IF NOT EXISTS` on `ALTER TABLE`; `AppliedIf::ColumnExists` replaces the old `column_exists` guards.
4. Update `Database` methods in the same module.
5. Update or add Rust models in `models.rs`.
6. Mirror changes in `src/lib/types.ts`.
7. Add any new commands in `commands.rs`.

---

## References

- [Tauri v2 Docs](https://v2.tauri.app/)
- [TanStack Router](https://tanstack.com/router)
- [Tailwind CSS v4](https://tailwindcss.com/)
- [Radix UI](https://www.radix-ui.com/)
- [Zustand](https://zustand-demo.pmnd.rs/)
- [yt-dlp](https://github.com/yt-dlp/yt-dlp)
- [gallery-dl](https://github.com/mikf/gallery-dl)
- [SCrawler (reference)](https://github.com/AAndyProgram/SCrawler)
- [Stash (reference)](https://github.com/stashapp/stash)

---

## Learned User Preferences

- Do not create git commits unless the user explicitly asks
- Do not edit `Plan.md` when implementing attached plans
- Run `bun run lint`, `bun run format:check`, and `cd src-tauri && cargo test` before declaring work complete
- Primary dev clone is `D:\repos\archhive-app`; avoid running scripts or builds on deprecated `I:\dev\scrawler-app`
- Prefer desktop as the primary LAN host for Remote LAN clients; Android Wi-Fi share is optional/opt-in
- Do not push to remote without explicit user permission
- Windows `package.json` script entries for `.ps1` helpers should invoke `pwsh -NoProfile` (not Windows PowerShell 5.1)
- In PowerShell `.ps1` files, use `${Var}:` before colons (not `$Var:`) and avoid Unicode em-dashes in strings
- Never kill unrelated `cargo`/`rustc` (or other) build processes belonging to different projects on the machine
- Avoid parallel Cursor agent shells or migration jobs against slow I: USB HDD; run one I: file job at a time
- Use SuperCopy (`D:\repos\supercopy`) for large I: moves (not robocopy); set TEMP/TMP to `D:\temp` during shell work; do not proactively run I:\ migration scripts — user runs `scripts/migrate-models-supercopy.ps1` when ready
- Keep C: for Windows/games; Rust `target-dir` globally `I:/dev/cargo-target` via `~/.cargo/config.toml` (not `src-tauri/target` on D:)

---

## Learned Workspace Facts

- Read-only comments (R49, default OFF, no migration): `AppSettings.show_readonly_comments` + `readonly_comment_sites` allowlist gate `AppState::resolve_media_comments` before any fetch; scraped sites (pornhub/xvideos/xnxx/thothub/thisvid) parse via `sites/comments.rs`, others via yt-dlp `--write-comments`; Tauri `resolve_media_comments` + LAN `GET /api/media/comments?url=` (read-token allowed, not on loopback); UI renders plain text only, no write side effects (incognito-safe)
- Download queue order is persisted as `download_jobs.sort_order`; the worker claims the next due pending job by ascending `sort_order` (not channel FIFO / `created_at`). Jobs with a future `start_after` (R32, `MIGRATION_023`) are skipped so they do not block later due jobs; set/clear via `set_download_start_after` / `POST /api/downloads/{id}/start-after`. The 30s network tick re-wakes due deferred jobs. Reorder via `reorder_downloads` / `POST /api/downloads/reorder`. Global yt-dlp cap is `AppSettings.download_rate_limit` → `--limit-rate`
- Desktop watch-folder auto-import (`AppSettings.watch_folder_*`, default OFF): `notify` watches library root or a path under it; debounce + size-settle; `LibraryScanner::import_new_file` + `post_process_file`; status via `get_watch_folder_status` / `GET /api/library/watch-folder`
- Scheduled library DB backup (`AppSettings.scheduled_backup_*`, default OFF): 60s tick reuses `export_library_backup` into `{data_dir}/backups`; `prune_library_backups` keeps newest N; status via `get_scheduled_backup_status` / `GET /api/library/scheduled-backup`
- Post-download auto-organize (`AppSettings.auto_organize_*`, default OFF): after `import_download`, `library/organize.rs` move/copy video + `.jpg`/`.lq.jpg`/`.storyboard.jpg` via `render_naming_template`; Settings → Library card next to naming template
- Per-site naming overrides (`AppSettings.naming_template_overrides`, serde map, no migration): `resolve_naming_template` / `resolve_organize_template` in `downloads/naming.rs`; download `queue`/`plan_from_job` use `job.adapter`; Settings → Library `SiteNamingOverrides`
- Performer alias suggestions (`normalize_alias_key` / `suggest_from_title_and_path` catalog) + studio-from-URL (`library/studio_from_url.rs`) on download complete; aggregate allowlist skips YouTube/Reddit/TikTok/live/custom
- Performer aliases editable via `set_performer_aliases` / `PUT /api/performers/{id}/aliases` (replace semantics, cap 50); Tags index HTML5 drag → `setTagParent`; bulk retag already on `SceneBulkEditBar`
- Optimize / transcode (R25): `FfmpegProcessor::transcode` → H.264+AAC MP4 (720/480); `transcode_scenes` / `POST /api/scenes/transcode`; keep-original `{stem}.orig.{ext}`; force `set_scene_resolution`/`set_scene_duration`; event `library:transcode-progress`
- Files UI (R26): `apply_naming_template` / `POST /api/library/apply-naming` (always Move); FileEntry.scene_id; orphan owned-path matching (thumb/LQ/storyboard); Files orphan multi-select delete with size totals
- LAN on port **8787** serves the bundled React SPA (`lan-ui`), REST API, scene streaming, and `/files` (Vite is **1420** only; see `docs/lan-web.md`). Desktop hosts by default; Android Local can opt in to Wi-Fi share on the same port. Remote LAN clients: device `http://<host-lan-ip>:8787`, emulator `http://10.0.2.2:8787`; release APK needs `scripts/patch-android-lan.ps1` (`gen/android` is gitignored — run `bun run android:regen` if missing)
- Self-host: `archhive-serve` headless binary + `Dockerfile` / `docker-compose.yml` (guide `DOCKER.md`); `AppRuntime` (Tauri vs headless) drives sidecars; clients use existing Remote LAN settings — mDNS often fails in Docker, use manual `http://host:8787` + admin token
- Chaturbate live HLS on headless/self-host uses native `get_edge_hls_url_ajax` via `wreq` plus `/api/media/proxy`; yt-dlp m3u8 fetches 403 on mmcdn. CamsFinder `/model/chaturbate/{name}` must detect as `camsfinder` (host match before adapter-id substring) and map to `https://chaturbate.com/{name}/`
- Stripchat livestream browse is septaent-primary (`go.septaent.com/api/models`, 480p HLS, `BrowseFilters.country` / `tag=girls|men`); official `/api/front/models` stays the fallback and search path. Native room resolve reads numeric `viewCam.model.id`, treats group/public shows as live, and rejects only an active private show.
- Android standalone: youtubedl-android + AAR ffmpeg/ffprobe (`FFmpeg.init`, no `setup:binaries:android`); `build:apk` / `build:apk:fast` / `build:apk:release` auto-run `scripts/patch-android-ytdlp.ps1`; `reqwest` uses **rustls** (not OpenSSL)
- Mobile defaults to `local` engine mode with on-device yt-dlp + loopback media server; Remote LAN is optional when a host is configured; bottom nav must include **Settings** (Home, Browse, Downloads, Library, Settings)
- `build:apk` uses `--target aarch64` with a typecheck prebuild; `build:apk:fast` skips lint/format and only runs `tsc && vite build` before the APK build
- Explore tab (`/explore`) uses the CamGirlFinder API (name/face/random/similar); custom URL browse route is `/browse/by-url`; Browse Auto-detect non-URL queries go to `/browse/all/$slug` (R46) and fan out `api.browse` with concurrency 3
- Desktop system tray (`src-tauri/src/desktop/tray.rs`): close-to-tray and minimize-to-tray default on, global show/hide hotkey default **Ctrl+Shift+A**, tray menu opens Settings; configure in Settings → **Desktop**
- In-app shortcuts (`src/lib/shortcuts/`): localStorage prefs enable/disable + rebind; Settings → Desktop map; Ctrl+K palette fuzzy-jumps to scenes/performers/tags (client-side, scenes capped at 200)
- Windows Android helpers: `bun run android:dev` / `tauri:android:dev` (AVD + `TAURI_DEV_HOST` LAN IP + `CARGO_TARGET_DIR=*-android`); `bun run android:dev:lan` when a :8787 host is needed; `bun run android:regen` after identifier/icon changes or when `src-tauri/gen/android` is missing
- Frontend plugins: Bun + TypeScript only, clone into `plugins/`, run `bun run plugins:generate` after changes (`predev`/`prebuild` run it automatically); scrape/download backends still need Rust site adapters
- Ship cadence: `ROADMAP.md` (`## Now` / `## Later` / `## Done`) drives `/ship-roadmap`; release cuts use `bun run version:bump <version>`
- DB migrations: `db::migrate::run_migrations` + `schema_migrations` ledger; CLI `cargo run --bin archhive-db -- status|migrate|check --db <path>`; `CURRENT_MIGRATION_ID` lives in `db/migrate.rs` (backup re-exports it). With extra `[[bin]]`s, `src-tauri/Cargo.toml` must set `default-run = "archhive-app"` or `tauri build` fails with “failed to find main binary”
- `scripts/` AI/ComfyUI helpers (`migrate-models-supercopy.ps1`, `lib/supercopy-migrate.ps1`, `stop-agent-io-storm.ps1`, `AI-SETUP-README.md`); canonical AI models on `I:\Models`, Stability Matrix on `I:\StabilityMatrix-win-x64`
- Keep `@tauri-apps/*` on the same major.minor as the locked Rust crates (`tauri` 2.13 / `tauri-plugin-dialog` 2.9) or `bun run tauri` errors on mismatch. CI `cd src-tauri && cargo audit` loads `src-tauri/.cargo/audit.toml` only (not the repo-root copy). Lock `zbus` 5.19.3 / 6.12.0 and `zvariant` 5.15.2 so RUSTSEC-2026-0724, RUSTSEC-2026-0740, RUSTSEC-2026-0741, and RUSTSEC-2026-0752 stay patched without ignores.
