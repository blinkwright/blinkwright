use std::time::Duration;

use nusb::{
    Endpoint, MaybeFuture,
    transfer::{Buffer, Bulk, In, Out, TransferError},
};
use probe::{Error, ProbeInfo, ProbeKind, Result};

use crate::{COMMAND_LEN, Transport};

const TIMEOUT: Duration = Duration::from_secs(1);
const ENDPOINT_IN: u8 = 0x81;
/// An answer that is left is there at once.
const LEFT: Duration = Duration::from_millis(20);
const MOST_LEFT: usize = 64;

const REFUSED: &str = "the ST-LINK refuses a command that its firmware must know. Pull out its \
    cable and connect it again. If that does not help, update its firmware with \
    STM32CubeProgrammer";

pub struct UsbTransport {
    output: Endpoint<Bulk, Out>,
    input: Endpoint<Bulk, In>,
    trace: Endpoint<Bulk, In>,
}

impl UsbTransport {
    pub fn open(info: &ProbeInfo) -> Result<Self> {
        let device = nusb::list_devices()
            .wait()
            .map_err(usb_error)?
            .find(|d| ProbeInfo::from_usb_device(d).as_ref() == Some(info))
            .ok_or_else(|| Error::ProbeNotFound(info.id.clone()))?;
        let interface = device
            .open()
            .wait()
            .map_err(|e| Error::cannot_open(&e))?
            .claim_interface(0)
            .wait()
            .map_err(usb_error)?;
        let endpoint_out = match info.kind {
            ProbeKind::StLinkV2 => 0x02,
            _ => 0x01,
        };
        let endpoint_trace = match info.kind {
            ProbeKind::StLinkV2 => 0x83,
            _ => 0x82,
        };
        let mut transport = Self {
            trace: interface.endpoint(endpoint_trace).map_err(usb_error)?,
            output: interface.endpoint(endpoint_out).map_err(usb_error)?,
            input: interface.endpoint(ENDPOINT_IN).map_err(usb_error)?,
        };
        transport.drain();
        Ok(transport)
    }

    /// Throws away an answer that nobody has read, for example because a
    /// debugger was killed. Until then the probe takes no command.
    fn drain(&mut self) {
        for _ in 0..MOST_LEFT {
            let buffer = Buffer::new(self.input.max_packet_size());
            let left = self.input.transfer_blocking(buffer, LEFT);
            if left.into_result().is_err() {
                return;
            }
        }
    }
}

impl Transport for UsbTransport {
    fn transfer(
        &mut self,
        command: &[u8; COMMAND_LEN],
        data: &[u8],
        reply: &mut [u8],
    ) -> Result<()> {
        for bytes in [&command[..], data] {
            if !bytes.is_empty() {
                self.output
                    .transfer_blocking(Buffer::from(bytes), TIMEOUT)
                    .into_result()
                    .map_err(usb_error)?;
            }
        }
        if reply.is_empty() {
            return Ok(());
        }
        receive(&mut self.input, reply)
    }

    fn receive_trace(&mut self, data: &mut [u8]) -> Result<()> {
        receive(&mut self.trace, data)
    }
}

fn receive(endpoint: &mut Endpoint<Bulk, In>, reply: &mut [u8]) -> Result<()> {
    // USB requires a read request to be a multiple of the packet size.
    let size = reply.len().next_multiple_of(endpoint.max_packet_size());
    let done = endpoint.transfer_blocking(Buffer::new(size), TIMEOUT);
    let received = match done.into_result() {
        Err(TransferError::Stall) => {
            // Otherwise no later answer arrives either, also for other programs.
            endpoint.clear_halt().wait().map_err(usb_error)?;
            return Err(Error::Usb(REFUSED.into()));
        }
        result => result.map_err(usb_error)?,
    };
    if received.len() < reply.len() {
        return Err(Error::Usb(format!(
            "short reply: {} of {} bytes",
            received.len(),
            reply.len()
        )));
    }
    reply.copy_from_slice(&received[..reply.len()]);
    Ok(())
}

fn usb_error(error: impl std::fmt::Display) -> Error {
    Error::Usb(error.to_string())
}
