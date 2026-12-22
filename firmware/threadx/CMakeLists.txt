cmake_minimum_required(VERSION 3.22)
project(threads C ASM)

set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

include(FetchContent)
FetchContent_Declare(threadx
    GIT_REPOSITORY https://github.com/eclipse-threadx/threadx.git
    GIT_TAG v6.5.2.202603b_rel
    GIT_SHALLOW TRUE
    # Its own CMake files want another structure. Only the sources are used.
    SOURCE_SUBDIR none)
FetchContent_MakeAvailable(threadx)
set(port ${threadx_SOURCE_DIR}/ports/cortex_m4/gnu)
file(GLOB system ${threadx_SOURCE_DIR}/common/src/*.c)

add_executable(threads src/startup.c src/main.c ${system}
    ${port}/src/tx_thread_schedule.S ${port}/src/tx_thread_stack_build.S
    ${port}/src/tx_thread_system_return.S ${port}/src/tx_thread_context_save.S
    ${port}/src/tx_thread_context_restore.S ${port}/src/tx_thread_interrupt_control.S
    ${port}/src/tx_timer_interrupt.S)
set_target_properties(threads PROPERTIES
    SUFFIX .elf LINK_DEPENDS ${CMAKE_SOURCE_DIR}/stm32f407.ld)
target_include_directories(threads PRIVATE ${threadx_SOURCE_DIR}/common/inc ${port}/inc)

set(cpu -mcpu=cortex-m4 -mthumb -mfpu=fpv4-sp-d16 -mfloat-abi=hard)
target_compile_options(threads PRIVATE ${cpu} -Og -g3 -ffunction-sections -fdata-sections)
target_link_options(threads PRIVATE
    ${cpu} -nostartfiles --specs=nosys.specs -Wl,--gc-sections
    -T${CMAKE_SOURCE_DIR}/stm32f407.ld)
