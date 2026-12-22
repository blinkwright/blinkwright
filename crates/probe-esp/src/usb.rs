//! The debug port in the chip itself, over USB.

use std::time::Duration;

use nusb::{
    Interface, MaybeFuture,
    transfer::{Buffer, Bulk, In},
};
use probe::ProbeInfo;

/// Of an interface that only the vendor defines.
const VENDOR: u8 = 0xFF;
/// What is left is there at once.
const TIME: Duration = Duration::from_millis(20);
const MOST_PACKETS: usize = 64;

/// Throws away what a debugger has not read before it was killed. OpenOCD
/// would take it for the answer to its first question, and would not find the
/// chip until the cable is pulled.
///
/// Only an attempt, because OpenOCD tells better what is wrong with the port.
pub(crate) fn drain(info: &ProbeInfo) -> Option<()> {
    let mut devices = nusb::list_devices().wait().ok()?;
    let device = devices.find(|one| ProbeInfo::from_usb_device(one).as_ref() == Some(info))?;
    let device = device.open().wait().ok()?;
    let configuration = device.active_configuration().ok()?;
    let mut all = configuration.interface_alt_settings();
    let port = all.find(|one| one.class() == VENDOR)?;
    let input = port.endpoints().find(|one| one.address() & 0x80 != 0)?;
    let interface: Interface = device
        .claim_interface(port.interface_number())
        .wait()
        .ok()?;
    let mut input = interface.endpoint::<Bulk, In>(input.address()).ok()?;
    for _ in 0..MOST_PACKETS {
        let buffer = Buffer::new(input.max_packet_size());
        input.transfer_blocking(buffer, TIME).into_result().ok()?;
    }
    Some(())
}
