# Why did the program crash, hang or reset?

The names in brackets are the MCP tools for the same step.

## First: do not destroy what is there

Do not write the program again and do not reset. If the chip still stands in the fault:

1. `blinkwright attach` connects without disturbing it. [`connect`]
2. `blinkwright status` tells where it stands. After a fault it explains the reason from the registers of the chip, such as an access to an address where nothing is. [`status`]
3. If the program sits in the endless loop of a fault handler, `blinkwright halt` first. [`control_program`]
4. `blinkwright stack` and `blinkwright locals --frame 1` show the functions that led there and their variables. [`read_stack`]
5. `blinkwright state save crash.bwstate` keeps everything in a file, so that it can be looked at later without the chip. [`save_state`]
6. If the reason says "some instructions earlier", the line is a later one. Only now, `blinkwright reset --exact` starts the program again: repeat what led to the crash, and the next one names the exact line and address. Only for a Cortex-M3 or M4. The action over MCP is "reset_exact". [`control_program`]

## Then: the usual reasons

| What you see | Look at |
| --- | --- |
| Access to address 0 or a small one | A null pointer. Which one is it in `locals`? |
| Access to a peripheral that fails | Its clock is off. Read the RCC or clock registers with `peripheral read` |
| A strange return address, or a stack without sense | The stack overflowed: `blinkwright stack --use`, and `blinkwright threads` with an RTOS [`read_stack_use`, `read_threads`] |
| Damage somewhere else each time | A write beyond an array: `blinkwright heap` finds damage of the heap, `blinkwright break data <variable>` stops at the line that writes [`read_heap`, `stop_at_variable`] |
| It resets again and again | A watchdog, the supply, or a fault handler that restarts. `blinkwright serial` or `log` shows the last words. `blinkwright options` shows a watchdog that starts by itself [`read_option_bytes`] |
| It hangs without a fault | `halt`, then `stack`: what does it wait for? With an RTOS, `threads` and `objects` tell who waits for whom [`read_rtos_objects`] |
| Only without the debugger | Timing, sleep, or text over a port that nobody reads |

An ESP32 prints its crash over the serial port. `blinkwright serial --reset --seconds 10` adds the source line to each address. [`open_serial`, `read_log`]

## Prove it

A reason is found when you can say which line did it and why, and when the crash is gone after the change **and** you know how to bring it back. Let the program run through the same place again: `blinkwright run --wait --seconds 30` fails if it does not stop, which here is what you want.
