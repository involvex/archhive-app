# Patches generated Android project's buildSrc/BuildTask.kt so Gradle builds
# (including Android Studio and `./gradlew :app:rustBuild*Debug`) configure the
# Android NDK/CMake/bindgen toolchain without requiring setup-ndk-env.ps1 first,
# and do not retry bun.exe/bun.cmd/bun.bat when bun already ran and exited != 0.
#
# Run after `tauri android init` / android:regen (gen/android is gitignored).
# Idempotent: safe to re-run via apply-android-patches.ps1.
param(
    [string]$GenAndroid = (Join-Path $PSScriptRoot "..\src-tauri\gen\android"),
    [string]$Overlays = (Join-Path $PSScriptRoot "..\src-tauri\android-overlays")
)

$ErrorActionPreference = "Stop"

$src = Join-Path $Overlays "BuildTask.kt"
if (-not (Test-Path $src)) {
    throw "Missing overlay: $src"
}

$buildSrcJava = Join-Path $GenAndroid "buildSrc\src\main\java"
if (-not (Test-Path $buildSrcJava)) {
    Write-Warning "Android buildSrc not found at $buildSrcJava. Run: bun run tauri android init"
    exit 1
}

$targets = Get-ChildItem -Path $buildSrcJava -Filter "BuildTask.kt" -Recurse -File -ErrorAction SilentlyContinue
if (-not $targets) {
    $defaultDest = Join-Path $buildSrcJava "com\archhive\app\kotlin\BuildTask.kt"
    New-Item -ItemType Directory -Force -Path (Split-Path $defaultDest) | Out-Null
    Copy-Item -Path $src -Destination $defaultDest -Force
    Write-Host "Installed BuildTask.kt -> $defaultDest"
} else {
    foreach ($t in $targets) {
        Copy-Item -Path $src -Destination $t.FullName -Force
        Write-Host "Patched BuildTask.kt -> $($t.FullName)"
    }
}
