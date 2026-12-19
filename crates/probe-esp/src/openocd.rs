//! Commands for OpenOCD, the program that Espressif uses to debug its chips.
//!
//! OpenOCD can pretend to be a GDB server too. But then it halts the chip when
//! someone connects, and may reset it. Its command port does only what it is
//! told.

use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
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
const ANSWER: Duration = Duration::from_secs(10);
/// Ends each command and each answer.
const END: u8 = 0x1A;
/// So many of the last messages are kept, to explain an error.
const MESSAGES: usize = 40;
/// What it says when the chip was reset by something else, for RISC-V and
/// Xtensa cores.
const RESETS: [&str; 2] = ["unexpectedly reset", "Core was reset"];

type Messages = Arc<Mutex<VecDeque<String>>>;

pub struct OpenOcd {
    stream: TcpStream,
    messages: Messages,
    was_reset: Arc<AtomicBool>,
    /// Its first line.
    pub version: String,
    process: Process,
}

impl OpenOcd {
    /// Starts it and waits until it has found the chip. `arguments` describe
    /// the probe and the chip.
    pub fn start(program: &Path, arguments: &[String]) -> Result<Self> {
        let port = free_port()?;
        let mut all = vec![
            "-c".to_owned(),
            "gdb port disabled; telnet port disabled".to_owned(),
            "-c".to_owned(),
            format!("tcl port {port}"),
        ];
        all.extend_from_slice(arguments);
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
            version,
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

    pub fn run_for(&mut self, command: &str, time: Duration) -> Result<String> {
        lock(&self.messages).clear();
        // The answer alone does not tell whether it is an error.
        let text = format!("if {{[catch {{{command}}} r]}} {{concat ! $r}} {{concat = $r}}");
        let mut text = text.into_bytes();
        text.push(END);
        self.stream.write_all(&text).map_err(connection)?;
        self.stream
            .set_read_timeout(Some(time))
            .map_err(connection)?;
        let mut answer = Vec::new();
        let mut buffer = [0; 4096];
        while answer.last() != Some(&END) {
            match self.stream.read(&mut buffer) {
                Ok(0) => return Err(failure(&self.messages, "OpenOCD has ended")),
                Ok(count) => answer.extend_from_slice(&buffer[..count]),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) if !self.process.is_running() => {
                    return Err(failure(&self.messages, "OpenOCD has ended"));
                }
                Err(_) => return Err(failure(&self.messages, "OpenOCD does not answer")),
            }
        }
        answer.pop();
        let answer = String::from_utf8_lossy(&answer);
        match answer.split_at_checked(1) {
            Some(("=", result)) => Ok(result.trim().to_owned()),
            Some((_, why)) => Err(failure(&self.messages, why.trim())),
            None => Err(connection("an empty answer")),
        }
    }
}

impl Drop for OpenOcd {
    /// It removes its breakpoints from the chip when it ends in order.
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

/// Messages that stand for a common mistake, and what to do about it.
const HINTS: [(&str, &str); 5] = [
    (
        "No J-Link device found",
        "OpenOCD cannot open the J-Link. Close other programs that use it",
    ),
    (
        "could not find or open device",
        "the USB port of the chip does not answer. Connect the cable to the port marked USB, not \
         UART or COM. On Windows, install Espressif's driver",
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
    fn explains_errors() {
        let text = |lines: &[&str], why| explain(lines.iter().copied(), why).to_string();
        let usb = ["Error: esp_usb_jtag: could not find or open device!"];
        assert!(text(&usb, "").contains("marked USB"));
        let other = ["Info : fine", "Error: [esp32c3] no", "Info : end"];
        assert_eq!(text(&other, "x"), "target error: [esp32c3] no");
        assert_eq!(text(&["Info : fine"], "x"), "target error: x");
    }
}
