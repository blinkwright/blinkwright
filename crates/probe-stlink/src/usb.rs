use std::time::Duration;

use nusb::{
    Endpoint, MaybeFuture,
    transfer::{Buffer, Bulk, In, Out},
};
use probe::{Error, ProbeInfo, ProbeKind, Result};

use crate::{COMMAND_LEN, Transport};

const TIMEOUT: Duration = Duration::from_secs(1);
const ENDPOINT_IN: u8 = 0x81;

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
            .map_err(usb_error)?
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
        Ok(Self {
            trace: interface.endpoint(endpoint_trace).map_err(usb_error)?,
            output: interface.endpoint(endpoint_out).map_err(usb_error)?,
            input: interface.endpoint(ENDPOINT_IN).map_err(usb_error)?,
        })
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
    let received = done.into_result().map_err(usb_error)?;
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
