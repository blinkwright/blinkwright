# Command line and MCP

The command line works today. The MCP tools are planned.

## Command line

`blinkwright <command> --help` explains each command. All of them find the project from the current folder, or with `-C <folder>`. With `--json` the result is JSON. The exit code is 0 for success and 1 for a failure.

The window and the command line share one session: halt in one, and read a variable in the other.

```text
blinkwright init [--chip <name>] [--probe <id>] [--interface swd|jtag] [--speed <kHz>]
blinkwright doctor                          Which programs are installed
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
blinkwright break add|remove <file>:<line>... | list | clear

blinkwright stack
blinkwright locals [--frame <n>] [--format hex|binary]
blinkwright get <expression>... [--format hex|binary]
blinkwright set <expression> <value>
blinkwright watch <expression>... [--rate <Hz>] [--seconds <s>]      CSV
blinkwright registers
blinkwright memory read <address> [length] [--output <file>]
blinkwright memory write <address> <bytes>
blinkwright peripheral list
blinkwright peripheral read <peripheral>[.<register>]
blinkwright peripheral write <peripheral>.<register>[.<field>] <value>
blinkwright log [--seconds <s>]             Text from the program, over RTT
```

Example for an automated test:

```bash
blinkwright debug && blinkwright run
blinkwright get motor.state --json
```

## MCP tools

The tools are fewer and broader than the CLI commands, so an assistant can choose well between them. Permission levels are defined in [architecture.md](architecture.md#7-safety-rules).

| Tool | Level | Purpose |
| --- | --- | --- |
| `session_status` | Observe | Probe, chip, core state, program loaded, capabilities |
| `read_variables` | Observe | One or more expressions, with types |
| `read_memory` | Observe | Bytes or typed values |
| `read_peripheral` | Observe | Registers decoded into fields. Refuses reads with side effects |
| `sample_variables` | Observe | Record over time, return statistics and reduced data |
| `get_backtrace` | Observe | Frames with locals |
| `explain_fault` | Observe | Decoded fault with evidence |
| `read_logs` | Observe | RTT, SWO and build output |
| `analyze_size` | Observe | Memory usage |
| `search_symbols` | Observe | Find functions, variables and types |
| `build_project` | Control | Build and return structured errors. Runs project build scripts |
| `control_core` | Control | Halt, run, step, reset |
| `set_breakpoint`, `remove_breakpoint` | Control | Code and data breakpoints |
| `write_variable`, `write_memory`, `write_peripheral` | Modify | |
| `program_flash` | Modify | |
| `erase_chip`, `write_option_bytes` | Destructive | Confirmed by the user each time |
