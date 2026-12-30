# Patches generated Android project with the screenshot / recents guard (R51).
#
#   - ScreenshotGuardPlugin.kt : FLAG_SECURE toggle, persisted for cold start
#   - MainActivity.onCreate    : re-applies the last stored flag before the webview loads
#
# FLAG_SECURE is off unless App Lock or Private Mode asked for it. Run after
# `tauri android init` / android:regen (gen/android is gitignored).
# Idempotent: safe to re-run via apply-android-patches.ps1.
param(
    [string]$GenAndroid = (Join-Path $PSScriptRoot "..\src-tauri\gen\android"),
    [string]$Overlays = (Join-Path $PSScriptRoot "..\src-tauri\android-overlays")
)

$ErrorActionPreference = "Stop"

$gen = $GenAndroid
$overlayDir = $Overlays
$mainActivityPath = Join-Path $gen "app\src\main\java\com\archhive\app\MainActivity.kt"
$pluginSrc = Join-Path $overlayDir "ScreenshotGuardPlugin.kt"
$pluginDestDir = Join-Path $gen "app\src\main\java\com\archhive\app"
$pluginDest = Join-Path $pluginDestDir "ScreenshotGuardPlugin.kt"

if (-not (Test-Path (Join-Path $gen "app\build.gradle.kts"))) {
    Write-Warning "Android project not found at $gen. Run: bun run tauri android init"
    exit 1
}

if (-not (Test-Path $pluginSrc)) {
    throw "Missing overlay: $pluginSrc"
}

New-Item -ItemType Directory -Force -Path $pluginDestDir | Out-Null
Copy-Item -Path $pluginSrc -Destination $pluginDest -Force
Write-Host "Installed ScreenshotGuardPlugin.kt"

if (-not (Test-Path $mainActivityPath)) {
    throw "Missing MainActivity: $mainActivityPath"
}

$activity = Get-Content $mainActivityPath -Raw
if ($activity -notmatch 'ScreenshotGuardPlugin\.applyStored') {
    $oldCreate = '    super.onCreate(savedInstanceState)'
    $newCreate = "    super.onCreate(savedInstanceState)`r`n    ScreenshotGuardPlugin.applyStored(this)"
    if ($activity -notmatch [regex]::Escape($oldCreate)) {
        throw "Could not find super.onCreate anchor in $mainActivityPath"
    }
    $activity = $activity -replace [regex]::Escape($oldCreate), $newCreate
    Set-Content -Path $mainActivityPath -Value $activity -NoNewline
    Write-Host "Patched MainActivity.kt with screenshot-guard restore."
} else {
    Write-Host "MainActivity.kt screenshot-guard restore already present."
}

Write-Host "Android screenshot-guard patch complete."
