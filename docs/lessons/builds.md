# Builds, SDKs and their installation

For `crates/project`, `crates/tools`, and what builds in `crates/engine`.

## CMake, Ninja and compilers

- CMake keeps the first compiler of a build folder, also if another one comes first in the search path, and says nothing. It keeps `PICO_SDK_PATH` too, and `idf.py` refuses a folder of another ESP-IDF. `crates/engine/src/fresh.rs` adds `--fresh`. A project that names its compiler with the whole path gets the same again, so a note in the build folder prevents a loop.
- Ninja gives each of its commands a process group of its own, so killing the group of a build leaves them. See `stop_tree` in `crates/engine/src/build.rs`.
- `stdio.h` of newer Arm GNU compilers no longer brings `sys/types.h`. All projects of older versions of STM32CubeIDE then fail in `sysmem.c`. The import adds the header in `CMakeLists.txt`.
- The library of GCC keeps the text of `printf` until it has a kilobyte, if `_isatty` of the program does not say that it is a terminal. Keil and IAR send it at once, so the import switches the buffer off. See `WRITE` in `crates/project/src/import/gcc.rs`.
- Clang describes `s1` as the second half of `d0`, and keeps the addresses of variables in a table. GCC does neither, so test changes of `crates/symbols` also with `sample-clang-O2.elf`. Without a linker script, LLVM's linker fills the gap between flash and RAM, and the ELF file has 134 MB.
- GCC for Windows finds no file if the way to it has 260 letters or more. With long paths allowed in Windows, those for STM32 and ESP32 do, but the `ar` of the Zephyr SDK does not, see [decision 24](../decisions.md#24-short-folders-for-the-tools-on-windows). It writes that way with many `..`, so its own folder must be short. Of a project that lies too deep it only says `opening dependency file`, which `long_path` in `crates/engine/src/explain.rs` explains. See `idf_tools` in `crates/tools/src/platforms.rs`.

## Zephyr and the nRF Connect SDK

- Zephyr ignores an `app.overlay` that is added after the first build, without a word, and fails if one is deleted. `has_other_overlay` in `crates/engine/src/devicetree` notices both, and the build begins anew.
- Zephyr finds the module around a project only in a workspace of west. The build names it in `EXTRA_ZEPHYR_MODULES`, or options and drivers of the module are missing.
- Sysbuild, which the nRF Connect SDK always uses, looks for the board before it reads `CMakeLists.txt` of the project. `BOARD_ROOT` in there is enough only for Zephyr alone. `needs_root` in `crates/project/src/zephyr/board` lets each build name the folder as a variable too. Try boards of a project with both.
- `west build --sysbuild` changes nothing in a build folder that was made without it, and says nothing. Only `-p always` does. See `west` in `crates/project/src/profiles.rs`.
- Sysbuild hands `<program>_SNIPPET` and the like to its programs only once. A plain `set` in `sysbuild.cmake` does nothing, only `CACHE STRING "" FORCE` does, and only in a new build folder. See `is_sysbuild_newer` in `crates/engine/src/build.rs`.
- Zephyr 4.4 and older hide the binding of a node as `_binding`. `binding` in `crates/engine/src/devicetree/read.py` reads both. Try changes of this file with a project of the nRF Connect SDK too.
- The compiler puts small functions of Zephyr into `main`, also with `-Og`. At their first address, the line table names the header and not the line that calls them. `crates/engine/src/inlined.rs` hides those that have not begun yet, as GDB does.
- On Windows, Zephyr starts its menu through `winpty.exe` if Git is installed. What reads commands of `build.ninja` must expect it.
- Zephyr 3.7 writes `passed` into `twister.json` also for tests that it only built. Look at `runnable`. Only Zephyr 4.5 and newer know `tests.yaml`, the older ones want `testcase.yaml`.
- `CONFIG_MCUMGR` needs the module `zcbor`, and Zephyr switches it off without a word if the module is missing.
- Neither Arm's nor Espressif's compiler can build for the small core of an nRF54L (`rv32emc`, `ilp32e`). And if the main program does not switch the core on, its program is written and never runs, without an error. See `never_started` in `crates/project/src/zephyr/images.rs`.

## Installation

- `west packages pip --install` fails on Linux without a C compiler and the headers of Python. It also brings what checks Zephyr itself. See `ZEPHYR_PACKAGES` in `crates/tools/src/platforms.rs`.
- The files of the Zephyr SDK have other names and folders since 1.0.0: `toolchain_gnu_…` in `gnu`, before `toolchain_…` beside the rest. See `archives` in `crates/tools/src/zephyr_compilers.rs`. After a change there, install an old version too, such as 0.16.8 of the nRF Connect SDK 2.9, not only the newest.
- Below a folder with a space, the script of the Zephyr SDK 1.0.1 fails on a Mac, and each build with the nRF Connect SDK (2.9.2 and 3.4.3) fails too. Zephyr 4.5.1 builds. So the tools of a Mac are not in `Application Support`, see `on_mac` in `crates/tools/src/install.rs`. A trial in a scratch folder without a space hid this: try an installation in the folder that users have.
- Espressif's emulator needs SDL2 on Linux, also without a picture. `idf_tools.py` deletes it again if it does not start, so the library comes first. See `crates/tools/src/linux.rs`.
