<!-- Written by `cargo xtask features` from features.toml. Do not edit. -->

# Features

**223 of 234 done**, 5 in preview. The order of work is in the [roadmap](roadmap.md).

| | Meaning |
| --- | --- |
| ● Done | Works. The links open the test, the picture or the result on a real board that show it |
| ◐ Preview | Can be tried, but a test is missing. The note says which |
| ○ Planned | Not there yet |

## Files and workspace

18 of 18 done

| Function | Status | Step |
| --- | --- | --- |
| Open any folder, with a list of recent ones | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Several projects at once, each in a window of its own<br><sub>An nRF52-DK and a NUCLEO-C5A3ZG were debugged at the same time in two windows on macOS. On Windows and Linux two boards were tried only with Blinkwright started twice</sub> | [● Done](../apps/gui/src/windows_tests.rs) | Editor |
| Page of a project without open files, with its files in Edit and the ways to start in Debug | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Start page with the logo and the recent projects, also in File → Open Recent | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Open a folder by dropping it on the window or, on macOS, on the icon of the app | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| A folder from outside opens beside the open project, not in its place<br><sub>Tried with the icon of the app on macOS</sub> | [● Done](../apps/gui/src/windows_tests.rs) | Editor |
| File tree: create, rename, delete to the trash | [● Done](../apps/gui/src/files.rs) | Editor |
| Open a file or run a command from one box | [● Done](../apps/gui/src/palette.rs) | Editor |
| Search in the whole project | [● Done](../apps/gui/src/search.rs) | Editor |
| Notice files changed by other programs | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Ask before unsaved text is lost | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Move tabs, and close several at once from their menu | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Remember open tabs and breakpoints | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Recover unsaved text after a crash<br><sub>It is back in the editor, unsaved. If somebody changed the file since then, the copy waits in a folder</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Replace in the whole project | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Two files side by side | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Application menu on Windows and Linux<br><sub>Works on Windows 11, and on Ubuntu 24.04 in a virtual machine</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Built-in terminal<br><sub>Tested on macOS, on Windows with PowerShell and cmd, and on a Raspberry Pi. Programs do not get mouse clicks yet</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Build and projects |

## Version control

18 of 18 done

| Function | Status | Step |
| --- | --- | --- |
| Open any repository without running its programs<br><sub>Hooks, filters and helpers run only after the user trusts the repository on this computer</sub> | [● Done](../crates/git/tests/repositories.rs) | Version control |
| Branch in the title bar, changed files in the tree and tabs | [● Done](../apps/gui/src/git/window_tests.rs) | Version control |
| Mark changed lines beside the text, show the old text, undo one change<br><sub>Compared with the last commit, also before saving</sub> | [● Done](../apps/gui/src/git/window_tests.rs) | Version control |
| Compare a file with the last commit, and a commit with the one before | [● Done](../apps/gui/src/git/window_tests.rs) | Version control |
| Stage files or parts of them, and commit | [● Done](../apps/gui/src/git/window_tests.rs) | Version control |
| Create and switch branches, keep unfinished changes | [● Done](../apps/gui/src/git/window_tests.rs) | Version control |
| History of the project, of a file and of a line | [● Done](../apps/gui/src/git/window_tests.rs) | Version control |
| Clone, fetch, pull and push<br><sub>Tested with servers on this computer: folders, HTTP and SSH</sub> | [● Done](../crates/git/tests/repositories.rs) | Version control |
| Ask for passwords, passphrases and new servers in the window<br><sub>Blinkwright stores nothing. Tested on macOS with servers on this computer</sub> | [● Done](../apps/gui/src/git/sign_in.rs) | Version control |
| Resolve conflicts: choose a side for each place, both, or edit by hand | [● Done](../apps/gui/src/git/window_tests.rs) | Version control |
| Tell which commit the program on the chip was built from<br><sub>Tested on a NUCLEO-F401RE with its ST-LINK. Knows builds made on this computer. On an ESP32 only the last build</sub> | [● Done](../crates/engine/tests/origin.rs), [on a board](hardware.md#adafruit-esp32-c6-feather-2026-12-31) | Version control |
| Flash and RAM that the changes cost since the last commit<br><sub>Compared with the last commit that was built on this computer</sub> | [● Done](../crates/versions/tests/builds.rs) | Version control |
| New projects with a repository and a first commit | [● Done](../crates/versions/tests/builds.rs) | Version control |
| Warn before a commit with private keys or very large files | [● Done](../apps/gui/src/git/window_tests.rs) | Version control |
| Review what CubeMX changed when it generated again<br><sub>Generated files apart from own changes, and a warning when code of the user is gone. Tried with CubeMX 6.19, also with a `USER CODE` place that it removed. A lost line is not reported if it was committed together with the generated files</sub> | [● Done](../crates/versions/tests/cubemx.rs) | Version control |
| Get missing submodules and bring others to the expected commit | [● Done](../crates/git/tests/repositories.rs) | Version control |
| Follow what a terminal does to the repository | [● Done](../apps/gui/src/git/window_tests.rs) | Version control |
| Changes and commits for assistants, and `blinkwright changes`<br><sub>Never push, pull or discard</sub> | [● Done](../apps/cli/tests/versions.rs) | Version control |

## Code editing

25 of 25 done

| Function | Status | Step |
| --- | --- | --- |
| Colours for C, C++ and CMake | [● Done](../docs/images/edit.png) | Editor |
| Completion while typing<br><sub>clangd, with the headers of the Arm compiler</sub> | [● Done](../crates/language/tests/clangd.rs) | Editor |
| Suggested functions come with their parameters, and Tab goes from one to the next | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Errors and warnings while typing | [● Done](../crates/language/tests/clangd.rs) | Editor |
| Documentation when the pointer rests on a name | [● Done](../crates/language/tests/clangd.rs) | Editor |
| Go to definition, back and forward<br><sub>Arrows beside the open files, keys and the side buttons of a mouse</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Functions of a file with a filter, and search for functions, variables and types of the project | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Switch between header and source | [● Done](../crates/language/tests/clangd.rs) | Editor |
| Format a file, also when saving<br><sub>In the style of the project's .clang-format file</sub> | [● Done](../crates/language/tests/clangd.rs) | Editor |
| Keep the indentation style of each file | [● Done](../apps/gui/src/files.rs) | Editor |
| Settings in one window, applied at once | [● Done](../crates/settings/src/lib.rs) | Editor |
| Guide for the first start: tools, chip, probe, build | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Settings of the project: chip, probe, interface, speed, build | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Settings of the IDE and of the project in separate windows | [● Done](../apps/gui/src/workbench_tests.rs) | Targets and project settings |
| Everything about the project in one window: target, probe, memory, build, options, devices and analysis<br><sub>Large editors open from their page and lead back to it</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Targets and project settings |
| Download clangd for macOS, Windows and Linux<br><sub>Official package, checked before use. Installed on Linux with each check</sub> | [● Done](../.github/workflows/check.yml) | Editor |
| Find all uses of a name | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Show who calls a function, and the function around the cursor<br><sub>With clangd</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Rename a symbol in all files | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| List the functions and types of a file | [● Done](../apps/gui/src/names.rs) | Editor |
| Apply the corrections that clangd proposes | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Comment, move and duplicate lines | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Fold functions and blocks<br><sub>Arrows beside the line numbers, a shortcut, and commands for all blocks</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Editor |
| Colours for assembly and linker scripts<br><sub>GNU assembly fully, the ones of Keil and IAR in part</sub> | [● Done](../apps/gui/src/files.rs) | Build and projects |
| Explain a peripheral register in the code, from SVD<br><sub>`TIM2->CR1` and names of bits such as `TIM_CR1_CEN`, with the value while a chip is connected. Tested on a NUCLEO-F401RE and a NUCLEO-F031K6</sub> | [● Done](../apps/gui/src/register_hover.rs) | Live inspection |

## Probes and targets

9 of 12 done

| Function | Status | Step |
| --- | --- | --- |
| Find connected probes<br><sub>Tested with J-Link, two ST-LINK/V2-1 at once and an ESP32-C6</sub> | [● Done](../crates/probe/src/discovery.rs) | Run control |
| Identify an STM32 without reset or halt<br><sub>Tested on a NUCLEO-F401RE and a NUCLEO-F031K6 with their ST-LINK</sub> | [● Done](../crates/probe/src/target.rs) | Run control |
| J-Link: full control<br><sub>SEGGER's library. Tested with the J-Link on an nRF52-DK and an nRF54L15-DK, and with the ST-LINK of three STM32 boards turned into a J-Link. An external J-Link was tried with a Raspberry Pi Pico, not with an STM32</sub> | [● Done](hardware.md#nrf52-dk-2026-12-31) | Run control |
| ST-LINK/V2, V2-1, V3: full control<br><sub>Our own driver. ST-LINK/V2-1 passed all checks on three Nucleo and Discovery boards, an STLINK-V3 on a NUCLEO-C5A3ZG, and an ST-LINK/V2-ISOL on a NUCLEO-F446RE</sub> | [● Done](hardware.md#nucleo-f401re-2026-12-31) | Run control |
| Attach to a running program without reset<br><sub>Tested on a NUCLEO-F401RE with its ST-LINK</sub> | [● Done](hardware.md#nucleo-f401re-2026-12-31) | Run control |
| Window, command line and assistants share one session | [● Done](../apps/cli/tests/debugging.rs) | Run control |
| Debug on an emulated chip, without a board<br><sub>QEMU, with a demo for the STM32F4. Also an nRF51, boards of Zephyr that QEMU knows, and the ESP32, C3 and S3 with the QEMU of Espressif</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Run control |
| Raspberry Pi Pico: build, program and debug the RP2040<br><sub>Projects of the pico-sdk and a starter: build, choice of the board, registers, and upload over USB with picotool, which is installed with the SDK. A Pico with a J-Link passed the checks of `test-board` on Windows and macOS, where the upload over USB was tried too. On Windows it needs no driver. Both cores are debugged together. The Debug Probe is not supported yet</sub> | [● Done](../apps/cli/tests/starters.rs) | More hardware |
| Raspberry Pi Pico 2: build, program and debug the RP2350<br><sub>Built for pico2 and pico2_w, also on Windows. Not tried on a board yet</sub> | ◐ Preview | More hardware |
| Share an ST-LINK with other ST programs<br><sub>Through ST's ST-LINK server, which is installed from the window. On a NUCLEO-F401RE with macOS, all checks of `test-board` passed through it, STM32CubeProgrammer read the chip beside Blinkwright, and a breakpoint worked beside a program that was there first. The checks passed also on a NUCLEO-C5A3ZG with an STLINK-V3. Not tried on Windows and Linux. A result of the check `shared-probe` is missing in hardware.toml</sub> | ◐ Preview | More hardware |
| Both cores of an RP2040 in one session<br><sub>With a J-Link. They halt and run together, and each can be looked at and stepped. Tested on a Raspberry Pi Pico with macOS, and on a Raspberry Pi 4 with Linux. Chips with a program for each core, such as the nRF5340, are not supported yet</sub> | [● Done](hardware.md#raspberry-pi-pico-2026-12-30) | More hardware |
| RISC-V chips besides those of Espressif | ○ Planned | More hardware |

## Nordic, ESP32 and Zephyr

33 of 34 done

| Function | Status | Step |
| --- | --- | --- |
| Nordic nRF5x: identify and program<br><sub>nRF51 and nRF52 through any probe, nRF53 and nRF54 through J-Link. Tested on an nRF52832 and an nRF54L15 with J-Link. The nRF51 works on the emulated chip. The nRF53 was not tried</sub> | [● Done](hardware.md#nrf52-dk-2026-12-31) | Nordic, ESP32 and Zephyr |
| Nordic nRF5x: full debugging<br><sub>Tested on an nRF52832 and an nRF54L15 with J-Link, the nRF54L15 without SWO. The nRF51 works on the emulated chip. The second core of the nRF5340 belongs to the debugging of several cores</sub> | [● Done](hardware.md#nrf52-dk-2026-12-31) | Nordic, ESP32 and Zephyr |
| Nordic nRF5x: unlock a protected chip<br><sub>Erases the whole chip, and always asks first. Nothing else changes a locked chip. Tested on an nRF52832 and an nRF54L15 with J-Link</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Nordic, ESP32 and Zephyr |
| Nordic nRF5x: program a SoftDevice or a bootloader together with the program<br><sub>`extra` in the project file, and MCUboot of a Zephyr build by itself. Tested on an nRF52832 with J-Link: the SoftDevice S132 7.0.0, enabled by the program, and MCUboot without a signature key. Parts that meet are refused</sub> | [● Done](../crates/engine/tests/session.rs) | Nordic, ESP32 and Zephyr |
| Nordic nRF5x: keep the radio alive at a breakpoint<br><sub>Zephyr, with the monitor of SEGGER. Tested on an nRF52-DK: a Bluetooth connection survived breakpoints, steps and pauses, also with MCUboot, with macOS and Windows. The probe on the nRF54L15-DK cannot do it, and Blinkwright says so</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Nordic, ESP32 and Zephyr |
| Zephyr: open, build and program projects<br><sub>Through `west`. Tested on an nRF52-DK and an nRF54L15-DK. The toolchain bundle of the nRF Connect SDK is found by itself, tried only with files made by hand</sub> | [● Done](hardware.md#nrf52-dk-with-zephyr-2026-12-23) | Nordic, ESP32 and Zephyr |
| Zephyr: choose the board from a list<br><sub>Without west or a compiler, reads board identifiers from the selected workspace and project</sub> | [● Done](../crates/engine/src/build/boards.rs) | Nordic, ESP32 and Zephyr |
| Zephyr: find, explain and change the options of Kconfig<br><sub>Shows what else changes before it saves. Tried with Zephyr 4.5 on macOS</sub> | [● Done](../crates/engine/src/config/mod.rs) | Nordic, ESP32 and Zephyr |
| Zephyr: devices, pins and settings of the devicetree<br><sub>Warns if two devices share pins or hardware. Saves in an overlay. Tried with Zephyr 4.5 on macOS</sub> | [● Done](../crates/engine/src/devicetree/mod.rs) | Nordic, ESP32 and Zephyr |
| Zephyr: connect parts to I2C and SPI and choose pins in the devicetree<br><sub>Also turns on the options of the driver. Pins of STM32 and nRF. Built with Zephyr 4.5 on macOS, not yet tried with a real sensor</sub> | [● Done](../crates/engine/src/devicetree/mod.rs) | Nordic, ESP32 and Zephyr |
| Zephyr: threads with their stacks and state<br><sub>Emulated Cortex-M0, M3, M4 and M33. Tested on an nRF52-DK and an nRF54L15-DK</sub> | [● Done](hardware.md#nrf52-dk-with-zephyr-2026-12-23) | Nordic, ESP32 and Zephyr |
| Zephyr: look at the files of the board, the final devicetree and all options<br><sub>At the end of the file tree after the first build. Only to look at, because a build replaces them</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Zephyr without a second IDE |
| Zephyr: a board of your own in the project, from a chip or from another board<br><sub>From one of 15 chips of the nRF51, nRF52 and nRF54L, or as a copy of any installed board. 13 chips and 14 copies were built with Zephyr 4.5 on macOS, none was run on a chip</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Zephyr without a second IDE |
| Zephyr: colours, completion, explanations and errors in devicetree files<br><sub>From the bindings of the installed Zephyr, after the first build. Errors appear when a file is saved, one at a time. Tried with Zephyr 4.5 on macOS</sub> | [● Done](../apps/gui/src/zephyr_help/devicetree.rs) | Zephyr without a second IDE |
| Zephyr: completion, explanations and errors in prj.conf<br><sub>From the Kconfig of the project, after the first build. Errors appear when the file is saved. Tried with Zephyr 4.5 on macOS</sub> | [● Done](../apps/gui/src/zephyr_help/options.rs) | Zephyr without a second IDE |
| Zephyr: divide the flash in partitions, with MCUboot and settings<br><sub>The slots share what is left, and Zephyr's own library checks the result. If the project builds MCUboot, that gets the same partitions. Partitions with others inside, as for TF-M, can only be looked at. Tested with MCUboot on an nRF54L15-DK</sub> | [● Done](../crates/engine/src/devicetree/mod.rs) | Zephyr without a second IDE |
| Zephyr: several builds side by side, with their own board, overlays and options<br><sub>Each profile has a folder of its own, so none begins anew when you go back to it. Changed options go into the file of the profile. Tried with real builds for three boards, also with MCUboot</sub> | [● Done](../apps/cli/tests/starters.rs) | Zephyr without a second IDE |
| Zephyr: programs for several cores and with MCUboot through sysbuild, and signed images<br><sub>Shows the programs of a build and who can sign an update, and makes a key. Built for the nRF5340-DK with the nRF Connect SDK 3.4.2 on macOS, not run on it. Both cores of an nRF54L15-DK run their programs, and the compilers for its RISC-V core can be installed. A program for a core with a debug port of its own cannot be written yet</sub> | [● Done](../crates/project/src/zephyr/images.rs) | Zephyr without a second IDE |
| Zephyr: explain errors of the devicetree and of Kconfig, and lead to the place<br><sub>Also what is missing in Zephyr, in the C library or in the memory. Nine kinds of errors were made on purpose with Zephyr 4.5 on macOS</sub> | [● Done](../crates/engine/src/explain/tests.rs) | Zephyr without a second IDE |
| Install and choose versions of the nRF Connect SDK for each project<br><sub>From 2.8.0 on, about 3 GB each. Version 3.4.3 was installed on macOS and built a program, and a project of 2025 was built unchanged with 2.9.1. On Windows, 3.4.3 was installed too and built a program. Not tried on Linux</sub> | [● Done](../crates/client/src/sdk.rs) | Zephyr without a second IDE |
| Find the modules of Zephyr that a project needs, and install a missing one with a button<br><sub>One module installation per workspace at a time. Finds those requested in prj.conf and those that the last build missed. SEGGER and MCUboot were installed with west on macOS, in the window and on the command line, and then built. An installation that was killed begins anew: `a_killed_installation_is_missing_and_begins_anew`</sub> | [● Done](../crates/tools/src/modules.rs) | Zephyr without a second IDE |
| Start a project from a sample of Zephyr or of the nRF Connect SDK<br><sub>Those for the chosen board first. The Bluetooth UART sample was built for the nRF54L15-DK, not run on it</sub> | [● Done](../crates/client/src/samples.rs) | Zephyr without a second IDE |
| Zephyr: update a device over its serial port with MCUmgr, without a probe<br><sub>Also prepares a project for it. Tested on an nRF52-DK and an nRF54L15-DK with the nRF Connect SDK 3.4.2: updated, went back, kept the new program, and was cut off in the middle</sub> | [● Done](../crates/mcumgr/tests/zephyr.rs) | Zephyr without a second IDE |
| Zephyr: update a device over Bluetooth<br><sub>Tested on an nRF52-DK and an nRF54L15-DK with macOS: updated, went back, was stopped and went on, and was restarted in the middle. The same with Windows, and with Linux in a virtual machine, where one board was the radio for the other. On a Raspberry Pi 4 with its own radio, an nRF54L15-DK was updated. A paired device was tried only with Windows, on an nRF52-DK</sub> | [● Done](hardware.md#nrf54l15-dk-with-zephyr-2026-12-26) | Zephyr without a second IDE |
| Zephyr: write tests and run them with Twister on an emulated board<br><sub>Leads to the line that failed. Tried with Zephyr 4.5.1 and the nRF Connect SDK 3.4.2 and 2.9.1 on macOS. Not tried on Windows and Linux</sub> | [● Done](../crates/engine/tests/twister.rs) | Zephyr without a second IDE |
| Zephyr: run tests with Twister on a real board<br><sub>On the board of the project, through its debug probe and serial port. Tested on an nRF52-DK and an nRF54L15-DK with the nRF Connect SDK 3.4.2 on macOS. Needs Zephyr 4.4 or newer, and not for an ESP32 yet</sub> | [● Done](../crates/project/src/zephyr/twister.rs) | Zephyr without a second IDE |
| ESP32: program through USB or a serial port<br><sub>Through Espressif's own tools. Tested on an ESP32-C6 both ways, on an original ESP32 through its serial port, and on an emulated ESP32-C3. The proof is the way through USB</sub> | [● Done](hardware.md#adafruit-esp32-c6-feather-2026-12-31) | Nordic, ESP32 and Zephyr |
| ESP32: open and build ESP-IDF projects<br><sub>With the installed ESP-IDF. Built, programmed and debugged on an ESP32-C6 and an ESP32. Built also for the C3 and the S3</sub> | [● Done](../crates/project/src/system.rs) | Nordic, ESP32 and Zephyr |
| ESP32: serial monitor that explains a crash with source lines<br><sub>Tested on an ESP32-C6: the lines of a crash were right</sub> | [● Done](../crates/engine/tests/session.rs) | Nordic, ESP32 and Zephyr |
| ESP32: find, explain and change the options of ESP-IDF<br><sub>Tried with ESP-IDF 6.1 on macOS. Older versions were not tried</sub> | [● Done](../crates/engine/src/config/mod.rs) | Nordic, ESP32 and Zephyr |
| Serial port of any board: read and write text | [● Done](../crates/engine/tests/session.rs) | Nordic, ESP32 and Zephyr |
| Change the port, the speed and the format while the serial port is open<br><sub>Text with odd parity was read from a NUCLEO-F401RE and a NUCLEO-F446RE. The serial port of a J-Link passes the parity on, and Blinkwright removes it with 7 data bits</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Nordic, ESP32 and Zephyr |
| ESP32-C, H and P: debugging<br><sub>RISC-V, through the USB port of the chip. Tested on an ESP32-C6, also in the window and over MCP. An ESP32-C3 is debugged only emulated. The H and P families were not tried</sub> | [● Done](hardware.md#adafruit-esp32-c6-feather-2026-12-31) | Nordic, ESP32 and Zephyr |
| ESP32, S2 and S3: debugging<br><sub>Xtensa, through JTAG or the USB port of the S3. Tested on an ESP32 with a J-Link. The S2 and S3 were not tried on a board, and an ESP-Prog was not tried</sub> | ◐ Preview | Nordic, ESP32 and Zephyr |

## Run control

12 of 12 done

| Function | Status | Step |
| --- | --- | --- |
| Breakpoints with a click beside the line<br><sub>Tested on a NUCLEO-F401RE with its ST-LINK, in the window too</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Run control |
| List of breakpoints, to switch off or remove<br><sub>Tested in the window on a NUCLEO-F401RE and a NUCLEO-F031K6</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Run control |
| Run, halt, step over<br><sub>Tested on a NUCLEO-F401RE with its ST-LINK, in the window too</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Run control |
| Step into, step out, run to cursor, step one instruction<br><sub>Tested on a NUCLEO-F401RE with its ST-LINK</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#adafruit-esp32-c6-feather-2026-12-31) | Run control |
| Reset, and reset then halt<br><sub>Tested on a NUCLEO-F401RE with its ST-LINK</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#nucleo-f401re-2026-12-31) | Run control |
| Call stack<br><sub>Tested on a NUCLEO-F401RE with its ST-LINK, in the window too</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Run control |
| True state of each breakpoint and free hardware slots<br><sub>Tested in the window on a NUCLEO-F401RE and a NUCLEO-F031K6</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#adafruit-esp32-c6-feather-2026-12-31) | Run control |
| Conditions and hit counts<br><sub>Tested on a NUCLEO-F401RE with its ST-LINK</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#adafruit-esp32-c6-feather-2026-12-31) | Run control |
| Print a message without changing the source<br><sub>Tested on a NUCLEO-F401RE with its ST-LINK</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#adafruit-esp32-c6-feather-2026-12-31) | Run control |
| Debug an STM32 that uses Stop or Standby<br><sub>Tested on a NUCLEO-F446RE with a J-Link and on a NUCLEO-F401RE with its ST-LINK, there also in Standby and in the window. The other families were not tried</sub> | [● Done](../crates/engine/src/core.rs), [on a board](hardware.md#nucleo-f446re-2026-12-31) | Live inspection |
| Stop when a variable changes, is read or written<br><sub>Tested on a NUCLEO-F401RE with its ST-LINK</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#nucleo-f401re-2026-12-31) | Live inspection |
| Disassembly mixed with source<br><sub>Tested on a NUCLEO-F446RE in the window</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#adafruit-esp32-c6-feather-2026-12-31) | Live inspection |

## Live inspection

23 of 23 done

| Function | Status | Step |
| --- | --- | --- |
| Live Watch: variables while the program runs<br><sub>Tested on a NUCLEO-F446RE in the window</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#nucleo-f401re-2026-12-31) | Live inspection |
| Add any C expression, change a value while running<br><sub>Tested on a NUCLEO-F401RE with its ST-LINK</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#adafruit-esp32-c6-feather-2026-12-31) | Live inspection |
| Open structures and arrays, choose the number format<br><sub>Structures, arrays, hexadecimal and binary. Tested on a NUCLEO-F401RE</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#adafruit-esp32-c6-feather-2026-12-31) | Live inspection |
| Choose the rate, see the achieved one<br><sub>Tested on a NUCLEO-F446RE in the window</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#nucleo-f401re-2026-12-31) | Live inspection |
| Plot variables over time<br><sub>Tested on a NUCLEO-F446RE in the window</sub> | [● Done](../crates/engine/tests/session.rs) | Live inspection |
| Record values to a file<br><sub>`blinkwright watch` writes CSV. Tested on a NUCLEO-F401RE with its ST-LINK</sub> | [● Done](../apps/cli/tests/debugging.rs) | Live inspection |
| Local variables of each function in the call stack<br><sub>Tested on a NUCLEO-F446RE in the window</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#adafruit-esp32-c6-feather-2026-12-31) | Live inspection |
| List and filter all static variables<br><sub>Tested in the window on a NUCLEO-F401RE and a NUCLEO-F031K6</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Live inspection |
| Core registers<br><sub>Tested on a NUCLEO-F446RE in the window</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#nucleo-f401re-2026-12-31) | Live inspection |
| Peripheral registers with their fields, from SVD<br><sub>Tested on a NUCLEO-F446RE and an nRF54L15-DK in the window</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#nucleo-f401re-2026-12-31) | Live inspection |
| Change a field, mark what changed, search by name<br><sub>Tested on a NUCLEO-F401RE. Marks and search also on a NUCLEO-F031K6</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#adafruit-esp32-c6-feather-2026-12-31) | Live inspection |
| Own groups with the registers you use<br><sub>Tested in the window on a NUCLEO-F401RE and a NUCLEO-F031K6</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Live inspection |
| Warn before reading a register that changes when read<br><sub>Tested on a NUCLEO-F446RE in the window: the data register of the serial port was read only when asked for by hand</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Live inspection |
| Memory view with changed bytes marked<br><sub>Tested in the window on a NUCLEO-F401RE and a NUCLEO-F031K6</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Live inspection |
| Any address: RAM, flash, peripherals, external memory<br><sub>RAM, flash and peripherals of a NUCLEO-F401RE. The external flash of an STM32F746G-DISCO was the same as in the ELF file</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#adafruit-esp32-c6-feather-2026-12-31) | Live inspection |
| Edit, fill and search memory<br><sub>Tested on a NUCLEO-F401RE with its ST-LINK. Interrupted searches tested with a saved state and a simulated disconnection. Fill patterns tested across 4 KiB blocks and with QEMU</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#adafruit-esp32-c6-feather-2026-12-31) | Live inspection |
| Save memory to a file, compare it with a file or the program<br><sub>Tested on a NUCLEO-F401RE with its ST-LINK. Comparisons in 4 KiB blocks tested with a saved state and QEMU. Interrupted exports tested with a saved state</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#adafruit-esp32-c6-feather-2026-12-31) | Live inspection |
| Memory shown as variables with names and types<br><sub>Tested on a NUCLEO-F446RE in the window</sub> | [● Done](../crates/symbols/tests/sample.rs) | Live inspection |
| Stack content and highest use, with a limit<br><sub>Of the program, or of each thread. Tested on STM32, Nordic and ESP32 boards</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#nrf54l15-dk-2026-12-30) | Live inspection |
| Explain a fault in words, with the line that caused it<br><sub>Tested on a NUCLEO-F401RE with its ST-LINK, in the window too</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#nucleo-f401re-2026-12-31) | Live inspection |
| Save the state of the board and open it later without hardware<br><sub>Tested on a NUCLEO-F446RE in the window. Arm cores only</sub> | [● Done](../crates/engine/tests/session.rs) | Live inspection |
| RTT terminal<br><sub>Tested on a NUCLEO-F401RE with its ST-LINK</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#adafruit-esp32-c6-feather-2026-12-31) | Live inspection |
| Semihosting output<br><sub>Tested on a NUCLEO-F446RE with J-Link and a NUCLEO-F401RE with ST-LINK. Arm cores only, output only, no files</sub> | [● Done](../crates/engine/tests/session.rs), [on a board](hardware.md#nucleo-f401re-2026-12-31) | Live inspection |

## Build and flash

58 of 62 done

| Function | Status | Step |
| --- | --- | --- |
| Build with CMake and Ninja, errors linked to the source<br><sub>The wanted build command can be set in the project</sub> | [● Done](../crates/engine/tests/session.rs) | Build and projects |
| Cancel a build and prevent automatic programming<br><sub>Also a build that began before the window was opened. The tests pass on macOS, Windows and Linux. Those with an assistant over MCP do not run on Windows</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Build and projects |
| Download the Arm GNU compiler, CMake and Ninja, with a fixed version<br><sub>Installed on macOS, Windows and Linux with each check, and then used by the tests</sub> | [● Done](../.github/workflows/check.yml) | Build and projects |
| Download the LLVM compiler for Arm<br><sub>Optional. A starter and the demo were built and debugged on the emulated chip, and the board program at -O2 passed all checks on a NUCLEO-F401RE. On Windows and Ubuntu the package built a starter for the NUCLEO-F401RE</sub> | [● Done](../crates/engine/tests/stm32.rs) | Build and projects |
| Erase the whole flash of an ESP32<br><sub>Tested on an ESP32-C6 over its USB. Others of the family were not tried</sub> | [● Done](hardware.md#adafruit-esp32-c6-feather-2026-12-30-5) | Build and projects |
| Program, verify and erase flash<br><sub>Tested on a NUCLEO-F446RE with J-Link. An STM32 can be erased as a whole, tested with J-Link and ST-LINK, and a chip of Nordic, tested with J-Link</sub> | [● Done](../crates/engine/tests/session.rs) | Build and projects |
| Write external flash of an STM32, with ST's loaders<br><sub>Through STM32CubeProgrammer with an ST-LINK. Tested on an STM32F746G-DISCO, but a result of the check `external-flash` is missing in hardware.toml. J-Link uses SEGGER's own loaders, which were not tried</sub> | ◐ Preview | Build and projects |
| Read the option bytes and protection of an STM32<br><sub>Never writes. All values of an STM32F401 and an STM32F031 were the same as in STM32CubeProgrammer. Those of an STM32C5A3 were read too. Other chips were not tried</sub> | [● Done](../crates/peripherals/src/options.rs) | Build and projects |
| Change option bytes and protection of real chips<br><sub>By STM32CubeProgrammer. All that can be changed was tried on an STM32F446RE with an ST-LINK and a J-Link, and one option on an STM32C5A3. The other families were compared with the headers of ST, not tried on a chip. Never sets protection level 2, which is for ever</sub> | ◐ Preview | Build and projects |
| Install everything that the chosen board needs with one button<br><sub>With sizes, and with ST's licence, which the user accepts. ST's HAL and CMSIS for 22 families and the Pico SDK too. Several packages at once were installed with it on Windows. STM32CubeProgrammer was installed only on Ubuntu and on the command line, not yet with the button. J-Link from SEGGER's website, then found by itself. On macOS, a user without any tools got compiler, CMake, Ninja and clangd with one command, and built a program</sub> | [● Done](../apps/cli/tests/starters.rs) | Build and projects |
| Install missing build tools for a starter and recheck its SDK<br><sub>Versioned host packages, ST's drivers for each family of STM32, the Pico SDK, Zephyr 4.5.1 and ESP-IDF 6.1.1 in GUI, CLI and MCP. Zephyr and ESP-IDF were installed by hand on macOS, Windows and Ubuntu, the compiler, CMake and Ninja with each check</sub> | [● Done](../.github/workflows/check.yml) | Build and projects |
| Linux: install the rights for debug probes and the ESP32 emulator with a button<br><sub>The system asks for the password. Pressed on Ubuntu 24.04 in a virtual machine, with a stand-in for the password. The libraries of the emulator need apt</sub> | [● Done](../crates/tools/src/linux.rs) | Build and projects |
| Check local tools before creating a project<br><sub>Check Cube package versions, detect Zephyr and ESP-IDF versions and verify stable ESP-IDF targets offline.</sub> | [● Done](../crates/tools/src/sdk.rs) | Build and projects |
| Board-independent firmware starters<br><sub>An empty project without drivers for each STM32 of the HAL projects, except the STM32H7. One was built for each family, not run on a chip. Eleven ESP-IDF chip targets</sub> | [● Done](../crates/engine/tests/stm32.rs) | Build and projects |
| All boards of Zephyr, the nRF Connect SDK, ST and the Pico SDK before an SDK is installed<br><sub>The lists come with Blinkwright and are compared by `cargo xtask boards`. One search for all of them in the window, on the command line and over MCP</sub> | [● Done](../apps/gui/src/wizard/target.rs) | Targets and project settings |
| Choose between the nRF Connect SDK and Zephyr for a new project, and which version<br><sub>Only versions that know the board. Zephyr 4.1.0 and 4.4.3 and the nRF Connect SDK 2.8.0 were installed on macOS, and built a program for the nRF52-DK</sub> | [● Done](../apps/gui/src/preferences/tools_view/starter.rs) | Targets and project settings |
| Discover MCU names from local vendor catalogs and SDKs<br><sub>Local CubeMX variants, Nordic Zephyr variants, ESP-IDF headers, starter and J-Link names with source versions when available</sub> | [● Done](../crates/engine/src/catalog.rs) | Build and projects |
| Show target provenance, memory regions and separate build, flash and debug capabilities<br><sub>Source versions, build declarations, reviewed STM32 ranges, J-Link core device names and separate historical flash/debug checks for exact tested combinations</sub> | [● Done](../crates/engine/src/catalog.rs) | Build and projects |
| Chips and boards grouped by manufacturer and family, in a new project and in the project settings | [● Done](../apps/gui/src/targets.rs) | Targets and project settings |
| Choose any target that J-Link, ST-LINK or an installed SDK knows, and see what works with it<br><sub>One catalog for the window, the command line and MCP. A chip without a generator is for a project that exists. A name in the list does not promise that the chip can be programmed</sub> | [● Done](../apps/gui/src/wizard/target.rs) | Targets and project settings |
| Edit linker memory regions with overlap and address checks<br><sub>Numeric GNU ld regions, undo, stale file checks, reviewed bank limits, unassigned gaps and reserved range drafts with independent linker assertions</sub> | [● Done](../crates/project/src/linker.rs) | Build and projects |
| Divide flash and RAM without calculating: space for a bootloader or for settings, sizes, heap and stack<br><sub>Neighbours move along, with a picture of the result and a warning if two parts are erased together. Exact values can still be typed. Also for the scripts of CubeMX</sub> | [● Done](../crates/project/src/linker/arrange.rs) | Targets and project settings |
| Map sections, stack, heap and reserved ranges with a link map view<br><sub>GNU ld map coverage, comparisons and reserved ranges. STM32 starter .data and .bss placement, RAM splits and heap and stack reservations. Map coverage and a review before editing. Exact custom FLASH constants and uninitialized RAM buffers. The map shows how much of the stack and heap a stopped program uses</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Build and projects |
| Configure pre-build and post-build programs and arguments<br><sub>Ordered local before and after programs, literal arguments, working directory, timeout and failure policy. MCP reports activation and counts</sub> | [● Done](../crates/engine/src/build.rs) | Build and projects |
| Show what a build runs, with the compiler and linker calls<br><sub>Compiler and linker calls are those of the last build. The linker call needs Ninja</sub> | [● Done](../apps/cli/tests/starters.rs) | Build and projects |
| Edit defines, include paths, optimization, warnings and build profiles<br><sub>Choose profile, optimization, defines and probe for new STM32 firmware. Select existing explicit CMake preset pairs and corresponding image paths. Review STM32 starter optimization, debug information, warnings, LTO, definitions, include paths, unused code removal, newlib-nano, C library heap, libraries and linker options</sub> | [● Done](../crates/project/src/compiler.rs) | Build and projects |
| Configure map files, size reports and HEX and BIN export<br><sub>STM32 starters choose HEX and BIN, their name, the fill byte, the map and the memory report of the linker for each build. Any other project exports its built program with its bootloader on request, except ESP-IDF, whose own tool does it</sub> | [● Done](../crates/project/src/export.rs) | Build and projects |
| Save build tool versions for one project and check them before building<br><sub>Optional blinkwright.lock for one operating system and processor architecture. Pause to use the usual settings. The settings page scrolls to the result</sub> | [● Done](../apps/cli/tests/starters.rs) | Build and projects |
| Save, check and install a selected package from a folder or USB drive<br><sub>Only files with known sizes and SHA-256 checksums. Tested offline on macOS with Ninja and STM32CubeF4. The window shows the result below the archive controls</sub> | [● Done](../crates/tools/src/install/archives.rs) | Build and projects |
| Keep a local copy of installed packages and restore missing ones offline<br><sub>Only packages managed by Blinkwright, on the same computer. Checks the saved files before restoring each package</sub> | [● Done](../crates/tools/src/lock/offline.rs) | Build and projects |
| Reuse the saved Python package versions when installing the same Zephyr or nRF Connect SDK for a project | [● Done](../crates/tools/src/lock.rs) | Build and projects |
| Show the version of each tool, and choose which copy is used<br><sub>The Arm compiler, CMake, Ninja, clangd, the Pico tools, ESP-IDF and the Pico SDK. The version of Blinkwright can be installed beside other copies</sub> | [● Done](../crates/tools/src/choice.rs) | Build and projects |
| Show file type icons in the workspace and tabs | [● Done](../apps/gui/src/files.rs) | Build and projects |
| Browse binary files by offset, hex bytes and ASCII<br><sub>Read-only 256-byte pages, exact resumable hex search and page comparison in GUI, CLI and MCP</sub> | [● Done](../crates/project/src/bytes.rs) | Build and projects |
| Inspect Intel HEX addresses, gaps, records and checksums<br><sub>Verified segments with gaps and sample bytes. A segment or an address leads to its record, and each damaged record is listed with the reason</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Build and projects |
| Switch between Markdown source and rendered preview<br><sub>Passive text, headings, lists, tables and code. No network or active content</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Build and projects |
| Open CubeMX and other project formats as text or in a registered tool<br><sub>CubeMX is found by itself. For others the system decides, or the user chooses an application for each kind of file</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Build and projects |
| Run external static analysis with MISRA C and other safety rule profiles<br><sub>clang-tidy for all own files of the last build, with findings in the list of problems, on the command line and over MCP. The GCC analyzer for STM32 starters. With Cppcheck, 157 of the 201 rules of MISRA C:2025, or 158 of those of 2012 and 2023, some only in part. Off until the project switches it on. The project chooses the edition and the rules. This is no proof that a program follows MISRA C</sub> | [● Done](../apps/cli/tests/starters.rs) | Build and projects |
| New project from a chip or a board<br><sub>Welcome screen, searchable targets, compatible applications, destination validation and optional first build. For all other STM32, CubeMX or CubeMX2 creates it, tried for the STM32F411RE and the STM32C5A3ZG on macOS</sub> | [● Done](../apps/cli/tests/starters.rs) | Build and projects |
| Show the steps of a new project, with their output, and stop them<br><sub>Stopping was tried with STM32CubeMX 6.19 on macOS, Windows and Linux, and the first build with STM32CubeMX and the nRF Connect SDK</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Build and projects |
| New Zephyr project for any Nordic board of Zephyr<br><sub>An empty program or a blinking light. Built with Zephyr 4.5 on macOS for boards with an nRF51, nRF52, nRF53, nRF54L, nRF54H and nRF91, not run on them. A chip without a board needs a board of your own, which Blinkwright can make</sub> | [● Done](../crates/tools/src/boards.rs) | Targets and project settings |
| New Zephyr projects for the boards of other manufacturers<br><sub>The same list and generator as for Nordic. Built only for the NUCLEO-F401RE, not run on it. The last page names drivers that the installed Zephyr lacks</sub> | [● Done](../crates/tools/src/boards.rs) | Targets and project settings |
| STM32 HAL blink starters with pinned CubeF0 and CubeF4 packages<br><sub>Those for the F031K6, F401RE and F446RE ran on their boards: the LED pin changed every 500 ms. Those for the STM32F4 did so with CubeF4 1.28.3. With 1.29.0, the one for the F401RE ran on its board, also with a timer and the serial port</sub> | [● Done](../crates/engine/tests/stm32.rs) | Build and projects |
| STM32 HAL projects for all families, without STM32CubeMX<br><sub>1563 chips of 22 families, with ST's drivers in the recommended version or another one, startup file and memory layout, and a blinking light on a pin of choice. The clock is the one after a reset. A program was built for each of the 262 headers. Those for four families ran on emulated chips, and one ran on a NUCLEO-F401RE. 198 boards of ST are in the list, 180 of them blink their own light, and a program was built for each. Left out: chips with a Cortex-M7 and M4, those without flash, the WB0, WL3 and N6, and families with ST's second HAL</sub> | [● Done](../crates/engine/tests/stm32.rs) | Build and projects |
| Label and filter for the framework of each target in a new project | [● Done](../apps/gui/src/workbench_tests.rs) | Build and projects |
| Find the connected board, for a new project and the settings of one<br><sub>Only reads. Tried with a NUCLEO-F401RE, an STM32F746G-DISCO, an ESP32-C6, an nRF54L15-DK and a Raspberry Pi Pico. An STM32F7 whose program sleeps was tried only with an ST-LINK</sub> | [● Done](../apps/gui/src/workbench_tests.rs), [on a board](hardware.md#stm32f746g-disco-2026-12-31) | Build and projects |
| Allow long paths of Windows from the message of a failed build<br><sub>For STM32 and ESP32. It does not help with Zephyr</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Build and projects |
| Show the version of ST's HAL in a project, and change to a newer or older one<br><sub>Never by itself. Own changes of the drivers are kept. Projects for the STM32F429ZI and G071RB were changed to newer and older versions, back to F4 1.25.1 and G0 1.2.0, and built, but not run on a board. New projects with F4 1.24.1, G0 1.2.0, H7 1.5.0 and U5 1.0.0 were built too</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Build and projects |
| Open STM32CubeMX projects that use CMake<br><sub>Confirm the chip before the import, open the .ioc file in CubeMX, and let CubeMX 6 generate the code again without its window. The last was tried by hand with CubeMX 6.19 on macOS and Windows</sub> | [● Done](../apps/cli/tests/starters.rs) | Build and projects |
| Say when nobody has tried Blinkwright with this version of a program of others<br><sub>The J-Link Software, OpenOCD, the firmware of an ST-LINK, QEMU, Cppcheck and three programs of ST. It refuses nothing</sub> | [● Done](../crates/engine/src/open.rs) | Build and projects |
| Flash and RAM use by region, file and symbol | [● Done](../apps/cli/tests/starters.rs) | Build and projects |
| Stack use by call path, without running<br><sub>Arm Cortex-M and 32-bit RISC-V. Compared with GCC for M0, M4, M33 and six kinds of RISC-V. Calls through pointers, recursion and the ROM are named, not counted</sub> | [● Done](../crates/project/src/stack/tests.rs) | Trace and timing |
| Create and open projects of STM32CubeMX2<br><sub>The CMake export, with its chip, build, registers and generated files. Generated again without its window. Tried on macOS and Windows with projects for the STM32C5A3ZG, also generated again, and on macOS with Debug and Release. A project for the board NUCLEO-C5A3ZG was created and built on macOS and Windows, and on macOS written to the board and debugged with breakpoints, steps and variables. With TrustZone, projects for the STM32G564RE were built as secure and as non-secure, but not run. The export for Keil (CMSIS solution) cannot be opened</sub> | [● Done](../crates/client/src/cubemx2.rs) | More hardware |
| Recognise a project of another tool, and list what it needs and what is missing<br><sub>Zephyr, nRF Connect SDK, ESP-IDF, Pico SDK, STM32CubeMX, STM32CubeIDE, Keil, IAR, CMake and make. Compared with the builds of 14 real projects on macOS. A compiler that a makefile names by a path of another computer is replaced for the build</sub> | [● Done](../apps/cli/tests/starters.rs) | Open any project |
| Install everything that an opened project needs with one button<br><sub>Tried on macOS with missing parts of Zephyr. On Windows it installed the Pico SDK with all its tools, Zephyr and ESP-IDF, and the projects were built. On Linux only the rules for probes and the ESP32 emulator were tried. The J-Link software, make, Git and Python come from their websites</sub> | [● Done](../apps/cli/tests/starters.rs) | Open any project |
| One page for all packages and SDKs: install, see their size, keep several versions, remove<br><sub>Zephyr, the nRF Connect SDK and ST's drivers can be installed in a version of choice. SDKs of other programs are shown, not removed. Tried on macOS with small packages made for the test, not on Windows and Linux</sub> | [● Done](../crates/tools/src/packages.rs) | Open any project |
| Build projects of Keil and IAR with the Arm GNU compiler<br><sub>The import writes a startup file and a linker script from those of the project. Two of the built programs were started with the emulated chip. Examples of ST were debugged on a NUCLEO-F401RE and a NUCLEO-F446RE, and their `printf` arrived. Compiled libraries and assembly are left out with a note. Chips other than STM32 only from Keil</sub> | [● Done](../apps/cli/tests/debugging.rs) | Open any project |
| Build projects of Keil and IAR with their own compiler, for those who have a licence | ○ Planned | Open any project |
| Open projects with a makefile, such as those of STM32CubeMX, without a build command<br><sub>Tried by building real projects on macOS, none was run on a board. Windows has no make, so there the makefile of STM32CubeMX is imported for CMake. That was tried on Windows with a small project of ours. Projects of the nRF5 SDK were not built, because none was here with its SDK</sub> | [● Done](../apps/cli/tests/starters.rs) | Open any project |
| A list of real projects from GitHub that are opened and built as a test<br><sub>`cargo xtask projects` with the ten of `projects.toml`: STM32CubeMX with CMake and with a makefile, STM32CubeIDE, Keil, IAR, the nRF Connect SDK, Zephyr, the Pico SDK and ESP-IDF. It needs the network and the SDKs, so nothing runs it by itself. All were built on Windows, and all but the one for the nRF Connect SDK on Linux. None was run on a board</sub> | [● Done](../xtask/src/projects.rs) | Open any project |
| One clear next step for beginners, and all details one click away for professionals<br><sub>Tried with people of both kinds, or at least by walking through each path as one of them</sub> | ○ Planned | Open any project |
| Import STM32CubeIDE, Keil and IAR projects<br><sub>STM32CubeIDE projects get CMake files: 55 of 56 from GitHub were built. Examples of ST were debugged on a NUCLEO-F401RE and a NUCLEO-F446RE. Those of Keil and IAR get them too if possible, or only the settings to debug</sub> | [● Done](../crates/project/src/import/tests.rs) | More hardware |

## Command line and assistants

12 of 12 done

| Function | Status | Step |
| --- | --- | --- |
| Commands with readable or JSON output | [● Done](../apps/cli/tests/debugging.rs) | Run control |
| Every debug function as a command<br><sub>Every debug function of the window. Nearly all were tried on a NUCLEO-F401RE</sub> | [● Done](../apps/cli/tests/debugging.rs) | Live inspection |
| MCP server for AI assistants<br><sub>Tested on a NUCLEO-F401RE with its ST-LINK: breakpoints, steps, variables, registers and a data breakpoint</sub> | [● Done](../apps/cli/tests/assistant.rs) | Automation |
| Permission levels: observe, control, modify, destroy<br><sub>Before an assistant erases a whole chip or changes option bytes, the user is asked in a dialog that it cannot answer</sub> | [● Done](../crates/mcp/src/lib.rs) | Automation |
| Erase a chip and change option bytes over MCP, after a question to the user<br><sub>Erasing was tested with the emulated chip and both generations of the protocol, the question for option bytes only by itself. Needs a program that can show questions of MCP servers</sub> | [● Done](../apps/cli/tests/assistant.rs) | Automation |
| Long work tells an assistant that it goes on | [● Done](../apps/cli/tests/assistant.rs) | Automation |
| An assistant creates a project, sets it up and goes on in it | [● Done](../apps/cli/tests/assistant.rs) | Automation |
| A skill that teaches assistants to use Blinkwright<br><sub>In the open format of Agent Skills. Installed from the settings or with `blinkwright skill install`, and renewed after an update</sub> | [● Done](../crates/assistants/src/skill.rs) | Automation |
| Guides for usual tasks, in the program and over MCP | [● Done](../apps/cli/tests/guides.rs) | Automation |
| The command `blinkwright` in every terminal of a Mac<br><sub>A link in /usr/local/bin. Tried with the question of macOS for the password</sub> | [● Done](../crates/assistants/src/path.rs) | Automation |
| Show which client halted or changed something<br><sub>Beside the state, in Build output, with `blinkwright actions` and MCP `recent_actions`</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Automation |
| Automated tests on real boards, with exit codes<br><sub>`blinkwright test-board`. Results are in docs/hardware.md</sub> | [● Done](../apps/cli/tests/debugging.rs) | Automation |

## Trace and timing

8 of 11 done

| Function | Status | Step |
| --- | --- | --- |
| SWO: messages, interrupts and program counter<br><sub>Tested on an STM32F4 and F7 with J-Link and ST-LINK, and on an nRF52832 with J-Link</sub> | [● Done](../crates/trace/src/lib.rs) | Trace and timing |
| Record each access to a variable<br><sub>Up to four at once on Cortex-M3, M4 and M7, over SWO. Tested on an STM32F4 and F7 with J-Link and ST-LINK, and on an nRF52832 with J-Link</sub> | [● Done](../crates/engine/src/accesses.rs) | Trace and timing |
| One timeline for interrupts, tasks, variables and messages<br><sub>Over SWO. Tested on an STM32F4 and F7 with J-Link and ST-LINK, on an STM32C5 with ST-LINK, and on an nRF52832 with J-Link, also with FreeRTOS and Zephyr. Messages over RTT have no time and are not in it</sub> | [● Done](../crates/engine/src/timeline.rs), [on a board](hardware.md#nucleo-f401re-2026-12-31) | Trace and timing |
| Where the time goes, by function and interrupt<br><sub>Tested on an STM32F4 and F7 with J-Link and ST-LINK, and on an nRF52832 with J-Link</sub> | [● Done](../crates/engine/src/timing.rs) | Trace and timing |
| FreeRTOS: tasks with their stacks and state<br><sub>Emulated Cortex-M3, M4 and M33, ESP32, ESP32-C3 and S3. Tested on an ESP32, an ESP32-C6 and a NUCLEO-F401RE</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Trace and timing |
| Heap of FreeRTOS and newlib: blocks, their owners, free pieces and damage<br><sub>Emulated Cortex-M4. newlib-nano and heap_4 also on a NUCLEO-F401RE</sub> | [● Done](../crates/engine/tests/session.rs) | Trace and timing |
| Queues, semaphores, mutexes and timers of FreeRTOS and Zephyr<br><sub>Emulated Cortex-M4. Tested with FreeRTOS on an STM32F446 with J-Link and an STM32F401 with ST-LINK, and with Zephyr on an nRF52832 with J-Link</sub> | [● Done](../apps/gui/src/workbench_tests.rs) | Trace and timing |
| ThreadX: threads, queues, semaphores and timers<br><sub>Ports for Arm with one core. Tested on a NUCLEO-F401RE with its ST-LINK. Emulated Cortex-M0 and M4</sub> | [● Done](../crates/engine/tests/session.rs) | Trace and timing |
| Power measurement<br><sub>STLINK-V3PWR first</sub> | ○ Planned | More hardware |
| Code coverage of tests, in the emulator and on a chip<br><sub>Counted by the program itself, which GCC and Clang build for it. Needs no special probe</sub> | ○ Planned | Trace and timing |
| Instruction trace: every step of a program that runs<br><sub>Needs a trace probe such as J-Trace, and a chip with trace pins. Waits for such a probe</sub> | ○ Planned | More hardware |

## Application updates

7 of 7 done

| Function | Status | Step |
| --- | --- | --- |
| Tell about a newer version once a day or on request, with a switch in the settings | [● Done](../apps/gui/src/windows_tests.rs) | Automatic updates |
| Download a newer version in the background and check its signature, on macOS | [● Done](../crates/updates/src/package.rs) | Automatic updates |
| Replace the window, the command line and the engine together at a restart, and bring the previous version back if the new one does not start, on macOS | [● Done](../crates/engine/src/worker.rs) | Automatic updates |
| Installer for Windows, without an administrator<br><sub>Installed, started, installed again and removed on a Windows machine of GitHub and on a computer with Windows 11, where it then tested real boards. Not signed yet, so Windows warns</sub> | [● Done](../assets/windows/try-installer.ps1) | Automatic updates |
| Package for Debian and Ubuntu, with the rules for debug probes<br><sub>Installed, opened from the menu and removed in a clean Ubuntu 24.04 with GNOME, in a virtual machine. It then tested real boards</sub> | [● Done](../assets/linux/try-package.sh) | Automatic updates |
| Package for Debian and Ubuntu on Arm processors<br><sub>Installed, started and removed in containers with Debian 13, Ubuntu 24.04 and 26.04, on a virtual screen. Used on a Raspberry Pi 4 with its graphics card, and with an STM32, an nRF54L, an ESP32-C6 and an RP2040. ST has no STM32CubeMX for it</sub> | [● Done](../assets/linux/try-package.sh) | Automatic updates |
| The same on Windows, and on Debian and Ubuntu with the password of the user<br><sub>Tried from GitHub on Windows and on a Raspberry Pi. On Linux, the previous version does not come back by itself</sub> | [● Done](../crates/updates/src/installer.rs) | Automatic updates |
