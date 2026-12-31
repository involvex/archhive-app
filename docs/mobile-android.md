# Android development and Remote LAN

## Prerequisites

- Android SDK + NDK (via Android Studio)
- Rust Android targets: `rustup target add aarch64-linux-android armv7-linux-androideabi`
- Java 17+
- Desktop ArcHive running with LAN server enabled

HTTP client uses **rustls** (not OpenSSL), so no `OPENSSL_DIR` / NDK OpenSSL setup is required for Android builds.

Android standalone builds ship an embedded yt-dlp engine (youtubedl-android Kotlin plugin)
plus Android-native ffmpeg/ffprobe from the same AAR (`FFmpeg.init` unpacks
`libffmpeg.zip.so` at runtime). You do **not** need `setup:binaries:android` for
media tools — they are included with the APK via Gradle dependencies applied by
`scripts/apply-android-patches.ps1` (LAN + yt-dlp) / `bun run android:regen`.
APK scripts (`build:apk`, `build:apk:fast`, `build:apk:release`) re-apply
patches and run `scripts/validate-android-build.ps1` before packaging.

**youtubedl-android version pin:** `0.18.1` (library + ffmpeg AARs) is set once at the top of
[`scripts/patch-android-ytdlp.ps1`](../scripts/patch-android-ytdlp.ps1) /
[`scripts/patch-android-ytdlp.sh`](../scripts/patch-android-ytdlp.sh). To upgrade: bump the
constant, run `bun run android:patches`, smoke `YtDlpPlugin` execute + `FFmpeg.init` on device.

Remote LAN mode offloads downloads to the desktop host and needs no on-device engines.

## One-time setup

```bash
bun install
bun run tauri android init
```

If you changed `identifier` in `tauri.conf.json` (e.g. `com.scrawler` → `com.archhive.app`), regenerate Android:

```powershell
bun run android:regen
```

`android:regen` also applies [`scripts/apply-android-patches.ps1`](../scripts/apply-android-patches.ps1), which runs:

- [`scripts/patch-android-lan.ps1`](../scripts/patch-android-lan.ps1) — cleartext HTTP + media permissions + PiP + FG service
- [`scripts/patch-android-ytdlp.ps1`](../scripts/patch-android-ytdlp.ps1) — restores `YtDlpPlugin.kt`, `DownloadForegroundService.kt`, `DownloadNotificationBridge.kt`, `PendingResumeWorker.kt`, youtubedl-android **0.18.1** Gradle deps, WorkManager, and ProGuard keep rules from [`src-tauri/android-overlays/`](../src-tauri/android-overlays/). The download notification exposes Pause/Cancel and opens Downloads on tap. `YtDlpPlugin.saveToGallery` copies an on-device scene into public Movies (videos) or Pictures (images) and opens the share sheet (R34). On API 24-28 the same command asks for `WRITE_EXTERNAL_STORAGE` when the user taps Save, then resumes or reports a denial; `MainActivity.onRequestPermissionsResult` forwards that result.
- [`scripts/patch-android-share.ps1`](../scripts/patch-android-share.ps1) — share-target `SEND`/`SEND_MULTIPLE` and `ACTION_VIEW` intent filters, `ShareIntentPlugin.kt` overlay, and `MainActivity` intent forwarding. A viewed `file:`/`content:` video is copied into app cache, then bulk import copies it into the library.
- [`scripts/patch-android-screenshot.ps1`](../scripts/patch-android-screenshot.ps1) — `ScreenshotGuardPlugin.kt` (`FLAG_SECURE` while App Lock or Private Mode is on)

Then it runs [`scripts/validate-android-build.ps1`](../scripts/validate-android-build.ps1) (`-Strict`) so a broken overlay fails the regen.

**Do not skip the YtDlp overlay.** Without it, release R8 minify or a fresh `tauri android init` can leave `register_android_plugin("YtDlpPlugin")` failing at boot.

SDK / `minSdk` / permissions live in the patched Gradle + Manifest after overlays — [`src-tauri/tauri.android.conf.json`](../src-tauri/tauri.android.conf.json) is only a merge overlay for `lan-ui` resources.

On Windows, re-apply + validate without a full regen:

```powershell
bun run android:patches
bun run android:validate
# or:
.\scripts\apply-android-patches.ps1
.\scripts\validate-android-build.ps1
```

Debug builds already allow cleartext; the LAN patch is mainly for release APKs.

## Run on device or emulator

**Use one of these (they share the same helper now):**

```powershell
bun run android:dev
bun run tauri:android:dev
```

That script:

1. Boots an AVD if needed
2. Sets `TAURI_DEV_HOST` / `--host` to your PC LAN IP (fixes Android “Website not available” — `localhost` on the phone is not your PC)
3. Uses a separate `CARGO_TARGET_DIR` (`*-android`) so a desktop `tauri dev` cannot steal the cargo file lock
4. Does **not** start desktop ArcHive by default (standalone Local engine)

For Remote LAN testing (desktop API on :8787):

```powershell
# Option A — dedicated flag (starts desktop in another window, then Android)
bun run android:dev:lan

# Option B — two terminals (clearest when debugging locks)
# Terminal 1:
$env:ARCHIVE_AUTO_LAN='1'; bun run tauri dev
# Terminal 2 (after http://127.0.0.1:8787/api/health is up):
bun run android:dev
```

Or pass a device id explicitly (from `adb devices`):

```powershell
bun run android:dev -- -Device emulator-5554
```

## Physical device over Wi‑Fi (ADB wireless)

Phone and PC must be on the same LAN (e.g. PC `192.168.178.69`, phone `192.168.178.90`).

```powershell
adb devices                    # confirm device listed
bun run tauri android dev <device-id>
```

**Two different ports — don't mix them up:**

| Port   | Purpose                                                                         |
| ------ | ------------------------------------------------------------------------------- |
| `1420` | Vite dev UI only (`http://192.168.178.69:1420`) — loaded by `tauri android dev` |
| `8787` | **Remote LAN API** — set this in app Settings → Engine → Remote LAN             |

Opening `http://<pc-ip>:1420` in **Chrome** is not the Android app — it is browser-only dev UI. Use the installed APK from `bun run android:dev`, or configure Remote LAN on port **8787** in browser mode.

On a **physical phone**, Remote LAN host must be your **PC LAN IP**:

```
http://192.168.178.69:8787
```

`10.0.2.2` is **emulator-only** and will not work on a real device.

Allow both ports through Windows Firewall on the desktop.

## Remote LAN test flow

1. Prefer `bun run android:dev` (sets LAN IP for Vite). Do **not** run bare `tauri android dev` without `--host` — the WebView will try `localhost` on the phone and show “Website not available”.
2. Close extra desktop `tauri dev` windows unless you need Remote LAN. Dual cargo watchers need separate target dirs (the helper sets `*-android` automatically).
3. Run `bun run android:dev` (auto-starts AVD; add `android:dev:lan` only when you need desktop :8787).
4. **Desktop:** confirm `http://127.0.0.1:8787/api/health` returns `"auth_required": false` when using LAN.
5. **Phone:** Settings → Engine → Remote LAN → tap discovered **ArcHive @ 192.168.x.x** → **Test Connection**.
6. **Windows Firewall:** allow inbound **TCP 8787** (and **1420** for Vite hot reload) on the desktop PC.
7. Dashboard shows a green connection chip when health succeeds.

### Verification checklist

| Step      | Expected                                                                 |
| --------- | ------------------------------------------------------------------------ |
| Health    | `auth_required: false` when using `ARCHIVE_AUTO_LAN` / `android:dev`     |
| Discovery | mDNS finds PC at `http://192.168.178.69:8787` (your LAN IP)              |
| Browse    | ThotHub search, Reddit channel, PornHub model (with cookies), Custom URL |
| APK       | `bun run build:apk` uses `--target aarch64` only (~15–25 min vs 1h+)     |

## LAN web UI (browser)

When LAN sharing is enabled on the **desktop** or on this **Android** app (Local engine → Settings → LAN → Share library on Wi-Fi), the built React app is served at **`http://<host-ip>:8787/`** on your local network (not port 1420). See [lan-web.md](lan-web.md).

| URL                                | Purpose                                                    |
| ---------------------------------- | ---------------------------------------------------------- |
| `http://<host-ip>:8787/`           | Full ArcHive UI (browse, library, downloads)               |
| `http://<host-ip>:8787/files`      | Folder browser under your library path (like `bunx serve`) |
| `http://<host-ip>:8787/?token=...` | First-time browser access when LAN auth is required        |

**Copy web link** / QR on the host copies the URL with token. Android hosting always requires a token and shows a persistent notification while sharing.

Video playback uses `GET /api/scenes/{id}/media` and `GET /api/files/stream` with HTTP Range support (seek in browser).

### Android as LAN host (manual)

1. Phone: Settings → Engine → **On-device (this phone)**.
2. Settings → LAN → **Share library on Wi-Fi** (allow the notification).
3. Copy web link / Show QR.
4. Another device on the same Wi-Fi opens the link in a browser.
5. Turn sharing off when done (returns to the on-device `127.0.0.1` media proxy).

## Remote LAN test flow (manual)

1. **Host:** Settings → LAN → enable sharing (desktop or Android Local). Copy API token.
2. **Desktop host:** `bun run build` so LAN can serve `dist/` (optional but recommended).
3. **Find host IP:** `ipconfig` (Windows) or the LAN URL shown in Settings. Example: `192.168.178.69`.
4. **Phone/emulator (client):** Settings → Engine → **Remote LAN**
   - Tap a host under **LAN discovery** (mDNS), or enter manually:
   - **Emulator → desktop:** `http://10.0.2.2:8787` (listed automatically)
   - **Physical device:** pick discovered host, e.g. `http://192.168.178.69:8787`
   - Token: optional when desktop runs with `ARCHIVE_AUTO_LAN` (e.g. `bun run android:dev`); required for Android hosts
5. Tap **Test Connection** — should show host app version.
6. Browse sites and queue downloads; jobs run on the host.

## Emulator networking notes

- Android emulator accessing host machine: use `http://10.0.2.2:8787` instead of LAN IP.
- Physical device must be on the same Wi‑Fi as the desktop.

## Troubleshooting

| Issue                                                       | Fix                                                                                                                                                                                 |
| ----------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `FrameInsert open fail` in logcat                           | Usually MIUI noise — see [troubleshooting-android.md](troubleshooting-android.md)                                                                                                   |
| `om.archhive.app` in logs                                   | Truncated `com.archhive.app` — verify with `android:regen` if UI is broken                                                                                                          |
| --------------------------------------                      | ----------------------------------------------------------------------------------------                                                                                            |
| `yt-dlp-aarch64-linux-android` missing                      | Sidecars are desktop-only; run `bun run android:regen`                                                                                                                              |
| `Unresolved reference: TauriActivity`                       | Stale `gen/android` after identifier change; run `bun run android:regen`                                                                                                            |
| App runs but `invoke` is undefined                          | Set Engine → **Remote LAN**; ensure desktop LAN is on. Rebuild after capability changes.                                                                                            |
| Read-only filesystem on Android                             | Mobile uses app data dir for DB; downloads go via Remote LAN desktop host                                                                                                           |
| `ERR_CLEARTEXT_NOT_PERMITTED`                               | Run `scripts/patch-android-lan.ps1` and rebuild                                                                                                                                     |
| Connection refused                                          | Firewall: allow TCP **8787** on PC (API). `:1420` is dev UI only.                                                                                                                   |
| Used `:1420` in Remote LAN                                  | Remote LAN API is port **8787**, not the Vite dev port 1420                                                                                                                         |
| 401 Unauthorized                                            | Verify API token matches desktop LAN token                                                                                                                                          |
| Empty browse results                                        | Ensure desktop app is running and cookies are configured                                                                                                                            |
| `YoutubeDL/FFmpeg not initialized`, no versions in Settings | APK was packaged with compressed native libs (`extractNativeLibs=false`). `patch-android-ytdlp` sets `jniLibs.useLegacyPackaging = true`; run `bun run android:patches` and rebuild |

## Scripts

| Command                                  | Description                                            |
| ---------------------------------------- | ------------------------------------------------------ |
| `bun run android:regen`                  | Regenerate `gen/android` + apply patches + validate    |
| `bun run android:patches`                | Re-apply LAN + yt-dlp overlays without full regen      |
| `bun run android:validate`               | Preflight check for patched `gen/android`              |
| `bun run android:dev`                    | AVD + Android dev (LAN IP host, separate cargo target) |
| `bun run android:dev:lan`                | Same + auto-start desktop LAN on :8787                 |
| `bun run tauri:android:dev`              | Alias of `android:dev`                                 |
| `bun run tauri android build`            | Release APK/AAB                                        |
| `bun run build:apk`                      | Debug APK, aarch64 only (patches + validate)           |
| `bun run build:apk:fast`                 | Skip lint/format; vite build + aarch64 APK             |
| `.\scripts\apply-android-patches.ps1`    | Atomic LAN + yt-dlp patch apply                        |
| `.\scripts\validate-android-build.ps1`   | Fail if overlays / cleartext / YtDlpPlugin incomplete  |
| `.\scripts\patch-android-lan.ps1`        | Allow HTTP + mDNS multicast on Android                 |
| `.\scripts\patch-android-cookie.ps1`     | CookieLoginActivity + Termux RUN_COMMAND bridge        |
| `.\scripts\patch-android-share.ps1`      | Share-sheet target (SEND / VIEW to Bulk import)        |
| `.\scripts\patch-android-screenshot.ps1` | FLAG_SECURE while App Lock or Private Mode is on       |
| `.\scripts\patch-android-vault.ps1`      | MediaScanPlugin + USE_BIOMETRIC for the media vault    |

## Share target (Android share sheet)

ArcHive appears in the Android share sheet as **Add to ArcHive** for `text/plain`
(single `SEND` + multiple `SEND_MULTIPLE`). Sharing a video URL from Chrome or
any app opens ArcHive on the **Downloads** tab with **Bulk import URLs** prefilled.

ArcHive also handles `ACTION_VIEW` for `http`/`https` links and `video/*` files
(same **Add to ArcHive** label). Opening a link lands the URL in Bulk import.
Opening a local video copies it into app cache while the intent grant is valid
and prefills that file URL. Queueing still extracts `http`/`https` links; a local
file URL stays visible in the import box for the next step.

How it works: `MainActivity.onCreate` / `onNewIntent` forwards the intent to the
`ShareIntentPlugin` static slot (`src-tauri/android-overlays/ShareIntentPlugin.kt`).
The frontend pulls it via the `get_pending_share` command (take + clear) — polled
by `AppShell` on boot, on window focus, and every 2.5s on mobile, with a backup
poll on the Downloads page for cold starts. Follow-up shares append with a newline
instead of overwriting what is already queued.

On Android, App Lock or Private Mode also sets `FLAG_SECURE` so screenshots and
the recents thumbnail stay blank until both settings are off
(`scripts/patch-android-screenshot.ps1`).

On-device library scenes can be exported with **Save to Movies** (videos) or
**Save to Gallery** (images) from the scene menu or player. The Kotlin
`YtDlpPlugin.saveToGallery` command copies the file through MediaStore into
`Movies/ArcHive/` or `Pictures/ArcHive/` and then opens the system share sheet.
Remote LAN, desktop, and iOS do not show the action.

On Android 7-9 (API 24-28), Save asks for the storage permission at tap time.
Granting it finishes the same export. Denying it, including Don't ask again,
fails the save with a storage-permission message. Android 10 and later keep
using scoped storage and do not show that prompt.

Device check (user-run; do not install APKs from the agent):

1. R35: share or `ACTION_VIEW` an http(s) URL and confirm Downloads bulk import prefills.
2. R51: enable App Lock or Private Mode, take a screenshot, confirm it is blocked; disable both and confirm screenshots work.
3. API 24-28: revoke storage permission, Save to Movies, grant the prompt, and confirm the file lands in Movies/ArcHive and the share sheet opens. Repeat and deny: the save fails with a clear message and the app stays up. On API 29+, Save shows no storage prompt.
4. Issue #1 / R36: start a download, confirm the foreground notification shows live percent, Pause/Cancel from the shade, tap opens Downloads, grouped summary for a batch, and Wi-Fi/battery-paused text.

Test without leaving the desk:

```powershell
adb shell am start -a android.intent.action.SEND --es android.intent.extra.TEXT "https://www.pornhub.com/view_video.php?viewkey=xyz" -t text/plain -n com.archhive.app/.MainActivity
adb shell am start -a android.intent.action.VIEW -d "https://www.pornhub.com/view_video.php?viewkey=xyz" -n com.archhive.app/.MainActivity
```

Then confirm the Downloads tab opens with the URL in Bulk import. For multiple
URLs, share text containing several links or use `SEND_MULTIPLE` — they land as
newline-separated lines. Device install stays a manual step.

## Cookie capture + optional Termux handoff

Android can harvest a site session with no browser or extension: **Settings → Cookies →
Catch cookies in-app** opens the site login in an in-app WebView (`CookieLoginActivity`,
installed by `scripts/patch-android-cookie.ps1`). Capture is **manual** — the window stays
open until you tap **Save cookies**; Cancel / Back / the 10 minute timeout save nothing, so a
half-finished multi-step login (e.g. Stripchat via the X OAuth flow) cannot overwrite a good
session. The frontend pulls the result with `poll_cookie_harvest` (take + clear), and a
raw share-text cookie export is offered for import through a dialog.

Optional: with the custom Termux fork
([involvex/termux-app](https://github.com/involvex/termux-app), `com.involvex.termux_app`),
**Settings → Cookies → → Termux** pushes a stored jar into `~/arc-hive/<site>.cookies` via the
fork's `RUN_COMMAND` service. Needs `allow-external-apps = true` in Termux; ArcHive works
fully without it.

Supported sites, HttpOnly limits and the full flow: [cookie-import.md](./cookie-import.md).

## Media vault on Android

The vault (`docs/vault.md`) moves chosen scenes into app-private internal storage
(`<app data>/vault_media/`, with a `.nomedia` marker). Other apps cannot read that
directory, and `MediaStore` never indexes it.

Two device-specific pieces are installed by `scripts/patch-android-vault.ps1`
(part of `apply-android-patches.ps1`, so `android:regen` / `build:apk` pick it up):

- **`MediaScanPlugin.kt`** — Rust calls it after every vault/restore via
  `mobile::media_scan::rescan_paths` and `delete_paths`. Rescan drops stale
  MediaStore rows; delete matches by `DISPLAY_NAME`/`RELATIVE_PATH` (scoped
  storage) and may prompt with `MediaStore.createDeleteRequest` on Android 11+
  (activity-result handled). Without this, a file moved out of
  `Download/ArcHive/` can linger in gallery apps as a broken thumbnail.
- **`<uses-permission android:name="android.permission.USE_BIOMETRIC" />`** — needed
  by `@tauri-apps/plugin-biometric` for the unlock prompt.

Unlocking uses the device biometric/credential sheet. If no biometric is enrolled,
the vault still opens (with a plain confirmation) so a user cannot be locked out of
their own library — the UI flags that case as "no biometrics available".

Vaulted scenes are never visible over Remote LAN unless **Settings → Privacy →
Expose vaulted items over the LAN server** is on _and_ the desktop vault is
unlocked; the on-device loopback server on the phone is exempt. See
[lan-web.md](./lan-web.md#vaulted-media).
