# All Arm cores, and the emulated chip

For `crates/probe`, `crates/probe-emulator`, and `crates/engine` where it reads the core.

## The core

- A core does not step away from an address with a breakpoint. The J-Link library and QEMU take care of it, the ST-LINK does not. Step only through `Session::step_core`.
- The first version of the breakpoint unit (FPB), as in a Cortex-M0, M3 and M4, compares whole words. If two of its comparators have the same word, one for each half, only the first one stops the core, without an error. One comparator can stop at both halves, so `set_breakpoint` in `crates/probe/src/cortex_m.rs` shares it. A test with a model of the core expected two comparators and passed. A NUCLEO-F401RE showed the error in `busy-breakpoint` of `test-board`. A J-Link does not use this code: SEGGER's library sets its breakpoints.
- A Cortex-M3 or M4 notices a write to a wrong address some instructions later, because it waits in a buffer. On an nRF52832 the stack named line 160 instead of 116, already in the function that had called the wrong one. The bit `DISDEFWBUF` of `ACTLR` makes the fault exact. By Arm's manuals, the first Cortex-M3, a Cortex-M7 and a Cortex-M33 do not have it, so `can_write_at_once` in `crates/engine/src/fault.rs` reads it back.
- A Cortex-M0 cannot read words from addresses that are not aligned, and does not tell why it crashed. `crates/engine/src/fault.rs` finds the reason from the instruction.
- A core that is reset and halted still tells the reason of its reset as if it had crashed. Ask why a core stopped only after it ran, as `ran` in `crates/probe/src/pair.rs` does.

## The SWO pin

- The trace unit (ITM) of a Cortex-M stays on after a session and after a reset. If nobody takes its text, a program that prints over SWO waits forever. `swo::stop_left_over` in `crates/probe` switches it off.
- Before the speed of the SWO pin changes, the trace unit must have sent what it has, or the rest comes out at the wrong speed. The bit `BUSY` in its control register tells when, and `become_quiet` in `crates/probe/src/swo.rs` waits for it.
- The chip itself loses messages for the SWO pin, not the probe: it keeps only about ten bytes until the pin has sent them, and then tells of a gap. Two timers with the same clock can meet at the same moment each time, or never, as they were started. So the same program had a gap in each millisecond on one board and none on another, which looked like a fault of the probe. `send` in `crates/probe/src/swo.rs` lets the timeline count in steps of 64 cycles, and then they fit. With 16, it still lost them at a third of the distances. To test such a thing, set the distance of the two timers to the cycle and try all of them, and do not rely on where they happen to be.
- A Cortex-M7 does not have these steps. It takes the bits without an error, reads them back as 0 and counts each cycle, so all times were 64 times too long. See [the table below](#which-core-counts-in-steps).
- A time in the trace belongs only to the last packet before it. A packet without one came in the same step as what was told before, and a time with the mark for late is when the pin was free, not when something happened. See `take` in `crates/engine/src/timing.rs`.
- Switch on what sends (ITM) before what makes events (DWT). Otherwise each record begins with a gap.
- Data of the SWO pin can come 270 ms late if the computer, or the one around a virtual machine, is busy. Tests must wait for it, not only sleep. Never overload the computer for a test while a probe is in use: a J-Link on a Nucleo board then left the USB port, and came back as `STM32 STLink`.

### Which core counts in steps

The field is `TSPrescale` of the register `ITM_TCR`. Not every core has it, and then, as Arm writes, "these bits are reserved, RAZ/WI": they read as 0. So `send` reads them back, and never decides by the name of a chip.

| Core | Chips with a SWO pin that Blinkwright knows | In the manuals | Measured |
| --- | --- | --- | --- |
| Cortex-M3 | STM32F1, F2, L1 | Steps of 1, 4, 16 and 64 | Not yet |
| Cortex-M4 | STM32F3, F4, G4, L4, WB5, nRF52 | Up to the core. ST lists the field | Steps of 64 on an STM32F401 and an nRF52832 |
| Cortex-M7 | STM32F7 | Up to the core. ST lists the field, although it is missing | No steps on an STM32F746 |
| Cortex-M33 | STM32C5, H5, L5, U5 | Steps of 1, 4, 16 and 64 in those of the H5, L5 and U5 | Steps of 64 on an STM32C5A3 |

What the manuals leave open for a Cortex-M3: Arm describes the steps only for the clock of the pin, while the timeline uses that of the core. Where it was measured, they work for both. If a core took the bits and did not use them, the check `timeline` of `test-board` would tell, because it compares the time with that of `timing`. The [sources](../research.md#sources) are under Arm.

## QEMU

- Without `-icount`, the timers of an emulated Arm chip go on between two single steps, and on a slow computer a step to the next line never leaves an interrupt. `crates/probe-emulator/src/lib.rs` sets it. Espressif's QEMU does not have it. A test that counts what comes in a fixed time still fails on a slow computer: wait until enough has come.
- QEMU 10.0.13 sometimes answers that it made a single step and has executed nothing, if the computer is busy: about 24 of 10000 steps with eight emulators at once. A breakpoint then counts twice. It is corrected in 11.2, and Blinkwright does nothing about it. A test that fails once in many runs may be right: repeat it with several at once before calling it unstable. If you compare with an older version in another folder, build its `firmware/demo` first, or the tests are skipped and seem to pass.
- With `-icount`, QEMU 11.2.0 is not reliable after a running program was halted and went on. Blinkwright then asked for one step at a watched variable, and the program stood in the interrupted function: 42 of 654 runs with twelve at once, all of them right after such a halt. A small GDB client without Blinkwright did not show this wrong step. But when it halted the program again and again, QEMU ended with `Raised interrupt while not in I/O function` in 11 of 12 runs, and never without halts. So the cause is probably in QEMU, and is not proven. Blinkwright does nothing about it, and `stops_when_a_variable_changes` does not ask for the function there.
- QEMU before 10 loses what the debugger writes to peripherals, so Blinkwright refuses it. On a Mac with Apple Silicon, some versions hang at the first data breakpoint, see [decision 17](../decisions.md#17-where-qemu-comes-from). The tests with the emulated chip pass with 10.2.1 and 11.2.
- QEMU does not emulate the clocks of most Zephyr boards. Use `qemu_cortex_m0`, `mps2/an386` or `mps2/an521/cpu0`.
