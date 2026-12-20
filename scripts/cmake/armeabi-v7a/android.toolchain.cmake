if(NOT DEFINED ANDROID_ABI)
  set(ANDROID_ABI armeabi-v7a)
endif()
include("${CMAKE_CURRENT_LIST_DIR}/../android.toolchain.cmake")
