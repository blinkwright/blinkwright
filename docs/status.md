# Status

Last change: 19 December 2026. Update this page at the end of each piece of work.

## Where the work stands

The editor, the build, the debugger, the command line and the MCP server work with the emulated chip. [features.md](features.md) has the state of every function. Tests on real boards have just begun:

| Board | Probe | Result |
| --- | --- | --- |
| NUCLEO-F446RE | Its ST-LINK, turned into a J-Link | All checks passed |
| NUCLEO-F401RE | Its ST-LINK/V2-1 | All checks passed |

The details are in [hardware.md](hardware.md).

## Next

1. **Real boards**, in this order. Each needs a program, `blinkwright test-board --record`, fixes, and a commit.
   1. NUCLEO-F031K6: ST-LINK/V2-1, Cortex-M0, no SWO. Its program is ready in `firmware/nucleo/f031k6`. Does its bus sleep too? `live-memory` tells.
   2. Nordic nRF52-DK: J-Link on the board. SWO of Nordic chips was never received yet. Then Zephyr with `firmware/zephyr` and the board `nrf52dk/nrf52832`.
   3. Adafruit ESP32-C6: USB of the chip itself. First use of Espressif's OpenOCD with a real chip.
   4. Adafruit ESP32 Feather (ESP-WROOM-32): J-Link at GPIO 12 to 15, and USB for its power and serial port.
   5. An own board with an ESP32-WROOM-32D: the same, if these pins can be reached.
2. **The window with a real board.** So far only the command line was used with them. The checks by hand in [hardware.md](hardware.md) belong to it.
3. **A look at the window together with the owner**: threads, timing, settings. It was built while the monitor was off.
4. Set what real boards have proven to `done` in `features.toml`.
5. Then the roadmap: registers of the other core of an ESP32, unlock a Nordic chip, both cores of an nRF5340, who halted or changed something, groups and search of registers, Kconfig of Zephyr and ESP-IDF, objects of an RTOS.

## Known problems

- The first 250 ms of text over SWO are lost if the program changes the speed of its core at the start.
- If several interrupts come at the same moment, SWO loses some of them. The chip has too little memory for more, and `timing` tells the number of gaps.
- The engine of the window ignores a normal request to end (SIGTERM). It ends by itself after the last client has left.
- Never tried: the window on Windows and Linux, ST-LINK/V3, ST-LINK/V2 as an own probe, an ESP32 with a real probe.

## The development computer

A Mac with Apple Silicon. `blinkwright doctor` lists the tools. Zephyr is in `~/opt/zephyrproject`, ESP-IDF in `~/opt/esp-idf`. Probes at hand: J-Link EDU, J-Link Plus, ST-LINK/V2. The program on every board may be replaced.
