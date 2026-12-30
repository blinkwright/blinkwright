# Nordic and RP2040

For what debugs an nRF or a Raspberry Pi Pico, in `crates/probe-jlink` and `crates/probe`.

## Nordic

- On an nRF54L the program itself keeps the debug port open after a reset, in `SystemInit` of Nordic. A program without that code may lock the debugger out until the whole chip is erased. Test with a program of Zephyr, and look for `nrf54l_handle_approtect` in it before writing.
- An nRF52832 answers the debugger with zeros where no memory is, without an error. The program itself crashes there.
- SysTick of an nRF52 stands still while the core sleeps, but not while a debugger is connected. A program that takes its time from it works only with the debugger. Look at the serial port after `detach`.
- A SoftDevice of Nordic stops the program if something writes to its peripherals, also if it was the debugger. It enters its fault handler with 0x1001. See `unwatched` in `crates/probe/src/swo.rs`.

## RP2040

- An RP2040 has three debug ports at the same two wires: one for each core, and one for a rescue. When the third is asked for power, the chip stays in reset, and both cores are silent for every debugger until the request is taken back or the board has no power for a moment. SEGGER's library does that whenever it connects with another name than `RP2040_M0_0`, such as `Cortex-M4`. So `JLink::look` in `crates/probe-jlink/src/driver.rs` first asks for the port of the first core by its number, see `is_rp2040` in `raw.rs`. A chip that is already held this way still answers at its third port, `0xF1002927`: writing 0 to the control register there frees it, without a hand at the cable.
- After a reset, an RP2040 halts before its loader has switched the flash on. What the second core or the debugger reads from the flash then is wrong, stays in the cache of the chip, and is what the program runs later: nothing empties the cache after that point. A second core that still runs while the first one is reset does it nearly each time. So `empty_flash_cache` in `crates/probe-jlink/src/driver.rs` does it each time the core goes on from a place outside of the flash.
- SEGGER's library cannot write an RP2040 through its second core (`RP2040_M0_1`). It answers with the code -1 and leaves the program on the first core stopped. See `needs_first_core` in `crates/probe-jlink/src/driver.rs`.
- After `multicore_reset_core1` in a program, SEGGER's library reaches the first core of an RP2040 through the connection to the second one, without an error. `reaches_its_core` in `crates/probe-jlink/src/driver.rs` asks `CPUID` of the SIO. Let the second core run before the first, or that reset meets a core that the library still believes to be halted, and it hangs.
- Closing a connection lets its core run. The second core of an RP2040 then reads the flash while it is written, and the next program crashes before `main`. `without_second_core` in the same file keeps it in reset. Test with two different programs in turn, because the same one is not written twice.
- A halted core of an RP2040 stops the timer for both, unless `DBGPAUSE` is changed. A program that waits on the other core is not broken.
- `__StackLimit` of the Pico SDK is the end of the heap, not of the stack: the stack of the second core lies above it.
