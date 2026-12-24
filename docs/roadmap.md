<!-- Written by `cargo xtask features` from features.toml. Do not edit. -->

# Roadmap

The steps are in the order of work and have no dates. All functions by area are in [features](features.md).

## 1. Editor

**Goal:** Write and navigate firmware without needing another editor.

32 of 33 functions done, 1 in preview.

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
- [x] Move tabs, and close several at once from their menu
- [x] Remember open tabs and breakpoints
- [x] Recover unsaved text after a crash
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
- [x] Fold functions and blocks

## 2. Run control

**Goal:** Click beside a line in the window, and a real board stops there.

16 of 17 functions done, 1 in preview.

### Work to do

1. Run the tests of the emulated chip on real boards with J-Link and ST-LINK/V2.

### Functions

- [x] Find connected probes
- [x] Identify an STM32 without reset or halt
- [x] J-Link: full control
- [ ] ST-LINK/V2, V2-1, V3: full control *(preview)*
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

1. Search, fill, compare and save memory.
2. Disassembly, the use of the stack, and memory shown as variables.
3. Offer each function in the command line at the same time as in the window.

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

31 of 37 functions done, 4 in preview.

### Work to do

1. Download toolchains with a fixed version and checksum.
2. Program flash through SEGGER's library and ST's programming API.
3. Templates for chips and boards, and import of STM32CubeMX projects.

### Functions

- [ ] Built-in terminal *(preview)*
- [x] Colours for assembly and linker scripts
- [x] Build with CMake and Ninja, errors linked to the source
- [x] Cancel a build and prevent automatic programming
- [x] Download the Arm GNU compiler, CMake and Ninja, with a fixed version
- [ ] Download the LLVM compiler for Arm *(preview)*
- [x] Program, verify and erase flash
- [x] Write external flash of the emulated STM32F405 and F407
- [x] Write external flash of an STM32, with ST's loaders
- [x] Read the option bytes and protection of an STM32
- [x] Change option bytes and protection of the emulated STM32F405 and F407
- [ ] Change option bytes and protection of real chips
- [ ] Install everything that the chosen board needs with one button *(preview)*
- [x] Install missing build tools for a starter and recheck its SDK
- [ ] Linux: install the rights for debug probes and the ESP32 emulator with a button *(preview)*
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
- [x] Show the version of each tool, and choose the compiler and clangd
- [x] Show file type icons in the workspace and tabs
- [x] Browse binary files by offset, hex bytes and ASCII
- [x] Inspect Intel HEX addresses, gaps, records and checksums
- [x] Switch between Markdown source and rendered preview
- [x] Open CubeMX and other project formats as text or in a registered tool
- [x] Run external static analysis with MISRA C and other safety rule profiles
- [x] New project from a chip or a board
- [x] STM32 HAL blink starters with pinned CubeF0 and CubeF4 packages
- [ ] STM32 HAL projects for all families, without STM32CubeMX
- [x] Open STM32CubeMX projects that use CMake
- [x] Flash and RAM use by region, file and symbol

## 5. Version control

**Goal:** See, commit and exchange changes with Git without leaving the window, and without ever losing work.

18 of 18 functions done, 0 in preview.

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

4 of 4 functions done, 0 in preview.

### Work to do

1. Try the MCP server with several assistants, and let the window start it.
2. Examples for automated tests on real hardware.

### Functions

- [x] MCP server for AI assistants
- [x] Permission levels: observe, control, modify, destroy
- [x] Show which client halted or changed something
- [x] Automated tests on real boards, with exit codes

## 7. Nordic, ESP32 and Zephyr

**Goal:** Program and debug an nRF5x or an ESP32 board as easily as an STM32, with or without Zephyr.

14 of 18 functions done, 2 in preview.

### Work to do

1. nRF5x first: its Arm cores use the drivers that exist already.
2. Open, build and debug Zephyr projects through Zephyr's own tool `west`.
3. Program ESP32 chips through Espressif's own tools, then debug them.

### Functions

- [x] Nordic nRF5x: identify and program
- [x] Nordic nRF5x: full debugging
- [ ] Nordic nRF5x: unlock a protected chip
- [x] Nordic nRF5x: program a SoftDevice or a bootloader together with the program
- [ ] Nordic nRF5x: keep the radio alive at a breakpoint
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
- [ ] ESP32-C, H and P: debugging *(preview)*
- [ ] ESP32, S2 and S3: debugging *(preview)*

## 8. Trace and timing

**Goal:** See what the firmware did over time, not only where it is now.

9 of 9 functions done, 0 in preview.

### Work to do

1. Receive SWO from both probes and write our own decoder.
2. Put interrupts, tasks, variables and messages on one time axis.
3. Read tasks, stacks and objects of an RTOS.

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

## 9. More hardware

**Goal:** More chips, probes and existing projects.

0 of 8 functions done, 3 in preview.

### Work to do

1. A second core architecture, to prove that the structure holds.
2. Import projects from STM32CubeIDE, Keil and IAR.

### Functions

- [ ] Raspberry Pi Pico: build, program and debug the RP2040 and RP2350 *(preview)*
- [ ] Share an ST-LINK with other ST programs
- [ ] Several cores in one session
- [ ] RISC-V
- [ ] Create and open projects of STM32CubeMX2 *(preview)*
- [ ] Import STM32CubeIDE, Keil and IAR projects *(preview)*
- [ ] Power measurement
- [ ] Instruction trace and code coverage

## 10. Automatic updates

**Goal:** Keep the IDE, command line and engine on the same version without interrupting work.

0 of 3 functions done, 0 in preview.

### Work to do

1. Build packages with GitHub Actions on version tags. Publish immutable GitHub Releases and signed metadata with the version, platform, architecture, URL, size and SHA-256 digest of each package.
2. Check at startup and every 24 hours. Offer a manual check and a switch to disable automatic checks. Use Stable by default and offer Preview by choice.
3. Show release notes and download in the background. Use The Update Framework (TUF) to verify signatures, expiry, version and package integrity before installation.
4. Allow postponement. Install on restart only after all clients and engines are idle. Never interrupt a build, flash operation or debug session.
5. Test upgrades on each supported system, including interrupted downloads, invalid signatures and failed starts. Restore the previous installation as a unit if the new version fails.

### Functions

- [ ] Check GitHub Releases for Stable or Preview updates, automatically or on request
- [ ] Show release notes, download in the background and verify the signed update
- [ ] Update the IDE, command line and engine together at a safe restart and recover the previous version on failure

## 11. Targets and project settings

**Goal:** Choose any chip or board by its manufacturer, and find everything about a project in one place.

6 of 7 functions done, 1 in preview.

### Work to do

1. Nordic with Zephyr first: a new project offers every Nordic board and chip of the installed Zephyr, not only the nRF52, and works like the one for STM32. Then the same for other manufacturers.
2. Make one catalog of targets for a new project, the project settings, the command line and MCP. It joins the chips of J-Link, ST-LINK, CubeMX, Zephyr, ESP-IDF and the Pico SDK, without doubles, and groups them by manufacturer and family.
3. Let the user choose every target of the catalog. Show for each what is possible: create a project, build, write and debug, with which probe, and whether it was tested on a real board. If something is missing, say what to install or connect.
4. Separate the settings of the IDE from those of the project, each with its own window and its own entry in the menu.
5. Bring what belongs to the project into its window: target, probe, memory and linker, build, options of Kconfig, devices and pins, and code analysis. The other places only lead there.

### Functions

- [x] Settings of the IDE and of the project in separate windows
- [x] Everything about the project in one window: target, probe, memory, build, options, devices and analysis
- [x] Chips and boards grouped by manufacturer and family, in a new project and in the project settings
- [x] Choose any target that J-Link, ST-LINK or an installed SDK knows, and see what works with it
- [x] Divide flash and RAM without calculating: space for a bootloader or for settings, sizes, heap and stack
- [x] New Zephyr project for any Nordic board of the installed Zephyr
- [ ] New Zephyr projects for the boards of other manufacturers *(preview)*

## 12. Zephyr without a second IDE

**Goal:** Do everything that a Zephyr project needs in Blinkwright: first for Nordic, then for each chip that Zephyr knows.

8 of 13 functions done, 0 in preview.

### Work to do

1. Boards of your own first. Copy a board that exists or begin with a chip, then choose name, pins, clocks, memory and partitions. The board lies in the project, so Git keeps it and nobody edits the files of Zephyr.
2. Help while typing in devicetree and `prj.conf`: names, values and explanations from the bindings and Kconfig of the installed Zephyr, and mistakes before the build.
3. Draw the partitions of the flash like the memory of an STM32, with MCUboot, its two slots and the settings.
4. Keep several builds side by side: other boards, debug and release, with their own overlays and options. Then images for several cores through sysbuild.
5. Tell in plain words why a build failed: a missing node in the devicetree, an option without its dependency, or a board that is not known.
6. Install the nRF Connect SDK in the version that a project needs, and start projects from the samples of the installed SDK.
7. Update over a serial port or Bluetooth through MCUmgr, and run the tests of a project with Twister, emulated and on the board.
8. Try each function with a board of another manufacturer before it is called done.

### Functions

- [x] Zephyr: look at the files of the board, the final devicetree and all options
- [x] Zephyr: a board of your own in the project, from a chip or from another board
- [x] Zephyr: colours, completion, explanations and errors in devicetree files
- [x] Zephyr: completion, explanations and errors in prj.conf
- [ ] Zephyr: divide the flash in partitions, with MCUboot and settings
- [ ] Zephyr: several builds side by side, with their own board, overlays and options
- [ ] Zephyr: programs for several cores and with MCUboot through sysbuild, and signed images
- [x] Zephyr: explain errors of the devicetree and of Kconfig, and lead to the place
- [x] Install and choose versions of the nRF Connect SDK for each project
- [x] Find the modules of Zephyr that a project needs, and install a missing one with a button
- [x] Start a project from a sample of Zephyr or of the nRF Connect SDK
- [ ] Zephyr: update a program over a serial port or Bluetooth with MCUmgr
- [ ] Zephyr: run tests with Twister, emulated and on a board

## 13. Open any project

**Goal:** Open a folder made with another tool, see what it needs, get that with one button, and build. For STM32, Nordic, Raspberry Pi Pico and ESP32.

3 of 8 functions done, 2 in preview.

### Work to do

1. Recognise each project by its files: which tool made it, which chip or board, which SDK in which version, which compiler and which packages. Show it in one list with what is there and what is missing.
2. Install the missing parts from that list, with their size and licence, and never ask the user to open a terminal. Several versions of an SDK can stay side by side, and each project remembers its own.
3. One place for all packages and SDKs, with what is installed, what it is for, how much space it takes, and a way to remove it.
4. Build projects of Keil and IAR: with their own program if it is installed, or with the Arm GNU compiler, which begins to work. Still missing: compiled libraries, assembly, linker files with more than the usual regions, and the part of FreeRTOS for GCC.
5. Design each page for two people. A beginner sees one clear next step and a safe choice. A professional sees versions, paths and commands behind one click, and can change them.
6. Test with real projects from GitHub, a fixed commit of each: STM32CubeMX with CMake and with a makefile, STM32CubeIDE, Keil, IAR, nRF Connect SDK, Zephyr, Pico SDK and ESP-IDF. Write down for each what worked without help.

### Functions

- [x] Recognise a project of another tool, and list what it needs and what is missing
- [ ] Install everything that an opened project needs with one button *(preview)*
- [x] One page for all packages and SDKs: install, see their size, keep several versions, remove
- [ ] Build projects of Keil and IAR with the Arm GNU compiler *(preview)*
- [ ] Build projects of Keil and IAR with their own compiler, for those who have a licence
- [x] Open projects with a makefile, such as those of STM32CubeMX, without a build command
- [ ] A list of real projects from GitHub that are opened and built as a test
- [ ] One clear next step for beginners, and all details one click away for professionals
