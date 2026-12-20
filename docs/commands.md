# Command line and MCP

Both share an engine. See the [hardware log](hardware.md) for the combinations exercised from the command line.

## Creating a project

Launch `blinkwright-ide --welcome` to see the start screen without reopening the last project. Choose **Try the emulator** for a board-free project, **Board examples** for a development kit or **Open or import** for an existing folder. **File → New Project** and the command box open the same wizard from any workspace.

1. Search for a part, board, framework or example. The list includes targets with working generators. The full catalog under project settings also contains names with no generator.
2. Choose a compatible application. Board-specific GPIO examples require the corresponding board.
3. Enter a name and choose the parent with **Browse**. The wizard shows the destination before writing. Use **Back** to revise an earlier choice.
4. Review the build tools and optional debug tools. **Create project** works offline. **Create and build** also compiles when build prerequisites are detected and a target is set. Neither option flashes a device.

To capture the six onboarding screens with the native renderer on macOS, use a fresh output directory. Set `BLINKWRIGHT_COMPACT=1` for the minimum window size. The run checks the wizard steps and exits without creating firmware.

```sh
out=$(mktemp -d)
BLINKWRIGHT_CONFIG="$out/config" BLINKWRIGHT_MEASURE="$out" BLINKWRIGHT_ONBOARDING=1 cargo run -p gui --features measure -- --welcome
```

For a board-free first run with Arm GNU, CMake, Ninja and QEMU for Arm installed, run

```sh
blinkwright starters
blinkwright starters --board emulator
blinkwright new first --board emulator
blinkwright -C first doctor
blinkwright -C first debug
blinkwright -C first detach
```

Project names start with an ASCII letter and contain up to 64 ASCII letters, digits, hyphens or underscores. Use a portable name. With `-C`, creation starts in that exact directory.

| ID | Example | Independent build inside the new folder |
| --- | --- | --- |
| `emulator` | STM32F407 motor control | `cmake --preset debug && cmake --build --preset debug` |
| `stm32f031k6`, `stm32f401cc`, `stm32f401ce`, `stm32f401re`, `stm32f446re` | Empty firmware, reset clocks, no GPIO setup | Same CMake commands |
| `zephyr` | No preset chip or board, no LED required | `west build -b <board>` |
| `esp32c2`, `esp32c3`, `esp32c5`, `esp32c6`, `esp32c61`, `esp32h2`, `esp32p4`, `esp32s2`, `esp32s3`, `esp32s31` | ESP-IDF greeting, default console | `idf.py set-target <id>` then `idf.py build` |
| `nucleo-f031k6`, `nucleo-f401re`, `nucleo-f446re` | Bare-metal LED blink with reset clocks | Same CMake commands |
| `nucleo-f031k6-hal` | HAL blink, STM32CubeF0 1.12.0 | Same CMake commands |
| `nucleo-f401re-hal`, `nucleo-f446re-hal` | HAL blink, STM32CubeF4 1.28.3 | Same CMake commands |
| `nrf52dk/nrf52832` | Zephyr LED blink | `west build -b nrf52dk/nrf52832` |
| `esp32c6-feather`, `esp32` | ESP-IDF serial greeting | `idf.py build` with the ESP-IDF environment active |

The `--board` argument accepts any starter ID, including chip IDs. For example, run `blinkwright new sensor --board stm32f401cc`. Select the exact part and check memory.ld against your hardware, especially when using a bootloader. Changing the debug chip does not regenerate the linker script. For `zephyr`, select a board in project settings before building or use `west build -b` with your own board.

STM32 starters offer Debug and Release presets, a probe choice and space-separated C definitions. Debug uses `-Og` in `build`, Release uses `-O2` in `build/release`. Explicit optimization and definitions apply to both. The generated CMake targets emit firmware.elf, firmware.map, firmware.bin and firmware.hex. To build outside Blinkwright use `cmake --preset release && cmake --build --preset release` or the debug equivalent. Existing projects keep their files.

```sh
blinkwright new sensor --board stm32f401cc --release --optimization Os --define USE_UART --define LEVEL=2 --probe stlink
blinkwright new radio --board zephyr --zephyr-board nrf52840dk/nrf52840
```

MCP `create_project` accepts an optional `options` object with `release`, `analyze`, `optimization`, `defines` (array), `probe` and `zephyr_board`. The latter applies to the generic Zephyr starter only. Choose a board supported by the installed workspace. Name validation does not check SDK availability.

For HAL projects, install the matching firmware package with CubeMX or get [CubeF0 v1.12.0](https://github.com/STMicroelectronics/STM32CubeF0/tree/v1.12.0) or [CubeF4 v1.28.3](https://github.com/STMicroelectronics/STM32CubeF4/tree/v1.28.3) with the HAL and CMSIS device submodules. CMake reads `package.xml` in the matching `STM32Cube/Repository/STM32Cube_FW_F4_V1.28.3` or `STM32Cube/Repository/STM32Cube_FW_F0_V1.12.0` folder under your home directory. For another location set `STM32CUBE_F4_ROOT` or `STM32CUBE_F0_ROOT` to the absolute package directory before starting Blinkwright. Reconfigure after changes. The generated CMake file pins the version. It references the local drivers directly. The templates use reset clocks and contain no pin configuration file for CubeMX.

Under All or Boards, search for an installed nRF52 target such as thingy52 and select the empty Zephyr application. The board ID is filled automatically. The generic Zephyr starter also suggests nRF52 board IDs from the selected workspace. Filter by typing in the board field. The list reads literal identifiers under zephyr/boards/nordic without starting west. Choose the exact board and qualifier, including revisions and emulation modes. You can also type a custom ID. CLI `starters --board zephyr --json` and MCP `check_starter` return these suggestions as `board_ids` when available.

Checks report `detected_version` from local Zephyr and ESP-IDF metadata when available. ESP-IDF automatic build requires an exact match in the literal SUPPORTED_TARGETS list in tools/idf_py_actions/constants.py and a matching soc_caps.h. Missing metadata or a different SDK format can prevent verification. Check `idf.py --list-targets` manually in that case. No SDK code runs during discovery.

The check uses local paths and settings without running SDK scripts. Found tools may still need configuration or compatible versions. Missing tools do not block creation. The JSON report includes vendor links, known download sizes and available install commands.

Use **Install** beside a missing managed tool or run `blinkwright install --board emulator` to install all missing managed packages for that starter. The command prints a fresh check. An empty managed list downloads nothing. The report can still show missing external dependencies. `starters --board ID --json` includes the managed package ID, source URL and SHA-256 digest.

Use **Open guide** to follow the [Zephyr setup for your OS](https://docs.zephyrproject.org/latest/develop/getting_started/index.html) or the [Espressif Installation Manager guide](https://docs.espressif.com/projects/idf-im-ui/en/latest/). Choose **Check again** after installation. SDKs, probes and QEMU use external installers. Creating files alone does not download tools, build, flash or attach to a board.

For an ambiguous output, specify `program = "build/app.elf"` under `[build]` in `blinkwright.toml`. A framework build must supply its application metadata. A failed build blocks programming until a successful build in the current engine. A client timeout stops waiting locally. Inspect the running operation before retrying.

## Importing a CubeMX project

Open the folder containing one original `.ioc` file and `CMakeLists.txt`. Review the chip in project settings and choose **Import**. On the command line, inspect first and confirm the reported part number.

```sh
blinkwright cubemx --json
blinkwright cubemx --import STM32F401RE
```

Inspection reads MCU metadata and suggests a build command. Import checks the chip again and creates only `blinkwright.toml`. Neither operation runs the build, launches CubeMX or replaces files. If the part number is ambiguous, review the target in CubeMX. If CMake files are missing, generate them there and reopen the folder. Check the build command and target before building or programming.

## Viewing files

Use the preview control above a Markdown, .hex, .ihex or .ld source tab. Intel HEX shows addresses, gaps and the first bytes of each segment after validation. Markdown loads no external resources. In a GNU ld MEMORY block select a region to change its origin and length. Use one numeric ORIGIN and LENGTH pair per line. Expressions and includes require manual editing. Review the memory limits in the device documentation before saving. Editor changes support Undo and follow your auto-save setting.

```sh
blinkwright preview firmware.hex
blinkwright preview memory.ld --json
blinkwright preview memory.ld --region FLASH 0x08004000 496K
```

For a memory.ld next to blinkwright.toml, exact STM32F031K6, STM32F401CC, STM32F401CE, STM32F401RE and STM32F446RE targets supply FLASH and RAM limits. Bars show assigned ranges inside each bank. JSON includes the bank origin and size in bytes. Other region names and unknown targets have no device capacity checks. Moving FLASH requires separate bootloader and vector handling. Editing the region alone cannot configure boot behavior. New STM32 templates also enforce bounds and alignment in GNU ld and print memory usage on each link. Older scripts are left unchanged.

The last command prints the complete proposed script and leaves the original intact. MCP accepts an optional `region` object with string fields `name`, `origin` and `length`.

Select a binary image in the workspace or use **View bytes on disk** on any file. The read-only viewer shows offsets, hex and ASCII, 256 bytes at a time. Use Previous, Next, Refresh or Go to offset. Changes in a text editor appear here only after saving. Unknown file types with NUL bytes or invalid UTF-8 also open as bytes.

```sh
blinkwright bytes build/firmware.elf --offset 0x100
blinkwright bytes image.bin --offset 256 --json
```

Offsets are positions in the file. ELF sections and Intel HEX records are not decoded by this command. JSON includes offset, file size and a byte array. The MCP observer accepts workspace-relative paths with forward slashes and these extensions only: .bin, .elf, .axf, .o, .obj, .a, .uf2 and .img.

Use **Open in associated application** in the file menu for .ioc, .ewp, .eww, .uvprojx and .uvmpw. Save changes first and configure the file association in your operating system. Normal clicks open text in the editor.

## Finding a target

Use `blinkwright chips 401CC --sources` to see which local catalogs contributed each name. With `--json`, plain queries return strings while `--sources` returns names and their sources. The chip picker shows the same provenance. Discovery uses installed files and does not connect to a board.

Search for a package, reference or core with `blinkwright chips UFQFPN48 --sources --json`, in the chip picker in project settings or with MCP `list_chips`. The catalog returns the parent part number and its available CubeMX variants (up to 32 per part, 8 cores per variant). Ambiguous or missing sizes stay unknown. Neither memory totals nor package matches select a linker script. The New Project wizard uses the smaller starter catalog.

- STM32CubeMX supplies visible STM32 part numbers from `db/mcu/families.xml`. Set `STM32CUBEMX_DB` to the absolute path of this file for a custom installation. Missing, malformed or oversized databases (over 16 MiB) are skipped.
- Zephyr supplies Nordic SoC variants from the workspace under `zephyr/soc/nordic`. Use the board picker for Zephyr projects. A package name such as `nRF52832_QFAA` may differ from the J-Link device spelling.
- ESP-IDF headers under `components/soc` identify known families present locally, including possible preview targets. Check the active SDK with `idf.py --list-targets` before building.
- Built-in names and starter targets are always available. The optional J-Link library adds its device names.

Results are suggestions. Verify the exact device, memory layout and selected tool support independently. The engine reads its environment at startup.

## Local build hooks

Under project **Build** settings, enter one JSON array for each program and click **Apply local hooks**. The first element must be an absolute executable path (.exe on Windows). Each following element is one literal argument. For scripts choose an interpreter as the program. Only enable scripts you have reviewed, including after changing branches. Do not put credentials in the fields. Local settings are plain text and the CLI shows the arguments.

```sh
blinkwright hooks --before '["/usr/bin/python3","generate.py"]' --after '["/usr/bin/python3","report.py"]'
blinkwright hooks
blinkwright hooks --clear
```

These settings live in the user configuration directory, keyed by canonical project folder. Authorization persists if the folder contents change. Opening a project does not execute hooks. Blinkwright builds run the first program in the project folder, then the build command, then the second program. Each hook inherits the build environment and BLINKWRIGHT_PROJECT and has a 120 second limit. Failure stops the sequence and fails the build. Check for detached processes after cancellation. A separate flash command does not run hooks. Review the normal build command and project files too. Builds execute project code.

## Compiler analysis

For new STM32 projects select a profile with **+ analysis**, pass `new --analyze` or set MCP creation option `analyze` to true. This sets the default for the CMake cache option `BLINKWRIGHT_ANALYZE`. Reconfigure with `cmake --preset debug -DBLINKWRIGHT_ANALYZE=ON` to enable it in an existing build of this template. GCC checks src/main.c with -fanalyzer and additional warnings. Use a compiler with analyzer support. Other translation units, MISRA C and CERT C checks are outside this profile.

## Cancelling a build

Use **Project → Cancel Build**, the square button during a local build, or `blinkwright cancel-build` from another terminal in the project. The command acknowledges the request. Wait for the original build to finish before starting a replacement. A cancelled build returns a failure exit code and its JSON report contains `"cancelled": true`. Automatic debugging and programming stop at that point. On Unix, cancellation stops waiting for output from detached processes. Detached tools may keep changing build files. Check that they have finished and rebuild successfully before flashing.

The engine can stop a compiler process group on Unix or request termination of the Windows process tree. Independently detached tools may survive. The command only targets builds. It never interrupts the IDE's flash operation. Keep flashing outside custom build commands.

## Recovery copies

With history enabled, after a typing pause the editor writes plain text copies beside the local project history. **File → Show Recovery Copies** reveals the folder. After a crash, compare the copy with the source and copy back the edits you want. Older copies stay until you remove them. A normal save or explicit discard removes the current editor's copy. The last keystrokes before a crash may be missing. Treat the recovery folder as private source code.

## Command line

`blinkwright <command> --help` explains each command. All of them find the project from the current folder, or with `-C <folder>`. With `--json` the result is JSON. The exit code is 0 for success and 1 for a failure.

The window and the command line share one session: halt in one, and read a variable in the other.

```text
blinkwright starters [--board ID]           List templates or check local tools
blinkwright new <name> --board <id>         Create a new child folder
blinkwright init [--chip <name> | --board <name>] [--probe <id>] [--interface swd|jtag] [--speed <kHz>]
blinkwright doctor                          Which programs are installed
blinkwright install --board ID              Install missing managed tools for this starter
blinkwright install [tool]...               Download the missing ones: compiler, cmake, ninja, clangd
blinkwright probes
blinkwright chips [text] [--sources]
blinkwright boards [text]                   Boards of Zephyr, for init --board
blinkwright ports                           Serial ports

blinkwright build
blinkwright cancel-build                    Request cancellation of this project’s build
blinkwright debug [--no-build]              Build, write to the chip, stop at main
blinkwright flash [--no-build]              Build, write to the chip, start without debugging
blinkwright attach                          Connect without disturbing the program
blinkwright detach
blinkwright status

blinkwright test-board [--record <hardware.toml> --setup <name> --board <name>]    Try every function on the board

blinkwright run [--wait]
blinkwright halt
blinkwright step [over|into|out|instruction]
blinkwright run-to <file>:<line>
blinkwright reset [--halt]
blinkwright break add <file>:<line>... [--if <condition>] [--skip <n>] [--print <text>]
blinkwright break data <expression> [--on change|write|read|any] [--if ...] [--skip ...] [--print ...]
blinkwright break remove <file>:<line>|<variable>... | list | clear

blinkwright assembly [function|address]     Instructions, mixed with the source
blinkwright stack
blinkwright stack --measure | --use         How full the stack is, and its highest use
blinkwright threads [<name>|<address>|running]    Threads of FreeRTOS or Zephyr. A name looks at that one
blinkwright timing [--seconds <s>]          Where the time goes: functions, interrupts, sleep. Over the SWO pin
blinkwright locals [--frame <n>] [--format hex|binary]
blinkwright get <expression>... [--format hex|binary]
blinkwright set <expression> <value>
blinkwright watch <expression>... [--rate <Hz>] [--seconds <s>]      CSV
blinkwright registers
blinkwright memory read <address> [length] [--output <file>]
blinkwright memory write <address> <bytes>
blinkwright memory find <address> <length> <bytes>
blinkwright memory fill <address> <length> [byte]
blinkwright memory compare [<address> <file>]    The compiled program without an address
blinkwright peripheral list
blinkwright peripheral read <peripheral>[.<register>]
blinkwright peripheral write <peripheral>.<register>[.<field>] <value>
blinkwright log [--seconds <s>]             Text from the program over RTT, and from breakpoints that print
blinkwright serial [--port <p>] [--baud <n>] [--reset] [--seconds <s>]   Text over a serial port, both ways
blinkwright mcp [--allow observe|control|modify]
```

Example for an automated test:

```bash
blinkwright debug && blinkwright run
blinkwright get motor.state --json
```

### Zephyr and ESP32

Blinkwright recognises both kinds of projects and uses the tools of the installed framework. No script has to run first. `blinkwright doctor` shows which installation it found.

```bash
blinkwright init --board nrf52840dk/nrf52840     # Zephyr: the board tells the chip
blinkwright debug

blinkwright init --chip ESP32-C3                 # ESP-IDF
blinkwright debug                                # with a debug probe
blinkwright flash && blinkwright serial --reset  # with a serial port only
```

To debug an ESP32:

| Chip | What to connect |
| --- | --- |
| ESP32-C3, C5, C6, C61, H2, P4, S3 | A USB cable to the port of the chip itself. Boards with two ports mark it USB, the other one UART or COM |
| ESP32, ESP32-S2, ESP32-C2 | An ESP-Prog or a J-Link at the JTAG pins. An ST-LINK does not work |

| JTAG pins | TCK | TMS | TDI | TDO |
| --- | --- | --- | --- | --- |
| ESP32 | GPIO13 | GPIO14 | GPIO12 | GPIO15 |
| ESP32-S2 | GPIO39 | GPIO42 | GPIO41 | GPIO40 |
| ESP32-C2 | GPIO6 | GPIO4 | GPIO5 | GPIO7 |

A program that uses these pins, or the USB pins of the chip, ends the connection. Live values of an ESP32, S2 or S3 stop the program for a moment each time, because only the core itself can read its memory there.

Without a board, `probe = "emulator"` runs a program for the ESP32, ESP32-C3 or ESP32-S3 on this computer. An S3 needs `CONFIG_ESP_CONSOLE_SECONDARY_NONE=y` for this, because the emulator has no USB port.

After a crash, `serial` adds the place in the source to each address:

```text
MEPC    : 0x42006bde  RA      : 0x42006c1c
--- 0x42006bde: write_to at main/hello_world_main.c:7
--- 0x42006c1c: app_main at main/hello_world_main.c:18
```

The port and its speed are `port` and `baud` under `[debug]` in `blinkwright.toml`. A bootloader or a SoftDevice goes into `extra = ["softdevice.hex"]` under `[build]`.

### Threads

FreeRTOS needs no preparation. A Zephyr program needs these lines in `prj.conf`:

```text
CONFIG_DEBUG_THREAD_INFO=y
CONFIG_THREAD_STACK_INFO=y
CONFIG_INIT_STACKS=y
```

The first one gives the list, the second one the size of each stack, and the last one its highest use.

### The SWO pin

With a J-Link or an ST-LINK, a Cortex-M3 or newer can send text and its timing over one pin, without stopping. Connect SWO of the chip to the probe. The boards of ST have this connection already.

| Chip | Pin |
| --- | --- |
| STM32 | PB3 |
| nRF52832 | P0.18 |
| nRF52833, nRF52840 | P1.00 |

`timing` uses it only while it measures. With `swo = true` under `[debug]` in `blinkwright.toml` it is on in every session, and text that the program writes with `ITM_SendChar` appears in the log. The speed of the core comes from `SystemCoreClock`. A program without this variable needs `core_clock_hz = 64000000` under `[debug]`.

A chip can keep only a few of these messages until the pin has sent them. If several interrupts come at the same moment, some are missing, and their number is too low. `timing` then tells how many gaps there were.

### Programs that sleep

An STM32F2 or F4 switches its bus off while the core sleeps, and a debugger then reads wrong bytes without any error. Blinkwright notices this and keeps the clock of DMA1 on while debugging, which keeps the bus on. The output says so, because a program that uses DMA1 must still switch this clock on itself.

### Rules of breakpoints

- `--if 'motor.duty > 0.9 && state != IDLE'` stops only when an expression in C is true.
- `--skip 100` passes 100 times first.
- `--print 'speed {motor.speed_rpm}, flags {flags,hex}'` prints and goes on, without a change to the source.
- `break data motor.duty` stops when the variable changes, and tells the old and the new value. The chip does this itself, with about four units.

A rule halts the core for a moment each time. The program runs much slower if this happens thousands of times per second.

## AI assistants

`blinkwright mcp` gives an assistant tools for one project, over the [Model Context Protocol](https://modelcontextprotocol.io). The assistant starts it and talks to it over standard input and output. Versions 2026-07-28 and 2024-11-05 to 2025-11-25 of the protocol are supported. For example, in Claude Code:

```bash
claude mcp add blinkwright -- blinkwright -C /path/to/project mcp --allow control
```

The assistant works in the same session as the window, so you see each stop and can take over at any time.

`--allow` sets what it may do. Without it, the assistant can only read. Each level includes the ones before, and [architecture.md](architecture.md#7-safety-rules) defines them.

| Tool | Level | Purpose |
| --- | --- | --- |
| `status` | Observe | Chip, probe, and where and why the program stopped. Explains a crash |
| `read_variables` | Observe | C expressions, with types and members |
| `list_variables` | Observe | Find global and static variables |
| `record_variables` | Observe | Record numeric samples while running. A stream gap or more than 32 MiB of sample data invalidates the recording. |
| `read_stack` | Observe | Active functions with their local variables |
| `read_stack_use` | Observe | How full the stack is, and its highest use |
| `read_threads` | Observe | Threads of FreeRTOS or Zephyr with their state, stack and functions |
| `read_assembly` | Observe | Instructions of a function, mixed with the source |
| `read_registers` | Observe | Registers of the core |
| `read_memory` | Observe | Bytes of RAM and flash |
| `find_in_memory`, `compare_flash` | Observe | Search for bytes, and check that the chip has the compiled program |
| `list_peripherals`, `read_peripheral` | Observe | Registers decoded into fields |
| `read_log` | Observe | Return up to 200 recent RTT, serial and logpoint lines. History holds up to 5000 lines or 2 MiB. Lines over 64 KiB retain a marked tail. `older_lines_left_out` counts omitted complete lines. |
| `list_breakpoints` | Observe | With the number of hits |
| `install_starter_tool` | Modify | Download one missing managed package for this user with a board ID and a package ID from `check_starter`, then repeat discovery |
| `build_hooks` | Observe | Report whether local before and after programs are enabled |
| `preview_file` | Observe | Preview Markdown, Intel HEX or a GNU linker script in the workspace, optionally returning a linker draft |
| `read_binary_page` | Observe | Read a binary `file` inside the workspace starting at an optional numeric byte `offset` |
| `list_chips` | Observe | Search by optional `text`, returning sources, total count and up to 100 names |
| `inspect_cubemx` | Observe | Read the chip and proposed build command in the current folder |
| `import_cubemx` | Modify | Confirm `expected_chip` and create settings for a CubeMX CMake project |
| `check_starter` | Observe | Check tools for a board ID without creating files |
| `list_starters` | Observe | Offline starter IDs, frameworks and tool requirements |
| `create_project` | Modify | Create a new child directory using `name` and `board` without changing the active project |
| `cancel_build` | Control | Request cancellation of the project build, even if another client started it. Cancelling an MCP request itself only targets its own build |
| `build_project` | Control | Runs the build command of the project, returns errors with their place |
| `connect`, `disconnect` | Control | Without disturbing the program |
| `control_program`, `run_to_line` | Control | Run, halt, step, reset |
| `open_serial`, `send_serial` | Control | Serial port of the board |
| `set_breakpoint`, `stop_at_variable`, `remove_breakpoint` | Control | With conditions, counts and messages |
| `measure_timing` | Control | Share of the time of each function and interrupt, over the SWO pin |
| `measure_stack` | Control | Begins to measure the highest use of the stack |
| `program_chip` | Modify | Write the compiled program, stop at `main` |
| `write_variable`, `write_memory`, `write_peripheral` | Modify | |

The engine refuses every read of an assistant that would change a register, such as the data register of a UART.
