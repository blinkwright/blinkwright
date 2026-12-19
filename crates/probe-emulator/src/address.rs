//! Where the emulator listens: a socket file of its own. Windows has no such
//! files that QEMU can use, so there it is a free port of this computer.

use std::io;

use probe::Result;

use crate::connection;

#[cfg(not(unix))]
pub type Stream = std::net::TcpStream;
#[cfg(unix)]
pub type Stream = std::os::unix::net::UnixStream;

#[cfg(unix)]
pub struct Address(std::path::PathBuf);

#[cfg(unix)]
impl Address {
    pub fn new() -> Result<Self> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        // The system allows only about 100 characters.
        let name = format!("blinkwright-{}-{number}.qemu", std::process::id());
        let path = std::env::temp_dir().join(name);
        // Left by a process that had the same number.
        match std::fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(connection(error)),
            _ => Ok(Self(path)),
        }
    }

    /// In the form that QEMU wants.
    pub fn server(&self) -> String {
        // QEMU reads a comma as the end, unless there are two.
        let path = self.0.display().to_string().replace(',', ",,");
        format!("unix:{path},server=on,wait=off")
    }

    pub fn connect(&self) -> io::Result<Stream> {
        Stream::connect(&self.0)
    }
}

#[cfg(unix)]
impl Drop for Address {
    /// Both ends stay connected without the file.
    fn drop(&mut self) {
        std::fs::remove_file(&self.0).ok();
    }
}

#[cfg(not(unix))]
pub struct Address(u16);

#[cfg(not(unix))]
impl Address {
    /// QEMU cannot choose a port itself and report it.
    pub fn new() -> Result<Self> {
        std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .map(|address| Self(address.port()))
            .map_err(connection)
    }

    pub fn server(&self) -> String {
        format!("tcp:127.0.0.1:{},server=on,wait=off", self.0)
    }

    pub fn connect(&self) -> io::Result<Stream> {
        let stream = Stream::connect(("127.0.0.1", self.0))?;
        stream.set_nodelay(true)?;
        Ok(stream)
    }
}
