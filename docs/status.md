# Status

Blinkwright is a development preview. This page tells what was tried, what comes next and which problems are known. [features.md](features.md) has the state of every function, and [hardware.md](hardware.md) the results on real boards.

## Tested boards

All checks of `blinkwright test-board` that suit the board passed. One of them often fails with the ESP32-C6: connected again at once after a restart, Blinkwright sometimes cannot read its flash for some seconds. The [known problems](#chips-and-probes) tell more.

Fifteen checks are new: from `steps` to `saved-state` in [hardware.md](hardware.md), as far as the older results there lack them. They ran on every board of this table, each with the first probe that stands there, and on the emulated chip. `find-target` came last, and ran only on the STM32F746G-DISCO, the NUCLEO-F401RE, the NUCLEO-C5A3ZG, the NUCLEO-F031K6, the nRF52-DK, the nRF54L15-DK and the Raspberry Pi Pico.

| Board | Probe | Also tried |
| --- | --- | --- |
| NUCLEO-F446RE | Its ST-LINK, turned into a J-Link, and an ST-LINK/V2-ISOL | The window, a project of STM32CubeMX, HAL |
| NUCLEO-F401RE | Its ST-LINK/V2-1 | The window, FreeRTOS, ThreadX, LLVM, HAL |
| NUCLEO-F031K6 | Its ST-LINK/V2-1 | The window, HAL |
| STM32F746G-DISCO | Its ST-LINK/V2-1, and the same turned into a J-Link | The window, a program in the external flash, both with the ST-LINK |
| NUCLEO-C5A3ZG | Its STLINK-V3 | The window, a project of STM32CubeMX2 |
| nRF52-DK | Its J-Link | The window, Zephyr, a SoftDevice, MCUboot, updates over the serial port |
| nRF54L15-DK | Its J-Link | The window, MCUboot, updates over the serial port. Only with Zephyr, and without SWO |
| Adafruit ESP32-C6 Feather | USB of the chip | The window, upload over the serial port |
| Adafruit ESP32 Feather | An external J-Link | Upload over the serial port. Only on macOS |
| Raspberry Pi Pico | An external J-Link | The window, upload over USB, both cores |

## Tried on macOS

Most of the work is done on a Mac with Apple Silicon. Everything above was tried there.

[Saved build versions](commands.md#keeping-build-tool-versions) were tried with the demo, the nRF Connect SDK, Pico SDK and ESP-IDF. The demo also built after restoring Arm GNU, CMake and Ninja from local copies. The demo from 0.5.0 built with and without a lock saved by 0.5.0. Both builds left the project settings and lock files unchanged.

[Portable archives](commands.md#taking-a-package-offline) were moved to another folder on the same Mac. With network access blocked, Ninja and two versions of STM32CubeF4 installed from those files. The demo built, as did a NUCLEO-F401RE project with each version of the drivers. The window rejected damaged archives and kept an existing installation of Ninja. Transfer between computers remains to be tested.

The [package](decisions.md#27-the-package-for-macos) passed Apple's check. The app from it passed the checks of `test-board` on a NUCLEO-F446RE and an nRF54L15-DK, both with a J-Link. It was not tried on another Mac yet. [Updates](commands.md#newer-versions-of-blinkwright) were tried with signed versions from a server on the same Mac, and from GitHub, where 0.2.0 became 0.3.1, 0.3.1 became 0.4.0, and 0.4.0 became 0.5.0.

An nRF52-DK and a NUCLEO-C5A3ZG were debugged at the same time in [two windows](commands.md#opening-a-project), each with its own probe and serial port. A breakpoint or the end of one did not disturb the other.

## Tried on Windows

Windows 11, without the rights of an administrator.

- The tests of the workspace, the window, and all boards of the table but the NUCLEO-C5A3ZG, of which only a program was debugged, and the ESP32 Feather.
- The window by hand, on a NUCLEO-F401RE and an nRF54L15-DK: a new project, its first build, upload, debugging, plots, the timeline, memory, peripherals, the serial port, search, Git, the terminal, the settings and the emulated chip. With Blinkwright started twice, both were debugged at the same time.
- The [installer](decisions.md#29-the-packages-for-windows-and-linux): it installs, installs over itself, refuses while the window is open, and leaves nothing behind. What it installed passed the checks of `test-board` on a NUCLEO-F401RE, a NUCLEO-F446RE, an nRF54L15-DK and an ESP32-C6 Feather.
- Version 0.1.0 tells about newer ones on the command line. The installer of 0.2.0 replaced 0.1.0, that of 0.3.0 replaced 0.2.0, and that of 0.3.1 replaced 0.3.0 without its window, as an update starts it. The settings stayed, and 0.3.1 opened. What 0.3.0 installed passed the checks of `test-board` on an ESP32-C6 Feather and an nRF54L15-DK.
- [Updates](commands.md#newer-versions-of-blinkwright) from a server on the same computer, in the window and on the command line. A changed list was refused, and the version before came back when the installer failed or the new window did not open. A small program took the place of the installer. An update from GitHub to 0.6.0 worked too.
- Blinkwright installed the Arm GNU compiler, CMake, Ninja, clangd, LLVM, ST's drivers for 22 families of STM32, the Pico SDK, ESP-IDF, Zephyr and the nRF Connect SDK. Projects were built with all of them.
- The options, devices and pins of a Zephyr project were read, changed and built.
- Zephyr's compilers for a RISC-V core were installed, and built a sample of the nRF Connect SDK 3.4.3 for both cores of an nRF54L15. Both ran on its DK.
- Updates over Bluetooth to an nRF52-DK and an nRF54L15-DK on the command line, and to the nRF54L15-DK also in the window. With this one, some connections ended as soon as they began, so Blinkwright tries again. A program that asks for pairing was tried on the nRF52-DK, paired with the code that it showed.
- On an nRF52-DK, a Bluetooth connection [stayed alive](commands.md#the-radio-at-a-breakpoint) at breakpoints, a watched variable, steps and a pause. Without this switched on, it was lost after about 3 seconds.
- STM32CubeMX and STM32CubeMX2 created projects, which were built. One of STM32CubeMX ran on its board, and one of STM32CubeMX2 on a NUCLEO-C5A3ZG, with breakpoints, steps and variables.
- `blinkwright find-target` recognised a NUCLEO-F401RE, an ESP32-C6 and the nRF54L15 of a DK at the same time, while their programs ran.
- A HAL project for the NUCLEO-F401RE sent text over its serial port with ST's driver.
- HAL projects for the STM32F4 with the drivers 1.29.0, which are recommended now, were built for each header of the family. One ran on a NUCLEO-F401RE: the light, a timer with its interrupt and the serial port with ST's drivers, and it passed the checks of `test-board`.
- HAL projects for four families were changed to other versions of ST's drivers and built, but not run on a board.
- [Offline archives](commands.md#taking-a-package-offline) from a folder with spaces and accents in its name, with damaged and missing files, and the removal of packages that projects need.

## Tried on Linux

Ubuntu 24.04 with GNOME, **only in a virtual machine**. A real computer with Linux was only the [Raspberry Pi](#linux-on-arm).

- The tests of the workspace, the window, and the NUCLEO-F446RE and NUCLEO-F031K6.
- The window, with the mouse and the keyboard, on an nRF54L15-DK and a NUCLEO-F401RE: a new project, the editor, Git, build, upload, the debugger, SWO and the serial port, also with both boards in two windows at once. The USB of the virtual machine is slow: the Live Watch got 80 to 200 samples in a second instead of about 1000, a breakpoint with a condition took about 0.4 s each time it was passed, and SWO lost data, so the times of interrupts can be wrong.
- The package can be installed while a project is debugged. The window that is open works on with the old version.
- The package, in a clean Ubuntu: it installs, its window opens from the menu, its rules give access to an ST-LINK and an ESP32, and it can be removed. In an Ubuntu that also has the tools of ST and SEGGER, it passed the checks of `test-board` on the same four boards as on Windows. Once, the timeline of the NUCLEO-F446RE stayed empty, probably because its data came too late for the check.
- The installed 0.1.0 tells about 0.2.0 in the window and on the command line. The package of 0.2.0 replaced 0.1.0, and that of 0.3.0 replaced 0.2.0. The program of the 0.3.0 package passed the checks of `test-board` on a NUCLEO-F401RE.
- Blinkwright installed the same tools, the nRF Connect SDK and STM32CubeProgrammer. Projects for STM32, Zephyr and ESP-IDF were built.
- Zephyr's compilers for a RISC-V core were installed, and built a sample of the nRF Connect SDK 3.4.3 for both cores of an nRF54L15. Both ran on its DK.
- Updates over Bluetooth to an nRF52-DK and an nRF54L15-DK, on the command line. The virtual machine could not use the Bluetooth of its computer, so one board ran Zephyr's `hci_uart` and was the radio for the other. Without any, Blinkwright says so.
- The buttons for the [rights of probes](commands.md#rights-on-linux) and for the ESP32 emulator work with `apt`. Other package managers were not tried.
- [Offline archives](commands.md#taking-a-package-offline) on a computer without the internet, with damaged and missing files.
- Ubuntu 24.04 has QEMU 8.2, which is too old. Version 10.2.1 and 11.2 work.
- The tests of the workspace, also those with the emulated chip, pass on Ubuntu 26.04 on GitHub's machines. Each release also installs, starts and removes its package there, in a container.
- The package of 0.5.0 also installs, starts and can be removed in a container with Debian 13.

### Linux on Arm

On a Raspberry Pi 4 with 2 GB and Raspberry Pi OS, made from Debian 13:

- The package installs and its window opens with the graphics card of the Pi. A new project was created, built and debugged with the emulated chip. The window took about 180 MB of memory. It needs 960 × 600 points, more than a small touch screen of 800 × 480 has.
- Blinkwright installed the Arm GNU compiler, CMake, Ninja and clangd, this one with its button and the password.
- STM32CubeProgrammer 2.24.0 of ST and the J-Link software 10.16 for Linux on Arm are found and work.
- A NUCLEO-F401RE and an nRF54L15-DK, also both at once. The Live Watch got about 1000 samples in a second.
- Blinkwright installed the nRF Connect SDK 3.4.3, ESP-IDF, the Pico SDK and LLVM. The program for the nRF54L15-DK was built there, in about two and a half minutes the first time, and passed the checks of `test-board`.
- The program for an Adafruit ESP32-C6 Feather was built with ESP-IDF 6.1.1, in about eight minutes the first time, and passed the checks of `test-board` over the USB of the chip.
- A new project for the Raspberry Pi Pico was built in 14 seconds, written over USB without a button, and its text was read over the serial port. With an external J-Link, the Pico passed the checks of `test-board`, with both cores.
- An update from GitHub, with the question for the password, from 0.5.0 to 0.6.0.
- The built-in terminal: colours, accents, Ctrl-C, the history, Tab, `nano`, `htop`, and the end of the shell and of what runs in it. Copy and paste was tried only on a virtual screen with X11, not yet with the Wayland of the Pi.
- Updates over Bluetooth to an nRF54L15-DK, with the radio of the Pi. Its Wi-Fi uses the same radio at 2.4 GHz and often cut the connection, so Blinkwright now connects again and goes on.

In containers on a Mac with Apple Silicon, on a virtual screen without a graphics card:

- The tests of the workspace on Debian 13, also those with the emulated chip.
- The window with the demo: the files, the settings, a build and the debugger with the emulated chip, with its Live Watch and plots. All programs together took about 450 MB of memory. With only 1 GB for everything, the window stayed open and the demo was built.
- The package in a clean Debian 13, Ubuntu 24.04 and Ubuntu 26.04: it installs, its window opens, and it can be removed.

## Projects of other tools

About 30 projects from GitHub were opened as they are, and most of them were built, without a board: STM32CubeIDE, STM32CubeMX with CMake and with a makefile, Keil, IAR, Zephyr, the nRF Connect SDK, ESP-IDF and the Pico SDK. Of the examples for Keil in STM32CubeF4, 99 of 112 were built with GCC, and of those for IAR 41 of 45. Of the examples of ST for the NUCLEO-F401RE and the NUCLEO-F446RE, imported from all three, 67 programs were debugged on these boards. The import names what it cannot convert, such as compiled libraries.

Ten of such projects at fixed versions stand in `projects.toml`. `cargo xtask projects` downloads, opens and builds them, with all SDKs that are installed. All ten were built on Windows, and all but the one for the nRF Connect SDK on Linux.

## Next

The [roadmap](roadmap.md) has the work that is left, step by step. The nearest:

1. Sign the [package for Windows](decisions.md#29-the-packages-for-windows-and-linux), and try the one for Linux on a real computer with an Intel or AMD processor.
2. The boards that wait for their first test. [hardware.md](hardware.md) lists them.
3. Zephyr: write the program for a core with a debug port of its own, such as in an nRF5340, and try updates over Bluetooth with a paired device on macOS and Linux.
4. Git with servers on the internet.
5. Tests on boards by the community, guided by the window, the command line or an assistant, with a report that the user reads before sending it.

## Known problems

### Chips and probes

- An ESP32-C6 can lose its debugger if it is stopped about 0.3 seconds after a restart. It comes back after up to 12 seconds, or only when you unplug its cable for a moment. The program switches the clock of the USB port off then, to help bootloaders older than ESP-IDF 5.2. New projects of Blinkwright leave this out. In other projects, switch `CONFIG_ESP_SYSTEM_BBPLL_RECALIB` off.
- If the program of an ESP32 restarts the chip by itself, the chip forgets its breakpoints. Blinkwright notices the restart and sets them again while the bootloader works, which takes about half a second. If the computer is too busy to do so in that time, the program can run past a breakpoint in its first lines. A restart from Blinkwright does not have this limit.
- Connecting to an ESP32-C6 changes one register (`a0`) of its program if that runs. The chip loses it when OpenOCD asks for registers that it does not have, and the newest OpenOCD still does. A [correction for OpenOCD](https://github.com/espressif/openocd-esp32/pull/411) was sent to Espressif. A program that waits does not notice it, but one that calculates at this moment can go wrong. Restart it in Blinkwright if that matters. If you connect within about 0.3 seconds after a reset, the start can take up to 7 seconds, and Blinkwright says that the flash cannot be read yet.
- If the program of an ESP32-C6 began without Blinkwright, only three breakpoints can be set in it. The message says so. Restart it in Blinkwright to set more.
- If another debugger leaves an ESP32-C6 halted, its watchdog resets it, and the next connection takes 5 seconds.
- If Blinkwright is ended by force while breakpoints stand in the flash of an ESP32, a part of the program can be lost. Once, 4 kB were empty afterwards, and the program crashed at each start. Upload the program again to repair it. Disconnecting removes the breakpoints first.
- Writing with the debugger to a peripheral that a SoftDevice owns, such as the radio or the clocks, stops the program.
- The radio [stays alive at a breakpoint](commands.md#the-radio-at-a-breakpoint) only with a J-Link, and not with the one on the nRF54L15-DK. SEGGER's question about a licence was not seen yet, because the probe on the nRF52-DK does not ask.
- With a J-Link, the core can still say that a debugger is connected after the end of debugging, until the power of the board is off. SEGGER's library leaves the bit `C_DEBUGEN` on, seen on a NUCLEO-F446RE. A program that asks for it, for example before a `BKPT`, then stands still there.
- The J-Link of a NUCLEO-F446RE once received nothing more over SWO, although the chip was sending. Pulling its cable helped. The reason is not known.
- Writing a program over an [update on trial](commands.md#update-a-device-without-a-probe) was tried with the J-Links of an nRF52-DK and an nRF54L15-DK, not with an ST-LINK. An update that waits in a memory beside the chip is not cancelled.
- The STLINK-V3 of a NUCLEO-C5A3ZG once stopped answering, also to ST's own program, when it was tested together with a NUCLEO-F401RE at the same USB hub. Pulling its cable helped, and alone it passed all checks. The reason is not known.
- The first 250 ms of text over SWO are lost if the program changes the speed of its core at the start.
- If several interrupts come at the same moment, `timing` loses some of them, and tells the number of gaps. The timeline fits them in: on the NUCLEO-F401RE it had 6 gaps among about 305,000 interrupts, in 50 seconds, and it does so on the Cortex-M33 of a NUCLEO-C5A3ZG too. A Cortex-M3 [was not tried](lessons/cortex-m-and-qemu.md#which-core-counts-in-steps). On a Cortex-M7 it cannot, because this core tells the time of each cycle and has no shorter messages: on the STM32F746G-DISCO, one of two interrupts is missing each time they come together.
- With the emulated chip on a busy computer, a stop at a changed variable is sometimes shown in the function that the interrupt had interrupted. The variable and its values are right. The cause is probably in QEMU, see [what is known](lessons/cortex-m-and-qemu.md#qemu). Real chips do not use this code.
- Debugging in [Stop and Standby](commands.md#programs-that-sleep) was tried on a NUCLEO-F401RE with its ST-LINK and on a NUCLEO-F446RE with a J-Link. For the other families of the STM32, Blinkwright uses the bits that ST's manuals and headers name, but nobody has seen it there. For the STM32N6, WB0 and WL3 it has none yet, so debugging ends when their program enters Stop.
- On an STM32C0, F0, G0, L0 and U0, the bits for Stop are set only when the program is halted for the first time. If such a chip is in Stop when you stop debugging, the bits can stay until its power is off, and it needs more current until then.
- If a program writes to a wrong address, a Cortex-M7 or M33 can name a line some instructions later. The message says so. A Cortex-M3 or M4 [can find the exact one](commands.md#the-line-of-a-crash).
- Locked STM32 were tried only with two of the F4 family, one with an ST-LINK and one with a J-Link.
- With two probes that both suit the chip, Blinkwright asks to choose one in the project settings, but does not name them.
- An ST-LINK of a board that was turned into a J-Link: SEGGER's library asks at each connection to accept its terms of use, unless this is switched off for the day in the same dialog. On Linux it can open behind the window. Blinkwright says so after 5 seconds, and gives up after 3 minutes.
- A computer that is busy with other work gets the text of the SWO pin and the timeline late, but complete. On an overloaded one, the J-Link of a NUCLEO-F446RE left the USB port.
- Changes of option bytes by ST's program were tried on an STM32F446RE with an ST-LINK/V2-ISOL and a J-Link, and on an STM32C5A3 with one option of the watchdog. With a J-Link, only this STM32F446RE was tried. For the other families, all variants in the files of ST were read as a new chip, and compared with the headers of ST.
- Sharing an ST-LINK was tried on macOS with a NUCLEO-F401RE, a NUCLEO-C5A3ZG and STM32CubeProgrammer, not on Windows and Linux, and not with STM32CubeMonitor.

### Computer

- [**New Window**](commands.md#opening-a-project) was tried with two boards only on macOS. On Windows and Linux, Blinkwright was started twice instead.
- On Windows and Linux, a folder dropped on the icon starts Blinkwright once more. That one does not know what the others have open, so the same project can be open twice.
- Up to 0.6.0, a step to the next line inside an interrupt of the emulated chip could take many seconds or give up on a slow computer such as a Raspberry Pi. The clock of an emulated Arm chip now stands still between two steps. This was not yet tried on a Raspberry Pi.
- There is no description of the registers of an STM32MP and an STM32WB5M to [download](decisions.md#54-descriptions-of-the-registers-of-st). Name an SVD file in the project settings.
- QEMU before version 10 loses what the debugger writes to a peripheral, so Blinkwright refuses it for Arm chips.
- On a Mac with Apple Silicon, QEMU 10.2.2 and 11.0.0 stop for good at the first data breakpoint. Install 11.1 or later.
- QEMU before 11.2 sometimes reports a step that it has not made, if the computer is busy. A breakpoint of an emulated chip then counts twice.
- After you halt an emulated chip, it can stand one instruction behind an access to a variable that you watch, and call it the reason of the halt.
- A build for an ESP32 ends with "SDK discovery timed out" if the search for ESP-IDF takes more than 30 seconds. Build again.
- The installation of Zephyr on Windows failed once with `PermissionError`, while other programs used the computer. The second one worked.
- Messages of the Windows shell with accents have wrong letters in the output of a build.
- `blinkwright doctor` tells no version of STM32CubeMX on Windows and Linux.
- If Blinkwright is ended by force while STM32CubeMX creates a project, that program goes on without a window. End it before you create the next one, and delete the folder that is not finished.
- On Linux the dock shows a general icon for the window if Blinkwright was built without the package.

### Projects

- Projects of IAR that use a linker file or a chip name of IAR's own installation cannot be imported for GCC.
- On Windows, a project with the nRF Connect SDK needs a short folder. A sample for the nRF54L15 was built in one of 70 letters, but not in one of 100. Blinkwright says so.
- Zephyr cannot build a project in a folder with a space in its path, on Windows also not with an accent.
- Zephyr looks for a new `app.overlay` only in a new build folder. Blinkwright begins such a build anew, but not if the project has a build command of its own that does not start with `west build`. Then it tells you to delete the build folder.
- The first mistake in a devicetree hides the others, because Zephyr's own library stops there.
