# Status

Last change: 19 December 2026. Update this page at the end of each piece of work.

## Where the work stands

The editor, the build, the debugger, the command line and the MCP server work with the emulated chip. [features.md](features.md) has the state of every function. Tests on real boards have just begun:

| Board | Probe | Result |
| --- | --- | --- |
| NUCLEO-F446RE | Its ST-LINK, turned into a J-Link | All checks passed |
| NUCLEO-F401RE | Its ST-LINK/V2-1 | All checks passed |
| NUCLEO-F031K6 | Its ST-LINK/V2-1 | All checks passed |
| nRF52-DK | Its J-Link | All checks passed, also with Zephyr |
| Adafruit ESP32-C6 Feather | USB of the chip | All checks passed |

The details are in [hardware.md](hardware.md).

## Next

1. **Real boards**, in this order. Each needs a program, `blinkwright test-board --record`, fixes, and a commit.
   1. Adafruit ESP32 Feather (ESP-WROOM-32): J-Link at GPIO 12 to 15, and USB for its power and serial port.
   2. An own board with an ESP32-WROOM-32D: the same, if these pins can be reached.
2. **The window with a real board.** So far only the command line was used with them. The checks by hand in [hardware.md](hardware.md) belong to it.
3. **A look at the window together with the owner**: threads, timing, settings. It was built while the monitor was off.
4. Set what real boards have proven to `done` in `features.toml`.
5. Then the roadmap: registers of the other core of an ESP32, unlock a Nordic chip, both cores of an nRF5340, who halted or changed something, groups and search of registers, Kconfig of Zephyr and ESP-IDF, objects of an RTOS.

## Known problems

- If another debugger leaves an ESP32-C6 halted, its watchdog resets it, and the next connection takes 5 seconds.
- If a program on an ESP32 restarts the chip, breakpoints in its RAM can be lost. Those in the flash are set again.
- The three NUCLEO boards were tested before `test-board` had the check `fault`, and the F401RE and F446RE also before it stepped away from a breakpoint. Run it again when they are connected.
- The first 250 ms of text over SWO are lost if the program changes the speed of its core at the start.
- If several interrupts come at the same moment, SWO loses some of them. The chip has too little memory for more, and `timing` tells the number of gaps.
- The engine of the window ignores a normal request to end (SIGTERM). It ends by itself after the last client has left.
- Never tried: the window on Windows and Linux, ST-LINK/V3, ST-LINK/V2 as an own probe, an ESP32 with J-Link or ESP-Prog, the reset button of an ESP32 while debugging.

## The development computer

A Mac with Apple Silicon. `blinkwright doctor` lists the tools. Zephyr is in `~/opt/zephyrproject`, ESP-IDF in `~/opt/esp-idf`. Probes at hand: J-Link EDU, J-Link Plus, ST-LINK/V2. The program on every board may be replaced.
