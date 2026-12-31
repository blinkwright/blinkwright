<!-- Written by `cargo xtask features` from features.toml. Do not edit. -->

# Roadmap

The steps are in the order of work and have no dates. All functions by area are in [features](features.md).

## 1. Editor

**Goal:** Write and navigate firmware without needing another editor.

38 of 38 functions done, 0 in preview.

### Work to do

1. Try **New Window** with two boards on Windows and Linux.
2. Look at the menus and at everyday editing on a computer with Linux and an Intel or AMD processor. So far a virtual machine and a Raspberry Pi were used.
3. Names for screen readers on all buttons and fields.

### Functions

- [x] Open any folder, with a list of recent ones
- [x] Several projects at once, each in a window of its own
- [x] Page of a project without open files, with its files in Edit and the ways to start in Debug
- [x] Start page with the logo and the recent projects, also in File → Open Recent
- [x] Open a folder by dropping it on the window or, on macOS, on the icon of the app
- [x] A folder from outside opens beside the open project, not in its place
- [x] File tree: create, rename, delete to the trash
- [x] Open a file or run a command from one box
- [x] Search in the whole project
- [x] Notice files changed by other programs
- [x] Ask before unsaved text is lost
- [x] Move tabs, and close several at once from their menu
- [x] Remember open tabs and breakpoints
- [x] Recover unsaved text after a crash
- [x] Replace in the whole project
- [x] Two files side by side
- [x] Application menu on Windows and Linux
- [x] Colours for C, C++ and CMake
- [x] Completion while typing
- [x] Suggested functions come with their parameters, and Tab goes from one to the next
- [x] Errors and warnings while typing
- [x] Documentation when the pointer rests on a name
- [x] Go to definition, back and forward
- [x] Functions of a file with a filter, and search for functions, variables and types of the project
- [x] Switch between header and source
- [x] Format a file, also when saving
- [x] Keep the indentation style of each file
- [x] Settings in one window, applied at once
- [x] Guide for the first start: tools, chip, probe, build
- [x] Settings of the project: chip, probe, interface, speed, build
- [x] Download clangd for macOS, Windows and Linux
- [x] Find all uses of a name
- [x] Show who calls a function, and the function around the cursor
- [x] Rename a symbol in all files
- [x] List the functions and types of a file
- [x] Apply the corrections that clangd proposes
- [x] Comment, move and duplicate lines
- [x] Fold functions and blocks

## 2. Run control

**Goal:** Click beside a line in the window, and a real board stops there.

17 of 17 functions done, 0 in preview.

### Work to do


### Functions

- [x] Find connected probes
- [x] Identify an STM32 without reset or halt
- [x] J-Link: full control
- [x] ST-LINK/V2, V2-1, V3: full control
- [x] Attach to a running program without reset
- [x] Window, command line and assistants share one session
- [x] Debug on an emulated chip, without a board
- [x] Breakpoints with a click beside the line
- [x] List of breakpoints, to switch off or remove
- [x] Run, halt, step over
- [x] Step into, step out, run to cursor, step one instruction
- [x] Reset, and reset then halt
- [x] Call stack
- [x] True state of each breakpoint and free hardware slots
- [x] Conditions and hit counts
- [x] Print a message without changing the source
- [x] Commands with readable or JSON output

## 3. Live inspection

**Goal:** See and change every variable, register and byte of a running board.

27 of 27 functions done, 0 in preview.

### Work to do

1. Do the checks by hand of docs/hardware.md, such as pulling the cable while a program runs.
2. After a crash, open the line that caused it and not the handler. For a wrong write, offer to run again without the write buffer of the core (DISDEFWBUF), which names the exact line and address on a Cortex-M4.
3. Keep the connection while the program of an STM32 is in Stop or Standby, with the bits of DBGMCU for them.
4. Find out why a stop at a changed variable is sometimes shown in the interrupted function, with the emulated chip on a busy computer. The test stops_when_a_variable_changes fails once in 80 to 240 runs.
5. Run 100 connections and eight hours of live values with a measurement of the memory.

### Functions

- [x] Explain a peripheral register in the code, from SVD
- [x] Stop when a variable changes, is read or written
- [x] Disassembly mixed with source
- [x] Live Watch: variables while the program runs
- [x] Add any C expression, change a value while running
- [x] Open structures and arrays, choose the number format
- [x] Choose the rate, see the achieved one
- [x] Plot variables over time
- [x] Record values to a file
- [x] Local variables of each function in the call stack
- [x] List and filter all static variables
- [x] Core registers
- [x] Peripheral registers with their fields, from SVD
- [x] Change a field, mark what changed, search by name
- [x] Own groups with the registers you use
- [x] Warn before reading a register that changes when read
- [x] Memory view with changed bytes marked
- [x] Any address: RAM, flash, peripherals, external memory
- [x] Edit, fill and search memory
- [x] Save memory to a file, compare it with a file or the program
- [x] Memory shown as variables with names and types
- [x] Stack content and highest use, with a limit
- [x] Explain a fault in words, with the line that caused it
- [x] Save the state of the board and open it later without hardware
- [x] RTT terminal
- [x] Semihosting output
- [x] Every debug function as a command

## 4. Build and projects

**Goal:** From a new folder to a program running on the board, with nothing else installed by hand.

44 of 46 functions done, 2 in preview.

### Work to do

1. Try transferring a verified package between two computers of the same kind, including Windows and Linux.
2. Try all changes of option bytes on an STM32F0, an STM32F7 and an STM32C5 too.
3. Install everything for a board with one button on a computer that has nothing yet, and STM32CubeProgrammer too.
4. Show the compiler calls of a project that was never configured.
5. More rules of CERT C, and exceptions of MISRA C with a reason.

### Functions

- [x] Built-in terminal
- [x] Colours for assembly and linker scripts
- [x] Build with CMake and Ninja, errors linked to the source
- [x] Cancel a build and prevent automatic programming
- [x] Download the Arm GNU compiler, CMake and Ninja, with a fixed version
- [x] Download the LLVM compiler for Arm
- [x] Erase the whole flash of an ESP32
- [x] Program, verify and erase flash
- [ ] Write external flash of an STM32, with ST's loaders *(preview)*
- [x] Read the option bytes and protection of an STM32
- [ ] Change option bytes and protection of real chips *(preview)*
- [x] Install everything that the chosen board needs with one button
- [x] Install missing build tools for a starter and recheck its SDK
- [x] Linux: install the rights for debug probes and the ESP32 emulator with a button
- [x] Check local tools before creating a project
- [x] Board-independent firmware starters
- [x] Discover MCU names from local vendor catalogs and SDKs
- [x] Show target provenance, memory regions and separate build, flash and debug capabilities
- [x] Edit linker memory regions with overlap and address checks
- [x] Map sections, stack, heap and reserved ranges with a link map view
- [x] Configure pre-build and post-build programs and arguments
- [x] Show what a build runs, with the compiler and linker calls
- [x] Edit defines, include paths, optimization, warnings and build profiles
- [x] Configure map files, size reports and HEX and BIN export
- [x] Save build tool versions for one project and check them before building
- [x] Save, check and install a selected package from a folder or USB drive
- [x] Keep a local copy of installed packages and restore missing ones offline
- [x] Reuse the saved Python package versions when installing the same Zephyr or nRF Connect SDK for a project
- [x] Show the version of each tool, and choose which copy is used
- [x] Show file type icons in the workspace and tabs
- [x] Browse binary files by offset, hex bytes and ASCII
- [x] Inspect Intel HEX addresses, gaps, records and checksums
- [x] Switch between Markdown source and rendered preview
- [x] Open CubeMX and other project formats as text or in a registered tool
- [x] Run external static analysis with MISRA C and other safety rule profiles
- [x] New project from a chip or a board
- [x] Show the steps of a new project, with their output, and stop them
- [x] STM32 HAL blink starters with pinned CubeF0 and CubeF4 packages
- [x] STM32 HAL projects for all families, without STM32CubeMX
- [x] Label and filter for the framework of each target in a new project
- [x] Find the connected board, for a new project and the settings of one
- [x] Allow long paths of Windows from the message of a failed build
- [x] Show the version of ST's HAL in a project, and change to a newer or older one
- [x] Open STM32CubeMX projects that use CMake
- [x] Say when nobody has tried Blinkwright with this version of a program of others
- [x] Flash and RAM use by region, file and symbol

## 5. Version control

**Goal:** See, commit and exchange changes with Git without leaving the window, and without ever losing work.

18 of 18 functions done, 0 in preview.

### Work to do

1. Clone, pull and push with servers on the internet, and answer their questions for a password on Windows and Linux.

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
- [x] Tell which commit the program on the chip was built from
- [x] Flash and RAM that the changes cost since the last commit
- [x] New projects with a repository and a first commit
- [x] Warn before a commit with private keys or very large files
- [x] Review what CubeMX changed when it generated again
- [x] Get missing submodules and bring others to the expected commit
- [x] Follow what a terminal does to the repository
- [x] Changes and commits for assistants, and `blinkwright changes`

## 6. Automation

**Goal:** A script or an AI assistant works on the same session as you, within limits you set.

10 of 10 functions done, 0 in preview.

### Work to do

1. Try the MCP server with several assistants.
2. Examples for automated tests on real hardware.
3. Guide tests on boards of the community, with a report that the user reads before sending it.

### Functions

- [x] MCP server for AI assistants
- [x] Permission levels: observe, control, modify, destroy
- [x] Erase a chip and change option bytes over MCP, after a question to the user
- [x] Long work tells an assistant that it goes on
- [x] An assistant creates a project, sets it up and goes on in it
- [x] A skill that teaches assistants to use Blinkwright
- [x] Guides for usual tasks, in the program and over MCP
- [x] The command `blinkwright` in every terminal of a Mac
- [x] Show which client halted or changed something
- [x] Automated tests on real boards, with exit codes

## 7. Nordic, ESP32 and Zephyr

**Goal:** Program and debug an nRF5x or an ESP32 board as easily as an STM32, with or without Zephyr.

18 of 19 functions done, 1 in preview.

### Work to do

1. Debug an ESP32 with an ESP-Prog, and an ESP32-S2 and S3 on a real board.
2. Keep the radio alive at a breakpoint with an nRF54L, which needs another J-Link than the one on its board.
3. Test the other families: nRF53, nRF91, and the H and P families of the ESP32.

### Functions

- [x] Nordic nRF5x: identify and program
- [x] Nordic nRF5x: full debugging
- [x] Nordic nRF5x: unlock a protected chip
- [x] Nordic nRF5x: program a SoftDevice or a bootloader together with the program
- [x] Nordic nRF5x: keep the radio alive at a breakpoint
- [x] Zephyr: open, build and program projects
- [x] Zephyr: choose the board from a list
- [x] Zephyr: find, explain and change the options of Kconfig
- [x] Zephyr: devices, pins and settings of the devicetree
- [x] Zephyr: connect parts to I2C and SPI and choose pins in the devicetree
- [x] Zephyr: threads with their stacks and state
- [x] ESP32: program through USB or a serial port
- [x] ESP32: open and build ESP-IDF projects
- [x] ESP32: serial monitor that explains a crash with source lines
- [x] ESP32: find, explain and change the options of ESP-IDF
- [x] Serial port of any board: read and write text
- [x] Change the port, the speed and the format while the serial port is open
- [x] ESP32-C, H and P: debugging
- [ ] ESP32, S2 and S3: debugging *(preview)*

## 8. Trace and timing

**Goal:** See what the firmware did over time, not only where it is now.

9 of 10 functions done, 0 in preview.

### Work to do

1. Repeat the timing on more boards. An nRF54L was not tried.

### Functions

- [x] Stack use by call path, without running
- [x] SWO: messages, interrupts and program counter
- [x] Record each access to a variable
- [x] One timeline for interrupts, tasks, variables and messages
- [x] Where the time goes, by function and interrupt
- [x] FreeRTOS: tasks with their stacks and state
- [x] Heap of FreeRTOS and newlib: blocks, their owners, free pieces and damage
- [x] Queues, semaphores, mutexes and timers of FreeRTOS and Zephyr
- [x] ThreadX: threads, queues, semaphores and timers
- [ ] Code coverage of tests, in the emulator and on a chip

## 9. More hardware

**Goal:** More chips, probes and existing projects.

4 of 9 functions done, 2 in preview.

### Work to do

1. Several cores in one session if each has a program of its own, such as those of the nRF5340 and the STM32H7.
2. Debug an RP2350, and support the Debug Probe of Raspberry Pi.
3. RISC-V chips besides those of Espressif.

### Functions

- [x] Raspberry Pi Pico: build, program and debug the RP2040
- [ ] Raspberry Pi Pico 2: build, program and debug the RP2350 *(preview)*
- [ ] Share an ST-LINK with other ST programs *(preview)*
- [x] Both cores of an RP2040 in one session
- [ ] RISC-V chips besides those of Espressif
- [x] Create and open projects of STM32CubeMX2
- [x] Import STM32CubeIDE, Keil and IAR projects
- [ ] Power measurement
- [ ] Instruction trace: every step of a program that runs

## 10. Automatic updates

**Goal:** Keep the IDE, command line and engine on the same version without interrupting work.

7 of 7 functions done, 0 in preview.

### Work to do

1. Try updates from one release to the next on Linux with an Intel or AMD processor.
2. Offer previews by choice.

### Functions

- [x] Tell about a newer version once a day or on request, with a switch in the settings
- [x] Download a newer version in the background and check its signature, on macOS
- [x] Replace the window, the command line and the engine together at a restart, and bring the previous version back if the new one does not start, on macOS
- [x] Installer for Windows, without an administrator
- [x] Package for Debian and Ubuntu, with the rules for debug probes
- [x] Package for Debian and Ubuntu on Arm processors
- [x] The same on Windows, and on Debian and Ubuntu with the password of the user

## 11. Targets and project settings

**Goal:** Choose any chip or board by its manufacturer, and find everything about a project in one place.

9 of 9 functions done, 0 in preview.

### Work to do

1. Build and run new Zephyr projects for boards of more manufacturers than Nordic.

### Functions

- [x] Settings of the IDE and of the project in separate windows
- [x] Everything about the project in one window: target, probe, memory, build, options, devices and analysis
- [x] All boards of Zephyr, the nRF Connect SDK, ST and the Pico SDK before an SDK is installed
- [x] Choose between the nRF Connect SDK and Zephyr for a new project, and which version
- [x] Chips and boards grouped by manufacturer and family, in a new project and in the project settings
- [x] Choose any target that J-Link, ST-LINK or an installed SDK knows, and see what works with it
- [x] Divide flash and RAM without calculating: space for a bootloader or for settings, sizes, heap and stack
- [x] New Zephyr project for any Nordic board of Zephyr
- [x] New Zephyr projects for the boards of other manufacturers

## 12. Zephyr without a second IDE

**Goal:** Do everything that a Zephyr project needs in Blinkwright: first for Nordic, then for each chip that Zephyr knows.

15 of 15 functions done, 0 in preview.

### Work to do

1. Write the image for a core with a debug port of its own, such as the network core of an nRF5340.
2. Try updates over Bluetooth with a paired device on macOS and Linux.
3. Try each function with a board of another manufacturer, and an own board on a real chip.

### Functions

- [x] Zephyr: look at the files of the board, the final devicetree and all options
- [x] Zephyr: a board of your own in the project, from a chip or from another board
- [x] Zephyr: colours, completion, explanations and errors in devicetree files
- [x] Zephyr: completion, explanations and errors in prj.conf
- [x] Zephyr: divide the flash in partitions, with MCUboot and settings
- [x] Zephyr: several builds side by side, with their own board, overlays and options
- [x] Zephyr: programs for several cores and with MCUboot through sysbuild, and signed images
- [x] Zephyr: explain errors of the devicetree and of Kconfig, and lead to the place
- [x] Install and choose versions of the nRF Connect SDK for each project
- [x] Find the modules of Zephyr that a project needs, and install a missing one with a button
- [x] Start a project from a sample of Zephyr or of the nRF Connect SDK
- [x] Zephyr: update a device over its serial port with MCUmgr, without a probe
- [x] Zephyr: update a device over Bluetooth
- [x] Zephyr: write tests and run them with Twister on an emulated board
- [x] Zephyr: run tests with Twister on a real board

## 13. Open any project

**Goal:** Open a folder made with another tool, see what it needs, get that with one button, and build. For STM32, Nordic, Raspberry Pi Pico and ESP32.

6 of 8 functions done, 0 in preview.

### Work to do

1. Build projects of Keil and IAR with their own program if it is installed. With the Arm GNU compiler, compiled libraries, assembly, unusual linker files and the part of FreeRTOS for GCC are still missing.
2. Install a whole SDK and several tools from an opened project on Linux too.
3. Walk through each page as a beginner and as a professional, or better with people of both kinds.

### Functions

- [x] Recognise a project of another tool, and list what it needs and what is missing
- [x] Install everything that an opened project needs with one button
- [x] One page for all packages and SDKs: install, see their size, keep several versions, remove
- [x] Build projects of Keil and IAR with the Arm GNU compiler
- [ ] Build projects of Keil and IAR with their own compiler, for those who have a licence
- [x] Open projects with a makefile, such as those of STM32CubeMX, without a build command
- [x] A list of real projects from GitHub that are opened and built as a test
- [ ] One clear next step for beginners, and all details one click away for professionals
