# Zephyr and the nRF Connect SDK

The names in brackets are the MCP tools for the same step. Build the project once first: the options and devices are read from the last build.

## Which SDK and which board

- `blinkwright sdk` lists the versions and the one that builds this project. `blinkwright sdk use <id>` chooses another. [`list_zephyr_versions`, `choose_zephyr_version`]
- `blinkwright init --board nrf52840dk/nrf52840` chooses the board. `blinkwright boards <words>` finds its name. [`set_up_project`, `find_zephyr_boards`]
- `blinkwright profiles` has several builds side by side, such as debug and release or two boards. [`list_build_profiles`, `add_build_profile`]

## Options

- `blinkwright config shell stack` finds options by words, with value and help. [`find_project_options`]
- `blinkwright config set MAIN_STACK_SIZE=2048 --try` shows what else would change. Without `--try` it is saved in `prj.conf`. [`change_project_options`]
- `blinkwright check-zephyr` finds mistakes in `prj.conf` and the overlays in a moment, without a build. An option that is ignored is the most common reason why something does not work. [`check_zephyr`]

## Devices and pins

- `blinkwright devices uart` shows devices with their pins and what else uses them. [`show_devicetree`]
- `blinkwright devices set uart0.current-speed=9600 --try`, then without `--try`. [`change_devicetree`]
- `blinkwright devices find bme280`, then `blinkwright devices add bosch,bme280 --on i2c0 --at 0x76` connects a part. [`find_zephyr_parts`, `change_devicetree`] Pins and addresses come from the user or the schematic. Never guess them.

## Flash and updates

- `blinkwright partitions` shows how the flash is divided, and `partitions set storage=64K --try` changes it. [`show_partitions`, `change_partitions`] Devices in use can lose their data by this. The command tells it, so tell the user.
- `blinkwright images` shows the programs of the build. `blinkwright images send` updates a running device over its serial port or Bluetooth, without a probe. [`list_images`, `update_device`]

## Tests

- `blinkwright tests run` builds and runs the tests on an emulated board. [`run_tests`]
- On the connected board they replace its program, so ask first. Over MCP this needs the permission `modify`.
- Tests that were only built or skipped prove nothing. Say on which board they ran.
