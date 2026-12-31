<div align="center">

<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/readme-dark.png">
    <img src="assets/brand/readme-light.png" alt="Blinkwright™" width="430">
  </picture>
</h1>

<p><strong>A native, debugger-first IDE for embedded firmware.</strong></p>
<p>Edit, build, program and inspect microcontrollers with one shared debug engine.</p>

<a href="docs/architecture.md"><img src="docs/images/readme-rust.svg" alt="Built with Rust and GPUI"></a>
<a href="docs/status.md"><img src="docs/images/readme-status.svg" alt="Development preview"></a>
<a href="docs/commands.md"><img src="docs/images/readme-interfaces.svg" alt="GUI, CLI and MCP interfaces"></a>

<p>
  <a href="#quick-start">Quick start</a> ·
  <a href="#what-blinkwright-does">Features</a> ·
  <a href="#hardware-and-toolchains">Hardware</a> ·
  <a href="#one-engine-three-interfaces">Architecture</a> ·
  <a href="#development-status">Roadmap</a> ·
  <a href="#contributing">Contributing</a>
</p>

</div>

<p align="center">
  <img src="docs/images/debug-halted.png" alt="Blinkwright debugging a motor controller, halted at a breakpoint with live variables, plots, registers and call stack" width="100%"><br>
  <sub>Motor control demo running on an emulated STM32F407, with source-level debugging and live signal plots.</sub>
</p>

> [!NOTE]
> **Early development.** The application and board-free debugging can be tried on macOS, Windows and Linux today. Selected physical board and probe combinations have been tested. Broader hardware validation is still in progress. See the [current status](docs/status.md) and [hardware evidence](docs/hardware.md).

## What Blinkwright does

Blinkwright brings firmware editing, toolchain orchestration and low-level inspection into one native workspace. It is built for the engineer who needs to see what the processor and peripherals are doing while investigating a real system.

| **Debugging & live data** | **Editing & navigation** |
| --- | --- |
| Source breakpoints, watchpoints, stepping, call stacks, disassembly, core registers, memory and SVD peripheral fields. Inspect variables while firmware runs and plot or record samples at the reported acquisition rate. | Native workspace, syntax highlighting, clangd completion and diagnostics, symbol navigation, references and rename. File previews for Markdown, Intel HEX, linker scripts and maps. |
| **Build & project management** | **Hardware & automation** |
| Offline starters for bare-metal STM32, STM32 HAL, Zephyr, ESP-IDF and the Pico SDK. CMake profiles, ordered build hooks, linker memory regions with reserved ranges, map comparisons and binary search. | Native probe backends, serial monitoring, RTT and selected SWO features. A CLI and an MCP server use the same debug session as the desktop application. |

<p align="center"><sub>Implemented features range from demonstrated capabilities to development previews. See the <a href="docs/features.md">complete feature registry</a> for individual evidence and limitations.</sub></p>

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/debug-peripherals.png" alt="SVD peripheral registers and bit fields in the debugger"><br>
      <strong>Inspect the hardware</strong><br>
      <sub>Peripheral registers expose individual fields and values beside live debug state.</sub>
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/edit-suggestions.png" alt="C structure member completion in the source editor"><br>
      <strong>Write firmware with context</strong><br>
      <sub>Code intelligence uses clangd and the project's compilation database when available.</sub>
    </td>
  </tr>
</table>

## Quick start

### 1. Run the desktop IDE

[Download Blinkwright](https://www.blinkwright.com/download/) for macOS, Windows or Linux. The command `blinkwright` works in its terminal.

To work on Blinkwright itself, or for another system, build it. Install [Rust through rustup](https://rustup.rs) and work from a checkout of this repository. The toolchain version is pinned in [`rust-toolchain.toml`](rust-toolchain.toml).

```bash
cargo run --release -p gui -- firmware/demo
```

This opens the included motor-control demonstration. Press **F5** to build and start debugging using QEMU, without connecting a physical board.

For this demonstration, install **Arm GNU Toolchain**, **CMake**, **Ninja** and **QEMU for Arm**. The IDE's **Settings → Tools** shows what is available and can install managed host tools. [QEMU](https://www.qemu.org/download/) is installed separately. Version 11 or later is recommended, and versions before 10 do not work.

On macOS, build a local development application with the Blinkwright icon for Finder and the Dock.

```bash
cargo xtask app
open "target/Blinkwright.app"
```

### 2. Try the same workflow from a terminal

```bash
cargo install --locked --path apps/cli
blinkwright install --board emulator
blinkwright -C firmware/demo debug
blinkwright -C firmware/demo run
blinkwright -C firmware/demo watch motor.speed_rpm --seconds 2
blinkwright -C firmware/demo detach
```

The CLI attaches to the same engine as the desktop when they use the same project folder. Use `--json` for machine-readable command results and `blinkwright --help` for all available commands.

### 3. Start or open your own project

Choose **File → New Project** or create a project from a terminal.

```bash
blinkwright starters
blinkwright starters --board stm32f401cc
blinkwright new sensor --board stm32f401cc
blinkwright -C sensor build
```

The wizard guides target selection and checks the tools before creation. One button installs what is missing, such as the compiler or an SDK. The J-Link software comes from its vendor. Standalone project files remain buildable with the corresponding toolchain outside the IDE.

A folder that was made with STM32CubeIDE, STM32CubeMX, Keil µVision, IAR, the nRF Connect SDK, Zephyr, ESP-IDF or the Pico SDK, or that has [a makefile](docs/commands.md#projects-with-a-makefile), opens with **File → Open Folder**. Blinkwright lists what the project needs, and one button installs what is missing, such as a compiler, a version of the nRF Connect SDK or a module of Zephyr. In a terminal, `blinkwright needs --install` does the same. **Settings → Packages** shows how much room the installed SDKs take and removes those you no longer need. What was tried with real projects, and what does not work yet, is in the [current status](docs/status.md).

[Project creation and setup guide](docs/commands.md#creating-a-project) · [Firmware examples](firmware/README.md)

## Hardware and toolchains

Blinkwright integrates vendor software where available, including SEGGER J-Link, STM32CubeProgrammer, Zephyr and ESP-IDF. It uses its own ST-LINK debug driver and vendor programming tools for STM32.

| Family / environment | Development path |
| --- | --- |
| STM32 | Bare-metal or HAL starters, Arm GNU, CMake and Ninja. [Arm's LLVM compiler](docs/commands.md#building-with-llvm) is optional. ST-LINK or J-Link. HAL starters exist for [nearly every STM32](docs/commands.md#any-stm32-with-sts-hal). Create projects with a file for pins and clocks in CubeMX or CubeMX2, or open existing CMake projects of both, and makefiles. [Import projects](docs/commands.md#importing-a-project-of-another-tool) of STM32CubeIDE, Keil µVision and IAR, and build them with Arm GNU. |
| Raspberry Pi RP2040, RP2350 | Projects of the Pico SDK: build, upload over USB with picotool, and debug with a J-Link. |
| Nordic nRF | Zephyr boards, your own boards and samples. [Versions of the nRF Connect SDK](docs/commands.md#versions-of-the-nrf-connect-sdk) side by side, one for each project. Projects of its extension for VS Code open as they are. J-Link and supported ST-LINK workflows. |
| ESP32 | ESP-IDF starters, Espressif OpenOCD and USB or external JTAG as appropriate for the device. |
| Emulated targets | QEMU-backed firmware development and regression tests without physical hardware. |

### What was tested

Blinkwright runs on macOS with Apple Silicon, Windows and Linux.

- [Tested boards, systems and known problems](docs/status.md)
- [Results of each check on real boards](docs/hardware.md)

Look there before you work with a chip or probe that is new to you, and select the exact chip and probe in the project settings.

## One engine, three interfaces

The desktop, command line and AI assistants share a background engine that owns the physical or emulated target. Each client receives the same debug events, so the state of a firmware session remains consistent across tools.

```mermaid
flowchart LR
    IDE[Desktop IDE] --> Engine[Debug engine]
    CLI[CLI] --> Engine
    MCP[MCP server] --> Engine
    Engine --> Probes[J-Link · ST-LINK · OpenOCD]
    Engine --> QEMU[QEMU emulator]
    Engine --> Build[CMake · west · ESP-IDF]
```

A native Rust workspace separates the UI, engine, symbol processing, projects, probes and language services. Requests and events pass through a versioned local protocol. The engine centralizes access to probes and checks operations that can change the target.

[Explore the architecture](docs/architecture.md) · [Design decisions](docs/decisions.md)

### AI-assisted firmware development

Run Blinkwright as a Model Context Protocol (MCP) server for a project.

```bash
blinkwright -C /path/to/project mcp --allow observe
```

An MCP client can inspect the connected session, variables, stack, registers and build information according to its configured permission level.

| Permission | Operations |
| --- | --- |
| `observe` | Read target state, memory, variables, logs and project metadata |
| `control` | Build and control execution, step and manage breakpoints |
| `modify` | Additionally authorize memory writes, programming and supported project changes |

For an example client configuration and the full tool reference, see [AI assistants](docs/commands.md#ai-assistants). The default level is `observe`.

`blinkwright skill install` teaches Claude Code, Codex, Cursor and other assistants how to work with Blinkwright, see [the skill](docs/commands.md#the-skill).

### A portable project file

Each project can describe its target, probe and build configuration in a small, human-readable `blinkwright.toml` file. This is the configuration of the included emulator demo.

```toml
[project]
name = "motor-control"

[target]
chip = "STM32F407VG"

[debug]
probe = "emulator"
watch = ["motor.speed_rpm", "motor.current_ma", "motor.duty"]
```

## Development status

<!-- progress: written by `cargo xtask features` -->
**222 of 234 functions are done** and 6 can be tried as a preview.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/progress-dark.svg">
  <img src="docs/images/progress-light.svg" alt="Functions done in each step: Editor 38 of 38, Run control 17 of 17, Live inspection 27 of 28, Build and projects 44 of 46, Version control 18 of 18, Automation 10 of 10, Nordic, ESP32 and Zephyr 18 of 19, Trace and timing 9 of 10, More hardware 4 of 9, Automatic updates 7 of 7, Targets and project settings 9 of 9, Zephyr without a second IDE 15 of 15, Open any project 6 of 8">
</picture>
<!-- /progress -->

The feature registry is generated from `features.toml` and ties completed items to tests or screenshots. The hardware log keeps physical evidence separate from emulator results.

[All features](docs/features.md) · [Roadmap](docs/roadmap.md) · [Current status](docs/status.md)

## Repository guide

`apps` has the window and the command line, `crates` the engine and its parts, `firmware` the programs for tests, and `docs` the documents. The [architecture](docs/architecture.md#2-repository-layout) explains each folder.

## Contributing

Contributions in firmware, debugging, build systems, UI, documentation and hardware verification are welcome.

1. Read [how to contribute](CONTRIBUTING.md) and the [development status](docs/status.md).
2. Reproduce the problem or choose an item from the [feature registry](docs/features.md).
3. Run the workspace checks before submitting changes.

```bash
cargo xtask check
```

Update generated feature pages with `cargo xtask features` after changing `features.toml`. For physical validation, follow the [hardware test procedure](docs/hardware.md), which records the exact board, probe and passed checks. Hardware evidence must be reviewed before promoting a feature to done.

Build outputs and caches are local development artifacts. Cargo's `target/` and firmware build directories are excluded by `.gitignore`. The source and test fixtures belong in version control. To reclaim Rust build space when needed, run `cargo xtask clean` from the workspace. Firmware examples can be rebuilt separately.

### Further reading

- [What each release brought](CHANGELOG.md)
- [Architecture and crate boundaries](docs/architecture.md)
- [CLI and MCP reference](docs/commands.md)
- [Hardware test matrix](docs/hardware.md)
- [Research and vendor references](docs/research.md)
- [Decisions and their reasons](docs/decisions.md)

You can also [support Blinkwright](https://www.blinkwright.com/#support).

## License

Blinkwright is free software under either of these licences, at your option:

- [MIT](LICENSE-MIT)
- [Apache License, Version 2.0](LICENSE-APACHE)

See the [Blinkwright™ trademark policy](TRADEMARK.md) for using the name and logo in forks, distributions and reviews.

The [grammar for linker scripts](crates/grammars/linkerscript/README.md) is a copy of another project under the MIT licence. Software of the chip vendors, which Blinkwright uses or downloads, has its own licences.
