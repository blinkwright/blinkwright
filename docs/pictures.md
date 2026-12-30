# Pictures of the window

For contributors. The window can open pages by itself, take a picture of each and end. Use it to look at a change in the dark and in the light theme, and to renew the pictures in [docs/images](images).

```sh
cargo build -p gui --features measure
BLINKWRIGHT_CONFIG="$(mktemp -d)" BLINKWRIGHT_MEASURE=<folder for the pictures> <what to show> target/debug/blinkwright-gui <project>
```

Without `--features measure`, the window opens and takes no picture. `BLINKWRIGHT_CONFIG` names a folder for the settings, so that your own ones do not appear and are not changed.

On Linux, the pictures need `gnome-screenshot`, and so the desktop GNOME. The code is in `apps/gui/src/measure.rs`, which has more variables than this page and tells what each one needs. `BLINKWRIGHT_SPEED` takes no pictures and measures the window, see [the targets](architecture.md#10-performance-targets).

Two processes that take pictures of the same project share its engine, so give each a copy of its own. `SceneConnections` in the same file keeps one from ending the session of the other.

## A script

Write what the window shall do into a file, and name it in `BLINKWRIGHT_SCENES`. Each line is one command, and all of them stand in `scene` in `apps/gui/src/measure.rs`. `debug` writes the program to the chip of the project. A script that only takes pictures leaves an open debug session and serial port as they were.

```text
debug
run on
wait 3
tab Plot
picture live-plot
```

The pictures of the README come from a copy of `firmware/demo` in a Git repository of its own, scaled to 1440 points:

```text
open src/motor.c 1
open src/main.c 46
debug
run on
wait 9
tab Plot
open src/main.c 46
breakpoint 46
stopped
wait 1
picture debug-halted
tab Peripherals
peripheral USART2
wait 1
register USART2.SR
wait 1
picture debug-peripherals
```

`edit` and `edit-suggestions` are among the first pictures of a run that has no other variable.

## Pages that change nothing

| Set | Shows |
| --- | --- |
| `BLINKWRIGHT_ONBOARDING=1`, with `--welcome` in place of a project | The first page and the steps of a new project. With `BLINKWRIGHT_MENU_BAR=1`, a Mac shows the menus of Windows and Linux |
| `BLINKWRIGHT_SETTINGS=1` | Edit and most pages of the settings |
| `BLINKWRIGHT_EMPTY=1` | The demo without open files, in Edit and in Debug |
| `BLINKWRIGHT_TOOL_VERSIONS=end` or `packages` | The saved versions and archives |
| `BLINKWRIGHT_PARTITIONS=1` | The partitions of a Zephyr project that was built |
| `BLINKWRIGHT_NAMES=main`, with the name of a function | The arrows, the lists of functions, names and callers, and the message about long paths |
| `BLINKWRIGHT_FIND=1` | The frameworks and the connected boards in a new project |
| `BLINKWRIGHT_HAL=nucleo-f401re`, with the name of a board | The last page of a new HAL project. Nothing is installed |

Beside each of them, `BLINKWRIGHT_BOTH_THEMES=1` takes each picture in both themes, and `BLINKWRIGHT_COMPACT=1` in the smallest window.

## Pages that change the project

Use a copy of the project.

| Set | Shows | Changes |
| --- | --- | --- |
| `BLINKWRIGHT_MEMORY=1` | Memory, linker map, build options, build commands, export and size of an STM32 starter that was built. `BLINKWRIGHT_NEWER_MAP` names a second map to compare with | Builds once |
| `BLINKWRIGHT_DEVICES="uart0 spi0"`, with two devices | The devices of a Zephyr project that was built | Nothing. With `BLINKWRIGHT_PART="spi1 bme280"` it connects a part, saves and builds |
| `BLINKWRIGHT_CONFIGURE=SHELL`, with the name of a switch | The options of a Zephyr or ESP-IDF project that was built | Turns the switch on, saves and builds |
| `BLINKWRIGHT_PROFILES=nrf52833dk/nrf52833`, with another board | The build profiles of a Zephyr project | Adds two profiles |
| `BLINKWRIGHT_IMAGES=1` | The programs of a Zephyr build | Makes a key for updates |
| `BLINKWRIGHT_DEVICE=socket://127.0.0.1:4000`, with the port of an emulated one | The update of a device | Updates the device. With nothing behind `=`, prepares the project for updates |
| `BLINKWRIGHT_TESTS=1` | The tests of a Zephyr project | Runs them, and writes a first one if there is none |
| `BLINKWRIGHT_MAKING=STM32F072RBTx`, with a chip of STM32CubeMX or a board | The steps of a new project | Creates the project beside the open one and builds it |
| `BLINKWRIGHT_DRIVERS=1.29.0`, with another version | The version of ST's drivers | Changes the drivers and builds |
