#!/usr/bin/env bash
# Patches generated Android project with YtDlpPlugin, youtubedl-android deps, and ProGuard keeps.
# Run after `tauri android init` / android:regen (gen/android is gitignored).
#
# Version pin: change YOUTUBE_DL_ANDROID_VERSION below when upgrading.
# Then: apply patches / android:regen, smoke YtDlpPlugin execute + FFmpeg.init,
# and update docs/mobile-android.md if the pin changes.

set -euo pipefail

# Pin both library + ffmpeg AARs to the same release. Bump together only.
YOUTUBE_DL_ANDROID_VERSION="0.18.1"
WORK_RUNTIME_KTX_VERSION="2.9.1"

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
GEN_ANDROID="${1:-$ROOT/src-tauri/gen/android}"
OVERLAYS="$ROOT/src-tauri/android-overlays"

GRADLE="$GEN_ANDROID/app/build.gradle.kts"
PROGUARD="$GEN_ANDROID/app/proguard-rules.pro"
PLUGIN_DEST_DIR="$GEN_ANDROID/app/src/main/java/com/archhive/app"
PLUGIN_DEST="$PLUGIN_DEST_DIR/YtDlpPlugin.kt"
PLUGIN_SRC="$OVERLAYS/YtDlpPlugin.kt"
PROGUARD_OVERLAY="$OVERLAYS/proguard-ytdlp.pro"

if [[ ! -f "$GRADLE" ]]; then
  echo "Android project not found at $GEN_ANDROID. Run: bun run tauri android init" >&2
  exit 1
fi

if [[ ! -f "$PLUGIN_SRC" ]]; then
  echo "Missing overlay: $PLUGIN_SRC" >&2
  exit 1
fi

mkdir -p "$PLUGIN_DEST_DIR"
cp "$PLUGIN_SRC" "$PLUGIN_DEST"
echo "Installed YtDlpPlugin.kt -> $PLUGIN_DEST"

if [[ -f "$OVERLAYS/DownloadForegroundService.kt" ]]; then
  cp "$OVERLAYS/DownloadForegroundService.kt" "$PLUGIN_DEST_DIR/DownloadForegroundService.kt"
  echo "Installed DownloadForegroundService.kt"
fi
if [[ -f "$OVERLAYS/DownloadNotificationBridge.kt" ]]; then
  cp "$OVERLAYS/DownloadNotificationBridge.kt" "$PLUGIN_DEST_DIR/DownloadNotificationBridge.kt"
  echo "Installed DownloadNotificationBridge.kt"
else
  echo "Missing overlay: $OVERLAYS/DownloadNotificationBridge.kt" >&2
  exit 1
fi
if [[ -f "$OVERLAYS/PendingResumeWorker.kt" ]]; then
  cp "$OVERLAYS/PendingResumeWorker.kt" "$PLUGIN_DEST_DIR/PendingResumeWorker.kt"
  echo "Installed PendingResumeWorker.kt"
fi
if [[ -f "$OVERLAYS/CookieBrowserPlugin.kt" ]]; then
  cp "$OVERLAYS/CookieBrowserPlugin.kt" "$PLUGIN_DEST_DIR/CookieBrowserPlugin.kt"
  echo "Installed CookieBrowserPlugin.kt"
fi

if ! grep -q 'youtubedl-android:library' "$GRADLE"; then
  python3 - "$GRADLE" "$YOUTUBE_DL_ANDROID_VERSION" "$WORK_RUNTIME_KTX_VERSION" <<'PY'
import sys
from pathlib import Path
path = Path(sys.argv[1])
ver = sys.argv[2]
wm = sys.argv[3]
text = path.read_text()
deps = f'''    // youtubedl-android: bundles Python + yt-dlp (pin: {ver})
    implementation("io.github.junkfood02.youtubedl-android:library:{ver}")
    implementation("io.github.junkfood02.youtubedl-android:ffmpeg:{ver}")
    implementation("androidx.work:work-runtime-ktx:{wm}")
'''
needle = "dependencies {"
idx = text.find(needle)
if idx < 0:
    raise SystemExit("Could not find dependencies block")
insert_at = idx + len(needle)
text = text[:insert_at] + "\n" + deps + text[insert_at:]
path.write_text(text)
print(f"Added youtubedl-android {ver} + WorkManager deps to build.gradle.kts")
PY
elif ! grep -q 'work-runtime-ktx' "$GRADLE"; then
  python3 - "$GRADLE" "$WORK_RUNTIME_KTX_VERSION" <<'PY'
import sys
from pathlib import Path
path = Path(sys.argv[1])
wm = sys.argv[2]
text = path.read_text()
deps = f'    implementation("androidx.work:work-runtime-ktx:{wm}")\n'
needle = "dependencies {"
idx = text.find(needle)
if idx < 0:
    raise SystemExit("Could not find dependencies block")
insert_at = idx + len(needle)
text = text[:insert_at] + "\n" + deps + text[insert_at:]
path.write_text(text)
print("Added WorkManager dependency to build.gradle.kts")
PY
else
  echo "youtubedl-android Gradle deps already present (pin $YOUTUBE_DL_ANDROID_VERSION)."
fi

# R8 / AGP optimization keeps breaking release builds (commons-compress, Jackson Args,
# WorkManager WorkDatabase_Impl constructors). Prefer debug parity over APK size.
if ! grep -q 'r8-off marker' "$GRADLE"; then
  python3 - "$GRADLE" <<'PY'
import re
import sys
from pathlib import Path
path = Path(sys.argv[1])
text = path.read_text()
opt = re.compile(
    r'(?s)(getByName\("release"\)\s*\{[^}]*?optimization\s*\{[^}]*?)enable\s*=\s*true'
)
legacy = re.compile(
    r'(?s)(getByName\("release"\)\s*\{[^}]*?)isMinifyEnabled\s*=\s*true'
)
if opt.search(text):
    text = opt.sub(r'\1enable = false // r8-off marker', text)
    print("Disabled AGP release optimization (r8-off marker).")
elif legacy.search(text):
    text = legacy.sub(r'\1isMinifyEnabled = false // r8-off marker', text)
    print("Disabled R8 minification for release buildType (debug parity).")
else:
    raise SystemExit("Release buildType has no optimization/minify flag to disable")
path.write_text(text)
PY
fi

# Chaquopy opens native libs (libpython.zip.so) by file path at runtime, so
# they must be extracted at install (legacy packaging), matching
# android:extractNativeLibs="true" in the manifest. Without this, release
# builds keep .so uncompressed in-APK and YoutubeDL.init fails with ENOENT.
if ! grep -q 'useLegacyPackaging' "$GRADLE"; then
  python3 - "$GRADLE" <<'PY'
import sys
from pathlib import Path
path = Path(sys.argv[1])
text = path.read_text()
block = '''    packaging {
        // youtubedl-android/Chaquopy need on-disk native libs (libpython.zip.so)
        jniLibs {
            useLegacyPackaging = true
        }
    }
'''
needle = "\n    buildTypes {"
idx = text.find(needle)
if idx < 0:
    raise SystemExit("Could not find buildTypes block")
text = text[:idx] + "\n" + block + text[idx:]
path.write_text(text)
print("Enabled legacy native-lib packaging (extract .so at install)")
PY
fi

if [[ ! -f "$PROGUARD_OVERLAY" ]]; then
  echo "Missing overlay: $PROGUARD_OVERLAY" >&2
  exit 1
fi

# youtubedl-android unpacks libpython.zip.so / libffmpeg.zip.so from the installed
# native library dir; modern AGP leaves .so files inside the APK
# (extractNativeLibs=false) and YoutubeDL.init fails. Use legacy packaging.
if ! grep -q 'useLegacyPackaging' "$GRADLE"; then
  python3 - "$GRADLE" <<'PY'
import re, sys
from pathlib import Path
path = Path(sys.argv[1])
text = path.read_text()
block = '''    packaging {
        // youtubedl-android needs extracted native libs (libpython.zip.so etc.)
        jniLibs.useLegacyPackaging = true
    }
'''
new, n = re.subn(r'(?m)^(android \{)\n', lambda m: m.group(1) + "\n" + block, text, count=1)
if n == 0:
    raise SystemExit("Could not find android block for useLegacyPackaging")
path.write_text(new)
print("Enabled jniLibs.useLegacyPackaging (extractNativeLibs) for youtubedl-android")
PY
fi

if [[ -f "$PROGUARD" ]] && grep -q 'androidx.room.RoomDatabase' "$PROGUARD"; then
  echo "ProGuard YtDlp/WorkManager keep rules already present."
else
  {
    if [[ -f "$PROGUARD" ]]; then
      cat "$PROGUARD"
      printf '\n\n'
    fi
    cat "$PROGUARD_OVERLAY"
    printf '\n'
  } > "$PROGUARD.tmp"
  mv "$PROGUARD.tmp" "$PROGUARD"
  echo "Wrote ProGuard keep rules to $PROGUARD"
fi

# Projects patched before these rules existed: keep the libraries
# youtubedl-android drives reflectively (R8 broke release-build init).
if ! grep -q 'org.apache.commons.compress' "$PROGUARD"; then
  cat >> "$PROGUARD" <<'PG'

-keep class org.apache.commons.compress.** { *; }
-keep class org.apache.commons.io.** { *; }
-keep class com.fasterxml.jackson.** { *; }
-keepattributes Signature,*Annotation*,InnerClasses,EnclosingMethod
-dontwarn org.apache.commons.compress.**
-dontwarn org.apache.commons.io.**
-dontwarn com.fasterxml.jackson.**
PG
  echo "Added youtubedl-android library ProGuard keeps."
fi

# WorkManager 2.9.x + Room: keep no-arg constructors R8 otherwise strips.
if ! grep -q 'androidx.room.RoomDatabase' "$PROGUARD"; then
  cat >> "$PROGUARD" <<'PG'

-keep class * extends androidx.room.RoomDatabase { <init>(); }
-keep class * extends androidx.work.InputMerger { <init>(); }
-keep class androidx.work.** { *; }
PG
  echo "Added WorkManager/Room ProGuard constructor keeps."
fi

# Projects patched before the cookie login browser existed: add its keeps.
if ! grep -q 'CookieBrowserPlugin' "$PROGUARD"; then
  printf '\n-keep class com.archhive.app.CookieBrowserPlugin { *; }\n-keep class com.archhive.app.CookieBrowserPlugin$OpenArgs { *; }\n' >> "$PROGUARD"
  echo "Added CookieBrowserPlugin ProGuard keeps."
fi

MAIN_ACTIVITY="$PLUGIN_DEST_DIR/MainActivity.kt"
if [[ -f "$MAIN_ACTIVITY" ]] && ! grep -q 'DownloadNotificationBridge' "$MAIN_ACTIVITY"; then
  python3 - "$MAIN_ACTIVITY" <<'PY'
from pathlib import Path
import sys
path = Path(sys.argv[1])
text = path.read_text()
if "import android.content.Intent" not in text:
    text = text.replace("package com.archhive.app", "package com.archhive.app\nimport android.content.Intent", 1)
if "ShareIntentPlugin.setPendingFromIntent(intent)" in text:
    text = text.replace(
        "ShareIntentPlugin.setPendingFromIntent(intent)",
        "ShareIntentPlugin.setPendingFromIntent(intent)\n    DownloadNotificationBridge.setPendingFromIntent(intent)",
    )
elif "DownloadNotificationBridge.setPendingFromIntent(intent)" not in text:
    old = "    super.onCreate(savedInstanceState)"
    new = "    super.onCreate(savedInstanceState)\n    DownloadNotificationBridge.setPendingFromIntent(intent)"
    if old in text:
        text = text.replace(old, new, 1)
    if "fun onNewIntent" not in text:
        idx = text.rfind("}")
        if idx > 0:
            block = """
  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    DownloadNotificationBridge.setPendingFromIntent(intent)
  }
"""
            text = text[:idx] + block + "\n}\n"
path.write_text(text)
print("Patched MainActivity.kt with download-notification forwarding.")
PY
fi

# Independent of the notification patch: already-patched trees still need the
# API 24-28 storage-permission result forwarded to YtDlpPlugin.
if [[ -f "$MAIN_ACTIVITY" ]] && ! grep -q 'handleStoragePermissionResult' "$MAIN_ACTIVITY"; then
  python3 - "$MAIN_ACTIVITY" <<'PY'
from pathlib import Path
import sys
path = Path(sys.argv[1])
text = path.read_text()
idx = text.rfind("}")
if idx < 0:
    raise SystemExit(f"Could not find class closing brace in {path}")
block = """
  override fun onRequestPermissionsResult(
    requestCode: Int,
    permissions: Array<String>,
    grantResults: IntArray,
  ) {
    super.onRequestPermissionsResult(requestCode, permissions, grantResults)
    YtDlpPlugin.handleStoragePermissionResult(requestCode, permissions, grantResults)
  }
"""
path.write_text(text[:idx] + block + "\n}\n")
print("Patched MainActivity.kt with storage-permission forwarding.")
PY
elif [[ -f "$MAIN_ACTIVITY" ]]; then
  echo "MainActivity.kt storage-permission forwarding already present."
fi

echo "Android YtDlp overlay patch complete (youtubedl-android $YOUTUBE_DL_ANDROID_VERSION)."

STALE_BINARIES="$GEN_ANDROID/app/src/main/assets/binaries"
if [[ -d "$STALE_BINARIES" ]]; then
  rm -rf "$STALE_BINARIES"
  echo "Removed stale assets/binaries (Linux ffmpeg sidecars)."
fi
