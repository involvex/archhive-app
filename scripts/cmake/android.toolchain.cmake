# Wrapper around the NDK toolchain for btls-sys (wreq's BoringSSL).
#
# On this dev machine the default `cmake` resolves to msys2's build, whose
# platform detection runs before the NDK toolchain file takes effect: the
# BoringSSL configure then links its compiler test with mingw flags
# (-Wl,--major-image-version, -lkernel32) against the Android clang and
# fails. Forcing CMAKE_SYSTEM_NAME here (after including the real NDK
# toolchain) makes the test compile use Android rules.
#
# $ANDROID_NDK_HOME must be set (scripts/setup-ndk-env.ps1 does this);
# ANDROID_ABI defaults to arm64-v8a to match the aarch64 target.
if(NOT DEFINED ANDROID_ABI)
  set(ANDROID_ABI arm64-v8a)
endif()
if(NOT DEFINED ANDROID_PLATFORM)
  set(ANDROID_PLATFORM 24)
endif()

include("$ENV{ANDROID_NDK_HOME}/build/cmake/android.toolchain.cmake")

set(CMAKE_SYSTEM_NAME Android)
set(CMAKE_SYSTEM_VERSION ${ANDROID_PLATFORM})
