# Changes

Each release and what it brings to those who use Blinkwright. The text of a version becomes its notes on GitHub.

## 0.1.0

The first release, as a preview for macOS on Apple Silicon (M1 or later), Windows 11 and Ubuntu 24.04, both with 64 bits.

- **Edit, build and debug firmware in one window**, with the C and C++ completion of clangd.
- **Try it without a board.** The demo runs on an emulated chip. It needs QEMU 10 or later.
- **Watch and plot variables while the program runs**, and set breakpoints that stop or only print.
- **Find the cause of a crash** from the registers, the stack and the line where it happened.
- **STM32, Nordic nRF, ESP32 and Raspberry Pi Pico**, with a J-Link, an ST-LINK or the USB port of an ESP32. See the [tested boards](https://github.com/blinkwright/blinkwright/blob/main/docs/status.md) before you use another one.
- **Projects that exist already** open too: STM32CubeIDE, STM32CubeMX, Keil, IAR, Zephyr, the nRF Connect SDK, ESP-IDF and the Pico SDK.
- **Updates from the window.** Blinkwright tells when there is a newer version. On macOS it installs it if you want, on Windows and Linux it opens the page for downloads. *Settings → Updates* switches it off.
- **A command line and an MCP server for AI assistants** share the debug session with the window. In the terminal of the app, the command is `blinkwright`.

**To install it**, open the package for your system:

- **macOS:** `Blinkwright-macos-arm64.dmg`. Drag Blinkwright into the folder of applications.
- **Windows:** `Blinkwright-windows-x64.exe`. It has no signature yet, so Windows warns before it starts. It needs no administrator.
- **Ubuntu:** `Blinkwright-linux-x64.deb`, with `sudo apt install ./Blinkwright-linux-x64.deb`. It also brings the rights for debug probes.
