# Status

Last change: 22 December 2026. Update this page at the end of each piece of work.

## Where the work stands

The editor, the build, the debugger, the command line and the MCP server work with the emulated chip. [features.md](features.md) has the state of every function. Tests on real boards have just begun:

| Board | Probe | Result |
| --- | --- | --- |
| NUCLEO-F446RE | Its ST-LINK, turned into a J-Link | All checks passed |
| NUCLEO-F401RE | Its ST-LINK/V2-1 | All checks passed |
| NUCLEO-F031K6 | Its ST-LINK/V2-1 | All checks passed |
| nRF52-DK | Its J-Link | All checks passed, also with Zephyr |
| Adafruit ESP32-C6 Feather | USB of the chip | All checks passed |

The details are in [hardware.md](hardware.md).

## Current development

- **Firmware Size → Stack**, `blinkwright size --stack` and MCP `stack_by_call_path` show the deepest path of calls and its stack for the start, each interrupt and each function that nothing calls directly, such as a task. It reads the machine code, so it needs no compiler option and covers libraries. The own use of each function agreed with `gcc -fstack-usage` for Cortex-M0, M4 and M33 with `-O0`, `-Os` and `-O2`. In the emulated demo at most 136 bytes were used, and the analysis gives 56 for the program and 104 for an interrupt. Calls through pointers, recursion and arrays of variable size are named as the reason for *at least*. RISC-V and Xtensa are refused.
- The Git panel now follows a terminal, gets missing submodules, and lists what CubeMX has generated apart from own changes. It warns if CubeMX has removed code of the user. The automated tests use files made by hand. A project for the STM32F401RE that CubeMX 6.19 had generated again was listed correctly. The warning did not appear with real files yet. That run also removed a line outside of `USER CODE`, and nothing warned about it.
- The window crashed at its start if unsaved copies of files existed, because their notice came before the window was complete. The project now opens after that, and a test starts the window this way.
- Git now knows the firmware, with protocol +17. The engine notes the commit of each successful build in the settings folder. Firmware size, `blinkwright size` and `blinkwright changes` show what changes cost in flash and RAM since the last commit that was built. **Debug → Which Commit Is on the Chip?**, `blinkwright identify` and MCP `identify_program` compare the flash with the noted builds. This ran on the emulated chip only, and no board was connected. New projects can start with a repository and a first commit. The window asks before a commit with a private key or a very large file. Assistants can see changes, stage named files, commit and create branches. See [git.md](git.md#functions-for-firmware).
- Build options has the pages Compiler, Linker and Output files. New are unused code removal, newlib-nano, `%f` for it, a start address for the C library heap, libraries, further `-Wl,` options, the map, and HEX and BIN with name and fill byte. The review lists old and new values and names export files that stay behind in the build folder. Own map or objcopy rules lock the output page only. Older HAL projects with their fixed flags at the end of the file are recognized. A test with real Arm GCC links printf with `%f` and sin, first with newlib and then with newlib-nano, and compares the BIN size with the report. While testing, printf turned out not to link in the STM32F401CC starter, because the linker script that all STM32 starters share does not define `end`. The C library heap option fixes that. New STM32 projects now have it on.
- **Project → Build Commands…**, `blinkwright build-plan` and MCP `build_plan` show what a build runs, with the compiler and linker calls of the last build. Tried with an STM32F401CC starter and a Zephyr application for the nRF52-DK.
- **Project → Export Firmware…**, `blinkwright export` and MCP `export_firmware` write HEX and BIN of any built program, with bootloader and extra images. HEX and BIN had the same bytes as those of `objcopy` for an STM32F401CC and as those of Zephyr for the nRF52-DK. The first version also exported unused bytes between two sections, and the test now has such a gap. An export with a bootloader was tested only with made-up parts.
- The engine now sends its last replies before it ends. Under load a client that asked for the end sometimes saw only a closed connection, in 1 of 64 runs before and 0 of 64 after the change.
- [Git](git.md) works in the window: colours and letters in the tree, bars beside changed lines, a panel with the commit, and tabs for changes, history and conflicts. The new crate `git` starts the program of the user. Nothing that a repository names runs before the user trusts it, and the tests check this with a hostile repository. The window asks for passwords, passphrases and new servers, and stores none of them. This was tested against an HTTP server and an `sshd` on the same Mac, with Git 2.54 and OpenSSH 10.5. HTTPS, servers on the internet, Windows and Linux were not tried. Pictures of the window showed that shortcuts got lost when a tab hid the editor with the cursor. This is fixed and has a test.
- `cargo xtask clean` removes `target/debug`, where Cargo keeps replaced builds, and packages from others are built without debug information. `target` had grown to 81 GB.
- Firmware size shows regions, files and symbols in the window, `blinkwright size` and MCP `firmware_size`. The status bar shows the regions after a successful build. The numbers matched the linker's own report for an STM32F401CC and `arm-none-eabi-size` for a Zephyr program. An ESP-IDF program was read, but its totals were not compared with `idf.py size`. Native captures at 960×600 covered all new pages, the size dialog in both themes and the status bar. No physical target was accessed.

- Memory regions now adds, moves and removes exact custom rules in supported STM32 starters. FLASH holds constants and writable banks hold NOLOAD buffers initialized by the application. The form shows a C declaration and warns about CCMRAM and DMA. The STM32F407VG Debug build placed a 32-byte buffer at 0x10000100 after .bss. The firmware binary contained both expected words at the .lookup FLASH address. Initialized RAM sections with custom startup copy or clear tables remain open.

- Build options opens on CMakeLists.txt for intact Arm starter settings. It edits optimization, debug information, warnings, LTO, definitions and ordered project include paths. The review shows the CMake commands, including header search order. Escape preserves the form from review. CLI and MCP produce matching drafts without writes. The standalone Arm test built Debug and Release with LTO and a header directory containing a space. It checked the Debug compilation database. Compact native captures at 960×600 covered custom sections, build options and review. No physical target was accessed.

- Both themes dim the editor behind dialogs. Memory regions keeps its overview, forms and review in one dialog. Back and Escape return one level. The review shows a summary and optional changed lines. Applying returns to the updated overview. Tests cover Escape, keeping entries on return, applying to the editor, Undo and stale files. Native captures at 960×600 covered light and dark themes. The overview before and after navigating the forms was pixel-identical. Map comparison also keeps the original map available. Native file picker interaction remains untested.

- The new STM32F407VG starter follows the STM32CubeF4 1.28.3 Discovery linker file. Six reviewed layouts and 27 starters. GUI, CLI and MCP support splitting RAM and selecting writable run regions for .data and .bss. The standalone Arm GNU test placed .data at 0x2001E000 in RAM2 with its load image in FLASH, .bss at 0x10000000 in CCMRAM, heap at 0x20000000 and stack at 0x2001D800. The linker map and vector checks are software evidence only. No physical target was accessed. Additional physical banks remain open.

- Heap and stack reservations are available from the starter memory.ld preview, CLI and MCP. The editor accepts the original STM32 sections and intact generated blocks. A standalone STM32F401CC placed a 1 KiB heap after static storage and a 2 KiB stack at 0x2000F800. A full-RAM reservation with a global variable failed the link-time overlap check. An F401RE HAL example built with zero heap and a 2 KiB stack. The GNU ld map preview counts execution ranges once per region and reports named reservations separately. Native captures at 960×600 covered Memory regions, Heap and stack and Linker map. No allocator, runtime stack measurement or physical board test was involved.

- Edit now offers Upload next to Debug. It uses the existing save, build and write action. Native macOS captures covered the wizard, editor and seven settings pages at 960×600 and 1440×886. A layout regression test checks that two-line options keep their height in a short scrolling list. Chip results show package, core and memory before catalog versions. No physical upload was attempted.
- All three HAL starters copy versioned HAL and CMSIS files into Drivers, including component licenses and the package manifest. Offline creation defers the copy to the first configure with a matching package. Standalone builds and vector checks passed on macOS with CubeF0 1.12.0 and CubeF4 1.28.3, including configuration with invalid external paths after copying. A migrated F401RE project built in Debug and Release. Its Debug binary matched byte for byte after moving the sources and Drivers to a path with spaces and rebuilding with an empty home directory.

- The main README now has a branded overview, screenshots, setup instructions, separate platform and hardware evidence, the architecture, and contribution guidance. The project owner's outlined black and white logos and app icon are in `assets/brand`. The desktop welcome screen loads the same icon, and `cargo xtask app` builds an unsigned local macOS development bundle in the ignored target folder. Its executable, Info.plist and ICNS resource were checked locally. Windows ICO and PNG resources are ready for future native packaging.

- Protocol +16 lists explicit visible CMake build/configure preset pairs in existing projects. Selecting one saves the command and explicit ELF or AXF path together. Nested profile output paths are checked so that the Debug and Release images cannot be selected interchangeably. The engine rejects profile changes during an active debug session, build or programming, and requires a successful build in that engine before programming after a change. CLI/MCP tests cover the permissions, image paths and programming guard using the emulator configuration. A temporary STM32F401CC project selected and built Release, then Debug, with both ELF files present in their respective folders. Other build options and durable image provenance remain open.

- Reserve range drafts insert a separate GNU ld MEMORY declaration into an unassigned gap and add link-time overlap and reviewed bank assertions. GUI edits retain undo and stale-file checks. CLI and MCP return the same draft. The standalone STM32F401CC test linked with vectors at 0x08004000 and rejected a BOOT region expanded into FLASH. Explicit section placement remains a separate editing task.

- Binary file viewing supports exact hex search in resumable 16 MiB windows and comparison of 256-byte pages. Search tests cover overlapping matches, read buffer and scan boundaries. Comparison tests cover unequal sizes and the CLI/MCP interfaces enforce workspace restrictions for observers. The GUI search runs in the background and keeps the original files read-only.

- Protocol +15 adds exact J-Link core device names and separate historical flash and debug check records on catalog results. The local J-Link library reported STM32H745ZI_M4 and STM32H745ZI_M7. STM32F401RE includes the recorded NUCLEO-F401RE test from Blinkwright +8. Regression tests cover exact chip identity, competing core names and failed or skipped checks. No new board was connected. Session-level multicore control and additional capability verification remain open.

- Locally approved build hooks now accept ordered program objects with working directory, timeout and failure policy. Existing single-program arrays still load. The CLI and MCP tests cover root isolation, stored configuration, and stage counts. Engine tests cover order, failure, cancellation deadlines and continuation within a failed stage. A temporary STM32F401CC project executed two before programs and one after program during a successful local build.

- GNU ld .map previews show memory regions and output section run and explicit load addresses. Comparisons show changed region definitions, section placements and byte differences. On macOS, the Debug and Release maps of the temporary STM32F401CC firmware reported 18 changes, including 28 more bytes in .text in Release. The installed Zephyr map reported separate RAM and FLASH addresses for initialized data. Two ESP-IDF maps also parsed. CLI and MCP agree in tests. Interactive placement and heap and stack analysis remain open.

- Protocol +14 records source versions, starter IDs and declared SDK build targets. The five reviewed STM32 starter layouts expose core and bank addresses; conflicting CubeMX records are retained and flagged for review. Local queries found CubeMX DB.6.0.190, J-Link 10.14, ESP-IDF 6.1.1 and Zephyr 4.5.1. Catalog and CLI/MCP tests cover missing versions, competing metadata and preview-only ESP targets. Core selection and flash/debug capabilities still need their own evidence.

- Linker previews show total assigned bytes and exact unassigned gaps for the reviewed banks. Regions such as BOOT or CONFIG that intersect a bank use its bounds. A draft rejects overlap and changes that move a mapped region outside the known ranges. Tests cover gaps, a completely unassigned bank, unknown parts and CLI/MCP agreement. A fresh STM32F401CC starter with an 8 KiB BOOT region and a 232 KiB FLASH region built with standalone CMake and Arm GNU on macOS. The preview showed two 8 KiB gaps; GNU ld reported 584 bytes used in FLASH and zero in BOOT. The summary describes MEMORY allocations; section placement, creation and enforcement of reserved areas and map file comparison remain open.

- New Project searches installed Nordic nRF52 targets in All and Boards. Selecting a result fills the board ID in the generic Zephyr application. A window test searches by chip and checks the board written to disk. The compact rendering shows all 13 local choices. A fresh thingy52/nrf52832 project compiled on macOS with Zephyr 4.5.1. No board was connected.

- 26 starters. New ESP-IDF projects for C2, C5, C61, H2, P4, S2 and S31 compiled locally with ESP-IDF 6.1.1. Checked sdkconfig and the ELF architecture of all seven. SDK checks read stable target declarations and SoC headers. Version detection also identified Zephyr 4.5.1. The generic Zephyr wizard suggests installed Nordic nRF52 board IDs and accepts custom input. A window test checks workspace isolation. Physical runs remain deferred.
- The memory editor shows assigned ranges for the five exact STM32 starter layouts. GUI, CLI and MCP check bank limits and alignment for memory.ld with a sibling project file. New templates enforce limits independently in GNU ld and print memory usage. An integration test increases a 256 KiB script to 512 KiB and verifies the standalone linker rejects it. Remaining work includes reserved areas, section placement and multi-bank maps.

- Protocol +13 adds CubeMX variants to chip search in project settings, CLI and MCP. A local query for STM32F401CCU found STM32F401CCUx, UFQFPN48, Cortex-M4, 256 KiB flash and 64 KiB RAM. Distinct packages stay separate. No memory bank or starter is generated from these totals. New Project still lists only supported starter targets.

- Project Build settings and CLI hooks configure one program per stage in local user settings. MCP reports enablement only. Tests cover ordering, errors, deadline, project isolation and literal arguments. Review scripts again when folder contents change. Multiple programs, configurable working directories and timeouts, and native Windows cancellation checks remain open.
- New STM32 projects can opt into GCC analysis for src/main.c from all three interfaces. A generated STM32F401CC Debug project linked on macOS and Arm GCC 16.2 diagnosed a deliberate null dereference (CWE-476) in a temporary copy. Whole-project checks and MISRA C profiles remain open.

- GUI, CLI and MCP preview Markdown, validated Intel HEX segments and simple GNU ld MEMORY blocks. Linker drafts preserve comments and check alignment, overlap and overflow. A window test covers undo and external changes. The shared HEX reader now rejects missing end records, overlaps and address overflow before programming. No flashing was tested.

- The wizard, CLI and MCP share validated STM32 and Zephyr creation options. On macOS a new STM32F401CC Release build with Os, two defines and ST-LINK selected produced ELF, HEX, BIN and map files. A generic Zephyr project compiled for nrf52840dk/nrf52840. No hardware was accessed. The compact settings screen was adjusted after inspecting the rendered image.
- New Project uses one four-step wizard. The start screen replaces the automatic first-run guide. Use `--welcome` to bypass last-folder restore. [Capture instructions](commands.md#creating-a-project) cover six native screens at 960×600 and 1440×900. A first pass found Enter closing the dialog and HAL selection failing to match its board. Automated checks cover search, confirmation and compiling a new emulator project without connecting. Native folder selection and pixel comparisons remain open.

- File type icons appear in the tree, tabs and quick open. A separate read-only viewer, `bytes` and MCP `read_binary_page` share file offsets and 256-byte pages. Automated tests cover bundled icons, opening without an editable tab, page boundaries and observer path restrictions. External opening uses OS associations for CubeMX, IAR and Keil. No external application was launched.
- Protocol +12 adds provenance to chip queries. Background discovery combines built-in names, CubeMX, Zephyr, ESP-IDF and optional J-Link. The local catalogs returned 1,686 visible STM32 part numbers, 13 Nordic SoC variants and 13 ESP-IDF header directories. These counts describe the installed files only. No target capability is inferred.
- Five empty STM32 projects share reviewed layouts with independent vector checks, including F401CC and F401CE. Generic Zephyr leaves the board and chip unset. See [feature work](delivery.md#feature-work-before-platform-acceptance) for the expanded backlog.

- Three STM32 HAL blink starters use local CubeF0 1.12.0 and CubeF4 1.28.3 packages. On macOS all three built via the CLI. All six NUCLEO variants built from standalone CMake projects in a path with spaces. ELF checks cover stack, reset and SysTick vectors. CubeF4 1.27.1 was rejected as expected. The F0 package was checked out in a temporary directory for these tests. No new board tests.

- New Project checks tools in the background. Install missing managed tools individually, cancel a download, follow vendor SDK instructions and check again. CLI `install --board ID` installs the managed subset. MCP `install_starter_tool` requires Modify and a missing versioned package ID. Tests cover a compiler path change, external-only templates, rejected package URLs and permissions. Vendor SDK installations still happen outside Blinkwright.

- The managed installer now locks each version across processes, restores the old directory after a failed rename and recovers a sole previous copy on retry. Unit tests cover contention and rollback. Installed and reinstalled Ninja in a temporary configuration folder on macOS and verified version 1.13.2. The full online package matrix remains untested.

- Unix compiler output readers now check for cancellation even when a detached tool retains stdout and stderr. The reproduction timed out before the fix. On macOS cancellation now returns while the helper still holds the pipes, programming remains blocked and a subsequent build succeeds. Detached tools can still run and write files. Flash jobs keep their original blocking readers.

- GUI and CLI bound unread events, reserve space for control traffic and report stream gaps. Client writers reject excess requests before sending them. GUI console and graph histories and CLI serial input have storage limits. The QEMU reconnect test assumed that Running preceded RTT output. It now allows intervening log messages, still verifies the first state and passed 20 consecutive runs.

- Zephyr board listing runs outside the debug worker. A CLI test holds a simulated west command open, queries engine status, checks duplicate rejection and retries after completion. The installed west returned three nRF52 DK variants. A new ESP32-C6 starter built with the installed ESP-IDF and produced c6.elf. SDK subprocess queries have a 30-second deadline and 4 MiB per output stream. Unix tests cover cancellation, inherited pipes and excessive output. Windows taskkill, pipe cleanup and detached processes still need native validation.

- Build and framework flash output readers cap individual lines at 64 KiB and parsed diagnostics at 2048 entries or 2 MiB of paths and messages per stream. The next valid line survives truncation. A Unix socket test stopped reading during 6000 build lines and accounted for every delivered or skipped line before the next reply. Ten consecutive repetitions passed locally.

- MCP bounds retained log text, partial lines, build output and recording payloads. A stream gap invalidates an active recording. Tests cover UTF-8 truncation and omission counts. The QEMU integration test cancels a recording and collects fresh samples on the same connection.

- Protocol +11 bounds serialized queues per connection and reports lost streaming events in order. Tests exercise 100,000 skipped events, byte limits, a second reader during overload, ignored calls after eviction and a new connection to a halted QEMU session. Unix writers have a timeout. Windows named pipes still need a native solution for blocked writes.

- CubeMX import is in preview. GUI, CLI and MCP check one root .ioc, require CMake and confirm the chip before creating settings. Tests cover ambiguous input, concurrent imports, permissions and GUI reload. On macOS, importing the [ST F401RE board file](https://github.com/STMicroelectronics/STM32_open_pin_data/blob/master/boards/A40_Nucleo_NUCLEO-F401RE_STM32F401RE_Board_AllConfig.ioc) alongside the Blinkwright HAL starter preserved all nine files and produced a firmware ELF. Full CubeMX generation is still untested.
- New Project, `starters --board ID` and MCP `check_starter` check local tools for each starter before creation. Tests compare CLI and observe-only MCP reports and exercise confirmation in the GUI. Discovery follows local settings and SDK conventions. It checks Cube firmware versions without executing tools or testing USB access.

- Protocol +10 adds build cancellation and a cancelled flag on build reports. The GUI, CLI and MCP use it. A regression test cancels the build started by Debug before any connection. Tests also cover a second client, descendants, cancellation notifications and a successful subsequent build. The Windows taskkill path needs a native run. Build cancellation also interrupts ESP-IDF environment export. A detached process can survive cancellation.

- Native J-Link connections and catalog queries now run in a separate process. Both Mac executables built. A CLI lookup returned STM32F407VG from the installed SEGGER library without opening USB. Tests cover invalid serials, malformed frames, child exit, blocked reads and writes, flash uncertainty and recoverable errors. No new physical results. Still measure throughput, normal disconnect, multiple probes, unplugging and crash recovery on hardware.

Follow the [delivery checklist](delivery.md) and [feature registry](features.md). Keep hardware results separate. The table above refers to previous board tests, not the new starters.

- The original ten [offline starters](commands.md#creating-a-project) are in preview. All ten built locally on Apple Silicon through Blinkwright. Fresh copies without blinkwright.toml also produced their ELF files directly with CMake, west and idf.py. The independent ESP builds selected esp32c6 and esp32 respectively. The generated QEMU demo stopped at main. CLI and MCP creation, permissions and collision handling have tests. The macOS GUI and CLI development binaries linked successfully. The original picker was replaced by the wizard above.
- Engine protocol +9 adds a project-independent handshake, 4 MiB requests, bounded input queue and synchronous deadlines. An incompatible engine stays alive. Probe reservations cover direct debug sessions and the USB handoff. The tests use simulated IDs. See the [ST-LINK programming decision](decisions.md) for the IAR and ST references. STM32 programming still uses CubeProgrammer with verification and now preserves failure details.
- Ambiguous applications and incomplete framework outputs no longer select the newest binary. The current engine rejects programming after a failed build. Durable build provenance, chip identity checks and stale outputs across restarts remain open.
- Editor, project and settings writers share atomic replacement. Recovery is in preview. Copies are local plain text with manual restoration. Test large files, cleanup and concurrent windows before promoting it.
- The macOS CI job builds four SDK-free Arm projects with CMake after removing blinkwright.toml. The exact build step passed locally. Missing QEMU, FreeRTOS test configuration or clangd fails the test step. Optional SEGGER, STM32CubeIDE and ESP emulator skips remain in the log. It has not run on hosted runners. Windows and Linux jobs require manual dispatch. Local cross-checks omit the GUI.

## Verification on Apple Silicon

All steps of `cargo xtask check` passed, run one by one. The workspace reported 376 passed and one ignored online package test. The Linux and Windows checks cover non-GUI targets only. Earlier checks also passed with the ESP32-C3 emulator fixture and both Cube packages available. The first concurrent probe test exposed a transient release failure. Explicit unlock on drop fixed the failure in 100 consecutive repetitions. No physical target was accessed for these tests.

## Next

1. Extend device metadata and connection capabilities with additional reviewed bank layouts and session-level core selection. Validate additional exact device, tool and probe combinations during the hardware phase.
2. Try Git with servers on the internet, and the password dialogs on Windows and Linux. Try the commit on the chip with real boards. Tell when CubeMX removes lines outside of `USER CODE`, and try its warning about lost code with real files. Extend the stack analysis to RISC-V, compare it with the stack of each task, and continue with heap analysis, file associations and analysis integrations in the [feature plan](delivery.md#feature-work-before-platform-acceptance). Continue SDK pins.
3. Defer distribution, native platform acceptance, detached Windows process tests and real board runs until the feature phase is complete.

## Deferred hardware and native acceptance

The [community validation plan](delivery.md#community-hardware-validation-and-ai-agents-future) tracks guided board and MCU tests with optional LLM assistance, shared GUI/CLI/MCP capabilities and reviewable evidence. This is future work. No new hardware results were recorded.

1. **Real boards**, in this order. Each needs a program, `blinkwright test-board --record`, fixes, and a commit.
   1. Adafruit ESP32 Feather (ESP-WROOM-32): J-Link at GPIO 12 to 15, and USB for its power and serial port.
   2. An own board with an ESP32-WROOM-32D: the same, if these pins can be reached.
2. **The window with a real board.** So far only the command line was used with them. The checks by hand in [hardware.md](hardware.md) belong to it.
3. **A look at the window together with the owner**: threads, timing, settings. It was built while the monitor was off.
4. Set what real boards have proven to `done` in `features.toml`.
5. Then the roadmap: registers of the other core of an ESP32, unlock a Nordic chip, both cores of an nRF5340, who halted or changed something, groups and search of registers, Kconfig of Zephyr and ESP-IDF, objects of an RTOS.

## Known problems

- If another debugger leaves an ESP32-C6 halted, its watchdog resets it, and the next connection takes 5 seconds.
- If a program on an ESP32 restarts the chip, breakpoints in its RAM can be lost. Those in the flash are set again.
- The three NUCLEO boards were tested before `test-board` had the check `fault`, and the F401RE and F446RE also before it stepped away from a breakpoint. Run it again when they are connected.
- The first 250 ms of text over SWO are lost if the program changes the speed of its core at the start.
- If several interrupts come at the same moment, SWO loses some of them. The chip has too little memory for more, and `timing` tells the number of gaps.
- The engine of the window ignores a normal request to end (SIGTERM). It ends by itself after the last client has left.
- Never tried: the window on Windows and Linux, ST-LINK/V3, ST-LINK/V2 as an own probe, an ESP32 with J-Link or ESP-Prog, the reset button of an ESP32 while debugging.

## The development computer

A Mac with Apple Silicon. `blinkwright doctor` lists the tools. Zephyr is in `~/opt/zephyrproject`, ESP-IDF in `~/opt/esp-idf`. Probes at hand: J-Link EDU, J-Link Plus, ST-LINK/V2. The program on every board may be replaced.
