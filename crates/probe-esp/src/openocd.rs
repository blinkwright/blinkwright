//! Commands for OpenOCD, the program that Espressif uses to debug its chips.
//!
//! It halts the chip when GDB connects, and may reset it. That is a setting,
//! which does nothing here, so that a running program goes on. Left empty, it
//! would get its default, which halts too.

use std::{
    io::{self, BufRead, BufReader, ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::ChildStderr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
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
/// All commands that this driver gives, without what follows them. A version
/// that lacks one says so when it connects, and not in the middle of debugging.
const COMMANDS: [&str; 20] = [
    "bp",
    "command mode",
    "flash erase_check",
    "flash erase_sector",
    "flash mdb",
    "get_reg",
    "halt",
    "program_esp",
    "rbp",
    "read_memory",
    "reset",
    "rwp",
    "set_reg",
    "target names",
    "targets",
    "wp",
    "write_memory",
    "[target current] arp_examine",
    "[target current] arp_poll",
    "[target current] curstate",
];
/// Commands that change nothing.
const READS: [&str; 3] = ["read_memory", "get_reg", "[target current] arp_poll"];
/// What it says when the USB port of the chip has lost data.
const LOST: [&str; 2] = ["libusb_bulk", "missing data from bitq"];
/// What it says when the chip was reset by something else, for RISC-V and
/// Xtensa cores.
const RESETS: [&str; 2] = ["unexpectedly reset", "Core was reset"];

pub struct OpenOcd {
    stream: TcpStream,
    /// What it reports, line by line.
    messages: Receiver<String>,
    /// What it reported about the last command that failed.
    told: Vec<String>,
    was_reset: Arc<AtomicBool>,
    /// Of the last command.
    number: u32,
    /// Its first line.
    greeting: String,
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
            in_any_version("gdb port disabled"),
            "-c".to_owned(),
            in_any_version("telnet port disabled"),
            "-c".to_owned(),
            in_any_version(&format!("tcl port {port}")),
        ];
        all.extend_from_slice(arguments);
        // Two cores that halt together have one port.
        all.push("-c".to_owned());
        all.push(format!(
            "[lindex [target names] 0] configure -gdb-port {gdb_port} -event gdb-attach \
             {{# keep it running}}"
        ));
        all.push("-c".to_owned());
        all.push(in_any_version("gdb memory_map disable"));
        let mut process = Process::start(program, &all)
            .map_err(|error| Error::VendorLibrary(format!("cannot start OpenOCD: {error}")))?;
        let (sender, messages) = channel();
        let was_reset = Arc::<AtomicBool>::default();
        if let Some(output) = process.messages() {
            let was_reset = was_reset.clone();
            thread::spawn(move || collect(output, &sender, &was_reset));
        }
        let start = Instant::now();
        // It listens only after it has found the chip.
        let stream = loop {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(stream) => break stream,
                Err(_) if !process.is_running() => {
                    let told = until(&messages, None);
                    return Err(failure(&told, "OpenOCD has ended"));
                }
                Err(_) if start.elapsed() > START => {
                    let told: Vec<_> = messages.try_iter().collect();
                    return Err(failure(&told, "OpenOCD does not answer"));
                }
                Err(_) => thread::sleep(Duration::from_millis(20)),
            }
        };
        stream.set_nodelay(true).map_err(connection)?;
        let mut openocd = Self {
            stream,
            messages,
            told: Vec::new(),
            was_reset,
            number: 0,
            greeting: String::new(),
            gdb_port,
            process,
        };
        openocd.ask(&format!("echo {{{}}}", mark(1)), ANSWER)?;
        let told = until(&openocd.messages, Some(1));
        // It listens also when it has not found the chip.
        if let Some(hint) = hint(told.iter().map(String::as_str)) {
            return Err(Error::Target(hint.into()));
        }
        openocd.greeting = told.into_iter().next().unwrap_or_default();
        Ok(openocd)
    }

    /// Such as `v0.12.0-esp32-20260831`.
    pub fn version(&self) -> &str {
        let text = self.greeting.strip_prefix("Open On-Chip Debugger");
        let text = text.unwrap_or(&self.greeting);
        text.split_whitespace().next().unwrap_or_default()
    }

    /// Looks whether this version has all commands, with those that only this
    /// chip needs.
    pub fn check_commands(&mut self, more: &[&str]) -> Result<()> {
        let missing = self.run_once(&missing_of(more), ANSWER)?;
        if missing.is_empty() {
            return Ok(());
        }
        let version = self.version();
        Err(Error::VendorLibrary(format!(
            "OpenOCD {version} lacks what Blinkwright needs: {missing}. Install another version of \
             ESP-IDF in Settings → Packages, or with `blinkwright install esp-idf`"
        )))
    }

    /// Whether the chip was reset since the last question.
    pub fn was_reset(&self) -> bool {
        self.was_reset.swap(false, Ordering::Relaxed)
    }

    pub fn run(&mut self, command: &str) -> Result<String> {
        self.run_for(command, ANSWER)
    }

    /// Each ESP-IDF brings its own version, and older ones can do less.
    pub fn knows(&mut self, command: &str) -> Result<bool> {
        let mode = self.run(&format!("command mode {command}"))?;
        Ok(mode != "unknown")
    }

    /// Reads can be repeated. The USB port of a chip loses data if it is used
    /// just when the program that starts changes the clocks.
    pub fn run_for(&mut self, command: &str, time: Duration) -> Result<String> {
        debug_assert!(is_listed(command), "{command} belongs in COMMANDS");
        let result = self.run_once(command, time);
        let is_read = READS.iter().any(|read| command.starts_with(read));
        if result.is_err() && is_read && self.lost_data() {
            return self.run_once(command, time);
        }
        result
    }

    fn lost_data(&self) -> bool {
        let mut lines = self.told.iter();
        lines.any(|line| LOST.iter().any(|text| line.contains(text)))
    }

    fn run_once(&mut self, command: &str, time: Duration) -> Result<String> {
        self.messages.try_iter().for_each(drop);
        self.ask(command, time)
    }

    fn ask(&mut self, command: &str, time: Duration) -> Result<String> {
        self.number = self.number.wrapping_add(1);
        let number = self.number;
        // The answer alone does not tell whether it is an error.
        let text = format!(
            "if {{[catch {{{command}}} r]}} {{echo {{{}}}; concat {number} ! $r}} \
             {{concat {number} = $r}}",
            mark(number)
        );
        let mut text = text.into_bytes();
        text.push(END);
        self.stream.write_all(&text).map_err(connection)?;
        self.stream
            .set_read_timeout(Some(time))
            .map_err(connection)?;
        let why = match receive(&mut self.stream, number) {
            Ok(Ok(result)) => return Ok(result),
            Ok(Err(why)) => {
                self.told = until(&self.messages, Some(number));
                why
            }
            Err(error) if error.kind() == ErrorKind::InvalidData => return Err(connection(error)),
            Err(error)
                if error.kind() == ErrorKind::UnexpectedEof || !self.process.is_running() =>
            {
                self.told = until(&self.messages, None);
                "OpenOCD has ended".into()
            }
            Err(_) => {
                self.told = self.messages.try_iter().collect();
                "OpenOCD does not answer".into()
            }
        };
        Err(failure(&self.told, &why))
    }
}

/// Asks for the commands that OpenOCD does not know.
fn missing_of(more: &[&str]) -> String {
    let all = COMMANDS.iter().chain(more);
    let all: Vec<_> = all.map(|command| format!("\"{command}\"")).collect();
    format!(
        "set missing {{}}; foreach one [list {}] \
         {{if {{[command mode $one] eq \"unknown\"}} {{lappend missing $one}}}}; \
         join $missing \", \"",
        all.join(" ")
    )
}

/// Whether the list has the first of these commands. Those of a kind of chips
/// begin with its name.
fn is_listed(command: &str) -> bool {
    let more = ["riscv ", "esp"];
    let starts = |known: &str| {
        let rest = command.strip_prefix(known);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', ';']))
    };
    COMMANDS.iter().any(|known| starts(known)) || more.iter().any(|kind| command.starts_with(kind))
}

/// The commands of its servers are two words, and were one until October 2024,
/// or until February 2025 for `telnet_port`.
fn in_any_version(command: &str) -> String {
    let old = command.replacen(' ', "_", 1);
    format!("if {{[catch {{{command}}}]}} {{{old}}}")
}

/// What OpenOCD writes behind its messages about a command, so that all of them
/// are read, also if this computer is busy.
fn mark(number: u32) -> String {
    format!("blinkwright {number}")
}

/// The messages before the mark with this number, or all until OpenOCD ends.
fn until(messages: &Receiver<String>, number: Option<u32>) -> Vec<String> {
    let mark = number.map(mark);
    let next = || messages.recv_timeout(ANSWER).ok();
    std::iter::from_fn(next)
        .take_while(|line| Some(line) != mark.as_ref())
        .collect()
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

fn collect(output: ChildStderr, messages: &Sender<String>, was_reset: &AtomicBool) {
    for line in BufReader::new(output)
        .split(b'\n')
        .map_while(|line| line.ok())
    {
        let line = String::from_utf8_lossy(&line).trim().to_owned();
        if RESETS.iter().any(|text| line.contains(text)) {
            was_reset.store(true, Ordering::Relaxed);
        }
        // Go on reading also if nobody wants them any more, or OpenOCD stops.
        messages.send(line).ok();
    }
}

fn connection(error: impl std::fmt::Display) -> Error {
    Error::Usb(format!("no connection to OpenOCD: {error}"))
}

/// OpenOCD explains most errors only in its messages.
fn failure(messages: &[String], why: &str) -> Error {
    explain(messages.iter().map(String::as_str), why)
}

/// Only the driver for J-Links writes "Failed to open device".
const JLINK_DRIVER: &str = "Windows uses SEGGER's own driver for this J-Link, and OpenOCD needs \
    WinUSB. In SEGGER's J-Link Configurator, right-click the J-Link, choose Configure and set USB \
    Driver (Windows) to WinUSB. Then connect the J-Link again";

/// macOS says the same if another program has the probe.
const NO_ACCESS: &str = if cfg!(target_os = "linux") {
    "this user may not open the USB device. Install the rules for probes in Settings → Tools, or with \
     `blinkwright install probe-rules`"
} else {
    "another program uses this probe. Close it, and connect again"
};

const OLDER: &str = "the OpenOCD of the installed ESP-IDF is older than this chip and does not know \
    it. Install a newer one in Settings → Packages, or with `blinkwright install esp-idf`";

/// Messages that stand for a common mistake, and what to do about it.
const HINTS: [(&str, &str); 8] = [
    ("Can't find target/", OLDER),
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
    ("LIBUSB_ERROR_ACCESS", NO_ACCESS),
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
        // An error in a script begins with the place of it.
        .filter_map(|line| Some(line.split_once("Error: ")?.1))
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
    use std::path::PathBuf;

    use super::*;

    /// `BLINKWRIGHT_OPENOCD` names another version than that of the installed
    /// ESP-IDF.
    fn program() -> Option<PathBuf> {
        let own = || tools::esp_idf().and_then(|idf| idf.program("openocd"));
        let program = std::env::var_os("BLINKWRIGHT_OPENOCD").map(Into::into);
        let program = program.or_else(own);
        if program.is_none() {
            eprintln!("skipped: OpenOCD is not installed");
        }
        program
    }

    /// What OpenOCD reads at its start for a chip that nobody asks.
    fn arguments(id: &str, begin: &str) -> [String; 6] {
        let target = format!("target/{id}.cfg");
        [
            "-c",
            // One that also the versions of 2024 have. Nobody opens it.
            "adapter driver esp_usb_jtag; transport select jtag",
            "-f",
            &target,
            "-c",
            begin,
        ]
        .map(str::to_owned)
    }

    /// The real program, with a chip that nobody asks.
    fn without_a_chip(program: &Path, id: &str) -> Result<OpenOcd> {
        // `init` would look for the chip.
        OpenOcd::start(program, &arguments(id, "noinit; flash init"))
    }

    /// The commands that OpenOCD does not know. Only `target init` adds those
    /// for the core. Then OpenOCD asks the adapter that nobody has opened, and
    /// ends 0.1 s after it began to listen. So this asks before it listens.
    fn missing(program: &Path, id: &str, more: &[&str]) -> String {
        let begin = format!(
            "noinit; target init; flash init; set found [{}]; echo \"missing: <$found>\"; shutdown",
            missing_of(more)
        );
        let output = std::process::Command::new(program)
            .args(arguments(id, &begin))
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stderr);
        let found = text
            .split_once("missing: <")
            .and_then(|(_, rest)| rest.split_once('>'));
        found.unwrap_or_else(|| panic!("{id}: {text}")).0.to_owned()
    }

    /// These know a new chip, but not its flash yet.
    const UNFINISHED: [(&str, &str); 1] = [("v0.12.0-esp32-20250707", "esp32h4")];

    #[test]
    fn openocd_has_all_commands_for_each_chip() {
        let Some(program) = program() else {
            return;
        };
        for family in probe::esp::FAMILIES {
            let mut openocd = match without_a_chip(&program, family.id) {
                Ok(openocd) => openocd,
                Err(error) if error.to_string().contains(OLDER) => {
                    println!("{}: {error}", family.name);
                    continue;
                }
                Err(error) => panic!("{}: {error}", family.name),
            };
            let more = crate::commands_for(&family);
            let more: Vec<_> = more.iter().map(String::as_str).collect();
            let missing = missing(&program, family.id, &more);
            if !missing.is_empty() {
                let name = family.name;
                let is_known = UNFINISHED.contains(&(openocd.version(), family.id));
                assert!(is_known, "{name} lacks {missing}");
                println!("{name} lacks {missing}");
                continue;
            }
            println!("{}: {}", openocd.version(), family.name);
            let error = openocd.check_commands(&["flash no_such_one"]).unwrap_err();
            let error = error.to_string();
            assert!(error.contains("flash no_such_one. Install"), "{error}");
        }
    }

    /// Versions before August 2024 lack a command, and connecting must not fail
    /// for that.
    #[test]
    fn asks_whether_openocd_knows_a_command() {
        let Some(program) = program() else {
            return;
        };
        let mut openocd = without_a_chip(&program, "esp32c6").unwrap();
        assert!(openocd.knows("esp compression").unwrap());
        assert!(!openocd.knows("esp no_such_command").unwrap());
        assert!(openocd.run("esp no_such_command").is_err());
    }

    #[test]
    fn knows_its_own_commands() {
        assert!(is_listed("halt") && is_listed("reset halt") && is_listed("bp 0x42000000 4 hw"));
        assert!(is_listed(
            "[target current] arp_poll; [target current] curstate"
        ));
        assert!(!is_listed("bpx 1") && !is_listed("mdw 0"));
    }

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
        let script = ["embedded:startup.tcl:28: Error: invalid command name \"gdb\""];
        assert!(text(&script, "x").ends_with("invalid command name \"gdb\""));
    }

    #[test]
    fn tells_that_openocd_is_older_than_the_chip() {
        let Some(program) = program() else {
            return;
        };
        let started = without_a_chip(&program, "esp32_of_tomorrow");
        let error = started.err().unwrap().to_string();
        assert!(error.contains(OLDER), "{error}");
    }
}
