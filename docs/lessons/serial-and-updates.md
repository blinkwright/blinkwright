# Serial ports, Bluetooth and updates of devices

For `crates/serial`, `crates/bluetooth` and `crates/mcumgr`.

## Serial ports

- A chip with USB of its own, such as the RP2040, prints nothing before the line DTR is set. macOS and Linux set it when a port opens, Windows does not. See `wants_ready` in `crates/serial`. On ESP32 boards the same line holds the boot pin.
- On Windows, a serial port on USB sends the line RTS to the chip only when DTR is set after it. Without that, an ESP32 is not reset, and no error tells it. See `reset_esp` in `crates/serial`.

## Bluetooth

- macOS ends a program that uses Bluetooth, without an error, if the app that started it has no `NSBluetoothAlwaysUsageDescription`. That is so in most terminals. To try it, open `target/Blinkwright.app` with the project: the command line then uses the engine of the window. See `crates/bluetooth/src/permission.rs`.
- Zephyr ends a Bluetooth connection after 0.42 s of silence, with the reason 0x08. A Raspberry Pi, whose Wi-Fi uses the same radio, lost it in most updates, and now and then also with 4 s, for which `OVER_BLUETOOTH` in `crates/project/src/zephyr/images.rs` asks. So `take_up` in `crates/mcumgr/src/client.rs` connects again. Let the program print the reason in `disconnected` before looking for an error in Blinkwright.
- Without `CONFIG_BT_CTLR_DATA_LENGTH_MAX=251` and faster intervals, updates over Bluetooth take twice as long. The program that runs decides this, not the one that is sent.
- Linux gives a Bluetooth device without a name its address as name, with `-` instead of `:`. See `is_address` in `crates/bluetooth/src/lib.rs`.
- A virtual machine may not get the Bluetooth of its computer to work: an Intel AX201 lost its connection each time it loaded its firmware. A board with Zephyr's `hci_uart` and `btattach -P h4 -S 1000000` is a radio too. On an nRF52-DK it answered only without `hw-flow-control`, and with `btattach -N`.

## MCUboot

- MCUboot keeps what it wants to do at the next restart at the end of both slots, where writing a program does not reach. After an update on trial it puts the old program back over a new one. `crates/engine/src/mcuboot.rs` cancels that. To test it, use three versions: with two, the right one also runs without the correction.
- Zephyr ignores a `sysbuild/mcuboot.overlay` that is added after the first build, as it does with an [`app.overlay`](builds.md#zephyr-and-the-nrf-connect-sdk): MCUboot keeps its old partitions, the program moves, and the chip does not start it. `bootloader_lacks_overlay` in `crates/engine/src/devicetree` lets the build begin anew. This file also replaces the overlay of MCUboot itself.
- QEMU loads the files of `-kernel` and `loader` again at each reset, which undoes what MCUboot swapped. Give the board a `memory-backend-file` instead, see `crates/mcumgr/tests/zephyr.rs`.
