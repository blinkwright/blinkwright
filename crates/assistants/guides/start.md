# Open or create a project, build it and write the chip

The names in brackets are the MCP tools for the same step.

## A project that exists

1. `blinkwright status` tells whether a chip is connected and what it does. [`status`]
2. `blinkwright needs` lists the tools that the project needs and which are missing. [`list_project_needs`] Install only after the user agreed: `blinkwright needs --install`. A licence is only for the user to accept.
3. If there is no `blinkwright.toml`, or it names no chip:
   - `blinkwright find-target` asks all connected probes what hangs on them. It only reads. [`find_targets`]
   - `blinkwright init --chip STM32F407VG`, or `--board nrf52840dk/nrf52840` for Zephyr. [`set_up_project`] Never guess the chip. If nothing tells it, ask.
   - Other choices: `--probe`, `--interface`, `--speed`, `--port`, `--baud`. Without a board, `--probe emulator` runs programs for some chips on this computer.
   - A folder of STM32CubeMX, STM32CubeIDE, Keil or IAR: `blinkwright import` or `blinkwright cubemx`. [`inspect_project_import`, `import_project`, `inspect_cubemx`, `import_cubemx`]
4. `blinkwright build` prints errors with their place. [`build_project`] Correct the first error first, the others often come from it.
5. `blinkwright debug` builds, writes the program and stops at `main`. [`build_project`, then `program_chip`] `blinkwright flash` builds, writes and lets it run without debugging.

Over MCP, a build that takes long tells its progress. Do not start it a second time.

## A new project

1. `blinkwright starters --find <words>` searches chips and boards of all manufacturers. [`find_boards`] For ST's HAL take an entry that ends with `-hal`.
2. `blinkwright starters --board <id>` tells which tools are missing. [`check_starter`]
3. `blinkwright new <name> --board <id>` makes a new folder inside the current one. [`create_project`]
4. Over MCP, `open_project` with the name of the new folder lets all other tools work there. On the command line, add `-C <name>`.
5. Build it before you change anything, so that later errors are yours.

The user can open the same folder in the window at any time, also while you work in it.

## Several boards

If more than one probe is connected, name the one that is meant: `blinkwright init --probe stlink:<serial>`, with the entry of `find-target`. The same holds for serial ports: `blinkwright ports`, then `init --port`. [`list_ports`]
