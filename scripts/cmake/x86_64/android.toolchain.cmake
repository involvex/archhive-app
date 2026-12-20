if(NOT DEFINED ANDROID_ABI)
  set(ANDROID_ABI x86_64)
endif()
include("${CMAKE_CURRENT_LIST_DIR}/../android.toolchain.cmake")
