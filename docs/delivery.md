# Delivery plan

[Status](status.md) records the current handoff. [Features](features.md) tracks individual functions and [hardware](hardware.md) records physical evidence. Keep all three in sync with this checklist. Tick a box only with evidence, record partial work and the next test in status, and keep failed or deferred tests visible. A cross-check never counts as a native run.

## Feature work before platform acceptance

Distribution, native platform campaigns and physical board runs are deferred. Keep automated software checks with each change.

- [x] Generate empty, pin-independent STM32 projects for reviewed layouts, an unbound Zephyr application and ESP-IDF chip projects. Keep board examples as optional overlays.
- [x] Discover chip names from local vendor databases, SDKs and probe libraries without requiring a probe.
- [ ] Record source and SDK version per device, package, core and memory bank. Keep naming, build, flash, debug and hardware evidence separate. Resolve conflicts explicitly. Never infer a linker layout from total RAM or flash size.
- [ ] Start with GNU ld MEMORY regions. Show origin, length, end, attributes and utilization. Check overflow, overlap, alignment, bootloader offsets and reserved areas. Preserve comments and unsupported expressions, offer a diff and undo, refuse stale writes. Follow with section placement, heap, stack, multiple banks and map file comparison.
- [ ] Add GUI build profiles and corresponding CLI and MCP configuration. Support ordered pre/post programs with argument lists, working directory, variable expansion, cancellation, timeout, log and failure policy. Require local trust before running project-supplied scripts. Never run on open. A failed hook must prevent automatic flashing.
- [x] Generate STM32 projects with preset selection, optimization, defines, debug probe and ELF/BIN/HEX/map outputs. Allow a custom Zephyr board ID.
- [x] Place exact custom sections for FLASH constants and uninitialized RAM buffers in STM32 starters. Review, move and remove rules.
- [x] Edit existing STM32 starter defines, include directories, optimization, debug information, warnings and LTO through GUI, CLI and MCP. Review the CMake commands and rebuild to update the compilation database.
- [x] Extend existing STM32 starter settings with linker options, map files and HEX/BIN export. Report flash and RAM by region, file and symbol in GUI, CLI and MCP. Generated builds stay usable outside the IDE.
- [x] Show what a build runs, with the compiler and linker calls of the last build. Export HEX and BIN with bootloader and extra images from any built project except ESP-IDF, in GUI, CLI and MCP.
- [ ] Show the compiler calls of a project that was never configured. CMake writes them only while it configures, so this needs a separate folder.
- [x] Connect Git with the firmware: commit on the chip, cost of changes, repositories for new projects, `blinkwright changes` and MCP tools. The chip part ran on the emulator only.
- [x] Add version control to the window: status, changed lines, commits of files and parts, branches, history, clone, pull, push and conflicts. See [git.md](git.md).
- [x] Add the Git functions for firmware, the command line and assistants. Ask for passwords in the window. Follow a terminal and correct submodules.
- [ ] Review what CubeMX changed. The window tells generated from own changes and warns about lost code. The groups and the warning about lines outside of `USER CODE` were seen with CubeMX 6.19. The warning about lost `USER CODE` places was not.
- [x] Show the stack by call path of Cortex-M and 32-bit RISC-V programs in GUI, CLI and MCP without running them. Compare it with the stack of each thread.
- [x] Add file type icons in the workspace, tabs and quick open. Inspect binary pages in GUI, CLI and MCP. Open vendor project files via OS associations from the workspace.
- [ ] Add accessible labels, source/preview switching, Markdown without active content, binary search and comparison, Intel HEX checksums, sparse addresses and overlaps. Preserve originals on save.
- [ ] Open .ioc and other text-based vendor files as source or in a user-selected application. Pass paths as arguments, check unsaved changes and review generated differences before refreshing CMake and clangd.
- [ ] Integrate external analysis using compile_commands.json. clang-tidy is integrated, with rule IDs, version and coverage. MISRA C is integrated through Cppcheck, with a choice of rules. Next are more of CERT C, and deviations with a reason and baselines. Do not bundle proprietary rule text or claim certification.

## Verified increments

- [x] Link reported J-Link core device names to catalog entries and show separate historical flash and debug outcomes for exact tested chip/probe combinations. Preserve date, tested version and skipped or failed checks.
- [x] Run multiple locally authorized hooks in order with per-program directory, timeout and continuation policy. Keep legacy argument arrays. Verify failure of either stage prevents a successful build.
- [x] Add an STM32F407VG starter with separate CCMRAM. Split RAM, place .data and .bss in writable regions and verify their linked addresses. Review edits before applying them and return to the overview without losing the dialog.
- [x] Place and resize heap and stack reservations in STM32 starter scripts through GUI, CLI and MCP. Check overlap at link time and show execution range coverage and named heap and stack sections in GNU ld maps.
- [x] Preview GNU ld map output sections and memory regions with execution and load addresses. Compare two maps including moved sections and byte differences through GUI, CLI and MCP.
- [x] Search binary files for exact hexadecimal patterns in bounded windows, including overlapping matches and boundary crossings. Compare 256-byte pages including differing file lengths, with observer path checks.
- [x] Declare reserved ranges in free numeric MEMORY gaps with overlap and reviewed bank bound assertions. A standalone STM32F401CC linker accepted the shifted vector table and rejected an overlapping BOOT region.
- [x] List and select explicit paired CMake build presets in existing projects. Save the command and explicit image path together, prevent selection during active debug/build/flash, and require a successful build in the current engine before writing after a profile change.

- [x] Record local CubeMX database, Zephyr, ESP-IDF and J-Link versions on catalog results. Expose available generators, stable ESP-IDF build targets, reviewed STM32 core and address ranges. Flag differing reference records and starter memory discrepancies. Compare CLI and MCP results.
- [x] Identify additional linker regions that intersect the reviewed STM32 banks, validate their edits, and report assigned bytes and unassigned gaps from MEMORY declarations. Test two separated allocations, an entirely unassigned bank, unknown targets and out-of-bank edits.

- [x] Build seven additional ESP-IDF starters with verified stable target metadata. Report local SDK versions and suggest nRF52 identifiers from Nordic board metadata in Zephyr workspaces.
- [x] Show assigned memory ranges for exact STM32 starter parts. Check them in linker drafts and independently at link time in new templates. Print the GNU ld usage report.

- [x] Preserve distinct CubeMX reference names, packages, cores and memory totals in catalog queries. Search by package, core or reference without turning a package name into a manual chip selection.

- [x] Run a locally approved program before and after a build, with literal arguments, cancellation, a deadline and failure propagation. Report enabled stages to MCP. Support the GCC analyzer on generated STM32 application main.c.

- [x] Preview passive Markdown and validated Intel HEX segments. Edit numeric GNU ld memory blocks with undo and stale-file protection. CLI and MCP return drafts without writing files.

- [x] [Generate three HAL blink projects](../crates/project/src/templates.rs). [Test all six NUCLEO variants](../crates/engine/tests/stm32.rs) with standalone CMake and inspect vectors. Enforce the package version and reject incorrect SDKs. Physical behavior remains unverified.

- [x] [Guide starter setup](../apps/gui/src/preferences/tools_view/starter.rs) with shared managed downloads, cancellation, vendor instructions and local rechecks. [Test CLI and MCP package selection](../apps/cli/tests/starters.rs).

- [x] [Protect managed package replacement](../crates/tools/src/install.rs) with per-version locks, rollback and recovery. Verify a fresh install and replacement using the official Ninja package on macOS.

- [x] [Cancel on Unix with inherited output pipes](../crates/engine/tests/session.rs) even after a helper creates its own session. Verify programming stays blocked after cancellation.

- [x] [Limit unread events](../crates/client/src/events.rs), request queues, console history, graph points and CLI serial input. Unit tests cover overload, repeated timestamps and UTF-8 boundaries. Long hardware runs remain open.

- [x] [Limit SDK subprocess queries](../crates/engine/src/discovery.rs), support cancellation during ESP-IDF environment export and [keep the engine responsive during Zephyr discovery](../apps/cli/tests/debugging.rs). Verified on macOS.
- [x] [Bound MCP log history and sample storage](../crates/mcp/src/history.rs). Test incomplete recording handling, interruption and subsequent recording with the emulator.
- [x] [Bound build lines and diagnostics](../crates/engine/src/build.rs). Verify that a stalled Unix socket accounts for 6000 build lines and still answers a request.

- [x] [Reserve per-client queue space](../crates/engine/src/outbox.rs) for replies and state changes. [Test slow client eviction](../crates/engine/src/worker.rs) and [reconnection to QEMU](../crates/engine/tests/session.rs).

- [x] [Cancel compiler process groups](../crates/engine/tests/session.rs) and suppress automatic programming. Exercise [the GUI action](../apps/gui/src/workbench_tests.rs) and [MCP cancellation of CLI and assistant builds](../apps/cli/tests/assistant.rs) on macOS. Test Windows tree termination on a native runner later.

- [x] [Supervise native J-Link helpers](../crates/probe-jlink/src/transport.rs) with bounded frames, timeouts, process cleanup and explicit reconnect after failure. [Test the child entry point](../apps/cli/tests/jlink.rs) without USB.

- [x] [Coordinate probe reservations](../crates/engine/src/open.rs) across processes using simulated IDs. Repeated the contention and abrupt-exit tests 100 times on Apple Silicon. Hardware handoff tests remain below.
- [x] [Bound incoming requests](../crates/engine/src/server.rs), [expire synchronous callbacks](../crates/client/src/lib.rs) and check the protocol without shutting down an incompatible engine.
- [x] [Reject ambiguous generic images](../crates/project/src/build.rs), missing framework application metadata and [writes after failed builds in the current engine](../crates/engine/tests/session.rs).
- [x] [Replace files atomically](../crates/storage/src/lib.rs) and [test recovery copies](../apps/gui/src/workbench_tests.rs) without overwriting the original source.
- [x] [Generate seven offline starters](../crates/project/src/templates.rs). [Test CLI and MCP creation](../apps/cli/tests/starters.rs), including permissions and preservation of existing files. Build all seven locally with and without Blinkwright and stop the generated emulator demo in main.
- [x] Prepare the [CI workflow](../.github/workflows/check.yml). Hosted runs, native acceptance and release artifacts remain open.

## 1. Reliability and portability

- [ ] Enforce crate boundaries. Keep the engine as sole target owner and expose operations to GUI, CLI and MCP. Separate device, board, framework, compiler, build, probe, protocol and programmer data. Declare per-session capabilities, including live access, breakpoint and watch limits, SWO, RTT, trace and cores.
- [ ] Coordinate physical probes across projects through driver handoffs. Test two processes, abnormal exit, several probes, multiple clients and reconnection.
- [ ] Verify the isolated helper against incompatible libraries, simultaneous probes and physical disconnects. Measure step latency, watch rate and SWO throughput. Evaluate ST-LINK isolation separately.
- [ ] Bound synchronous waits, request sizes and queue memory. Separate telemetry from replies. Handle cancellation, blocked subprocess trees, recovering sessions, version negotiation and updates with active clients. Record who changed state and recent commands without secrets.
- [ ] Resolve firmware deterministically, including profiles, target, build provenance, memory layout, image sets and device identity. Reject ambiguous or stale writes. Require explicit recovery after interrupted flash. Test a failed build with a previous ELF.
- [ ] Preserve unsaved edits after a crash. Atomic saves, external changes, project trust before running tools, diagnostic export and opt-in crash reports.
- [ ] CI with locked dependencies, formatting, clippy, unit and required emulator suites. Native GUI builds and startup on macOS, Windows and Linux. Report missing test prerequisites.
- [ ] Test GPUI performance on large projects, graphics, native menus, international keyboards, shortcuts, accessibility, DPI, multiple displays, USB, serial and child processes.

## 2. First run

- [x] [Check local tools](../crates/client/src/setup.rs) before creating files in the window, CLI and MCP. Show vendor links and available package sizes.

- [x] Welcome screen, recent folders, open/import, board examples, emulator shortcut and four-step creation wizard. Capture native onboarding screens at two sizes and test creation and first build.
- [ ] Show connected hardware and suggest boards only when identification is reliable. Add visual comparisons for both themes and verify the native directory chooser.
- [ ] Shared templates for GUI, CLI and MCP. Choose board or chip, framework, language, template, toolchain, debugger, name and location. Validate before writing, preserve user files, and build outside Blinkwright.
- [ ] Show required tools, versions, download sizes, disk space and terms before installation. Support side-by-side versions, project pins, checksums, offline cache, resume, rollback and repair.
- [ ] Cover Arm GNU, LLVM, CMake, Ninja, clangd, QEMU, Zephyr SDK, nRF Util / nRF Connect SDK, ESP-IDF with Python and OpenOCD, STM32Cube packages, CubeMX, CubeProgrammer and J-Link. Review redistribution separately for each.
- [ ] Debug and release profiles, multiple hardware configurations, multi-project workspaces, settings import/export and portable mode.

## 3. Firmware and hardware matrix

- [x] Inspect a single CubeMX .ioc and import an existing CMake project after chip confirmation in GUI, CLI and MCP.
- [ ] NUCLEO-F031K6, F401RE and F446RE. Bare metal and HAL, empty, blink, UART, timer and FreeRTOS. Validate complete vendor-generated projects, launch CubeMX, regenerate safely, refresh CMake and clangd. Keep pin and clock configuration in CubeMX.
- [ ] nRF52 DK. Zephyr, nRF Connect SDK and minimal bare metal. Empty, blink, UART, BLE central/peripheral, GPIO interrupt and low power.
- [ ] ESP32-C6 Feather and original ESP32 Feather. ESP-IDF hello, blink, Wi-Fi station/AP, BLE, tasks, deep sleep, menuconfig, monitor and build system version tests.
- [ ] Evaluate internal STM32 RAM loaders with explicit device allowlists, range checks, erase geometry, verification and recovery. Keep CubeProgrammer available. Never retry a failed write with another backend automatically.
- [ ] Physical acceptance deferred. Create, build, program, verify, break, inspect, step and reconnect from each client. Repeat missing NUCLEO fault and breakpoint checks. Cover standalone ST-LINK/V2, V3, J-Link, ESP-Prog, custom ESP32 board, reset during debug and cable loss. Run 100 connection cycles and eight hours of live acquisition with memory measurements.
- [ ] Extend the catalog after validation, including RP2040/RP2350, NXP, Silicon Labs and Renesas.

### Community hardware validation and AI agents (future)

Treat the IDE and the agent tools as equal ways to develop firmware. A contributor should be able to validate a new board or MCU with or without an LLM. Defer physical runs until the hardware phase.

- [ ] Extend `test-board` into a shared workflow for the GUI, CLI and MCP. Let contributors describe a board, MCU, revision, probe, wiring and SDK. Generate a reproducible test plan from available capabilities and show missing prerequisites.
- [ ] Start with a read-only inventory. Explain which steps reset the device or overwrite firmware and require explicit consent before those steps. Enforce the same permissions for agents. Support cancellation, time limits and recovery guidance.
- [ ] Provide structured results for each check with tool versions, expected and observed behavior, logs, and reasons for failures or skips. Let an agent suggest next steps and prepare a minimal reproduction. Preserve the actual observations separately from its interpretation.
- [ ] Export a local, reviewable report and issue or pull request draft. Redact secrets, paths and serial numbers. Never upload automatically. Require maintainer review before updating hardware evidence for the exact tested combination.

## 4. Professional features

- [ ] Complete the open entries and validate previews in [the generated roadmap](roadmap.md). Include editor recovery, split view, [Git](git.md), terminal, imports, memory analysis, offline snapshots, register groups, live plots, serial recording, trace timeline, RTOS objects, multicore, RISC-V coverage, power and instruction trace. Distinguish ESP RISC-V support from general support.
- [ ] Review threads, timing and settings visually. Exercise MCP with several assistants, permission levels, attribution and concurrent manual debugging.

## 5. Public release

- [x] Choose the licence, MIT OR Apache-2.0, and add its texts, CONTRIBUTING and SECURITY.
- [ ] Audit firmware and vendor assets. Add system and USB requirements, a user guide and an inventory of components with their licence texts, which the packages must contain.
- [ ] When the repository becomes public, switch on private vulnerability reporting on GitHub, which SECURITY names.
- [ ] Package GUI and CLI. Signed and notarized macOS Apple Silicon DMG, signed Windows x64 MSI or EXE, Linux x64 AppImage and deb. Evaluate Intel Mac and ARM64 Linux/Windows separately.
- [ ] Verify checksums, signing, clean install, first run, upgrade, signed updates, rollback and uninstall on clean native machines. Separate hardware runners. Beta before stable release.
