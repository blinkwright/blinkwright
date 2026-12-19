cmake_minimum_required(VERSION 3.22)
project(motor-control C)

set(CMAKE_C_STANDARD 11)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

add_executable(motor-control src/startup.c src/board.c src/rtt.c src/motor.c src/main.c)
set_target_properties(motor-control PROPERTIES SUFFIX .elf)

set(cpu -mcpu=cortex-m4 -mthumb -mfpu=fpv4-sp-d16 -mfloat-abi=hard)
target_compile_options(motor-control PRIVATE ${cpu} -Og -g3 -Wall -Wextra -ffunction-sections -fdata-sections)
target_link_options(motor-control PRIVATE
    ${cpu} -nostartfiles --specs=nosys.specs -Wl,--gc-sections
    -T${CMAKE_SOURCE_DIR}/stm32f407.ld)
set_target_properties(motor-control PROPERTIES LINK_DEPENDS ${CMAKE_SOURCE_DIR}/stm32f407.ld)
