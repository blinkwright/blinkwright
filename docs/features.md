<!-- Written by `cargo xtask features` from features.toml. Do not edit. -->

# Features

**29 of 136 done**, 71 in preview. The order of work is in the [roadmap](roadmap.md).

| | Meaning |
| --- | --- |
| ● Done | Works. The link opens the test or the picture that shows it |
| ◐ Preview | Can be tried, but was not tested on real hardware |
| ○ Planned | Not there yet |

## Files and workspace

7 of 13 done

| Function | Status | Step |
| --- | --- | --- |
| Open any folder, with a list of recent ones | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| File tree: create, rename, delete to the trash | [● Done](../apps/gui/src/files.rs) | Editor |
| Open a file or run a command from one box | [● Done](../apps/gui/src/palette.rs) | Editor |
| Search in the whole project | [● Done](../apps/gui/src/search.rs) | Editor |
| Notice files changed by other programs | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Ask before unsaved text is lost | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Remember open tabs and breakpoints | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Recover unsaved text after a crash | ◐ Preview | Editor |
| Replace in the whole project | ○ Planned | Editor |
| Two files side by side | ○ Planned | Editor |
| Application menu on Windows and Linux | ○ Planned | Editor |
| Built-in terminal | ○ Planned | Build and projects |
| Git: changed lines, compare, commit | ○ Planned | Build and projects |

## Code editing

15 of 20 done

| Function | Status | Step |
| --- | --- | --- |
| Colours for C, C++ and CMake | [● Done](../docs/images/edit.png) | Editor |
| Completion while typing<br><sub>clangd, with the headers of the Arm compiler</sub> | [● Done](../crates/language/tests/clangd.rs) | Editor |
| Errors and warnings while typing | [● Done](../crates/language/tests/clangd.rs) | Editor |
| Documentation when the pointer rests on a name | [● Done](../crates/language/tests/clangd.rs) | Editor |
| Go to definition, go back | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Switch between header and source | [● Done](../crates/language/tests/clangd.rs) | Editor |
| Format a file, also when saving<br><sub>In the style of the project's .clang-format file</sub> | [● Done](../crates/language/tests/clangd.rs) | Editor |
| Keep the indentation style of each file | [● Done](../apps/gui/src/files.rs) | Editor |
| Settings in one window, applied at once | [● Done](../crates/settings/src/lib.rs) | Editor |
| Guide for the first start: tools, chip, probe, build | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Settings of the project: chip, probe, interface, speed, build | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Download clangd for macOS, Windows and Linux<br><sub>Official package, checked before use</sub> | [● Done](../crates/tools/src/install.rs) | Editor |
| Find all uses of a name | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Rename a symbol in all files | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| List the functions and types of a file | [● Done](../apps/gui/src/assistant.rs) | Editor |
| Apply the corrections that clangd proposes | ○ Planned | Editor |
| Comment, move and duplicate lines | ○ Planned | Editor |
| Fold functions and blocks | ○ Planned | Editor |
| Colours for assembly and linker scripts | ○ Planned | Build and projects |
| Explain a peripheral register in the code, from SVD | ○ Planned | Live inspection |

## Probes and targets

2 of 10 done

| Function | Status | Step |
| --- | --- | --- |
| Find connected probes<br><sub>Waits for a test with real probes</sub> | ◐ Preview | Run control |
| Identify an STM32 without reset or halt<br><sub>Waits for a test with real probes</sub> | ◐ Preview | Run control |
| J-Link: full control<br><sub>SEGGER's library. Waits for a test with real probes</sub> | ◐ Preview | Run control |
| ST-LINK/V2, V2-1, V3: full control<br><sub>Our own driver. Waits for a test with real probes</sub> | ◐ Preview | Run control |
| Attach to a running program without reset<br><sub>Waits for a test with real probes</sub> | ◐ Preview | Run control |
| Window, command line and assistants share one session | [● Done](../apps/cli/tests/debugging.rs) | Run control |
| Debug on an emulated chip, without a board<br><sub>QEMU, for STM32F4</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Run control |
| Share an ST-LINK with other ST programs<br><sub>ST-LINK server protocol</sub> | ○ Planned | More hardware |
| Several cores in one session | ○ Planned | More hardware |
| RISC-V | ○ Planned | More hardware |

## Nordic, ESP32 and Zephyr

2 of 16 done

| Function | Status | Step |
| --- | --- | --- |
| Nordic nRF5x: identify and program<br><sub>The nRF51 works on the emulated chip. nRF51 and nRF52 through any probe, nRF53 and nRF54 through J-Link. Tested on an nRF52832 with J-Link</sub> | ◐ Preview | Nordic, ESP32 and Zephyr |
| Nordic nRF5x: full debugging<br><sub>The nRF51 works on the emulated chip. Tested on an nRF52832 with J-Link. Both cores of the nRF5340 need several cores in one session</sub> | ◐ Preview | Nordic, ESP32 and Zephyr |
| Nordic nRF5x: unlock a protected chip<br><sub>Erases the whole chip. Always ask first</sub> | ○ Planned | Nordic, ESP32 and Zephyr |
| Nordic nRF5x: program a SoftDevice or a bootloader together with the program<br><sub>`extra` in the project file. Waits for a test with real chips</sub> | ◐ Preview | Nordic, ESP32 and Zephyr |
| Nordic nRF5x: keep the radio alive at a breakpoint<br><sub>J-Link monitor mode</sub> | ○ Planned | Nordic, ESP32 and Zephyr |
| Zephyr: open, build and program projects<br><sub>Through `west`. Builds, programs and debugs on the emulated chip. The toolchain bundle of the nRF Connect SDK is not found by itself yet. Tested on an nRF52-DK</sub> | ◐ Preview | Nordic, ESP32 and Zephyr |
| Zephyr: choose the board from a list | [● Done](../crates/engine/src/build.rs) | Nordic, ESP32 and Zephyr |
| Zephyr: edit Kconfig and devicetree | ○ Planned | Nordic, ESP32 and Zephyr |
| Zephyr: threads with their stacks and state<br><sub>Emulated Cortex-M0, M3, M4 and M33. Tested on an nRF52-DK</sub> | ◐ Preview | Nordic, ESP32 and Zephyr |
| ESP32: program through USB or a serial port<br><sub>Through Espressif's own tools. Tested on an ESP32-C6</sub> | ◐ Preview | Nordic, ESP32 and Zephyr |
| ESP32: open and build ESP-IDF projects<br><sub>With the installed ESP-IDF. Tested on an ESP32-C6</sub> | ◐ Preview | Nordic, ESP32 and Zephyr |
| ESP32: serial monitor that explains a crash with source lines<br><sub>Tested on an ESP32-C6</sub> | ◐ Preview | Nordic, ESP32 and Zephyr |
| ESP32: change the configuration of ESP-IDF | ○ Planned | Nordic, ESP32 and Zephyr |
| Serial port of any board: read and write text | [● Done](../crates/engine/tests/session.rs) | Nordic, ESP32 and Zephyr |
| ESP32-C, H and P: debugging<br><sub>RISC-V, through the USB port of the chip. Tested on an ESP32-C6</sub> | ◐ Preview | Nordic, ESP32 and Zephyr |
| ESP32, S2 and S3: debugging<br><sub>Xtensa, through JTAG or the USB port of the S3. Works on the emulated ESP32 and ESP32-S3. Waits for a test with a real board</sub> | ◐ Preview | Nordic, ESP32 and Zephyr |

## Run control

0 of 11 done

| Function | Status | Step |
| --- | --- | --- |
| Breakpoints with a click beside the line<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Run control |
| List of breakpoints, to switch off or remove<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Run control |
| Run, halt, step over<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Run control |
| Step into, step out, run to cursor, step one instruction<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Run control |
| Reset, and reset then halt<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Run control |
| Call stack<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Run control |
| True state of each breakpoint and free hardware slots<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Run control |
| Conditions and hit counts<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Run control |
| Print a message without changing the source<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Run control |
| Stop when a variable changes, is read or written<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| Disassembly mixed with source<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |

## Live inspection

0 of 23 done

| Function | Status | Step |
| --- | --- | --- |
| Live Watch: variables while the program runs<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| Add any C expression, change a value while running<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| Open structures and arrays, choose the number format<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| Choose the rate, see the achieved one<br><sub>Shows the achieved rate. Works on the emulated chip</sub> | ◐ Preview | Live inspection |
| Plot variables over time<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| Record values to a file<br><sub>`blinkwright watch` writes CSV</sub> | ◐ Preview | Live inspection |
| Local variables of each function in the call stack<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| List and filter all static variables | ○ Planned | Live inspection |
| Core registers<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| Peripheral registers with their fields, from SVD<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| Change a field, mark what changed, search by name<br><sub>Names of registers cannot be searched yet</sub> | ◐ Preview | Live inspection |
| Own groups with the registers you use | ○ Planned | Live inspection |
| Warn before reading a register that changes when read<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| Memory view with changed bytes marked<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| Any address: RAM, flash, peripherals, external memory<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| Edit, fill and search memory<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| Save memory to a file, compare it with a file or the program<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| Memory shown as variables with names and types | ○ Planned | Live inspection |
| Stack content and highest use, with a limit<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| Explain a fault in words, with the line that caused it<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| Save the state of the board and open it later without hardware | ○ Planned | Live inspection |
| RTT terminal<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| Semihosting output | ○ Planned | Live inspection |

## Build and flash

2 of 29 done

| Function | Status | Step |
| --- | --- | --- |
| Build with CMake and Ninja, errors linked to the source<br><sub>The wanted build command can be set in the project</sub> | ◐ Preview | Build and projects |
| Cancel a build and prevent automatic programming<br><sub>Tested on macOS with GUI, CLI and MCP clients</sub> | ◐ Preview | Build and projects |
| Download the Arm GNU compiler, CMake and Ninja, with a fixed version | [● Done](../crates/tools/src/install.rs) | Build and projects |
| Download the LLVM compiler for Arm | ○ Planned | Build and projects |
| Program, verify and erase flash<br><sub>Writes and verifies ELF files. Waits for a test with real probes</sub> | ◐ Preview | Build and projects |
| External flash memories | ○ Planned | Build and projects |
| Option bytes and protection<br><sub>Always ask first</sub> | ○ Planned | Build and projects |
| Install missing build tools for a starter and recheck its SDK<br><sub>Versioned host packages in GUI, CLI and MCP. Zephyr and ESP-IDF use vendor guides.</sub> | ◐ Preview | Build and projects |
| Check local tools before creating a project<br><sub>Check Cube package versions, detect Zephyr and ESP-IDF versions and verify stable ESP-IDF targets offline.</sub> | ◐ Preview | Build and projects |
| Board-independent firmware starters<br><sub>Five exact STM32 layouts, local Nordic nRF52 suggestions for Zephyr and eleven ESP-IDF chip targets</sub> | ◐ Preview | Build and projects |
| Discover MCU names from local vendor catalogs and SDKs<br><sub>Local STM32CubeMX variants, packages, cores and memory totals, Nordic Zephyr variants, ESP-IDF headers, starter names and J-Link</sub> | ◐ Preview | Build and projects |
| Show target provenance, memory regions and separate build, flash and debug capabilities | ○ Planned | Build and projects |
| Edit linker memory regions with overlap and address checks<br><sub>Numeric GNU ld regions, undo, stale file checks, bank limits for five STM32 parts and linker usage reports. Section placement pending</sub> | ◐ Preview | Build and projects |
| Map sections, stack, heap and reserved ranges with a link map view | ○ Planned | Build and projects |
| Configure pre-build and post-build programs and arguments<br><sub>Local pre and post programs with literal arguments, timeout and cancellation. MCP reports activation only</sub> | ◐ Preview | Build and projects |
| Edit defines, include paths, optimization, warnings and build profiles<br><sub>Choose profile, optimization, defines and probe when generating STM32 firmware</sub> | ◐ Preview | Build and projects |
| Configure map files, size reports and HEX and BIN export<br><sub>New STM32 CMake projects emit ELF, BIN, HEX and map files</sub> | ◐ Preview | Build and projects |
| Show file type icons in the workspace and tabs | [● Done](../apps/gui/src/files.rs) | Build and projects |
| Browse binary files by offset, hex bytes and ASCII<br><sub>Read-only 256-byte pages in GUI, CLI and MCP. Search and comparison remain open</sub> | ◐ Preview | Build and projects |
| Inspect Intel HEX addresses, gaps, records and checksums<br><sub>Verified segments with gaps and sample bytes. Record navigation pending</sub> | ◐ Preview | Build and projects |
| Switch between Markdown source and rendered preview<br><sub>Passive text, headings, lists, tables and code. No network or active content</sub> | ◐ Preview | Build and projects |
| Open CubeMX and other project formats as text or in a registered tool<br><sub>Workspace command for CubeMX, IAR and Keil via OS associations. Manual application selection remains open</sub> | ◐ Preview | Build and projects |
| Run external static analysis with MISRA C and other safety rule profiles<br><sub>Opt-in GCC analyzer on STM32 starter main.c only. MISRA C and CERT profiles pending</sub> | ◐ Preview | Build and projects |
| New project from a chip or a board<br><sub>Welcome screen, searchable targets, compatible applications, destination validation and optional first build</sub> | ◐ Preview | Build and projects |
| STM32 HAL blink starters with pinned CubeF0 and CubeF4 packages<br><sub>Standalone builds and vector checks on F031K6, F401RE and F446RE templates. Physical runs pending.</sub> | ◐ Preview | Build and projects |
| Open STM32CubeMX projects that use CMake<br><sub>Inspect one .ioc file and confirm the chip before import. CubeMX launch and regeneration remain open</sub> | ◐ Preview | Build and projects |
| Flash and RAM use by region, file and symbol | ○ Planned | Build and projects |
| Stack use by call path, without running | ○ Planned | Trace and timing |
| Import STM32CubeIDE, Keil and IAR projects | ○ Planned | More hardware |

## Command line and assistants

1 of 6 done

| Function | Status | Step |
| --- | --- | --- |
| Commands with readable or JSON output | [● Done](../apps/cli/tests/debugging.rs) | Run control |
| Every debug function as a command<br><sub>Every debug function of the window. Waits for a test with real probes</sub> | ◐ Preview | Live inspection |
| MCP server for AI assistants<br><sub>Works on the emulated chip. Waits for a test with real probes</sub> | ◐ Preview | Automation |
| Permission levels: observe, control, modify, destroy<br><sub>Nothing can erase a whole chip yet, so the last level has no tools</sub> | ◐ Preview | Automation |
| Show which client halted or changed something | ○ Planned | Automation |
| Automated tests on real boards, with exit codes<br><sub>`blinkwright test-board`. Results are in docs/hardware.md</sub> | ◐ Preview | Automation |

## Trace and timing

0 of 8 done

| Function | Status | Step |
| --- | --- | --- |
| SWO: messages, interrupts and program counter<br><sub>Tested on an STM32F4 with J-Link and ST-LINK, and on an nRF52832 with J-Link</sub> | ◐ Preview | Trace and timing |
| Record each access to a variable<br><sub>Commonly up to four</sub> | ○ Planned | Trace and timing |
| One timeline for interrupts, tasks, variables and messages | ○ Planned | Trace and timing |
| Where the time goes, by function and interrupt<br><sub>Tested on an STM32F4 with J-Link and ST-LINK, and on an nRF52832 with J-Link</sub> | ◐ Preview | Trace and timing |
| FreeRTOS: tasks with their stacks and state<br><sub>Emulated Cortex-M3, M4 and M33, ESP32, ESP32-C3 and S3. Tested on an ESP32-C6</sub> | ◐ Preview | Trace and timing |
| Queues, semaphores and timers of an RTOS, and ThreadX | ○ Planned | Trace and timing |
| Power measurement<br><sub>STLINK-V3PWR first</sub> | ○ Planned | More hardware |
| Instruction trace and code coverage<br><sub>Needs a trace probe such as J-Trace</sub> | ○ Planned | More hardware |
