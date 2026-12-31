# Using Blinkwright

What you can do in the window, on the command line and over MCP. All three share one engine and one session, so you can stop the chip in the window and read a variable in a terminal. What was tried on real boards stands in the [hardware log](hardware.md).

| To | Read |
| --- | --- |
| Begin | [Open](#opening-a-project) or [create](#creating-a-project) a project, [what it needs](#what-a-project-needs), [find the board that is connected](#finding-a-target) |
| Take over a project | [STM32CubeMX](#importing-a-cubemx-project), [STM32CubeIDE, Keil and IAR](#importing-a-project-of-another-tool), [makefiles](#projects-with-a-makefile), [VS Code](#projects-from-vs-code) |
| Look something up | [All commands](#command-line), [the project file](#the-project-file), [the tools over MCP](#tools-over-mcp) |
| Work with a chip family | [STM32 with ST's HAL](#any-stm32-with-sts-hal), [Zephyr and ESP32](#zephyr-and-esp32), [Raspberry Pi Pico](#raspberry-pi-pico) |
| Build | [Profiles of Zephyr](#build-profiles-of-zephyr), [presets of CMake](#existing-cmake-build-profiles), [commands before and after](#local-build-hooks), [memory](#memory-of-a-linker-script), [static analysis](#static-analysis) |
| Debug | [Threads](#threads), [the heap](#the-heap), [SWO](#the-swo-pin), [breakpoints](#rules-of-breakpoints), [both cores](#both-cores-of-an-rp2040), [locked chips](#locked-chips), [option bytes](#option-bytes-and-protection-of-an-stm32) |
| Update devices | [Over the serial port or Bluetooth](#update-a-device-without-a-probe) |
| Let an assistant help | [AI assistants](#ai-assistants) |

## Opening a project

Click a project on the start page, or choose it in **File → Open Recent**. You can also drop a folder on the window, and on macOS on the icon of the app in the Dock or in the Finder. It never takes the place of a project: if one is open, the folder gets a new window. A file that you drop opens in the editor, and one that you drop on the icon in the window of its project. If there are unsaved changes, Blinkwright asks before it opens another project. To take a project out of the list, use the **×** beside it. The project stays on the disk.

A window holds one project. To debug two boards at once, choose **File → New Window** (`Ctrl+Shift+N`, on a Mac `Cmd+Shift+N`), or **File → Open Recent → In a New Window**. Each window has its own debug engine and its own probe, so choose the probe of each project in its settings if several are connected. A project opens only once: if another window has it, that window comes to the front. If you drop several folders at once, each gets a window of its own. See [decision 50](decisions.md#50-one-program-with-several-windows).

All windows use the same settings. They are read again before each change is saved, so nothing is lost either if you start Blinkwright twice. **Quit** closes all windows, and asks first in each one that has unsaved text. [An update](#newer-versions-of-blinkwright) opens all projects again.

The icon takes folders only in the app, which `cargo xtask app` makes. `open -a "target/Blinkwright.app" FOLDER` does the same.

## Creating a project

The program starts with a page that has the logo, what you can do first, and the recent projects. No project opens by itself. `blinkwright-gui FOLDER` opens one directly. Choose **Try the emulator** for a board-free project, **Board examples** for a development kit or **Open or import** for an existing folder. **File → New Project** and the command box open the same wizard from any workspace.

1. Search for a part, board, framework or example. Above all others stand the boards of your last projects, some that are [good to start with](decisions.md#37-the-order-of-boards-is-counted) and the emulator. Then the list is grouped by manufacturer. Chips that only suit a project that exists appear when you search, and each line says which probes work.
2. Choose a compatible application. Board-specific GPIO examples require the corresponding board.
3. Enter a name and choose the parent with **Choose**. The wizard suggests the folder of the last new project. Before the first one, it is the folder around the open project, or `blinkwright_projects` in your home folder, which is then created with the project. The wizard shows the destination before writing. **Advanced** has the build profile, the optimization, the probe and definitions, with defaults that fit. Use **Back** to revise an earlier choice.
4. Review the build tools and optional debug tools. **Create project** works offline. **Create and build** also compiles when build prerequisites are detected and a target is set. Neither option flashes a device.

While the project is created, the page shows [its steps](decisions.md#53-a-new-project-shows-its-steps) and how long each took. **Details** has the output of the programs. **Stop** ends them and removes the folder that is not finished. During the first build, **Show the project** closes the page and the build goes on, and **Stop the build** keeps the project.

In Edit, **Upload** saves changes, builds the project and starts the program on the chip without a debug session. It uses the same operation as `blinkwright flash`.

For a board-free first run with Arm GNU, CMake, Ninja and QEMU for Arm installed, run

```sh
blinkwright starters
blinkwright starters --board emulator
blinkwright new first --board emulator
blinkwright -C first doctor
blinkwright -C first debug
blinkwright -C first detach
```

Project names start with an ASCII letter and contain up to 64 ASCII letters, digits, hyphens or underscores. Use a portable name. With `-C`, creation starts in that exact directory.

`blinkwright starters --find` searches the chips and boards of all manufacturers, and `new --board` takes each name that it finds. No SDK has to be installed for that: Blinkwright brings the lists of ST, Zephyr, the nRF Connect SDK and the Pico SDK with it, see [decision 46](decisions.md#46-no-board-has-an-entry-of-its-own).

```sh
blinkwright starters --find "nrf54l15 dk"
blinkwright new sensor --board nrf54l15dk/nrf54l15/cpuapp
```

| ID | Example | Independent build inside the new folder |
| --- | --- | --- |
| `emulator` | STM32F407 motor control | `cmake --preset debug && cmake --build --preset debug` |
| `stm32g071rb` and each other STM32 of the next line, except the STM32H7 | Empty firmware without drivers, reset clocks, no GPIO setup | Same CMake commands |
| `stm32g071rb-hal`, `nucleo-g071rb-hal` and 1759 more | HAL with all drivers, see [any STM32 with ST's HAL](#any-stm32-with-sts-hal). For a board, `-hal` can be left out | Same CMake commands |
| `nrf52dk/nrf52832` and each other board of Zephyr | Zephyr LED blink if the board has a light, otherwise an empty program | `west build -b <board>` |
| `zephyr` | A board of your own, no LED required | `west build -b <board>` |
| `pico`, `pico2` and each other board of the Pico SDK | Pico SDK LED blink, see [Raspberry Pi Pico](#raspberry-pi-pico) | `cmake -B build -G Ninja -DPICO_BOARD=<id> && cmake --build build`, with `PICO_SDK_PATH` set |
| `esp32`, `esp32c2`, `esp32c3`, `esp32c5`, `esp32c6`, `esp32c61`, `esp32h2`, `esp32p4`, `esp32s2`, `esp32s3`, `esp32s31` | ESP-IDF greeting, default console | `idf.py set-target <id>` then `idf.py build` |

For an ESP32-C6, H2 or S3, `sdkconfig.defaults` also keeps the clock of the USB port on while the program starts, see [Known problems](status.md#chips-and-probes).

Select the exact part and check memory.ld against your hardware, especially when using a bootloader. Changing the debug chip does not regenerate the linker script. An STM32H7 has no project without drivers, because its supply must be set before its RAM is used. For `zephyr`, select a board in project settings before building or use `west build -b` with your own board.

STM32 starters offer Debug and Release presets, a probe choice and space-separated C definitions. Debug uses `-Og` in `build`, Release uses `-O2` in `build/release`. Explicit optimization and definitions apply to both. The generated CMake targets emit firmware.elf, firmware.map, firmware.bin and firmware.hex. To build outside Blinkwright use `cmake --preset release && cmake --build --preset release` or the debug equivalent. Existing projects keep their files.

```sh
blinkwright new sensor --board stm32f401cc --release --optimization Os --define USE_UART --define LEVEL=2 --probe stlink
blinkwright new radio --board nrf52840dk/nrf52840
```

### Any STM32 with ST's HAL

Nearly every STM32 has a starter of its own that needs no other program of ST. Choose the chip on the first page of a new project, and *Start · STM32 HAL* on the second. If you name the pin of a light, it blinks, and you see at once that the program runs.

198 boards of ST, such as Nucleo, Discovery and the evaluation boards, are in the list of boards. Their light is known and blinks without a question. For 18 of them ST's files name no light on a pin of its own, and you can name one.

```sh
blinkwright starters --hal G071                      # the names, with their memories
blinkwright starters --hal DISCO                     # boards too
blinkwright install cube-g0                          # the drivers of the family, once
blinkwright new sensor --board stm32g071rb-hal --light PA5
blinkwright new blinker --board nucleo-g071rb-hal
```

MCP has `find_hal_starters`, and `light` in the options of `create_project`.

- The project has the startup file, the headers and all drivers of ST for the family, in `Drivers/`. The linker keeps only what your program uses. Switch parts of the drivers on and off in `src/stm32…_hal_conf.h`.
- To use one more peripheral, call its functions, such as `HAL_UART_Init`. Its driver is there already, and nothing has to be added to `CMakeLists.txt`.
- Projects for the NUCLEO-F031K6, F401RE and F446RE from version 0.2.0 or before have only the drivers for pins. *Project settings → ST's drivers* says so. Create a new project for the board, and copy your code from `src/main.c` into it.
- [Another version of the drivers](#the-version-of-sts-drivers) can be chosen at any time.
- The chip runs with the clock that it has after a reset. Set another one with the functions of the HAL, or begin [with CubeMX](#any-stm32-with-cubemx), which has a page for clocks.
- `memory.ld` uses the largest part of the memories without a gap. Some chips have more: an STM32H743xG has a second half of its flash at `0x08100000`, and an STM32L476 has 32 KB of RAM at `0x10000000`. Add them [as regions](#memory-of-a-linker-script).
- On an STM32H7 with a switching supply, such as the STM32H735, name in `CMakeLists.txt` how the board feeds the core, before you raise its clock. A wrong name can lock out the debugger.
- Not in this list: chips with two cores of Cortex-M7 and M4, those without flash of their own, the STM32WB0 and WL3, and the newest families, which ST supports only in STM32CubeMX2. Of an STM32WL5 or WB, the project is for the Cortex-M4.
- That a chip is in this list does not mean that it was tested. [hardware.md](hardware.md) has those that were.

### The version of ST's drivers

A new HAL project gets the recommended version, unless you choose **Another version** on its last page. Each project has a copy of its own in `Drivers/`. *Project settings → ST's drivers* shows it, tells whether ST has published a newer one, and changes to any other, newer or older. Nothing changes by itself.

```sh
blinkwright drivers --family f4                      # the versions for new projects
blinkwright new lamp --board nucleo-f401re-hal --drivers 1.27.1
blinkwright drivers --family f4 --install 1.27.1     # only for later, beside the others
blinkwright drivers                                  # the version of this project, and all others
blinkwright drivers --use 1.29.0                     # then build, and try it on the board
```

MCP has `show_drivers` and `change_drivers`, and `drivers` in the options of `create_project`.

- The window builds the project after the change. The command line and MCP leave that to you.
- If you have changed files in `Drivers/`, or Blinkwright cannot tell, the old folder stays beside it, for example as `Drivers-1.28.3`. Bring your changes over, then delete it.
- `src/stm32…_hal_conf.h` becomes that of the new version if you have not changed it. If you have, it stays, and only parts that the version does not have are switched off. Blinkwright names them.
- *Settings → Packages → STM32 HAL drivers* installs several versions side by side and removes them. Projects keep their copy.
- Blinkwright knows the versions that were there at its release. **Look for newer versions** in that menu asks GitHub, and so does the page of a project.
- Since STM32CubeF4 1.29.0, `SystemInit` sets the table of interrupts to the start of the flash. For a program that a bootloader starts at another address, define `USER_VECT_TAB_ADDRESS` and `VECT_TAB_OFFSET`, or its interrupts go to the bootloader.
- Blinkwright builds its recommended version of each family. Others can need changes in your program.
- Each version is a download of a few MB from ST's repositories on GitHub, and stays for other projects. GitHub answers only a limited number of questions in an hour without an account. After some downloads you may have to wait.
- This is for projects that Blinkwright has made with all drivers. In those of STM32CubeMX, choose the version in its Project Manager and generate the code again.

### Any STM32 with CubeMX

With STM32CubeMX or STM32CubeMX2 installed, the first page of a new project also lists all their chips, and the boards that they know. With a board of STM32CubeMX, the lights, buttons and connections on it are already set up. With one of STM32CubeMX2, its clocks are set up, and STM32CubeMX2 knows where its lights and buttons are, but you set them up there. For a chip or board with a starter, the second page offers CubeMX beside the starters. The project then has a file for pins and clocks (`.ioc` or `.ioc2`), which CubeMX can open and change later.

```sh
blinkwright starters --chips G071                    # the names, with their packages
blinkwright new sensor --chip STM32G071RBTx --git
blinkwright new sensor --chip NUCLEO-G071RB           # with the pins of the board
```

MCP has `find_cube_chips`, and `chip` in `create_project`.

- STM32CubeMX needs ST's package for the family. Blinkwright neither downloads nor accepts it for you: install it in CubeMX under *Help → Manage embedded software packages*. The window creates the project only when the package is there, and its last page has a button that opens CubeMX. The command line and MCP create a project with only the `.ioc` file without it, and the code is [generated later](#generating-the-code-again).
- The very first start of STM32CubeMX can take a minute, because it downloads its lists. On Linux it needs a desktop, also without its window.
- STM32CubeMX2 offers the chips and boards whose packages are installed in it. Install more in its window.
- ST has neither program for Linux on Arm, so Blinkwright does not offer them there. Generate the code on another computer, with the toolchain CMake, and open its folder. Or begin with a HAL project, which needs no CubeMX.
- For chips with a Cortex-M7, M33 or M55 or with two cores, STM32CubeMX asks something in its window. Create the project there with the toolchain CMake, and open its folder. Blinkwright says so before it starts.
- That a chip is in this list does not mean that it was tested. [hardware.md](hardware.md) has those that were.

### Options and packages

Add `--git` to also create a [Git repository](git.md) with a first commit. MCP `create_project` has `git` for it.

MCP `create_project` accepts an optional `options` object with `release`, `analyze`, `optimization`, `defines` (array), `probe`, `light`, `drivers` and `zephyr_board`. The latter applies to the generic Zephyr starter only. Choose a board supported by the installed workspace. Name validation does not check SDK availability.

HAL projects need the drivers of their family. The last page of a new project installs them, and so does `blinkwright install`, for example with `cube-g0` or `cube-l4`. This gets only the drivers of ST's release, a download of 1 to 9 MB, without its examples and middleware. They stay in the folder of Blinkwright, where STM32CubeMX does not see them.

Without a download of Blinkwright, the same version of STM32CubeMX is used, also without the internet. *Settings → Packages* shows those in a section of their own, because only STM32CubeMX adds and removes them. Install it with CubeMX, or get [CubeF0 v1.12.0](https://github.com/STMicroelectronics/STM32CubeF0/tree/v1.12.0) or [CubeF4 v1.29.0](https://github.com/STMicroelectronics/STM32CubeF4/tree/v1.29.0) with the HAL and CMSIS device submodules. Blinkwright checks `package.xml` in the matching `STM32Cube/Repository/STM32Cube_FW_F4_V1.29.0` or `STM32Cube/Repository/STM32Cube_FW_F0_V1.12.0` folder under your home directory. All other families work the same way, with their own version and name. For another location set `STM32CUBE_F4_ROOT`, or the same with the name of another family, to the absolute package directory before starting Blinkwright. The templates use reset clocks and contain no pin configuration file for CubeMX.

A HAL starter copies the headers and sources of ST, their licences and the package manifest into `Drivers/`. If the package is missing at creation, install it before the first CMake configure. A build by Blinkwright finds its own download through the variable `BLINKWRIGHT_TOOLS`. Outside of Blinkwright, set `STM32CUBE_F4_ROOT`, or that of your family, for this first configure. That configure populates the folder. CMake checks the pinned version and leaves existing drivers alone. To move a project, keep `Drivers/` under version control and leave out `build/`. The destination needs Arm GNU, CMake and Ninja.

For older HAL starters, create a fresh starter for the same board. Copy its `Drivers/` folder and replace the old Cube lookup in `CMakeLists.txt` with the new HAL block, preserving custom sources and flags. Configure in a clean build directory.

Every board of Zephyr and of the nRF Connect SDK is in the list, grouped by the manufacturer of its chip, also before one of them is installed. Choose one, then an empty program or a blinking light. Boards without a light offer only the empty one. The boards of an installed Zephyr are read from its files, without starting west. All others come from the list that Blinkwright brings with it. Of a board with several chips or cores, the one that most samples are made for comes first.

For a board of Nordic, the last page asks what to build it with, if there is more than one way:

- **nRF Connect SDK** is Zephyr with Nordic's own libraries, and what Nordic recommends for its chips. It has no drivers for the chips of others.
- **Zephyr** as its makers publish it is the same for the chips of all manufacturers.

What is installed comes first. **Another version** beside it offers all releases that Blinkwright can install and that know this board. `new --sdk` chooses on the command line. The project remembers the [version](#versions-of-the-nrf-connect-sdk), which can be changed later.

```sh
blinkwright starters --zephyr nrf54                 # boards with this word in name, chip or manufacturer
blinkwright new blinky --board nrf52840dk/nrf52840 --blink
blinkwright new plain --board nrf52840dk/nrf52840 --sdk zephyr-4.5.1
```

MCP has `find_boards` for all manufacturers and `find_zephyr_boards`. `create_project` takes `blink`, and `zephyr` for the version.

In an existing Zephyr project, `blinkwright boards` and the target picker can read board identifiers from the selected workspace and project when west or the compiler is missing. Only variants with local metadata appear. Building still needs west and a compiler.

A Zephyr project can have boards of its own in `boards/`. *Project settings → Target → Create your own board*, `blinkwright new-board` and MCP `create_board` write one, name it in `CMakeLists.txt` and build for it from then on:

```bash
blinkwright new-board sensor --chip nRF52832_xxAA --console-tx P0.06 --led P0.17
blinkwright new-board lamp --from nrf52840dk/nrf52840 --keep-board   # only adds it
```

After the first build, the editor suggests and explains the options in `prj.conf` and the names in `.overlay`, `.dts` and `.dtsi`. *Problems* lists the mistakes when a file is saved. `blinkwright check-zephyr` and MCP `check_zephyr` tell the same in about two seconds, without a build.

If a build fails, its output ends with *What to do*, and *Problems* leads to the line: an option that is gone or needs another one, a part of Zephyr that is not installed, a device without a driver, too little memory.

### Projects from VS Code

Open the folder of a project that was made with the nRF Connect extension. Its boards in `boards/` or `boards/<manufacturer>/` are found, also if `CMakeLists.txt` does not name them, and if there is only one, it is chosen. No file of the project is changed for this. A project for an older Zephyr may need changes for the installed version, which the first build explains. Or build it with the [version it was made for](#versions-of-the-nrf-connect-sdk).

### What a project needs

A folder from any of the supported tools can be opened on a computer where something is missing. *Project settings → What it needs* tells which tool made it, lists the programs and SDKs for it, and installs what is missing with one button. If something for the build is missing, a message with this button appears when the project opens and after a build that failed. The guide of a new folder begins with the same page.

```sh
blinkwright needs                   # the list. The exit code is 1 if something for the build is missing
blinkwright needs --install         # installs it. `--accept-licence` for STM32CubeProgrammer
```

- For Zephyr it also finds modules that the installation has left out, such as `segger` or `mcuboot`: by the options in `prj.conf` and `boards/*.conf`, and by what the last build missed. `west` installs them into the Zephyr that builds the project, and the rule in its `.west/config` is extended. If another Blinkwright window or command is installing modules in that workspace, wait for it to finish and check the project again. Cancelling restores the previous rule and removes new module folders. If Blinkwright was ended in the middle, the module counts as missing, and the next installation cleans up first. Check any paths reported if recovery fails.
- If the project asks for a version of the nRF Connect SDK, it installs that one, from 2.8.0 on.
- The J-Link software, QEMU, make, Git and Python come from their websites. The page sees by itself when they are there.
- If a computer has no `make`, the list offers to import the makefile of STM32CubeMX. See [Projects with a makefile](#projects-with-a-makefile).

MCP has `list_project_needs`. Only the user installs.

### Keeping build tool versions

After a successful build, choose **Save versions** in *Project settings → What it needs*. Blinkwright creates `blinkwright.lock` beside the project files. It leaves `blinkwright.toml` alone. Without an active lock, builds follow the usual settings.

```sh
blinkwright lock save       # record the tools found for this project
blinkwright lock check      # also "blinkwright lock", no download
blinkwright lock cache      # Keep offline
blinkwright lock restore    # Restore missing
blinkwright lock pause      # move the file to blinkwright.lock.paused
blinkwright lock resume     # use the saved versions again
```

**Check versions** compares the saved tools with installed copies. A locked build stops before the project's pre-build commands if the check fails. Install the matching version, restore a missing package or choose **Pause** to try another setup. To replace a lock, move the old file aside first. Neither **Save versions** nor **Resume** replaces an existing lock.

- The file applies to one operating system and processor architecture. Share it through version control only if the other builders use a matching setup. Older versions of Blinkwright can ignore it.
- CMake projects record CMake, Ninja and the Arm compiler when recognised. A makefile records Arm GNU. Pico, ESP-IDF and Zephyr projects also record their SDK. A Zephyr version chosen in the project must agree with the lock.
- The check covers the selected programs and key SDK files. For supported Python environments it also compares installed package versions. Installing the matching Zephyr or nRF Connect SDK from the project passes the saved versions to pip. ESP-IDF keeps its own installer.
- **Keep offline** copies installed Blinkwright packages into `.offline` in the tools folder. Allow several GB for an SDK. **Restore missing** verifies each saved package before putting it back on the same computer. It skips existing folders, even if a file inside has changed. If one package fails, earlier restored packages stay in place.
- Keep separate backups of external tools, system Python, targets of links outside the packages and project dependencies. On Windows this includes ESP-IDF tools outside the SDK folder. Custom commands, absolute paths and downloads by the build itself remain under the project's control. A lock alone cannot guarantee an offline build or identical firmware bytes.

### Taking a package offline

At the bottom of *Settings → Tools*, choose a program under **Offline tools**. For SDKs and drivers, use *Settings → Packages → Offline SDKs and drivers*. The list shows the version and download size. Select **Save archive** and choose an existing folder on a disk or USB drive. Saving does not install anything.

Carry the whole `blinkwright-archives-v1` folder to a computer with a matching catalog. Select the same package and choose **Check archive** or **Install offline**. Choose the folder itself or its parent. Both actions work without the internet. Installation checks the files again and leaves existing installations and explicit version choices alone. The usual [automatic selection](decisions.md#47-the-copy-of-blinkwright-comes-first) still applies.

```sh
blinkwright archives                     # available IDs and sizes on this computer
blinkwright archives --json              # includes host and SHA-256 for each file
blinkwright archives save ninja-1.13.2 "/Volumes/My Drive"
blinkwright archives check ninja-1.13.2 "/Volumes/My Drive"
blinkwright archives install ninja-1.13.2 "/Volumes/My Drive"
```

- Use an ID from the list on both computers. Compare the file checksums if the computers or Blinkwright versions differ. The list depends on the system and processor. A new release may offer different versions. For example, STM32CubeF4 1.28.3 is still available for existing projects alongside the recommended 1.29.0.
- Files with the same checksum share one copy. If a file is missing or damaged, save the package again in an empty folder. You can delete the archive folder after installation. Keep it if you want to install again without downloading.
- Only packages with known checksums for every file and no license prompt appear here. For an installed Zephyr workspace, nRF Connect SDK or ESP-IDF, use [Keep offline](#keeping-build-tool-versions) on the same computer. A portable archive of the Zephyr compilers alone does not include a workspace.

### Installed packages

*Settings → Packages* has the SDKs and drivers on this computer, and *Settings → Tools* the programs, such as compilers and CMake. Nothing is in both. Each page installs what is missing, shows the room that it takes, and removes what Blinkwright has installed. A program with several copies is removed under **Version**. Before a removal, Blinkwright tells how much is freed, which recent projects request this version through their settings or an active build lock, and whether it can be installed again. Packages of other programs, such as those in `~/ncs` or of STM32CubeMX, are only shown.

```sh
blinkwright packages                    # SDKs and programs, `*` is in use
blinkwright packages remove ncs-2.9.2   # deletes it at once, without a question
```

What an installation has left that was cut off is listed too, as *Rest of …*. MCP has `list_packages`. Only the user removes one.

### Newer versions of Blinkwright

Blinkwright looks for a newer version once a day, when its window opens, and tells it with a message. **Update** downloads it while you go on. It is installed when you choose **Restart now**, or at the next start. A small window tells that this goes on, and Blinkwright opens again by itself. If the new version does not open its window, the previous one comes back by itself. On Linux, only **Restart now** installs it, because the system asks for your password, and the previous version does not come back.

*Settings → Updates* shows the version, looks at once, and decides what happens:

| Choice | What happens |
| --- | --- |
| Ask | Blinkwright tells you, and you decide. This is the default |
| Automatic | It is downloaded, and installed at the next start. On Linux, you still choose when |
| Off | Blinkwright looks only if you ask for it |

Nothing is installed while a project is being built, written or debugged, also not by the command line. The message then tells what to finish first. An AI assistant that uses Blinkwright has to be started again afterwards.

```sh
blinkwright update             # only looks
blinkwright update --install   # downloads and installs it. Close all windows first
```

This works with the packages for macOS, Windows, and Debian and Ubuntu. Version 0.3.0 and older ones for Windows and Linux only open the page for downloads. Install the new version over the old one: settings and projects stay. If you built Blinkwright yourself, it only tells about the new version. MCP has `check_update`, which only looks.

To look, Blinkwright reads `update.json` of the newest release on GitHub. It sends nothing about you or your projects. `BLINKWRIGHT_UPDATES` names another address of this file, for example of a copy in your company. On Windows and Linux, its signature `update.json.sig` must lie beside it. What is not signed by Blinkwright is refused in any case.

### Rights on Linux

Linux lets only the administrator use a debug probe and its serial port. The package of SEGGER allows the J-Link. For the ST-LINK, the USB port of an ESP32 and the ESP-Prog, the package of Blinkwright for Linux brings rules. If you built it yourself, install them once: **Rules for probes** in *Settings → Tools* or under *Project settings → What it needs*, or

```sh
blinkwright install probe-rules
```

Linux asks for the password of an administrator, in a window of its own or in the terminal. Blinkwright does not see it. The rules give the rights to whoever sits at the computer, and to no one else. They also keep ModemManager, a service of Ubuntu and others, away from the serial ports of all probes, the J-Link too. It takes them for modems, changes their speed and writes to them.

If the system has no `pkexec`, which asks for the password, do the same by hand from the source folder:

```sh
sudo cp assets/linux/70-blinkwright-probes.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules && sudo udevadm trigger
```

### Versions of the nRF Connect SDK

Several versions of Zephyr and of the nRF Connect SDK can stay side by side. *Project settings → Target → Version of Zephyr* chooses the one for this project, and installs others: all releases of the nRF Connect SDK from 2.8.0 and of Zephyr from 4.1.0 on. An SDK takes about 3 GB on the disk and some minutes. If `west.yml` or the settings of VS Code in the project name a version, the page offers it.

```sh
blinkwright sdk                     # all versions, `*` builds this project
blinkwright sdk install ncs-2.9.2   # beside the others, or zephyr-4.4.3
blinkwright sdk use ncs-2.9.2       # `auto` leaves the choice to Blinkwright
```

The project file remembers it as `zephyr` in `[build]`. After a change, the next build begins from the beginning. MCP has `list_zephyr_versions` and `choose_zephyr_version`. Only the user installs an SDK.

Versions that Nordic's own tools installed in `~/ncs` or `/opt/nordic/ncs` are found too. Those that Blinkwright installs have the parts for the nRF chips, Bluetooth, MCUboot and RTT, but not Matter, Thread or Wi-Fi.

### Beginning with a sample

After the choice of a board, a new project can also begin with a sample of Zephyr or of the nRF Connect SDK. Those that name the board come first. The project gets a copy, and remembers the version that the sample came from. Samples that need files beside their folder are left out.

```sh
blinkwright starters --samples "peripheral uart" --for-board nrf54l15dk/nrf54l15/cpuapp
blinkwright new uart --sample nrf/samples/bluetooth/peripheral_uart --zephyr-board nrf54l15dk/nrf54l15/cpuapp
```

MCP has `find_zephyr_samples`, and `create_project` takes `sample`.

### Choosing a board

The coloured label of each line tells what a project for it is built on, such as *STM32 HAL* or *Zephyr*. The same board can be there twice: the NUCLEO-F401RE with ST's HAL, and the Nucleo F401RE of Zephyr. **Framework** above the list shows only one of them, together with *Chips* or *Boards*, and explains each in the menu. If a target has several, the choice made there is already selected on the next page.

If a debug probe or an ESP32 is connected, **Find the connected board** in a new project asks what it is and chooses it, see [Finding a target](#finding-a-target).

Choose the exact board and qualifier, including revisions and emulation modes. You can also type a custom ID. CLI `starters --board zephyr --json` and MCP `check_starter` return these suggestions as `board_ids` when available.

Checks report `detected_version` from local Zephyr and ESP-IDF metadata when available. ESP-IDF automatic build requires an exact match in the literal SUPPORTED_TARGETS list in tools/idf_py_actions/constants.py and a matching soc_caps.h. Missing metadata or a different SDK format can prevent verification. Check `idf.py --list-targets` manually in that case. No SDK code runs during discovery.

The check uses local paths and settings without running SDK scripts. Found tools may still need configuration or compatible versions. Missing tools do not block creation. The JSON report includes vendor links, known download sizes and available install commands.

The last page of a new project lists what the board needs, with sizes. **Install all** brings the compiler, CMake, Ninja, clangd for the help in the editor, STM32CubeProgrammer and, if the project needs them, ST's drivers or the Pico SDK in one step, for your user only. STM32CubeProgrammer has a licence of ST. Its text is shown first, and you can also install only the others. The page notices by itself when a program from a website, such as the J-Link software, is there. Then **Create and build** is ready.

On the command line, `blinkwright install --board nucleo-f446re` does the same. It leaves out STM32CubeProgrammer until you accept its licence: read it with `blinkwright install st-programmer`, and add `--accept-licence`. An assistant cannot accept it over MCP.

`blinkwright install --board emulator` installs all missing managed packages for that starter. The command prints a fresh check. An empty managed list downloads nothing. The report can still show missing external dependencies. `starters --board ID --json` includes the managed package ID, source URL and SHA-256 digest.

### Linux on Arm

On a computer with Linux and an Arm processor, Blinkwright installs the same compilers, CMake, Ninja and SDKs. Three things differ:

- **clangd** comes from the system. **Install** in *Settings → Tools*, or `blinkwright install clangd`, runs `apt`, which asks for your password.
- **STM32CubeProgrammer**, for an ST-LINK, comes from [the website of ST](https://www.st.com/en/development-tools/stm32cubeprog.html), which asks for an account. Get *Linux Arm*, version 2.23 or newer, and install the package in it with `apt`. Blinkwright then finds it.
- **STM32CubeMX and STM32CubeMX2** do not exist for it, see [Any STM32 with CubeMX](#any-stm32-with-cubemx).

### Zephyr and ESP-IDF

*Settings → Packages*, the last page of a new project, `blinkwright install zephyr` and `blinkwright install esp-idf` install them, for you and for all projects. Several versions of Zephyr can be there, and each project names its own. Of several copies of ESP-IDF, you [choose one](#which-copy-of-a-tool-is-used) for all projects.

| | Zephyr 4.5.1 | ESP-IDF 6.1.1 |
| --- | --- | --- |
| Has | `west`, the compiler for Arm chips, and what Nordic's chips need | All compilers for the ESP32 chips, OpenOCD and the Python packages |
| Downloads | About 0.5 GB | About 1.1 GB |
| Space on the disk | 3 GB | 6 GB while it installs, then 5 GB |
| Needs before | Python 3.12, Git and CMake | Python 3.10 |

The drivers of other vendors for Zephyr are left out, because they are large. A project for one of their boards gets them with one button, see [What a project needs](#what-a-project-needs).

Both were installed and built programs on macOS, Windows 11 and Ubuntu 24.04, see the [status](status.md).

Programs of ESP-IDF run without a board in the emulator of Espressif. On Linux, **ESP32 emulator** in *Settings → Tools* and `blinkwright install esp-emulator` install it, 34 MB, together with SDL2 and the other libraries that it needs. The libraries come from the package manager, so Linux asks for your password if one is missing. This works with `apt`, on Debian and Ubuntu. On other systems the message names the libraries. On macOS and Windows, install it with `idf_tools.py install qemu-riscv32 qemu-xtensa`.

What Blinkwright installs is in `~/.blinkwright` on macOS and in `~/.local/share/Blinkwright/tools` on Linux. If version 0.4.0 or older already installed something into `~/.config/Blinkwright/tools` on Linux, that folder stays in use. On macOS it moves out of `~/Library/Application Support/Blinkwright/tools`, and a link stays there. Copies that you installed yourself in a usual place are used too, and *Settings → Packages* marks them as **not installed by Blinkwright**.

On Windows, the tools are in `.blinkwright` in your folder, and the compilers of ESP-IDF in `C:\bw-idf`, because longer paths do not work there. [Decision 24](decisions.md#24-short-folders-for-the-tools-on-windows) has the reason. Zephyr also needs 7-Zip to unpack its compiler. If it is not installed, Blinkwright takes the small official program for that moment.

To install them on your own, use **Open guide** to follow the [Zephyr setup for your OS](https://docs.zephyrproject.org/latest/develop/getting_started/index.html) or the [Espressif Installation Manager guide](https://docs.espressif.com/projects/idf-im-ui/en/latest/). The J-Link software and QEMU use external installers. Creating files alone does not download tools, build, flash or attach to a board.

For an ambiguous output, specify `program = "build/app.elf"` under `[build]` in `blinkwright.toml`. A framework build must supply its application metadata. A failed build blocks programming until a successful build in the current engine. A client timeout stops waiting locally. Inspect the running operation before retrying.

### Which copy of a tool is used

A computer can have several copies of the Arm compiler, CMake, Ninja, clangd and the Pico tools, for example of Homebrew and of STM32CubeIDE. The same is true for ESP-IDF and the Pico SDK. **Version** lists them, and says who brought each one. For programs it is in *Settings → Tools*, and for the two SDKs in *Settings → Packages*:

- **Automatic** takes the one that Blinkwright installed, if there is one, and then the first in the search path. If you have a tool already, you need not install anything.
- **Install** gets the version that Blinkwright was made with. It comes beside the others, and is used from then on. `blinkwright install cmake` does the same.
- **Choose a file**, or **Choose a folder** for an SDK, is for a copy that is not in the list.
- **Remove** deletes a copy of Blinkwright, after a question. An SDK has this button in its own line. If you had chosen this copy, the choice is automatic again.

Zephyr and the nRF Connect SDK have no such choice, because each project names its version, see *Target* in the project settings.

Blinkwright gives orders to programs of others, such as SEGGER's library and OpenOCD, and their updates can change what they do. If nobody has tried Blinkwright with your version yet, *Settings → Tools*, `blinkwright doctor` and the *Output* tell so when you connect. This is only a note, and everything goes on. If something then does not work, try the version that the note names. OpenOCD is also asked at each connection whether it has all commands that Blinkwright needs.

A choice is kept in `settings.toml` in the settings folder, where the command line reads it too. `blinkwright doctor` shows what is used:

```toml
[tools]
compiler = "/opt/homebrew/bin/arm-none-eabi-gcc"
cmake = "/opt/homebrew/bin/cmake"
ninja = "/opt/homebrew/bin/ninja"
clangd = "/opt/homebrew/opt/llvm/bin/clangd"
pico-tools = "/opt/homebrew/bin/picotool"
pico-sdk = "/home/me/pico/pico-sdk"
esp-idf = "/home/me/esp/esp-idf"
```

CMake keeps the first compiler and the first Pico SDK of a build folder. If you choose another one, Blinkwright adds `--fresh` to the next build, and says so in the output. With a CMake older than 3.24, which cannot do that, it asks you to delete the build folder. Values that you gave CMake by hand, outside of the build command, are then lost. For another ESP-IDF, it runs `idf.py fullclean` first. With a makefile, run its `clean` yourself.

## Importing a CubeMX project

Open the folder containing one original `.ioc` file and `CMakeLists.txt`. Review the chip in project settings and choose **Import**. On the command line, inspect first and confirm the reported part number.

```sh
blinkwright cubemx --json
blinkwright cubemx --import STM32F401RE
```

Inspection reads MCU metadata and suggests a build command. Import checks the chip again and creates only `blinkwright.toml`. Neither operation runs the build, launches CubeMX or replaces files. If the part number is ambiguous, review the target in CubeMX. If CMake files are missing, generate them there and reopen the folder. Check the build command and target before building or programming.

### Generating the code again

```sh
blinkwright cubemx --open
blinkwright cubemx --generate
```

The first command opens the `.ioc` file in CubeMX. The second one lets CubeMX write its files again without its window, and lists those that changed. In the window, both are in the menu of the `.ioc` file (right click). Over MCP it is `generate_cubemx`.

**CubeMX removes code outside of `USER CODE BEGIN` and `END`**, and also the `USER CODE` places of features that are switched off. Commit first. The window says how many files are not committed, and `blinkwright changes` shows what is gone.

Blinkwright looks for CubeMX in its usual folders, and in `STM32CubeMX_PATH`. It refuses two projects for which CubeMX would open a dialog or start a download: a CMake project whose name has spaces or special characters, and one whose package of drivers is not installed. CubeMX is stopped after three minutes.

For an `.ioc2` project, the same command, *STM32CubeMX: generate the code again* in the command palette and `generate_cubemx` use STM32CubeMX2 through ST's command `cube`. This works in the folder of the `.ioc2` file and in that of the CMake project. Files that you changed stay as they are, and Blinkwright names the generated ones among them, because they can be too old. Save the project in CubeMX2 first.

### STM32CubeMX2

STM32CubeMX2 writes an `.ioc2` file and one folder for each export. Export for **CMake** there. The window can open the outer folder and then goes to the CMake project by itself. The command line and the MCP server need the folder of the CMake project, and `blinkwright cubemx` in the outer folder names it.

The build uses the preset of CubeMX2, and the import works as above. Descriptions of the registers come with CubeMX2. A project with several configurations has a build profile for each: choose one in the project settings or with `blinkwright profiles --select NAME`.

CubeMX2 keeps a list of its files with their checksums in `.settings/exported-files.json`. *Git* shows a file as changed by CubeMX2 if it is exactly what CubeMX2 has written, and warns if lines of yours were replaced. Your code belongs in `main.c`, which CubeMX2 writes only once, and in files of your own. If you generate in CubeMX2 itself and it finds existing files that differ, let it replace the generated ones. Its command line never replaces them, whatever `--diff` says, and then a new peripheral is not built. Blinkwright therefore exports into an empty folder and brings the result together itself. The export for IAR can be [imported](#importing-a-project-of-another-tool) to debug what IAR has built. The one for Keil, a CMSIS solution, cannot be opened.

## Importing a project of another tool

Open the folder of an STM32CubeIDE, STM32CubeMX (makefile), Keil µVision (`.uvprojx`, `.uvproj`) or IAR (`.ewp`) project. The page *Target* of the project settings offers **Import from**. The dialog shows the configurations, the files that are added and what to check. On the command line:

```sh
blinkwright import                                      # shows what an import writes
blinkwright import --configuration Release --write
blinkwright import --chip GD32L235RB --write            # if the project names only a kind of chips
```

| Project | What an import writes |
| --- | --- |
| STM32CubeIDE | `CMakeLists.txt`, `CMakePresets.json` and `arm-none-eabi.cmake` with the sources, options and linker script of one configuration, and `blinkwright.toml` |
| STM32CubeMX with a makefile | The same. Only needed without `make`, or if you prefer CMake |
| Keil, IAR | The same, and in the folder `gcc` a startup file and a linker script for the free Arm GNU compiler. They have the interrupts and the memory of the project |
| Keil, IAR with *Only debug here* | `blinkwright.toml` with the chip and the program that the other tool goes on building |

No file is replaced, and nothing of the other tool is changed or started. The new `CMakeLists.txt` is separate from the old project: a file that you add later goes into both. Options that are not converted are listed under *Look at these things after the import*.

A project of Keil or IAR changes its compiler with the import, so test it again on the board. `printf` goes through the function of your program that sends each letter: `__io_putchar`, `fputc`, or `__write` of IAR. If there is none, it prints nothing. What cannot be translated is listed: compiled libraries, files in assembly, variables at fixed addresses. If the import cannot build it at all, it tells the reason, and sets only what debugging needs. If you have a licence and want to keep the other compiler:

```sh
blinkwright import --debug-only --write
```

If a folder has projects of several tools, the one that can be built here comes first. Older versions of STM32CubeIDE wrote a `sysmem.c` that newer compilers refuse. The new `CMakeLists.txt` adds the missing header, and the file stays as it is.

## Projects with a makefile

Open the folder that has the makefile, and build. No build command is needed.

- If the makefile names a compiler in a folder that is not on this computer, the build uses the one of Blinkwright, for example with `make GCC_PATH=`. The makefile stays as it is. A makefile of STM32CubeMX compiles several files at once.
- After the build, code assistance, `blinkwright build-plan` and the [code analysis](#misra-c) know how each file is compiled. For that, Blinkwright writes `compile_commands.json` beside the program, or into `build`.
- The program is searched in `build`, `_build`, `bin`, `out`, `output`, `Debug`, `Release` and beside the makefile. If there are several, choose one under *Project settings → Build and start*.
- If the first target only lists the others, set the build command there too, for example `make all`.
- Makefiles of Nordic's nRF5 SDK lie in a folder such as `pca10056/blank/armgcc`. Open that one. The SDK must be where the makefile expects it. Not tried yet with a complete SDK.
- Windows has no `make`, and a build then says so. There, import a makefile of STM32CubeMX for CMake, or install `make`, for example with MSYS2.

## Viewing files

Use the preview control above a Markdown, .hex, .ihex, .ld or GNU ld .map source tab. Intel HEX shows addresses, gaps and the first bytes of each segment after validation. A click on a segment, or **Go to address**, shows its record in the source. If records are damaged, the view lists them with the reason. Markdown loads no external resources. The memory of a linker script has [its own editor](#memory-of-a-linker-script). Editor changes support Undo and follow your auto-save setting.

```sh
blinkwright preview firmware.hex
blinkwright preview firmware.hex --address 0x08004000
blinkwright preview memory.ld --json
blinkwright preview memory.ld --set-aside FLASH BOOT 32K start    # room for a bootloader, the program moves up
blinkwright preview memory.ld --set-aside FLASH CONFIG 16K end     # room for settings
blinkwright preview memory.ld --resize BOOT 64K                    # the neighbour gives or gets the difference
blinkwright preview memory.ld --give-back BOOT
blinkwright preview memory.ld --region FLASH 0x08004000 496K
blinkwright preview memory.ld --reserve BOOT 0x08000000 16K
blinkwright preview memory.ld --heap-stack 1K 2K
blinkwright preview build/firmware.map --json
```

### Memory of a linker script

Open it with *Project settings → Memory*, **Project → Memory…** or the button **Memory regions** above the script. One bar shows each memory of the chip, and a click on a part changes its size.

| Button | What it does |
| --- | --- |
| **Space for a bootloader** | Keeps the start of the flash free. The program moves up |
| **Space for settings** | Keeps the end of the flash free |
| **Keep a part free** | The same at the end of the RAM |
| **Change size** | The neighbour gives or gets the difference |
| **Give back** | Removes a space, and its neighbour grows again |
| **Heap and stack** | Sizes of both, also in the scripts of CubeMX |
| **Exact values** | Address and size as you type them. Nothing else moves |

Type a size such as `16 KB`, move the slider or choose a usual size. **Afterwards** shows the result before anything changes. A warning appears if the program starts at another address, so that something has to start it there, and if the space would be erased together with a part of the program. The size of these blocks is known only for the STM32F2 and F4 and three small F0. The change goes into the open editor, where Undo works.

MCP `preview_file` takes the same as `"set_aside":{"region":"FLASH","name":"BOOT","size":"32K","side":"start"}`, `"resize":{"name":"BOOT","size":"64K"}` and `"give_back":"BOOT"`. Each line of `MEMORY` needs one number for ORIGIN and one for LENGTH. Change calculated values in the source.

For a script in a project with blinkwright.toml, exact STM32F031K6, STM32F401CC, STM32F401CE, STM32F401RE, STM32F407VG and STM32F446RE targets supply FLASH and RAM limits. Additional named regions such as BOOT or CONFIG are mapped when they intersect a reviewed bank. An edit cannot move a mapped region outside all known banks or overlap another region. The preview shows each assigned region, total assigned bytes per bank and exact unassigned gaps. JSON includes the bank origin, size, assigned bytes and gap ranges. A bank with an out-of-range region has no allocation summary until the region is repaired. Regions outside the reviewed ranges and unknown targets have unknown device limits.

The allocated ranges describe the MEMORY declarations, and the build log reports actual linked section usage. An explicitly declared BOOT or CONFIG region reserves address space from other MEMORY regions, but the section script determines how the linker uses it. Moving FLASH requires separate bootloader and vector handling. Editing the region alone cannot configure boot behavior. New STM32 templates also enforce FLASH and RAM bounds and alignment in GNU ld and print memory usage on each link. Older scripts are left unchanged.

The edit commands print the complete proposed script and leave the original intact. After applying a change that frees part of a bank, use **Keep an exact range free** in the memory editor or the `--reserve` command to declare an unassigned range such as BOOT. The draft adds a MEMORY region with `(!a)` attributes and GNU ld assertions for overlap with the existing regions and the bank bounds when known. This disallows automatic allocation of allocatable sections to the new region. An explicit section mapping can still use it, so review the section script and the generated map. MCP accepts either a `region` or `reserve` object with string fields `name`, `origin` and `length`.

### Placing data in RAM

Open the [memory editor](#memory-of-a-linker-script). **Back** or Escape returns to the overview, **Show the script** has the changed lines, and **Done** closes it.

The STM32F407VG starter uses 1024 KiB of FLASH, 128 KiB of regular RAM and a separate 64 KiB CCMRAM bank at 0x10000000. The layout follows STM32CubeF4 1.29.0, `Projects/STM32F4-Discovery/Templates_LL/STM32CubeIDE/STM32F407VGTX_FLASH.ld`. Keep DMA buffers in regular RAM. CCMRAM is only accessible by the CPU, as described in [ST RM0090, section 2.1](https://www.st.com/resource/en/reference_manual/dm00031020-stm32f10x-microcontrollers-stmicroelectronics.pdf#page=59). The separate QEMU demo retains its original linker script.

**Split** takes a multiple of eight bytes from the end of RAM and gives it a new region name such as RAM2. The total capacity stays the same and the initial stack pointer moves down. **Place variables** chooses a writable destination for each whole section. Startup copies initialized variables (`.data`) from FLASH, then clears zero-initialized variables (`.bss`). The heap and stack stay in the original RAM region. Keep both sections in regular RAM if peripherals need access to those variables. Rebuild and inspect the map after changes.

For example, in a new `stm32f407vg` project, run each command separately and apply the first proposed script before requesting the second.

```sh
blinkwright preview memory.ld --split-ram RAM2 8K
blinkwright preview memory.ld --place RAM2 CCMRAM
```

The first argument to `--place` is the run region for `.data`, the second for `.bss`. Use `--place RAM RAM` to return both to regular RAM. MCP `preview_file` takes one edit per request, for example `"split_ram":{"name":"RAM2","length":"8K"}` or `"place":{"data":"RAM2","bss":"CCMRAM"}`. The placement preview lists the current destinations and allowed targets. These actions require a matching reviewed STM32 project and supported starter sections. Use the source editor for custom mappings.

### Custom sections

In a supported STM32 starter, open **Memory regions → Add a section**. Choose a unique name and a destination. Copy the example declaration into the appropriate C file and adapt the type and length. Only the exact section name matches.

```c
__attribute__((section(".samples"), used)) unsigned samples[32];
__attribute__((section(".lookup"), used)) const unsigned lookup[] = {12, 34};
```

Place `.samples` in RAM. The linker marks it NOLOAD. Startup skips these bytes, so fill the buffer before reading it and omit C initializers. Keep DMA buffers out of CCMRAM. Place `.lookup` in FLASH for initialized constants. Rebuild and check the map. **Edit** moves an existing rule between RAM regions or removes it. Remove the matching attribute when deleting a rule. Changing storage type requires removing the rule and reviewing the declaration first.

```sh
blinkwright preview memory.ld --section .samples RAM
blinkwright preview memory.ld --section .lookup FLASH
blinkwright preview memory.ld --remove-section .samples
```

MCP accepts `"section":{"name":".samples","region":"RAM"}` or `"remove_section":".samples"`. CLI and MCP return drafts and leave files unchanged.

### Build options for existing STM32 starters

Open **CMakeLists.txt → Build options**, or choose **Project → Build Options…**. The dialog has three pages: Compiler, Linker and Output files. Auto uses Og for Debug and O2 for Release. Other optimization choices apply to both profiles. Choose Full debug information for source debugging. Warnings as errors can stop builds on driver warnings. Link-time optimization (LTO) applies at compile and link time. Define macros as space-separated names or assignments. Use comma-separated project-relative header folders in search order.

**Review changes** lists each changed setting with its old and new value. **Show CMake changes** adds the changed lines. If a setting cannot be used, the page with that setting opens. Back or Escape keeps entries. Apply updates the editor with Undo. Save and rebuild to refresh `compile_commands.json`. Previewing never runs CMake. Custom build blocks require direct source editing.

```sh
blinkwright preview CMakeLists.txt
blinkwright preview CMakeLists.txt --compiler '{"optimization":"Os","debug":"g1","warnings":"extra","lto":true,"defines":["LED=1"],"includes":["include","lib/sensors"]}'
blinkwright preview CMakeLists.txt --compiler '{"gc_sections":true,"nano":true,"c_heap":true,"libraries":["m"],"hex":false,"bin_fill":"FF","export_name":"app-1.0"}'
```

MCP `preview_file` accepts the same object under `compiler`. Omitted fields keep their values. Supplied lists replace previous lists. Use `[]` to clear one. Optimization accepts default, Og, O0, O1, O2, O3 or Os. Debug accepts g0, g1 or g3. Warnings accept basic, extra or strict.

**Linker** settings:

| Setting | Field | What it does |
| --- | --- | --- |
| Remove unused code | `gc_sections` | Compiles each function and variable into its own section and drops the unused ones. New HAL starters turn it on |
| Link-time optimization | `lto` | Optimizes across files |
| Small C library | `nano` | Uses newlib-nano |
| Decimals in printf | `float_printf` | Lets newlib-nano print `%f`. Needs `nano` |
| C library heap | `c_heap` | Defines the symbol `end` after `.bss`, which printf and malloc need to link. New STM32 projects turn it on. In older ones, turn it on here. Nothing stops this heap from growing into the stack, and it ignores the size of a **Heap and stack** reservation. If `.bss` is in another region, the heap is there too |
| Libraries | `libraries` | Names without `-l`, for example `m` |
| More linker options | `linker_flags` | Each starts with `-Wl,`. Options with a setting of their own, and those that replace the linker script or the output, are refused |

**Output files** settings:

| Setting | Field | What it does |
| --- | --- | --- |
| Intel HEX, Binary (BIN) | `hex`, `bin` | Which files each build writes next to the ELF file |
| Fill gaps in BIN with | `bin_fill` | `00` or `FF`, for the space between sections |
| File name | `export_name` | Name of both files without extension. The ELF and map files keep theirs |
| Linker map | `map` | `off`, `on` or `cross` for a map with cross-references. Firmware size needs a map for regions and files |
| Memory use in the build output | `memory_usage` | The linker prints how full each region is |

Debugging and Upload use the ELF file and need none of these. Files that a build no longer writes stay in the build folder until you delete them. The review names them. If CMakeLists.txt has its own map or `objcopy` rules, the output settings are locked and the other pages still work.

### Build commands

**Project → Build Commands…** shows what **Build** runs, in order: your programs before the build, the build command, your programs after it, and the variables that Blinkwright sets. **Compiler** shows the call for each source file, beginning with the open one, and **Linker** the last call. **Copy command** copies it as it runs. Nothing is executed.

```sh
blinkwright build-plan            # steps, files and the linker call
blinkwright build-plan main.c     # also the compiler call of files with this text in their path
```

The steps are always current. The compiler and linker calls come from the last build of the selected program, and a note says when the build files are newer. They need CMake with `CMAKE_EXPORT_COMPILE_COMMANDS`, which the starters turn on, and the linker call needs Ninja. MCP `build_plan` returns the same, but names only the program of your own hooks, because their arguments can hold secrets.

### Export firmware

**Project → Export Firmware…** writes the built program as HEX, BIN or both. It works for every project with an ELF file, not only for starters, and does not change the build files.

```sh
blinkwright export                                # export/<project>.hex
blinkwright export release/app.hex release/app.bin --fill FF
blinkwright export app.hex --program build/other.elf
```

The files hold what **Upload** writes: the program, the images in `extra` and the bootloader of a Zephyr build. HEX keeps the addresses. BIN does not, so note the address that is shown. If parts lie more than 64 MiB apart, such as the settings of an nRF52 and its flash, only HEX is possible. The window says which files it replaces, the command line replaces them, and MCP `export_firmware` refuses unless `replace` is true. Nothing is built, so build first. For an ESP32 use the files of ESP-IDF, or `idf.py merge-bin`.

To export after each build of a project that is not a starter, add the command as a program after the build, with the full path of `blinkwright`.

### Firmware size

After a successful build the status bar shows how full the memory regions are. Click it, or choose **Project → Firmware Size…**, to see each region with its free space and the change since the previous different build in this window. The list shows the largest functions, variables and constants, or the files they come from. Type to filter. From 90% on, a region is shown as a warning.

```sh
blinkwright size                            # the program of the project
blinkwright size build/release/firmware.elf --top 20
blinkwright size --json
blinkwright changes                         # changed files, and their cost in flash and RAM
```

After a build of an earlier commit on this computer, `size` also shows the difference to it, in JSON as `since_commit`.

MCP `firmware_size` returns the same report with up to `limit` files and symbols. No request builds the project.

The sizes come from the ELF file. Regions and files come from the GNU ld map next to it with the same name. A map that does not match the sections of the ELF file is refused, and the report says so. Start values of variables count in flash and in RAM. Heap and stack count as RAM only if the linker reserves them, and are shown as reserved. The RAM in use while the program runs is not known. On an ESP32, code that runs from RAM counts in its `iram` region, but not in the RAM total. With link-time optimization the linker no longer knows the source files.

### Stack by call path

**Firmware Size → Stack** shows how much stack the program can need, without running it. Each line is a place where a stack begins: the start of the program, an interrupt, or a function that nothing calls directly, such as a task or a callback. Click it to see the deepest path of calls, with the bytes that each function has in use at its call.

```sh
blinkwright size --stack                    # the ten deepest, the start first
blinkwright size --stack --top 30 --json
```

A **+** means *at least*. The analysis names the reason: a call through a pointer, a function that calls itself, an array whose size is known only at run time, or code without a name, such as the ROM of an ESP32. An interrupt comes on top of what runs, together with the 32 bytes that a Cortex-M saves, or 104 in a program that uses the floating point unit. On RISC-V the function of the interrupt saves them itself, so they are part of its number. Interrupts with a higher priority can come on top of others. To see the real use of one run, use **stack --measure**.

This reads the machine code of the ELF file. It works for programs with function names for Arm Cortex-M and for RISC-V with 32 bits, such as those for an ESP32-C3 or C6, also for libraries without debug information. It does not work for Xtensa, so not for an ESP32 or ESP32-S3. MCP `stack_by_call_path` returns the same.

### Heap and stack reservations

In a Blinkwright STM32 starter, or with a script of CubeMX, open the [memory editor](#memory-of-a-linker-script) and choose **Heap and stack**. Enter the heap first and the stack second. Sizes accept decimal bytes, hexadecimal, K or M. Use multiples of eight bytes and a nonzero stack. A zero heap skips the heap reservation. Reopen the dialog to resize the reservations. Apply updates the editor with Undo and checks for external edits. The CLI prints the draft. MCP `preview_file` accepts `"heap_stack":{"heap":"1K","stack":"2K"}` as an alternative to other edit or pagination options.

The editor recognizes the original starter sections and intact generated reservations. It leaves custom section layouts to the source editor. The linker places `.bw_heap` after static RAM data and `.bw_stack` at the top of RAM. Both use NOLOAD. An assertion catches static data growing into the stack reservation at link time. Rebuild to verify the result. The symbols `__bw_heap_start`, `__bw_heap_end` and `__bw_stack_limit` expose the boundaries. Allocator integration and runtime overflow protection remain the firmware's responsibility.

### Reading a linker map

Open a GNU ld .map file and select **Linker map**. It shows how full each memory is, including the first values in flash that are copied to RAM, and then the sections, the largest first. Empty sections and those for the debugger are folded. **Details** shows the addresses, and where a section is loaded from. Region names are matches by address containment. Overlapping regions can have more than one match. Known debug metadata is excluded from that matching. The map describes a previous link. **Compare with another** takes a newer map and shows what grew, shrank, is new or is gone.

While a program is stopped in the debugger, the view also shows how much of the stack and the heap it has in use. The same numbers come from `blinkwright stack` and `blinkwright heap`.

The bars count the union of execution ranges fully contained in each region. Overlays count once and overlapping ranges are flagged. The JSON fields `run_bytes` and `uncovered_bytes` describe this coverage. An uncovered address can still hold a load image or be unavailable because of alignment. GNU ld can report 100% RAM when the stack reaches the highest address even with a gap below it. Use the map to inspect the individual sections.

Heap and stack counts use named sections (`.bw_heap`, `.heap`, `.Heap`, `.bw_stack`, `.stack`, `.Stack`, `.stack_dummy`). A Cube-style `._user_heap_stack` is reported separately as a combined size. A zero count means no matching bytes were found. Runtime usage and symbol-only reservations cannot be inferred from these counts.

```sh
blinkwright preview build/firmware.map --json
blinkwright preview build/firmware.map --compare build/release/firmware.map
```

MCP `preview_file` accepts a workspace-relative `compare` path to the second map. Use the returned `next_offset` with `offset` and an optional `limit` (up to 100 blocks) for larger previews. The original source and map files are preserved.

Select a binary image in the workspace or use **View bytes on disk** on any file. The read-only viewer shows offsets, hex and ASCII, 256 bytes at a time. Use Previous, Next, Refresh or Go to offset. Changes in a text editor appear here only after saving. Unknown file types with NUL bytes or invalid UTF-8 also open as bytes.

```sh
blinkwright bytes build/firmware.elf --offset 0x100
blinkwright bytes image.bin --offset 256 --json
blinkwright bytes image.bin --find 'DE AD BE EF'
blinkwright bytes image.bin --compare other.bin --offset 0x100
```

Offsets are positions in the file. ELF sections and Intel HEX records are not decoded by this command. JSON includes offset, file size and a byte array. The MCP observer accepts workspace-relative paths with forward slashes and these extensions only: .bin, .elf, .axf, .o, .obj, .a, .uf2 and .img.

Enter an exact hex pattern in the binary viewer and select **Find next** to search from the current offset. A search covers up to 16 MiB of start positions with enough lookahead to match across the boundary. Continue with the next offset to find overlapping matches or search larger files. The **Compare** control compares matching file offsets in 256-byte pages, including bytes present in only one file. Use Previous and Next to inspect further pages. MCP provides `find_binary` and `compare_binary_pages` for the same operations.

The file menu opens .ioc, .ewp, .eww, .uvprojx and .uvmpw in their own application, such as **Open in STM32CubeMX**. **Open with another application** chooses one and keeps the choice. Save changes first. Without a choice, the operating system decides. Normal clicks open text in the editor.

## Finding a target

**Find the connected board** is in *Project settings → Target*, and on the first page of a new project while a probe is connected. It asks all probes at the same time, only reads, and the programs on the boards go on.

```sh
blinkwright find-target
```

- A Nucleo or Discovery board tells its name through its ST-LINK, if STM32CubeProgrammer is installed. Then board and chip are exact.
- An ESP32 on its own USB port tells its chip. This needs OpenOCD, which comes with ESP-IDF. Behind an ESP-Prog it is not recognised.
- Behind any other probe, a chip tells at least its core, and an STM32 or a chip of Nordic also its family. An RP2040 behind a J-Link is exact, because there is only one. Otherwise, the list shows what it can be, and you choose the exact one from the print on the chip.
- A probe that a debug session uses is left alone.

MCP has `find_targets`.

Use `blinkwright chips 401CC --sources` to see which local catalogs contributed each name. With `--json`, plain queries return strings while `--sources` returns names and their sources, including version and build metadata when available. Hover a chip in project settings to read its metadata summary. This search uses installed files and does not connect to a board.

Search for a package, reference or core with `blinkwright chips UFQFPN48 --sources --json`, in the chip picker in project settings or with MCP `list_chips`. The catalog returns the parent part number and its available CubeMX variants (up to 32 per part, 8 cores per variant). Ambiguous or missing sizes stay unknown. Neither memory totals nor package matches select a linker script. A new project shows the same names. A chip without a generator is for a project that exists: open its folder, and the chip is written into its settings.

- STM32CubeMX supplies visible STM32 part numbers from `db/mcu/families.xml` and the database release from `db/package.xml` when available. Set `STM32CUBEMX_DB` to the absolute path of the catalog for a custom installation. Missing, malformed or oversized databases (over 16 MiB) are skipped.
- Zephyr supplies Nordic SoC variants from the workspace under `zephyr/soc/nordic` and its numeric version from `zephyr/VERSION`. Use the board picker for Zephyr projects. A package name such as `nRF52832_QFAA` may differ from the J-Link device spelling.
- ESP-IDF headers under `components/soc` identify known families present locally, including possible preview targets. The numeric SDK version comes from `esp_idf_version.h`. A build target is reported when it is also on the local stable target list. Check the active SDK with `idf.py --list-targets` before building.
- Built-in names and starter targets are always available. The optional J-Link library adds its device names and library version.

The `source_versions` field associates each known version with its source. `build_starters` lists available generators and their required SDK versions where pinned. `sdk_build_targets` lists targets declared by the installed SDK. Check starter requirements and run a build to establish that the local toolchain works. For the six reviewed STM32 parts, `starter_layout` gives the core and exact memory bank ranges used by the templates. Discrepancies preserve the original CubeMX variants and flag differences from the reviewed regions or duplicate reference records.

The `core_targets` field lists exact J-Link device names reported by the installed library, for example `STM32H745ZI_M4` and `STM32H745ZI_M7`. In project settings search for the full core name and select its exact device entry when using J-Link. The same name can be set as `chip` in the project file. This selects the vendor device name for one connection. Simultaneous multicore debugging and physical verification of these core combinations remain open.

The `hardware_evidence` field contains historical results from the reviewed hardware registry bundled with Blinkwright. The exact chip spelling, board, probe, date, tested Blinkwright version and separate flash and debug checks accompany each record. Failed, skipped and missing checks retain their original meaning. See [the hardware registry](hardware.md) for all recorded results.

Results are suggestions. Verify the exact device, memory layout and selected tool support independently. The engine reads its environment at startup.

## Local build hooks

Under **Project Settings → Build and start**, add the commands to run before a build and after a successful one, one per line, such as `python3 generate.py`. They run from top to bottom. Put what contains spaces in quotes. `&&`, `|`, `>` and `;` work only in a terminal: add another command instead. **Allow these commands** stores them for this project on this computer and writes the full path of each program. Until then nothing new runs. **Edit as text** shows them as JSON, with `cwd`, `timeout_seconds` and `on_failure`.

The command line takes this JSON: one array of arguments, or an ordered array of program objects. The first element of each `args` array must be an absolute executable path (.exe on Windows). Each following element is one literal argument. For scripts choose an interpreter as the program. Only enable scripts you have reviewed, including after changing branches. Do not put credentials in the fields. Local settings are plain text and the CLI shows the arguments.

```sh
blinkwright hooks --before '["/usr/bin/python3","generate.py"]' --after '["/usr/bin/python3","report.py"]'
blinkwright hooks --before '[{"args":["/usr/bin/python3","generate.py"],"cwd":"scripts","timeout_seconds":30},{"args":["/usr/bin/python3","validate.py"]}]'
blinkwright hooks
blinkwright hooks --clear
```

These settings live in the user configuration directory, keyed by canonical project folder. Authorization persists if the folder contents change. Opening a project does not execute hooks. Blinkwright builds run the before programs in order, then the build command, then the after programs in order following a successful build. Each program inherits the build environment and BLINKWRIGHT_PROJECT. The optional working directory `cwd` is relative to the project folder, or an explicitly approved absolute directory. The optional `timeout_seconds` ranges from 1 to 3600 and defaults to 120.

Failure stops the sequence by default. Setting `on_failure` to `"continue-stage"` runs the remaining programs within that stage and still fails the build. Pre-build failure prevents the build command, and any hook failure prevents automatic flashing. Cancellation stops the sequence. Check for detached processes after cancellation. A separate flash command does not run hooks. Review the normal build command and project files too. Builds execute project code. MCP reports activation and counts without exposing commands or arguments.

## Build profiles of Zephyr

A profile is a build beside the standard one: for another board, or as release or debug. Each has its own folder `build-<name>`, so none begins anew when you go back to it. In the window, **Project → Build Profiles…** adds and removes them, and the board in the title bar switches between them.

```bash
blinkwright profiles add release --kind release
blinkwright profiles add small --board nrf52833dk/nrf52833
blinkwright profiles use release     # build, write and debug this one from now on
blinkwright profiles                 # all of them, with a star at the chosen one
blinkwright profiles use standard
blinkwright profiles remove small    # with its folder. Files that you changed stay
```

They stand in `blinkwright.toml`:

```toml
[build]
profile = "release"           # the chosen one. Without this line, the standard build

[[profile]]
name = "release"
options = ["release.conf"]    # after prj.conf, so they win

[[profile]]
name = "small"
board = "nrf52833dk/nrf52833"
options = ["small.conf"]
overlays = ["small.overlay"]  # after those that Zephyr takes by itself
probe = "jlink"               # if this board has another probe
```

`chip` names the chip if the build does not tell the right one. If the project has a `prj_release.conf`, a new profile `release` gets `suffix = "release"` instead of a file of its own, and Zephyr takes all files with that ending, as with its `FILE_SUFFIX`. What you change in **Build Options…** while a profile is chosen goes into the last file of its `options`, and the other builds stay as they are. For another board, a new profile adds `boards/<board>.overlay` if there is an `app.overlay`, or Zephyr would use that one for the other board too. All builds share `sysbuild/mcuboot.overlay`. Before each build, its marked part gets the partitions of the chosen profile.

A project with a build command of its own knows no profiles. The command is not needed for sysbuild: if `sysbuild.conf` switches something on, such as MCUboot, Blinkwright adds `--sysbuild`.

## Existing CMake build profiles

*Project settings → Build and start* lists visible build presets with an explicit configure preset in the project's `CMakePresets.json`. Select the desired profile and confirm the workspace-relative ELF or AXF path. The build command and program path are saved together. The suggested path uses the current image name and a literal preset binary directory when known. A profile with a nested output directory cannot reuse the parent profile's image, and the parent profile cannot use an image from that nested directory.

```sh
blinkwright profiles --json
blinkwright profiles --select release --program build/release/firmware.elf
blinkwright build
```

MCP `list_build_profiles` is read-only. `select_build_profile` requires Modify permission and, for CMake, an explicit program path. Finish active builds and disconnect a debug target before changing profiles. The current engine requires a successful build after a changed selection before programming. Review any extra firmware images. Preset includes, user presets, inherited build pairs and dynamic binary directories still need manual configuration.

## Static analysis

**Problems → Analyze**, **Project → Analyze the Source**, `blinkwright analyze` and MCP `analyze_code` look for mistakes with clang-tidy, which comes with LLVM (`brew install llvm`). Build the project once before, with CMake, because the analysis reads how the compiler was called. It changes nothing and needs no chip.

```bash
blinkwright analyze                 # all own files
blinkwright analyze src/motor.c     # only these
```

- Without a file `.clang-tidy`, Blinkwright uses the groups `clang-analyzer`, `bugprone` and `cert`, without the rules that complain about normal firmware, such as registers at fixed addresses. With a `.clang-tidy` in the project or above it, only that file counts.
- Folders of vendors such as `Drivers` and `Middlewares`, and generated files, are left out. Name a file to check it anyway.
- A file that Clang cannot read is listed as not checked. Clang does not know the Xtensa cores of the ESP32, S2 and S3.
- The command ends with 1 if it found something or could not check a file.
- The group `cert` has some rules of CERT C. This is no proof that a program follows CERT C.

### MISRA C

**Problems → MISRA C**, **Project → Check MISRA C Rules**, `blinkwright analyze --misra` and MCP `analyze_code` with `misra` check rules of MISRA C with [Cppcheck](https://cppcheck.sourceforge.io) (`brew install cppcheck`). It needs version 2.18 or later: 2.19 and 2.23 were tried, and the 2.13 of Ubuntu 24.04 is too old. On Windows, the one of the official installer is taken before any other. It also needs Python.

**It is off at first**, because most projects do not need it. Switch it on for a project in *Project settings → Code analysis* or with `blinkwright misra --check on`. Only then do the window and its menus show it. It begins with the *essential* rules, 38 whose violations are nearly always mistakes. This selection is our own and not from MISRA. *All* adds the rules about style.

The button beside it, **Project → Choose MISRA C Rules…**, `blinkwright misra` and MCP `misra_rules` and `choose_misra_rules` show the rules and switch each one on or off:

```bash
blinkwright misra --check on            # or off
blinkwright misra --profile all         # or essential
blinkwright misra                       # all rules, on or off
blinkwright misra --off 8.7 11.4        # these no longer count
blinkwright misra --on 15.5
blinkwright misra --edition 2012        # or 2023, 2025
```

The choice is saved in `blinkwright.toml`, so all who work on the project have the same one:

```toml
[analysis]
misra_check = true
misra_profile = "all"
misra = "2025"
misra_off = ["8.7", "11.4"]
```

- Of the 201 rules of MISRA C:2025, 157 are checked, some only in part. Of the 200 rules of 2012 with its amendments and of 2023, it is 158. The directives are not checked. **This is no proof that a program follows MISRA C.** That needs a commercial tool and a person who judges the exceptions.
- Findings in generated files are left out, and their number is shown: what CubeMX writes without places for your code, and the startup file and the HAL configuration of our starters. Name such a file to see them.
- A project that chose rules or an edition before the switch existed keeps checking them.
- Rule 15.5 is off in the edition of 2025, because this edition leaves it to the project.
- Cppcheck does not know 8.18 and 8.19, which are new in 2025. Blinkwright checks these two itself, by the structure of the text.
- One exception is a comment above the line, with the name in brackets behind the finding: `// cppcheck-suppress misra-c2012-11.4`. More of them go into `misra-suppressions.txt` in the project, in the format of Cppcheck. This file does not count for 8.18 and 8.19.
- The descriptions are our own, because the texts of the rules belong to MISRA. If you have bought them, put them into `misra-rules.txt` in the project, in the format that Cppcheck describes for `--rule-texts`.
- If the `cppcheck` that is found is Cppcheck Premium, its own MISRA check is asked. This was not tried.

### Compiler analysis

For new STM32 projects select a profile with **+ analysis**, pass `new --analyze` or set MCP creation option `analyze` to true. This sets the default for the CMake cache option `BLINKWRIGHT_ANALYZE`. Reconfigure with `cmake --preset debug -DBLINKWRIGHT_ANALYZE=ON` to enable it in an existing build of this template. GCC checks src/main.c with -fanalyzer and additional warnings. Use a compiler with analyzer support. Other translation units, MISRA C and CERT C checks are outside this profile.

## Deep folders on Windows

Most programs for Windows take no path with 260 letters or more, so a build can fail in a deep folder. The output then says so. If a setting of Windows helps, which is so for STM32 and ESP32, *Problems* and *Output* show **Allow long paths**. Windows asks for an administrator, the setting holds for the whole computer, and the project is built again. `blinkwright allow-long-paths` does the same. For Zephyr, and in the deepest folders, only a shorter folder helps. [Decision 24](decisions.md#24-short-folders-for-the-tools-on-windows) has what was tried.

MCP has no tool for it, because it changes the computer and not the project.

## Cancelling a build

Use **Project → Cancel Build**, the square button during a local build, or `blinkwright cancel-build` from another terminal in the project. The command acknowledges the request. Wait for the original build to finish before starting a replacement. A build goes on if you close the window, and the window shows it again, also if another program began it. A cancelled build returns a failure exit code and its JSON report contains `"cancelled": true`. Automatic debugging and programming stop at that point. On Unix, cancellation stops waiting for output from detached processes. Detached tools may keep changing build files. Check that they have finished and rebuild successfully before flashing.

The engine can stop a compiler process group on Unix or request termination of the Windows process tree. Independently detached tools may survive. The command only targets builds. It never interrupts the IDE's flash operation. Keep flashing outside custom build commands.

## Everyday editing

On Windows and Linux, use Ctrl where macOS has Cmd. All of these are also in the menu or in **Go to File or Command** (Cmd-P).

| Function | Keys |
| --- | --- |
| Go to definition | F12, or Cmd and a click |
| Back to the last place, and forward | Ctrl-- and Ctrl-Shift--. On Windows and Linux also Alt-Left and Alt-Right |
| Functions of this file | Cmd-Alt-O |
| Who calls this function | Shift-Alt-H |
| All uses of a name, rename it everywhere | Shift-F12, F2 |
| Functions, variables and types of the project | Cmd-Shift-O |
| Comment or uncomment lines | Cmd-/ |
| Duplicate lines | Cmd-D |
| Move lines | Alt-Up, Alt-Down |
| Fold or unfold this block | Cmd-Alt-[ |
| Correct the problem in this line | Cmd-. or **Fix** in the list of problems |
| Search, replace in the project | Cmd-Shift-F, Cmd-Shift-H |
| Two files side by side, or one | Cmd-\\ or **Open to the side** in the menu of a file |
| Terminal, and back to the file | Alt-F12 or Ctrl-` |

The arrows at the left of the open files, and the side buttons of a mouse, also go back and forward, for example after *Go to definition* or a click in a list. In the terminal, Alt with an arrow belongs to the shell.

The button **ƒ** at the right of the open files shows the name of the function in which the cursor is. A click lists all functions of a C or C++ file. Type a part of a name to filter, and click to go there. **Search** beside the files and *Go to File or Command* also find functions, variables and types of the project by name. These come from clangd, which first needs a moment to read the project.

**Who Calls This Function** lists the functions that call the one at the cursor, with the lines of the calls. If the cursor is not on the name of a function, it means the one around it. Click a line to see the call, or the name to go to that function, and ask again there to go further up. The handler of an interrupt, a task or a callback has no call by name. Then the list shows only places that pass on or keep its address, if clangd names them. The menu of the right mouse button has this too, with *All Uses of This Name* and *Rename Everywhere*.

**Replace in the project** shows each change before it is made. The cross leaves out a line or a file. Open files are changed in the editor, where Undo works. Files that are not open are changed on disk, and the window asks before.

Corrections come from clangd. Only those that change the open file are offered.

A suggested function is written with its parameters, and the first one is selected. Type its value, and go to the next with Tab. After the last one, Tab goes behind the call. Only the name is written where the function is passed on, such as after `&`, or where its parentheses are there already.

A problem in the text is explained when the pointer rests on it for a moment. The explanation goes away when you type or click. *Problems* lists all of them, together with those of the last build. These move with their line while you edit, and disappear when you change it, until the next build tells whether it is right.

The port and the speed above the serial text can be changed while the port is open. It then opens again with them, and the program on the board goes on. Some seconds after the last window or command of the project has ended, the port is free for other programs.

With two files on screen, commands mean the one with the coloured line. A click on the other one changes this.

The terminal starts your shell in the folder of the project. In it, copy and paste are Cmd-C and Cmd-V on macOS, and Ctrl-Shift-C and Ctrl-Shift-V elsewhere. Another project ends the shell and what runs in it. In the app and in a package, the command `blinkwright` works in this terminal without an installation. If you have installed one yourself, yours is used.

## Recovery copies

With history enabled, after a typing pause the editor writes plain text copies beside the local project history. After a crash, the text is back in the editor when the project opens. It is not saved, and an undo shows the text of the file. A window leaves alone what another open window still has. If the file has changed since then, for example by a checkout, the copy only waits in its folder. **File → Show Recovery Copies** reveals the folder. After a crash, compare the copy with the source and copy back the edits you want. Older copies stay until you remove them. A normal save or explicit discard removes the current editor's copy. The last keystrokes before a crash may be missing. Treat the recovery folder as private source code.

## The project file

`blinkwright.toml` in the project folder has what Blinkwright cannot find by itself. The window and `blinkwright init` write it, and keep your comments. Each line can be left out. This example has all of them, most with the value that counts without the line:

```toml
[project]
name = "motor-control"

[target]
chip = "STM32F407VG"
board = ""                    # Zephyr's name of the board, such as nrf52dk/nrf52832
registers = ""                # an SVD file, if not the one of the manufacturer
flash_loader = ""             # ST's loader for a flash memory beside the chip

[debug]
probe = "auto"                # emulator, jlink, stlink, or one probe such as jlink:260112345
interface = "swd"             # or jtag
speed_khz = 4000
under_reset = false           # connect while the reset pin is held
share_probe = false           # let other programs use the ST-LINK too
keep_radio = false            # interrupts go on at a breakpoint
port = "auto"                 # serial port of the board, such as COM3
baud = 115200
format = "8N1"                # data bits, parity and stop bits
swo = false                   # text over the SWO pin in every session
core_clock_hz = 0             # speed of the core, if the program does not tell it
stop_at = "main"              # where a new session waits. Empty: before the first instruction
watch = ["motor.speed_rpm"]   # the Live Watch

[[debug.groups]]              # registers that you want to see together
name = "PWM"
registers = ["TIM2.CR1", "TIM2.CCR1"]

[build]
command = ""                  # found in most projects
program = ""                  # the ELF file that the build makes
extra = []                    # more ELF or HEX files to write before it, such as a bootloader
zephyr = ""                   # version of Zephyr or of Nordic's SDK, such as ncs-2.9.1
profile = ""                  # the chosen one of [[profile]]

[[profile]]                   # one build of a Zephyr project beside the standard one
name = "release"
board = ""                    # these three: empty for those of the project
chip = ""
probe = ""
suffix = ""                   # release takes prj_release.conf instead of prj.conf
options = ["release.conf"]
overlays = []

[analysis]
misra_check = false
misra_profile = "all"         # or essential
misra = "2025"                # or 2012, 2023
misra_off = ["8.7"]
misra_on = []
```

More about [the choice of the output](#zephyr-and-esp-idf), [a flash memory beside the chip](#zephyr-and-esp32), [sharing an ST-LINK](#sharing-an-st-link), [the SWO pin](#the-swo-pin), [the radio](#the-radio-at-a-breakpoint), [profiles](#build-profiles-of-zephyr) and [MISRA C](#misra-c). What belongs to this computer and not to the project, such as [commands before a build](#local-build-hooks), stands in the settings of the user.

## Command line

`blinkwright <command> --help` explains each command. All of them find the project from the current folder, or with `-C <folder>`. With `--json` the result is JSON. The exit code is 0 for success and 1 for a failure.

```text
blinkwright starters [--board ID]           List templates or check local tools
blinkwright starters --find <words>         Chips and boards of all manufacturers
blinkwright starters --zephyr <words>       Boards of Zephyr and the nRF Connect SDK
blinkwright starters --samples <words> [--for-board ID]   Samples of the installed SDKs
blinkwright new <name> --board <id> [--sdk ID | --drivers VERSION]   Create a new child folder
blinkwright new <name> --sample <id> --zephyr-board <id>
blinkwright sdk [use <id> | install <version>]   Versions of Zephyr for this project
blinkwright needs [--install [--accept-licence]]   What this project needs, and install what is missing
blinkwright lock [save|check|cache|restore|pause|resume]   Keep build versions for this project
blinkwright archives [save|check|install <id> <folder>]    List packages or work with one archive
blinkwright packages [remove <id>]          Installed packages with their size, and delete one
blinkwright init [--chip <name> | --board <name>] [--probe <id>] [--interface swd|jtag] [--speed <kHz>]
                 [--port <p>] [--baud <n>] [--format <f>] [--build <command>] [--program <file>]    What is left out stays
blinkwright doctor                          Which programs are installed, their versions, and which of these nobody tried
blinkwright install --board ID              Install what this chip or board still needs
blinkwright install [tool]...               Download the missing ones: compiler, cmake, ninja, clangd. Only by name: `llvm`, `st-programmer`, `stlink-server`, `zephyr`, `zephyr-compilers`, `esp-idf`, `pico-sdk`, `pico-tools`, ST's drivers such as `cube-f4`, and on Linux `esp-emulator` and `probe-rules`
blinkwright probes
blinkwright find-target                     Which boards and chips are connected
blinkwright allow-long-paths                Windows: let compilers use deep folders, asks for an administrator
blinkwright chips [text] [--sources]
blinkwright loaders
blinkwright config [words]
blinkwright devices [words]
blinkwright devices set DEVICE.PROPERTY=VALUE... [--try]
blinkwright devices find WORDS              Parts for I2C and SPI that Zephyr has a driver for
blinkwright devices add PART --on BUS --at ADDRESS [--select PIN] [--name NAME] [--set PROPERTY=VALUE]... [--try]
blinkwright partitions                      How the flash of a Zephyr project is divided
blinkwright partitions set NAME=SIZE[@ADDRESS]... [--try]
blinkwright partitions add NAME SIZE [--memory MEMORY] [--try]
blinkwright partitions remove NAME | divide [--memory MEMORY] | reset [--try]
blinkwright config set NAME=VALUE... [--try]
blinkwright check-zephyr                    Mistakes in prj.conf and overlays, without a build
blinkwright new-board NAME --from ID        A board of your own, as a copy of another one
blinkwright new-board NAME --chip CHIP [--title <text>] [--console-tx <pin>] [--console-rx <pin>] [--led <pin> [--led-high]]
                 [--button <pin>] [--crystal] [--converter] [--bootloader]    The same from a chip of Nordic
blinkwright boards [text]                   Boards of Zephyr, for init --board
blinkwright ports                           Serial ports
blinkwright import [--file <file>] [--configuration <name>] [--chip <name>] [--debug-only] [--write]
                                            A project of STM32CubeIDE, Keil or IAR. Writes only with --write
blinkwright cubemx [--import <chip> | --generate | --open]    A folder of STM32CubeMX
blinkwright drivers [--use <version> | --family <name> [--install <version>]]    Version of ST's drivers
blinkwright update [--install]              Look for a newer version of Blinkwright

blinkwright build
blinkwright build-plan [text]               What a build runs, and the calls of compiler and linker
blinkwright export [file.hex|file.bin]... [--fill 00|FF] [--program <file>]
blinkwright size [file.elf] [--top <n>]     Flash and RAM by region, file and symbol
blinkwright size --stack [file.elf]         Deepest path of calls and its stack, without running
blinkwright changes                         Files changed since the last commit, with their cost
blinkwright identify                        The commit of the program on the connected chip
blinkwright profiles [add <name> | use <name> | remove <name>]    Builds of a Zephyr project
blinkwright profiles --select <preset> [--program <file>]    Presets of CMake
blinkwright hooks [--before <json>] [--after <json>] [--clear]    Programs that run before and after a build
blinkwright analyze [<file>...] [--misra]   Mistakes in the source, without a chip
blinkwright misra [--check on|off] [--profile essential|all] [--edition <year>] [--on <rule>...] [--off <rule>...]
blinkwright preview <file>                  Markdown, an Intel HEX file, a linker script or a linker map
blinkwright bytes <file> [--offset <n>] [--find <bytes>] [--compare <file>]
blinkwright images                          Programs of a Zephyr build, and who can sign an update
blinkwright images prepare | new-key | nearby | device | send [--port <p> | --bluetooth <name>] [--file <file>] [--try]
                                            Update a device without a probe
blinkwright tests [new | run]               Tests of a Zephyr project
blinkwright cancel-build                    Request cancellation of this project’s build, tests or update of a device
blinkwright debug [--no-build]              Build, write to the chip, stop at main
blinkwright flash [--no-build]              Build, write to the chip, start without debugging
blinkwright erase [--confirm <chip>]        Empty the whole flash of an STM32, a Nordic chip or an ESP32. Shows first what is lost
blinkwright attach                          Connect without disturbing the program
blinkwright detach
blinkwright status
blinkwright actions                         Who did what to the chip lately
blinkwright state save crash.bwstate        Keep all that is known about the halted chip
blinkwright state open crash.bwstate        Look at it later without the chip. `detach` ends it

blinkwright test-board [--record <hardware.toml> --setup <name> --board <name>]    Try every function on the board

blinkwright run [--wait [--seconds <s>]]    With a time, fails if the program does not stop in it
blinkwright halt
blinkwright step [over|into|out|instruction]
blinkwright run-to <file>:<line> [--seconds <s>]
blinkwright reset [--halt] [--exact]       Start again. --exact: see "The line of a crash"
blinkwright break add <file>:<line>... [--if <condition>] [--skip <n>] [--print <text>]    Fails if a line has no code or the probe refuses it, and sets no breakpoint there
blinkwright break data <expression> [--on change|write|read|any] [--if ...] [--skip ...] [--print ...]
blinkwright break remove <file>:<line>|<variable>... | list | clear    `list` also tells how many places are free

blinkwright assembly [function|address]     Instructions, mixed with the source
blinkwright stack
blinkwright stack --measure | --use         How full the stack is, and its highest use
blinkwright threads [<name>|<address>|running]    Threads of FreeRTOS, Zephyr or ThreadX. A name looks at that one
blinkwright radio on|off                    Keep the radio alive at a breakpoint, with a J-Link
blinkwright cores [<number>]                Where each core of the chip stands. A number looks at that one
blinkwright objects                         Queues, semaphores, mutexes and timers, and who waits for them
blinkwright heap                            How full the heap is, who has each block, and whether it is damaged
blinkwright options                         Option bytes and protection of an STM32
blinkwright options set <name>=<value>...   Shows what a change of a real STM32 would do
blinkwright timing [--seconds <s>]          Where the time goes: functions, interrupts, sleep. Over the SWO pin
blinkwright timeline [<variable>...] [--seconds <s>] [--most <n>]
                                            Interrupts, tasks, messages and variables on one axis of time
blinkwright accesses <variable>... [--on write|read|any] [--seconds <s>] [--most <n>]
                                            Each access to up to four variables, with value and line
blinkwright locals [--frame <n>] [--format hex|binary]
blinkwright get <expression>... [--format hex|binary]
blinkwright set <expression> <value>
blinkwright watch <expression>... [--rate <Hz>] [--seconds <s>]      CSV
blinkwright registers
blinkwright memory read <address> [length] [--output <file>]
blinkwright memory variables <address> [length] [--format hex|binary]    The variables in it, with members and elements
blinkwright memory write <address> <bytes>
blinkwright memory find <address> <length> <bytes>
blinkwright memory fill <address> <length> [hex-bytes]   Repeat a pattern such as 0123AB, default 00
blinkwright memory compare [<address> <file>]    The compiled program without an address
blinkwright peripheral list
blinkwright peripheral read <peripheral>[.<register>]
blinkwright peripheral find <text>          Registers by a part of their name or description
blinkwright peripheral explain <code>       What `TIM2->CR1`, `TIM_CR1_CEN` or `NRF_TIMER1->CC[0]` means
blinkwright peripheral write <peripheral>.<register>[.<field>] <value>
blinkwright log [--send <text>] [--seconds <s>]   Text from the program over RTT, and from breakpoints that print. `--send` gives it a line first
blinkwright serial [--port <p>] [--baud <n>] [--format <f>] [--reset] [--seconds <s>]   Text over a serial port, both ways
blinkwright serial --close                  Close the port for everybody, so that other programs can use it
blinkwright mcp [--allow observe|control|modify]
blinkwright guide [topic]                   How to go about usual tasks, written for AI assistants
blinkwright skill [install [--replace] | remove]    Teach AI assistants, see [AI assistants](#ai-assistants)
blinkwright add-to-path                     Mac: let every terminal find this command
```

In the debugger's **Memory** view, **Find next** looks ahead up to 2 MiB and stops at the first match. The command `memory find` and the MCP tool `find_in_memory` search the requested range (up to 16 MiB). The engine keeps the first 1,000 matches. The command line shows all of these. MCP shows the first 100 and counts the remaining saved matches in `left_out`. If the range goes beyond the memory, the search ends there and keeps its matches: the command line says so beside them, and MCP in `memory_ends_at`. If the chip stops answering, the search reports an error. Check the probe and its cable, then try again.

`memory read <address> <length> --output <file>` replaces a regular file only after the entire range was read. A link stays, and the file that it names is replaced. Another name of the same file, a hard link, keeps the old content. A file without the right to write is refused. If the folder takes no new file, the old one is written in place after everything was read. A pipe or a device such as `/dev/stdout` gets the bytes while they are read. A disconnected client stops further reads between blocks. A failed `memory fill` can leave part of the range changed. Read it back before trying again.

For `memory compare <address> <file>`, choose a file of at most 16 MiB. A failed read interrupts the comparison even if earlier bytes matched.

Example for an automated test:

```bash
blinkwright debug && blinkwright run
blinkwright get motor.state --json
```

### Zephyr and ESP32

Blinkwright recognises both kinds of projects and uses the tools of the installed framework. No script has to run first. `blinkwright doctor` shows which installation it found.

```bash
blinkwright init --board nrf52840dk/nrf52840     # Zephyr: the board tells the chip
blinkwright debug

blinkwright init --chip ESP32-C3                 # ESP-IDF
blinkwright debug                                # with a debug probe
blinkwright flash && blinkwright serial --reset  # with a serial port only
```

To debug an ESP32:

| Chip | What to connect |
| --- | --- |
| ESP32-C3, C5, C6, C61, H2, P4, S3 | A USB cable to the port of the chip itself. Boards with two ports mark it USB, the other one UART or COM |
| ESP32, ESP32-S2, ESP32-C2 | An ESP-Prog or a J-Link at the JTAG pins. An ST-LINK does not work |

| JTAG pins | TCK | TMS | TDI | TDO |
| --- | --- | --- | --- | --- |
| ESP32 | GPIO13 | GPIO14 | GPIO12 | GPIO15 |
| ESP32-S2 | GPIO39 | GPIO42 | GPIO41 | GPIO40 |
| ESP32-C2 | GPIO6 | GPIO4 | GPIO5 | GPIO7 |

On Windows, OpenOCD reaches a J-Link only with the driver WinUSB. Many J-Links use SEGGER's own driver there. In SEGGER's J-Link Configurator, right-click the J-Link, choose *Configure*, and set *USB Driver (Windows)* to *WinUSB*.

GPIO12 of an ESP32 also chooses the voltage of its flash when the chip starts. If a probe holds it high in that moment, a board with 3.3 V flash starts again and again, and its serial port shows `boot:0x33` in place of `boot:0x13`. Disconnect the wire of TDI, reset the board, and connect the wire again while the program runs. Do the same each time that you switch the board on. If the wire was there at the start, the connection can also be lost while you debug.

A program that uses these pins, or the USB pins of the chip, ends the connection. Live values and text over RTT stop the program of an ESP32, S2 or S3 for about 0.05 seconds each time, because only the core itself can read its memory there. Blinkwright then lets it run three times as long, so the values come at most about four times per second, also if you choose more. An ESP32-C6 stops only when Blinkwright reads its flash, for about 0.03 seconds each time: a few times when it connects, and more often if you compare the program or open the flash as memory.

While an original ESP32 starts or writes to its flash, it cannot read its flash for a moment. If you stop it right then, Blinkwright does not show the content of the flash and says why. Let the program run on, and try again.

Without a board, `probe = "emulator"` runs a program for the ESP32, ESP32-C3 or ESP32-S3 on this computer. An S3 needs `CONFIG_ESP_CONSOLE_SECONDARY_NONE=y` for this, because the emulator has no USB port.

After a crash, `serial` adds the place in the source to each address:

```text
MEPC    : 0x42006bde  RA      : 0x42006c1c
--- 0x42006bde: write_to at main/hello_world_main.c:7
--- 0x42006c1c: app_main at main/hello_world_main.c:18
```

The port and its speed are `port` and `baud` under `[debug]` in `blinkwright.toml`. `format` there has the data bits, the parity and the stop bits, such as `7E1`. Without it, it is `8N1`. The window has both in the menu of the speed. A bootloader or a SoftDevice goes into `extra = ["softdevice.hex"]` under `[build]`. Nothing is written if a file is missing or two parts use the same address. A Zephyr project with a `sysbuild.conf` that switches on MCUboot needs no `extra`: its MCUboot and the program with its header are found by themselves.

The options of a Zephyr or ESP-IDF project are in *Build Options…* of the window. On the command line, `blinkwright config` shows those that the project sets, `blinkwright config shell stack` finds all with these words, and `blinkwright config set MAIN_STACK_SIZE=2048 --try` shows what a change would do. Without `--try` it is saved, in `prj.conf` or `sdkconfig`. A value that the system would not accept is refused with the reason. The project must have been built once.

`blinkwright devices set uart0.pin:UART_TX=P0.11` moves a signal to another pin. For an STM32 only the pins that ST allows are accepted. On chips of Nordic nearly every pin can do everything, but some, like the nRF54L15, have limits that Blinkwright does not check yet. For other vendors, write the pins in the overlay.

A sensor or another part is connected at its bus, such as with **Connect a part to i2c0**, or on the command line:

```bash
blinkwright devices find bme280
blinkwright devices add bosch,bme280 --on i2c0 --at 0x76
blinkwright devices add bosch,bme280 --on spi2 --at 1 --select P0.21 --set spi-max-frequency=1000000
```

The address is in the datasheet of the part. On SPI it is the number of the select pin, and `--select` adds a new one. The driver also needs options such as `I2C` and `SENSOR`. The window turns them on when it saves, and the command line prints the command for it.

The devices of a Zephyr board are in **Project → Devices and Pins…**. On the command line, `blinkwright devices` shows those that are on, and `blinkwright devices uart` or `blinkwright devices PA5` all with this name or pin. `blinkwright devices set spi1.status=okay uart0.current-speed=9600 --try` shows whether a change is possible and what it conflicts with. Without `--try` it is saved in `app.overlay`, or in the overlay that the project already uses. Values are `okay` or `disabled` for the status, `y` or `n` for a switch, numbers, a text, or references like `"led0.gpios=&gpio0 13 1"`. The project must have been built once.

The partitions of the flash of a Zephyr project are in **Project → Memory…**, or on the command line:

```bash
blinkwright partitions                        # what the last build has
blinkwright partitions set storage=64K --try  # the two slots of the program share what is left
blinkwright partitions add files 128K
blinkwright partitions set storage=32K@0x175000 # exactly there, and nothing else moves
blinkwright partitions reset                  # as the board has it
```

A name can leave out the end `_partition`. Sizes grow to whole blocks that the chip can erase. The changes stand in one marked part of the overlay, which Blinkwright writes anew each time, so write your own lines outside of it. If the project builds MCUboot through sysbuild, `sysbuild/mcuboot.overlay` gets the same part, and the next build begins from nothing once, or MCUboot would keep its old partitions. A chip that has MCUboot already needs the new one, and settings that move are lost. `partitions divide` gives an empty flash the usual partitions, if all of its blocks have the same size. The STM32F2 and F4 have blocks of 16, 64 and 128 KB, so there each partition needs its own size. Partitions that contain others, as for TF-M, can only be looked at. Nordic's Partition Manager ignores all of this, and Blinkwright says so.

If a part of the program lies in a flash memory beside an STM32, ST's programmer needs a loader for it. Choose it in *Project settings → External flash*, or set `flash_loader = "N25Q128A_STM32F746G-DISCO"` under `[target]`. `blinkwright loaders` lists those of ST for the family of the chip. The name of a `.stldr` file, seen from the project folder, works too. A loader drives the pins of the board in its name, so it fits only the same wiring. Before anything is written, Blinkwright checks the family, the kind of memory, and whether all parts fit. It uses the loader only for files that need it. Each write erases whole sectors, so other data in the same sector is lost. A J-Link ignores this setting and uses SEGGER's loaders.

### Programs of a build, and who can update a device

A Zephyr project with a `sysbuild.conf` can build more than one program: a bootloader, and those for other cores. **Project → Programs of the Build…** shows them, and so does the command line:

```bash
blinkwright images            # each program with its files, size and version
blinkwright images new-key    # a key of your own that signs updates
```

Without a key of your own, MCUboot signs with one that everybody can download, so anybody could put a program on your device. `new-key` writes `keys/signing.pem`, names it in `sysbuild.conf`, and keeps it out of Git. It never replaces a key. Keep a copy in a safe place: without it, nobody can update devices that have your bootloader. Devices with the old bootloader need the new one once.

The small RISC-V core of an nRF54L gets its program together with the main one. The compiler for Arm cannot build it, so *Project settings → What it needs* offers the *Zephyr compilers* if they are missing. They are about 315 MB to download and need up to 2.7 GB. On a Mac with an Intel processor, and for a Zephyr that asks for an SDK before version 1, install the Zephyr SDK with the toolchain for RISC-V instead. The main program has to start the small core. If it does not, the build says so, and which line does it.

A program for a core with a debug port of its own, such as the network core of an nRF5340, is shown, but Blinkwright cannot write it yet. MCP has `list_images` and `create_signing_key`.

### Update a device without a probe

A device with MCUboot and a program of Zephyr takes a new version over its serial port or over Bluetooth. **Project → Update a Device…** does all of it, and so does the command line:

```bash
blinkwright images prepare           # adds MCUboot and MCUmgr to the options, once
blinkwright images send              # sends the update of the last build
blinkwright images send --try        # only until the next restart
blinkwright images device            # which programs the device has
blinkwright images device --keep     # keep the one that runs

blinkwright images prepare --bluetooth         # for updates over Bluetooth
blinkwright images nearby                      # the devices that are near
blinkwright images send --bluetooth <device>   # its name or its number
```

1. `prepare` adds the missing lines to `prj.conf` and `sysbuild.conf`. Build, and write the program once with a debug probe.
2. Change the program and its version, and build again. The version stands in the file `VERSION` of the project.
3. `send` compares both programs, sends the new one, restarts the device and asks it what runs. It is done only when the device names the new program. If that never starts, MCUboot goes back to the old one.

If you write a program with the debug probe while an update is on trial or waiting, Blinkwright cancels that update and says so. Else MCUboot would start another program than the one just written.

`--port` and `--baud` choose the serial port. Without them, it is that of the project or the only one on USB. If the port is open in Blinkwright, it is closed meanwhile and opened again. `blinkwright cancel-build` stops an update before the device restarts. The board needs `zephyr,uart-mcumgr` in its devicetree, which says on which port the device listens.

For updates over Bluetooth, the program must already let others connect: it needs `CONFIG_BT_PERIPHERAL=y`, and code that makes it visible, also again after each connection. Zephyr's sample `peripheral_nus` does so only once after its start, and is then found no more until the next one. `prepare --bluetooth` adds the rest. Anybody near can then send a program that is signed with the right key, so [make one of your own](#programs-of-a-build-and-who-can-update-a-device). `--bluetooth` also works with `images device`. If the connection is lost, Blinkwright connects again and goes on from there. If that fails five times in a row, the old program stays, and the next `send` goes on unless the device was restarted. 170 kB take about half a minute. If it is lost often, as with a computer that uses one radio for Wi-Fi and Bluetooth, choose `prepare --bluetooth` again, build, and write the program once with a probe: 0.5.0 and older did not add the two options with `TIMEOUT=400`. A program with `CONFIG_BT_SMP=y` answers only after pairing in the settings of the system. It also needs `CONFIG_SETTINGS=y`, `CONFIG_BT_SETTINGS=y` and a call of `settings_load()` after `bt_enable()`. Else it forgets the pairing at each restart, also at that of the update: Blinkwright then cannot ask which program runs, and does not confirm it. Paired devices were tried only with Windows.

macOS asks once whether Blinkwright may use Bluetooth. A terminal often has no such permission, and then `blinkwright` says so. Open the project in the window, and the command line uses the permission of the window.

MCP has `prepare_updates`, `list_bluetooth`, `update_device`, `list_device_images` and `keep_device_image`.

### Tests of a Zephyr project

**Project → Tests…** lists the tests of a project, writes a first one, runs them and leads to the line where one failed. The command line does the same with Twister, Zephyr's own program for tests:

```bash
blinkwright tests                          # the tests, and the board that would run them
blinkwright tests new                      # a small test in tests/first, to begin with
blinkwright tests run                      # all of them
blinkwright tests run --board mps2/an521/cpu0 app.first
```

- **They run on this computer.** If the board of the project is not emulated by QEMU, they run on an emulated one with an Arm chip, and Blinkwright says which. For another board that you name, the tests are only built.
- **Or on the board of the project.** `blinkwright tests run --device`, or **Connected board** on the page, writes each test to the chip with the debug probe and reads its serial port. The board keeps the last test, so upload your program again. If the board has several serial ports, `--port` or the project settings name the one of the program. Zephyr 4.4 or newer can do this, and an ESP32 not yet.
- **Nothing that ran is no success.** If all tests were left out or only built, the command ends with 1, as if one had failed.
- The first run installs the Python packages that Twister needs into Blinkwright's own folder. Zephyr itself stays as it is.
- All logs are in `twister-out`, which Git ignores. `blinkwright cancel-build` stops the tests, and so does the end of the program that started them.
- `native_sim` works only on Linux.

MCP has `list_tests`, `run_tests` and `create_test`.

### Raspberry Pi Pico

A project belongs to the Pico SDK if its `CMakeLists.txt` includes `pico_sdk_import.cmake`. The last page of a new project installs the SDK, and so do *Settings → Packages* and `blinkwright install pico-sdk`. This gets version 2.3.1 with its libraries, 19 MB, but without BTstack. For Bluetooth, clone the SDK with its submodules instead. The driver for the radio of the W boards has a licence of its own, `lib/cyw43-driver/LICENSE.RP`, which allows its use with chips of Raspberry Pi.

With the SDK come Raspberry Pi's own builds of `picotool` and `pioasm`, about 2 MB. Without them, the SDK compiles both for your computer, which needs a second compiler. `blinkwright install pico-tools` gets them for an SDK that you have already, from version 2.0.0 to 2.3.1. If you have several, choose one in *Settings → Tools*, see [Which copy of a tool is used](#which-copy-of-a-tool-is-used).

The SDK that Blinkwright installed is used first, and you can [choose another copy](#which-copy-of-a-tool-is-used). Blinkwright finds yours through `PICO_SDK_PATH`, in the folder of Raspberry Pi's extension for VS Code, and as `pico-sdk` or `pico-sdk-…` in the home folder, `~/pico` and `~/opt`.

```bash
blinkwright new blink --board pico2     # or pico, or another one of `starters --find rp2040`
blinkwright boards pimoroni             # all boards of the SDK
blinkwright flash                       # writes over USB with picotool
```

- `target.board` in `blinkwright.toml` chooses the board (`PICO_BOARD`), and with it the chip and its registers. If it changes, CMake starts anew. Without it, the project decides itself.
- *Upload* and `flash` use `picotool` and need no probe. Hold the button BOOTSEL while you connect the board. A program that uses USB for `printf`, such as that of the starter, goes there by itself. If `debug.probe` names a probe, that one writes instead.
- Windows has no driver for `picotool` and the RP2040. Blinkwright then copies the program to the drive `RPI-RP2` of the board, so you need neither a driver nor Zadig. `picotool` still mentions them in the output.
- Debugging needs a J-Link. The Debug Probe of Raspberry Pi is not supported yet.
- `blinkwright reset --halt` stops an RP2040 before the loader of the program, which switches the flash on. Until it has run, the chip reads wrong bytes there, and `blinkwright memory compare` tells differences that do not exist.
- The LED of a Pico W and Pico 2 W hangs on its radio, so the starter only prints there.

#### Both cores of an RP2040

A J-Link debugs both cores in one session, without a setting. They halt and run together, and a breakpoint or a watched variable stops both, whichever core comes by. Blinkwright then shows the core that stopped.

- **In the window**, *Cores* on the right of the editor shows where each core stands. A click looks at that one: its functions, variables and registers. *Cores* is there only if the program has started the second core.
- **On the command line**, `blinkwright cores` lists them, and `blinkwright cores 1` chooses one. **Over MCP** it is `read_cores` and `select_core`.
- **A step belongs to the core that is shown.** For a single instruction the others stand still. To step over a function, they run too, so that nobody waits for them in vain.
- **The other core stops up to 15 ms later.** So it took in six tries, because Blinkwright has to see the first stop and then halts the other one. Do not use it to compare exact times.
- *Restart* begins with the first core. The second one waits until the program starts it again.
- If the program itself resets the second core, as `multicore_reset_core1` does, that core loses its breakpoints. Blinkwright notices it and sets them again, but the core runs without them for a moment.
- *Measure* in the call stack looks at the stack of the core that is shown.
- While the program is halted, the chip also stops its timer, so that a `sleep_ms` goes on as if nothing had happened.

If the second core cannot be reached, the first one is debugged alone, and the output tells why. To debug only the second one, set `target.chip` to `RP2040_M0_1` and attach to the running program.

Debugging and writing through a J-Link and the upload over USB were tried with a Raspberry Pi Pico on Windows and macOS, both cores only on macOS, and all of it on a Raspberry Pi 4 with Linux. The RP2350 was not tried.

### Building with LLVM

`blinkwright install llvm`, or *Settings → Tools*, downloads Arm's LLVM compiler (Arm Toolchain for Embedded). It is optional, and no other command downloads it. On macOS the package has 755 MB and needs 2.3 GB.

Each build gets its folder in the variable `ARM_LLVM_BIN`, unless you have set this variable yourself. It is not in the search path, because its `clang` could be mistaken for the one of the computer. A project with CMake uses it with a toolchain file such as this one, in place of `arm-none-eabi.cmake`. Delete the `build` folder after the change.

```cmake
# arm-llvm.cmake
set(CMAKE_SYSTEM_NAME Generic)
set(CMAKE_SYSTEM_PROCESSOR arm)
find_program(CMAKE_C_COMPILER clang PATHS "$ENV{ARM_LLVM_BIN}" NO_DEFAULT_PATH REQUIRED)
set(CMAKE_C_COMPILER_TARGET arm-none-eabi)
set(CMAKE_TRY_COMPILE_TARGET_TYPE STATIC_LIBRARY)
```

A warning that `--specs=nosys.specs` is not used does no harm. This option belongs to GCC, so remove it if the project keeps to LLVM. The size view, the use of the stack and the debugger work as with GCC. The map of LLVM's linker does not name the memory regions, so Blinkwright reads them from the linker script in `build.ninja`. They are missing if the script calculates its numbers or the build has several scripts.

### Threads

FreeRTOS and ThreadX need no preparation. A Zephyr program needs these lines in `prj.conf`:

```text
CONFIG_DEBUG_THREAD_INFO=y
CONFIG_THREAD_STACK_INFO=y
CONFIG_INIT_STACKS=y
```

The first one gives the list, the second one the size of each stack, and the last one its highest use.

**Can need** tells how much of its stack a thread can use by the deepest calls of its code, together with the registers that are saved when another thread runs. A **+** means *at least*, for the reasons in [Stack by call path](#stack-by-call-path). It is red if the stack is smaller, also if the thread has not needed that much yet. `blinkwright threads` marks this with `!`, and MCP `read_threads` has `needed` and `needs_more`. For Xtensa the column stays empty.

*Queues, semaphores, timers* in the same tab, and `blinkwright objects`, show who holds a mutex and which threads wait. FreeRTOS keeps no list of its queues and semaphores. They are found if a global or static variable has the handle, if they were named with `vQueueAddToRegistry`, or if a task waits for them.

### The heap

*Heap* in the window, `blinkwright heap` and MCP `read_heap` show the memory that the program has taken, while it is halted. They know `heap_1`, `heap_2`, `heap_4` and `heap_5` of FreeRTOS, and `malloc` of newlib and newlib-nano. The program needs no change for that. For each block they show the task, the queue or the variable that has it. A block without an owner is only reached through other memory, or was lost.

If a program writes past the end of a block, it destroys the size of the next one. Then the heap is shown as damaged, with the block before that place. The blocks behind it cannot be read any more. The heaps of Zephyr, ThreadX and ESP-IDF are not shown here.

`heap_5` shows its used blocks only if the table for `vPortDefineHeapRegions` is a global or static variable.

### Option bytes and protection of an STM32

**Debug → Read the Option Bytes…**, `blinkwright options` and the MCP tool `read_option_bytes` show the read protection, the write protection of the flash, the brown-out level and the settings for watchdog and boot, with what each value means. The program can go on running. The descriptions come from STM32CubeProgrammer or STM32CubeIDE on this computer.

To tell some variants of the STM32H7 apart, a register would have to be written first. Blinkwright does not do that, and says that some are missing.

STM32CubeProgrammer changes the option bytes of all STM32, with an ST-LINK or a J-Link. An emulated chip has none.

[hardware.md](hardware.md) tells on which boards this was tried.

| Family | Supply, watchdogs, resets | Write protection | Read protection |
| --- | --- | --- | --- |
| F0, F2, F3, F4, F7, G0, G4, C0, L0, L1, L4, U0, WB, WL | Yes | Yes, except some L0 and L1 | Yes, without an active boot lock |
| L5, U3, U5, WBA | Yes | Yes, if it is not locked | Yes, if TrustZone is off and no OEM key is set |
| H5, G5 | Yes, as long as the product state is *Open* | No | No |
| H7, C5, V8, WL4 | Yes | Some | No |
| F1 | Yes | Some | No |
| WB0, WL3, N6, MP1, MP2 | No | No | No |

On an STM32G0B1 and G0C1, the levels `BORR_LEV` and `BORF_LEV` are only shown, because ST's program has their names the wrong way round.

```
blinkwright options set BOR_LEV=0                      Shows what would happen, and a code
blinkwright options set BOR_LEV=0 --confirm <code>     Does it, and reads all of them again
```

The plan shows the old and the new values, what the change does, and how to go back. The code is valid only for this change of these option bytes. If the chip erases its flash, `--erase` is needed too. In the window, **Change** beside an option leads to the same plan.

Only options that are known to be reversible can be changed: the read protection between level 0 and 1, the write protection, the brown-out level, the watchdogs and the resets in Stop, Standby and Shutdown. Options for the start, TrustZone, passwords and debug pins are never changed, because a mistake there can lock the chip. Protection level 2 locks a chip for ever, so it is always refused. An assistant can ask for a change over MCP, but only you [say yes](#ai-assistants).

Two things are different with a J-Link:

- STM32CubeProgrammer uses a library of SEGGER, which can update the firmware of the probe. The plan tells you if that may happen. Do not pull the cable then.
- While the chip has read protection, only this protection can be changed. An ST-LINK can change the others too.

If a sector of an STM32F4 is write-protected, `flash` and `erase` refuse and change nothing, until you take the protection away. The library of SEGGER would remove it without a word.

### Sharing an ST-LINK

Only one program can hold an ST-LINK. To look at the same chip with STM32CubeProgrammer or STM32CubeMonitor while you debug, choose the ST-LINK under *Project settings → Debug probe* and switch on *Share the ST-LINK*, or write it into `blinkwright.toml`:

```toml
[debug]
share_probe = true
```

- It needs the *ST-LINK server* of ST. Install it in *Settings → Tools* or with `blinkwright install stlink-server`. It has a licence of ST, which you read and accept first. Blinkwright starts it, and it listens only on your computer.
- The other program must share too: in STM32CubeProgrammer switch *Shared* on, or add `shared` behind `-c port=SWD`.
- If another program shares the probe already, Blinkwright finds that by itself, also without the setting. It keeps the speed of the other program and leaves its breakpoints alone.
- While another program is connected, Blinkwright writes neither programs nor option bytes of an STM32. Disconnect the other one for that.
- All programs see the same core: if one stops it, it is stopped for all.
- An ST-LINK/V2-1 has room for ten programs. Those that were ended by force still count until its cable is pulled.

### The SWO pin

With a J-Link or an ST-LINK, a Cortex-M3 or newer can send text and its timing over one pin, without stopping. Connect SWO of the chip to the probe. The boards of ST have this connection already.

| Chip | Pin |
| --- | --- |
| STM32 | PB3 |
| nRF52832 | P0.18 |
| nRF52833, nRF52840 | P1.00 |

`timing` uses it only while it measures. With `swo = true` under `[debug]` in `blinkwright.toml` it is on in every session, and text that the program writes with `ITM_SendChar` appears in the log. The speed of the core comes from `SystemCoreClock`. A program without this variable needs `core_clock_hz = 64000000` under `[debug]`.

A chip can keep only a few of these messages until the pin has sent them. If several interrupts come at the same moment, `timing` misses some, and their number is too low. It then tells how many gaps there were. To see them all, use `timeline`.

`accesses`, and *Accesses* in the window, record each access to up to four numbers of 1, 2 or 4 bytes. Unlike the Live Watch, which looks at a variable from time to time, this misses no value unless it tells of gaps. For writes it also shows the function and the line. Reads come without them, because the chip could not send so much. It needs a Cortex-M3, M4 or M7, and shares the units of the chip with what stops at a variable. It and `timing` end each other. If the program changes the speed of its core, the record begins anew.

`timeline`, and *Timeline* in the window, show on one axis when interrupts ran, which task of FreeRTOS, Zephyr or ThreadX had the core, what the program printed over SWO, and what it wrote to some variables. The task needs one of the four units, so three variables are left. In the window, scroll sideways to look at earlier events, and point at one to see its time. After a gap the task is unknown until the next change, so nothing is shown there. The time of an interrupt includes more important ones inside of it. All times go in steps of 64 cycles of the core, so that the messages are short and those of several interrupts at the same moment fit. An interrupt within one step takes `less than` this. How long it takes to the cycle, `timing` tells. A Cortex-M7 has no such steps: its times are exact to the cycle, but if two interrupts come together, a gap takes the place of one of them.

### The radio at a breakpoint

A breakpoint stops the whole core, and a Bluetooth connection is lost after a few seconds. With this switched on, only the program stops, and its radio and all other interrupts go on:

```bash
blinkwright radio on      # then build, and start debugging again
blinkwright radio off
```

In the window, it is under *Project settings → Build and start* once a J-Link is chosen under *Debug probe*, and MCP has `keep_radio`. In a project of Zephyr it adds SEGGER's monitor to `prj.conf`, a small piece of code that takes the orders of the debugger, and removes it again. Other projects need the files of SEGGER's [Monitor Mode Debugging](https://kb.segger.com/Monitor_Mode_Debugging), and `keep_radio = true` under `[debug]`.

- It needs a J-Link and a Cortex-M3 or larger. An nRF52 works with the probe on its board. For a Cortex-M33, SEGGER supports only some models, and not the probe on the nRF54L15-DK. Blinkwright says so when the program stops.
- Most J-Links need a licence of SEGGER for more than an evaluation. SEGGER's library then asks in a window of its own. The probe on the nRF52-DK does not ask.
- **A breakpoint inside an interrupt crashes the program**, and so does one where interrupts are locked. Blinkwright tells it, with the line.
- After another crash, the handler of the program runs before Blinkwright can read the reason. The stack still shows the line.
- After a `reset`, the connection is lost as always.

### Who did what

The window, the command line and assistants share one session. If somebody else halts or steps the program, the title bar of the window says so, for example *Halted by Claude Code*, and `blinkwright status` too. The tab *Build output* tells everything that others do to the chip. `blinkwright actions` and MCP `recent_actions` list the last 200 actions of all: run, halt, step, reset, writing the program, and changes of variables, memory, registers and breakpoints. An assistant has the name that its program gives. When it disconnects, the breakpoints that it has set go with it. Those of the window and the command line stay. If somebody ends the connection, `watch`, `log` and measurements of assistants end with an error. `serial` only says that the port was closed, and goes on when somebody opens it again.

### The line of a crash

After a crash, the window, the command line and assistants show the function that crashed. The handler that runs since then is the first one of the call stack.

A Cortex-M3 or M4 writes through a buffer while the program goes on. If such a write goes to a wrong address, the core notices it some instructions later, and the line shown is a later one. Blinkwright says so, and **Find the exact line** in the window, `blinkwright reset --exact` or MCP `control_program` with `reset_exact` starts the program again without this buffer. Repeat what led to the crash, and the next one names the line and the address. The program runs a little slower until the next reset, or until you stop debugging. The first versions of the Cortex-M3 and the emulated chip cannot do this, and neither can a Cortex-M7 or M33, so there it is not offered.

### Programs that sleep

An STM32F2 or F4 switches its bus off while the core sleeps, and a debugger then reads wrong bytes without any error. Blinkwright therefore keeps the clock of DMA1 on while debugging, which keeps the bus on. The output says so, because a program that uses DMA1 must still switch this clock on itself. It does this without stopping the core, unless the bus is off already. An STM32C5 needs the same, with the clock of LPDMA1. It has no way to switch it on beside the running program, so Blinkwright halts the core once for a moment. The bit `DBG_SLEEP` is also set until the end of the session.

In Stop and Standby, an STM32 switches its debugger off. Blinkwright sets the bits of `DBGMCU_CR` that prevent this, as STM32CubeIDE does by default, and takes them back when you stop debugging. The [known problems](status.md#known-problems) tell which chips this was tried on, and [decision 60](decisions.md#60-stop-keeps-its-debugger-and-shows-no-values) why it works like this. What is different from a chip without a debugger:

- The memory does not answer in Stop. Blinkwright shows `asleep in Stop` then, and no value. Live values come back when the program wakes up, or when you halt it. A halt works at any time, and the program goes on behind its `WFI` afterwards, as if an interrupt had come.
- `SysTick` goes on in Stop, and its interrupt wakes the program. Switch it off before Stop, for example with `HAL_SuspendTick`.
- The chip needs much more current, so measure it without a debugger.
- In Standby, no program runs, so it cannot be halted. **Restart** starts it again.

If a chip is in Stop before Blinkwright connects, it does not answer. Turn on **Connect under reset** in the project settings, or write `under_reset = true` under `[debug]`. The program then begins from its start. A J-Link resets such a chip by itself when it connects.

### Rules of breakpoints

- `--if 'motor.duty > 0.9 && state != IDLE'` stops only when an expression in C is true.
- `--skip 100` passes 100 times first.
- `--print 'speed {motor.speed_rpm}, flags {flags,hex}'` prints and goes on, without a change to the source.
- `break data motor.duty` stops when the variable changes, and tells the old and the new value. The chip does this itself, with about four units.

A rule halts the core for a moment each time. The program runs much slower if this happens thousands of times per second.

### Erasing the whole flash

**Debug → Erase the Chip…** and `blinkwright erase` empty the flash of an STM32, a Nordic chip or an ESP32. The program is lost, and data that it keeps in the flash. The option bytes of an STM32 and memory beside the chip stay, but a locked chip is open afterwards, and a J-Link can take write protection away. The command line needs the name of the chip as confirmation, such as `--confirm STM32F446RE`. Afterwards Blinkwright reads the first 1024 bytes to see that they are empty.

An assistant can ask for it over MCP, and [you confirm it](#tools-over-mcp). With an ST-LINK it goes through STM32CubeProgrammer. Both were tried.

A Nordic chip needs a J-Link for this, and loses its settings (UICR) too, such as the pin for the reset.

An ESP32 also loses its bootloader, its partitions and what the program has stored, such as the Wi-Fi password. The next upload writes the first two again. The eFuses stay. It goes through Espressif's OpenOCD, so it needs the USB of the chip or a debug probe, not only a serial port. Afterwards the chip itself looks whether each sector is empty. With 4 MB this takes about 16 seconds. An empty ESP32 starts again and again until it gets a program, and connecting to it takes some seconds longer. It was tried on an ESP32-C6.

Other chips, such as the RP2040, are refused.

### Locked chips

A chip can lock debuggers out, so that nobody reads its program. Only erasing all of it opens it again. Newer nRF52 and all nRF54L lock themselves whenever they get power, unless their settings and the program say otherwise. The start code of Nordic does that, also in Zephyr.

Blinkwright never erases a chip to get in. It says that the chip is locked, and the window asks whether to erase it. On the command line it is `blinkwright erase`. Afterwards it writes the setting that keeps an nRF52 open (`UICR.APPROTECT = 0x5A`), but only to revisions that know it.

An STM32 with read protection level 1 still shows its RAM and registers, so attaching works, but reading its flash does not. `erase` takes the protection away. The other option bytes stay, except that a J-Link can remove write protection too. Nothing opens level 2.

Before you give devices away, lock those of Nordic with the options of your SDK, such as `CONFIG_NRF_APPROTECT_LOCK`.

## AI assistants

An assistant such as Claude Code, Codex or Cursor can work with your boards in two ways, which go well together:

| | What it is | How to get it |
| --- | --- | --- |
| The skill | A small text file that tells an assistant when and how to use Blinkwright, and what only you decide | *Settings → AI assistants → Install the skill*, or `blinkwright skill install` |
| MCP | Tools of Blinkwright that the assistant calls directly, for one project | *Settings → AI assistants* has the text to copy for your assistant, see [below](#tools-over-mcp) |

### The skill

It follows the open format of [Agent Skills](https://agentskills.io), so it is the same for all assistants. `blinkwright skill install` writes it to `~/.agents/skills/blinkwright`, where most of them look, and to `~/.claude/skills/blinkwright` if you use Claude Code. `blinkwright skill` shows where it is, and `blinkwright skill remove` deletes it.

- **It stays up to date.** After an update of Blinkwright, a copy that Blinkwright has written is renewed when the window or the MCP server starts. One that you have changed stays as it is, until you choose `blinkwright skill install --replace`.
- **It is short on purpose.** The details are in `blinkwright guide`, which is part of the program and so always fits your version. `blinkwright guide crash`, for example, tells how to find out why a program crashed.
- **Without Blinkwright on the computer**, `npx skills add blinkwright/blinkwright` installs the same file with the tool of [skills.sh](https://skills.sh). Then `npx skills update` renews it.

On a Mac, the command `blinkwright` is inside of the app, where no terminal looks. *Settings → AI assistants → Add the command*, or `blinkwright add-to-path`, makes a link in `/usr/local/bin`. macOS asks for your password if this folder belongs to the system. The packages for Windows and Linux do it by themselves.

### Tools over MCP

`blinkwright mcp` gives an assistant tools for one project, over the [Model Context Protocol](https://modelcontextprotocol.io). The assistant starts it and talks to it over standard input and output. Versions 2026-07-28 and 2024-11-05 to 2025-11-25 of the protocol are supported.

Choose your assistant in *Settings → AI assistants*, and copy the text for the open project. If none is open, the text fits any folder in which you use it, also an empty one. There, an assistant needs *Change*, which is `modify`, to create a project. Claude Code and Codex take a command:

```bash
claude mcp add blinkwright -- blinkwright -C /path/to/project mcp --allow observe
codex mcp add blinkwright -- blinkwright -C /path/to/project mcp --allow observe
```

Claude Code remembers it only for the folder in which you run the command. Cursor reads `.cursor/mcp.json` in the project, and VS Code `.vscode/mcp.json`. [The website](https://www.blinkwright.com/docs/ai/) tells more about each.

The assistant works in the same session as the window, so you see each stop and can take over at any time. You can open a project that it creates in the window at any moment.

The server works in the folder of `-C`. If it holds several projects, `open_project` changes between them, also to one that the assistant has just created. Nothing outside of this folder can be opened.

If the program of the assistant asks for it, long work such as a build tells every two seconds that it goes on, with the last line of the output.

`--allow` sets what it may do. Without it, the assistant can only read. Each level includes the ones before, and [architecture.md](architecture.md#7-safety-rules) defines them.

**Before it erases the chip or changes option bytes, Blinkwright asks you**, in a dialog of the program that runs the assistant. It tells what is lost and how to go back, and the assistant cannot answer it. If the program cannot show such a dialog, nothing happens, and the assistant tells you how to do it yourself.

| Tool | Level | Purpose |
| --- | --- | --- |
| `status` | Observe | Chip, probe, and where and why the program stopped. Explains a crash |
| `read_variables` | Observe | C expressions, with types and members |
| `list_variables` | Observe | Find global and static variables |
| `record_variables` | Observe | Record numeric samples while running. A stream gap, the end of the connection or more than 32 MiB of sample data invalidates the recording. |
| `read_stack` | Observe | Active functions with their local variables |
| `read_stack_use` | Observe | How full the stack is, and its highest use |
| `read_threads` | Observe | Threads of FreeRTOS, Zephyr or ThreadX with their state, stack and functions |
| `read_option_bytes` | Observe | Option bytes and protection of an STM32, with what they mean |
| `change_option_bytes` | Modify, and you are asked | Changes option bytes of an STM32. `save: false` only tells what would happen |
| `erase_chip` | Modify, and you are asked | Erases the whole flash of an STM32, a Nordic chip or an ESP32. This also opens a locked chip of the first two |
| `read_cores` | Observe | Where each core of the chip stands, and the functions and variables of one |
| `select_core` | Control | Chooses the core that the other tools read and step |
| `read_rtos_objects` | Observe | Queues, semaphores, mutexes, events, timers and pools of memory, and which threads wait |
| `read_heap` | Observe | Used and free memory of the heap, who has each block, and damage |
| `read_assembly` | Observe | Instructions of a function, mixed with the source |
| `read_registers` | Observe | Registers of the core |
| `read_memory` | Observe | Bytes of RAM and flash |
| `read_memory_as_variables` | Observe | The variables in a part of the memory, with members and elements |
| `find_in_memory`, `compare_flash` | Observe | Search for bytes, and check that the chip has the compiled program |
| `list_peripherals`, `read_peripheral` | Observe | Registers decoded into fields |
| `find_registers`, `explain_register` | Observe | Registers by name, and what code such as `TIM_CR1_CEN` means |
| `read_log` | Observe | Return up to 200 recent RTT, serial and logpoint lines. History holds up to 5000 lines or 2 MiB. Lines over 64 KiB retain a marked tail. `older_lines_left_out` counts omitted complete lines. |
| `list_breakpoints` | Observe | With the number of hits, and how many places of the chip are taken |
| `install_starter_tool` | Modify | Download one missing managed package for this user with a board ID and a package ID from `check_starter`, then repeat discovery |
| `build_hooks` | Observe | Report whether local before and after programs are enabled and their counts |
| `list_build_profiles` | Observe | Builds of a Zephyr project that lie side by side, or visible paired CMake presets, with their build commands |
| `select_build_profile` | Modify | Choose a listed profile. A CMake preset also needs the path of its program |
| `add_build_profile` | Modify | Add a build of a Zephyr project, for another board or with options for release or debug |
| `remove_build_profile` | Modify | Remove a build of a Zephyr project with its folder |
| `build_plan` | Observe | What a build runs, with the compiler and linker calls of the last build. Optional `file` |
| `export_firmware` | Modify | Write the built program as HEX or BIN `files` in the workspace. Optional `fill`, `program` and `replace` |
| `firmware_size` | Observe | Flash and RAM of the built program by region, with the largest files and symbols. Optional `file` and `limit` |
| `stack_by_call_path` | Observe | Deepest path of calls of a Cortex-M program and its stack, for the start, interrupts and tasks. Optional `file` and `limit` |
| `preview_file` | Observe | Preview starter compiler, linker and export options, Markdown, Intel HEX, GNU linker scripts and maps, return a draft or compare two maps in the workspace |
| `read_binary_page` | Observe | Read a binary `file` inside the workspace starting at an optional numeric byte `offset` |
| `find_binary` | Observe | Find a hexadecimal `pattern` in a binary file with resumable offsets |
| `compare_binary_pages` | Observe | Compare a page of `before` and `after` binary files inside the workspace |
| `show_devicetree` | Observe | Devices of a Zephyr board by `search`, with pins, settings and what else uses a pin. Without it, those that are on |
| `find_zephyr_parts` | Observe | Parts for I2C and SPI that Zephyr has a driver for, with what they need |
| `change_devicetree` | Modify | Turns devices on or off, changes their settings, moves signals to other pins and connects new parts in the overlay, and warns about conflicts. `save: false` only tries |
| `list_images` | Observe | The programs of the last build of a Zephyr project, with their files, sizes and versions, and which key signs updates |
| `create_signing_key` | Modify | Makes a key for updates with MCUboot. Never replaces one |
| `keep_radio` | Modify | Lets the radio and all interrupts go on at a breakpoint, or not |
| `prepare_updates` | Modify | Adds MCUboot and MCUmgr to the options of a Zephyr project, where they are missing |
| `update_device` | Modify | Sends the update of the last build to a running device over its serial port, and looks whether it runs. Optional `port`, `baud`, `file` and `on_trial` |
| `list_bluetooth` | Observe | The devices that are near over Bluetooth |
| `list_device_images` | Observe | The programs that a running device has |
| `keep_device_image` | Modify | Keeps the program that runs, so the bootloader does not go back |
| `list_tests` | Observe | The tests of a Zephyr project, and the board that would run them |
| `run_tests` | Control | Builds and runs `tests`, or all, with Twister on an emulated board or on `board`. With `device`, on the connected board of the project, which needs Modify. What failed comes first, with its line |
| `create_test` | Modify | Writes a first test. Never replaces a file |
| `show_partitions` | Observe | How the flash of a Zephyr project is divided |
| `change_partitions` | Modify | Resizes, places, adds or removes partitions, also for MCUboot, and tells what chips in use would lose. `save: false` only tries |
| `find_project_options` | Observe | Kconfig options of a Zephyr or ESP-IDF project by `search`, with value, help and what they need. Without it, those that the project sets |
| `change_project_options` | Modify | Changes options in `prj.conf` or `sdkconfig` and tells what else changes. `save: false` only tries |
| `check_zephyr` | Observe | Mistakes in `prj.conf` and the overlays, without a build |
| `find_zephyr_boards`, `find_zephyr_samples` | Observe | Boards and samples of the installed SDKs, by words |
| `list_zephyr_versions` | Observe | The installed versions of Zephyr and the nRF Connect SDK, and which one builds this project |
| `choose_zephyr_version` | Modify | Another one of them |
| `create_board` | Modify | A board of your own in a Zephyr project, as a copy or from a chip and its wiring |
| `list_flash_loaders` | Observe | ST's loaders for a flash memory beside the chip of the project |
| `find_targets` | Observe | Which boards and chips are connected, asked over every probe. Only reads |
| `list_chips` | Observe | Search by optional `text`, returning sources, total count and up to 100 names |
| `find_cube_chips` | Observe | Chips for which the installed CubeMX or CubeMX2 can create a project |
| `inspect_cubemx` | Observe | Read the chip and proposed build command in the current folder |
| `show_drivers` | Observe | The version of ST's HAL in the project, and all that ST has published |
| `change_drivers` | Modify | Another `version` of it, newer or older. A folder with own changes is kept |
| `import_cubemx` | Modify | Confirm `expected_chip` and create settings for a CubeMX CMake project |
| `generate_cubemx` | Modify | Let CubeMX write the files of the `.ioc` or `.ioc2` project again. With `.ioc`, code outside of `USER CODE` is lost |
| `inspect_project_import` | Observe | Configurations of STM32CubeIDE, Keil and IAR projects in the current folder |
| `import_project` | Modify | Import one `configuration`. Existing files stay |
| `list_project_needs` | Observe | What the open project needs to be built, whichever tool made it, and what is missing |
| `list_offline_archives` | Observe | List package IDs, file sizes and checksums for this host. Only the user saves and installs archives |
| `check_build_lock` | Observe | Compare the saved build tools with installed copies |
| `manage_build_lock` | Modify | Set `action` to `save`, `cache`, `restore`, `pause` or `resume`. Restore reads local copies only |
| `list_packages` | Observe | Installed packages and SDKs with their size, and the projects that ask for them |
| `check_update` | Observe | Whether there is a newer version of Blinkwright, and how the user installs it |
| `check_starter` | Observe | Check tools for a board ID without creating files |
| `find_boards` | Observe | Chips and boards of all manufacturers by words, with the ID for `create_project`. No SDK has to be installed |
| `find_hal_starters` | Observe | STM32 chips and boards with ST's HAL, by words |
| `list_starters` | Observe | Offline starter IDs, frameworks and tool requirements |
| `create_project` | Modify | Create a new child directory using `name` and either `board` or `chip` (with CubeMX) without changing the active project. `git` also creates a repository |
| `open_project` | Observe | Works in another project inside of the folder of the server, such as a new one |
| `set_up_project` | Modify | Chip, board, probe, interface, serial port and speed in `blinkwright.toml` |
| `read_guide` | Observe | How to go about a usual task, by `topic`. The same as `blinkwright guide` |
| `git_changes`, `git_diff`, `git_history` | Observe | Changed files with their cost in flash and RAM, submodules that need an update and what CubeMX has generated or removed, the changed lines of one file, and commits |
| `recent_actions` | Observe | Who did what to the chip lately: the window, the command line or an assistant |
| `identify_program` | Observe | The commit from which the program on the chip was built |
| `git_stage`, `git_commit`, `git_create_branch` | Modify | Choose files, commit them, create a branch. Nothing is pushed |
| `cancel_build` | Control | Request cancellation of the project build or its tests, even if another client started it. Cancelling an MCP request itself only targets its own build |
| `misra_rules` | Observe | The rules of MISRA C that count in this project |
| `choose_misra_rules` | Modify | Which of them count |
| `analyze_code` | Control | Looks for mistakes in the source with clang-tidy, returns findings with their place and rules. Optional `files`, `limit` |
| `build_project` | Control | Runs the build command of the project, returns errors with their place |
| `connect`, `disconnect` | Control | Without disturbing the program |
| `control_program`, `run_to_line` | Control | Run, halt, step, reset |
| `save_state`, `open_state` | Control | Keep the state of a halted chip in a file of the workspace, show it later without the chip |
| `list_ports` | Observe | The serial ports of this computer |
| `open_serial`, `send_serial`, `close_serial` | Control | Serial port of the board. Optional `port`, `baud`, `format` and `reset` |
| `send_rtt` | Control | Text for a program that reads RTT. The answer comes in `read_log` |
| `set_breakpoint`, `stop_at_variable`, `remove_breakpoint` | Control | With conditions, counts and messages |
| `measure_timing` | Control | Share of the time of each function and interrupt, over the SWO pin |
| `record_accesses` | Control | Each access to up to four variables, with time, value and, for writes, the line that did it |
| `record_timeline` | Control | Interrupts, tasks, messages and up to four variables on one axis of time |
| `measure_stack` | Control | Begins to measure the highest use of the stack |
| `program_chip` | Modify | Write the compiled program, stop at `main` |
| `write_variable`, `write_memory`, `write_peripheral` | Modify | |

The engine refuses every read of an assistant that would change a register, such as the data register of a UART.
