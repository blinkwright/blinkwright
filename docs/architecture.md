# Architecture

The engine, its clients and the debugger exist and follow this document. Parts that do not exist yet are marked as planned. Choices marked **[D*n*]** refer to [decisions.md](decisions.md).

## 1. Overview

A debug probe can be owned by only one process at a time. If the GUI, the CLI and the MCP server each opened the probe, only one could work. So a single background process owns the hardware and the others are its clients.

```mermaid
flowchart TB
    GUI[GUI] --> API
    CLI[CLI] --> API
    MCP[MCP server] --> API
    API[Engine API: local socket] --> ENG
    subgraph DAEMON[Engine process]
        ENG[Engine] --> DBG[Debug session]
        ENG --> BLD[Build and project]
        DBG --> SYM[Symbols and expressions]
        DBG --> PER[Peripheral registers]
        DBG --> BE[Probe]
        BE --> SL[ST-LINK driver]
        BE --> JC[J-Link driver]
        BE --> ES[ESP32 driver]
        BE --> EM[Emulated chip]
    end
    JC --> JL[SEGGER library]
    JL --> HW1[J-Link]
    SL --> HW2[ST-LINK]
    SL --> SP[STM32CubeProgrammer, to write programs]
    ES --> OO["Espressif's OpenOCD"]
    OO --> HW3[USB of the chip, ESP-Prog or J-Link]
    EM --> QE[QEMU]
```

This gives four useful properties:

- You can halt in the GUI, then read a variable from a terminal or an AI assistant in the same session.
- The GUI contains no debug logic, so the GUI toolkit can be replaced without touching the engine.
- A probe or driver crash does not take down the editor or lose unsaved files.
- Every feature can be tested without a GUI.

The engine starts on demand and exits when idle: after ten seconds without clients, after ten minutes if breakpoints are set, or after an hour while a chip is connected, so that the command line can come back. It is the same program as its client, started with a hidden argument.

## 2. Repository layout

A single Cargo workspace.

```text
blinkwright/
  apps/
    gui/               Desktop application
    cli/               `blinkwright` command
  crates/
    api/               Requests, replies, events. No logic.
    client/            Connects to the engine, starts it if needed
    engine/            Owns the target: session, steps, breakpoints, live values, faults, RTT, threads, timing
    symbols/           ELF and DWARF: lines, types, unwinding, C expressions
    peripherals/       Registers of peripherals, from SVD files
    probe/             Probe trait, finds probes on USB, Cortex-M debug units
    probe-jlink/       J-Link through SEGGER's official library
    probe-stlink/      ST-LINK: our own driver, plus ST's program to write flash and option bytes
    probe-esp/         ESP32 chips, through Espressif's version of OpenOCD
    probe-emulator/    Emulated chip, through QEMU
    trace/             Decodes what a Cortex-M sends over its SWO pin
    serial/            Serial ports, and sockets in their place
    bluetooth/         Devices that are near, and their connections
    mcumgr/            Updates a running device, over a serial port or Bluetooth
    project/           Project file `blinkwright.toml`, build command, makefiles, import of other projects
    tools/             Finds compilers, Zephyr, ESP-IDF and other programs, and downloads them. Lists of boards in `data/`
    mcp/               Tools for AI assistants
    assistants/        The skill and the guides for them, and where both are installed
    language/          Language server client and clangd
    grammars/          Colours for assembly and linker scripts
    storage/           Atomic file replacement and recovery copies
    terminal/          A shell and what it shows, for the terminal of the window
    settings/          User settings and recent folders
    updates/           Finds, checks and installs newer versions of Blinkwright
    versions/          Connects Git with the firmware: journal of builds, commit on the chip, cost of changes, new repositories
    git/               Starts the `git` of the user: status, history, commits, branches, servers, changed lines
  assets/              Logo, icons, and what the packages need
  firmware/            Programs that the tests debug, emulated and on real boards
  skills/              The skill for AI assistants
  docs/                Documents. Traps by topic are in `lessons/`
  features.toml        Every function and its state
  hardware.toml        Tests on real boards and their results
  projects.toml        Projects of others that are opened and built as a test
  xtask/               Development tasks, such as `cargo xtask check` and `package`
```

`crates/client` joins the lists of boards with what is installed: `setup.rs` finds a target and what it lacks, `sdk.rs` the versions of Zephyr that can build for it. The window, the command line and MCP all ask there. What takes long, such as STM32CubeMX, tells a `Follower` which part begins and what the program says, and asks it whether to stop. `cargo xtask boards` writes the lists in `crates/tools/data` with `crates/client/examples/boards.rs`, so that they are read in the same way as an installed SDK. `cube.txt` beside them has the versions of ST's drivers, from `xtask/src/st_versions.rs`. `crates/tools/src/kept.rs` keeps what was read from an SDK until it changes.

### Dependency rules

Each change keeps these rules:

1. `api` contains messages and no logic.
2. `apps/gui`, `apps/cli` and `mcp` reach hardware only through `client`.
3. Only `probe-*` crates may use a vendor library or talk to a probe over USB, and `probe` lists what is connected. Only `serial` may open a serial port, and only `bluetooth` may use Bluetooth. No vendor type appears outside them.
4. `git` starts no program that a repository names before the user trusts it. See [git.md](git.md). The window calls it directly, because it has nothing to do with the chip.
5. `symbols` and `peripherals` know nothing about probes, so they can be tested from files.
6. In `apps/gui`, only `pages.rs` opens dialogs, see [decision 35](decisions.md#35-one-dialog-and-pages-of-one-shape).

## 3. Probes

We use official vendor software where it offers a complete debug interface, and our own code everywhere else. External crates are kept to small, general-purpose ones.

| Probe | Route | Reason |
| --- | --- | --- |
| J-Link | SEGGER's library, loaded from the user's installation | Complete and fast: run control, flash, RTT, SWO |
| ST-LINK/V2, V2-1, V3: debugging | Our own USB driver | ST's programming API has no halt, step, breakpoint, register or SWO function |
| ST-LINK/V2, V2-1, V3: programming | STM32CubeProgrammer, from the user's installation | Covers all STM32 families, external memories and protection |
| STM32: option bytes | STM32CubeProgrammer, with an ST-LINK or a J-Link. `crates/engine/src/option_plan.rs` decides what is allowed | See [decision 44](decisions.md#44-option-bytes-only-by-sts-program) |
| Flash beside an STM32 | ST's loaders, which come with STM32CubeProgrammer. `crates/probe/src/external.rs` reads what they tell about their memory | A loader belongs to one board, and ST delivers 88 of them |
| nRF51, nRF52: programming through ST-LINK | A small loader of our own, in RAM | The flash controller has three registers, and Nordic's own tools need a J-Link |
| ESP32 chips | Espressif's version of OpenOCD, which comes with ESP-IDF | See [below](#esp32-through-openocd) and [decision 3](decisions.md#3-probe-access) |
| RP2040 | SEGGER's library with a J-Link. Without a probe, picotool or the drive of the bootloader writes the program | The Debug Probe of Raspberry Pi is not supported yet |
| ST-LINK/V1 | Not supported | Obsolete since 2019 |

### The probe interface

The `Probe` trait has the operations that a debugger needs: read and write memory while the core runs, halt, run, step, registers, breakpoints, reset and program. `crates/probe/src/cortex_m.rs` builds most of them from memory access alone, because the debug registers of Cortex-M are memory mapped. ST-LINK uses this shared code. J-Link uses SEGGER's own functions.

A probe states some of its abilities, such as `can_set_options`, so that clients can explain what is missing. Ask for an ability, not for the name of a probe. Everything else that a probe cannot do answers with an error that says so.

### Emulated chip

`probe = "emulator"` runs the program in QEMU on the computer. It behaves like a probe: same breakpoints, live values and steps. It is meant to try things out and for automated tests. A few STM32 chips, the nRF51, the ESP32, ESP32-C3 and ESP32-S3 are emulated, with few peripherals.

### ESP32 through OpenOCD

`probe-esp` starts Espressif's OpenOCD and talks to it in two ways. Commands over its Tcl port read and write registers and memory, set breakpoints and write the flash. To run and to make a step, it uses the GDB server of OpenOCD, as GDB does, see [decision 57](decisions.md#57-no-code-around-the-errors-of-others). [Decision 59](decisions.md#59-memory-and-breakpoints-of-an-esp32-stay-with-openocds-commands) tells why it does not do more. The packets of this protocol are in `crates/probe/src/gdb.rs`, which `probe-emulator` uses for QEMU too. Each ESP-IDF brings its own version of OpenOCD, so `probe-esp` asks for a command that older ones lack with `OpenOcd::knows` first.

An Xtensa core (ESP32, S2 and S3) reads the memory for the debugger, so it stops for a moment each time. An ESP32-C6 does so only for its flash, which the program can switch off at any time. A breakpoint in its RAM changes the program, so it can be set only when the bootloader has loaded it. So `probe-esp` lets the core stop at the entry of the program, sets the breakpoints that wait, and lets it go on. The engine tells the entry with `set_entry`. If it is not known, the driver looks from time to time whether the program has taken its own table of interrupts. A RISC-V core does the same when its units for breakpoints are needed for the flash. There, OpenOCD writes those for which no unit is free into the program, if it is asked for `hw`. When the session ends, `probe-esp` removes them all before OpenOCD ends.

### J-Link helper process

For native J-Link sessions the engine starts a copy of the running executable for each probe. Only this helper loads SEGGER. Catalog and library version queries use short-lived helpers. ESP targets that use J-Link with OpenOCD still go through OpenOCD.

The private pipe carries one length-prefixed request and reply at a time. Frames are capped at 8 MiB. Read and write requests cover up to 1 MiB per transfer. Normal calls have 10 seconds, discovery and connection 30 seconds, and programming 9 minutes. On an invalid frame, exit or timeout the engine terminates and reaps the helper. It never retries a write. Reconnect and verify the device after an interrupted download. Closing the pipe gives the driver two seconds to clean up before forced termination.

An Intel-only helper for older libraries on Apple Silicon remains a possible extension. The current helper uses the architecture of the parent.

The library is not stored in this repository and is not distributed with the product. See [decisions.md](decisions.md#3-probe-access).

The driver switches off automatic firmware updates, so connecting never changes the user's probe.

## 4. Adding hardware support

| To add | You write | Recompile? |
| --- | --- | --- |
| A chip in a supported family | Nothing. Name the chip in the project | No |
| Peripheral registers | Name an SVD file in the project. Those of the tools of ST and of the Pico SDK are found by themselves. Those of Nordic, Espressif and ST are downloaded at the first use, see [decision 54](decisions.md#54-descriptions-of-the-registers-of-st) | No |
| A board | A short TOML file: chip, probe, clock, SWO pin | No |
| A probe | One crate. Memory access alone is enough to start | Yes |
| Flash for a new STM32 family | Nothing. SEGGER's and ST's libraries include it | No |
| A CPU architecture | An `arch` module: registers, unwinding, faults, debug units | Yes |
| Stop and Standby of another STM32 family | Its register and bits in `debug_control` of `crates/probe/src/dbgmcu.rs` | Yes |
| Another chip with equal cores | Its name in `second_core` of `crates/probe/src/pair.rs`, see [below](#several-cores) | Yes |
| An RTOS | A file in `crates/engine/src/threads` that reads kernel structures through symbols | Yes |
| A heap | A reader in `crates/engine/src/heap.rs`, with the variable that only this heap has | Yes |

Every backend must pass the same checks: `blinkwright test-board`, on the emulated chip and on real boards.

### Several cores

`Pair` in `crates/probe/src/pair.rs` holds one connection for each core, and looks like one probe that shows one of them. The session above it knows only one core at a time, and asks `cores`, `shown_core` and `show_core` where it matters. With a J-Link, each connection is a process of its own. Both are below the same reservation of the probe. See [decision 45](decisions.md#45-both-cores-of-an-rp2040-in-one-session).

Third-party plugins come later, as separate processes that speak a documented protocol. Rust has no stable binary interface, so loading plugin libraries directly would break with each compiler release.

Vendor packs and SVD files are downloaded from the vendor when needed, and the few SVD files that no vendor offers by itself from [chip-files](decisions.md#54-descriptions-of-the-registers-of-st). They are not part of this repository.

## 5. Engine API

- **Control:** JSON-RPC 2.0 over a Unix socket or a Windows named pipe. It is easy to inspect and to use from other languages.
- **Data:** samples arrive in the same connection, in batches of about 60 per second. This is enough for 1000 samples per second.
- **Versioning:** client and engine exchange versions on connection. An incompatible client gets a clear error.
- **Access:** the socket is restricted to the current user. There is no network port by default.

### Several clients on one session

The protocol handshake is independent of the project file. A mismatch leaves the existing engine running. Each request is limited to 4 MiB including the newline. The shared input queue holds up to 128 entries. Synchronous clients wait up to one hour for builds, tests, device updates and bulk memory operations, ten minutes for programming, erasing and connecting, 150 seconds for Bluetooth and device image lists, and one minute otherwise. A timeout releases the pending callback. The underlying operation can continue.

A physical session holds an OS file lock under the user configuration directory, keyed by probe ID. Release follows driver destruction. `crates/engine/src/detect.rs` looks for connected boards without an engine and takes the same lock. This coordinates cooperating engines that share a configuration root. Other applications, independent configuration roots and serial-only flashing are outside that lock.

The `memory.find` request accepts `first_only` for the window's **Find next**. By default the engine checks the entire requested range even after reaching the result limit. Its reply names the matches and, in `end`, the first address that cannot be read. After a failed read, `Core::read_available` halves the range until it knows how much of it exists. The search then reads the byte before that address again: only if it still answers, the memory ends there, and otherwise the search fails. Searches retain overlapping bytes across 4 KiB reads. Comparisons keep the current block and bounded previews of differences, including those spanning blocks.

A connection owns a cancellation flag shared with the socket reader and writer. Losing the connection interrupts its bulk memory reads between blocks and cancels its pending west board queries. A fill can change the chip, so a client disconnect does not cancel it. A fill repeats its pattern across 4 KiB blocks. Memory exports stream to a sibling temporary file through `storage::Replacement` and publish only on success. A direct read still needs the full reply buffer.

Each client has a FIFO with up to 4096 entries and 64 MiB of serialized data, excluding the message being written. Above 256 entries or 2 MiB, the engine groups skipped live samples, logs, serial data, logpoints and compiler output into a `dropped` event with a count. State changes, stopped values and replies can use the remaining capacity. A client exceeding the hard limit loses its session permissions and pending calls. Unix sockets have a ten-second write timeout. Windows named pipes need separate supervision.

GUI and CLI event readers reserve capacity for control events. Live data beyond 1024 entries or 4 MiB produces a gap count. Exhausting 2048 entries or 16 MiB ends the subscription. These budgets count text bytes or the received JSON line length, excluding allocator overhead. The socket reader passes the length alongside the decoded event so the queue need not serialize it again. Client writers allow 64 queued requests and 256 outstanding callbacks. Each GUI console retains up to 4 MiB or 20000 lines. Watched variables share a million plot points. CLI serial input accepts eight queued lines of up to 64 KiB each.

Each session has one command queue. Commands run in order, and each resulting event goes to all clients. Each client tells its name with `introduce`. An `action` event tells all clients who did what to the chip, and a halted state says who halted it, if somebody did. If the probe or the chip stops answering, `lost` tells why, and the state follows. The engine keeps the last 200 actions until it ends. A build goes on without the client that began it: `status` tells that one is running, and the events `building` and `built` tell the other clients when it begins and ends. The names come from the clients, so they are information and no protection.

## 6. Live data

Reading variables while the firmware runs is the feature users judge first.

1. A watch expression is compiled once into an address, size and type.
2. The scheduler merges nearby addresses into block reads and orders them by requested rate.
3. Samples get a host timestamp and go into a fixed-size ring buffer.
4. Clients receive batches at display rate, whatever the sampling rate is.

All probes use repeated reads from the computer. Planned: a J-Link can sample inside the probe (High-Speed Sampling), which gives more regular timing.

Rules:

- Show the **achieved** rate next to the requested one. Never interpolate silently.
- Live watch accepts only variables with a fixed address. Locals are read when halted.
- Show `optimized out` when the compiler removed a value. Never show a guess.
- If a target cannot be read while running, say so. Never halt it silently.

## 7. Safety rules

Debugging can damage data or drive real hardware, so the engine enforces these rules for every client.

- **Reads with side effects.** Reading some peripheral registers clears flags or consumes data. SVD files rarely mark them, so `crates/peripherals/src/effects.rs` lists the well-known ones of STM32. Automatic refresh skips them and an explicit read is required. Known limit: the capture registers of timers are read, although this clears a flag when a channel is used as an input.
- **Attach is passive.** Attaching does not reset, halt or program the target unless asked.
- **Dangerous operations are separate.** Mass erase, option bytes and readout protection have their own commands and always need confirmation by the user.

- **Assistants read carefully.** A client can ask the engine to refuse all reads that would change a register. The MCP server always does, also for expressions and raw memory. If the chip has no SVD file, it cannot read any peripheral.

Operations belong to four levels. `blinkwright mcp --allow <level>` sets the level of an assistant. No level lets it do something destructive by itself, see [decision 56](decisions.md#56-an-assistant-asks-the-user-before-it-erases).

| Level | Examples | CLI | MCP default |
| --- | --- | --- | --- |
| Observe | Read variables, memory, status, logs | Allowed | Allowed |
| Control | Halt, step, reset, breakpoints, build | Allowed | With `--allow control` |
| Modify | Write memory, write variables, program flash, create starter folders and install missing managed starter tools for this user | Allowed | With `--allow modify` |
| Destructive | Mass erase, option bytes, protection | Shows a plan first, and needs its code | With `--allow modify`, and each time only after the user has said yes in a dialog |

## 8. Build and projects

- `tools::archives` derives a host catalog from the existing package definitions. The installer takes verified bytes from a download or a user-selected folder and shares reservation, unpacking, completeness checks and publication across both paths. See [decision 51](decisions.md#51-portable-archives-are-optional).
- `tools::west_manifest` reads literal project fields for SDK selection and module discovery. `ModuleIndex` lives for one check, build diagnosis or installation. A later check sees changes to the manifest. `engine::build::boards` isolates west output and the fallback to local board files. `engine::build::diagnostics` interprets GCC, Clang and linker messages without changing the original build log.
- `client::lock` serves the window, CLI and MCP. `project::lock` determines which tools a build needs. `tools::lock` reads the optional file, matches local installations and supplies the build environment. The engine repeats the check before build hooks. [Decision 49](decisions.md#49-build-tool-versions-belong-to-the-project) explains the scope.
- The GUI, CLI and MCP call the same offline starter catalog in `project::templates`. File generation needs no engine. The client must open the resulting folder before interacting with its engine.
- Explicit program paths win. Otherwise use the framework's application artifact or the only ELF/AXF in known generic build folders. Never guess by modification time.
- `blinkwright.toml` describes targets, toolchain, probe and debug settings. It is small, readable and made for version control.
- CMake with Ninja is the default build system. STM32CubeMX and STM32CubeMX2 can generate CMake projects, so those can be opened directly.
- SDK queries run off the debug worker. One Zephyr board lookup may run per engine. Board enumeration and ESP-IDF environment export have 30 seconds and 4 MiB each for stdout and stderr. The expanded Zephyr list is limited to 32768 entries and 4 MiB of names and IDs. These limits apply before the actual build or flash command starts.
- Each build has an owner and cancellation flag. The worker accepts cancellation until it processes the completion message, so a late successful exit cannot trigger flashing after an accepted cancellation. Flash jobs never receive this flag. Unix builds use a dedicated process group. Windows requests tree termination with taskkill.
- A project may define its own build command. Debugging needs only an ELF file.
- `crates/updates` finds, checks and installs newer versions of Blinkwright. The window and the command line use it, and only the window talks about it by itself. The old program runs once more as a helper, see `helper.rs`, which installs the new version after all windows are closed, and a third time for the small window that tells about it: `install.rs` on macOS, `installer.rs` on the other systems, with `windows.rs` and `linux.rs` for what differs. The request `EndIfIdle` ends an engine only if nobody needs it. See [decision 28](decisions.md#28-how-blinkwright-updates-itself).
- Zephyr and ESP-IDF projects are recognised by their main CMake file. They are built by the tools of the framework, `west` and `idf.py`, which also write an ESP32 that has no debug probe. `crates/tools/src/frameworks.rs` finds the installation and gives these tools the variables that their own scripts would set. `platforms.rs` beside it installs them, `modules.rs` finds and installs single modules of Zephyr, `zephyr_compilers.rs` has its compilers for chips with a RISC-V core beside an Arm one, and `packages.rs` lists what is installed and removes it. It touches only folders that Blinkwright itself has named. `choice.rs` decides which copy of a tool is used if there are several. `crates/client/src/needs.rs` puts all of this together into the list of what a project needs.
- Module installation holds the SDK installation and removal lock until recovery finishes. For a workspace outside the tools folder it locks `.west/blinkwright-modules.lock`. These locks coordinate Blinkwright processes. Independent runs of `west` do not take them. Recovery uses `storage::replace` for the previous configuration and removes only newly added module directories. What an installation is about to add stands in `.west/blinkwright-modules.toml` until it is complete. If the file is still there, `ModuleIndex::missing` names these modules, and the next installation undoes the old one first. It cannot undo changes made by pip to the Python environment.
- A build profile of Zephyr changes the board, the files and the build folder. The engine works with `Project::with_profile`, which is only for reading, and `tools::output_folder` tells the folder of the last build. Never write `folder.join("build")` for Zephyr. See [decision 31](decisions.md#31-builds-of-zephyr-side-by-side).
- The options of Zephyr and ESP-IDF are read by the Kconfig library of the system itself, through a small script. The devicetree is read in the same way. We do not read these languages on our own, because their rules differ between systems and versions.
- `crates/engine/src/worker.rs` is the thread that owns the chip: it answers the clients in order, and looks at the chip in between. `worker/answer.rs` is the table of all requests, and the files beside it have what they do, by topic.
- `crates/engine/src/twister.rs` runs the tests of a Zephyr project as a job like a build. `crates/project/src/zephyr/twister.rs` finds them, chooses the board and reads `twister.json`, and `crates/tools/src/twister.rs` installs what Twister needs. On a real board, Twister starts the same program again with `crates/engine/src/test_writer.rs`, which opens the probe and writes the test. Tests end with the client that started them, because nobody else gets their results.
- If the radio has to stay alive, the J-Link stops the program with an exception instead of the core: `Options::monitor`, and `Monitor` in `crates/probe-jlink/src/driver.rs`. `crates/engine/src/radio.rs` looks first whether the program has the code for it. A crash is then found by asking which exception runs, because the core does not stop by itself.
- `crates/mcumgr` updates a running program of Zephyr with MCUmgr. It knows nothing of the engine. A connection is a `Transport`, `Line` is the one over `crates/serial`, and `Radio` the one over `crates/bluetooth`. `crates/engine/src/device.rs` takes the serial port from the clients, runs the update as a job, and gives the port back. How far it is arrives as `Event::Updating`.
- After writing a program, `crates/engine/src/mcuboot.rs` reads the end of both slots of MCUboot and erases it if the bootloader would swap the programs. `crates/project/src/zephyr/slots.rs` finds the slots in the build. It writes the whole slot again, because its end can share a block with the program.
- `storage::explain` turns an error of the system into words that tell what to do. Use it for each error with a file that a user can see.
- Several files can belong to one program: all images of a Zephyr build with a bootloader, and the files in `extra`, such as a SoftDevice. They can be ELF or Intel HEX.
- The engine owns the serial port, so the window, the command line and an assistant can use it together. It closes the port while a tool writes an ESP32, and opens it again. Ten seconds after the last client has left, it closes the port for good, so that other programs can open it. A connected chip it keeps for an hour, because a user of the command line comes back.
- Toolchains are found on the system or downloaded after the user agrees, with a pinned version and checksum.
- `clangd` reads `compile_commands.json`, which CMake writes. Without it, completion works with general Cortex-M4 options and the problems panel says so.

## 9. The IDE

This is a complete development environment, not a debugger with a file viewer. [features.md](features.md) lists the functions.

- **Workspace:** a folder with one or more projects. Opening any folder works. A guide asks for the chip, the probe and the build, and writes them to `blinkwright.toml`.
- **Windows:** one process with a window for each project, all in `apps/gui/src/windows.rs`. A window has its own `Workbench`, connection to an engine, clangd and terminal, which end with it: what outlives a window, such as a list or a global, keeps only a weak handle of it. Settings, menus and updates belong to the program. See [decision 50](decisions.md#50-one-program-with-several-windows).
- **Files:** the editor owns text buffers and undo history. After a pause in typing the editor keeps a separate recovery copy in local history. A note beside it names the file and holds a lock, so after a crash `apps/gui/src/recovery.rs` knows which copies have no owner and puts them back into the editor.
- **Changes from outside:** files changed by Git, CubeMX or an assistant are reloaded, or compared if there are unsaved edits.
- **What was open:** tabs, cursors and breakpoints are kept for each project beside the settings of the user, not in the project. Breakpoints that the engine already has come first.
- **Code intelligence:** `clangd` in a separate process. Before it renames a name, it reads all files that contain the name, and nothing changes if one of them belongs to somebody else or differs from what it has read. Editing stays fast if it is slow or absent. It is started again after a crash, up to three times.
- **Settings:** one window with two parts. *Blinkwright* is for the user and is stored in a readable TOML file. The other part belongs to the project and is stored in `blinkwright.toml`. Each setting must answer a common need. Things that should simply be right, such as line numbers, have no setting.

The GUI follows these rules:

- It never blocks on the engine. Requests are asynchronous and stale values are visibly marked.
- It has two main modes, Edit and Debug, with a fixed, clear default layout for each.
- Every action has a command name, a shortcut and an equivalent CLI command.

The toolkit is GPUI with GPUI Kit **[D4]**.

Design choices, approved on 18 December 2026:

- The LED is the recurring element: green while running, amber when halted, and the same shape for pins.
- Amber means "where the target is" or "what changed". It is also the single main action.
- Debug mode hides the file tree and gives the space to live data.
- Panels are separated by thin lines, without toolbars or icon strips.

## 10. Performance targets

Targets are goals. All was measured on 30 December 2026 on an Apple M2 Pro with a 120 Hz screen, except where the table names something else. A small computer needs longer: [status.md](status.md#linux-on-arm) tells what was seen on a Raspberry Pi.

| Measure | Target | Measured |
| --- | --- | --- |
| Start to first frame | under 500 ms | 231 to 263 ms. 1.4 s on the first start after a build |
| Live debug view, time to draw a frame | under 8 ms | 2.2 ms median, 2.8 ms at 99% |
| Live debug view, frame rate | Screen rate | 120 frames/s. The window needs a third of one core for it |
| Idle CPU | close to 0% | 0.2% of one core |
| Memory | none set | 128 MB, and 14 MB for the engine |
| Key press to screen | under 16 ms | 4.4 ms median, 9.7 ms at 99%, until the frame is drawn |
| Open a 50 MB ELF with debug information | under 1 s | 0.3 s for 41 MB, with the start of the engine, which then needs 270 MB |
| Step, including refreshed views | under 50 ms | 45 ms with an ESP32-C6, 43 ms with an ESP32 and a J-Link. `blinkwright test-board` tells it for each board |

The live view showed three variables at 1000 samples per second each. To repeat the measurement of the window, copy `firmware/demo` and build the copy:

```bash
BLINKWRIGHT_SPEED=1 BLINKWRIGHT_MEASURE=/tmp cargo run --release -p gui --features measure -- path/to/copy
```

[Pictures of the window](pictures.md) tells more about this mode.

The regular tests enforce counts independent of machine speed. A 16 MiB fill must take 4096 transfers of at most 4096 bytes, and 1000 module lookups share one manifest read. Run `cargo test -p engine --lib a_full_range_fill -- --nocapture` for the elapsed time with an in-memory sink. This measures block preparation, excluding probe latency. Use `cargo test -p tools --lib one_manifest_read -- --nocapture` to time indexing and lookups.

## 11. Testing

The fixtures in `crates/tools/tests/fixtures/west` are reduced examples of Zephyr and Nordic manifests. The ESP-IDF adapter in `tools::sdk::idf` reads literal version numbers and stable targets. Its header samples in `crates/tools/tests/fixtures/idf` cover 5.4 and 6.1 formats. The sample in `crates/engine/tests/fixtures` contains four lines from west with Zephyr 4.4.2. Tests check the formats without installing those SDKs. The archive matrix covers macOS, Windows and Linux on x86-64 and Arm64, including combinations for which a tool is unavailable. It checks catalog metadata only.

- **Unit tests** for decoding and parsing, from recorded data.
- **Emulated chip** for the engine, the command line and the window, which debug the demo program without hardware. These tests are skipped if QEMU is missing.
- **Hardware tests** on real boards with J-Link and ST-LINK.
- **CI** on Linux, Windows and macOS for each branch `check/...` and each pull request. Such a branch goes to `main` by itself when all have passed. Tests with the emulated chip run on Linux. See [decision 30](decisions.md#30-what-comes-to-main-has-passed-on-all-systems).
