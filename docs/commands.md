# Command line and MCP

Both work today, with the emulated chip. Tests with real probes follow.

## Command line

`blinkwright <command> --help` explains each command. All of them find the project from the current folder, or with `-C <folder>`. With `--json` the result is JSON. The exit code is 0 for success and 1 for a failure.

The window and the command line share one session: halt in one, and read a variable in the other.

```text
blinkwright init [--chip <name>] [--probe <id>] [--interface swd|jtag] [--speed <kHz>]
blinkwright doctor                          Which programs are installed
blinkwright install [tool]...               Download the missing ones: compiler, cmake, ninja, clangd
blinkwright probes
blinkwright chips [text]

blinkwright build
blinkwright debug [--no-build]              Build, write to the chip, stop at main
blinkwright attach                          Connect without disturbing the program
blinkwright detach
blinkwright status

blinkwright run [--wait]
blinkwright halt
blinkwright step [over|into|out|instruction]
blinkwright run-to <file>:<line>
blinkwright reset [--halt]
blinkwright break add <file>:<line>... [--if <condition>] [--skip <n>] [--print <text>]
blinkwright break data <expression> [--on change|write|read|any] [--if ...] [--skip ...] [--print ...]
blinkwright break remove <file>:<line>|<variable>... | list | clear

blinkwright assembly [function|address]     Instructions, mixed with the source
blinkwright stack
blinkwright stack --measure | --use         How full the stack is, and its highest use
blinkwright locals [--frame <n>] [--format hex|binary]
blinkwright get <expression>... [--format hex|binary]
blinkwright set <expression> <value>
blinkwright watch <expression>... [--rate <Hz>] [--seconds <s>]      CSV
blinkwright registers
blinkwright memory read <address> [length] [--output <file>]
blinkwright memory write <address> <bytes>
blinkwright memory find <address> <length> <bytes>
blinkwright memory fill <address> <length> [byte]
blinkwright memory compare [<address> <file>]    The compiled program without an address
blinkwright peripheral list
blinkwright peripheral read <peripheral>[.<register>]
blinkwright peripheral write <peripheral>.<register>[.<field>] <value>
blinkwright log [--seconds <s>]             Text from the program over RTT, and from breakpoints that print
blinkwright mcp [--allow observe|control|modify]
```

Example for an automated test:

```bash
blinkwright debug && blinkwright run
blinkwright get motor.state --json
```

### Rules of breakpoints

- `--if 'motor.duty > 0.9 && state != IDLE'` stops only when an expression in C is true.
- `--skip 100` passes 100 times first.
- `--print 'speed {motor.speed_rpm}, flags {flags,hex}'` prints and goes on, without a change to the source.
- `break data motor.duty` stops when the variable changes, and tells the old and the new value. The chip does this itself, with about four units.

A rule halts the core for a moment each time. The program runs much slower if this happens thousands of times per second.

## AI assistants

`blinkwright mcp` gives an assistant tools for one project, over the [Model Context Protocol](https://modelcontextprotocol.io). The assistant starts it and talks to it over standard input and output. Versions 2026-07-28 and 2024-11-05 to 2025-11-25 of the protocol are supported. For example, in Claude Code:

```bash
claude mcp add blinkwright -- blinkwright -C /path/to/project mcp --allow control
```

The assistant works in the same session as the window, so you see each stop and can take over at any time.

`--allow` sets what it may do. Without it, the assistant can only read. Each level includes the ones before, and [architecture.md](architecture.md#7-safety-rules) defines them.

| Tool | Level | Purpose |
| --- | --- | --- |
| `status` | Observe | Chip, probe, and where and why the program stopped. Explains a crash |
| `read_variables` | Observe | C expressions, with types and members |
| `list_variables` | Observe | Find global and static variables |
| `record_variables` | Observe | Follow numbers while the program runs: statistics and some points |
| `read_stack` | Observe | Active functions with their local variables |
| `read_stack_use` | Observe | How full the stack is, and its highest use |
| `read_assembly` | Observe | Instructions of a function, mixed with the source |
| `read_registers` | Observe | Registers of the core |
| `read_memory` | Observe | Bytes of RAM and flash |
| `find_in_memory`, `compare_flash` | Observe | Search for bytes, and check that the chip has the compiled program |
| `list_peripherals`, `read_peripheral` | Observe | Registers decoded into fields |
| `read_log` | Observe | New text from the program and from breakpoints that print |
| `list_breakpoints` | Observe | With the number of hits |
| `build_project` | Control | Runs the build command of the project, returns errors with their place |
| `connect`, `disconnect` | Control | Without disturbing the program |
| `control_program`, `run_to_line` | Control | Run, halt, step, reset |
| `set_breakpoint`, `stop_at_variable`, `remove_breakpoint` | Control | With conditions, counts and messages |
| `measure_stack` | Control | Begins to measure the highest use of the stack |
| `program_chip` | Modify | Write the compiled program, stop at `main` |
| `write_variable`, `write_memory`, `write_peripheral` | Modify | |

The engine refuses every read of an assistant that would change a register, such as the data register of a UART.
