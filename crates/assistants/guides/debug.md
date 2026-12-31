# Debug a program

The names in brackets are the MCP tools for the same step.

## Connect

- `blinkwright debug`: build, write the program, stop at `main`. [`build_project`, `program_chip`]
- `blinkwright attach`: look at a program that already runs, without disturbing it. [`connect`] Use this to see a fault that has just happened. Writing the program again would destroy it.
- `blinkwright detach` ends the session. The program goes on. [`disconnect`]

## Read while it runs

Global and static variables, peripherals and memory can be read without stopping:

```bash
blinkwright get motor.speed state.mode
blinkwright watch motor.speed --rate 100 --seconds 2      # CSV
blinkwright peripheral read TIM2.CR1
```

[`read_variables`, `record_variables`, `read_peripheral`] Local variables, the stack and the registers of the core need a halted program.

The answer `asleep in Stop` is no fault of the connection. The memory of an STM32 does not answer there. Values come back when the program wakes up, or after a halt.

Prefer this to stopping if the program drives something real. A motor whose control loop stands still can be damaged.

## Stop

```bash
blinkwright break add src/main.c:42 --if "count > 100"
blinkwright break data motor.duty                    # when a variable changes
blinkwright run --wait --seconds 10                  # fails if it does not stop in this time
blinkwright stack && blinkwright locals
blinkwright step over
```

[`set_breakpoint`, `stop_at_variable`, `control_program`, `read_stack`]

- A line without code is refused. Choose one with a statement. With optimization, some lines have none.
- `break add … --print "duty is {motor.duty}"` prints without stopping, and the text arrives in the log. This is the best way to follow a program that must not stand still.
- A chip has few places for breakpoints, often 4 to 8. `break list` tells how many are free.
- `optimized out` means that the compiler removed the variable at this place. Look one line earlier, in the calling function, or build with less optimization.
- Remove your breakpoints when you are done: `break remove`, or `break clear` if all of them are yours.

## Work in steps

1. Say what you expect to see.
2. Read or stop at the one place that can show whether it is so.
3. Only then change the code, build, write it and look again at the same place.

The user may be debugging in the window at the same time. `blinkwright actions` tells who did what. [`recent_actions`]
