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

# Detect SDK + NDK roots. SDK cmake (with bundled ninja) is preferred even when
# ANDROID_NDK_HOME is already set — otherwise PATH cmake without ninja is used
# and BoringSSL/btls-sys falls back to the Visual Studio generator.
$sdkRoot = $env:ANDROID_SDK_ROOT
if (-not $sdkRoot) { $sdkRoot = $env:ANDROID_HOME }
$ndkPath = $env:ANDROID_NDK_HOME
if (-not $ndkPath) { $ndkPath = $env:ANDROID_NDK_ROOT }
if (-not $ndkPath) {
    if ($sdkRoot) {
        $ndkDir = Join-Path $sdkRoot "ndk"
        if (Test-Path $ndkDir) {
            $latest = Get-ChildItem $ndkDir -Directory | Sort-Object Name -Descending | Select-Object -First 1
            $ndkPath = Join-Path $ndkDir $latest.Name
        }
    }
}

function Resolve-SdkCmakeDir {
    param([string]$SdkRoot)

    if ($SdkRoot) {
        $sdkCmakeDir = Join-Path $SdkRoot "cmake"
        if (Test-Path $sdkCmakeDir) {
            $found = Get-ChildItem $sdkCmakeDir -Directory | Sort-Object Name -Descending |
                ForEach-Object { $_.FullName } |
                Where-Object { Test-Path (Join-Path $_ "bin\cmake.exe") } |
                Select-Object -First 1
            if ($found) { return $found }
        }
    }

    return $null
}

function Resolve-NonMsysCmake {
    param([string]$SdkRoot)

    $sdkCmakeDir = Resolve-SdkCmakeDir -SdkRoot $SdkRoot
    if ($sdkCmakeDir) {
        return (Join-Path $sdkCmakeDir "bin\cmake.exe")
    }

    $candidates = Get-Command cmake -All -ErrorAction SilentlyContinue |
        Where-Object { $_.Source -and $_.Source -notmatch '[\\/]msys64[\\/]' }
    if ($candidates) {
        return ($candidates | Select-Object -First 1 -ExpandProperty Source)
    }

    return $null
}

function Set-CmakeGeneratorNinja {
    param(
        [Parameter(Mandatory = $true)][string]$CmakeExe,
        [Parameter(Mandatory = $true)][string[]]$Triples
    )

    # cmake-rs (used by btls-sys/BoringSSL and aws-lc-sys) picks the Visual
    # Studio generator on Windows unless a generator is set explicitly. The VS
    # generator cannot drive an Android cross-compile: it fails with
    # "Failed to run MSBuild command ... to get the value of VCTargetsPath"
    # and the build dies with a non-HLS/"generator" configure error.
    # Force Ninja and point it at the SDK's bundled ninja.exe.
    $cmakeDir = Split-Path $CmakeExe -Parent
    $ninjaExe = Join-Path $cmakeDir "ninja.exe"
    if (-not (Test-Path $ninjaExe)) {
        Write-Warning "ninja.exe not found next to cmake.exe ($cmakeDir) - Android CMake builds may fail"
        return
    }

    $env:CMAKE_GENERATOR = "Ninja"
    $env:CMAKE_MAKE_PROGRAM = $ninjaExe

    # cmake-rs checks the target-specific variants before the global value:
    # CMAKE_GENERATOR_<target>, CMAKE_GENERATOR_<target_with_underscores>,
    # CMAKE_TARGET_GENERATOR, then CMAKE_GENERATOR.
    foreach ($triple in $Triples) {
        $under = $triple.Replace("-", "_")
        foreach ($name in @("CMAKE_GENERATOR_$triple", "CMAKE_GENERATOR_$under")) {
            Set-Item -Path "Env:$name" -Value "Ninja"
            [System.Environment]::SetEnvironmentVariable($name, "Ninja", "Process")
        }
        foreach ($name in @("CMAKE_MAKE_PROGRAM_$triple", "CMAKE_MAKE_PROGRAM_$under")) {
            Set-Item -Path "Env:$name" -Value $ninjaExe
            [System.Environment]::SetEnvironmentVariable($name, $ninjaExe, "Process")
        }
    }

    # CMake's Ninja generator resolves `ninja` from PATH when
    # CMAKE_MAKE_PROGRAM isn't honoured from the environment.
    if ($cmakeDir -and ($env:PATH -notlike "*$cmakeDir*")) {
        $env:PATH = "$cmakeDir;$env:PATH"
    }

    Write-Host "CMake generator: Ninja ($ninjaExe)"
}

function Get-CargoTargetDir {
    if ($env:CARGO_TARGET_DIR) { return $env:CARGO_TARGET_DIR }

    $cfg = Join-Path $env:USERPROFILE ".cargo\config.toml"
    if (Test-Path $cfg) {
        $inBuild = $false
        foreach ($line in (Get-Content $cfg -ErrorAction SilentlyContinue)) {
            $t = "$line".Trim()
            if ($t -eq "[build]") { $inBuild = $true; continue }
            if ($t.StartsWith("[")) { $inBuild = $false; continue }
            if ($inBuild -and $t -match '^target-dir\s*=\s*"([^"]+)"') { return $Matches[1] }
        }
    }

    return $null
}

function Clear-StaleCMakeGeneratorCaches {
    param([Parameter(Mandatory = $true)][string[]]$Triples)

    # CMake refuses to reconfigure a build directory that was generated with a
    # different generator: "Does not match the generator used previously:
    # Visual Studio 17 2022". A build tree that failed with the old VS
    # generator therefore keeps a stale cache that blocks the Ninja build.
    # Drop only the CMake build dir of the CMake-driven TLS crates; the
    # generated sources stay untouched.
    $targetDir = Get-CargoTargetDir
    if (-not $targetDir) { return }

    foreach ($triple in $Triples) {
        $tripleRoot = Join-Path $targetDir $triple
        if (-not (Test-Path $tripleRoot)) { continue }

        foreach ($profile in @("debug", "release")) {
            $profileRoot = Join-Path $tripleRoot $profile
            if (-not (Test-Path $profileRoot)) { continue }

            foreach ($crate in @("btls-sys", "aws-lc-sys")) {
                $crateRoot = Join-Path (Join-Path $profileRoot "build") $crate
                if (-not (Test-Path $crateRoot)) { continue }

                Get-ChildItem $crateRoot -Directory -ErrorAction SilentlyContinue | ForEach-Object {
                    $cache = Join-Path $_.FullName "out\build\CMakeCache.txt"
                    if (-not (Test-Path $cache)) { return }

                    $generator = $null
                    foreach ($line in (Get-Content $cache -ErrorAction SilentlyContinue)) {
                        if ("$line" -match '^CMAKE_GENERATOR:INTERNAL=(.+)$') {
                            $generator = $Matches[1].Trim()
                            break
                        }
                    }

                    if ($generator -and $generator -ne "Ninja") {
                        $stale = Join-Path $_.FullName "out\build"
                        Write-Host "Removing stale CMake cache (generator '$generator'): $stale"
                        Remove-Item $stale -Recurse -Force -ErrorAction SilentlyContinue
                    }
                }
            }
        }
    }
}

function Set-AndroidTargetToolchain {
    param(
        [Parameter(Mandatory = $true)][string]$Triple,
        [Parameter(Mandatory = $true)][string]$ClangTriple,
        [Parameter(Mandatory = $true)][string]$NdkBin,
        [Parameter(Mandatory = $true)][string]$ApiLevel,
        [Parameter(Mandatory = $true)][string]$Ar,
        [string]$WrapperToolchain,
        [string]$CmakeExe
    )

    $clangCmd = Join-Path $NdkBin "$ClangTriple$ApiLevel-clang.cmd"
    $clangxxCmd = Join-Path $NdkBin "$ClangTriple$ApiLevel-clang++.cmd"
    $clangExe = Join-Path $NdkBin "clang.exe"

    # Prefer the API-level .cmd wrapper (injects --target=$ClangTriple$ApiLevel).
    $cc = if (Test-Path $clangCmd) { $clangCmd } else { $clangExe }
    $cxx = if (Test-Path $clangxxCmd) { $clangxxCmd } else { $cc }
    $targetFlag = "--target=$ClangTriple$ApiLevel"
    $under = $Triple.Replace("-", "_")
    $upper = $under.ToUpper()

    $vars = [ordered]@{
        "CC_$Triple"                       = $cc
        "CXX_$Triple"                      = $cxx
        "AR_$Triple"                       = $Ar
        "CC_$under"                        = $cc
        "CXX_$under"                       = $cxx
        "AR_$under"                        = $Ar
        "CFLAGS_$Triple"                   = $targetFlag
        "CFLAGS_$under"                    = $targetFlag
        "CXXFLAGS_$Triple"                 = $targetFlag
        "CXXFLAGS_$under"                  = $targetFlag
        "CARGO_TARGET_${upper}_LINKER"     = $cc
        "BINDGEN_EXTRA_CLANG_ARGS_$upper"  = $targetFlag
    }
    if ($WrapperToolchain -and (Test-Path $WrapperToolchain)) {
        $vars["CMAKE_TOOLCHAIN_FILE_$under"] = $WrapperToolchain
    }
    if ($CmakeExe) {
        $vars["CMAKE_$under"] = $CmakeExe
    }

    foreach ($entry in $vars.GetEnumerator()) {
        Set-Item -Path "Env:$($entry.Key)" -Value $entry.Value
        [System.Environment]::SetEnvironmentVariable($entry.Key, $entry.Value, "Process")
    }
}

if ($ndkPath -and (Test-Path $ndkPath)) {
    $ndkBin = Join-Path $ndkPath "toolchains\llvm\prebuilt\windows-x86_64\bin"
    $ar = Join-Path $ndkBin "llvm-ar.exe"
    $clangProbe = Join-Path $ndkBin "clang.exe"
    if ((Test-Path $clangProbe) -and (Test-Path $ar)) {
        $env:ANDROID_NDK_HOME = $ndkPath
        $env:ANDROID_NDK_ROOT = $ndkPath
        $env:ANDROID_API_LEVEL = "$apiLevel"
        $cmakeExe = Resolve-NonMsysCmake -SdkRoot $sdkRoot

        $targets = @(
            @{ Triple = "aarch64-linux-android";   ClangTriple = "aarch64-linux-android";    Toolchain = (Join-Path $PSScriptRoot "cmake\android.toolchain.cmake") },
            @{ Triple = "armv7-linux-androideabi"; ClangTriple = "armv7a-linux-androideabi"; Toolchain = (Join-Path $PSScriptRoot "cmake\armeabi-v7a\android.toolchain.cmake") },
            @{ Triple = "i686-linux-android";      ClangTriple = "i686-linux-android";       Toolchain = (Join-Path $PSScriptRoot "cmake\x86\android.toolchain.cmake") },
            @{ Triple = "x86_64-linux-android";    ClangTriple = "x86_64-linux-android";     Toolchain = (Join-Path $PSScriptRoot "cmake\x86_64\android.toolchain.cmake") }
        )

        foreach ($entry in $targets) {
            Set-AndroidTargetToolchain -Triple $entry.Triple -ClangTriple $entry.ClangTriple -NdkBin $ndkBin -ApiLevel $apiLevel -Ar $ar -WrapperToolchain $entry.Toolchain -CmakeExe $cmakeExe
        }

        # Force the Ninja generator for CMake-based crates (BoringSSL/btls-sys).
        if ($cmakeExe) {
            $triples = @($targets | ForEach-Object { $_.Triple })
            Set-CmakeGeneratorNinja -CmakeExe $cmakeExe -Triples $triples
            Clear-StaleCMakeGeneratorCaches -Triples $triples
        }

        if ($env:PATH -notlike "*$ndkBin*") {
            $env:PATH = "$ndkBin;$env:PATH"
        }

        Write-Host "NDK toolchain configured:"
        Write-Host "  NDK=$ndkPath"
        Write-Host "  API=$apiLevel"
        if ($cmakeExe) { Write-Host "  CMAKE=$cmakeExe" }
        Write-Host "  CC=${env:CC_aarch64-linux-android}"
        Write-Host "  AR=$ar"
        Write-Host "  CFLAGS=${env:CFLAGS_aarch64-linux-android}"
    } else {
        Write-Warning "NDK Clang/LLVM-AR not found at $ndkBin — Android native compilation may fail"
    }
} else {
    Write-Warning "NDK path could not be resolved (set ANDROID_NDK_HOME or ANDROID_NDK_ROOT) — Android native compilation may fail"
}
