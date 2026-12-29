# Measure time, stack, heap, flash and RAM

The names in brackets are the MCP tools for the same step.

## Without a chip

- `blinkwright size` shows flash and RAM of the built program by region, file and symbol. [`firmware_size`]
- `blinkwright size --stack` finds the deepest path of calls and how much stack it needs. [`stack_by_call_path`]
- `blinkwright changes` tells what the changes since the last commit cost in flash and RAM. [`git_changes`]

## On the chip

- **Stack.** `blinkwright stack --measure`, let the program do its hardest work, then `blinkwright stack --use`. [`measure_stack`, `read_stack_use`] It shows only what has happened, so provoke the worst case.
- **Threads.** `blinkwright threads` shows the stack of each one. [`read_threads`]
- **Heap.** `blinkwright heap` shows used and free memory and who has each block. [`read_heap`] Compare two moments to find a leak.
- **A variable over time.** `blinkwright watch <expression> --rate 1000 --seconds 1`. [`record_variables`] The result names the rate that was reached. Values between two samples are not seen.
- **Where the time goes.** `blinkwright timing --seconds 2` shows the share of functions, interrupts and sleep. [`measure_timing`]
- **What happens when.** `blinkwright timeline` puts interrupts, tasks and variables on one axis. [`record_timeline`]
- **Who writes a variable.** `blinkwright accesses <variable> --on write` tells each access with its line. [`record_accesses`]

The last three need the SWO pin of an Arm Cortex-M3 or newer. The pin must be wired to the probe, which a Cortex-M0 cannot do at all. If nothing arrives, the command tells what is missing.

## How to compare

Measure before the change, change one thing, and measure again in the same way. Tell the user both numbers, and how long you measured.
