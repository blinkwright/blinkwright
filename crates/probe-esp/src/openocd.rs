//! Commands for OpenOCD, the program that Espressif uses to debug its chips.
//!
//! It halts the chip when GDB connects, and may reset it. That is a setting,
//! which does nothing here, so that a running program goes on. Left empty, it
//! would get its default, which halts too.

use std::{
    collections::VecDeque,
    io::{self, BufRead, BufReader, ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::ChildStderr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use probe::{Error, Result, process::Process};

/// Finding the chip takes about a second.
const START: Duration = Duration::from_secs(15);
/// It tries for up to 13 seconds to reach a chip that has lost data.
const ANSWER: Duration = Duration::from_secs(20);
/// Ends each command and each answer.
const END: u8 = 0x1A;
/// So many of the last messages are kept, to explain an error.
const MESSAGES: usize = 40;
/// Commands that change nothing.
const READS: [&str; 3] = ["read_memory", "get_reg", "[target current] arp_poll"];
/// What it says when the USB port of the chip has lost data.
const LOST: [&str; 2] = ["libusb_bulk", "missing data from bitq"];
/// What it says when the chip was reset by something else, for RISC-V and
/// Xtensa cores.
const RESETS: [&str; 2] = ["unexpectedly reset", "Core was reset"];

type Messages = Arc<Mutex<VecDeque<String>>>;

pub struct OpenOcd {
    stream: TcpStream,
    messages: Messages,
    was_reset: Arc<AtomicBool>,
    /// Of the last command.
    number: u32,
    /// Its first line.
    pub version: String,
    /// Where it serves GDB.
    pub gdb_port: u16,
    process: Process,
}

impl OpenOcd {
    /// Starts it and waits until it has found the chip. `arguments` describe
    /// the probe and the chip.
    pub fn start(program: &Path, arguments: &[String]) -> Result<Self> {
        let (port, gdb_port) = (free_port()?, free_port()?);
        let mut all = vec![
            "-c".to_owned(),
            "gdb port disabled; telnet port disabled".to_owned(),
            "-c".to_owned(),
            format!("tcl port {port}"),
        ];
        all.extend_from_slice(arguments);
        // Two cores that halt together have one port.
        all.push("-c".to_owned());
        all.push(format!(
            "[lindex [target names] 0] configure -gdb-port {gdb_port} -event gdb-attach \
             {{# keep it running}}; \
             gdb memory_map disable"
        ));
        let mut process = Process::start(program, &all)
            .map_err(|error| Error::VendorLibrary(format!("cannot start OpenOCD: {error}")))?;
        let messages = Messages::default();
        let was_reset = Arc::<AtomicBool>::default();
        if let Some(output) = process.messages() {
            let (messages, was_reset) = (messages.clone(), was_reset.clone());
            thread::spawn(move || collect(output, &messages, &was_reset));
        }
        let start = Instant::now();
        // It listens only after it has found the chip.
        let stream = loop {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(stream) => break stream,
                Err(_) if !process.is_running() => {
                    // The last messages may still be on their way.
                    thread::sleep(Duration::from_millis(50));
                    return Err(failure(&messages, "OpenOCD has ended"));
                }
                Err(_) if start.elapsed() > START => {
                    return Err(failure(&messages, "OpenOCD does not answer"));
                }
                Err(_) => thread::sleep(Duration::from_millis(20)),
            }
        };
        // It listens also when it has not found the chip.
        let known = hint(lock(&messages).iter().map(String::as_str));
        if let Some(hint) = known {
            return Err(Error::Target(hint.into()));
        }
        stream.set_nodelay(true).map_err(connection)?;
        let version = lock(&messages).front().cloned().unwrap_or_default();
        Ok(Self {
            stream,
            messages,
            was_reset,
            number: 0,
            version,
            gdb_port,
            process,
        })
    }

    /// Whether the chip was reset since the last question.
    pub fn was_reset(&self) -> bool {
        self.was_reset.swap(false, Ordering::Relaxed)
    }

    pub fn run(&mut self, command: &str) -> Result<String> {
        self.run_for(command, ANSWER)
    }

    /// Reads can be repeated. The USB port of a chip loses data if it is used
    /// just when the program that starts changes the clocks.
    pub fn run_for(&mut self, command: &str, time: Duration) -> Result<String> {
        let result = self.run_once(command, time);
        let is_read = READS.iter().any(|read| command.starts_with(read));
        if result.is_err() && is_read && self.lost_data() {
            return self.run_once(command, time);
        }
        result
    }

    fn lost_data(&self) -> bool {
        let messages = lock(&self.messages);
        let mut lines = messages.iter();
        lines.any(|line| LOST.iter().any(|text| line.contains(text)))
    }

    fn run_once(&mut self, command: &str, time: Duration) -> Result<String> {
        lock(&self.messages).clear();
        self.number = self.number.wrapping_add(1);
        let number = self.number;
        // The answer alone does not tell whether it is an error.
        let text = format!(
            "if {{[catch {{{command}}} r]}} {{concat {number} ! $r}} {{concat {number} = $r}}"
        );
        let mut text = text.into_bytes();
        text.push(END);
        self.stream.write_all(&text).map_err(connection)?;
        self.stream
            .set_read_timeout(Some(time))
            .map_err(connection)?;
        match receive(&mut self.stream, number) {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(why)) => Err(failure(&self.messages, &why)),
            Err(error) if error.kind() == ErrorKind::InvalidData => Err(connection(error)),
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => {
                Err(failure(&self.messages, "OpenOCD has ended"))
            }
            Err(_) if !self.process.is_running() => {
                Err(failure(&self.messages, "OpenOCD has ended"))
            }
            Err(_) => Err(failure(&self.messages, "OpenOCD does not answer")),
        }
    }
}

/// The result or the error of the command with this number. Answers to earlier
/// commands, for which nobody waits any more, are left out.
fn receive(stream: &mut impl Read, number: u32) -> io::Result<std::result::Result<String, String>> {
    let mut answer = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        while let Some(end) = answer.iter().position(|byte| *byte == END) {
            let rest = answer.split_off(end + 1);
            answer.pop();
            let text = String::from_utf8_lossy(&answer).into_owned();
            let (found, text) = text.split_once(' ').unwrap_or((&text, ""));
            if found.parse() == Ok(number) {
                return match text.split_at_checked(1) {
                    Some(("=", result)) => Ok(Ok(result.trim().to_owned())),
                    Some(("!", why)) => Ok(Err(why.trim().to_owned())),
                    _ => Err(io::Error::new(ErrorKind::InvalidData, "an empty answer")),
                };
            }
            answer = rest;
        }
        match stream.read(&mut buffer) {
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(count) => answer.extend_from_slice(&buffer[..count]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

impl Drop for OpenOcd {
    /// It lets the probe go when it ends in order.
    fn drop(&mut self) {
        let text = [b"shutdown".as_slice(), &[END]].concat();
        if self.stream.write_all(&text).is_err() {
            return;
        }
        let start = Instant::now();
        while self.process.is_running() && start.elapsed() < Duration::from_secs(2) {
            thread::sleep(Duration::from_millis(10));
        }
    }
}

/// OpenOCD cannot choose a port itself and report it.
fn free_port() -> Result<u16> {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(connection)
}

fn lock(messages: &Messages) -> std::sync::MutexGuard<'_, VecDeque<String>> {
    messages.lock().unwrap_or_else(|broken| broken.into_inner())
}

fn collect(output: ChildStderr, messages: &Messages, was_reset: &AtomicBool) {
    for line in BufReader::new(output)
        .split(b'\n')
        .map_while(|line| line.ok())
    {
        let line = String::from_utf8_lossy(&line).trim().to_owned();
        if RESETS.iter().any(|text| line.contains(text)) {
            was_reset.store(true, Ordering::Relaxed);
        }
        let mut messages = lock(messages);
        if messages.len() == MESSAGES {
            messages.pop_front();
        }
        messages.push_back(line);
    }
}

fn connection(error: impl std::fmt::Display) -> Error {
    Error::Usb(format!("no connection to OpenOCD: {error}"))
}

/// OpenOCD explains most errors only in its messages.
fn failure(messages: &Messages, why: &str) -> Error {
    let messages = lock(messages);
    explain(messages.iter().map(String::as_str), why)
}

/// Only the driver for J-Links writes "Failed to open device".
const JLINK_DRIVER: &str = "Windows uses SEGGER's own driver for this J-Link, and OpenOCD needs \
    WinUSB. In SEGGER's J-Link Configurator, right-click the J-Link, choose Configure and set USB \
    Driver (Windows) to WinUSB. Then connect the J-Link again";

/// Messages that stand for a common mistake, and what to do about it.
const HINTS: [(&str, &str); 7] = [
    (
        "Failed to open device: LIBUSB_ERROR_NOT_FOUND",
        JLINK_DRIVER,
    ),
    (
        "Failed to open device: LIBUSB_ERROR_NOT_SUPPORTED",
        JLINK_DRIVER,
    ),
    (
        "No J-Link device found",
        "OpenOCD cannot open the J-Link. Close other programs that use it",
    ),
    (
        "could not find or open device",
        "the USB port of the chip does not answer. If it did before, unplug its cable for a moment. \
         Otherwise connect the cable to the port marked USB, not UART or COM. On Windows, install \
         Espressif's driver",
    ),
    (
        "LIBUSB_ERROR_ACCESS",
        "this user may not open the USB device. Install the udev rules of OpenOCD",
    ),
    (
        "all ones",
        "the chip does not answer. Check the power and the JTAG wires",
    ),
    (
        "all zeroes",
        "the chip does not answer. Check the power and the JTAG wires",
    ),
];

fn hint<'a>(mut messages: impl Iterator<Item = &'a str>) -> Option<&'static str> {
    messages.find_map(|line| {
        let known = HINTS.iter().find(|(text, _)| line.contains(text));
        known.map(|(_, hint)| *hint)
    })
}

fn explain<'a>(messages: impl DoubleEndedIterator<Item = &'a str> + Clone, why: &str) -> Error {
    if let Some(hint) = hint(messages.clone()) {
        return Error::Target(hint.into());
    }
    let error = messages
        .filter_map(|line| line.strip_prefix("Error:"))
        .next_back();
    let text = match (error, why) {
        (Some(error), _) => error.trim(),
        (None, "") => "OpenOCD reports an error without a reason",
        (None, why) => why,
    };
    Error::Target(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_driver_that_a_jlink_needs() {
        let messages = [
            "Warn : Failed to open device: LIBUSB_ERROR_NOT_FOUND",
            "Error: No J-Link device found",
        ];
        let Error::Target(text) = explain(messages.into_iter(), "") else {
            panic!("another kind of error");
        };
        assert!(text.contains("WinUSB"), "{text}");
        let Error::Target(text) = explain(messages[1..].iter().copied(), "") else {
            panic!("another kind of error");
        };
        assert!(text.contains("other programs"), "{text}");
    }

    #[test]
    fn finds_its_answer_among_late_ones() {
        let answer = |text: &str, number| {
            let bytes = text.replace('|', "\u{1a}");
            receive(&mut bytes.as_bytes(), number)
        };
        assert_eq!(answer("7 = running|", 7).unwrap().unwrap(), "running");
        let late = "6 ! Failed to read memory|7 = 0x1 0x2|";
        assert_eq!(answer(late, 7).unwrap().unwrap(), "0x1 0x2");
        assert_eq!(
            answer(late, 6).unwrap().unwrap_err(),
            "Failed to read memory"
        );
        assert_eq!(answer("7 =|", 7).unwrap().unwrap(), "");
        assert!(answer("6 = late|", 7).is_err());
    }

    #[test]
    fn explains_errors() {
        let text = |lines: &[&str], why| explain(lines.iter().copied(), why).to_string();
        let usb = ["Error: esp_usb_jtag: could not find or open device!"];
        assert!(text(&usb, "").contains("marked USB"));
        let other = ["Info : fine", "Error: [esp32c3] no", "Info : end"];
        assert_eq!(text(&other, "x"), "target error: [esp32c3] no");
        assert_eq!(text(&["Info : fine"], "x"), "target error: x");
    }
}
