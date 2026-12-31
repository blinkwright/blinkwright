# Firmware for real boards

One small program for the [tests on real boards](../../docs/hardware.md): two interrupts, a busy function, sleep, a serial port, text over SWO and RTT, and variables that change. Set `semihosting_now` to 1 with the debugger, and the program prints through it too. Set `crash_now`, and it writes to a wrong address. Set `stop_now`, and it sleeps deeply until you clear it, which is Stop on an STM32. `common` has the code, and each folder is a project for one board.

| Folder | Board |
| --- | --- |
| `f401re` | NUCLEO-F401RE |
| `f446re` | NUCLEO-F446RE |
| `f031k6` | NUCLEO-F031K6 |
| `f746g-disco` | STM32F746G-DISCO, with both caches on |
| `f746g-disco-qspi` | STM32F746G-DISCO. Not the common program: it names the flash memory beside the chip, and runs a function there. Writes one empty sector at `0x90F00000` |
| `c5a3zg` | NUCLEO-C5A3ZG |
| `nrf52dk` | Nordic nRF52-DK (nRF52832) |
| `nrf54l15dk` | Nordic nRF54L15-DK. A project of Zephyr that does the same, with threads and without SWO |
| `pico` | Raspberry Pi Pico with an RP2040. Uses the Pico SDK. The serial port is at GP0 and GP1. At a J-Link with 20 pins, GP0 goes to pin 17 and GP1 to pin 5 |
| `esp32-feather` | Adafruit ESP32 Feather with an ESP32-WROOM-32. The program of `esp32c6-feather`, without its light. It uses none of the pins for a debugger, so an external J-Link can be connected |
| `esp32c6-feather` | Adafruit ESP32-C6 Feather. A project of ESP-IDF of its own: a rainbow on the RGB light |

```bash
blinkwright -C firmware/boards/f446re test-board
```

For another board, add a folder, and a `board_*.c` if its family is new.
