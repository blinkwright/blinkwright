# Research

Compiled on 18 December 2026 from public documentation. Features were studied for what they do. No code or visual design was copied.

## What established tools offer

| Tool | Features worth learning from | Lesson |
| --- | --- | --- |
| **IAR Embedded Workbench** (C-SPY) | Separate Auto, Locals, Watch, Live Watch and Statics views. Breakpoints that run a macro and continue. Data log of up to four locations. Timeline, power log, batch tool `cspybat` | Be explicit about when a value was read. Automate everything |
| **Keil µVision** | Logic Analyzer for up to four variables. Event Recorder, which works without SWO or ETM. Code coverage and timing through ETM | Offer a useful path that needs no special pins |
| **STM32CubeIDE** | Live Expressions, peripheral registers, SWV views, fault analyser, build analyser, static stack analyser | These analysers are what users would miss most |
| **SEGGER Ozone** | Opens an ELF from any toolchain. Snapshots that reopen without hardware. One time axis for code, data and power. Automation socket | Closest model for a debugger that stands alone |

Common limits stated in their documentation:

- IAR Live Watch needs variables with a static location.
- SWO bandwidth is limited, so IAR notes that PC sampling, interrupt logs and data logs usually cannot all run at high rates.
- Full instruction trace needs ETM pins or an on-chip trace buffer, and normally a special probe.

### Functions to learn from in IAR C-SPY

Read in the documentation of version 9.70.

| Window | What it does well |
| --- | --- |
| **Live Watch** | Reads variables with a fixed address while the program runs |
| **Memory** | Edit and fill, several windows, live update, breakpoints on an address or a range |
| **Symbolic Memory** | Shows memory as variables with name, value and type |
| **Registers** | Search, own groups, a format for each register, changes marked, save to a file, warning when a read has side effects |
| **Stack** | Content with variables and functions, and a usage bar with a limit |
| **Data log and timeline** | Up to four variables, with interrupts and call stack on the same time axis |

### Opportunities

- Live Expressions have several reliability reports on ST's community forum, including for version 2.1.1.
- ST removed STM32CubeMX from STM32CubeIDE 2.0 and says its focus is moving to VS Code. Developers who want neither Eclipse nor VS Code have few open options.
- MCUViewer, a popular live variable viewer, is now closed source.
- We found no open-source, native IDE that combines live data, CLI and MCP on one session. Several MCP servers for probes exist, but they are separate tools.

## What we can build on

| Component | Version seen | Licence | Use |
| --- | --- | --- | --- |
| nusb | 0.2.9 | Apache-2.0 OR MIT | USB access for our drivers |
| gimli | 0.34.1 | MIT OR Apache-2.0 | DWARF |
| object | 0.41.1 | Apache-2.0 OR MIT | ELF |
| svd-parser | 0.14.10 | MIT OR Apache-2.0 | Peripheral descriptions |
| rmcp | 3.16.0 | Apache-2.0 | MCP server |
| tree-sitter | 0.27.3 | MIT | Syntax highlighting |
| GPUI | 0.3.0, 9 December 2026 | Apache-2.0 | GUI |
| GPUI Kit (gpui-component) | 1.0.0 | Apache-2.0 | Docking, code editor, tables, charts |

The `itm` crate was last updated in 2022, so we plan our own decoder. probe-rs 0.32 was considered for probe access and set aside, see [decisions.md](decisions.md#3-probe-access).

### GUI engines used by comparable Rust applications

| Application | Engine |
| --- | --- |
| Zed (code editor) | GPUI |
| SolidCraft (CAD) | egui 0.37 and wgpu 30, with its own modified copy of egui |
| GridCraft, DeckCraft (spreadsheet, slides) | egui 0.37, with their own modified copies |
| ArtCraft (creative tool) | Tauri, so a web page in a native window |

SolidCraft also pairs its application with a CLI and an MCP server, the same structure planned here.

### Official ST-LINK software

ST offers several pieces, and none of them is a complete debug library.

| Software | Offers | Missing for a debugger |
| --- | --- | --- |
| STM32CubeProgrammer API (C library) | Connect to V2, V2-1 and V3, also without halt or reset. Read and write memory, flash, erase, verify, option bytes, external loaders, protection | Halt, step, breakpoints, registers, SWO |
| ST-LINK GDB server | Full debugging and SWO through the GDB protocol. Can share the probe | It is a separate program, so each request passes through the GDB text protocol |
| STLinkUSBDriver library | Sends raw commands to V1, V2, V2-1 and V3 | Everything above command transport |
| STM32CubeProgrammer command line | Halt, run, step, registers, SWV | One process per command, so far too slow for live data |

**ST's OpenOCD** ([source](https://github.com/STMicroelectronics/OpenOCD), branch `openocd-cubeide-r7`) supports all STM32 families and all ST-LINK models. We read it to learn the protocol and copy no code from it. It is useful for:

- The commands of the ST-LINK: run control, registers, 8, 16 and 32-bit memory access, access ports, reset line, SWO up to 2.25 MHz on V2 and 24 MHz on V3.
- The ST-LINK server protocol on TCP port 7184, which lets several programs share one probe.
- The kernel structures of FreeRTOS, ThreadX, Zephyr and others, for the task list.

**STM32CubeIDE for VS Code** ([documentation](https://dev.st.com/stm32cube-docs/stm32cubeide-vscode/latest/en/index.html)) debugs through the ST-LINK GDB server. Its Live Watch reads 4 times per second by default. Its documentation lists no SWV view. ST now distributes compilers and tools as separate bundles, which is a model for our own toolchain download.

The API was read from ST's own header files. The library itself is not installed on the development computer yet.

## Constraints found

### Probes

- **J-Link library:** exports run control, flash, RTT, SWO, High-Speed Sampling and power trace functions. Version 7.88h, from 2023 and included in STM32CubeIDE for Mac, is Intel-only. Version 10.14 is native on Apple Silicon: our driver loads it and reads its version.
- **J-Link SDK:** applications built with it may be used only inside the customer's company unless SEGGER authorises distribution. SEGGER allows redistribution of the library file itself, for use with genuine J-Links.
- **ST-LINK:** our driver accepts V2 firmware J26 or later and V3 firmware J3 or later. Windows needs ST's USB driver.
- **Linux:** needs a udev rule.
- **macOS:** needs no driver.

### Compilers

- **Arm GNU Toolchain:** Homebrew lists 16.2.rel1. Arm's guide uses 15.3.rel1, which covers Linux x86-64 and AArch64, Windows x86-64, and Apple Silicon only on macOS.
- **Arm Toolchain for Embedded (LLVM):** 23.1.0. Intel Mac support is deprecated. Its default C library is moving from picolibc to LLVM libc. For macOS there is only a disk image. Its linker writes another kind of map than GNU ld, without the memory regions, and its debug information keeps addresses in a table.

## Not verified

- ST's full STM32CubeIDE manual could not be read. Its feature list comes from summaries and should be checked before we claim parity.
- The redistribution terms of vendor SVD files and flash algorithms.
- Real sampling rates with each probe. This needs measurements on hardware.
- GPUI on Windows and Linux with our kind of workload.
- Our probe drivers on real hardware. So far they are tested only with simulated replies.

## Sources

**IAR:** [variables](https://docs.iar.com/ewarm/9.7x/en/c-spy-debugging/variables-and-expressions/introduction-to-working-with-variables-and-expressions.html), [breakpoints](https://docs.iar.com/ewarm/9.7x/en/c-spy-debugging/breakpoints/introduction-to-setting-and-using-breakpoints.html), [trace](https://docs.iar.com/ewarm/9.7x/en/c-spy-debugging/trace/introduction-to-using-trace.html), [power](https://docs.iar.com/ewarm/9.7x/en/c-spy-debugging/power-debugging/introduction-to-power-debugging.html), [batch mode](https://docs.iar.com/ewarm/9.7x/en/c-spy-debugging/the-c-spy-command-line-utility-cspybat/using-c-spy-in-batch-mode.html)

**Keil:** [Serial Wire Viewer](https://learn.arm.com/learning-paths/microcontrollers/uv_debug/4_swv/), [ETM trace](https://learn.arm.com/learning-paths/microcontrollers/uv_debug/5_etm_trace)

**ST:** [STM32CubeIDE 2.0 changes](https://community.st.com/stm32-software-tools-165/what-s-new-in-stm32cubeide-2-0-0-159478), [early notice](https://community.st.com/t5/stm32cubeide-mcus/stm32cubeide-2-0-release-early-heads-up/td-p/810967), [Live Expressions report](https://community.st.com/stm32cubeide-mcus-28/stm32cubeide-v2-1-1-live-expression-reliability-issues-164256), [STM32CubeMX command line](https://dev.st.com/stm32cube-docs/stm32cubemx/6.18.0/en/docs/markup/CubeMX_CLI.html)

**ST-LINK:** [STM32CubeProgrammer manual](https://www.st.com/resource/en/user_manual/um2237-stm32cubeprogrammer-software-description-stmicroelectronics.pdf), [ST-LINK GDB server manual](https://www.st.com/resource/en/user_manual/um2576-stm32cubeide-stlink-gdb-server-stmicroelectronics.pdf), [ST-LINK models](https://www.st.com/resource/en/technical_note/tn1235-overview-of-stlink-derivatives-stmicroelectronics.pdf)

**SEGGER:** [Ozone](https://kb.segger.com/Ozone), [snapshots](https://kb.segger.com/Using_Snapshots_with_Ozone), [performance analysis](https://www.segger.com/products/development-tools/ozone-j-link-debugger/technology/system-and-performance-analysis-tracing-and-profiling/), [J-Link SDK](https://www.segger.com/products/debug-probes/j-link/technology/j-link-sdk/)

**Rust:** [SolidCraft](https://github.com/tangency-labs/solidcraft), [ArtCraft](https://github.com/storytold/artcraft), [pylink](https://github.com/square/pylink), [probe-rs](https://github.com/probe-rs/probe-rs), [probe setup](https://probe.rs/docs/getting-started/probe-setup/), [probe-rs debugger status](https://probe.rs/docs/tools/debugger/), [GPUI](https://github.com/zed-industries/gpui), [GPUI Kit](https://github.com/longbridge/gpui-component), [rmcp](https://docs.rs/crate/rmcp)

**Compilers:** [Arm GNU Toolchain guide](https://learn.arm.com/install-guides/gcc/arm-gnu/), [Arm Toolchain for Embedded](https://github.com/arm/arm-toolchain/releases)

**Other:** [MCUViewer](https://github.com/klonyyy/MCUViewer), [embedded-debugger-mcp](https://github.com/Adancurusul/embedded-debugger-mcp)
