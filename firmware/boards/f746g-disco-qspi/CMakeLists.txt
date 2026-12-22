cmake_minimum_required(VERSION 3.22)
project(f746g-disco-qspi C)

set(CMAKE_C_STANDARD 11)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)
option(EXTERNAL "Put code and data into the flash memory beside the chip" ON)

set(common ${CMAKE_CURRENT_SOURCE_DIR}/../common)
add_executable(f746g-disco-qspi src/main.c ${common}/startup.c)
set_target_properties(f746g-disco-qspi PROPERTIES
    SUFFIX .elf LINK_DEPENDS ${CMAKE_CURRENT_SOURCE_DIR}/memory.ld)
target_compile_definitions(f746g-disco-qspi PRIVATE
    TIMER_IRQ=28u EXTERNAL=$<BOOL:${EXTERNAL}>)
target_compile_options(f746g-disco-qspi PRIVATE
    -mcpu=cortex-m7 -mthumb -Og -g3 -Wall -Wextra -ffunction-sections -fdata-sections)
target_link_options(f746g-disco-qspi PRIVATE
    -mcpu=cortex-m7 -mthumb -nostartfiles --specs=nosys.specs -Wl,--gc-sections
    -T${CMAKE_CURRENT_SOURCE_DIR}/memory.ld)
