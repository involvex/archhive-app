# Preflight checks for a patched src-tauri/gen/android tree.
# Exits 0 when ready to build; 1 when gen/android is missing or overlays are incomplete.

param(
    [string]$GenAndroid = (Join-Path $PSScriptRoot "..\src-tauri\gen\android"),
    [switch]$Strict
)

$ErrorActionPreference = "Stop"

$root = Resolve-Path (Join-Path $PSScriptRoot "..")
$gen = if ([System.IO.Path]::IsPathRooted($GenAndroid)) {
    $GenAndroid
} else {
    Join-Path $root $GenAndroid
}

$failures = [System.Collections.Generic.List[string]]::new()
$warnings = [System.Collections.Generic.List[string]]::new()

function Add-Fail([string]$msg) { [void]$failures.Add($msg) }
function Add-Warn([string]$msg) { [void]$warnings.Add($msg) }

Write-Host "Validating Android build tree: $gen"

if (-not (Test-Path $gen)) {
    Write-Host "SKIP: gen/android not found. Run: bun run android:regen"
    if ($Strict) {
        exit 1
    }
    exit 0
}

$plugin = Join-Path $gen "app\src\main\java\com\archhive\app\YtDlpPlugin.kt"
$sharePlugin = Join-Path $gen "app\src\main\java\com\archhive\app\ShareIntentPlugin.kt"
$cookiePlugin = Join-Path $gen "app\src\main\java\com\archhive\app\CookieHarvestPlugin.kt"
$termuxPlugin = Join-Path $gen "app\src\main\java\com\archhive\app\TermuxBridgePlugin.kt"
$mainActivity = Join-Path $gen "app\src\main\java\com\archhive\app\MainActivity.kt"
$fgService = Join-Path $gen "app\src\main\java\com\archhive\app\DownloadForegroundService.kt"
$notifBridge = Join-Path $gen "app\src\main\java\com\archhive\app\DownloadNotificationBridge.kt"
$lanShareService = Join-Path $gen "app\src\main\java\com\archhive\app\LanShareForegroundService.kt"
$resumeWorker = Join-Path $gen "app\src\main\java\com\archhive\app\PendingResumeWorker.kt"
$cookieBrowser = Join-Path $gen "app\src\main\java\com\archhive\app\CookieBrowserPlugin.kt"
$mediaScanPlugin = Join-Path $gen "app\src\main\java\com\archhive\app\MediaScanPlugin.kt"
$screenshotPlugin = Join-Path $gen "app\src\main\java\com\archhive\app\ScreenshotGuardPlugin.kt"
$gradle = Join-Path $gen "app\build.gradle.kts"
$proguard = Join-Path $gen "app\proguard-rules.pro"
$manifest = Join-Path $gen "app\src\main\AndroidManifest.xml"
$binAssets = Join-Path $gen "app\src\main\assets\binaries"

if (-not (Test-Path $plugin)) {
    Add-Fail "Missing YtDlpPlugin.kt (run scripts/apply-android-patches.ps1)"
} else {
    $pluginText = Get-Content $plugin -Raw
    if ($pluginText -notmatch 'saveToGallery') {
        Add-Fail "YtDlpPlugin.kt missing saveToGallery (R34 MediaStore export)"
    }
    if ($pluginText -notmatch 'requestPermissions' -or $pluginText -notmatch 'handleStoragePermissionResult') {
        Add-Fail "YtDlpPlugin.kt missing API 24-28 storage permission request (run scripts/apply-android-patches.ps1)"
    }
}
if (-not (Test-Path $sharePlugin)) {
    Add-Fail "Missing ShareIntentPlugin.kt (run scripts/apply-android-patches.ps1)"
}
if (-not (Test-Path $cookiePlugin)) {
    Add-Fail "Missing CookieHarvestPlugin.kt (run scripts/apply-android-patches.ps1)"
}
if (-not (Test-Path $termuxPlugin)) {
    Add-Fail "Missing TermuxBridgePlugin.kt (run scripts/apply-android-patches.ps1)"
}
if ((Test-Path $mainActivity) -and ((Get-Content $mainActivity -Raw) -notmatch 'ShareIntentPlugin')) {
    Add-Fail "MainActivity.kt missing share-intent forwarding (run scripts/apply-android-patches.ps1)"
}
if ((Test-Path $mainActivity) -and ((Get-Content $mainActivity -Raw) -notmatch 'ShareIntentPlugin\.attach')) {
    Add-Fail "MainActivity.kt missing ShareIntentPlugin.attach (run scripts/apply-android-patches.ps1)"
}
if (Test-Path $mainActivity) {
    $onNewCount = ([regex]::Matches((Get-Content $mainActivity -Raw), 'fun onNewIntent')).Count
    if ($onNewCount -ne 1) {
        Add-Fail "MainActivity.kt must declare exactly one onNewIntent (found $onNewCount)"
    }
}
if ((Test-Path $sharePlugin) -and ((Get-Content $sharePlugin -Raw) -notmatch 'ACTION_VIEW')) {
    Add-Fail "ShareIntentPlugin.kt missing ACTION_VIEW handling (run scripts/apply-android-patches.ps1)"
}
if ((Test-Path $mainActivity) -and ((Get-Content $mainActivity -Raw) -notmatch 'DownloadNotificationBridge')) {
    Add-Fail "MainActivity.kt missing download-notification forwarding (run scripts/apply-android-patches.ps1)"
}
if (-not (Test-Path $fgService)) {
    Add-Fail "Missing DownloadForegroundService.kt"
} else {
    $fgText = Get-Content $fgService -Raw
    if ($fgText -notmatch 'SERVICE_ACTION_PAUSE') {
        Add-Fail "DownloadForegroundService.kt missing Pause notification action"
    }
    if ($fgText -notmatch 'SERVICE_ACTION_CANCEL') {
        Add-Fail "DownloadForegroundService.kt missing Cancel notification action"
    }
    if ($fgText -notmatch 'EXTRA_OPEN_DOWNLOADS') {
        Add-Fail "DownloadForegroundService.kt missing Downloads tap extra"
    }
}
if (-not (Test-Path $notifBridge)) {
    Add-Fail "Missing DownloadNotificationBridge.kt (run scripts/apply-android-patches.ps1)"
}
if (-not (Test-Path $lanShareService)) {
    Add-Fail "Missing LanShareForegroundService.kt"
}
if (-not (Test-Path $resumeWorker)) {
    Add-Fail "Missing PendingResumeWorker.kt"
}
if (-not (Test-Path $cookieBrowser)) {
    Add-Fail "Missing CookieBrowserPlugin.kt (run scripts/apply-android-patches.ps1)"
}
if (-not (Test-Path $mediaScanPlugin)) {
    Add-Fail "Missing MediaScanPlugin.kt (run scripts/apply-android-patches.ps1)"
}
if (-not (Test-Path $screenshotPlugin)) {
    Add-Fail "Missing ScreenshotGuardPlugin.kt (run scripts/apply-android-patches.ps1)"
} else {
    $sg = Get-Content $screenshotPlugin -Raw
    if ($sg -notmatch 'FLAG_SECURE') {
        Add-Fail "ScreenshotGuardPlugin.kt missing FLAG_SECURE"
    }
}
if ((Test-Path $mainActivity) -and ((Get-Content $mainActivity -Raw) -notmatch 'ScreenshotGuardPlugin')) {
    Add-Fail "MainActivity.kt missing screenshot-guard restore (run scripts/apply-android-patches.ps1)"
}
if ((Test-Path $mainActivity) -and ((Get-Content $mainActivity -Raw) -notmatch 'handleStoragePermissionResult')) {
    Add-Fail "MainActivity.kt missing storage-permission forwarding (run scripts/apply-android-patches.ps1)"
}
if ((Test-Path $manifest) -and ((Get-Content $manifest -Raw) -notmatch 'USE_BIOMETRIC')) {
    Add-Fail "AndroidManifest.xml missing USE_BIOMETRIC (run scripts/apply-android-patches.ps1)"
}
$buildTask = Get-ChildItem -Path (Join-Path $gen "buildSrc\src\main\java") -Filter "BuildTask.kt" -Recurse -File -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $buildTask -or ((Get-Content $buildTask.FullName -Raw) -notmatch 'configureAndroidBuildEnv')) {
    Add-Fail "buildSrc BuildTask.kt missing NDK/CMake env patch (run scripts/apply-android-patches.ps1)"
}

if (-not (Test-Path $gradle)) {
    Add-Fail "Missing app/build.gradle.kts"
} else {
    $gradleText = Get-Content $gradle -Raw
    if ($gradleText -notmatch 'youtubedl-android:library') {
        Add-Fail "build.gradle.kts missing youtubedl-android:library dependency"
    }
    if ($gradleText -notmatch 'youtubedl-android:ffmpeg') {
        Add-Fail "build.gradle.kts missing youtubedl-android:ffmpeg dependency"
    }
    if ($gradleText -notmatch 'work-runtime-ktx') {
        Add-Warn "build.gradle.kts missing work-runtime-ktx (PendingResumeWorker)"
    }
    if ($gradleText -notmatch 'useLegacyPackaging\s*=\s*true') {
        Add-Fail "build.gradle.kts missing jniLibs.useLegacyPackaging = true (youtubedl-android cannot init without extracted native libs)"
    }
    if ($gradleText -match 'manifestPlaceholders\["usesCleartextTraffic"\]\s*=\s*"false"') {
        Add-Fail "build.gradle.kts still sets usesCleartextTraffic=false (release WebView cannot reach the 127.0.0.1 media server)"
    }
    # Release R8 / AGP optimization must be off (or explicitly marked) — WorkManager
    # 2.9.x otherwise crashes at boot (WorkDatabase.canonicalName).
    if ($gradleText -notmatch 'r8-off marker') {
        if ($gradleText -match '(?s)getByName\("release"\)\s*\{[^}]*?optimization\s*\{[^}]*?enable\s*=\s*true') {
            Add-Fail "release optimization { enable = true } without r8-off marker (run patch-android-ytdlp.ps1)"
        } elseif ($gradleText -match '(?s)getByName\("release"\)\s*\{[^}]*?isMinifyEnabled\s*=\s*true') {
            Add-Fail "release isMinifyEnabled = true without r8-off marker (run patch-android-ytdlp.ps1)"
        } else {
            Add-Warn "build.gradle.kts missing r8-off marker on release buildType"
        }
    }
}

if (-not (Test-Path $proguard)) {
    Add-Warn "Missing proguard-rules.pro"
} else {
    $pg = Get-Content $proguard -Raw
    if ($pg -notmatch 'YtDlpPlugin|com\.archhive\.app\.\*\*') {
        Add-Fail "proguard-rules.pro missing YtDlpPlugin keep rules"
    }
    if ($pg -notmatch 'androidx\.room\.RoomDatabase') {
        Add-Fail "proguard-rules.pro missing WorkManager/Room constructor keeps (boot crash)"
    }
}

if (-not (Test-Path $manifest)) {
    Add-Fail "Missing AndroidManifest.xml"
} else {
    $mf = Get-Content $manifest -Raw
    if ($mf -notmatch 'android\.permission\.INTERNET') {
        Add-Fail "AndroidManifest missing INTERNET permission"
    }
    if ($mf -notmatch 'WRITE_EXTERNAL_STORAGE') {
        Add-Warn "AndroidManifest may be missing WRITE_EXTERNAL_STORAGE (API 24-28 Save to Movies)"
    }
    if ($mf -notmatch 'android\.intent\.action\.SEND') {
        Add-Fail "AndroidManifest missing share-target SEND intent-filter"
    }
    if ($mf -notmatch 'android\.intent\.action\.VIEW') {
        Add-Fail "AndroidManifest missing ACTION_VIEW intent-filter"
    }
    if ($mf -notmatch 'CookieLoginActivity') {
        Add-Fail "AndroidManifest missing CookieLoginActivity (cookie harvest)"
    }
    if ($mf -notmatch 'com\.involvex\.termux_app\.permission\.RUN_COMMAND') {
        Add-Fail "AndroidManifest missing Termux RUN_COMMAND permission"
    }
    if ($mf -notmatch 'supportsPictureInPicture') {
        Add-Warn "AndroidManifest may be missing PiP support (patch-android-lan)"
    }
    if ($mf -notmatch 'CHANGE_WIFI_MULTICAST_STATE') {
        Add-Warn "AndroidManifest may be missing mDNS CHANGE_WIFI_MULTICAST_STATE"
    }
    if ($mf -notmatch 'DownloadForegroundService') {
        Add-Fail "AndroidManifest missing DownloadForegroundService"
    }
    if ($mf -notmatch 'LanShareForegroundService') {
        Add-Fail "AndroidManifest missing LanShareForegroundService"
    }
    if ($mf -notmatch 'FOREGROUND_SERVICE_DATA_SYNC') {
        Add-Warn "AndroidManifest may be missing FOREGROUND_SERVICE_DATA_SYNC"
    }
}

if (Test-Path $binAssets) {
    $stale = Get-ChildItem -Path $binAssets -File -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -match 'yt-dlp|gallery-dl|ffmpeg' }
    if ($stale) {
        Add-Fail ("Stale desktop sidecars under assets/binaries: " + ($stale.Name -join ", "))
    }
}

foreach ($w in $warnings) {
    Write-Host "WARN: $w"
}

if ($failures.Count -gt 0) {
    foreach ($f in $failures) {
        Write-Host "FAIL: $f"
    }
    Write-Host "Validation failed ($($failures.Count) error(s)). Fix with: .\scripts\apply-android-patches.ps1"
    exit 1
}

Write-Host "OK: Android build overlays look complete."
exit 0
