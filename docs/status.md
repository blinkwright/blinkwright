# Status

Last change: 21 December 2026. Update this page at the end of each piece of work.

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

`cargo xtask check` passed with the ESP32-C3 emulator fixture and both Cube packages available. The workspace reported 297 passed and one ignored online package test. The Linux and Windows checks cover non-GUI targets only. The first concurrent probe test exposed a transient release failure. Explicit unlock on drop fixed the failure in 100 consecutive repetitions. No physical target was accessed for these tests.

## Next

1. Extend device metadata with versions, bank layouts, core selection and separate build, flash and debug capabilities.
2. Extend linker editing, build profiles and hooks, editor previews, file associations and analysis integrations in the [feature plan](delivery.md#feature-work-before-platform-acceptance). Continue CubeMX change review, SDK pins and memory bounds.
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
