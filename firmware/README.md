# Programs for tests

| Folder | Runs on | Shows |
| --- | --- | --- |
| [demo](demo) | Emulated STM32F407 | Everything without an operating system. Most tests use it |
| [microbit](microbit) | Emulated nRF51822 | The flash controller of Nordic chips |
| [boards](boards) | Real boards of ST, Nordic, Raspberry Pi and Adafruit | Interrupts, sleep, serial port, text over SWO |
| [freertos](freertos) | Emulated STM32F407 | Threads of FreeRTOS. The first build downloads the kernel |
| [threadx](threadx) | Emulated STM32F407 | Threads of ThreadX. The first build downloads the kernel |
| [zephyr](zephyr) | Emulated Arm board, or any board of Zephyr. Tested on the nRF52-DK and the nRF54L15-DK | Threads of Zephyr |
| [zephyr-update](zephyr-update) | Emulated Arm board, with MCUboot | Updates of a running program with MCUmgr. Build it with `west build --sysbuild -b mps2/an385`. Zephyr needs its modules `mcuboot` and `zcbor` |
| [esp-idf](esp-idf) | Emulated ESP32-C3, or any ESP32 | Threads and a crash on an ESP32. Change `chip` for another one, and delete `sdkconfig` and `build` |

[loader](loader) is no program: it describes an external flash, for the tests that read such a description.

[zephyr-update](zephyr-update) starts only with its bootloader, as `crates/mcumgr/tests/zephyr.rs` does it.

All others work with `blinkwright test-board`.
