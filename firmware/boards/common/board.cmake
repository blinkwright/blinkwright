# Builds the program for one board.
set(CMAKE_C_STANDARD 11)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)
set(common ${CMAKE_CURRENT_LIST_DIR})

# START is where the flash begins, and irq the number of the timer interrupt.
# After RAM can follow where it begins.
function(board name core family irq START FLASH RAM)
    configure_file(${common}/memory.ld.in ${CMAKE_BINARY_DIR}/memory.ld)
    if(ARGN)
        file(READ ${CMAKE_BINARY_DIR}/memory.ld script)
        string(REPLACE "0x20000000" "${ARGN}" script "${script}")
        file(WRITE ${CMAKE_BINARY_DIR}/memory.ld "${script}")
    endif()
    add_executable(${name}
        ${common}/startup.c ${common}/board_${family}.c ${common}/main.c
        ${common}/../../demo/src/rtt.c)
    target_include_directories(${name} PRIVATE ${common}/../../demo/src)
    set_target_properties(${name} PROPERTIES
        SUFFIX .elf LINK_DEPENDS ${CMAKE_BINARY_DIR}/memory.ld)
    target_compile_definitions(${name} PRIVATE TIMER_IRQ=${irq}u BOARD_${family}
        RTT_SIZE=256u)
    target_compile_options(${name} PRIVATE
        -mcpu=${core} -mthumb -Og -g3 -Wall -Wextra -ffunction-sections -fdata-sections)
    target_link_options(${name} PRIVATE
        -mcpu=${core} -mthumb -nostartfiles --specs=nosys.specs -Wl,--gc-sections
        -T${CMAKE_BINARY_DIR}/memory.ld)
endfunction()
