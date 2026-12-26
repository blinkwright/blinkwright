//! Serial ports: which there are, and an open one. A port can also be a
//! socket, `socket://host:port`, as emulators and other computers offer it.

use std::{
    io::{self, Read, Write},
    net::TcpStream,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, channel},
    },
    thread,
    time::Duration,
};

use serialport::{SerialPort, SerialPortType};

#[derive(Clone, Debug, PartialEq)]
pub struct PortInfo {
    /// What [`Port::open`] wants, for example `/dev/cu.usbmodem101` or `COM3`.
    pub id: String,
    /// What the user recognises.
    pub name: String,
    pub usb: bool,
    /// Made by a company whose converters are on ESP32 boards.
    pub esp: bool,
    /// Of the USB device. A probe with a serial port has the same as its port.
    pub serial_number: Option<String>,
}

/// Espressif, Silicon Labs, WCH and FTDI.
const ESP_MAKERS: [u16; 4] = [0x303A, 0x10C4, 0x1A86, 0x0403];

/// All ports, those on USB first.
pub fn list() -> io::Result<Vec<PortInfo>> {
    let ports = serialport::available_ports()?;
    let mut ports: Vec<_> = ports
        .into_iter()
        // macOS has each port twice. This one waits for a modem.
        .filter(|port| !port.port_name.starts_with("/dev/tty.") || !cfg!(target_os = "macos"))
        .map(|port| {
            let (usb, esp, product, serial_number) = match &port.port_type {
                SerialPortType::UsbPort(usb) => (
                    true,
                    ESP_MAKERS.contains(&usb.vid),
                    usb.product.clone().or_else(|| usb.manufacturer.clone()),
                    usb.serial_number.clone(),
                ),
                _ => (false, false, None, None),
            };
            let short = port.port_name.rsplit('/').next();
            let short = short.unwrap_or_default().trim_start_matches("cu.");
            PortInfo {
                name: match product {
                    Some(product) => format!("{product} ({short})"),
                    None => short.to_owned(),
                },
                id: port.port_name,
                usb,
                esp,
                serial_number,
            }
        })
        .collect();
    ports.sort_by_key(|port| (!port.usb, port.id.clone()));
    Ok(ports)
}

/// Whether to say that somebody listens. Chips with USB of their own, such as
/// the RP2040, send nothing before. macOS and Linux always say it, Windows only
/// if asked. On the boards of an ESP32, the same line holds its boot pin.
fn wants_ready(ports: &[PortInfo], id: &str) -> bool {
    ports
        .iter()
        .any(|port| port.id == id && port.usb && !port.esp)
}

enum Line {
    Serial(Box<dyn SerialPort>),
    Socket(TcpStream),
}

/// How long a read waits before it looks whether the port is still wanted.
const WAIT: Duration = Duration::from_millis(50);

/// The J-Link on older boards stops working and leaves the USB port if data
/// comes faster than its serial port passes it on. Half a packet of USB is safe.
const PIECE: usize = 32;

/// How long the wires need: ten bits for each byte.
fn time_on_wires(bytes: usize, baud: u32) -> Duration {
    Duration::from_secs_f64(bytes as f64 * 10. / f64::from(baud.max(1)))
}

/// An open port. Closes when it is dropped.
pub struct Port {
    line: Line,
    baud: u32,
    wanted: Arc<AtomicBool>,
    /// Disconnected as soon as the thread has given the port back.
    ended: Receiver<()>,
}

impl Port {
    /// Opens a port. `receive` gets everything that arrives, on a thread of
    /// its own, and at the end the reason if the port was lost.
    pub fn open(
        id: &str,
        baud: u32,
        receive: impl FnMut(Result<&[u8], io::Error>) + Send + 'static,
    ) -> io::Result<Self> {
        let (line, reader): (Line, Box<dyn Read + Send>) = match id.strip_prefix("socket://") {
            Some(address) => {
                let stream = TcpStream::connect(address)?;
                stream.set_read_timeout(Some(WAIT))?;
                let reader = stream.try_clone()?;
                (Line::Socket(stream), Box::new(reader))
            }
            None => {
                let mut port = serialport::new(id, baud).timeout(WAIT).open()?;
                if cfg!(windows) && wants_ready(&list().unwrap_or_default(), id) {
                    // Not every driver has this line.
                    port.write_data_terminal_ready(true).ok();
                }
                let reader = port.try_clone()?;
                (Line::Serial(port), Box::new(reader))
            }
        };
        let wanted = Arc::new(AtomicBool::new(true));
        let open = wanted.clone();
        let (end, ended) = channel();
        thread::spawn(move || {
            follow(reader, &open, receive);
            drop(end);
        });
        Ok(Self {
            line,
            baud,
            wanted,
            ended,
        })
    }

    pub fn send(&mut self, data: &[u8]) -> io::Result<()> {
        match &mut self.line {
            Line::Serial(port) => {
                for piece in data.chunks(PIECE) {
                    port.write_all(piece)?;
                    port.flush()?;
                    // The driver takes much more at once than the wires.
                    thread::sleep(time_on_wires(piece.len(), self.baud));
                }
                Ok(())
            }
            Line::Socket(stream) => stream.write_all(data),
        }
    }

    /// Resets an ESP32. Its boards connect the two control lines of the port
    /// with the reset and the boot pin of the chip.
    pub fn reset_esp(&mut self) -> io::Result<()> {
        if let Line::Serial(port) = &mut self.line {
            port.write_data_terminal_ready(false)?;
            for reset in [true, false] {
                port.write_request_to_send(reset)?;
                // Windows sends the first line of a USB port only together
                // with the second one.
                port.write_data_terminal_ready(false)?;
                thread::sleep(Duration::from_millis(100));
            }
        }
        Ok(())
    }
}

impl Drop for Port {
    fn drop(&mut self) {
        self.wanted.store(false, Ordering::Relaxed);
        // On Windows, nobody can open the port again before the thread lets it
        // go. Not without a limit, because `receive` may wait for the caller.
        self.ended.recv_timeout(WAIT * 4).ok();
    }
}

fn follow(
    mut reader: Box<dyn Read + Send>,
    wanted: &AtomicBool,
    mut receive: impl FnMut(Result<&[u8], io::Error>),
) {
    let mut buffer = [0; 4096];
    while wanted.load(Ordering::Relaxed) {
        let end = match reader.read(&mut buffer) {
            Ok(0) => io::Error::other("the port has closed"),
            Ok(count) => {
                receive(Ok(&buffer[..count]));
                continue;
            }
            Err(error) => match error.kind() {
                io::ErrorKind::TimedOut
                | io::ErrorKind::WouldBlock
                | io::ErrorKind::Interrupted => continue,
                _ => error,
            },
        };
        if wanted.load(Ordering::Relaxed) {
            receive(Err(end));
        }
        return;
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn tells_only_chips_with_usb_that_somebody_listens() {
        let port = |id: &str, usb, esp| PortInfo {
            id: id.into(),
            name: id.into(),
            usb,
            esp,
            serial_number: None,
        };
        let ports = [
            port("COM1", false, false),
            port("COM11", true, false),
            port("COM12", true, true),
        ];
        assert!(wants_ready(&ports, "COM11"));
        for other in ["COM1", "COM12", "COM2"] {
            assert!(!wants_ready(&ports, other), "{other}");
        }
    }

    #[test]
    fn sends_no_faster_than_the_wires() {
        assert_eq!(time_on_wires(PIECE, 115_200).as_micros(), 2777);
        assert_eq!(time_on_wires(PIECE, 0).as_secs(), 320);
    }

    /// The other end sees that the thread has closed its copy too.
    #[test]
    fn a_closed_port_is_free_at_once() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let id = format!("socket://{}", listener.local_addr().unwrap());
        let held = Arc::new(());
        let inside = held.clone();
        let port = Port::open(&id, 115_200, move |_| {
            let _held = &inside;
        });
        let port = port.unwrap();
        assert_eq!(Arc::strong_count(&held), 2);
        drop(port);
        assert_eq!(Arc::strong_count(&held), 1);
    }

    #[test]
    fn talks_to_a_socket() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let id = format!("socket://{}", listener.local_addr().unwrap());
        let (sender, received) = channel();
        let mut port = Port::open(&id, 115_200, move |data| {
            let data = data.map(<[u8]>::to_vec).map_err(|e| e.to_string());
            sender.send(data).ok();
        })
        .unwrap();
        let (mut other, _) = listener.accept().unwrap();
        other.write_all(b"hello").unwrap();
        assert_eq!(received.recv().unwrap().unwrap(), b"hello");
        port.send(b"yes").unwrap();
        let mut answer = [0; 3];
        other.read_exact(&mut answer).unwrap();
        assert_eq!(&answer, b"yes");
        drop(other);
        assert!(received.recv().unwrap().is_err());
    }
}
