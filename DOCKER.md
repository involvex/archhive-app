# Self-host ArcHive with Docker

Run a **full ArcHive host** (library, browse/search adapters, downloads via yt-dlp/ffmpeg, LAN REST API + SPA) in a container. Android and desktop apps connect with **Settings → Engine → Remote LAN** — the same path they already use when a desktop PC shares on port **8787**.

This is **not** a thin library-only streamer. The container runs `archhive-serve`, which starts the same Axum surface as desktop LAN sharing.

## Requirements

- Docker Engine + Compose v2
- Image build uses **Rust ≥ 1.97** (Tauri 2.13 / plugin-dialog 2.9 / cargo-platform 0.3.5 in the lock; override with `--build-arg RUST_VERSION=…`)
- Build/runtime currently need **GTK 3 + WebKitGTK 4.1** packages because `archhive-serve` still links the Tauri app crate (headless-only feature split is follow-up work)
- Image build downloads Linux **yt-dlp + ffmpeg** sidecars via `scripts/setup-binaries.sh` so Tauri `externalBin` validation succeeds
- A folder for media (videos; optional `{stem}.jpg` / `.lq.jpg` / `.storyboard.jpg` sidecars)
- Clients on the same network (or a reverse proxy — see below)

## Quick start

```bash
cp .env.example .env
# Edit ARCHHIVE_LAN_TOKEN and ARCHHIVE_LIBRARY_HOST_PATH

mkdir -p library data
docker compose up -d --build
docker compose logs -f archhive
```

On first start the container prints (and Compose logs show) the admin token and a local web link.

**Host port:** Compose publishes `${ARCHHIVE_LAN_PORT:-8787}` → container `8787`. If your `.env` sets `ARCHHIVE_LAN_PORT=8788`, use **8788** on the host (not 8787).

```bash
# replace 8787 with your ARCHHIVE_LAN_PORT if different
curl -s http://127.0.0.1:8787/api/health
```

Open the SPA on the **published host port**: `http://127.0.0.1:8787/` (or `http://<lan-ip>:8787/?token=<ARCHHIVE_LAN_TOKEN>`).

## Volumes

| Mount                                     | Inside container | Contents                                        |
| ----------------------------------------- | ---------------- | ----------------------------------------------- |
| Named volume `archhive_data`              | `/data`          | `archhive.db`, `vault.key`, `cookies/`, backups |
| Bind mount (`ARCHHIVE_LIBRARY_HOST_PATH`) | `/library`       | Media library root                              |

Keep `/data` on a Docker volume so DB and cookie vault survive image rebuilds. Point `ARCHHIVE_LIBRARY_HOST_PATH` at your existing library (or an empty folder for a fresh library).

## Environment

| Variable                 | Default       | Meaning                                        |
| ------------------------ | ------------- | ---------------------------------------------- |
| `ARCHHIVE_DATA_DIR`      | `/data`       | App data directory                             |
| `ARCHHIVE_LIBRARY_PATH`  | `/library`    | Media root (must be writable for downloads)    |
| `ARCHHIVE_LAN_PORT`      | `8787`        | **Host** publish port → container `8787`       |
| `ARCHHIVE_PUBLIC_URL`    | _(unset)_     | Optional advertised base for QR / Remote LAN   |
| `ARCHHIVE_LAN_AUTH`      | `true`        | Require Bearer / `?token=` (keep on)           |
| `ARCHHIVE_LAN_TOKEN`     | _(generated)_ | Admin token; set in `.env` for stable restarts |
| `ARCHHIVE_STATIC_UI_DIR` | `/app/lan-ui` | Built SPA (`index.html`)                       |
| `RUST_LOG`               | `info`        | Tracing filter                                 |

Compose always runs the process on container port **8787** and maps host `${ARCHHIVE_LAN_PORT}` → `8787`. Set `ARCHHIVE_PUBLIC_URL=http://<lan-ip>:<host-port>` so `/api/health` does not advertise a Docker bridge IP (`172.x`) to Remote LAN clients.

## Connect Android / desktop clients

1. Ensure the phone/PC is on a network that can reach the Docker host (same LAN, or VPN).
2. In the ArcHive app: **Settings → Engine → Remote LAN**.
3. **Remote host:** `http://<docker-host-lan-ip>:<ARCHHIVE_LAN_PORT>` (no trailing slash). Do **not** use a `172.x` Docker bridge IP from `/api/health` unless you set `ARCHHIVE_PUBLIC_URL`.
4. **API token:** the admin token from `.env` / container logs.
5. **Test Connection** — should hit `/api/health` and succeed.

mDNS discovery (`_archhive._tcp`) often **does not work** from Docker. Prefer the manual IP URL. Emulator → host: `http://10.0.2.2:<ARCHHIVE_LAN_PORT>`.

Use an **admin** token for the full mobile/desktop app (downloads, settings, cookies). Read-scoped tokens are for kiosk/player clients only (see `docs/lan-web.md`).

## Firewall

Allow inbound **TCP 8787** on the Docker host (Windows Defender Firewall / `ufw` / cloud security group). Guest Wi‑Fi with client isolation cannot reach the host.

## Reverse proxy / HTTPS

Clients default to `http://`. If you terminate TLS (Caddy, nginx, Traefik):

- Proxy to `http://archhive:8787`
- Forward `Authorization` and query `token`
- Preserve **HTTP Range** for `/api/scenes/{id}/media` and `/api/files/stream`
- Set client **Remote host** to `https://your.domain` (no port if 443)

Do not expose an unauthenticated (`ARCHHIVE_LAN_AUTH=false`) instance on the public internet.

## Local binary (without Docker)

```bash
bun run build
cd src-tauri
cargo run --release --bin archhive-serve
```

Set the same `ARCHHIVE_*` env vars. Place the Vite `dist/` at `ARCHHIVE_STATIC_UI_DIR` (or `./dist` / `/app/lan-ui`).

## Ops tips

- **Logs:** `docker compose logs -f archhive`
- **DB migrate/check:**  
  `docker compose exec archhive archhive-db status --data-dir /data`  
  `docker compose exec archhive archhive-db check --data-dir /data`
- **Update yt-dlp:** rebuild the image (runtime stage downloads latest yt-dlp) or exec into the container and replace `/usr/local/bin/yt-dlp`
- **Cookies:** import via the web UI or a Remote LAN client (Settings → Cookies); vault key lives under `/data`
- **Chaturbate/Stripchat:** HTTP/API scraping works; desktop webview fallbacks are unavailable in the container. Live playback uses the native edge HLS resolver (`wreq` Chrome TLS profile) and `/api/media/proxy` — yt-dlp still 403s mmcdn playlists. CamsFinder/CamGirlFinder Chaturbate rooms map to the underlying `chaturbate.com` URL before resolve.
- **Image size:** `archhive-serve` still links GTK 3 + WebKitGTK 4.1 because it shares the Tauri app crate; a GUI-free feature split is still follow-up work.

## Architecture

```
Android / desktop (Remote LAN) ──HTTP Bearer──► :8787 archhive-serve
Browser ──http://host:8787/?token=──► SPA + /api/*
archhive-serve → SQLite (/data) + library (/library) + yt-dlp/ffmpeg
```

## Related docs

- [docs/lan-web.md](docs/lan-web.md) — auth scopes, streaming, vault LAN rules
- [docs/mobile-android.md](docs/mobile-android.md) — Remote LAN on Android
