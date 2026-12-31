# J-Link

For `crates/probe-jlink`, whatever chip is behind the probe. See also [Nordic and RP2040](nordic-and-rp2040.md).

## SEGGER's library

- SEGGER's library runs in a helper, which is the same program started again. A small program of your own that calls `engine::chips` or opens a J-Link must therefore answer `engine::JLINK_HELPER` first, as `run_engine` in `crates/client` does. Otherwise it starts itself without end.
- If the core does not answer at once, SEGGER's library resets the chip and still reports success. What must happen before that goes through `Raw` in `crates/probe-jlink/src/raw.rs`.
- The library sets the bits for Stop of `DBGMCU_CR` by itself when it connects to an STM32F446, and clears them when it closes, also those of the program. It often leaves `C_DEBUGEN` on, whether the program sleeps or not. To see what a session leaves behind, look through `Raw` in `crates/probe-jlink/src/raw.rs` without `connect`, because connecting changes it.
- Never end a program while it talks to a J-Link. The probe of a NUCLEO-F446RE left the USB port for some seconds after that.
- J-Link's library lets a program crash without stopping, and each reset by the library switches off what stops the core. `reset_and_halt` in `crates/probe-jlink` sets it again.
- SEGGER's functions have nearly the same names: `JLINKARM_GetNumBPs` counts the breakpoints that are set, not the free ones.
- The function `JLINKARM_GetEmbeddedFWString` of SEGGER's library wants the whole text of the firmware, with `compiled` in it. With the name of the probe alone it answers -1, as if it had none. It has none for an ST-LINK that was turned into a J-Link.
- SEGGER's library removes the write protection of an STM32F4 without a word when it erases, and already when it connects if it may unlock the chip. See `open_to_erase` in `crates/engine/src/worker/connection.rs`. It also keeps old flash in a cache, which only its command `InvalidateCache` empties.
- SEGGER's library erases a locked chip when it connects, if its windows are switched off: it answers its own question with yes. `answer_unlocking` in `crates/probe-jlink/src/library.rs` says no. Set before the probe is open, the function never returns.
- SEGGER's library asks to accept its terms of use in a window of its own, if the probe is an ST-LINK turned into a J-Link. On Linux it does so only with a desktop. After 5 seconds without an answer, Blinkwright tells to look for that window, and after 3 minutes it gives up. See `open` in `crates/probe-jlink/src/transport.rs`.

## Monitor mode, which keeps the radio alive

- SEGGER's library ignores `SetMonModeDebug = 1` without a word if the probe or the chip cannot do it, if the program has no monitor, and until the library starts the core itself the next time. Behind a bootloader it has to look again. Bit 0 of `DHCSR` tells: it is off only with the monitor. See `find_monitor` in `crates/probe-jlink/src/driver.rs`.
- With the monitor, a breakpoint inside an interrupt or under `irq_lock` becomes a HardFault, and vector catch does nothing.

## The probe itself

- SEGGER's `JLinkExe` updates the firmware of a probe without asking, and stopping it in between leaves the probe unusable until the update runs again to its end. Do not start it for tests. Use Blinkwright's driver, which sends `DisableAutoUpdateFW` before it opens a probe.
- The J-Link of an nRF52-DK stops and leaves the USB port, until its cable is pulled, if its serial port gets data faster than the wires carry it. Newer boards do not show it. `Port::send` in `crates/serial` keeps the pace, so write to a port only through it.
- The serial port of a J-Link on a Nucleo board ignores the number of data bits, and passes the parity on as the eighth bit. `open_as` in `crates/serial` removes it.
