# Decisions

Each entry says when it was decided, or that it is still **Open**.

## 1. Name

**Decided, 18 December 2026: Blinkwright**. *Blink* is the LED program everyone writes first. A *wright* is a craftsman who builds, as in *shipwright*.

**28 December 2026.** Use Blinkwright as the full name so it matches the app and command line. IDE describes the product. The [trademark policy](../TRADEMARK.md) explains how to identify official releases and independent forks.

## 2. Licence

**Decided, 22 December 2026: MIT OR Apache-2.0**, at the choice of the user. All dependencies had a licence that fits, by what their packages declare.

| Option | Effect |
| --- | --- |
| **MIT OR Apache-2.0** (chosen) | Same as probe-rs and most Rust libraries. Simple for contributors and chip vendors. Anyone may make a closed version |
| GPL-3.0 | Distributed modified versions must stay open. Some companies avoid it |

## 3. Probe access

**Decided, 18 December 2026.** Use official vendor software where possible and as few external projects as possible. probe-rs is not used.

| Job | J-Link | ST-LINK/V2, V2-1 and V3 | ESP32 chips |
| --- | --- | --- | --- |
| Run control, registers, live memory | SEGGER library | Our own USB driver | Espressif's OpenOCD |
| SWO | SEGGER library | Our own USB driver | The chips have none |
| Flash, erase, protection | SEGGER library | ST's STM32CubeProgrammer | Espressif's OpenOCD |
| Option bytes, see [decision 44](#44-option-bytes-only-by-sts-program) | ST's STM32CubeProgrammer | ST's STM32CubeProgrammer | The chips have none |

ST's official programming API has no halt, step, breakpoint, register or SWO function, so it cannot drive a debugger alone. See [research](research.md#official-st-link-software). Our driver for the ST-LINK is therefore the exception and not the example: no other probe gets one while its manufacturer offers a way to debug.

Espressif offers its debugger as [OpenOCD](https://github.com/espressif/openocd-esp32), which comes with ESP-IDF. It knows the USB debugger inside the newer chips, ESP-Prog and J-Link, both kinds of cores, and how each chip writes its flash. A driver of our own would have to do all that again. The price is a program between us and the chip, whose errors are ours to find but [not to go around](#57-no-code-around-the-errors-of-others), and one version of it with each ESP-IDF.

Vendor libraries are loaded from the user's installation, never bundled. Only the matching `probe-*` crate depends on them.

Our driver shares an ST-LINK with ST's programs through ST's `stlink-server`. Its messages are not documented, so they are the ones that OpenOCD uses. Without the setting, the driver takes the USB device alone, because nothing else has to be installed for that. While another program is connected, Blinkwright keeps the speed and the breakpoints of that program, and does not let ST's program write: a write failed while another program read the memory all the time, and left the flash half erased.

## 4. GUI toolkit

**Decided, 18 December 2026: GPUI with GPUI Kit.** GPUI was made for the Zed code editor, the closest case to ours. The kit has a code editor, dockable panels, large tables and charts.

A working prototype in `apps/gui` confirmed the choice on macOS, see [architecture](architecture.md#10-performance-targets) for the measurements.

- **Accepted risk:** GPUI is pre-1.0, so updates can break our code. Versions are pinned exactly, and the GUI holds no debug logic, so it can be replaced.
- **Since then** it was also used on Windows 11, in a virtual machine with Ubuntu and on a Raspberry Pi 4. A computer with Linux and an Intel or AMD processor is still to be tried.

egui was rejected because it has no complete code editor. Slint was rejected because we would have to build the code editor ourselves.

## 5. First hardware

**Decided.** STM32, with J-Link and ST-LINK/V2. First tested on a NUCLEO-F446RE and a NUCLEO-F401RE, see [hardware](hardware.md). The driver for the V3 was tested later, with the probe on a NUCLEO-C5A3ZG.

ST-LINK/V1 is not supported. The stlink project lists it as obsolete since 2019.

## 6. First firmware language

**Decided, 26 December 2026: C and C++ first.** Rust firmware can be added later, as its debug information uses the same format.

## 7. Intel Macs

**Decided, 26 December 2026: Apple Silicon only.** Arm's guide for its GNU toolchain lists no Intel Mac build, and Arm's LLVM toolchain has deprecated them.

## 8. Default compiler

**Decided, 26 December 2026: Arm GNU Toolchain**, with Arm Toolchain for Embedded (LLVM) as the second option. Starters use GCC, and LLVM is downloaded only when asked for, see [commands.md](commands.md#building-with-llvm).

## 9. Code intelligence

**Decided, 18 December 2026: clangd**, the language server of the LLVM project. It understands C and C++ like a compiler and asks the Arm compiler for its headers. Blinkwright uses the copy installed on the computer, or the one selected in the settings. Our own client speaks to it, without another external crate than the protocol types.

It is the same program on all systems. If it is missing, Blinkwright downloads the official package of the clangd project for any Mac, or for Windows and Linux on x86-64, and checks it against a checksum stored in the code. The project has none for Linux on Arm, so there the system installs it with `apt`, see [decision 52](#52-linux-on-arm).

## 10. Feature list

**Decided, 18 December 2026.** `features.toml` is the only place where functions and their state are written. The public pages are generated from it, and a test fails when they are out of date. A function counts as done only with a test or a picture that shows it.

## 11. Version control

**Decided, 22 December 2026.** Use the `git` program of the user behind a crate of our own. Run no program that a repository names before the user trusts it. The reasons, the trials and the order of work are in [git.md](git.md).

## 12. Heap of new projects

**Decided, 21 December 2026.** New STM32 projects tell the C library where the heap starts, so that printf and malloc link. It costs nothing in a program that does not use them. The heap has no limit: `_sbrk` of the toolchain does not know the stack.

## 13. Built-in terminal

**Decided, 22 December 2026.** `crates/terminal` uses `alacritty_terminal`, the library behind the Alacritty terminal. It reads what programs write and starts the shell on macOS, Linux and Windows (Apache-2.0). An interpreter of our own would take long to become as complete. The window draws the characters itself, and only this crate knows the library.

- The shell belongs to the window, not to the engine. An assistant cannot reach it over MCP.
- Programs in the terminal cannot read or change the clipboard. Text that is pasted cannot end its own mark, so a shell that supports the mark does not run it at once.
- While the terminal has the cursor, Ctrl with a letter goes to the shell, also on Windows and Linux.
- In the debug view, the text that the program sends is called *Program output*, so that *Terminal* always means the shell.

## 14. STM32CubeProgrammer comes from ST, with one click

**Decided, 22 December 2026.**

ST offers its tools as packages for its `cube` command, at `https://developer.st.com/bundles`, without a login. Blinkwright downloads this package itself instead of running ST's install script, which also changes the shell profile of the user. The version and its SHA-256 are fixed in `crates/tools/src/install.rs`, as for the other tools, and the program stays in the folder of Blinkwright.

Blinkwright does not distribute the package. The user sees the whole licence and accepts it before the download. Without that, `tools::install` refuses, and MCP never passes on an acceptance. If ST changes the licence or removes the version, update the package and the name of the licence together.

A program that was installed with ST's own installer or with `cube` is found and used first. For Linux on Arm there is only that way, see [decision 52](#52-linux-on-arm).

## 15. The STM32Cube packages are put together from ST's repositories

**Decided, 22 December 2026.**

ST's package for the F4 has 1.7 GB, nearly all of it examples, and ST offers no download of it at a fixed address without a login that we know of. Its release on GitHub names the exact commits of the HAL and of the headers of the chips. Blinkwright downloads these, the CMSIS headers, the licence and `package.xml`, each with a fixed SHA-256, in `crates/tools/src/cube.rs` and `cube/packages.rs`, for 22 families. `sources.rs` beside it puts such packages together. The CMSIS headers come from ST's repository `cmsis-core`, at the version whose folder `Include` has the same Git hash as in the release.

The result goes into the folder of Blinkwright and not into `STM32Cube/Repository`, because STM32CubeMX would take it for a complete package. All parts are under BSD-3-Clause or Apache-2.0, so nothing has to be accepted. The checksums are those of archives that GitHub makes. If GitHub ever packs them differently, the installation refuses them, and the checksums must be renewed.

A project can also have [another version](commands.md#the-version-of-sts-drivers). For those there is no checksum in Blinkwright, so they come file by file from the tag in ST's own repository, over a connection that GitHub signs. Two releases of ST name a wrong version in their `package.xml`, the F4 1.25.1 and the H5 1.0.1, and `cube/versions.rs` corrects it.

- **Never by itself, only a hint in the project settings.** A new HAL can change how a product behaves, so the user decides, and can go back.
- **The project keeps its own copy.** So it builds the same in some years, and Git shows what a change of the version brought.

## 16. The Pico SDK without BTstack

**Decided, 22 December 2026.**

The Pico SDK is put together in the same way, from Raspberry Pi's release and the submodules that it names, in `crates/tools/src/pico.rs`. BTstack is left out: it has 71 of 90 MB, only Bluetooth needs it, and its licence has terms of its own. Who needs it clones the SDK, which is then found first.

`picotool` and `pioasm` are a package of their own, with the programs that Raspberry Pi builds for its extension for VS Code. The SDK would compile them, but Windows has no compiler for that, and Visual Studio's has several GB. They are not part of the folder of the SDK, so that they also serve an SDK of the user.

## 17. Where QEMU comes from

**Decided, 22 December 2026. Changed on 30 December 2026:** the reason for the oldest version, and the clock.

**The user installs it.** The emulator needs QEMU. The QEMU project itself publishes only its source, and refers to Homebrew and MacPorts on macOS and to MSYS2 or Stefan Weil's installers on Windows.

The packages of the xPack project need no installer. Both newest ones, 9.2.4 and 8.2.6, were tried on an Apple Silicon Mac against the tests of the emulated chip, which all pass with QEMU 11.2 from Homebrew:

- The first data breakpoint that is hit stops QEMU for good. It does not even answer a request to halt. This is an error of QEMU only on Macs with Apple Silicon (work item 3444). It is corrected in 10.0.12, 11.0.3 and 11.1, but not in 10.2.2 and 11.0.0.
- What the debugger writes to a peripheral is lost, although QEMU says that it was written. This is so on all systems.

Together, 25 of 30 tests of a session failed with 9.2.4. With 8.2.6 only the data breakpoints were tried.

An emulator that hangs is worse than one that must be installed, so `blinkwright install` does not offer it. Versions before 10 are refused, because they lose what the debugger writes. Look again when xPack has QEMU 11 or later: run `cargo test -p engine --test session` with it first in `PATH`. The host tools of the Zephyr SDK were not tried.

**The clock of an emulated Arm chip follows its program.** Without an option, QEMU takes the time from the computer, so it goes on while the program stands between two steps. On a slow computer the next interrupt was then always waiting, and a step never left it. `-icount shift=auto,sleep=on` is the option of QEMU for this. In ten steps, SysTick went on by 40000 to 50000 ticks without it, and by less than 1000 with it. Espressif's QEMU for the ESP32 does not get the option, because nobody tried it there.

## 18. MISRA C comes from Cppcheck

**Decided, 23 December 2026.**

A checker of our own would take years to become as good. Cppcheck is free, reads the calls of the compiler, and its addon knows most rules. The user installs it.

- **Off until the project wants it.** Most users do not need MISRA C, and 156 rules at once hide the few findings that matter. So nothing shows it before it is switched on, and it begins with a small profile.
- **The newest edition is the default.** Cppcheck 2.23 can report by the editions of 2012, 2023 and 2025. The numbers of checked rules were counted in its source. Count again when Cppcheck changes: the rules of its addon, those in `idMappingMisraC`, and the lists of the editions.
- **Two checks are our own.** 8.18 and 8.19 need only the structure of a file, so they are in `crates/client/src/analysis/later.rs`. 11.11 and 19.3, also new in 2025, need the types and the flow of the data. They are not checked, and the list does not show them.
- **The descriptions are our own.** MISRA sells the texts of the rules and allows no copies.
- **GitHub's CodeQL queries** for coding standards are free, but the program that runs them is generally not for private code. This was not looked at in detail.

## 19. Zephyr and ESP-IDF are installed by their own programs

**Decided, 23 December 2026. Changed on 30 December 2026:** the compiler of Zephyr is downloaded directly.

Both consist of hundreds of parts that change with each version, and only `west` and `idf_tools.py` know them. So `crates/tools/src/platforms.rs` runs these in place of a list of our own. The versions of both are fixed. The package of ESP-IDF also has a fixed SHA-256, and `idf_tools.py` checks its tools. The Python packages come from PyPI in the version that fits on that day.

- **In the last place at once.** A Python environment has absolute paths and cannot be moved. A file that is written last marks a complete installation, and one that was cut off is removed by the next.
- **Versions of the nRF Connect SDK side by side.** A project is made for one version, and a newer one often needs changes in it. So each project remembers its version, and the user decides about each download of 3 GB. Before 2.8.0, the SDK was not tried.
- **Zephyr with few modules.** All of them would be several GB. The drivers of ST alone took longer than all the rest.
- **ESP-IDF for all chips.** Only one chip would save about 240 MB, and the next project would need another installation.
- **The compiler of Zephyr comes directly from its release**, without `west sdk install`. That command takes any SDK of the same version that it finds on the computer, tells every CMake of the user about its own, and needs `wget` before version 1.0. Each of these needed code around it. Two files of the release are enough: the SDK itself and its compiler for Arm. The list of SHA-256 sums beside them is what `west` checks too. The version is the one that `SDK_VERSION` of this Zephyr names.
- **Only the Python packages for builds.** `west packages` also installs those that check changes of Zephyr itself. One of them, `tree-sitter-cmake`, has to be compiled on Linux, which failed on Ubuntu.

## 20. CubeMX creates projects with a file for pins and clocks

**Decided, 23 December 2026.**

Blinkwright does not copy the pages of CubeMX for pins and clocks. Who wants them lets ST's own programs create the project, and Blinkwright only drives them. For a project without them, see [decision 32](#32-hal-projects-come-from-a-table).

- **STM32CubeMX** gets a script. First it writes only the `.ioc` file, which names the package that it needs, because generating without that package waits for ever. Only the exact version counts: CubeMX 6.19 ignored an older one.
- **It starts only once.** Its start and reading the chip take most of the time. With `-i` it takes one command after the other, so Blinkwright looks for the package while it stays open. Before `project generate`, it reads the `.ioc` file again: without that, it answered `OK` and wrote no code if the folder had a space in its path. If the code is still missing, Blinkwright starts it a second time, as before. Without the package, `project generate` begins to download it, so the command is not sent then. This was tried with 6.19 on macOS, Windows and Linux.
- **It never ends for some chips.** Tried without its window: H503, H563, U385, U575, WBA55, L552, WL55, H743, H745, N657, F746 and F723 waited for ever. G071, F411, WB55, WB05, WL33, C031 and L152 worked. So chips with a Cortex-M7, M33, M55 or two cores are refused before.
- **Only one at a time.** Two that start together disturb each other in their folder of settings, and one waits for ever.
- **STM32CubeMX2** is used through ST's command `cube mx`, with packages that are installed, so nothing is downloaded. It starts a program that stays in the background. Blinkwright ends it, but only if none ran before, because it may belong to the window of the user.
- **Its boards** are those of the installed packages, created with `create-from-board`. The project for a NUCLEO-C5A3ZG has the clock of the board and its parts in the `.ioc2` file, but no code for its lights and buttons. So Blinkwright does not promise it.
- **Its command line never replaces an existing file**, also not with `--diff overwrite` (1.2.0). So a copy is exported into an empty folder. A file of the user's project is replaced only if it still has the checksum that CubeMX2 wrote down for it.

## 21. Projects of Keil and IAR get another compiler

**Decided, 23 December 2026.**

Their compilers cost money and run only on some systems. So the import converts a project for the Arm GNU compiler.

- **The table of interrupts comes from the startup file of the project**, and the memory from its settings or its linker file. So no package of the manufacturer is needed, and a changed table stays changed.
- **Nothing of the project is changed.** Words that GCC does not know, such as `__weak` or `__irq`, are explained to it in a header of our own.
- **No guess.** A compiled library, assembly or a structure with `__packed` in front is named in the import. A wrong guess would build, and fail on the board.
- **Only debugging stays possible**, for those who must keep the same compiler, such as for a certified product. Building with the compiler of Keil or IAR from here is planned.

## 22. No PlatformIO

**Decided, 23 December 2026.**

PlatformIO is a framework of its own, with its own compilers, packages and boards. It is not supported: Blinkwright works with the software of the manufacturers. A folder with only a `platformio.ini` has no build command here. If it is also a project of ESP-IDF, it is opened as one.

## 23. Makefiles are built as they are

**Decided, 23 December 2026.**

- **`make` stays the build**, because many makefiles do more than compile. An import would lose that.
- **Paths of another computer are replaced in the command**, such as `make GCC_PATH=`, and only if the compiler is not there. The makefile is not changed, and the command is visible in the output.
- **What `make -n` prints tells how each file is compiled.** After a build, it is asked once more with `-n -B`, which compiles nothing. This needs no other program such as Bear. It is done only if the command is a single call of make.
- **Only the makefile of STM32CubeMX can be imported for CMake**, because it lists its files by name. This helps on Windows, which has no make, while Blinkwright installs CMake and Ninja itself.

## 24. Short folders for the tools on Windows

**Decided, 23 December 2026.**

Most programs for Windows take no path with 260 letters or more. An administrator can allow long paths, with `LongPathsEnabled` in the registry. We tried it with project folders of 163, 199 and 234 letters:

| Projects | Without | With long paths allowed |
| --- | --- | --- |
| STM32, Arm GNU compiler 16.2 | Fails from 163 letters on | Built, all three |
| ESP-IDF 6.1 for the ESP32-C6, 163 letters | Fails | Built |
| Zephyr 4.5, 163 letters | Not tried | Fails: `ar` of the Zephyr SDK 1.0.1 finds no file |

A project folder of 269 letters fails in both cases, because Windows starts no program in it. The file of LLVM's `clang` does not declare that it takes long paths, and was not tried. So the setting helps some projects, but our own folders stay short, also for computers where nobody may change it. A [button](commands.md#deep-folders-on-windows) switches it on, but only where it helps, and only after Windows has asked for an administrator.

- **Tools are in `.blinkwright` in the folder of the user**, like those of Rust or Espressif. In `AppData\Roaming` the packages of ESP-IDF cannot be unpacked. The settings stay in `AppData`. On Linux the tools are apart from the settings too, in `~/.local/share`, because many people copy or save `~/.config`. An older installation is not moved: Python and CMake write down where they are. On macOS they are in `~/.blinkwright`, because the nRF Connect SDK does not build in a folder with a space, as `Application Support` is one. There the old folder is moved, and a link takes its place.
- **The compilers of ESP-IDF are in `C:\bw-idf`.** GCC writes the way to its C++ headers with many detours. In our measurement 33 letters were left for this folder with an ESP32-C6, and names of the ESP32-P4 are 18 letters longer. No folder of a user is that short. Espressif's own installer uses `C:\Espressif`.
- **Only the user, administrators and the system can change this folder**, because normally everybody can change a new folder at the top of a drive. Removing ESP-IDF removes it too.

## 25. One row at the top of the window

**Decided, 23 December 2026.**

On Windows and Linux the menus are in the window. Beside the name of the project, the chip and the branch, they pushed *Edit* and *Debug* away from the middle. A second row would solve it, but takes height from the code on every screen.

- **Where there is room, from 1620 pixels on, all menus stand in the bar.** Below that, they are in one button with the braces and the name of the program, one level deeper. Without a project they always stand in the bar, because a beginner looks for them there.
- **The middle is the middle of the window**, not of the place that the buttons of the system leave. A test checks it at four widths.
- **The braces are cut out of the wordmark** as a vector, and take the colour of the theme. The menu bar at the top of a Mac belongs to the system and shows only text, so there the braces stand in the window.
- **On a Mac, the row begins after the three buttons of the system**, and at the edge in full screen, where they are hidden.

## 26. The system asks for the password on Linux

**Decided, 24 December 2026.**

Everything else is installed only for the user. Two things on Linux are not possible that way: the rules that let the user reach a probe, and SDL2 with the other libraries of the ESP32 emulator.

- **`pkexec` asks**, the program of the system for this. It shows the command, and Blinkwright never sees the password. `sudo` would need a terminal.
- **Only if the user names it**, with a button or `blinkwright install`. `install --board`, `needs --install` and an assistant over MCP leave it out and tell the command, so that no password window opens unexpectedly.
- **The text of the rules goes through the input of the command.** A file on the way could be changed by another program after the password was given.
- **Libraries before the emulator.** `idf_tools.py` starts each tool once, and deletes it if that fails.
- **Rules of other programs count too.** A project asks for the rules only if nothing on the computer allows its probe.
- **Only `apt` is known.** For other package managers the message names the libraries, because nothing else was tried.

## 27. The package for macOS

**Decided, 24 December 2026.**

`cargo xtask package` makes a disk image with the app, for Apple Silicon. Without a certificate it is only for the own computer.

| Variable | What it names |
| --- | --- |
| `BLINKWRIGHT_SIGN_IDENTITY` | The certificate *Developer ID Application* in the keychain, by its name or SHA-1 |
| `BLINKWRIGHT_NOTARY_PROFILE` | What `xcrun notarytool store-credentials` has kept in the keychain, so that Apple checks the image |
| `BLINKWRIGHT_NOTARY_KEYCHAIN` | The file of the keychain with this profile, if it is not the usual one |

- **The command line is in the app, in `Contents/Helpers`.** The window and the command line have the same name for macOS, which makes no difference between small and capital letters. The terminal of the window finds it there, see `command_line` in `crates/terminal`.
- **Libraries of other companies are allowed.** For Apple's check, a program must run with its *hardened runtime*, which loads only libraries of Apple and of whoever signed the program. The library for J-Link probes is signed by SEGGER, so `assets/macos/blinkwright.entitlements` permits others. Without it, no J-Link works. It is the only exception.
- **No library of a manufacturer is in the package.** The user installs them, as before.
- **`Licenses.txt` in the app has the texts of all that is compiled into it.** `xtask/src/licences.rs` writes it from what Cargo knows. If a package brings no text, it takes the usual one of the MIT or the Apache licence. For any other licence, no package is made.
- **No package for a Mac with an Intel processor**, because none was tried.

## 28. How Blinkwright updates itself

**Decided, 24 December 2026.**

- **The signature decides, not GitHub.** `update.json` of a release has the size and the checksum of each package, but whoever could replace the package could replace this file too. So the app inside must be signed with the certificate of Blinkwright, which Apple gives only to its owner. An older version is refused as well, because it could bring back a mistake that was corrected.
- **Not The Update Framework.** It needs several keys of its own that somebody has to keep and renew. One signature answers who made a package, and nobody but the workflow for releases needs the key.
- **One key of our own for Windows and Linux.** Their packages have no certificate, so `update.json` itself is signed, with Ed25519, and names the checksum of each package. The public half is in the programs. A certificate for Windows would only replace the warning at the first installation, not this key. If the key is lost, users have to install one version by hand, see [release.md](release.md#the-key-for-updates).
- **On Windows, the old programs move aside**, because Windows replaces none that runs, but lets it be renamed. The installer then runs without its window. If it fails, or the new version opens no window within a minute, the old programs come back. Only the list of installed programs then shows the newer number.
- **On Linux, `apt` installs the package**, and the system asks for the password each time. So only the user starts it, never the next start of the window. The package goes through the input of the command and is compared once more by the administrator's side, as in [decision 26](#26-the-system-asks-for-the-password-on-linux). The old version does not come back by itself, because that needs its package and the password again. A repository for `apt` would update it with the system, but somebody has to run it.
- **Not Sparkle**, the usual library for apps on a Mac. It works only there, brings a window of its own and knows nothing of engines that hold a chip.
- **A file of the release instead of the API of GitHub**, which allows only 60 questions an hour from one address. A company often has one address for everybody.
- **Asking is the default.** Another version of a tool in the middle of a project can be unwelcome.
- **On macOS, a helper exchanges the two apps in one step** after all windows are closed, so there always is a whole app. It opens the new one and waits for its window. If this does not come within a minute, it puts the old one back and does not offer this version again by itself.
- **A small window tells that the installation goes on**, on all systems. Without it, nothing was on the screen for up to half a minute, and people opened the old version again. That one could no longer reach the engine, and its own **Restart now** began a second installation. The window is a process of its own, so the installation does not depend on it. A start in the meantime shows the same window, and only one helper works at a time.
- **Engines are asked first, and end only if nobody needs them.** An assistant stays connected all day without doing anything, so its connection does not count. It has to start again after an update, and an error tells it.

## 29. The packages for Windows and Linux

**Decided, 24 December 2026.**

`cargo xtask package` makes the package of the system it runs on. The workflow *Release* makes all four, and installs, starts and removes those for Windows and Linux before a draft gets them.

- **Windows: an installer of Inno Setup for one user.** It needs no administrator, as nothing else that Blinkwright installs. It can put the command into `PATH` and takes it out again. MSI and MSIX suit companies that install on many computers, which nobody has asked for yet.
- **It waits until Blinkwright has ended.** Windows cannot replace a program that runs, and the debug engine stays for some seconds after the last window. Ending it by force could cut off a chip that is being written.
- **The runtime of C is in the programs.** Without `crt-static` in `.cargo/config.toml`, a Windows without Microsoft's redistributable package would not start them.
- **It has no signature yet**, so Windows warns before it starts. SignPath signs open source without a price, but only projects that already have a release. Blinkwright has one now, so it can ask.
- **Linux: a package for Debian and Ubuntu.** It brings the rules for debug probes, so nobody has to install them, and tells the system which libraries it needs. An AppImage could do neither. Flatpak closes a program off from compilers and probes.
- **Built on Ubuntu 24.04**, so it needs at least the C library of that version.
- **Windows only for processors of Intel and AMD with 64 bits**, because no other was tried. Linux also [for Arm](#52-linux-on-arm).
- **They install newer versions by themselves**, see [decision 28](#28-how-blinkwright-updates-itself).

## 30. What comes to `main` has passed on all systems

**Decided, 24 December 2026.**

The jobs `linux`, `linux-arm`, `windows` and `mac` of the workflow *Check* must pass before a commit comes to `main`. They run side by side. `linux` checks the format, clippy, the generated pages and all tests, also those with the emulated chip. The others run the tests for what only their system shows. So every commit of `main` can become a release, and an error is found before others build on it. The price is waiting: about as long as Windows needs, and longer if GitHub has no Mac free.

GitHub cancels a job that got no Mac after about 15 minutes, and has no setting to wait longer. The workflow *Wait for a Mac* in `macs.yml` then starts it again, for *Check* and for *Release*, for almost six hours. What has passed stays, but GitHub may ask again for the approval to sign: of two new attempts for 0.5.0, it did so for one. It repeats nothing that failed for another reason or that somebody has cancelled. macOS itself is not left to Linux: Apple's licence allows its SDK only on Apple's computers. A Mac of our own does not take jobs from GitHub, because anybody can send a pull request to a public repository, and its code would run there.

The check runs on Ubuntu 26.04, because QEMU of 24.04 is too old. The [package](#29-the-packages-for-windows-and-linux) is still built on 24.04, or it would not start there.

A change needs no pull request. Push it to a branch whose name begins with `check/`:

```bash
git push origin HEAD:check/my-change
```

When all of them have passed, the job `to-main` moves `main` to the same commit and deletes the branch. Nothing moves if one fails, or if `main` has other commits by then: rebase and push again. Nothing is checked a second time on `main`, unless the dependencies are new, see below. This job is the only one that may write to the repository. It runs nothing from it, and only who may write to the repository can create such a branch.

A check that was started by hand under **Actions → Check** does not count for `main`, also if it passed. It can try a single system.

If only documents changed, nothing but the generated pages is checked. `.github/code-changed` decides it, and takes any doubt for code. The job `linux` does that, and the others are skipped. The rule of `main` asks for all of them, also before a pull request can be merged by hand, but GitHub takes a skipped job for one that passed.

Compiled dependencies are kept between checks. Only `main` can save them for all branches, so the jobs run there once more when the dependencies have changed. Windows compiled all of them each time until 27 December 2026, and was the slowest, with 10 to 13 minutes.

Blinkwright installs the Arm compiler, CMake and Ninja on each system, and a test that is skipped without them lets the check fail. The SDKs of Zephyr, Nordic, Espressif and Raspberry Pi are not installed there, because they have several gigabytes. Their tests run only on a computer that has them. *Release* does not use them, so packages are always built from nothing.

## 31. Builds of Zephyr side by side

**Decided, 25 December 2026.**

A profile stands in `blinkwright.toml` and has a folder `build-<name>` beside `build`.

- **Not inside of `build`.** `west` empties the whole folder when a build begins anew, and all other profiles with it.
- **Not with CMake presets.** `west` has no option for them, and also chooses the folder and the board itself.
- **Extra files instead of copies.** `EXTRA_CONF_FILE` adds a few lines to `prj.conf`. Zephyr's `FILE_SUFFIX` replaces the whole file, so two copies drift apart. A project that uses it already keeps it.
- **CMake gets the files only when they change.** With arguments, `west` configures everything again at each build. If the profile names other files than the last build, the build begins anew, because CMake would keep the old ones.
- **`--sysbuild` comes from `sysbuild.conf`.** Without it, Zephyr ignores this file without a word, and the chip has no bootloader.
- **Zephyr only.** Projects with CMake have their presets, which other tools read too.

## 32. HAL projects come from a table

**Decided, 25 December 2026.**

A project with ST's HAL needs four facts about its chip: the core, the header, the flash and the RAM. `crates/project/data/stm32.txt` has them for 1563 chips.

- **A table in the program, not the files of CubeMX.** So a beginner needs no program of 1 GB and no account at ST. It comes from ST's `STM32_open_pin_data` and the device packs of Arm, and was compared with the headers and linker scripts in ST's packages. That found wrong values in the packs, so ST's word counts.
- **Only one part of the RAM, without a gap.** It must work after a reset, before any clock is switched on, and belong to the first core. On an STM32WB, the end of the RAM belongs to the radio, and using it crashes.
- **All drivers in the project, not only some.** Nobody should have to search for a file of ST to use one more peripheral. Each header was tried with each driver file. Four parts did not compile for some chips, and are switched off there. See `missing` in `crates/project/src/hal.rs`.
- **The clock stays as after a reset.** The right one depends on the crystal of the board, which nobody told us.
- **The supply of an STM32H7 is not guessed.** Chips with only one regulator get `USE_PWR_LDO_SUPPLY`, as in projects of CubeMX. For those with a switching supply, a wrong choice can lock the chip, so a comment asks the user.
- **ST's startup file and the small C library.** With the full one, a program with `printf` does not fit into 32 KB.
- **Boards are a second table**, `boards.txt`, made from the board files in `STM32_open_pin_data`. It has only the chip, the pin of a light, and the supply where ST names it. A light that shares its pin with something else is left out, because blinking it could disturb that part. `cargo xtask boards` compares the table with ST's newest files, takes over what changed, and builds a program for each new board.
- **With CubeMX, a board starts from a copy of ST's own file.** The command `loadboard` of CubeMX 6 never returned for three of nine boards that were tried, such as the NUCLEO-F446RE. `config load` of the file did for all 18.
- **Left out:** chips with a Cortex-M7 and M4, because they need two programs, those without flash, and families with ST's second HAL.

## 33. How a connected board is recognised

**Decided, 25 December 2026.**

- **Only reads, and never halts.** The board can run something that must not stop. So the numbers come from the debug port, and nothing resets the chip.
- **ST's program tells the name of a board**, because the ST-LINK keeps it. The chip itself tells only its family. The name counts only if the chip can be the one of that board, since the probe of a Nucleo can also be wired to another chip.
- **An ESP32 is asked by OpenOCD without a target file**, which reads only the number that each chip gives over JTAG.
- **A family is not a chip.** Where only the family is known, the list is filtered, and the user chooses. A guess could write a program for too much memory.
- **It works without an engine**, since a new project has none yet. It takes the same lock for each probe, so it never disturbs a session.
- **Only a click starts it.** The button in a new project appears when a probe is connected, which is seen without opening it.

## 34. Project creation and ST-LINK programming

**Decided, 19 December 2026.** Offer standalone projects through shared templates. Keep init for existing folders. Delegate pin and clock configuration to CubeMX. Generated projects must build with their standard tools outside Blinkwright.

Keep direct USB debug and ST's installed CLI for STM32 programming with verification. Hold the probe reservation while USB is released to the CLI. This also keeps external loaders and advanced device operations on a vendor path. Internal RAM loaders remain an evaluation item for specific tested devices. Do not silently switch programmers after a failure.

[IAR C-SPY](https://docs.iar.com/ewarm/10.1x/en/c-spy-debugging/flash-loaders/using-flash-loaders.html) describes selecting device-specific flash loaders. [Keil MDK](https://www.keil.com/appnotes/files/apnt_333.pdf) configures algorithms separately from the debug driver. [ST UM2576](https://www.st.com/resource/en/user_manual/um2576-stm32cubeide-stlink-gdb-server-stmicroelectronics.pdf) documents CubeProgrammer for the ST-LINK GDB server.

## 35. One dialog, and pages of one shape

**Decided, 26 December 2026.** Only one dialog can be seen. What a dialog asks takes its place, and Back leads to it again. Two dialogs above each other hide what the question is about, and nobody knows which one Escape closes.

- **One place opens dialogs.** `apps/gui/src/pages.rs` hides the one below, which keeps its state. Clippy refuses any other way, so nobody has to remember it.
- **`Page` gives all of them one shape:** how things stand, the content, and one next step at the bottom right. There are two widths, for one column and for lists beside each other.
- **Pages with a list keep their height, forms do not.** So buttons do not move while a list changes, and a form with two fields is not half empty.
- **All pages close at the bottom right**, also the settings and the guide. The settings save at once and say so.
- **Details are one setting for the whole app.** Who wants addresses and paths wants them on each page, and the others never see them.
- **The colour of the main button means the next step**, so `Close` never has it.
- **Buttons have no dots, and few have an icon.** Dots tell that a question follows, but few know that, and nearly every button had them. They stay in menus, where all systems use them. What is going on has a turning hourglass instead, because dots looked the same as a text that was cut off. Six kinds of buttons have an icon, all from `Act` in the same file. If each had one, none would be found faster.

## 36. A key of your own for updates

**Decided, 26 December 2026.** Blinkwright makes the key with `imgtool` of MCUboot, and only if the user asks for it. The public key of MCUboot is fine to try things out, so it is a warning and no error.

- **A key is never replaced.** Devices with its bootloader would accept no update any more.
- **It stays out of Git**, and only the user can read the file. An assistant can make it, but is told not to read or show it.

## 37. The order of boards is counted

**Decided, 26 December 2026.** A new project shows some boards first. Their names are written nowhere in Blinkwright, because a list of names gets old with each version of Zephyr or of ST's files.

- **What is installed decides**, and without it the [list that Blinkwright brings with it](#46-no-board-has-an-entry-of-its-own), so a new computer shows the same. A chip counts more if many boards carry it. Among the boards with it, the one wins that most samples of Zephyr are built for or have a file for. Only boards that the maker of the chip sells itself count.
- **Two of each large manufacturer.** Otherwise the samples of the nRF Connect SDK would fill the list with boards of Nordic.
- **It was tried with three versions**, Zephyr 4.5.1 and the nRF Connect SDK 3.4.2 and 2.9.1. In all of them well known development kits came first.
- **Of a board with several chips or cores**, the one with most samples comes first. An nRF54L15-DK can also imitate an nRF54L05, which nobody looks for first.
- **The names of the large manufacturers are fixed**, in `FIRST_MAKERS` of `crates/tools`. They are those that Blinkwright supports best, which no file tells.

## 38. Tests of Zephyr with Twister

**Decided, 26 December 2026.** Zephyr has a program of its own for tests, which its projects already use. Blinkwright starts it and explains what comes out, instead of building and judging tests itself.

- **An emulated board is the default.** It needs no hardware, and a beginner gets a result in one click. Which boards are emulated is read from the installed Zephyr.
- **Only tests that ran count.** Zephyr 3.7 writes `passed` also for those that it only built. Blinkwright shows them as *Only built*, and a run without a passed test is never a success.
- **Its Python packages go into Blinkwright's folder** and reach Twister through `PYTHONPATH`, so the user's Zephyr stays as it is.
- **Blinkwright writes the tests to a real board**, not the program that Zephyr would take. That one would have to be installed, and does not know which probe is in use. Twister starts Blinkwright for each test, which runs in a session of its own, so that stopping the tests does not cut off the writing.
- **The first test is named `testcase.yaml`**, because only Zephyr 4.5 and newer know `tests.yaml`.

## 39. Updates with our own MCUmgr

**Decided, 26 December 2026.** `crates/mcumgr` speaks the protocol of MCUmgr itself, instead of starting one of the tools that exist for it.

- **Nothing else to install.** The tool of the project is written in Go and has to be compiled by the user. The protocol is small and documented.
- **An update is done only when the device says so.** After the restart Blinkwright asks which program runs, and compares its hash. Only then it tells MCUboot to keep it. A program that crashes or cannot answer is never kept.
- **One way through all errors.** What the device refuses is explained with the option that is missing, and the old program keeps running until the restart.
- **The project is prepared by adding lines**, and only those that are missing. What the user switched off is not changed. Blinkwright says it instead.
- **Tested with an emulated device**, MCUboot and Zephyr 4.5.1 in QEMU, and on an nRF52-DK and an nRF54L15-DK with the nRF Connect SDK 3.4.2.

## 40. Only a question unlocks a chip

**Decided, 26 December 2026.** SEGGER's library asks whether to erase a locked chip. Without its windows, which Blinkwright switches off, it answers yes by itself. So each connection to a locked nRF52 erased it, also one that should only look.

- **Blinkwright answers no**, for every chip, and says that the chip is locked. Whoever attaches wants to see what is there.
- **Only `erase` answers yes**, after the user has confirmed what is lost. An assistant [cannot confirm it](#56-an-assistant-asks-the-user-before-it-erases).
- **Afterwards an nRF52 stays open**, because its setting is written. Otherwise the user would have to erase it after each loss of power, and would learn to click the question away. Older revisions take the same value for a lock, so the revision is read first.

## 41. Zephyr's compilers for chips with two kinds of cores

**Decided, 26 December 2026.** An nRF54L has a small RISC-V core beside its Arm one, and one build makes the programs for both. Only Zephyr's own compilers can do that: neither Arm's nor Espressif's knows this core.

- **They are a package of their own in Blinkwright's folder**, with fixed versions and checksums. They are [downloaded directly](#19-zephyr-and-esp-idf-are-installed-by-their-own-programs), as those for Arm.
- **Only projects that need them use them.** What a project says about its cores, or its last build, decides. All others keep the compiler they had, so nothing about their programs changes.
- **An SDK of the user comes first** if it can build for RISC-V.
- **On Windows, 7-Zip unpacks them.** Zephyr's files for Windows are 7z archives. The `tar` of Windows 11 unpacks both compilers, but reports an error for the rest: OpenOCD has two files with Cyrillic names, and leaving them out does not help. So the small official `7zr.exe` is the first part of the package, with a fixed checksum.
- **Not for Macs with Intel processors.** Zephyr has no files for them any more. There, the page says which SDK is needed.

## 42. Bluetooth with btleplug

**Decided, 26 December 2026.** `crates/bluetooth` sends updates over Bluetooth with the library btleplug.

- **One library for three systems.** Each has an interface of its own for Bluetooth, and btleplug uses these. Nothing has to be installed. On Linux it needs libdbus, which is compiled into Blinkwright.
- **Another process asks macOS first.** macOS ends a program that uses Bluetooth if the app that started it does not say why. The engine would take the debugging session with it, so a second process of Blinkwright tries, and only then the engine does.
- **Nobody looks around by itself.** The first look brings a question of macOS, so it comes only after a click.
- **Only programs that use Bluetooth already** are prepared for it. Making a program visible is code that belongs to the user.
- **Zephyr's rule for pairing stays.** Blinkwright does not weaken it to make an update easier, and tells to use a key of one's own.

## 43. The radio at a breakpoint with SEGGER's monitor

**Decided, 26 December 2026.** To keep the radio alive, the J-Link stops the program through the debug exception of the core, with the monitor that SEGGER wrote and Zephyr brings.

- **Nothing of our own runs in the program.** Zephyr has two options for it. Blinkwright adds them, and removes them again, because a finished product does not need them.
- **It is off by default.** A breakpoint inside an interrupt then crashes the program. Without it, all breakpoints work.
- **The user is told when it does not work.** SEGGER's library stops the whole core instead, and says nothing. Blinkwright looks at the core after each stop.
- **SEGGER asks for its licence itself.** The library is usually silent, and could agree to an evaluation in the name of the user. For this, its windows are allowed, except with the probes of Nordic's boards, which do not ask.
- **Not with an ST-LINK.** It could speak with the same monitor, but that needs a driver of our own for breakpoints and registers.

## 44. Option bytes only by ST's program

**Decided, 26 December 2026. Changed on 30 December 2026:** the STM32F4 had code of our own before, for both kinds of probes.

STM32CubeProgrammer changes the option bytes of all families, with an ST-LINK and with a J-Link. Each family has its own registers and keys, and nobody can try them all. ST does that for its own program. Blinkwright only decides what is allowed, and looks before and after.

- **A list of what is allowed**, not of what is forbidden: supply level, watchdogs, resets in sleep, write protection. Read protection only where the chip has the three usual levels and no lock is set beside it. The names and values come from ST's files, and a test goes through all of them.
- **Level 2 is refused three times**: it is not offered, the plan refuses it, and so does the code that calls ST's program.
- **Level 1 only where it opens again.** With TrustZone or a key of the manufacturer (OEM key), a protected chip stays closed for those who do not have the key. So Blinkwright reads both first. The rule comes from the drivers and headers of ST, not from its program, which does not show these keys.
- **Nobody believes a report.** ST's program says that it succeeded also if it knows no such option, so Blinkwright reads all of them again.
- **A word of an STM32F4 is trusted only after a second look.** While the bus of the chip is off, reads return zeros or the word before, without an error.
- **The watchdog of an STM32F4 is frozen first.** Started by an option, it resets the chip in the middle of the change.
- **Write protection counts for every probe.** The library of SEGGER removes it by itself when it erases. Blinkwright looks before, and refuses.
- **A J-Link gets new firmware only if the user knows it.** ST's program brings a library of SEGGER of its own, which updates a probe without a question. That library tells which firmware it has for a probe. If it is newer, or if this cannot be found out, the question before the change says so.
- **With a J-Link, a locked chip can only be opened.** SEGGER's library offers to erase it as soon as it connects, so any other change could cost the program. An ST-LINK has no such limit.
- **Two sources of ST are compared.** Place and width of 549 options of 46 chips stand in the files of STM32CubeProgrammer and in the headers of ST. They agree, except for the STM32G0B1, where two names are mixed up. These two are only shown.
- **No warning that a chip was not tried.** Nobody can own all STM32, and the user cannot do anything with it. The question before a change says what is lost and how to go back. What was tried stands in [hardware.md](hardware.md), and only there.
- **Not SEGGER's own tool.** Its Device Provisioner writes option bytes only of some newer families. For most others, it only sets all of them back.

## 45. Both cores of an RP2040 in one session

**Decided, 26 December 2026.** Two cores that run the same program are debugged together. They halt and run together, and the user looks at one of them.

- **One connection for each core.** SEGGER asks for it: several instances of its library share one J-Link, one for each core (UM08001, *Multi-core debugging*). The library already runs in a process of its own, so the second core is a second process.
- **Together, not each by itself.** The chip stops its timer for both as soon as one is halted, and the cores share their memory. A core that ran on alone would wait for the other one, and nobody would know why.
- **The probe stops them one after the other.** The debug interface of the RP2040 has no connection between them that SEGGER's library offers. The other one runs on for up to 15 ms, and the documents say so.
- **Nothing is lost.** If both cores reach a breakpoint at once, the second one is shown at the next *Continue*, before anything runs.
- **The chip says who answers.** After the program has reset the second core, SEGGER's library talks to the first one through both connections, without an error. `CPUID` of the SIO has the number of the core, so Blinkwright asks it at each look and connects again.
- **Steps are for one core.** A breakpoint that belongs to a step is set only in the core that makes it, or another one that comes by would end the step.
- **Nobody has to know about it.** There is no setting, and a program that uses one core looks as before.
- **Not for chips with a program for each core**, such as the nRF5340 or the STM32H745. They need two programs in one session, which is more work.

## 46. No board has an entry of its own

**Decided, 27 December 2026.** Some boards, such as the nRF52-DK and three Nucleos, were written by hand into Blinkwright, and all others appeared only after an SDK was installed. Now every board comes from a list, and all go the same way.

- **The lists are part of the program.** `crates/tools/data` has 1463 boards of Zephyr and of the nRF Connect SDK, and 160 of the Pico SDK. `crates/project/data` has those of ST. So a beginner finds the board first, and downloads gigabytes only when it is clear which ones.
- **What is installed counts more.** It can be another version, or have boards of your own. The list only adds what is missing.
- **Nobody waits for what is installed.** The page of a new project begins with the lists of the program, and adds the rest when it is read. An SDK has thousands of small files, which a virus scanner looks into one by one. With the nRF Connect SDK 3.4.3 behind a slow access to files and two cores, reading it took about 1.8 seconds each time the page opened. Now it takes 1.2 seconds the first time, and less than 0.1 from then on.
- **An SDK is read once while the program runs.** It is read again if `west` or Git took out another version, or if a folder of a board has changed. A file that another program changes in place, such as the size of the flash in the description of a board in Zephyr itself, is seen after a restart. The boards of the project are always read.
- **The lists fit the versions that Blinkwright installs.** A test fails if one was raised without the other. `cargo xtask boards` compares all lists with the newest files of their makers, and tells about newer versions.
- **For Nordic's chips the user chooses the SDK**, on the last page, when the board is known. The nRF Connect SDK is recommended, because Nordic makes it for them. If only Zephyr is installed, that is chosen, because it works at once.
- **Any release can be chosen, from Zephyr 4.1 and the nRF Connect SDK 2.8 on.** Older ones have no command that installs their compiler. The last release of each series stands first in the menus, because it has all corrections, and the others are one step further.
- **The list knows since which series a board is there.** Otherwise a user could install 3 GB, and only then learn that this version is too old for the board.
- **What is no board stays written down:** the emulator, a board of your own, and the chips of ESP-IDF, which knows no boards.
- **A project without drivers is for the chip, not for the board.** The three Nucleos had a blinking light without drivers. Their project with ST's HAL blinks too, as that of every other board of ST.
- **Not for the STM32H7.** Its supply must be set before its RAM is used, which needs drivers.

## 47. The copy of Blinkwright comes first

**Decided, 27 December 2026.** Many computers have several copies of CMake, Ninja or the Arm compiler. Blinkwright's own one was used last, and could not be installed beside another. So a user with STM32CubeIDE got its old compiler, without being asked.

- **Automatic takes the package of Blinkwright, if it is installed.** Its version is known and tested, and the same on each computer. Nobody has it who did not ask for it.
- **Nothing has to be downloaded by those who have a tool.** Without a package of Blinkwright, the search path decides as before.
- **The other copies stay.** They belong to other programs, such as Xcode or STM32CubeIDE, so Blinkwright never offers to delete them.
- **Only the copy of the chosen program moves forward** in the search path of a build. All others, such as Python, keep the order of the user.
- **A build folder with another compiler begins anew by itself.** To ask would help nobody: who chose a compiler wants it used, and only generated files are made again.
- **ESP-IDF and the Pico SDK follow the same rule**, with the same menu. Only Zephyr does not: there each project names its version, and several of them stand side by side.
- **Programs are under Tools, SDKs and drivers under Packages, and nothing is in both.** The same line in two places made people look for a difference.
- **Who installs a version wants it.** The installation ends an older choice, and removing the chosen copy makes the choice automatic again.

## 48. ST's drivers are chosen for each project

**Decided, 27 December 2026.** ST's packages have two uses. STM32CubeMX needs whole ones for its `.ioc` files, and Blinkwright only the drivers, for HAL projects. One list for both offered nothing for a family that STM32CubeMX had already.

- **Two sections.** STM32CubeMX does not see the packages of Blinkwright, and Blinkwright does not change those of STM32CubeMX.
- **Blinkwright's copy first, then that of STM32CubeMX.** So a project can be made without the internet if one of them is there.
- **No version for all projects**, unlike [ESP-IDF and the Pico SDK](#47-the-copy-of-blinkwright-comes-first). The drivers are copied into the project, so nothing is "in use". One version of each family is recommended: it has checksums, and the projects were built with it.
- **The list of versions is part of the program**, `crates/tools/data/cube.txt`. `cargo xtask boards` compares it with ST's and tells if one is newer than the recommended. To raise that stays a choice, after a try with the boards of the family. The program asks GitHub only when a user wants it, because GitHub answers only 60 questions in an hour.
- **The families are sorted as ST does it**, because 22 do not fit into one menu.

## 49. Build tool versions belong to the project

**Decided, 27 December 2026.** Updating the default compiler for one project should leave a working setup available to another. The [usual search order](#47-the-copy-of-blinkwright-comes-first) stays in effect until a user saves versions. An explicit Zephyr choice that conflicts with the lock stops the build.

- Format 1 of `blinkwright.lock` identifies a host, tool kinds, version labels and SHA-256 digests. The digest selects a binary or a set of SDK files. It does not cover every library, source or system dependency. A project cannot supply an executable path or an installer through this file.
- A build checks installed files without running version queries. **Save versions** can run those queries. A managed package also has a folder identifier so that a future default can coexist with it.
- A new Zephyr workspace starts with west 1.5.0 unless a matching lock specifies another version. Only literal package versions become pip constraints. The SDK still decides what to install. A first installation can depend on the packages available at that time.
- The optional local copy preserves an installed package, including files an installer would otherwise download again. The package reservation serialises changes. Each copy is staged and checked before it becomes visible. A checksum stored beside it detects accidental changes. The local tools folder must be trusted. Virtual environments and links can refer to paths on this computer, so the copy stays local.

See [Keeping build tool versions](commands.md#keeping-build-tool-versions) for commands and limits.

## 50. One program with several windows

**Decided, 28 December 2026.** Two firmwares on two boards need two projects beside each other. Starting the program twice did that, but each copy had its own settings in memory, and the last one that saved them won.

- **One process.** There is one icon, one menu bar on a Mac and one place that looks for updates, and a change of the theme is seen everywhere at once. An engine is still a process of its own for each project, so a probe that hangs in one window does not stop the other.
- **A window has one project, and a project one window.** Two windows with the same files would each keep an own text of them. So the window that has the project comes to the front.
- **Settings and recent projects are read again before each change is saved**, because Blinkwright can still be started twice, and an editor can change the files. Only the changed part is written over what is there. A file that cannot be read is not taken over.
- **A new window begins with the start page**, as the first one does, and stands a little beside the one in front.
- **Quit asks before anything closes.** The windows with unsaved text ask one after the other, and who cancels keeps those that are still open.
- **What comes from outside never takes the window of a project**, such as a folder dropped on the icon or on the window. It opens in a new one, or on a start page that nobody uses. Who drops a folder there wants it beside the project, and unsaved text would need a question. What is chosen inside a window, such as **File → Open Folder**, opens in it.
- **A file goes to the window of its project**, and to the one in front if no window has it.

## 51. Portable archives are optional

**Decided, 28 December 2026.** A user may want to prepare a compiler or driver for a computer with no internet access. Keeping every download would increase disk use even for users who never need a second copy.

- The IDE carries package metadata, including the checksums of selected earlier versions. [Save archive](commands.md#taking-a-package-offline) writes one chosen package to a folder selected by the user. Startup and ordinary installations never populate it. The folder uses a versioned name and files identified by SHA-256 so packages can share parts.
- Only the built-in catalog supplies the expected identity, sizes, digests and unpacking instructions. An external folder cannot select a command or change a checksum. The installer checks a temporary copy before unpacking it and refuses to replace an installed package.
- The [local copy of an installed package](#49-build-tool-versions-belong-to-the-project) serves a different purpose. A workspace can contain paths specific to the machine, including a Python environment. It stays on that computer.

## 52. Linux on Arm

**Decided, 29 December 2026.** Blinkwright has a package for Linux on Arm with 64 bits, `Blinkwright-linux-arm64.deb`. It is the same program: nothing in it depends on the processor.

- **Ubuntu 24.04 and Debian 13 are the oldest systems.** Raspberry Pi OS is made from Debian 13. Debian 12 has a C library that is older than that of Ubuntu 24.04, where the package is built, and a QEMU before version 10, which Blinkwright refuses.
- **A computer with an Arm processor builds and checks it.** GitHub has them without a price for public repositories. An emulated one would be slow, and would show no other errors.
- **STM32CubeMX and STM32CubeMX2 are not offered there**, because ST has neither for these computers. Lists leave them out, so nobody looks for a way to install them. Who asks for them all the same, with a file `.ioc` or on the command line, reads why it does not work, and what to do. Projects that CubeMX has generated on another computer are opened, built and debugged as everywhere. `Tool::is_for_this_system` decides it in one place.
- **clangd comes from the system.** The button in *Settings → Tools* installs the package of Debian or Ubuntu, which asks for the password. An assistant or a script cannot start that, as with the rules for probes.
- **STM32CubeProgrammer comes from the website of ST**, where it is called *Linux Arm*, from version 2.23 on. The [packages without a login](#14-stm32cubeprogrammer-comes-from-st-with-one-click) do not have it. ST does not document where its package puts the program, so Blinkwright asks the list of files that Debian keeps of each package.

## 53. A new project shows its steps

**Decided, 29 December 2026.** To create a project can take half a minute with STM32CubeMX, and its first build minutes with Zephyr. An hourglass alone does not tell whether something still happens.

- **A list of steps, and no bar over all of them.** STM32CubeMX tells no progress, so a bar would have to be invented, and would stand still or lie. The time beside each step shows that it goes on.
- **A bar only where something is counted**, which is the build: Ninja writes how many of its steps are done. With fewer than 20 there is none. The outer build of the nRF Connect SDK has 8 and holds another one, so the bar would go back.
- **What the programs say stands under Details**, as they wrote it. Who does not need it never sees it.
- **Stop really stops.** The program ends and the folder is removed, because half a project looks like a whole one. The same happens when the window closes, and quitting waits for it. A folder that was there before is never removed. Once the files are there, only the build is stopped, and the project stays.
- **The first build stands in the same list**, but nobody has to wait for it: *Show the project* closes the page, and the build goes on.
- **After a build without errors the page closes by itself.** If it failed, it stays and says so, because the project is there all the same.

## 54. Descriptions of the registers of ST

**Decided, 29 December 2026.** The names of peripheral registers come from SVD files. ST brings them with STM32CubeIDE and STM32CubeProgrammer, but the package of STM32CubeProgrammer for Linux on Arm has none, and there is no STM32CubeIDE for these computers.

- **What is installed comes first.** Only if no tool of ST has the file of the chip, Blinkwright downloads this one file at the first use and keeps it, as for Nordic and Espressif.
- **The newest families come from ST's own packages on GitHub**, the STM32C5, STM32G5 and STM32H7P. The others come from the device packs of Open-CMSIS-Pack, which carry ST's files. They can be a version older than those in STM32CubeProgrammer.
- **At fixed commits, with size and checksum**, in `crates/tools/data/stm32-registers.txt`. So a file never changes without a change here.
- **Not from the Arduino project of ST**, `stm32duino/stm32_svd`. It has nearly all families, but it is made for another tool.
- **What nobody offers by itself comes from our repository [chip-files](https://github.com/blinkwright/chip-files)**, as the last choice: the whole STM32F1 and STM32V8, and some of the STM32U3, STM32WB, STM32WBA and STM32WL. ST publishes these only inside of STM32CubeProgrammer, each with the Apache licence in the file, which allows to pass them on. They stay unchanged, with their origin and checksum in `sources.toml`.
- **A repository of its own**, because its files are large, have the licence of their manufacturer and stay in the history for ever. It can take what is missing from other manufacturers too, but only files whose own text allows it. Blinkwright names the commit and the checksum, so nobody can change a file there unseen. The price is that a new file reaches users only with a new version of Blinkwright.
- **Without a source:** the STM32MP and the STM32WB5M. They need an SVD file named in the project settings.

## 55. A skill for assistants, and guides in the program

**Decided, 29 December 2026.** Over MCP, an assistant gets tools and their descriptions, but not the order in which a person who knows firmware uses them. And many assistants work with the command line only. So Blinkwright brings a skill in the open format of Agent Skills.

- **One file for all assistants**, `skills/blinkwright/SKILL.md`. It uses only what the format defines, and nothing that belongs to one manufacturer. The settings prefer none either: they name the assistants in the order of the alphabet, and remember the last choice. What changes often about each stands on the website.
- **The skill is short, and the guides are in the program.** Others publish copies of a skill, and nobody can renew these. So it says when to use Blinkwright, what only the user decides, and where to read on: `blinkwright guide`, or `read_guide` over MCP. These always fit the installed version.
- **In this repository, not in one of its own.** A change of a command and of its guide belong into the same commit. A test fails if the skill or a guide names a command, an option or a tool that does not exist, or if a tool is missing in [commands.md](commands.md#tools-over-mcp).
- **Whoever has Blinkwright needs nothing else.** The file is part of the program, which writes it where assistants look. skills.sh takes it from the repository for those who begin there.
- **Blinkwright renews only what it has written.** It remembers the checksum of each version that it wrote. A copy that somebody has changed stays, and is replaced only on request.
- **Nothing is written without a click or a command**, because these folders belong to other programs.
- **The command on a Mac is a link in `/usr/local/bin`**, to the program inside of the app. So an update changes both at once. It is not made from a disk image, where the app is only for a moment, and never replaces a program that is no link.

## 56. An assistant asks the user before it erases

**Decided, 29 December 2026.** Until 0.6.0, no tool over MCP could erase a chip or change option bytes. While debugging, both are sometimes the only way on, for example with a locked chip or a watchdog that starts by itself. Now there are `erase_chip` and `change_option_bytes`, but the yes comes from the user.

- **The question goes past the assistant.** MCP calls it elicitation: the server asks, and the program shows its own dialog. In the protocol of 2026-07-28 the question is a result, and the request comes again with the answer. In the older ones it is a request of the server.
- **An answer counts once, and only for its question.** It belongs to a chip or to a plan of option bytes. If the option bytes have changed in between, the user is asked again.
- **Only a switch that was turned on is a yes.** Who closes the dialog, or accepts it without the switch, changes nothing.
- **Without such a dialog nothing happens.** The tool tells what is lost and how the user does it in the window. It has no argument for a code, as the command line has, because the assistant would fill it in.
- **The level `modify` is needed too**, so an assistant that may only look cannot even ask.
- **This does not hold for a shell.** An assistant that may run any command can also run `blinkwright erase --confirm`, as it can delete files. The skill and the guides forbid it, and the permissions of its program are the place to prevent it.

## 57. No code around the errors of others

**Decided, 30 December 2026.** Blinkwright drives programs of many others. If one of them seems to have an error, code that hides it is quick to write, and stays for years. It also hides when we were wrong.

- **First our own use of it.** After a breakpoint in the RAM of an ESP32, OpenOCD left out an instruction of the program. It looked like an error of OpenOCD. Its source shows that the commands `resume` and `step` are meant for a `break` in the program itself, and that GDB asks in another way. So Blinkwright now does what GDB does, for all ESP32 chips.
- **A setting of the other program is no way around, if it fits how we work.** OpenOCD waits with breakpoints in the flash of an ESP32, because GDB removes and sets them at each stop. Blinkwright leaves them in place and needs to know at once whether one was written, so it switches the waiting off with OpenOCD's own command. The waiting also has an error, which was shown with GDB alone.
- **An error of an open program is looked for in its source**, and corrected there with a pull request. Here it stands under *Known problems* in [status.md](status.md#known-problems), so that users know it.
- **Tests use the real program and a real chip.** A stand-in for OpenOCD that answered what our driver expected would have passed with the wrong commands. The check `busy-breakpoint` of `test-board` failed with them on an ESP32, and passes now.
- **Fewer tests with the emulated chip.** They stay for what is essential, because they run everywhere without a board. What a board can show is checked there.
- **An option of the program itself is better than code of ours.** With `-icount`, the emulated chip needs no code for its clock. A build of Zephyr that begins anew with `-p always` needs no change in the cache of CMake.
- **What was there before** stays until its reason is looked at again.

## 58. Versions of others are tried, and not refused

**Decided, 30 December 2026.** SEGGER publishes a new J-Link Software nearly every week, Espressif a new OpenOCD every few months, and Homebrew renews QEMU by itself. Each of them can change what Blinkwright relies on, and until now nobody would have known before the users.

- **One list has what was tried**, `crates/tools/data/tried.txt`. For probes, a test compares it with `hardware.toml`, so a version is only there if `test-board` ran with it.
- **Another version gets a note and not a refusal**, because most updates change nothing for us. The note stands in the output, in *Settings → Tools* and in `blinkwright doctor`, and never opens a dialog. Only what is known not to work is refused, such as QEMU before version 10.
- **OpenOCD is asked for its commands** when it connects. That tells more than a number: each ESP-IDF brings another version, and one that lacks a command says so at once, with what to do. In a build for developers, a command that is not in the list of the driver ends the program, so the list stays complete.
- **GitHub looks once a week**, in `versions.yml`. It asks the newest OpenOCD and those of older ESP-IDF for all commands, for each chip and without a board. `cargo xtask versions` compares the list with the makers of OpenOCD, QEMU, Cppcheck and the J-Link Software.
- **The software of ST and SEGGER is not tried there**, because a person has to accept its licence, and it needs a probe. ST also names its newest versions only behind a login. So somebody looks before each [release](release.md).
- **Compilers, CMake, Ninja, clangd and the SDKs are not in the list.** Blinkwright installs fixed versions of them, which each check on GitHub uses, and [projects can keep their own](#49-build-tool-versions-belong-to-the-project).

## 59. Memory and breakpoints of an ESP32 stay with OpenOCD's commands

**Decided, 30 December 2026.** Blinkwright talks to OpenOCD in two ways: with its commands, and through its GDB server to run and to step. GDB's protocol is documented and changes less than names of commands, so it was tried for the memory, breakpoints and watchpoints too, on an ESP32-C6 and an ESP32 with all checks of `test-board`. The results were the same, and yet the commands stay:

- **A failed read looked like zeros.** OpenOCD answers GDB with zeros and tells no error, unless `gdb report_data_abort` is switched on. With an ESP32, address `0x10` showed `00`, where the command says that it cannot be read.
- **The reason is lost.** GDB gets a number such as `E0E`. A command comes with what OpenOCD says about it, which Blinkwright shows, and which tells it to repeat a read when the USB port of the chip has lost data.
- **It is not faster.** Both gave 4.6 live values per second with an ESP32, and about 600 with an ESP32-C6. The chip and its probe take the time.
- **Little code is saved**: 13 lines, before what the first two points need.

What a new version could rename is [asked for when it connects](#58-versions-of-others-are-tried-and-not-refused), and GitHub looks once a week. Running and stepping stay with the GDB server, because the commands leave out an instruction there, see [decision 57](#57-no-code-around-the-errors-of-others).

## 60. Stop keeps its debugger, and shows no values

**Decided, 31 December 2026.** An STM32 loses its debugger in Stop and Standby, unless bits of `DBGMCU_CR` are set. Setting them was not enough: the connection stayed, but what was read was wrong, without an error. On a NUCLEO-F401RE all of the memory was zero, and on a NUCLEO-F446RE only the first 16 KB of the RAM were right.

- **The bits are always set, for each family whose register ST documents.** STM32CubeIDE and OpenOCD do the same, and who debugs expects the connection to stay. There is no setting for it. Who needs the chip as it is without a debugger, for its current or its times, stops debugging, and then the bits go too.
- **A value that nobody can trust is not shown.** Live Watch, Memory, Peripherals and the log ask the core whether it was awake, and otherwise say that the program is in Stop. A connection that ends can be seen, and a wrong zero cannot.
- **The core is never halted to read a value.** That would work, but a halt ends the `WFI`, so looking at a program would change what it does.
- **Each read asks the core before and after**, whether it was awake. For the fastest live values that would take two thirds of their pace. So they are asked for together, 30 times a second and before anybody sees them, until the program was seen in Stop for the first time. A program that enters Stop only for moments can be missed until then. On a NUCLEO-F446RE with a J-Link, this costs 9% of the pace, which is then about 1,900 values each second.
