use std::{
    io,
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    thread,
    time::Duration,
};

use btleplug::{
    api::{Central as _, CentralEvent, CharPropFlags, Characteristic, Peripheral as _, WriteType},
    platform::Peripheral,
};
use futures_util::StreamExt as _;
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::{Radio, named, told};

/// How long a device may stay unseen. Some call only every few seconds.
const SEARCH: Duration = Duration::from_secs(12);
/// If two devices have the same name, the second is seen soon after the first.
const SECOND: Duration = Duration::from_millis(1500);
const CONNECT: Duration = Duration::from_secs(10);
/// On Windows, a connection sometimes ends right after it began.
const ATTEMPTS: usize = 4;
const PAUSE: Duration = Duration::from_millis(500);
/// Of each packet, for what Bluetooth itself writes into it.
const AROUND: usize = 3;

/// A connection that sends and receives over one characteristic.
pub struct Link {
    radio: Radio,
    service: Uuid,
    characteristic: Uuid,
    id: String,
    open: Option<Open>,
}

struct Open {
    device: Peripheral,
    characteristic: Characteristic,
    received: Receiver<Vec<u8>>,
    listeners: [JoinHandle<()>; 2],
}

impl Link {
    /// `wanted` is the number or the name of a device.
    pub fn open(wanted: &str, service: Uuid, characteristic: Uuid) -> io::Result<Self> {
        let mut link = Self {
            radio: Radio::open()?,
            service,
            characteristic,
            id: wanted.into(),
            open: None,
        };
        link.connect()?;
        Ok(link)
    }

    fn find(&self) -> io::Result<Peripheral> {
        let mut first = None;
        let found = self.radio.look(self.service, SEARCH, |seen, since| {
            let (devices, all): (Vec<_>, Vec<_>) = seen.iter().cloned().unzip();
            let device = match named(&devices, &self.id) {
                Ok(device) => device?,
                Err(why) => return Some(Err(io::Error::other(why))),
            };
            let is_sure = device.id.eq_ignore_ascii_case(&self.id)
                || since.saturating_sub(*first.get_or_insert(since)) >= SECOND;
            let index = devices.iter().position(|one| one.id == device.id)?;
            is_sure.then(|| Ok(all[index].clone()))
        })?;
        found.unwrap_or_else(|| {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "the device {} is not in reach. Look whether it is on, and not connected \
                     with a phone",
                    self.id
                ),
            ))
        })
    }

    fn connect(&mut self) -> io::Result<()> {
        while_lost(ATTEMPTS, PAUSE, || self.connect_once()).map_err(ended_at_once)
    }

    fn connect_once(&mut self) -> io::Result<()> {
        let device = self.find()?;
        // After a restart its name can be another one.
        self.id = device.id().to_string();
        let characteristic = self.radio.runtime.block_on(async {
            device.connect_with_timeout(CONNECT).await.map_err(told)?;
            let search = device.discover_services_with_timeout(CONNECT);
            search.await.map_err(told)?;
            let all = device.characteristics();
            let mut all = all.into_iter();
            all.find(|one| one.uuid == self.characteristic && one.service_uuid == self.service)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::Unsupported,
                        "the program of this device takes no commands over Bluetooth",
                    )
                })
        });
        let characteristic = characteristic.inspect_err(|_| self.leave(&device))?;
        let (sender, received) = channel();
        let (device_id, adapter) = (device.id(), self.radio.adapter.clone());
        let listen = async {
            let mut events = adapter.events().await?;
            // An end of the sender tells that the connection is lost.
            let mut packets = device.notifications().await?;
            device.subscribe(&characteristic).await?;
            let wanted = characteristic.uuid;
            let packets = tokio::spawn(async move {
                while let Some(packet) = packets.next().await {
                    if packet.uuid == wanted && sender.send(packet.value).is_err() {
                        return;
                    }
                }
            });
            let stop = packets.abort_handle();
            let events = tokio::spawn(async move {
                while let Some(event) = events.next().await {
                    if matches!(event, CentralEvent::DeviceDisconnected(id) if id == device_id) {
                        break;
                    }
                }
                stop.abort();
            });
            Ok([packets, events])
        };
        let listeners = self.radio.runtime.block_on(listen).map_err(told);
        self.open = Some(Open {
            listeners: listeners.inspect_err(|_| self.leave(&device))?,
            device,
            characteristic,
            received,
        });
        Ok(())
    }

    /// What fits into one packet. The device may put several together, but only
    /// if its program was built for that.
    pub fn largest(&self) -> usize {
        let open = self.open.as_ref();
        let size = open.map_or(0, |open| usize::from(open.device.mtu()));
        size.saturating_sub(AROUND).max(20)
    }

    pub fn send(&self, data: &[u8]) -> io::Result<()> {
        let open = self.open.as_ref().ok_or_else(lost)?;
        let can_go_on = CharPropFlags::WRITE_WITHOUT_RESPONSE;
        let kind = match open.characteristic.properties.contains(can_go_on) {
            true => WriteType::WithoutResponse,
            false => WriteType::WithResponse,
        };
        self.radio.runtime.block_on(async {
            for part in data.chunks(self.largest()) {
                let write = open.device.write(&open.characteristic, part, kind);
                match tokio::time::timeout(CONNECT, write).await {
                    Ok(written) => written.map_err(told)?,
                    Err(_) => return Err(lost()),
                }
            }
            Ok(())
        })
    }

    /// What has arrived, or nothing after this time.
    pub fn receive(&self, wait: Duration) -> io::Result<Vec<u8>> {
        let open = self.open.as_ref().ok_or_else(lost)?;
        match open.received.recv_timeout(wait) {
            Ok(data) => Ok(data),
            Err(RecvTimeoutError::Timeout) => Ok(Vec::new()),
            Err(RecvTimeoutError::Disconnected) => Err(lost()),
        }
    }

    /// Looks for the same device again, after it restarted.
    pub fn reopen(&mut self) -> io::Result<()> {
        self.close();
        self.connect()
    }

    fn close(&mut self) {
        if let Some(open) = self.open.take() {
            open.listeners.iter().for_each(JoinHandle::abort);
            self.leave(&open.device);
        }
    }

    /// A device often takes only one connection, so it must be free again.
    fn leave(&self, device: &Peripheral) {
        let end = async {
            let end = device.disconnect();
            tokio::time::timeout(Duration::from_secs(2), end).await.ok()
        };
        self.radio.runtime.block_on(end);
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.close();
    }
}

fn lost() -> io::Error {
    io::Error::new(io::ErrorKind::NotConnected, "the device is gone")
}

/// So it goes on Windows if the system knows a pairing that the device lost.
fn ended_at_once(error: io::Error) -> io::Error {
    match error.kind() {
        io::ErrorKind::NotConnected => io::Error::new(
            io::ErrorKind::NotConnected,
            "each connection ended as soon as it began. If the device was paired, it may have \
             forgotten that: remove it in the Bluetooth settings of the system, and pair it \
             again. A program of Zephyr remembers it only with CONFIG_BT_SETTINGS=y",
        ),
        _ => error,
    }
}

/// Tries again only if the connection got lost. No other error goes away.
fn while_lost(
    attempts: usize,
    pause: Duration,
    mut attempt: impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    for _ in 1..attempts {
        match attempt() {
            Err(error) if error.kind() == io::ErrorKind::NotConnected => thread::sleep(pause),
            result => return result,
        }
    }
    attempt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tries_again_only_after_a_lost_connection() {
        let count = |kind: io::ErrorKind, failures: usize| {
            let mut attempts = 0;
            let result = while_lost(3, Duration::ZERO, || {
                attempts += 1;
                match attempts <= failures {
                    true => Err(kind.into()),
                    false => Ok(()),
                }
            });
            (result.is_ok(), attempts)
        };
        assert_eq!(count(io::ErrorKind::NotConnected, 2), (true, 3));
        assert_eq!(count(io::ErrorKind::NotConnected, 9), (false, 3));
        assert_eq!(count(io::ErrorKind::NotFound, 9), (false, 1));
    }

    #[test]
    fn a_forgotten_pairing_has_a_way_out() {
        let error = ended_at_once(lost());
        assert_eq!(error.kind(), io::ErrorKind::NotConnected);
        assert!(error.to_string().contains("pair it again"), "{error}");
        let other = ended_at_once(io::Error::other("something else"));
        assert_eq!(other.to_string(), "something else");
    }
}
