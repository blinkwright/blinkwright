# Firmware for Nucleo boards

One small program for the [tests on real boards](../../docs/hardware.md): two interrupts, a busy function, sleep, a serial port, text over SWO, and variables that change. `common` has the code, and each folder is a project for one board.

| Folder | Board |
| --- | --- |
| `f401re` | NUCLEO-F401RE |
| `f446re` | NUCLEO-F446RE |
| `f031k6` | NUCLEO-F031K6 |

```bash
blinkwright -C firmware/nucleo/f446re test-board
```

For another board, add a folder, and a `board_*.c` if its family is new.
