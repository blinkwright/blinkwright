# Firmware for real boards

One small program for the [tests on real boards](../../docs/hardware.md): two interrupts, a busy function, sleep, a serial port, text over SWO, and variables that change. `common` has the code, and each folder is a project for one board.

| Folder | Board |
| --- | --- |
| `f401re` | NUCLEO-F401RE |
| `f446re` | NUCLEO-F446RE |
| `f031k6` | NUCLEO-F031K6 |
| `f746g-disco` | STM32F746G-DISCO, with both caches on |
| `nrf52dk` | Nordic nRF52-DK (nRF52832) |
| `esp32c6-feather` | Adafruit ESP32-C6 Feather. A project of ESP-IDF of its own: a rainbow on the RGB light |

```bash
blinkwright -C firmware/boards/f446re test-board
```

For another board, add a folder, and a `board_*.c` if its family is new.
