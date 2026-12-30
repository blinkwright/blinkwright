cmake_minimum_required(VERSION 3.24)

# The SDK would take Release, which is hard to follow in the debugger.
if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Debug)
endif()

include($ENV{PICO_SDK_PATH}/external/pico_sdk_import.cmake)
project(pico C CXX ASM)
set(CMAKE_C_STANDARD 11)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)
pico_sdk_init()

# The SDK has the startup code, the memory layout and the clocks.
add_executable(pico
  ../common/board_rp2040.c ../common/main.c ../../demo/src/rtt.c)
target_include_directories(pico PRIVATE ../../demo/src)
target_link_libraries(pico pico_stdlib pico_multicore hardware_pwm)
pico_add_extra_outputs(pico)
