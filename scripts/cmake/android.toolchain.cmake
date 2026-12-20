# Wrapper around the NDK toolchain for btls-sys (wreq's BoringSSL).
#
# On this dev machine the default `cmake` resolves to msys2's build, whose
# platform detection runs before the NDK toolchain file takes effect: the
# BoringSSL configure then links its compiler test with mingw flags
# (-Wl,--major-image-version, -lkernel32) against the Android clang and
# fails. Forcing CMAKE_SYSTEM_NAME here (after including the real NDK
# toolchain) makes the test compile use Android rules.
#
# $ANDROID_NDK_HOME (or $NDK_HOME) must be set;
# ANDROID_ABI defaults to arm64-v8a to match the aarch64 target.
if(NOT DEFINED ANDROID_ABI)
  set(ANDROID_ABI arm64-v8a)
endif()
if(NOT DEFINED ANDROID_PLATFORM)
  if(DEFINED ENV{ANDROID_API_LEVEL} AND NOT "$ENV{ANDROID_API_LEVEL}" STREQUAL "")
    set(ANDROID_PLATFORM "$ENV{ANDROID_API_LEVEL}")
  else()
    set(ANDROID_PLATFORM 24)
  endif()
endif()

if(DEFINED ENV{ANDROID_NDK_HOME} AND NOT "$ENV{ANDROID_NDK_HOME}" STREQUAL "")
  set(_ARCHHIVE_NDK_HOME "$ENV{ANDROID_NDK_HOME}")
elseif(DEFINED ENV{NDK_HOME} AND NOT "$ENV{NDK_HOME}" STREQUAL "")
  set(_ARCHHIVE_NDK_HOME "$ENV{NDK_HOME}")
endif()

include("${_ARCHHIVE_NDK_HOME}/build/cmake/android.toolchain.cmake")

set(CMAKE_SYSTEM_NAME Android)
set(CMAKE_SYSTEM_VERSION ${ANDROID_PLATFORM})
