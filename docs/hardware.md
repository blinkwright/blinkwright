<!-- Written by `cargo xtask hardware` from hardware.toml. Do not edit. -->
# Tests on real boards

The automated tests use an emulated chip. Only these tests show that a function works with a real probe and a real chip.

## Make a test

1. Connect the board as the table below says, and open the folder of a project that runs on it.
2. Choose the chip and the probe in `blinkwright.toml` or in the window, and build.
3. Commit your changes of Blinkwright first and build it, so that the result names the code that was tested.
4. Run the test. It **replaces the program on the chip**, and needs a minute, or some more with a slow probe:

   ```bash
   blinkwright test-board
   ```

5. Keep the result, with a name from the table and the name printed on the board:

   ```bash
   blinkwright test-board --record path/to/blinkwright/hardware.toml --setup stm32-jlink --board "NUCLEO-F401RE"
   ```

6. Do the tests by hand, and add their names to `passed` or `failed` of the new entry.
7. Run `cargo xtask hardware` to write this page again.

Without `--record`, the exit code tells whether a check failed, for automated tests.

## What to test together

| Name | Chips | Probe | Wiring | Newest result |
| --- | --- | --- | --- | --- |
| `stm32-jlink` | STM32 | J-Link | SWDIO, SWCLK, GND and VTref. SWO (PB3) for the timing | Not tested yet |
| `stm32-jlink-onboard` | STM32 | The ST-LINK of a Nucleo or Discovery board, turned into a J-Link with SEGGER's tool | Only USB | ● all passed, 2026-12-31 |
| `stm32-stlink-v2` | STM32 | ST-LINK/V2 | SWDIO, SWCLK, GND and VDD. SWO (PB3) for the timing. The ST-LINK/V2-ISOL has GND only on pins 12, 18 and 20 | ● all passed, 2026-12-30 |
| `stm32-stlink-onboard` | STM32 | ST-LINK/V2-1 or V3 of a Nucleo or Discovery board | Only USB | ● all passed, 2026-12-31 |
| `nrf52-jlink` | nRF52 | J-Link, also the one of a Nordic DK | Only USB with a DK. Otherwise SWDIO, SWCLK, GND and VTref | ● all passed, 2026-12-31 |
| `nrf52-stlink` | nRF52 | ST-LINK | SWDIO, SWCLK, GND and VDD | Not tested yet |
| `nrf54-jlink` | nRF54L | The J-Link of a Nordic DK | Only USB | ● all passed, 2026-12-30 |
| `nrf91-jlink` | nRF91 | The J-Link of a Nordic DK | Only USB | Not tested yet |
| `rp2040-jlink` | RP2040 | J-Link | SWDIO, SWCLK and GND at the three pins DEBUG, and VTref at 3V3 (pin 36). The board needs USB for its power. For the serial port, pin 17 of the J-Link at GP0 and pin 5 at GP1 | ● all passed, 2026-12-30 |
| `esp32-usb` | ESP32-C3, C5, C6, C61, H2, P4, S3 | Built into the chip | A USB cable at the port marked USB, not UART or COM | ● all passed, 2026-12-31 |
| `esp32-jlink` | ESP32, ESP32-S2, ESP32-C2 | J-Link | TCK, TMS, TDI, TDO, GND and VTref. The pins are in docs/commands.md | ● all passed, 2026-12-30 |
| `esp32-esp-prog` | ESP32, ESP32-S2, ESP32-C2 | ESP-Prog | TCK, TMS, TDI, TDO and GND. The pins are in docs/commands.md | Not tested yet |

## Boards that wait for their first test

| Board | Name | What it would show |
| --- | --- | --- |
| nRF9151-DK | `nrf91-jlink` | Programs beside a secure part (TrustZone) |
| nRF54LM20-DK | `nrf54-jlink` | The larger nRF54L |

## Checks of `blinkwright test-board`

| Name | What |
| --- | --- |
| `program` | Write the program and stop at its start |
| `verify` | The flash has what was compiled |
| `registers` | Read the registers of the core |
| `memory` | Write and read RAM, also at odd addresses |
| `step` | Step an instruction and a line |
| `stack` | Active functions and local variables |
| `breakpoint` | Stop at a line |
| `steps` | Step into a function and out of it again, and run to a line |
| `locals` | Local variables of two functions. A changed one is found in the registers or the memory of the chip |
| `live` | Live values while the program runs |
| `live-pace` | The program keeps its pace while live values are read |
| `live-memory` | RAM has the right bytes while the program runs or sleeps |
| `expressions` | Change a value by an expression in C while the program runs, show it in three formats, and open a structure |
| `watchpoint` | Stop when a variable changes |
| `busy-breakpoint` | Stop at many lines of a function that runs all the time. A step from each leads to the next instruction, and the program goes on |
| `conditions` | Stop only when a condition is true, and after so many times |
| `messages` | Print a variable at a line without stopping |
| `places` | Each breakpoint tells whether it is there, also if the chip has no place left |
| `many-breakpoints` | Stop at more lines in the flash than the core has units for breakpoints |
| `halt` | Run and halt, five times |
| `memory-tools` | Fill, search, save and compare memory |
| `stack-use` | The highest use of a stack, with nothing written below it |
| `assembly` | The same instructions from the program and from the memory of the chip |
| `threads` | Threads of FreeRTOS, Zephyr or ThreadX, each with its functions |
| `cores` | Look at each core of a chip, step it alone, and stop both |
| `peripherals` | Registers of a peripheral |
| `peripheral-edit` | Change a register of a peripheral by its name |
| `options` | Read the option bytes of an STM32, without changing them |
| `swo` | Timing over the SWO pin |
| `accesses` | Each write to a variable, with the function that did it |
| `timeline` | A timeline right after another recording, 20 times |
| `restart` | Stop at breakpoints after the program has restarted the chip, also in code that runs all the time |
| `origin` | Find the build and the commit of the program on the chip |
| `log` | Text of the program over RTT |
| `semihosting` | Text of the program through the debugger, which stops it for a moment |
| `saved-state` | A saved state shows the same as the chip |
| `stop` | Keep the connection while the program is in Stop, and show no wrong values |
| `fault` | Stop when the program crashes, and tell why |
| `reset` | Reset and start again |
| `start-breakpoint` | Stop at the first line of the program, which runs only once and from the RAM |
| `start-memory` | Flash has the right bytes while the program starts, and reading it does not crash the program |
| `attach` | Detach and attach without disturbing the program, also with breakpoints in place |
| `find-target` | The chip is recognised without a project, also while its program sleeps |
| `swo-left` | Trace does not stay on when nobody listens any more, which would block the program |
| `attach-memory` | Flash has the right bytes just after attaching, also if the program sleeps |
| `serial-reset` | Reset an ESP32 over its USB port, without a debugger |

## Checks by hand

| Name | What |
| --- | --- |
| `unplug-probe` | Pull the USB cable of the probe while the program runs. The window says so, and debugging works again after it is back |
| `power-off` | Switch the board off and on while debugging. The window says so and does not hang |
| `sleep` | Debug a program that sleeps. Connecting under reset helps if it cannot be reached |
| `crash` | Write to address 0xFFFFFFF0 in the program. The window explains the fault and shows the line |
| `serial` | Read and send text in the Serial panel |
| `window` | An hour of work in the window: edit, build, debug, live values, plot |
| `locked` | Lock a chip of Nordic, or give an STM32 read protection level 1. Attaching, debugging and uploading change nothing, and what cannot work says why. `erase` with the name of the chip opens it |
| `option-changes` | Change each reversible option byte of an STM32 and set it back, also while the watchdog resets the chip. Protected sectors are not written or erased, level 2 is refused, and breakpoints still stop the program afterwards |
| `erase` | Erase the whole chip, also with a wrong name first, which changes nothing. Its flash is empty afterwards, and the program can be written again |
| `external-flash` | Write a program with a part in the flash beside an STM32, through a loader of ST, and read that part back |
| `shared-probe` | Share an ST-LINK through ST's server: STM32CubeProgrammer reads the chip while Blinkwright debugs, and a breakpoint works meanwhile |
| `imported-projects` | Import ST's examples for this board from STM32CubeIDE, Keil and IAR, build them, stop at `main`, run and halt them, and read the text of `printf` |
| `serial-update` | Zephyr with MCUboot: send an update over the serial port, only to try it, to keep it, and cut off in the middle |
| `twister` | Run tests of a Zephyr project on the board: one that passes, one that fails and one that crashes |
| `radio` | Keep a Bluetooth connection at breakpoints, watched variables, steps and pauses, and find the line of a crash |
| `bluetooth-update` | Zephyr with MCUboot: send an update over Bluetooth, only to try it, to keep it, stopped and sent again, and with a restart in the middle |
| `second-core` | Write the programs of both cores of an nRF54L together. Each prints on its own port |

No result has these yet: `window`, `external-flash`, `shared-probe`.

## Results

● passed, ✗ failed, – not possible with this chip, probe or program

### Adafruit ESP32-C6 Feather, 2026-12-31

`esp32-usb` · ESP32-C6 · ESP32 USB, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.6.0+60, commit c23887a · linux aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · ● live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · ● many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · ● threads · – cores · ● peripherals · ● peripheral-edit · – options · – swo · – accesses · – timeline · ● restart · ● origin · ● log · – semihosting · – saved-state · – stop · ● fault · ● reset · ● start-breakpoint · ● start-memory · ● attach · ● find-target · – swo-left · ● attach-memory · ● serial-reset

### nRF52-DK, 2026-12-31

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.16 at 4000 kHz · version 0.6.0+60, commit c23887a · linux aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · – peripheral-edit · – options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · – stop · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · ● swo-left · ● attach-memory · – serial-reset

### NUCLEO-F401RE, 2026-12-31

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J48 at 4000 kHz · version 0.6.0+60, commit c23887a · linux aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · ● peripheral-edit · ● options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● stop · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · ● swo-left · ● attach-memory · – serial-reset

### Adafruit ESP32-C6 Feather, 2026-12-31

`esp32-usb` · ESP32-C6 · ESP32 USB, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.6.0+60, commit c23887a · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · ● live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · ● many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · ● threads · – cores · ● peripherals · ● peripheral-edit · – options · – swo · – accesses · – timeline · ● restart · – origin · ● log · – semihosting · – saved-state · – stop · ● fault · ● reset · ● start-breakpoint · ● start-memory · ● attach · ● find-target · – swo-left · ● attach-memory · ● serial-reset

### nRF52-DK, 2026-12-31

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.16 at 4000 kHz · version 0.6.0+60, commit c23887a · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · – peripheral-edit · – options · ● swo · ● accesses · ● timeline · – restart · – origin · ● log · ● semihosting · ● saved-state · – stop · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · ● swo-left · ● attach-memory · – serial-reset

### NUCLEO-F401RE, 2026-12-31

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J48 at 4000 kHz · version 0.6.0+60, commit c23887a · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · ● peripheral-edit · ● options · ● swo · ● accesses · ● timeline · – restart · – origin · ● log · ● semihosting · ● saved-state · ● stop · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · ● swo-left · ● attach-memory · – serial-reset

### NUCLEO-F401RE, 2026-12-31

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J48 at 4000 kHz, 3255 mV · version 0.6.0+60, commit 492537e · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · ● peripheral-edit · ● options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● stop · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · ● swo-left · ● attach-memory · – serial-reset

### NUCLEO-F446RE, 2026-12-31

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.6.0+60, commit 492537e · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · ● peripheral-edit · ● options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● stop · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · ● swo-left · ● attach-memory · – serial-reset

### nRF52-DK, 2026-12-31

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.6.0+59, commit b959e65 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · – peripheral-edit · – options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · ● swo-left · ● attach-memory · ● crash · – serial-reset

### NUCLEO-F401RE, 2026-12-31

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J48 at 4000 kHz, 3246 mV · version 0.6.0+59, commit b959e65 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · ● peripheral-edit · ● options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · ● swo-left · ● attach-memory · ● crash · – serial-reset

### nRF52-DK, 2026-12-31

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.6.0+58, commit e5594f9 · macos aarch64

● sleep · ✗ crash · ● serial

- `crash`: the fault is explained, but the window opens its handler, and the call stack names a line some instructions after the wrong one

### nRF52-DK, 2026-12-31

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.6.0+58, commit b3fd912 · macos aarch64

● unplug-probe

### NUCLEO-F401RE, 2026-12-31

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J48 at 4000 kHz, 3249 mV · version 0.6.0+58, commit e5594f9 · macos aarch64

● sleep · ✗ crash · ● serial

- `crash`: the fault is explained, but the window opens its handler, and the call stack names a line some instructions after the wrong one

### NUCLEO-F401RE, 2026-12-31

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J48 at 4000 kHz, 3249 mV · version 0.6.0+58, commit b3fd912 · macos aarch64

● unplug-probe · ● power-off

### NUCLEO-F401RE, 2026-12-31

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J48 at 4000 kHz, 3248 mV · version 0.6.0+57, commit da4ff4e · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · ● peripheral-edit · ● options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · ● swo-left · ● attach-memory · – serial-reset

### nRF52-DK, 2026-12-31

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.6.0+57, commit da4ff4e · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · – peripheral-edit · – options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · ● swo-left · ● attach-memory · – serial-reset

### NUCLEO-C5A3ZG, 2026-12-31

`stm32-stlink-onboard` · STM32C5A3ZG · STLINK-V3, STLINK-V3, firmware J15 at 4000 kHz, 3293 mV · version 0.6.0+57, commit da4ff4e · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · – peripheral-edit · ● options · ● swo · – accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · ● swo-left · ● attach-memory · – serial-reset

### STM32F746G-DISCO, 2026-12-31

`stm32-stlink-onboard` · STM32F746NG · ST-LINK/V2-1, ST-LINK/V2-1, firmware J48 at 4000 kHz, 3228 mV · version 0.6.0+57, commit da4ff4e · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · ● peripheral-edit · ● options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · ● swo-left · ● attach-memory · – serial-reset

### NUCLEO-F401RE, 2026-12-30

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J48 at 4000 kHz, 3240 mV · version 0.6.0+56, commit 4e4207d · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · ● peripheral-edit · ● options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · ● swo-left · ● attach-memory · – serial-reset

### NUCLEO-F401RE, 2026-12-30

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3241 mV · version 0.6.0+56, commit 4e4207d · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · ● peripheral-edit · ● options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · ● swo-left · ● attach-memory · – serial-reset

### nRF52-DK, 2026-12-30

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.6.0+56, commit 35e03be · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · – peripheral-edit · – options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · ● swo-left · ● attach-memory · – serial-reset

### nRF54L15-DK, 2026-12-30

`nrf54-jlink` · nRF54L15_M33 · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.6.0+56, commit 35e03be · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · – memory-tools · ● stack-use · ● assembly · ● threads · – cores · ● peripherals · – peripheral-edit · – options · – swo · – accesses · – timeline · – restart · ● origin · – log · – semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · – swo-left · ● attach-memory · – serial-reset

### NUCLEO-F031K6, 2026-12-30

`stm32-stlink-onboard` · STM32F031K6 · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3280 mV · version 0.6.0+56, commit 35e03be · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · ● peripheral-edit · ● options · – swo · – accesses · – timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · – swo-left · ● attach-memory · – serial-reset

### Raspberry Pi Pico, 2026-12-30

`rp2040-jlink` · RP2040_M0_0 · J-Link, SEGGER library 10.14 at 4000 kHz, 3257 mV · version 0.6.0+56, commit 35e03be · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · ● cores · ● peripherals · ● peripheral-edit · – options · – swo · – accesses · – timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · – swo-left · ● attach-memory · – serial-reset

### nRF54L15-DK, 2026-12-30

`nrf54-jlink` · nRF54L15_M33 · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.6.0+56, commit fd2a3f1 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · – memory-tools · ● stack-use · ● assembly · ● threads · – cores · ● peripherals · – peripheral-edit · – options · – swo · – accesses · – timeline · – restart · ● origin · – log · – semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · – swo-left · ● attach-memory · – serial-reset

### STM32F746G-DISCO, 2026-12-30

`stm32-stlink-onboard` · STM32F746NG · ST-LINK/V2-1, ST-LINK/V2-1, firmware J48 at 4000 kHz, 3228 mV · version 0.6.0+56, commit fd2a3f1 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · ● peripheral-edit · ● options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● find-target · ● swo-left · ● attach-memory · – serial-reset

### nRF54L15-DK, 2026-12-30

`nrf54-jlink` · nRF54L15_M33 · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.6.0+56, commit f1ce2de with changes · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · – memory-tools · ● stack-use · ● assembly · ● threads · – cores · ● peripherals · – peripheral-edit · – options · – swo · – accesses · – timeline · – restart · ● origin · – log · – semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · – swo-left · ● attach-memory · – serial-reset

### STM32F746G-DISCO, 2026-12-30

`stm32-stlink-onboard` · STM32F746NG · ST-LINK/V2-1, ST-LINK/V2-1, firmware J48 at 4000 kHz, 3228 mV · version 0.6.0+56, commit 1d020b7 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · ● peripheral-edit · ● options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● swo-left · ● attach-memory · – serial-reset

### NUCLEO-F446RE, 2026-12-30

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.6.0+56, commit 1d020b7 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · ● peripheral-edit · ● options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● swo-left · ● attach-memory · – serial-reset

### nRF52-DK, 2026-12-30

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.6.0+56, commit 1d020b7 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · – peripheral-edit · – options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● swo-left · ● attach-memory · – serial-reset

### Adafruit ESP32-C6 Feather, 2026-12-30

`esp32-usb` · ESP32-C6 · ESP32 USB, OpenOCD v0.12.0-esp32-20261216 at 4000 kHz · version 0.6.0+56, commit 1d020b7 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · ● live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · ● many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · ● threads · – cores · ● peripherals · ● peripheral-edit · – options · – swo · – accesses · – timeline · ● restart · ● origin · ● log · – semihosting · – saved-state · ● fault · ● reset · ● start-breakpoint · ● start-memory · ● attach · – swo-left · ✗ attach-memory · ● serial-reset

- `attach-memory`: target error: the flash cannot be read at 0x42009f14 yet. The program is still starting, or writes there, and a look could crash it. Let it run on, and try again

### NUCLEO-C5A3ZG, 2026-12-30

`stm32-stlink-onboard` · STM32C5A3ZG · STLINK-V3, STLINK-V3, firmware J15 at 4000 kHz, 3288 mV · version 0.6.0+56, commit 1d020b7 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · – peripheral-edit · ● options · ● swo · – accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● swo-left · ● attach-memory · – serial-reset

### NUCLEO-F401RE, 2026-12-30

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3246 mV · version 0.6.0+56, commit 1d020b7 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · – live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · – many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · – threads · – cores · ● peripherals · ● peripheral-edit · ● options · ● swo · ● accesses · ● timeline · – restart · ● origin · ● log · ● semihosting · ● saved-state · ● fault · ● reset · – start-breakpoint · ● start-memory · ● attach · ● swo-left · ● attach-memory · – serial-reset

### Adafruit ESP32 Feather, 2026-12-30

`esp32-jlink` · ESP32 · J-Link, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.6.0+56, commit 8037d79 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · ● live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · ● many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · ● threads · – cores · ● peripherals · ● peripheral-edit · – options · – swo · – accesses · – timeline · ● restart · ● origin · ● log · – semihosting · – saved-state · ● fault · ● reset · ● start-breakpoint · ● start-memory · ● attach · – swo-left · ● attach-memory · – serial-reset

### Adafruit ESP32-C6 Feather, 2026-12-30

`esp32-usb` · ESP32-C6 · ESP32 USB, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.6.0+56, commit 8037d79 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · ● live-pace · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · ● many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · ● threads · – cores · ● peripherals · ● peripheral-edit · – options · – swo · – accesses · – timeline · ● restart · ● origin · ● log · – semihosting · – saved-state · ● fault · ● reset · ● start-breakpoint · ● start-memory · ● attach · – swo-left · ● attach-memory · ● serial-reset

### Adafruit ESP32 Feather, 2026-12-30

`esp32-jlink` · ESP32 · J-Link, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.6.0+56, commit b0103d1 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · ● many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · ● threads · – cores · ● peripherals · ● peripheral-edit · – options · – swo · – accesses · – timeline · ● restart · ● origin · ● log · – semihosting · – saved-state · ● fault · ● reset · ● start-breakpoint · ● start-memory · ● attach · – swo-left · ● attach-memory · – serial-reset

### Adafruit ESP32-C6 Feather, 2026-12-30

`esp32-usb` · ESP32-C6 · ESP32 USB, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.6.0+56, commit b0103d1 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● steps · ● locals · ● live · ● live-memory · ● expressions · ● watchpoint · ● busy-breakpoint · ● conditions · ● messages · ● places · ● many-breakpoints · ● halt · ● memory-tools · ● stack-use · ● assembly · ● threads · – cores · ● peripherals · ● peripheral-edit · – options · – swo · – accesses · – timeline · ● restart · ● origin · ● log · – semihosting · – saved-state · ● fault · ● reset · ● start-breakpoint · ● start-memory · ● attach · – swo-left · ✗ attach-memory · ● serial-reset

- `attach-memory`: target error: the flash cannot be read at 0x42009f14 yet. The program is still starting, or writes there, and a look could crash it. Let it run on, and try again

### Adafruit ESP32 Feather, 2026-12-30

`esp32-jlink` · ESP32 · J-Link, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.6.0+56, commit 83163e9 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● busy-breakpoint · ● many-breakpoints · ● halt · ● threads · – cores · ● peripherals · – options · – swo · – accesses · – timeline · ● restart · ● fault · ● reset · ● start-breakpoint · ● start-memory · ● attach · – swo-left · ● attach-memory · – serial-reset

### Adafruit ESP32-C6 Feather, 2026-12-30

`esp32-usb` · ESP32-C6 · ESP32 USB, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.6.0+56, commit 83163e9 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● busy-breakpoint · ● many-breakpoints · ● halt · ● threads · – cores · ● peripherals · – options · – swo · – accesses · – timeline · ● restart · ● fault · ● reset · ● start-breakpoint · ● start-memory · ● attach · – swo-left · ✗ attach-memory · ● serial-reset

- `attach-memory`: target error: the flash cannot be read at 0x42009f14 yet. The program is still starting, or writes there, and a look could crash it. Let it run on, and try again

### Adafruit ESP32 Feather, 2026-12-30

`esp32-jlink` · ESP32 · J-Link, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.6.0+55 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● busy-breakpoint · ● many-breakpoints · ● halt · ● threads · – cores · ● peripherals · – options · – swo · – accesses · – timeline · ● restart · ● fault · ● reset · ● start-breakpoint · ● start-memory · ● attach · – swo-left · ● attach-memory · – serial-reset

### Adafruit ESP32-C6 Feather, 2026-12-30

`esp32-usb` · ESP32-C6 · ESP32 USB, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.6.0+55 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● busy-breakpoint · ● many-breakpoints · ● halt · ● threads · – cores · ● peripherals · – options · – swo · – accesses · – timeline · ● restart · ● fault · ● reset · ● start-memory · ● attach · – swo-left · ✗ attach-memory · ● serial-reset

- `attach-memory`: target error: the flash cannot be read at 0x42009f14 yet. The program is still starting, or writes there, and a look could crash it. Let it run on, and try again

### Adafruit ESP32-C6 Feather, 2026-12-30

`esp32-usb` · ESP32-C6 · ESP32 USB, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.6.0+55 · macos aarch64

● erase

### Adafruit ESP32-C6 Feather, 2026-12-30

`esp32-usb` · ESP32-C6 · ESP32 USB, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.6.0+55 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● busy-breakpoint · ● many-breakpoints · ● halt · ● threads · – cores · ● peripherals · – options · – swo · – accesses · – timeline · ● restart · ● fault · ● reset · ● attach · – swo-left · ✗ attach-memory · ● serial-reset

- `attach-memory`: 20 of 160 reads were wrong

### Adafruit ESP32 Feather, 2026-12-30

`esp32-jlink` · ESP32 · J-Link, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.6.0+55 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● busy-breakpoint · ● many-breakpoints · ● halt · ● threads · – cores · ● peripherals · – options · – swo · – accesses · – timeline · ● restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory · – serial-reset

### NUCLEO-F446RE, 2026-12-30

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.6.0+55 · macos aarch64

● option-changes

### NUCLEO-F446RE, 2026-12-30

`stm32-stlink-v2` · STM32F446RE · ST-LINK/V2, ST-LINK/V2, firmware J48 at 4000 kHz, 3550 mV · version 0.6.0+55 · macos aarch64

● option-changes

### NUCLEO-F446RE, 2026-12-30

`stm32-stlink-v2` · STM32F446RE · ST-LINK/V2, ST-LINK/V2, firmware J48 at 4000 kHz, 3554 mV · version 0.6.0+55 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · – cores · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset

### Raspberry Pi Pico, 2026-12-29

`rp2040-jlink` · RP2040_M0_0 · J-Link, SEGGER library 10.16 at 4000 kHz, 3254 mV · version 0.5.0+55 · linux aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● cores · ● peripherals · – options · – swo · – accesses · – timeline · – restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory · – serial-reset

### Adafruit ESP32-C6 Feather, 2026-12-29

`esp32-usb` · ESP32-C6 · ESP32 USB, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.5.0+55 · linux aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · – cores · ● peripherals · – options · – swo · – accesses · – timeline · ● restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory · ● serial-reset

### NUCLEO-F401RE, 2026-12-29

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3255 mV · version 0.5.0+55 · linux aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · – cores · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset

### nRF54L15-DK, 2026-12-29

`nrf54-jlink` · nRF54L15_M33 · J-Link, SEGGER library 10.16 at 4000 kHz, 3300 mV · version 0.5.0+55 · linux aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · – cores · ● peripherals · – options · – swo · – accesses · – timeline · – restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory · – serial-reset

### NUCLEO-F401RE, 2026-12-27

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3255 mV · version 0.4.0+54 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · – cores · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset

### nRF54L15-DK, 2026-12-27

`nrf54-jlink` · nRF54L15_M33 · J-Link, SEGGER library 10.16 at 4000 kHz, 3300 mV · version 0.4.0+54 · linux x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · – cores · ● peripherals · – options · – swo · – accesses · – timeline · – restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory · – serial-reset

### NUCLEO-F401RE, 2026-12-27

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3245 mV · version 0.4.0+54 · linux x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · – cores · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset

### nRF54L15-DK, 2026-12-27

`nrf54-jlink` · nRF54L15_M33 · J-Link, SEGGER library 10.16 at 4000 kHz, 3300 mV · version 0.4.0+53 · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · – cores · ● peripherals · – options · – swo · – accesses · – timeline · – restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory · – serial-reset

### NUCLEO-F401RE, 2026-12-27

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3242 mV · version 0.4.0+53 · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · – cores · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset

### Raspberry Pi Pico, 2026-12-26

`rp2040-jlink` · RP2040_M0_0 · J-Link, SEGGER library 10.14 at 4000 kHz, 3264 mV · version 0.3.1+51 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● cores · ● peripherals · – options · – swo · – accesses · – timeline · – restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory · – serial-reset

### NUCLEO-C5A3ZG, 2026-12-26

`stm32-stlink-onboard` · STM32C5A3ZG · STLINK-V3, STLINK-V3, firmware J15 at 4000 kHz, 3293 mV · version 0.3.1+50 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · – accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset

### NUCLEO-F446RE, 2026-12-26

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.3.1+50 · macos aarch64

● imported-projects

### NUCLEO-F401RE, 2026-12-26

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3260 mV · version 0.3.1+50 · macos aarch64

● imported-projects

### nRF52-DK with Zephyr, 2026-12-26

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.16 at 4000 kHz, 3300 mV · version 0.3.1+49 · windows x86_64

● radio

### NUCLEO-F446RE, 2026-12-26

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.3.1+49 · macos aarch64

● option-changes

### NUCLEO-F401RE, 2026-12-26

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3260 mV · version 0.3.1+49 · macos aarch64

● option-changes

### NUCLEO-F446RE, 2026-12-26

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.3.1+49 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset · ● locked

### NUCLEO-F401RE, 2026-12-26

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3260 mV · version 0.3.1+49 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · ● locked

### nRF54L15-DK with Zephyr, 2026-12-26

`nrf54-jlink` · nRF54L15_M33 · J-Link, SEGGER library 10.16 at 4000 kHz, 3300 mV · version 0.3.1+48 · linux x86_64

● bluetooth-update · ● second-core

### nRF52-DK with Zephyr, 2026-12-26

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.16 at 4000 kHz, 3300 mV · version 0.3.1+48 · windows x86_64

● bluetooth-update

### nRF54L15-DK with Zephyr, 2026-12-26

`nrf54-jlink` · nRF54L15_M33 · J-Link, SEGGER library 10.16 at 4000 kHz, 3300 mV · version 0.3.1+48 · windows x86_64

● bluetooth-update · ● second-core

### nRF52-DK, 2026-12-26

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.3.1+46 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · – options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset · ● locked · ● serial-update · ● twister · ● radio · ● bluetooth-update

### nRF54L15-DK with Zephyr, 2026-12-26

`nrf54-jlink` · nRF54L15_M33 · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.3.1+46 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · – options · – swo · – accesses · – timeline · – restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory · – serial-reset · ● locked · ● serial-update · ● twister · ● bluetooth-update · ● second-core

### NUCLEO-F446RE, 2026-12-24

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.16 at 4000 kHz, 3300 mV · version 0.1.0+39 · linux x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset

### NUCLEO-F446RE, 2026-12-24

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.16 at 4000 kHz, 3300 mV · version 0.1.0+39 · linux x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · ● accesses · ✗ timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset

- `timeline`: 2 of 20 times nothing was received

### NUCLEO-F446RE, 2026-12-24

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.16 at 4000 kHz, 3300 mV · version 0.1.0+39 · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset

### Adafruit ESP32-C6 Feather, 2026-12-24

`esp32-usb` · ESP32-C6 · ESP32 USB, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.1.0+39 · linux x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · – options · – swo · – accesses · – timeline · ● restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory · ● serial-reset

### nRF54L15-DK with Zephyr, 2026-12-24

`nrf54-jlink` · nRF54L15_M33 · J-Link, SEGGER library 10.16 at 4000 kHz, 3300 mV · version 0.1.0+39 · linux x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · – options · – swo · – accesses · – timeline · – restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory · – serial-reset

### NUCLEO-F401RE, 2026-12-24

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3246 mV · version 0.1.0+39 · linux x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset

### Adafruit ESP32-C6 Feather, 2026-12-24

`esp32-usb` · ESP32-C6 · ESP32 USB, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.1.0+39 · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · – options · – swo · – accesses · – timeline · ● restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory · ● serial-reset

### nRF54L15-DK with Zephyr, 2026-12-24

`nrf54-jlink` · nRF54L15_M33 · J-Link, SEGGER library 10.16 at 4000 kHz, 3300 mV · version 0.1.0+39 · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · – options · – swo · – accesses · – timeline · – restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory · – serial-reset

### NUCLEO-F401RE, 2026-12-24

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3246 mV · version 0.1.0+39 · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset

### NUCLEO-F031K6, 2026-12-24

`stm32-stlink-onboard` · STM32F031K6 · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3280 mV · version 0.0.1+38 · linux x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · – swo · – accesses · – timeline · – restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory · – serial-reset

### NUCLEO-F446RE, 2026-12-24

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.16 at 4000 kHz, 3300 mV · version 0.0.1+38 · linux x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset

### Raspberry Pi Pico, 2026-12-23

`rp2040-jlink` · RP2040_M0_0 · J-Link, SEGGER library 10.16 at 4000 kHz, 3253 mV · version 0.0.1+38 · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · – options · – swo · – accesses · – timeline · – restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory · – serial-reset

### STM32F746G-DISCO, 2026-12-23

`stm32-stlink-onboard` · STM32F746NG · ST-LINK/V2-1, ST-LINK/V2-1, firmware J48 at 4000 kHz, 3230 mV · version 0.0.1+38 · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset

### NUCLEO-F031K6, 2026-12-23

`stm32-stlink-onboard` · STM32F031K6 · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3280 mV · version 0.0.1+38 · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · – swo · – accesses · – timeline · – restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory · – serial-reset

### NUCLEO-F446RE, 2026-12-23

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.16 at 4000 kHz, 3300 mV · version 0.0.1+38 · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset

### NUCLEO-F401RE, 2026-12-23

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3249 mV · version 0.0.1+38 · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · – peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset

### Adafruit ESP32-C6 Feather, 2026-12-23

`esp32-usb` · ESP32-C6 · ESP32 USB, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.0.1+38 · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · – options · – swo · – accesses · – timeline · ● restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory · ● serial-reset

### nRF52-DK with Zephyr, 2026-12-23

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.16 at 4000 kHz, 3300 mV · version 0.0.1+38 · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · – options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory · – serial-reset

### nRF52-DK, 2026-12-23

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.16 at 4000 kHz, 3300 mV · version 0.0.1+38 · windows x86_64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · – options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### nRF54L15-DK, 2026-12-22

`nrf54-jlink` · nRF54L15_M33 · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.0.1+36 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · – options · – swo · – accesses · – timeline · – restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory

### STM32F746G-DISCO, 2026-12-22

`stm32-stlink-onboard` · STM32F746NG · ST-LINK/V2-1, ST-LINK/V2-1, firmware J48 at 4000 kHz, 3219 mV · version 0.0.1+36 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### NUCLEO-F446RE, 2026-12-22

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.0.1+36 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### nRF52-DK with MCUboot, 2026-12-22

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.0.1+35 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · – options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### nRF52-DK with SoftDevice, 2026-12-22

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.0.1+35 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · – options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### Adafruit ESP32-C6 Feather, 2026-12-22

`esp32-usb` · ESP32-C6 · ESP32 USB, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.0.1+35 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · – options · – swo · – accesses · – timeline · ● restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory

### nRF52-DK with Zephyr, 2026-12-22

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.0.1+35 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · – options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### nRF52-DK, 2026-12-22

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.0.1+35 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · – options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### NUCLEO-F031K6, 2026-12-22

`stm32-stlink-onboard` · STM32F031K6 · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3280 mV · version 0.0.1+34 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · – swo · – accesses · – timeline · – restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory

### NUCLEO-F401RE with ThreadX, 2026-12-22

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3250 mV · version 0.0.1+32 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### NUCLEO-F401RE with FreeRTOS, 2026-12-22

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3247 mV · version 0.0.1+32 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### NUCLEO-F401RE, 2026-12-22

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3249 mV · version 0.0.1+32 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### nRF54L15-DK with Zephyr, 2026-12-22

`nrf54-jlink` · nRF54L15_M33 · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.0.1+30 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · – options · – swo · – accesses · – timeline · – restart · ● fault · ● reset · ● attach · – swo-left · ● attach-memory

### STM32F746G-DISCO, 2026-12-22

`stm32-jlink-onboard` · STM32F746NG · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.0.1+30 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### STM32F746G-DISCO, 2026-12-22

`stm32-stlink-onboard` · STM32F746NG · ST-LINK/V2-1, ST-LINK/V2-1, firmware J41 at 4000 kHz, 3229 mV · version 0.0.1+30 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### NUCLEO-F401RE, 2026-12-22

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3249 mV · version 0.0.1+24 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● options · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### NUCLEO-F401RE with ThreadX, 2026-12-22

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3253 mV · version 0.0.1+23 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### nRF52-DK, 2026-12-22

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.0.1+23 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### NUCLEO-F401RE, 2026-12-22

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3254 mV · version 0.0.1+23 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### NUCLEO-F446RE, 2026-12-22

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.0.1+22 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● swo · ● accesses · ● timeline · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### NUCLEO-F446RE, 2026-12-22

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.0.1+21 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● swo · ● accesses · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### NUCLEO-F446RE, 2026-12-22

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.0.1+20 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● swo · – restart · ● fault · ● reset · ● attach · ● swo-left · ● attach-memory

### NUCLEO-F446RE, 2026-12-22

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.0.1+19 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● swo · – restart · ● fault · ● reset · ● attach · ● attach-memory

### NUCLEO-F401RE, 2026-12-22

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3246 mV · version 0.0.1+19 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● swo · – restart · ● fault · ● reset · ● attach · ● attach-memory

### Adafruit ESP32-C6 Feather, 2026-12-19

`esp32-usb` · ESP32-C6 · ESP32 USB, OpenOCD v0.12.0-esp32-20260831 at 4000 kHz · version 0.0.1+8 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · – swo · ● restart · ● fault · ● reset · ● attach

### nRF52-DK, 2026-12-19

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.0.1+8 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● swo · ● fault · ● reset · ● attach

### nRF52-DK with Zephyr, 2026-12-19

`nrf52-jlink` · nRF52832_xxAA · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.0.1+8 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · ● threads · ● peripherals · ● swo · ● fault · ● reset · ● attach

### NUCLEO-F031K6, 2026-12-19

`stm32-stlink-onboard` · STM32F031K6 · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3279 mV · version 0.0.1+8 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · – swo · ● reset · ● attach

### NUCLEO-F401RE, 2026-12-19

`stm32-stlink-onboard` · STM32F401RE · ST-LINK/V2-1, ST-LINK/V2-1, firmware J40 at 4000 kHz, 3246 mV · version 0.0.1+8 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● swo · ● reset · ● attach

### NUCLEO-F446RE, 2026-12-19

`stm32-jlink-onboard` · STM32F446RE · J-Link, SEGGER library 10.14 at 4000 kHz, 3300 mV · version 0.0.1+8 · macos aarch64

● program · ● verify · ● registers · ● memory · ● step · ● stack · ● breakpoint · ● live · ● live-memory · ● watchpoint · ● halt · – threads · ● peripherals · ● swo · ● reset · ● attach
