# Patches generated Android project with the ArcHive share target.
# ArcHive appears in the Android share sheet for text/plain (single + multiple)
# and as an ACTION_VIEW handler for http/https URLs and video files.
# MainActivity forwards those intents to ShareIntentPlugin, and the
# webview pulls the pending text via get_pending_share.
# Run after `tauri android init` / android:regen (gen/android is gitignored).
# Idempotent: safe to re-run via apply-android-patches.ps1.
param(
    [string]$GenAndroid = (Join-Path $PSScriptRoot "..\src-tauri\gen\android"),
    [string]$Overlays = (Join-Path $PSScriptRoot "..\src-tauri\android-overlays")
)

$ErrorActionPreference = "Stop"

$gen = $GenAndroid
$overlayDir = $Overlays
$manifestPath = Join-Path $gen "app\src\main\AndroidManifest.xml"
$mainActivityPath = Join-Path $gen "app\src\main\java\com\archhive\app\MainActivity.kt"
$pluginSrc = Join-Path $overlayDir "ShareIntentPlugin.kt"
$pluginDestDir = Join-Path $gen "app\src\main\java\com\archhive\app"
$pluginDest = Join-Path $pluginDestDir "ShareIntentPlugin.kt"

if (-not (Test-Path (Join-Path $gen "app\build.gradle.kts"))) {
    Write-Warning "Android project not found at $gen. Run: bun run tauri android init"
    exit 1
}

if (-not (Test-Path $pluginSrc)) {
    throw "Missing overlay: $pluginSrc"
}

New-Item -ItemType Directory -Force -Path $pluginDestDir | Out-Null
Copy-Item -Path $pluginSrc -Destination $pluginDest -Force
Write-Host "Installed ShareIntentPlugin.kt"

# 1. Manifest: SEND + SEND_MULTIPLE intent filters inside .MainActivity.
if (-not (Test-Path $manifestPath)) {
    throw "Missing manifest: $manifestPath"
}
$manifest = Get-Content $manifestPath -Raw
if ($manifest -notmatch 'android\.intent\.action\.SEND') {
    $shareFilters = @'
            <intent-filter android:label="Add to ArcHive">
                <action android:name="android.intent.action.SEND" />
                <category android:name="android.intent.category.DEFAULT" />
                <data android:mimeType="text/plain" />
            </intent-filter>
            <intent-filter android:label="Add to ArcHive">
                <action android:name="android.intent.action.SEND_MULTIPLE" />
                <category android:name="android.intent.category.DEFAULT" />
                <data android:mimeType="text/plain" />
            </intent-filter>
'@
    # Insert after the LAUNCHER intent-filter closing tag (first occurrence).
    $anchor = '</intent-filter>'
    $idx = $manifest.IndexOf($anchor)
    if ($idx -lt 0) {
        throw "Could not find intent-filter anchor in $manifestPath"
    }
    $manifest = $manifest.Substring(0, $idx + $anchor.Length) + "`r`n" + $shareFilters + $manifest.Substring($idx + $anchor.Length)
    Set-Content -Path $manifestPath -Value $manifest -NoNewline
    Write-Host "Patched AndroidManifest with share-target intent filters."
} else {
    Write-Host "Android share-target intent filters already present."
}

# 1b. Manifest: ACTION_VIEW for http/https links and video files (R35).
# Separate from the SEND guard so trees that already have the share sheet still
# pick up VIEW on the next patch run.
$manifest = Get-Content $manifestPath -Raw
if ($manifest -notmatch 'android\.intent\.action\.VIEW') {
    $viewFilters = @'
            <intent-filter android:label="Add to ArcHive">
                <action android:name="android.intent.action.VIEW" />
                <category android:name="android.intent.category.DEFAULT" />
                <category android:name="android.intent.category.BROWSABLE" />
                <data android:scheme="http" />
                <data android:scheme="https" />
            </intent-filter>
            <intent-filter android:label="Add to ArcHive">
                <action android:name="android.intent.action.VIEW" />
                <category android:name="android.intent.category.DEFAULT" />
                <data android:scheme="content" />
                <data android:scheme="file" />
                <data android:mimeType="video/*" />
            </intent-filter>
'@
    $anchor = '</intent-filter>'
    $idx = $manifest.LastIndexOf($anchor)
    if ($idx -lt 0) {
        throw "Could not find intent-filter anchor in $manifestPath"
    }
    $manifest = $manifest.Substring(0, $idx + $anchor.Length) + "`r`n" + $viewFilters + $manifest.Substring($idx + $anchor.Length)
    Set-Content -Path $manifestPath -Value $manifest -NoNewline
    Write-Host "Patched AndroidManifest with ACTION_VIEW intent filters."
} else {
    Write-Host "Android ACTION_VIEW intent filters already present."
}

# 2. MainActivity: forward intents to ShareIntentPlugin (cold start + warm share).
# yt-dlp patch may already have added onNewIntent for the download notification.
# Merge into that method — a second override does not compile.
if (-not (Test-Path $mainActivityPath)) {
    throw "Missing MainActivity: $mainActivityPath"
}
$activity = Get-Content $mainActivityPath -Raw
$activityChanged = $false

if ($activity -notmatch 'import android\.content\.Intent') {
    $activity = $activity -replace '(package com\.archhive\.app\s*)', "`$1`r`nimport android.content.Intent`r`n"
    $activityChanged = $true
}

if ($activity -notmatch 'ShareIntentPlugin\.setPendingFromIntent') {
    $oldCreate = '    super.onCreate(savedInstanceState)'
    $newCreate = "    super.onCreate(savedInstanceState)`r`n    ShareIntentPlugin.attach(this)`r`n    ShareIntentPlugin.setPendingFromIntent(intent)"
    if ($activity -match [regex]::Escape($oldCreate)) {
        $activity = $activity -replace [regex]::Escape($oldCreate), $newCreate
        $activityChanged = $true
    }
}

$onNewIntentCount = ([regex]::Matches($activity, 'fun onNewIntent')).Count
if ($onNewIntentCount -eq 0) {
    $lastBrace = $activity.LastIndexOf('}')
    if ($lastBrace -gt 0) {
        $newIntentBlock = @'

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    ShareIntentPlugin.attach(this)
    ShareIntentPlugin.setPendingFromIntent(intent)
    DownloadNotificationBridge.setPendingFromIntent(intent)
  }
'@
        $activity = $activity.Substring(0, $lastBrace) + $newIntentBlock + "`r`n}`r`n"
        $activityChanged = $true
    }
} elseif ($activity -notmatch 'override fun onNewIntent[\s\S]*ShareIntentPlugin\.setPendingFromIntent') {
    $activity = $activity -replace '(override fun onNewIntent\(intent: Intent\) \{\s*super\.onNewIntent\(intent\)\s*setIntent\(intent\))', "`$1`r`n    ShareIntentPlugin.attach(this)`r`n    ShareIntentPlugin.setPendingFromIntent(intent)"
    $activityChanged = $true
}

if ($activity -notmatch 'DownloadNotificationBridge') {
    $activity = $activity -replace 'ShareIntentPlugin\.setPendingFromIntent\(intent\)', "ShareIntentPlugin.setPendingFromIntent(intent)`r`n    DownloadNotificationBridge.setPendingFromIntent(intent)"
    $activityChanged = $true
}

if ($activity -notmatch 'ShareIntentPlugin\.attach') {
    $activity = $activity -replace 'ShareIntentPlugin\.setPendingFromIntent\(intent\)', "ShareIntentPlugin.attach(this)`r`n    ShareIntentPlugin.setPendingFromIntent(intent)"
    $activityChanged = $true
}

# Repair trees that already grew a second onNewIntent or a duplicated bridge call.
$dupBridge = [regex]::Replace(
    $activity,
    '(DownloadNotificationBridge\.setPendingFromIntent\(intent\)[ \t]*\r?\n[ \t]*)+DownloadNotificationBridge\.setPendingFromIntent\(intent\)',
    "DownloadNotificationBridge.setPendingFromIntent(intent)"
)
if ($dupBridge -ne $activity) {
    $activity = $dupBridge
    $activityChanged = $true
}
if (([regex]::Matches($activity, 'fun onNewIntent')).Count -gt 1) {
    $activity = [regex]::Replace($activity, '(?s)\r?\n[ \t]*override fun onNewIntent\(intent: Intent\) \{.*?\r?\n[ \t]*\}', '')
    $lastBrace = $activity.LastIndexOf('}')
    $merged = @'

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    ShareIntentPlugin.attach(this)
    ShareIntentPlugin.setPendingFromIntent(intent)
    DownloadNotificationBridge.setPendingFromIntent(intent)
  }
'@
    $activity = $activity.Substring(0, $lastBrace) + $merged + "`r`n}`r`n"
    $activityChanged = $true
}

if ($activityChanged) {
    Set-Content -Path $mainActivityPath -Value $activity -NoNewline
    Write-Host "Patched MainActivity.kt with share-intent forwarding."
} else {
    Write-Host "MainActivity.kt share-intent forwarding already present."
}

Write-Host "Android share-target patch complete."
