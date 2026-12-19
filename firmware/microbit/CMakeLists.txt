cmake_minimum_required(VERSION 3.22)
project(running-light C)

set(CMAKE_C_STANDARD 11)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

add_executable(running-light src/startup.c src/main.c)
set_target_properties(running-light PROPERTIES SUFFIX .elf)

set(cpu -mcpu=cortex-m0 -mthumb)
target_compile_options(running-light PRIVATE ${cpu} -Og -g3 -Wall -Wextra -ffunction-sections -fdata-sections)
target_link_options(running-light PRIVATE
    ${cpu} -nostartfiles --specs=nosys.specs -Wl,--gc-sections
    -T${CMAKE_SOURCE_DIR}/nrf51822.ld)
set_target_properties(running-light PROPERTIES LINK_DEPENDS ${CMAKE_SOURCE_DIR}/nrf51822.ld)
