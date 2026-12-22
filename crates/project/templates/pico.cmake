cmake_minimum_required(VERSION 3.24)

# The SDK would take Release, which is hard to follow in the debugger.
if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Debug)
endif()

# Set PICO_SDK_PATH to build outside of Blinkwright.
include($ENV{PICO_SDK_PATH}/external/pico_sdk_import.cmake)
project(@NAME@ C CXX ASM)
set(CMAKE_C_STANDARD 11)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)
pico_sdk_init()

add_executable(@NAME@ src/main.c)
target_link_libraries(@NAME@ pico_stdlib)

# Messages of printf go to the USB port. The board can then also be written
# without its button BOOTSEL.
pico_enable_stdio_usb(@NAME@ 1)
pico_enable_stdio_uart(@NAME@ 0)

# Makes the UF2, HEX and BIN files.
pico_add_extra_outputs(@NAME@)
