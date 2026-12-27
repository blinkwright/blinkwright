//! Serial ports: which there are, and an open one. A port can also be a
//! socket, `socket://host:port`, as emulators and other computers offer it.

use std::{
    io::{self, Read, Write},
    net::TcpStream,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, channel},
    },
    thread,
    time::Duration,
};

use serialport::{DataBits, Parity, SerialPort, SerialPortType, StopBits};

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
        .filter(|port| has_hardware(Path::new("/sys/class/tty"), &port.port_name))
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
                name: full_name(product, short),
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

/// Linux has 32 ports of old computers, `ttyS0` to `ttyS31`, also without any.
/// Those that nobody built in have the type 0.
fn has_hardware(system: &Path, port: &str) -> bool {
    let name = port.rsplit('/').next().unwrap_or_default();
    let kind = std::fs::read_to_string(system.join(name).join("type"));
    !kind.is_ok_and(|kind| kind.trim() == "0")
}

/// Windows already puts the name of the port behind that of the product.
fn full_name(product: Option<String>, short: &str) -> String {
    match product {
        Some(product) if product.ends_with(&format!("({short})")) => product,
        Some(product) => format!("{product} ({short})"),
        None => short.to_owned(),
    }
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

/// How long the wires need: up to twelve bits for each byte, usually ten.
fn time_on_wires(bytes: usize, bits: f64, baud: u32) -> Duration {
    Duration::from_secs_f64(bytes as f64 * bits / f64::from(baud.max(1)))
}

/// How each letter is sent, such as `8N1`: eight bits, no parity, one stop bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    data: DataBits,
    parity: Parity,
    stop: StopBits,
}

impl Default for Format {
    fn default() -> Self {
        Self {
            data: DataBits::Eight,
            parity: Parity::None,
            stop: StopBits::One,
        }
    }
}

impl std::str::FromStr for Format {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let wrong = || {
            format!(
                "`{text}` is no format of a serial port. Write 8N1, which is the usual one, or \
                 another such as 7E1 or 8O1: the data bits, the parity (N, E or O) and the stop \
                 bits"
            )
        };
        let letters: Vec<_> = text.trim().chars().collect();
        let &[data, parity, stop] = letters.as_slice() else {
            return Err(wrong());
        };
        Ok(Self {
            data: match data {
                '7' => DataBits::Seven,
                '8' => DataBits::Eight,
                _ => return Err(wrong()),
            },
            parity: match parity.to_ascii_uppercase() {
                'N' => Parity::None,
                'E' => Parity::Even,
                'O' => Parity::Odd,
                _ => return Err(wrong()),
            },
            stop: match stop {
                '1' => StopBits::One,
                '2' => StopBits::Two,
                _ => return Err(wrong()),
            },
        })
    }
}

/// An open port. Closes when it is dropped.
pub struct Port {
    line: Line,
    baud: u32,
    bits: f64,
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
        Self::open_as(id, baud, Format::default(), receive)
    }

    pub fn open_as(
        id: &str,
        baud: u32,
        format: Format,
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
                let mut port = serialport::new(id, baud)
                    .data_bits(format.data)
                    .parity(format.parity)
                    .stop_bits(format.stop)
                    .timeout(WAIT)
                    .open()?;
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
        // The serial port of a J-Link knows no format, and passes the parity on.
        let mask = if format.data == DataBits::Seven {
            0x7F
        } else {
            0xFF
        };
        thread::spawn(move || {
            follow(reader, &open, mask, receive);
            drop(end);
        });
        Ok(Self {
            line,
            baud,
            bits: if format == Format::default() {
                10.
            } else {
                12.
            },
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
                    thread::sleep(time_on_wires(piece.len(), self.bits, self.baud));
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
    mask: u8,
    mut receive: impl FnMut(Result<&[u8], io::Error>),
) {
    let mut buffer = [0; 4096];
    while wanted.load(Ordering::Relaxed) {
        let end = match reader.read(&mut buffer) {
            Ok(0) => io::Error::other("the port has closed"),
            Ok(count) => {
                buffer[..count].iter_mut().for_each(|byte| *byte &= mask);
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
    fn leaves_out_ports_without_hardware() {
        let system = std::env::temp_dir().join(format!("blinkwright-tty-{}", std::process::id()));
        for (name, kind) in [("ttyS0", "4\n"), ("ttyS1", "0\n")] {
            std::fs::create_dir_all(system.join(name)).unwrap();
            std::fs::write(system.join(name).join("type"), kind).unwrap();
        }
        let is_there = |port| has_hardware(&system, port);
        assert!(is_there("/dev/ttyS0"));
        assert!(!is_there("/dev/ttyS1"));
        // Those on USB have no type, and neither have those of other systems.
        assert!(is_there("/dev/ttyACM0"));
        assert!(is_there("COM3"));
        std::fs::remove_dir_all(system).unwrap();
    }

    #[test]
    fn names_a_port_once() {
        let name = |product: &str, short| full_name(Some(product.into()), short);
        assert_eq!(name("STLink (COM6)", "COM6"), "STLink (COM6)");
        assert_eq!(name("STLink", "ttyACM0"), "STLink (ttyACM0)");
        assert_eq!(full_name(None, "COM3"), "COM3");
    }

    #[test]
    fn reads_the_format_of_a_port() {
        assert_eq!("8N1".parse(), Ok(Format::default()));
        let other: Format = " 7o2".parse().unwrap();
        assert_eq!(other.data, DataBits::Seven);
        assert_eq!((other.parity, other.stop), (Parity::Odd, StopBits::Two));
        for wrong in ["", "8", "9N1", "8X1", "8N3", "8N1x"] {
            assert!(wrong.parse::<Format>().unwrap_err().contains("8N1"));
        }
    }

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
        assert_eq!(time_on_wires(PIECE, 10., 115_200).as_micros(), 2777);
        assert_eq!(time_on_wires(PIECE, 10., 0).as_secs(), 320);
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
    fn seven_bits_come_without_the_parity() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let id = format!("socket://{}", listener.local_addr().unwrap());
        for (format, expected) in [("7O1", b"UART"), ("8N1", b"U\xC1RT")] {
            let (sender, received) = channel();
            let port = Port::open_as(&id, 9600, format.parse().unwrap(), move |data| {
                sender.send(data.map(<[u8]>::to_vec)).ok();
            });
            let (mut board, _) = listener.accept().unwrap();
            board.write_all(b"U\xC1RT").unwrap();
            let wait = Duration::from_secs(10);
            let mut text = Vec::new();
            while text.len() < 4 {
                text.extend(received.recv_timeout(wait).unwrap().unwrap());
            }
            assert_eq!(text, expected);
            drop(port);
        }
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
