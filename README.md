# Blinkwright IDE

A fast, native, open-source IDE for microcontroller firmware, built around the debugger.

**Status: early development.** The editor can be used, and the debugger works on an emulated STM32F4 and nRF51. The [hardware log](docs/hardware.md) lists the board and probe combinations checked from the command line. Native tests of the Windows and Linux GUI are pending.

![The program halted at a breakpoint, with live variables, call stack and registers, on the emulated chip.](docs/images/debug-halted.png)

## Progress

<!-- progress: written by `cargo xtask features` -->
**28 of 120 functions are done** and 57 can be tried as a preview.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/progress-dark.svg">
  <img src="docs/images/progress-light.svg" alt="Functions done in each step: Editor 22 of 29, Run control 3 of 17, Live inspection 0 of 27, Build and projects 1 of 14, Automation 0 of 4, Nordic, ESP32 and Zephyr 2 of 16, Trace and timing 0 of 7, More hardware 0 of 6">
</picture>
<!-- /progress -->

[All functions](docs/features.md) · [Roadmap](docs/roadmap.md)

## Goals

- **Fast.** Native Rust application, no browser engine and no JVM.
- **A complete IDE.** Workspaces, files, editing, code navigation and builds.
- **Debug first.** Live variables, memory, peripherals, faults and trace are the centre of the product, not an add-on to a text editor.
- **One engine, three interfaces.** Everything the GUI can do with a target is also available from a command line and from an MCP server.
- **Open toolchains.** GCC and LLVM based, with CMake and Ninja.
- **Easy to extend.** A new microcontroller is mostly data. A new probe is one module.
- **macOS, Windows and Linux.**

The first supported probes are J-Link and ST-LINK. The first targets are Arm Cortex-M, starting with STM32.

## Non-goals

- A general-purpose editor, or a VS Code clone with an extension marketplace.
- A replacement for vendor pin and clock configurators such as STM32CubeMX. Blinkwright works with the projects they generate.
- Proprietary compilers.

## Start a project

Choose **File → New Project** or run `blinkwright starters` to see the available boards and tools. The [quick start](docs/commands.md#creating-a-project) includes a demo for QEMU and templates for STM32, Nordic and ESP32. Project creation is offline. Install the required SDK before building.

## Try it

Requires [Rust](https://rustup.rs). This opens a small motor control project:

```bash
cargo run --release -p gui -- firmware/demo
```

Press F5 to build it and to debug it on an emulated chip, without a board. This needs the [Arm GNU Toolchain](https://developer.arm.com/downloads/-/arm-gnu-toolchain-downloads), CMake, Ninja and [QEMU](https://www.qemu.org/download/). The window *Settings, Tools* shows which of them were found, and downloads the compiler, CMake, Ninja and [clangd](https://clangd.llvm.org/installation) if they are missing. `blinkwright install` does the same without a window. QEMU must be installed by hand.

The same from the command line:

```bash
cargo install --path apps/cli
cd firmware/demo
blinkwright debug
blinkwright run
blinkwright watch motor.speed_rpm --seconds 2
blinkwright peripheral read TIM2
```

For a real board, choose the chip and the probe in the project settings. J-Link needs the [J-Link Software](https://www.segger.com/downloads/jlink/), and ST-LINK needs [STM32CubeProgrammer](https://www.st.com/en/development-tools/stm32cubeprog.html) to write programs to an STM32. For an nRF51 or nRF52, it needs nothing else.

![Registers of a serial port with their fields, while the program is halted](docs/images/debug-peripherals.png)

![Completion of the members of a structure, with their types](docs/images/edit-suggestions.png)

### Zephyr and ESP32

Open the folder of a project for [Zephyr](https://docs.zephyrproject.org/latest/develop/getting_started/) or [ESP-IDF](https://docs.espressif.com/projects/esp-idf/) and choose the board or the chip. F5 does the rest, with the installed framework. A Zephyr program is debugged like any other. An ESP32-C3, C6 or S3 needs only a USB cable to its own USB port to be debugged, and [the others](docs/commands.md#zephyr-and-esp32) a JTAG adapter. Its text appears below the editor, where a crash is explained with lines of the source. [More](docs/commands.md#zephyr-and-esp32)

## Documents

| Document | Content |
| --- | --- |
| [Guide](AGENTS.md) | Rules, commands and lessons, for people and AI assistants |
| [Delivery plan](docs/delivery.md) | Reliability, onboarding, verification and distribution checklist |
| [Status](docs/status.md) | Where the work stands, what comes next, known problems |
| [Architecture](docs/architecture.md) | Processes, crates, extension points, safety rules |
| [Features](docs/features.md) | Every function and its state, with proof for what is done |
| [Roadmap](docs/roadmap.md) | Order of work |
| [Commands](docs/commands.md) | Command line, and tools for AI assistants |
| [Tests on real boards](docs/hardware.md) | What was tested on which chip and probe, and how to add a test |
| [Research](docs/research.md) | What existing tools do, what we can build on, and sources |
| [Decisions](docs/decisions.md) | Choices made and still open |

## Contributing

A test on your own board helps most. [This page](docs/hardware.md) explains how: one command does it and keeps the result.

`features.toml` lists every function. To change the state of one, edit its line and run:

```bash
cargo xtask features
```

This updates the pages and the picture above. A function can be marked as done only with the name of a test, or a picture, that shows it.
