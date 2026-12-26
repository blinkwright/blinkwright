use std::{
    io,
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    time::Duration,
};

use serial::Port;

use crate::Framing;

/// A connection with a device. Bluetooth would be another one.
pub trait Transport {
    fn send(&mut self, data: &[u8]) -> io::Result<()>;

    /// What has arrived. Waits for something, but not longer than this, and
    /// then returns nothing.
    fn receive(&mut self, wait: Duration) -> io::Result<Vec<u8>>;

    fn framing(&self) -> Framing {
        Framing::Console
    }

    /// Connects again. A chip with USB of its own takes its port away while it
    /// restarts. An error means "not yet".
    fn reopen(&mut self) -> io::Result<()> {
        Ok(())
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
