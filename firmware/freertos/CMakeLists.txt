cmake_minimum_required(VERSION 3.22)
project(tasks C)

set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

include(FetchContent)
FetchContent_Declare(kernel
    GIT_REPOSITORY https://github.com/FreeRTOS/FreeRTOS-Kernel.git
    GIT_TAG V11.2.0
    GIT_SHALLOW TRUE
    # Its own CMake files want another structure. Only the sources are used.
    SOURCE_SUBDIR none)
FetchContent_MakeAvailable(kernel)
set(port ${kernel_SOURCE_DIR}/portable/GCC/ARM_CM4F)

add_executable(tasks src/startup.c src/main.c
    ${kernel_SOURCE_DIR}/tasks.c ${kernel_SOURCE_DIR}/queue.c ${kernel_SOURCE_DIR}/list.c
    ${kernel_SOURCE_DIR}/timers.c ${kernel_SOURCE_DIR}/portable/MemMang/heap_4.c ${port}/port.c)
set_target_properties(tasks PROPERTIES
    SUFFIX .elf LINK_DEPENDS ${CMAKE_SOURCE_DIR}/stm32f407.ld)
target_include_directories(tasks PRIVATE src ${kernel_SOURCE_DIR}/include ${port})

set(cpu -mcpu=cortex-m4 -mthumb -mfpu=fpv4-sp-d16 -mfloat-abi=hard)
target_compile_options(tasks PRIVATE ${cpu} -Og -g3 -ffunction-sections -fdata-sections)
target_link_options(tasks PRIVATE
    ${cpu} -nostartfiles --specs=nosys.specs -Wl,--gc-sections
    -T${CMAKE_SOURCE_DIR}/stm32f407.ld)
