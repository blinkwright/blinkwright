cmake_minimum_required(VERSION 3.22)
project(@NAME@ C)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)
add_executable(firmware src/startup.c src/main.c)
set_target_properties(firmware PROPERTIES SUFFIX .elf LINK_DEPENDS "${CMAKE_CURRENT_SOURCE_DIR}/memory.ld")
target_compile_options(firmware PRIVATE -mcpu=@CORE@ -mthumb @OPTIMIZATION@ -g3 -Wall -Wextra -ffreestanding)
target_link_options(firmware PRIVATE -mcpu=@CORE@ -mthumb -nostartfiles --specs=nosys.specs "-T${CMAKE_CURRENT_SOURCE_DIR}/memory.ld")
option(BLINKWRIGHT_ANALYZE "Run GCC static analysis on application code" @ANALYZE@)
if(BLINKWRIGHT_ANALYZE)
  set_property(SOURCE src/main.c APPEND PROPERTY COMPILE_OPTIONS
    -fanalyzer -Wshadow -Wconversion -Wformat=2 -Wundef)
endif()
target_compile_definitions(firmware PRIVATE @DEFINES@)
target_link_options(firmware PRIVATE "-Wl,-Map=firmware.map,--print-memory-usage")
add_custom_command(TARGET firmware POST_BUILD
  COMMAND "${CMAKE_OBJCOPY}" -O ihex "$<TARGET_FILE:firmware>" firmware.hex
  COMMAND "${CMAKE_OBJCOPY}" -O binary "$<TARGET_FILE:firmware>" firmware.bin
  BYPRODUCTS firmware.hex firmware.bin
  VERBATIM)
