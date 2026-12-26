# Changes

Each release and what it brings to those who use Blinkwright. The text of a version becomes its notes on GitHub.

## Next

- **Functions come with their parameters.** Choose a suggested function, and its parameters are written too. Tab goes from one to the next.
- **Problems in the code disturb less.** The explanation appears only when the pointer rests on the problem, and goes away when you type or click.
- **Change the speed or the port while the serial port is open.** It counts at once, without **Close** and **Open**.
- **The serial port is free again after you close Blinkwright.** Before, other programs could not open it for up to an hour.
- **New projects go where the last one went.** The first one is suggested in `blinkwright_projects` in your home folder, or beside the project that is open.
- **No half projects of STM32CubeMX.** If the package for the chip is missing, the page tells so and has a button that opens STM32CubeMX.
- **On the start page only the recent projects scroll**, so the actions always stay in sight.

## 0.3.1

- **Updates install themselves on Windows and Linux too.** Choose **Update**, then **Restart now**. Linux asks for your password. Versions up to 0.3.0 cannot do it, so install this one by hand once more. On Windows, a warning still appears then, see the [installation](https://www.blinkwright.com/docs/#windows).
- **The signature decides.** A version that is not signed by Blinkwright is refused, and on Windows the version before comes back if the new one does not start.

## 0.3.0

- **The version of ST's HAL.** *Project settings → ST's drivers* shows it, tells when ST has a newer one, and changes to any other, newer or older. Own changes are kept. Also with `blinkwright drivers`.
- **Back and forward in the code**, with arrows beside the open files, Alt-Left and Alt-Right on Windows and Linux, or Ctrl-- and Ctrl-Shift-- everywhere.
- **All functions of a file with one click** on ƒ, with a filter. The button shows the function in which the cursor is. The search also finds functions, variables and types of the project by name.
- **Who calls this function**, with each call and its line. In the menu of the right mouse button, or Shift-Alt-H.
- **Find the connected board**, in a new project, in the project settings and with `blinkwright find-target`.
- **HAL, Zephyr or ESP-IDF at a glance.** In a new project, each chip and board has a label for its framework, and a filter shows only one of them.
- **All HAL drivers for the NUCLEO-F031K6, F401RE and F446RE too.** Their projects had only those for pins. Create a new project to get the others.
- **Deep folders on Windows.** If a path is too long for the compiler, a button allows long paths, for STM32 and ESP32.
- **Boards with STM32CubeMX2.** A new project can begin with a board whose package is installed there, with its clock set up.

The [tested boards](https://github.com/blinkwright/blinkwright/blob/main/docs/status.md) are those that were really tried. That a chip or board is in a list does not mean that it was.

## 0.2.0

- **Nearly every STM32 without STM32CubeMX.** A new project can begin with ST's HAL for 1563 chips of 22 families. Blinkwright brings the drivers of the family, and a light blinks on the pin that you name.
- **The boards of ST are in the list of boards.** It has 195 Nucleo, Discovery and evaluation boards, and most blink their own light at once. With STM32CubeMX installed, a project can also begin with all pins of the board set up, for the boards that STM32CubeMX knows.
- **Partitions of the flash for Zephyr.** *Zephyr → Partitions* shows how the flash is divided, and changes it, also for MCUboot.
- **Several builds of one Zephyr project**, for example for two boards or with and without a log, stay side by side. Choose one in the window or with `blinkwright profiles`.
- **Clearer messages:** a project in a folder that is too deep for the compiler on Windows now tells so.

The [tested boards](https://github.com/blinkwright/blinkwright/blob/main/docs/status.md) are those that were really tried. That a chip or board is in a list does not mean that it was.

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
