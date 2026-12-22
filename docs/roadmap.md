<!-- Written by `cargo xtask features` from features.toml. Do not edit. -->

# Roadmap

The steps are in the order of work and have no dates. All functions by area are in [features](features.md).

## 1. Editor

**Goal:** Write and navigate firmware without needing another editor.

29 of 32 functions done, 3 in preview.

### Work to do

1. Find references, rename a symbol and list the symbols of a file, through clangd.
2. Remember open tabs and breakpoints, and recover unsaved text after a crash.
3. Give Windows and Linux an application menu, and try the window on both.

### Functions

- [x] Open any folder, with a list of recent ones
- [x] Page of a project without open files, with its files in Edit and the ways to start in Debug
- [x] Start page with the logo and the recent projects, also in File → Open Recent
- [x] Open a folder by dropping it on the window or, on macOS, on the icon of the app
- [x] File tree: create, rename, delete to the trash
- [x] Open a file or run a command from one box
- [x] Search in the whole project
- [x] Notice files changed by other programs
- [x] Ask before unsaved text is lost
- [x] Remember open tabs and breakpoints
- [ ] Recover unsaved text after a crash *(preview)*
- [x] Replace in the whole project
- [x] Two files side by side
- [ ] Application menu on Windows and Linux *(preview)*
- [x] Colours for C, C++ and CMake
- [x] Completion while typing
- [x] Errors and warnings while typing
- [x] Documentation when the pointer rests on a name
- [x] Go to definition, go back
- [x] Switch between header and source
- [x] Format a file, also when saving
- [x] Keep the indentation style of each file
- [x] Settings in one window, applied at once
- [x] Guide for the first start: tools, chip, probe, build
- [x] Settings of the project: chip, probe, interface, speed, build
- [x] Download clangd for macOS, Windows and Linux
- [x] Find all uses of a name
- [x] Rename a symbol in all files
- [x] List the functions and types of a file
- [x] Apply the corrections that clangd proposes
- [x] Comment, move and duplicate lines
- [ ] Fold functions and blocks *(preview)*

## 2. Run control

**Goal:** Click beside a line in the window, and a real board stops there.

3 of 17 functions done, 14 in preview.

### Work to do

1. Run the tests of the emulated chip on real boards with J-Link and ST-LINK/V2.

### Functions

- [ ] Find connected probes *(preview)*
- [ ] Identify an STM32 without reset or halt *(preview)*
- [ ] J-Link: full control *(preview)*
- [ ] ST-LINK/V2, V2-1, V3: full control *(preview)*
- [ ] Attach to a running program without reset *(preview)*
- [x] Window, command line and assistants share one session
- [x] Debug on an emulated chip, without a board
- [ ] Breakpoints with a click beside the line *(preview)*
- [ ] List of breakpoints, to switch off or remove *(preview)*
- [ ] Run, halt, step over *(preview)*
- [ ] Step into, step out, run to cursor, step one instruction *(preview)*
- [ ] Reset, and reset then halt *(preview)*
- [ ] Call stack *(preview)*
- [ ] True state of each breakpoint and free hardware slots *(preview)*
- [ ] Conditions and hit counts *(preview)*
- [ ] Print a message without changing the source *(preview)*
- [x] Commands with readable or JSON output

## 3. Live inspection

**Goal:** See and change every variable, register and byte of a running board.

10 of 27 functions done, 17 in preview.

### Work to do

1. Search, fill, compare and save memory.
2. Disassembly, the use of the stack, and memory shown as variables.
3. Offer each function in the command line at the same time as in the window.

### Functions

- [ ] Explain a peripheral register in the code, from SVD *(preview)*
- [ ] Stop when a variable changes, is read or written *(preview)*
- [x] Disassembly mixed with source
- [x] Live Watch: variables while the program runs
- [ ] Add any C expression, change a value while running *(preview)*
- [ ] Open structures and arrays, choose the number format *(preview)*
- [x] Choose the rate, see the achieved one
- [x] Plot variables over time
- [ ] Record values to a file *(preview)*
- [x] Local variables of each function in the call stack
- [ ] List and filter all static variables *(preview)*
- [x] Core registers
- [x] Peripheral registers with their fields, from SVD
- [ ] Change a field, mark what changed, search by name *(preview)*
- [ ] Own groups with the registers you use *(preview)*
- [ ] Warn before reading a register that changes when read *(preview)*
- [ ] Memory view with changed bytes marked *(preview)*
- [ ] Any address: RAM, flash, peripherals, external memory *(preview)*
- [ ] Edit, fill and search memory *(preview)*
- [ ] Save memory to a file, compare it with a file or the program *(preview)*
- [x] Memory shown as variables with names and types
- [ ] Stack content and highest use, with a limit *(preview)*
- [ ] Explain a fault in words, with the line that caused it *(preview)*
- [x] Save the state of the board and open it later without hardware
- [ ] RTT terminal *(preview)*
- [x] Semihosting output
- [ ] Every debug function as a command *(preview)*

## 4. Build and projects

**Goal:** From a new folder to a program running on the board, with nothing else installed by hand.

8 of 34 functions done, 25 in preview.

### Work to do

1. Download toolchains with a fixed version and checksum.
2. Program flash through SEGGER's library and ST's programming API.
3. Templates for chips and boards, and import of STM32CubeMX projects.

### Functions

- [ ] Built-in terminal *(preview)*
- [x] Colours for assembly and linker scripts
- [ ] Build with CMake and Ninja, errors linked to the source *(preview)*
- [ ] Cancel a build and prevent automatic programming *(preview)*
- [x] Download the Arm GNU compiler, CMake and Ninja, with a fixed version
- [ ] Download the LLVM compiler for Arm *(preview)*
- [ ] Program, verify and erase flash *(preview)*
- [x] Write external flash of the emulated STM32F405 and F407
- [x] Write external flash of an STM32, with ST's loaders
- [ ] Read the option bytes and protection of an STM32 *(preview)*
- [x] Change option bytes and protection of the emulated STM32F405 and F407
- [ ] Change option bytes and protection of real chips
- [ ] Install everything that the chosen board needs with one button *(preview)*
- [ ] Install missing build tools for a starter and recheck its SDK *(preview)*
- [ ] Check local tools before creating a project *(preview)*
- [ ] Board-independent firmware starters *(preview)*
- [ ] Discover MCU names from local vendor catalogs and SDKs *(preview)*
- [ ] Show target provenance, memory regions and separate build, flash and debug capabilities *(preview)*
- [ ] Edit linker memory regions with overlap and address checks *(preview)*
- [ ] Map sections, stack, heap and reserved ranges with a link map view *(preview)*
- [ ] Configure pre-build and post-build programs and arguments *(preview)*
- [x] Show what a build runs, with the compiler and linker calls
- [ ] Edit defines, include paths, optimization, warnings and build profiles *(preview)*
- [ ] Configure map files, size reports and HEX and BIN export *(preview)*
- [x] Show file type icons in the workspace and tabs
- [ ] Browse binary files by offset, hex bytes and ASCII *(preview)*
- [ ] Inspect Intel HEX addresses, gaps, records and checksums *(preview)*
- [ ] Switch between Markdown source and rendered preview *(preview)*
- [ ] Open CubeMX and other project formats as text or in a registered tool *(preview)*
- [ ] Run external static analysis with MISRA C and other safety rule profiles *(preview)*
- [ ] New project from a chip or a board *(preview)*
- [ ] STM32 HAL blink starters with pinned CubeF0 and CubeF4 packages *(preview)*
- [ ] Open STM32CubeMX projects that use CMake *(preview)*
- [x] Flash and RAM use by region, file and symbol

## 5. Version control

**Goal:** See, commit and exchange changes with Git without leaving the window, and without ever losing work.

16 of 18 functions done, 2 in preview.

### Work to do

1. Read a repository without starting any program that it names. The design is in docs/git.md.
2. Mark changed lines, compare them and undo one change.
3. Commit files or parts of them, with the hooks and signatures of the user.
4. Branches, stash and history. Then clone, fetch, pull, push and conflicts.
5. Connect it with the firmware: the commit on the chip, and the flash and RAM that a change costs.

### Functions

- [x] Open any repository without running its programs
- [x] Branch in the title bar, changed files in the tree and tabs
- [x] Mark changed lines beside the text, show the old text, undo one change
- [x] Compare a file with the last commit, and a commit with the one before
- [x] Stage files or parts of them, and commit
- [x] Create and switch branches, keep unfinished changes
- [x] History of the project, of a file and of a line
- [x] Clone, fetch, pull and push
- [x] Ask for passwords, passphrases and new servers in the window
- [x] Resolve conflicts: choose a side for each place, both, or edit by hand
- [ ] Tell which commit the program on the chip was built from *(preview)*
- [x] Flash and RAM that the changes cost since the last commit
- [x] New projects with a repository and a first commit
- [x] Warn before a commit with private keys or very large files
- [ ] Review what CubeMX changed when it generated again *(preview)*
- [x] Get missing submodules and bring others to the expected commit
- [x] Follow what a terminal does to the repository
- [x] Changes and commits for assistants, and `blinkwright changes`

## 6. Automation

**Goal:** A script or an AI assistant works on the same session as you, within limits you set.

1 of 4 functions done, 3 in preview.

### Work to do

1. Try the MCP server with several assistants, and let the window start it.
2. Examples for automated tests on real hardware.

### Functions

- [ ] MCP server for AI assistants *(preview)*
- [ ] Permission levels: observe, control, modify, destroy *(preview)*
- [x] Show which client halted or changed something
- [ ] Automated tests on real boards, with exit codes *(preview)*

## 7. Nordic, ESP32 and Zephyr

**Goal:** Program and debug an nRF5x or an ESP32 board as easily as an STM32, with or without Zephyr.

6 of 18 functions done, 10 in preview.

### Work to do

1. nRF5x first: its Arm cores use the drivers that exist already.
2. Open, build and debug Zephyr projects through Zephyr's own tool `west`.
3. Program ESP32 chips through Espressif's own tools, then debug them.

### Functions

- [ ] Nordic nRF5x: identify and program *(preview)*
- [ ] Nordic nRF5x: full debugging *(preview)*
- [ ] Nordic nRF5x: unlock a protected chip
- [ ] Nordic nRF5x: program a SoftDevice or a bootloader together with the program *(preview)*
- [ ] Nordic nRF5x: keep the radio alive at a breakpoint
- [ ] Zephyr: open, build and program projects *(preview)*
- [x] Zephyr: choose the board from a list
- [x] Zephyr: find, explain and change the options of Kconfig
- [x] Zephyr: devices, pins and settings of the devicetree
- [x] Zephyr: connect parts to I2C and SPI and choose pins in the devicetree
- [ ] Zephyr: threads with their stacks and state *(preview)*
- [ ] ESP32: program through USB or a serial port *(preview)*
- [ ] ESP32: open and build ESP-IDF projects *(preview)*
- [ ] ESP32: serial monitor that explains a crash with source lines *(preview)*
- [x] ESP32: find, explain and change the options of ESP-IDF
- [x] Serial port of any board: read and write text
- [ ] ESP32-C, H and P: debugging *(preview)*
- [ ] ESP32, S2 and S3: debugging *(preview)*

## 8. Trace and timing

**Goal:** See what the firmware did over time, not only where it is now.

1 of 9 functions done, 8 in preview.

### Work to do

1. Receive SWO from both probes and write our own decoder.
2. Put interrupts, tasks, variables and messages on one time axis.
3. Read tasks, stacks and objects of an RTOS.

### Functions

- [x] Stack use by call path, without running
- [ ] SWO: messages, interrupts and program counter *(preview)*
- [ ] Record each access to a variable *(preview)*
- [ ] One timeline for interrupts, tasks, variables and messages *(preview)*
- [ ] Where the time goes, by function and interrupt *(preview)*
- [ ] FreeRTOS: tasks with their stacks and state *(preview)*
- [ ] Heap of FreeRTOS and newlib: blocks, their owners, free pieces and damage *(preview)*
- [ ] Queues, semaphores, mutexes and timers of FreeRTOS and Zephyr *(preview)*
- [ ] ThreadX: threads, queues, semaphores and timers *(preview)*

## 9. More hardware

**Goal:** More chips, probes and existing projects.

0 of 8 functions done, 2 in preview.

### Work to do

1. A second core architecture, to prove that the structure holds.
2. Import projects from STM32CubeIDE, Keil and IAR.

### Functions

- [ ] Raspberry Pi Pico: build, program and debug the RP2040 and RP2350
- [ ] Share an ST-LINK with other ST programs
- [ ] Several cores in one session
- [ ] RISC-V
- [ ] Open projects of STM32CubeMX2 *(preview)*
- [ ] Import STM32CubeIDE, Keil and IAR projects *(preview)*
- [ ] Power measurement
- [ ] Instruction trace and code coverage
