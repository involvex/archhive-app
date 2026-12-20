if(NOT DEFINED ANDROID_ABI)
  set(ANDROID_ABI x86)
endif()
include("${CMAKE_CURRENT_LIST_DIR}/../android.toolchain.cmake")
