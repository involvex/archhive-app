# Set up NDK toolchain environment variables for cross-compilation.
#
# The Tauri CLI does not set CC/AR env vars for the Android NDK Clang on
# Windows, so cc-rs (used by aws-lc / rustls) cannot find the compiler
# or archiver and cargo exits with code 101 / -1.
#
# NDK r26+ (including 30.x) also rejects unversioned triples like
# --target=aarch64-linux-android. We point CC at the API-level wrappers
# (minSdk 24 from tauri.android.conf.json) and force matching CFLAGS so
# the last --target wins if cc-rs still injects the bare triple.
#
# Source this script from the same PowerShell session that runs
# `tauri android build` / `android:dev` — do NOT invoke with `pwsh -File`
# as a child process (env vars won't propagate to the parent).
#
# Also disables sccache for this process: ~/.cargo/config.toml sets
# rustc-wrapper=sccache globally, and cc-rs then wraps C compiles as
# `sccache clang.exe`, which fails on Android NDK with
# "cannot find binary path".

# Limit parallel codegen jobs for Android builds (rustc OOM guard).
# A debug aarch64 build of this graph (aws-lc, reqwest, tauri, sqlite,
# image, all with debuginfo) needs roughly 1-2 GB per rustc job, while
# the machine typically has only a few GB free (IDE + emulator + browser).
# Default cargo parallelism (one job per logical CPU) OOMs the compiler.
# Respect an explicit CARGO_BUILD_JOBS if the user set one.
if (-not $env:CARGO_BUILD_JOBS) {
    $jobs = 4
    try {
        $os = Get-CimInstance Win32_OperatingSystem -ErrorAction Stop
        $freeGB = $os.FreePhysicalMemory / 1MB
        $byMem = [Math]::Floor($freeGB / 2)
        $byCpu = [int]$env:NUMBER_OF_PROCESSORS
        if (-not $byCpu) { $byCpu = 8 }
        $jobs = [Math]::Max(2, [Math]::Min([Math]::Min($byMem, $byCpu), 8))
        Write-Host "CARGO_BUILD_JOBS=$jobs (free RAM $([Math]::Round($freeGB, 1)) GB; override by setting CARGO_BUILD_JOBS)"
    } catch {
        Write-Host "CARGO_BUILD_JOBS=$jobs (could not query memory; override by setting CARGO_BUILD_JOBS)"
    }
    $env:CARGO_BUILD_JOBS = "$jobs"
}

# Disable sccache for Android native builds (empty string disables config wrapper).
if (-not $env:ARCHHIVE_KEEP_SCCACHE_ANDROID) {
    $env:RUSTC_WRAPPER = ""
    $env:CARGO_BUILD_RUSTC_WRAPPER = ""
    Write-Host "Android build: sccache disabled (set ARCHHIVE_KEEP_SCCACHE_ANDROID=1 to keep it)"
}

# API level must match bundle.android.minSdkVersion (tauri.android.conf.json).
$apiLevel = $env:ANDROID_API_LEVEL
if (-not $apiLevel) { $apiLevel = $env:ANDROID_PLATFORM }
if (-not $apiLevel) {
    $confPath = Join-Path $PSScriptRoot "..\src-tauri\tauri.android.conf.json"
    if (Test-Path $confPath) {
        try {
            $conf = Get-Content $confPath -Raw | ConvertFrom-Json
            $apiLevel = [string]$conf.bundle.android.minSdkVersion
        } catch {
            $apiLevel = $null
        }
    }
}
if (-not $apiLevel) { $apiLevel = "24" }

# Detect NDK root path.
$ndkPath = $env:ANDROID_NDK_HOME
if (-not $ndkPath) { $ndkPath = $env:ANDROID_NDK_ROOT }
if (-not $ndkPath) {
    $sdkRoot = $env:ANDROID_SDK_ROOT
    if (-not $sdkRoot) { $sdkRoot = $env:ANDROID_HOME }
    if ($sdkRoot) {
        $ndkDir = Join-Path $sdkRoot "ndk"
        if (Test-Path $ndkDir) {
            $latest = Get-ChildItem $ndkDir -Directory | Sort-Object Name -Descending | Select-Object -First 1
            $ndkPath = Join-Path $ndkDir $latest.Name
        }
    }
}

function Set-AndroidTargetToolchain {
    param(
        [Parameter(Mandatory = $true)][string]$Triple,
        [Parameter(Mandatory = $true)][string]$NdkBin,
        [Parameter(Mandatory = $true)][string]$ApiLevel,
        [Parameter(Mandatory = $true)][string]$Ar
    )

    $clangCmd = Join-Path $NdkBin "$Triple$ApiLevel-clang.cmd"
    $clangxxCmd = Join-Path $NdkBin "$Triple$ApiLevel-clang++.cmd"
    $clangExe = Join-Path $NdkBin "clang.exe"

    # Prefer the API-level .cmd wrapper (injects --target=$Triple$ApiLevel).
    $cc = if (Test-Path $clangCmd) { $clangCmd } else { $clangExe }
    $cxx = if (Test-Path $clangxxCmd) { $clangxxCmd } else { $cc }
    $targetFlag = "--target=$Triple$ApiLevel"

    Set-Item -Path "Env:CC_$Triple" -Value $cc
    Set-Item -Path "Env:CXX_$Triple" -Value $cxx
    Set-Item -Path "Env:AR_$Triple" -Value $Ar
    # Underscore form used by some build scripts / cmake crates.
    $under = $Triple.Replace("-", "_")
    Set-Item -Path "Env:CC_$under" -Value $cc
    Set-Item -Path "Env:CXX_$under" -Value $cxx
    Set-Item -Path "Env:AR_$under" -Value $Ar
    Set-Item -Path "Env:CFLAGS_$Triple" -Value $targetFlag
    Set-Item -Path "Env:CFLAGS_$under" -Value $targetFlag
    Set-Item -Path "Env:CXXFLAGS_$Triple" -Value $targetFlag
    Set-Item -Path "Env:CXXFLAGS_$under" -Value $targetFlag

    $linkerKey = "CARGO_TARGET_$($under.ToUpper())_LINKER"
    Set-Item -Path "Env:$linkerKey" -Value $cc

    [System.Environment]::SetEnvironmentVariable("CC_$Triple", $cc, "Process")
    [System.Environment]::SetEnvironmentVariable("AR_$Triple", $Ar, "Process")
    [System.Environment]::SetEnvironmentVariable("CFLAGS_$Triple", $targetFlag, "Process")
}

if ($ndkPath -and (Test-Path $ndkPath)) {
    $ndkBin = Join-Path $ndkPath "toolchains\llvm\prebuilt\windows-x86_64\bin"
    $ar = Join-Path $ndkBin "llvm-ar.exe"
    $clangProbe = Join-Path $ndkBin "clang.exe"
    if ((Test-Path $clangProbe) -and (Test-Path $ar)) {
        $env:ANDROID_NDK_HOME = $ndkPath
        $env:ANDROID_NDK_ROOT = $ndkPath
        $env:ANDROID_API_LEVEL = "$apiLevel"

        foreach ($triple in @(
                "aarch64-linux-android",
                "armv7-linux-androideabi",
                "i686-linux-android",
                "x86_64-linux-android"
            )) {
            Set-AndroidTargetToolchain -Triple $triple -NdkBin $ndkBin -ApiLevel $apiLevel -Ar $ar
        }

        if ($env:PATH -notlike "*$ndkBin*") {
            $env:PATH = "$ndkBin;$env:PATH"
        }

        # wreq/btls-sys (Chaturbate mmcdn impersonation): its BoringSSL CMake
        # configure needs the Android system name forced (msys2 cmake detects
        # a MinGW host and links the compiler test with mingw flags), and its
        # bindgen step needs the API-versioned clang triple (NDK 30 headers
        # reject the bare aarch64-linux-android triple). The wrapper toolchain
        # includes the NDK toolchain then forces CMAKE_SYSTEM_NAME=Android.
        $wrapperToolchain = Join-Path $PSScriptRoot "cmake\android.toolchain.cmake"
        if (Test-Path $wrapperToolchain) {
            $env:CMAKE_TOOLCHAIN_FILE_aarch64_linux_android = $wrapperToolchain
            $env:BINDGEN_EXTRA_CLANG_ARGS_AARCH64_LINUX_ANDROID = "--target=aarch64-linux-android$apiLevel"
            Write-Host "  btls/wreq: CMAKE_TOOLCHAIN_FILE_aarch64_linux_android=$wrapperToolchain"
            Write-Host "  btls/wreq: BINDGEN_EXTRA_CLANG_ARGS_AARCH64_LINUX_ANDROID=$env:BINDGEN_EXTRA_CLANG_ARGS_AARCH64_LINUX_ANDROID"
        }

        Write-Host "NDK toolchain configured:"
        Write-Host "  NDK=$ndkPath"
        Write-Host "  API=$apiLevel"
        Write-Host "  CC=${env:CC_aarch64-linux-android}"
        Write-Host "  AR=$ar"
        Write-Host "  CFLAGS=${env:CFLAGS_aarch64-linux-android}"
    } else {
        Write-Warning "NDK Clang/LLVM-AR not found at $ndkBin — Android native compilation may fail"
    }
} else {
    Write-Warning "NDK path could not be resolved (set ANDROID_NDK_HOME or ANDROID_NDK_ROOT) — Android native compilation may fail"
}
