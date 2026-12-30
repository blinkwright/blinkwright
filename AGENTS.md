# Guide for contributors and AI assistants

Blinkwright is an open-source IDE for microcontroller firmware, written in Rust. Read this page first, then [docs/status.md](docs/status.md), which tells where the work stands and what comes next.

## Where to find what

| Question | Place |
| --- | --- |
| What is done, what comes next, known problems | [docs/status.md](docs/status.md) |
| How it is built, where new code belongs | [docs/architecture.md](docs/architecture.md) |
| Why something is as it is | [docs/decisions.md](docs/decisions.md) |
| How version control works | [docs/git.md](docs/git.md) |
| Every function and its state | `features.toml`, shown in [docs/features.md](docs/features.md) |
| What was tested on real boards | `hardware.toml`, shown in [docs/hardware.md](docs/hardware.md) |
| How a release is made | [docs/release.md](docs/release.md) |
| How to use it: window, commands, project file, MCP tools | [docs/commands.md](docs/commands.md) |
| What assistants of our users read | [skills/blinkwright](skills/blinkwright/SKILL.md), and `crates/assistants/guides` |
| What other tools do, and sources | [docs/research.md](docs/research.md) |
| How to take pictures of the window | [docs/pictures.md](docs/pictures.md) |
| Programs to test with | [firmware](firmware/README.md), and `projects.toml` for those of others |

## Goals

- Fast, simple and clear. It is not a copy of VS Code, and it has full debugging like IAR, Keil and STM32CubeIDE.
- Official software of the vendors first, and as few other projects as possible. probe-rs is not used.
- macOS, Windows and Linux. Every function works in the window, on the command line and over MCP.
- Everything in the repository is in English.

## Commands

```bash
cargo run --release -p gui -- firmware/demo     # the window
cargo build --release -p cli                    # target/release/blinkwright
cargo xtask app                                 # local macOS development app with icon
cargo xtask package                             # package of this system in target/package, see decisions 27 and 29
cargo xtask check                               # before every commit
cargo xtask features                            # after a change of features.toml
cargo xtask hardware                            # after a change of hardware.toml
cargo xtask boards                              # compares the lists of boards, and of the versions of ST's drivers, with their makers
cargo xtask projects                            # opens and builds real projects from GitHub, see projects.toml
cargo xtask clean                               # when target/debug takes too much space
blinkwright -C firmware/boards/f446re test-board   # tests a real board
```

`cargo xtask check` runs the format, clippy, all tests, and compiles for Windows and Linux. Tests with the emulated chip are skipped without QEMU.

## Rules for the code

- The engine owns the chip. The window, the command line and the MCP server only send requests and follow events. Replies and events can arrive in either order.
- A new request goes into `requests!` in `crates/api`, and is answered in `crates/engine/src/worker.rs`. Raise the number in `VERSION` of `crates/api` when the protocol changes.
- Code for one vendor stays in its `probe-*` crate. `crates/probe` has what all share.
- Short functions, clear names, few comments that say why. No warnings. `unsafe` only for vendor libraries and where the standard library lacks a system call, with a reason.
- Nothing may be right only because something else takes long enough. Wait for a condition that the chip or the program tells, and take a time only as the limit after which an error is shown. What works on a fast computer must work on a slow one, and on each system.
- Error messages tell the user what to do next.
- A bug gets a test that fails without the fix. If only a real chip shows it, add a check to `apps/cli/src/board_test.rs`, and see it fail there with the old code.
- No code that goes around an error of another program. First find out whether Blinkwright uses it wrongly: read its documentation, and its source if it is open. If the error is its own, prepare a pull request for its repository if it has one, and write it here under *Known problems*. Whoever maintains Blinkwright decides whether it is sent. See [decision 57](docs/decisions.md#57-no-code-around-the-errors-of-others).
- A test with a program of others uses the real one. A stand-in that answers what our code expects proves only itself.
- What debugs chips is proven on a real board. Tests with the emulated chip are for what is essential, so do not add one for what a board can show.

## Rules for the window

The interface is what makes Blinkwright better than other IDEs, so clarity comes before everything else.

- Two people use each page. A beginner needs one clear next step, a safe default and no unknown word without an explanation. A professional needs versions, paths and commands one click away, and no step that cannot be skipped. Walk through a new page as both.
- Whatever a project needs, such as a compiler, a package or an SDK, can be installed from the window. Never end with "open a terminal".
- The user must understand a dialog without reading all of it. Ask with `Question` in `apps/gui/src/question.rs`: old and new value large, what is lost in red with an icon, then warnings, then the way back.
- Only one dialog can be seen, also when it asks something. Open each with `open` or `open_alert` of `apps/gui/src/pages.rs`: a dialog above another takes its place and has a Back button. Clippy refuses any other way.
- A new page is made with `Page` from the same file: a sentence that tells how things stand, then the content, and the one next step at the bottom right. Paths, versions and technical names go under Details, which stays open for those who opened it. After an action, the page offers what comes next. `images_view.rs` is the example.
- What stands first in a long list is counted from what is installed, never written down by name. See [decision 37](docs/decisions.md#37-the-order-of-boards-is-counted).
- A field or a switch needs a contrast of 3 to its background, and text 4.5. Colours come only from `theme.json`, and a state is never told by its colour alone.
- A headline says enough to decide, and one short sentence below it explains. Never write a paragraph of equal grey text.
- Warnings and errors use `note` or `notice` from the same file, not only coloured text.
- What the user looks for has the strongest contrast. Grey is for names and hints that can be skipped.
- A button says what it does. It is red only if something is lost, and then Enter does not choose it.
- The colour of the main button belongs to the next step, and there is one at most. `Close`, `Cancel` and `Back` never have it.
- A button has no dots at its end. They stay in menus.
- What is going on, such as reading or installing, has the turning hourglass of `apps/gui/src/busy.rs` and no dots: `busy` or `working` for a line, `Page::busy` at the bottom of a page, `Tone::Busy` for a note.
- Only a button of the kinds in `Act` of `pages.rs` has an icon beside its word: add, build, choose a file, install, remove, open a website. A new kind goes there first. What stands in each line, such as `Change size`, has none, except `Remove`.
- Look at a picture in the dark and in the light theme before it is done.

## Rules for the documents

- A function is `done` only with a proof that `features.toml` names: a test that runs by itself, a picture, a script or workflow of GitHub, or a check on a real board. For a board, the newest result of this check in `hardware.toml` must have passed. A test with `#[ignore]` is no proof. What debugs real chips stays `preview` until it was tested on them.
- Never write that something works on a chip or probe that was not tested.
- Documents are part of the work. A change is finished only when the pages that it touches are true again, in the same commit:

  | What changed | What to update |
  | --- | --- |
  | Anything that users notice, also a corrected error | `CHANGELOG.md` under *Next*, in their words. Add this heading above the newest version if it is missing |
  | A function, or its proof | `features.toml`, then `cargo xtask features` |
  | Work of the roadmap is finished or added | `work` of the step in `features.toml`, then `cargo xtask features` |
  | A test on a real board | `hardware.toml`, then `cargo xtask hardware`, and the boards in `docs/status.md` |
  | A system was tried, a problem is known or solved, other work comes next | `docs/status.md` |
  | A command, an MCP tool, a setting, or what the user does in the window | `docs/commands.md`, and the guides for assistants in `crates/assistants/guides` if it belongs to one of their tasks |
  | The window looks different from the pictures of the README | The pictures, see `docs/pictures.md` |
  | A crate, a rule between crates, the protocol | `docs/architecture.md` |
  | A choice with a reason, or one that is no longer true | `docs/decisions.md` |
  | How releases are made or signed | `docs/release.md` |
  | Version control | `docs/git.md` |
  | A trap that cost time | *Learned the hard way* on this page |

- Before a commit, search the documents for the names of what changed, and correct or remove what is no longer true. Also remove "not tried" and "planned" when it was done.
- `README.md` says what Blinkwright is and how to begin. What changes often, such as lists of boards, versions, results and limits, stands only in `docs`, and the README links to it. Change it only if the start, the main functions or a link changes.
- Each fact stands in one place. Other pages link to it.
- `docs/status.md` is for users and stays short. What was changed belongs in the commit message.
- The repository is written for everybody. Leave out names of people, what stands on your desk, business plans and notes about how the work went.
- Do not edit `docs/features.md`, `docs/roadmap.md` and `docs/hardware.md`. They are generated.

## Learned the hard way

- The emulator hides what only real chips do. An STM32F4 switches its bus off while it sleeps, and then every read returns old bytes without an error. See `crates/probe/src/sleep.rs`.
- Even with its bus kept on, about 3 of 10000 words read while an STM32F4 fell asleep or woke up were zero. Only `DBG_SLEEP` prevents that. A check of memory needs thousands of reads to find such errors.
- The option registers of an STM32F4 read as zeros or as the word before while its bus is off, also after a reset by the watchdog, which cancels a halt too. Written back, zeros mean read protection. Read them only through `crates/probe/src/option_bytes.rs`, and let ST's program write them.
- STM32CubeProgrammer ends without an error if `-ob` names an option that it does not know, and has one name for each write-protected sector, such as `WRP3`. See `names_for_st` in `crates/engine/src/option_plan.rs`. In its files, the STM32F1 has other widths for reading than for writing.
- STM32CubeProgrammer clears the breakpoints in the chip when it changes option bytes. What gives the probe to a program of a manufacturer calls `forget_points` of `crates/engine/src/session.rs`, and then sets them again. QEMU keeps them, so only a board shows it.
- The function `JLINKARM_GetEmbeddedFWString` of SEGGER's library wants the whole text of the firmware, with `compiled` in it. With the name of the probe alone it answers -1, as if it had none. It has none for an ST-LINK that was turned into a J-Link.
- The ST-LINK/V2-ISOL has GND only on pins 12, 18 and 20. On pin 4, which is GND on an ST-LINK/V2, it measured between 0.2 and 3.2 V, and the chip answered now and then.
- In ST's files, newer families have a list of option bytes for each variant of the chip, some conditions name an address inside of a word, and the STM32G0B1 has two names mixed up. The test `no_file_of_st_offers_what_is_for_ever` looks at each variant as a new chip: run it with `--nocapture` after each new version of STM32CubeProgrammer.
- SEGGER's library removes the write protection of an STM32F4 without a word when it erases, and already when it connects if it may unlock the chip. See `open_to_erase` in `crates/engine/src/worker.rs`. It also keeps old flash in a cache, which only its command `InvalidateCache` empties.
- In an STM32F7 also the registers of the core are lost while it sleeps, so not even a halt arrives. A single access from the computer nearly never meets it awake. `BusClock::wake` lets the probe repeat it a few hundred times, and trusts only a word that differs from the one before.
- The first Cortex-M7 (r0p1, as in an STM32F746) enters an interrupt that was already waiting when it halted, even with `C_MASKINTS`, PRIMASK or the interrupt switched off. `step` in `crates/probe/src/cortex_m.rs` lets it end and steps again.
- While a program reads a slow external memory all the time, an STM32F7 lets no access of an ST-LINK through above 950 kHz. The driver slows down by itself.
- SEGGER's library runs in a helper, which is the same program started again. A small program of your own that calls `engine::chips` or opens a J-Link must therefore answer `engine::JLINK_HELPER` first, as `run_engine` in `crates/client` does. Otherwise it starts itself without end.
- If the core does not answer at once, SEGGER's library resets the chip and still reports success. What must happen before that goes through `Raw` in `crates/probe-jlink/src/raw.rs`.
- An STM32C5 answers with zeros while its program sleeps, and a program can crash while it is read. `DBG_SLEEP` alone does not help, although the reference manual says so. The clock of LPDMA1 does. A Cortex-M33 has no addresses for single bits, so the core is halted once to switch it on.
- STM32CubeProgrammer with `mode=HOTPLUG` shows zeros as option bytes, without an error, if an STM32C5 sleeps. Before a change, connect with `mode=NORMAL`, as `crates/probe-stlink/src/programmer.rs` does.
- Read the reference manual and the errata sheet of the chip before trying things on it. ST's website lets `curl` load them, and `pdftotext` makes them searchable. Then let the chip confirm what they say, with a reset before each try: what ran before changes the result.
- SEGGER's library cannot write an RP2040 through its second core (`RP2040_M0_1`). It answers with the code -1 and leaves the program on the first core stopped. See `needs_first_core` in `crates/probe-jlink/src/driver.rs`.
- A core that is reset and halted still tells the reason of its reset as if it had crashed. Ask why a core stopped only after it ran, as `ran` in `crates/probe/src/pair.rs` does.
- After `multicore_reset_core1` in a program, SEGGER's library reaches the first core of an RP2040 through the connection to the second one, without an error. `reaches_its_core` in `crates/probe-jlink/src/driver.rs` asks `CPUID` of the SIO. Let the second core run before the first, or that reset meets a core that the library still believes to be halted, and it hangs.
- Closing a connection lets its core run. The second core of an RP2040 then reads the flash while it is written, and the next program crashes before `main`. `without_second_core` in the same file keeps it in reset. Test with two different programs in turn, because the same one is not written twice.
- Without `-icount`, the timers of an emulated Arm chip go on between two single steps, and on a slow computer a step to the next line never leaves an interrupt. `crates/probe-emulator/src/lib.rs` sets it. Espressif's QEMU does not have it. A test that counts what comes in a fixed time still fails on a slow computer: wait until enough has come.
- `__StackLimit` of the Pico SDK is the end of the heap, not of the stack: the stack of the second core lies above it.
- A halted core of an RP2040 stops the timer for both, unless `DBGPAUSE` is changed. A program that waits on the other core is not broken.
- The STM32F0 keeps its bus on while it sleeps. Other families were not tried.
- A Cortex-M0 cannot read words from addresses that are not aligned, and does not tell why it crashed. `crates/engine/src/fault.rs` finds the reason from the instruction.
- A core does not step away from an address with a breakpoint. The J-Link library and QEMU take care of it, the ST-LINK does not. Step only through `Session::step_core`.
- J-Link's library lets a program crash without stopping, and each reset by the library switches off what stops the core. `reset_and_halt` in `crates/probe-jlink` sets it again.
- An nRF52832 answers the debugger with zeros where no memory is, without an error. The program itself crashes there.
- SysTick of an nRF52 stands still while the core sleeps, but not while a debugger is connected. A program that takes its time from it works only with the debugger. Look at the serial port after `detach`.
- On an nRF54L the program itself keeps the debug port open after a reset, in `SystemInit` of Nordic. A program without that code may lock the debugger out until the whole chip is erased. Test with a program of Zephyr, and look for `nrf54l_handle_approtect` in it before writing.
- A reset of an ESP32-C6 clears its breakpoints, but OpenOCD and the emulator keep them in their lists. `insert_again` in `crates/probe-esp` sets them again, also when the program restarts the chip.
- About 0.28 s after a reset, `recalib_bbpll` of ESP-IDF switches the clock of an ESP32-C6 off for a moment, and its USB port needs it. If the core is stopped there, the port is dead until the watchdog of the chip resets it after about 8 s, or until the cable is pulled if the debugger has switched the watchdog off. Espressif wants `CONFIG_ESP_SYSTEM_BBPLL_RECALIB` only with bootloaders older than ESP-IDF 5.2, so our projects have it off. The ESP32-S3 and H2 have the same code, but were not tried. Test connections right after a reset, and many of them.
- An Xtensa core reads the memory for the debugger. While an ESP32 has the cache of its flash off, as at its start or while it writes there, a read of the flash returns `0xBAD00BAD` and the program crashes with "Cache disabled but cached memory region accessed". For about 0.6 s after a reset, the bootloader has the cache on, but not yet the pages of the program: a read then returns the same value without a crash. So `with_flash` in `crates/probe-esp` asks for the cache and for `vecbase` first, and waits. Only tried with the ESP32, the S2 and S3 have other registers for it.
- An ESP32-C6 also crashes if its flash is read through the bus while its cache is off, although the core does not stop for that read. That is so for a fraction of a millisecond at a time, about a dozen times in the first 70 ms after a reset, once more after 0.28 s, and whenever the program writes its flash. ESP-IDF says in `cache_ll.h` that no register tells it, but the code of the ROM shows one: bits 0 and 1 of `0x600C8004`. Until the program has set `mtvec`, the flash also shows the pages of the bootloader. So `with_flash` in `crates/probe-esp` halts the core, asks both, and then reads. Each halt through OpenOCD takes about 0.02 s, so it lets the program run for as long in between. Otherwise the program never gets through its start. The ROM of the C2, C3 and H2 sets the same bits, at `0x600C4004` in the first two, but they were not tried. The RAM can be read at any time.
- To find what depends on the speed of the computer, let the driver sleep for 20 ms before each command and run `test-board`. With an ESP32, that showed that breakpoints in the RAM were set too late for code that runs once at the start of the program, because the driver only looked now and then whether the bootloader had loaded it. Now the core stops at the entry of the program by itself, see `wait_at_entry` in `crates/probe-esp`. A unit for that is always free: before the entry, no code of the program runs in the flash.
- Just after a reset, an ESP chip shows wrong bytes where the program will be, so what stands under a breakpoint in the flash cannot be read there. `flash mdb` of OpenOCD reads it with code of its own, in whole words only. See `read_past_cache` in `crates/probe-esp`.
- When OpenOCD connects to a RISC-V chip, it asks for the registers `vlenb` and `mtopi`. An ESP32-C6 has neither, and loses `a0` of the program over it: while a direct command reads a register of the core, the debug module keeps its own address, `0x20000000`, in `a0`, and if the command fails, it does not put the old value back. The same read by a small program in the debug module does no harm. So each connection changes `a0` of a running program, also with OpenOCD alone. It shows best in the 0.2 s that ESP-IDF waits at its start if it sees a debugger, in `init_cpu` of `cpu_start.c`: they become up to 7 s, and `attach-memory` of `test-board` fails. With [our correction](https://github.com/espressif/openocd-esp32/pull/411) of OpenOCD, it passed. To find such errors, write known values into the registers, let the program wait in a loop, and connect again. Use `riscv dmi_write` for that, because OpenOCD has copies of the registers that hide what the chip does.
- An idle ESP32-C6 waits in its RAM nearly all the time, so the place of the core does not tell whether the program has started. `mtvec` does: it leaves the ROM when the program begins. See `has_started` in `crates/probe-esp/src/lib.rs`.
- The commands `resume` and `step` of OpenOCD are for a `break` that stands in the program itself, and go on behind it. After a breakpoint in the memory of an Xtensa core, that leaves out an instruction, and the program crashes later. GDB asks in another way, and `crates/probe-esp/src/gdb.rs` does the same. Not each instruction shows it, so `busy-breakpoint` of `test-board` stops at many lines.
- Espressif's OpenOCD writes a breakpoint into the flash only if it is asked for one of the core (`bp … hw`, or `Z1` of GDB) and no unit is free. Without `hw` it takes the place for RAM: an ESP32 refuses the write, and an ESP32-C6 crashes with "Cache error". A trial with OpenOCD alone showed the same crash, because it asked in the same wrong way. So such a trial must ask as GDB does.
- OpenOCD waits with breakpoints in the flash of an ESP32 until the program goes on, because GDB removes and sets all of them at each stop. This waiting has an error, also with GDB alone: set eight, stop at one in the middle, `delete` and `continue`. OpenOCD then leaves the last one in the flash, and writes zeros where the core stands. Blinkwright leaves breakpoints in place, so `connect` in `crates/probe-esp` switches the waiting off with `esp disable_lazy_breakpoints`. The answer to `bp` then also tells whether it was written.
- To write the flash, OpenOCD loads code of its own to the start of the RAM. A breakpoint of the core that stands there stops it, with `Failed to get flash maps: (0x8000)`. So a breakpoint in the RAM gives its unit away first, see `insert_in_flash` in `crates/probe-esp`. And a program of an ESP32-C6 that began without a debugger protects its RAM, and crashes from that code. Ask `esp32c6_memprot_is_enabled` first, as Espressif's own script does for GDB.
- Do not kill the engine while it has breakpoints in the flash of an ESP32: once, a sector of 4 kB was empty afterwards, and the program crashed at each start. Let a script use `break clear` and `detach` first. `blinkwright memory compare` finds such a place, and writing the program again repairs it.
- OpenOCD needs up to 0.4 s for each breakpoint in the flash that it removes when it ends. If it is stopped in between, its code stays in the RAM and the program stands still. `drop` of `Esp` removes them before.
- OpenOCD halts the chip when GDB connects if the event `gdb-attach` is empty: it then takes `halt 1000`. A comment as its content keeps the program running. Its GDB server also stands still until somebody sends `+`, and removes all breakpoints when a connection begins.
- While the program runs, OpenOCD sends each of its messages to GDB too, also the answers to commands on its Tcl port. If about 500 kB of them are not read, it closes that connection, and the program stays halted when it should go on. GDB reads all the time, and so does `collect` in `crates/probe-esp/src/gdb.rs`. Only a RISC-V chip showed it, because its memory is read while it runs.
- ESP-IDF prints no crash on the serial port after a debugger was connected. To test the monitor, let the program crash by itself.
- A SoftDevice of Nordic stops the program if something writes to its peripherals, also if it was the debugger. It enters its fault handler with 0x1001. See `unwatched` in `crates/probe/src/swo.rs`.
- The trace unit (ITM) of a Cortex-M stays on after a session and after a reset. If nobody takes its text, a program that prints over SWO waits forever. `swo::stop_left_over` in `crates/probe` switches it off.
- An ST-LINK that is shared through ST's server keeps a session for each program. Without its own `ENTER`, a program gets 0x30 for each access, and without `EXIT` its session stays also after it ended. An ST-LINK/V2-1 has ten, answers 0x31 to the next, and only pulling the cable helps. So end programs that share a probe in order, also in tests. ST's server leaves old bytes behind the serial number. See `crates/probe-stlink/src/shared.rs`.
- An ST-LINK takes no command while an answer is left in it, and no answer arrives after a stall until `clear_halt`. But `clear_halt` without a stall loses the next answer. See `crates/probe-stlink/src/usb.rs`.
- SEGGER's library erases a locked chip when it connects, if its windows are switched off: it answers its own question with yes. `answer_unlocking` in `crates/probe-jlink/src/library.rs` says no. Set before the probe is open, the function never returns.
- The J-Link of an nRF52-DK stops and leaves the USB port, until its cable is pulled, if its serial port gets data faster than the wires carry it. Newer boards do not show it. `Port::send` in `crates/serial` keeps the pace, so write to a port only through it.
- The serial port of a J-Link on a Nucleo board ignores the number of data bits, and passes the parity on as the eighth bit. `open_as` in `crates/serial` removes it.
- The library of GCC keeps the text of `printf` until it has a kilobyte, if `_isatty` of the program does not say that it is a terminal. Keil and IAR send it at once, so the import switches the buffer off. See `WRITE` in `crates/project/src/import/gcc.rs`.
- STM32CubeProgrammer 2.14 and 2.24 list one probe with the serial number of the other if an ST-LINK/V2-1 and an STLINK-V3 are connected to a Mac. `sn=` then reaches the wrong board. `check_probe` in `crates/probe-stlink/src/programmer.rs` refuses to write.
- SEGGER's `JLinkExe` updates the firmware of a probe without asking, and stopping it in between leaves the probe unusable until the update runs again to its end. Do not start it for tests. Use Blinkwright's driver, which sends `DisableAutoUpdateFW` before it opens a probe.
- macOS kills every new process of a program that was overwritten in place while it ran, also after it ended. The J-Link helper then dies at once. Replace a program with a new file and a rename, as `assemble` in `xtask/src/app.rs` does.
- SEGGER's functions have nearly the same names: `JLINKARM_GetNumBPs` counts the breakpoints that are set, not the free ones.
- An engine keeps running after its window or command ends. Stop the old one after a new build, or it still answers: `pkill -f "blinkwright engine"` and `pkill -f "blinkwright-gui engine"`.
- On Windows, the title bar is a place that moves the window. If nobody stops the press of the mouse there, Windows keeps the release, and `on_click` never runs. Menus and tabs stop it, a `Button` does not. Put each control into `in_title_bar` of `apps/gui/src/layout.rs`, and try it with a real mouse: a test that calls `on_click` or the function behind it does not show the problem.
- Behind a dialog, the whole window moves it on Windows, and Windows asks where the pointer was last. A program that jumps to a button and presses at once, without moving the pointer there, loses its first click. A hand does not. Let such a program click on plain text of the dialog first.
- The compiler puts small functions of Zephyr into `main`, also with `-Og`. At their first address, the line table names the header and not the line that calls them. `crates/engine/src/inlined.rs` hides those that have not begun yet, as GDB does.
- The window of macOS works on threads that block nearly all signals, and each program that they start takes that over. `ps` does not show it, only `pthread_sigmask` inside the process does. Without `SIGCHLD`, `cmake_host_system_information` of CMake waits forever for `sw_vers`, so builds with Zephyr stood still after `Board:`. Without `SIGTERM`, Twister could not end QEMU, which stayed with a whole core. `let_signals_through` in `crates/tools` corrects it for the engine, and in the window where Git, clangd, STM32CubeMX, analyses and installations start. `tools::background` calls it too. Call it on the same thread before a new place starts a program. Tests from a terminal do not show the problem. Up to 0.4.0, only `pkill -9` ends the engine of the window.
- `blinkwright run --wait` waits forever if the program never stops. Scripts need `--seconds`.
- GPUI draws an SVG with twice the size that stands in the file, however small it is shown. The graphics of a Raspberry Pi 4 take at most 4096, and above that nothing appears, without an error in the window. The logo was 3378 wide, and also took 48 MB. Give each SVG for `img` a `width` and `height`.
- An icon that is not listed in `icon_assets!` of `apps/gui/src/assets.rs` stays invisible, without a word.
- While a page is open, `dispatch_action` does not reach the window behind it, and says nothing. That also holds for the buttons of messages. Close the page first and send the action in `defer`, as `build_button` in `apps/gui/src/pages.rs` does, or listen for the whole program, as `init` in `apps/gui/src/windows.rs` does.
- While the program starts, in `application.run`, nothing runs what is given to `cx.defer` until something else changes. A folder dropped on the icon of an app that is not running arrives even before the first window. `Windows` in `apps/gui/src/windows.rs` keeps it in `waiting`.
- Outside of macOS, the component library binds Ctrl-C to copying in the whole window, not only in its text fields. The terminal never got it. What needs such a key itself lists it in `free_keys_for_the_terminal` of `apps/gui/src/main.rs`.
- What a script starts with `nohup` or `&` ignores Ctrl-C, and passes that on to each shell and program below it. A trial of the terminal then fails for that reason alone: start the window with `env --default-signal=INT,QUIT`.
- After `echo ready; sleep 100`, a shell writes `ready` before `sleep` runs, and loses a Ctrl-C that comes in between. A test that presses it at once passes only while something else is slow. Let the program that waits write the text: `sh -c 'echo ready; exec sleep 100'`.
- Linux adds ` (deleted)` to `current_exe` if the package of a program was replaced since its start, and nothing can be started under that name. See `in_place` in `crates/updates/src/helper.rs`.
- After a key was pressed, GPUI gives dropped files to nobody until the pointer moves in the window. A test that types first must move the pointer, or the drop never arrives and the test may still pass.
- The comparison of the component library folds what has not changed. A test that scrolls it needs many changes, not a long file.
- A hidden dialog still has its `debug_bounds`, only its content has none. Tests that look whether a dialog is seen ask for something inside it.
- The help of the editor under the pointer lies above dialogs, also if its answer comes late. `Opened` in `apps/gui/src/pages.rs` closes it.
- Zephyr 4.4 and older hide the binding of a node as `_binding`. `binding` in `crates/engine/src/devicetree/read.py` reads both. Try changes of this file with a project of the nRF Connect SDK too.
- The text of an `Editor` of the component library keeps the function that makes its menu. With a strong handle of the editor in it, both hold each other, and a closed window stays in memory with its clangd. `a_closed_window_leaves_nothing` in `apps/gui/src/windows_tests.rs` finds such circles: add a new page there. `GPUI_LEAK_DETECTION=1 LEAK_BACKTRACE=1` tells how many handles are left.
- On Linux, clangd stayed after its window was closed if somebody had clicked into the text before, as if the system's side of the window still held that text. The test platform does not show it. So what must end with a window is ended by `window_may_close` in `apps/gui/src/workbench.rs`, as clangd is by `Assistant::end`.
- An area with `overflow_y_scroll` alone does not scroll to what the Tab key reaches, and the focus is then nowhere to be seen. Use `scrolls` in `apps/gui/src/pages.rs`, as `Page` does.
- In a dialog, Enter belongs to the button that has the focus, and without a choice of ours that is the first one. In the question about unsaved changes, that button loses them. So a dialog with buttons of its own gives the focus to the main one, as `ask` in `apps/gui/src/question.rs` does.
- In a test, the Tab key finds a list of `base::Tabs` only after `simulate_next_frame`, and a control reacts to Enter only when the key is released. See `type_keys` in `apps/gui/src/workbench_tests.rs`.
- The test platform of GPUI does not bring a new window to the front, only `activate_window` does.
- While macOS asks whether a program may read the Desktop, each access of it waits, also of a program that nobody looks at. So never read the files of recent projects before a page can be used, and give tests their own history: `preferences::projects`.
- ST's description of the STM32C5 names registers with their peripheral, such as `TIM_CR1`, and its headers without, as `CR1`. See `name_in_code` in `crates/peripherals/src/lib.rs`.
- The bar of tabs of the component library remembers which one has the focus by its place, not its name. If a tab before it disappears, the next key changes to another. See `Tabs` in `apps/gui/src/debug/bottom.rs`.
- `InputState::set_value` tells nobody that the text changed. Tests that search type the text with `simulate_input`.
- In files that import `gpui_kit::*`, tests with `use super::*` fail with "recursion limit reached". Name what the test needs.
- Tests of the window need `cx.executor().allow_parking()`. Keys with `secondary-` crash, so use `main_key!`.
- `run_until_parked` does not wait for the engine, which answers from a thread of its own. A test that uses a page right after it opened passes on a fast computer and fails on a slow one. Use `wait` with something like `is_ready` first.
- ModemManager, which Ubuntu starts by itself, opens the serial port of a probe although Blinkwright has it alone, because it runs as administrator. It sets 57600 baud and sends `AT`, so the text turns into signs such as `!9^M[`. SEGGER's rules prevent it only until somebody calls `udevadm trigger`, as our package does. `assets/linux/70-blinkwright-probes.rules` names each probe for that reason. An old copy in `/etc/udev/rules.d` hides the file of the package.
- SEGGER's library asks to accept its terms of use in a window of its own, if the probe is an ST-LINK turned into a J-Link. On Linux it does so only with a desktop. After 5 seconds without an answer, Blinkwright tells to look for that window, and after 3 minutes it gives up. See `open` in `crates/probe-jlink/src/transport.rs`.
- Data of the SWO pin can come 270 ms late if the computer, or the one around a virtual machine, is busy. Tests must wait for it, not only sleep. Never overload the computer for a test while a probe is in use: a J-Link on a Nucleo board then left the USB port, and came back as `STM32 STLink`.
- On Windows, `metadata` of an entry of `read_dir` tells an old time for a folder in which a file is new, until somebody opens that folder. Ask `fs::metadata` with its path, as `folders_in` in `crates/tools/src/kept.rs` does.
- On Windows, `canonicalize` of the standard library returns `\\?\C:\…`, which Git and clangd do not understand. Use `dunce::canonicalize`. Clippy checks it.
- Disks of macOS and Windows find `Src/main.c` also as `src/main.c`, so `is_file` says yes to a name that the compiler never uses. The editor then has the same file twice. Look for files with a fixed name through `as_named` in `apps/gui/src/files.rs`.
- The window cannot be compiled for Windows or Linux from a Mac.
- Zephyr ignores an `app.overlay` that is added after the first build, without a word, and fails if one is deleted. `has_other_overlay` in `crates/engine/src/devicetree` notices both, and the build begins anew.
- QEMU 10.0.13 sometimes answers that it made a single step and has executed nothing, if the computer is busy: about 24 of 10000 steps with eight emulators at once. A breakpoint then counts twice. It is corrected in 11.2, and Blinkwright does nothing about it. A test that fails once in many runs may be right: repeat it with several at once before calling it unstable. If you compare with an older version in another folder, build its `firmware/demo` first, or the tests are skipped and seem to pass.
- QEMU before 10 loses what the debugger writes to peripherals, so Blinkwright refuses it. On a Mac with Apple Silicon, some versions hang at the first data breakpoint, see [decision 17](docs/decisions.md#17-where-qemu-comes-from). The tests with the emulated chip pass with 10.2.1 and 11.2.
- CMake keeps the first compiler of a build folder, also if another one comes first in the search path, and says nothing. It keeps `PICO_SDK_PATH` too, and `idf.py` refuses a folder of another ESP-IDF. `crates/engine/src/fresh.rs` adds `--fresh`. A project that names its compiler with the whole path gets the same again, so a note in the build folder prevents a loop.
- `stdio.h` of newer Arm GNU compilers no longer brings `sys/types.h`. All projects of older versions of STM32CubeIDE then fail in `sysmem.c`. The import adds the header in `CMakeLists.txt`.
- The same holds for `sysbuild/mcuboot.overlay`: MCUboot keeps its old partitions, the program moves, and the chip does not start it. `bootloader_lacks_overlay` in `crates/engine/src/devicetree` lets the build begin anew. This file also replaces the overlay of MCUboot itself.
- MCUboot keeps what it wants to do at the next restart at the end of both slots, where writing a program does not reach. After an update on trial it puts the old program back over a new one. `crates/engine/src/mcuboot.rs` cancels that. To test it, use three versions: with two, the right one also runs without the correction.
- QEMU loads the files of `-kernel` and `loader` again at each reset, which undoes what MCUboot swapped. Give the board a `memory-backend-file` instead, see `crates/mcumgr/tests/zephyr.rs`.
- `CONFIG_MCUMGR` needs the module `zcbor`, and Zephyr switches it off without a word if the module is missing.
- Zephyr 3.7 writes `passed` into `twister.json` also for tests that it only built. Look at `runnable`. Only Zephyr 4.5 and newer know `tests.yaml`, the older ones want `testcase.yaml`.
- Ninja gives each of its commands a process group of its own, so killing the group of a build leaves them. See `stop_tree` in `crates/engine/src/build.rs`.
- The test with Twister is skipped until `blinkwright tests run` has installed its packages once.
- Sysbuild, which the nRF Connect SDK always uses, looks for the board before it reads `CMakeLists.txt` of the project. `BOARD_ROOT` in there is enough only for Zephyr alone. `needs_root` in `crates/project/src/zephyr/board` lets each build name the folder as a variable too. Try boards of a project with both.
- `west build --sysbuild` changes nothing in a build folder that was made without it, and says nothing. Only `-p always` does. See `west` in `crates/project/src/profiles.rs`.
- Sysbuild hands `<program>_SNIPPET` and the like to its programs only once. A plain `set` in `sysbuild.cmake` does nothing, only `CACHE STRING "" FORCE` does, and only in a new build folder. See `is_sysbuild_newer` in `crates/engine/src/build.rs`.
- Neither Arm's nor Espressif's compiler can build for the small core of an nRF54L (`rv32emc`, `ilp32e`). And if the main program does not switch the core on, its program is written and never runs, without an error. See `never_started` in `crates/project/src/zephyr/images.rs`.
- macOS ends a program that uses Bluetooth, without an error, if the app that started it has no `NSBluetoothAlwaysUsageDescription`. That is so in most terminals. To try it, open `target/Blinkwright.app` with the project: the command line then uses the engine of the window. See `crates/bluetooth/src/permission.rs`.
- SEGGER's library ignores `SetMonModeDebug = 1` without a word if the probe or the chip cannot do it, if the program has no monitor, and until the library starts the core itself the next time. Behind a bootloader it has to look again. Bit 0 of `DHCSR` tells: it is off only with the monitor. See `find_monitor` in `crates/probe-jlink/src/driver.rs`.
- With the monitor, a breakpoint inside an interrupt or under `irq_lock` becomes a HardFault, and vector catch does nothing.
- Zephyr ends a Bluetooth connection after 0.42 s of silence, with the reason 0x08. A Raspberry Pi, whose Wi-Fi uses the same radio, lost it in most updates, and now and then also with 4 s, for which `OVER_BLUETOOTH` in `crates/project/src/zephyr/images.rs` asks. So `take_up` in `crates/mcumgr/src/client.rs` connects again. Let the program print the reason in `disconnected` before looking for an error in Blinkwright.
- Without `CONFIG_BT_CTLR_DATA_LENGTH_MAX=251` and faster intervals, updates over Bluetooth take twice as long. The program that runs decides this, not the one that is sent.
- Linux gives a Bluetooth device without a name its address as name, with `-` instead of `:`. See `is_address` in `crates/bluetooth/src/lib.rs`.
- A virtual machine may not get the Bluetooth of its computer to work: an Intel AX201 lost its connection each time it loaded its firmware. A board with Zephyr's `hci_uart` and `btattach -P h4 -S 1000000` is a radio too. On an nRF52-DK it answered only without `hw-flow-control`, and with `btattach -N`.
- Zephyr finds the module around a project only in a workspace of west. The build names it in `EXTRA_ZEPHYR_MODULES`, or options and drivers of the module are missing.
- A message that is pushed while the window is still being made ends the program: `push_notification` needs the finished window. Push it from a task, as `start` in `apps/gui/src/updating.rs` does.
- An animation of the component library draws the whole window with each picture of the screen, and kept 90% of a core busy while an SDK was installed. What turns for minutes draws itself again with a timer, as `hourglass` in `apps/gui/src/busy.rs` does.
- `open` of macOS gives an app none of the variables of the program that calls it. Name them with `--env`.
- Two processes taking pictures of the same project share its engine. A script that ended with an unconditional disconnect stopped QEMU for the other process. See `SceneConnections` in `apps/gui/src/measure.rs`.
- The pictures of the window need `cargo build -p gui --features measure`. Without it, the window opens and nothing happens.
- QEMU does not emulate the clocks of most Zephyr boards. Use `qemu_cortex_m0`, `mps2/an386` or `mps2/an521/cpu0`.
- STM32CubeMX without its window waits forever, without a word, if the path of its script is relative, if a second one starts at the same time, if the package is missing, or if the chip has a Cortex-M7, M33, M55 or two cores. On Windows it also waits if its `.exe` is started instead of the Java beside it, see `without_launcher` in `crates/client/src/cubemx.rs`. See [decision 20](docs/decisions.md).
- The process of STM32CubeMX is called `java`, with its name only far behind in the arguments. A search for its path finds nothing, and looks as if it had ended. Look for `name=STM32CubeMX`, and make sure that the search finds it while it works.
- STM32CubeMX answers `OK` to `project generate` and writes no code if `project path` got a folder with a space before, unless it reads the `.ioc` file again with `config load`. So look for the files, not for the answer. Without the package of the chip, the same command begins to download it. See `create_first` in `crates/client/src/cubemx.rs`.
- The command line of STM32CubeMX2 never replaces a file that exists, and leaves a program in the background. Export into an empty folder, close the project, then shut the program down. That program also holds the output of the command open, so a pipe behind `cube mx` never ends: write into a file. See `crates/client/src/cubemx2.rs`.
- An emulated ESP32-S3 needs `CONFIG_ESP_CONSOLE_SECONDARY_NONE=y`. After another `chip`, delete `sdkconfig` and `build`.
- Clang describes `s1` as the second half of `d0`, and keeps the addresses of variables in a table. GCC does neither, so test changes of `crates/symbols` also with `sample-clang-O2.elf`. Without a linker script, LLVM's linker fills the gap between flash and RAM, and the ELF file has 134 MB.
- The tests with Arm's LLVM compiler are skipped if it is not installed: `blinkwright install llvm`.
- GCC for Windows finds no file if the way to it has 260 letters or more. With long paths allowed in Windows, those for STM32 and ESP32 do, but the `ar` of the Zephyr SDK does not, see [decision 24](docs/decisions.md#24-short-folders-for-the-tools-on-windows). It writes that way with many `..`, so its own folder must be short. Of a project that lies too deep it only says `opening dependency file`, which `long_path` in `crates/engine/src/explain.rs` explains. See `idf_tools` in `crates/tools/src/platforms.rs`.
- Without `config load`, some boards of ST cannot be taken from STM32CubeMX: its command `loadboard` never returns for them, such as the NUCLEO-F446RE. See `create_first` in `crates/client/src/cubemx.rs`.
- ESP-IDF refuses to work if it sees `MSYSTEM`, the variable of Git Bash. Programs started from there inherit it.
- On Windows, a program that was started with Ctrl-C switched off passes this on to all its children. `allow_ctrl_c` in `crates/terminal` switches it on again before the shell starts.
- On Windows, a serial port on USB sends the line RTS to the chip only when DTR is set after it. Without that, an ESP32 is not reset, and no error tells it. See `reset_esp` in `crates/serial`.
- A chip with USB of its own, such as the RP2040, prints nothing before the line DTR is set. macOS and Linux set it when a port opens, Windows does not. See `wants_ready` in `crates/serial`. On ESP32 boards the same line holds the boot pin.
- Windows allows 32767 letters for all arguments of a program. Longer scripts go through its input, as `run` in `crates/engine/src/config/script.rs` does. There, `-I` also lets Python ignore `PYTHONUTF8`, so `-X utf8` is needed.
- On Windows, Zephyr starts its menu through `winpty.exe` if Git is installed. What reads commands of `build.ninja` must expect it.
- The tests of the options and devices of Zephyr are skipped if `firmware/zephyr` was not built: `blinkwright -C firmware/zephyr build`. Build it once on each system.
- On Windows, `recv_timeout` of a channel waits about 15 ms, also if asked for one. `thread::sleep` is exact. See `receive_within` in `crates/engine/src/worker.rs`.
- The engine of the window has no console on Windows, so Windows opens a black one for each program that it starts without `CREATE_NO_WINDOW`. The command line has a console, and tests too, so they do not show it. Use `tools::background`, or `tools::hide_console` for a command that is there already. Only `crates/probe`, which knows no other crate of ours, has its own in `Process`.
- On Windows, a child process stays when its parent crashes. Start programs of manufacturers only through `Process` in `crates/probe/src/process.rs`.
- Windows refuses to rename a file while somebody uses it or the one that it replaces, with error 5 or 32, also if two threads replace the same file at once. Error 5 also means a missing right, so try again only for a moment. Write files through `storage::replace` or `storage::create`, which do so.
- Tests of the window that let the emulated chip run must not use `run_until_parked`, `simulate_input` or `advance_clock`. Samples can arrive faster than a slow computer draws them, and it never returns. Use `settle` and `press`.
- `west packages pip --install` fails on Linux without a C compiler and the headers of Python. It also brings what checks Zephyr itself. See `ZEPHYR_PACKAGES` in `crates/tools/src/platforms.rs`.
- Espressif's emulator needs SDL2 on Linux, also without a picture. `idf_tools.py` deletes it again if it does not start, so the library comes first. See `crates/tools/src/linux.rs`.
- The files of the Zephyr SDK have other names and folders since 1.0.0: `toolchain_gnu_…` in `gnu`, before `toolchain_…` beside the rest. See `archives` in `crates/tools/src/zephyr_compilers.rs`. After a change there, install an old version too, such as 0.16.8 of the nRF Connect SDK 2.9, not only the newest.
- Below a folder with a space, the script of the Zephyr SDK 1.0.1 fails on a Mac, and each build with the nRF Connect SDK (2.9.2 and 3.4.3) fails too. Zephyr 4.5.1 builds. So the tools of a Mac are not in `Application Support`, see `on_mac` in `crates/tools/src/install.rs`. A trial in a scratch folder without a space hid this: try an installation in the folder that users have.
- GitHub does not count a check that was started by hand for the rule of a branch, and maintainers get past the rule with only a remark in the output of `git push`. Push to a branch `check/...`, and it comes to `main` by itself, see [decision 30](docs/decisions.md#30-what-comes-to-main-has-passed-on-all-systems).
- At startup GPUI may have no event to flush a deferred action. Open the first window directly. The update check can hide this problem, so try a build with `--features measure` and `BLINKWRIGHT_MEASURE` set. Set `BLINKWRIGHT_TOOL_VERSIONS` to `end` or `packages` to see the offline controls in both themes.
