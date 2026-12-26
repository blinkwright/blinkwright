use std::{
    io,
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    time::Duration,
};

use bluetooth::{Link, Uuid, uuid};
use serial::Port;

use crate::Framing;

/// A connection with a device.
pub trait Transport {
    fn send(&mut self, data: &[u8]) -> io::Result<()>;

    /// What has arrived. Waits for something, but not longer than this, and
    /// then returns nothing.
    fn receive(&mut self, wait: Duration) -> io::Result<Vec<u8>>;

    fn framing(&self) -> Framing {
        Framing::Console
    }

    /// The largest packet that arrives whole, if the connection has a limit.
    fn largest(&self) -> Option<usize> {
        None
    }

    /// Connects again. A chip with USB of its own takes its port away while it
    /// restarts. An error means "not yet".
    fn reopen(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Transport for Box<dyn Transport> {
    fn send(&mut self, data: &[u8]) -> io::Result<()> {
        (**self).send(data)
    }

    fn receive(&mut self, wait: Duration) -> io::Result<Vec<u8>> {
        (**self).receive(wait)
    }

    fn framing(&self) -> Framing {
        (**self).framing()
    }

    fn largest(&self) -> Option<usize> {
        (**self).largest()
    }

    fn reopen(&mut self) -> io::Result<()> {
        (**self).reopen()
    }
}

/// The service of MCUmgr, and what carries its packets in both directions.
pub const SERVICE: Uuid = uuid!("8d53dc1d-1db7-4cd3-868b-8a527460aa84");
const PACKETS: Uuid = uuid!("da2e7828-fbce-4e01-ae9e-261174997c48");

/// A device over Bluetooth, by its number or its name.
pub struct Radio(Link);

impl Radio {
    pub fn open(device: &str) -> io::Result<Self> {
        Link::open(device, SERVICE, PACKETS).map(Self)
    }
}

impl Transport for Radio {
    fn send(&mut self, data: &[u8]) -> io::Result<()> {
        self.0.send(data)
    }

    fn receive(&mut self, wait: Duration) -> io::Result<Vec<u8>> {
        self.0.receive(wait)
    }

    fn framing(&self) -> Framing {
        Framing::Raw
    }

    fn largest(&self) -> Option<usize> {
        Some(self.0.largest())
    }

    fn reopen(&mut self) -> io::Result<()> {
        self.0.reopen()
    }
}

/// A serial port, or a socket with the name `socket://host:port`.
pub struct Line {
    id: String,
    baud: u32,
    port: Option<Port>,
    received: Receiver<io::Result<Vec<u8>>>,
}

impl Line {
    pub fn open(id: &str, baud: u32) -> io::Result<Self> {
        let (port, received) = connect(id, baud)?;
        Ok(Self {
            id: id.into(),
            baud,
            port: Some(port),
            received,
        })
    }
}

fn connect(id: &str, baud: u32) -> io::Result<(Port, Receiver<io::Result<Vec<u8>>>)> {
    let (sender, received) = channel();
    let port = Port::open(id, baud, move |data| {
        sender.send(data.map(<[u8]>::to_vec)).ok();
    })?;
    Ok((port, received))
}

fn lost() -> io::Error {
    io::Error::new(io::ErrorKind::NotConnected, "the port is gone")
}

impl Transport for Line {
    fn send(&mut self, data: &[u8]) -> io::Result<()> {
        self.port.as_mut().ok_or_else(lost)?.send(data)
    }

    fn receive(&mut self, wait: Duration) -> io::Result<Vec<u8>> {
        match self.received.recv_timeout(wait) {
            Ok(data) => data,
            Err(RecvTimeoutError::Timeout) => Ok(Vec::new()),
            Err(RecvTimeoutError::Disconnected) => Err(lost()),
        }
    }

    fn reopen(&mut self) -> io::Result<()> {
        // Windows gives a port to nobody else before it is closed.
        self.port = None;
        let (port, received) = connect(&self.id, self.baud)?;
        self.port = Some(port);
        self.received = received;
        Ok(())
    }
}
