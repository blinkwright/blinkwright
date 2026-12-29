//! Client for the GDB remote protocol: `$text#checksum`.

use std::{
    collections::HashMap,
    io::{ErrorKind, Read, Write},
    thread,
    time::{Duration, Instant},
};

use probe::{Access, Error, Halt, Register, Result, Watchpoint};

use crate::{
    address::{Address, Stream},
    connection,
};

const TIMEOUT: Duration = Duration::from_secs(3);
const START_TIMEOUT: Duration = Duration::from_secs(10);
/// QEMU accepts packets of 4096 characters.
const CHUNK: usize = 1024;

pub struct Gdb {
    stream: Stream,
    received: Vec<u8>,
    running: bool,
    reason: Halt,
    /// The address of the watchpoint that stopped the program.
    hit: Option<u32>,
    watched: Vec<Watchpoint>,
    /// QEMU's numbers of the registers, by name.
    numbers: HashMap<String, u32>,
}

/// Connects as soon as the emulator is ready.
pub fn open(address: &Address) -> Result<Stream> {
    let start = Instant::now();
    loop {
        match address.connect() {
            Ok(stream) => {
                stream.set_read_timeout(Some(TIMEOUT)).map_err(connection)?;
                return Ok(stream);
            }
            Err(error) if start.elapsed() > START_TIMEOUT => return Err(connection(error)),
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    }
}

impl Gdb {
    pub fn connect(address: &Address, known: Option<HashMap<String, u32>>) -> Result<Self> {
        let mut gdb = Self {
            stream: open(address)?,
            received: Vec::new(),
            running: false,
            reason: Halt::Request,
            hit: None,
            watched: Vec::new(),
            numbers: HashMap::new(),
        };
        // Steps must not enter interrupts, and time stands still meanwhile.
        gdb.request("Qqemu.sstep=0x7")?;
        gdb.request("?")?;
        gdb.request("qSupported:xmlRegisters=arm")?;
        gdb.numbers = match known {
            Some(numbers) => numbers,
            None => gdb.describe_registers()?,
        };
        Ok(gdb)
    }

    /// The cores have different registers, so QEMU describes them in files.
    fn describe_registers(&mut self) -> Result<HashMap<String, u32>> {
        let mut next = 0;
        let mut numbers = HashMap::new();
        let list = self.file("target.xml")?;
        read_numbers(&list, &mut next, &mut numbers);
        for part in list.split("<xi:include").skip(1) {
            if let Some(name) = attribute(part, "href") {
                let file = self.file(&name)?;
                read_numbers(&file, &mut next, &mut numbers);
            }
        }
        Ok(numbers)
    }

    fn file(&mut self, name: &str) -> Result<String> {
        let mut text = String::new();
        loop {
            let at = text.len();
            let answer = self.request(&format!("qXfer:features:read:{name}:{at:x},800"))?;
            // `m` says that more follows, `l` that this is the last part.
            let Some(part) = answer.strip_prefix(['m', 'l']) else {
                return Err(connection("it does not describe its registers"));
            };
            text.push_str(part);
            if answer.starts_with('l') || part.is_empty() {
                return Ok(text);
            }
        }
    }

    /// QEMU's number, and whether it is the upper half of a register with 64
    /// bits: `s3` is the upper half of `d1`.
    fn locate(&mut self, register: Register) -> Result<(u32, Option<bool>)> {
        let mut name = register.name();
        if let Some(&base) = self.numbers.get("windowbase")
            && let Some(number) = name.strip_prefix('a').and_then(|n| n.parse::<u32>().ok())
        {
            // The functions of an Xtensa core see a part of a ring.
            let base = self.read_number(base, register)?;
            let base = u32::from(base.first().copied().unwrap_or(0));
            name = format!("ar{}", (base * 4 + number) % 64);
        }
        let half = match register.0 {
            0x40..=0x5F => Some(register.0 % 2 == 1),
            _ => None,
        };
        let name = match half {
            Some(_) => format!("d{}", (register.0 - 0x40) / 2),
            None => name,
        };
        // Both names are usual for this register of RISC-V.
        let other = if name == "s0" { "fp" } else { "" };
        let number = self.numbers.get(&name).or_else(|| self.numbers.get(other));
        let number = number.copied();
        let number = number.ok_or_else(|| {
            Error::Unsupported(format!("the emulator does not give {}", register.name()))
        })?;
        Ok((number, half))
    }

    pub fn reason(&self) -> Halt {
        self.reason
    }

    pub fn is_running(&mut self) -> Result<bool> {
        if self.running {
            self.stream.set_nonblocking(true).map_err(connection)?;
            let stop = self.receive();
            self.stream.set_nonblocking(false).map_err(connection)?;
            if let Some(stop) = stop? {
                self.stopped(&stop)?;
            }
        }
        Ok(self.running)
    }

    fn stopped(&mut self, packet: &str) -> Result<()> {
        self.running = false;
        self.hit = watched_address(packet);
        // Signal 5 is a breakpoint or a step, signal 2 is our own request.
        let signal = packet.get(1..3);
        self.reason = if self.hit.is_some() {
            Halt::Watchpoint
        } else if signal == Some("05") {
            Halt::Breakpoint
        } else {
            Halt::Request
        };
        if self.hit.is_some() {
            self.finish_access()?;
        }
        Ok(())
    }

    /// QEMU stops before the instruction that uses the variable, real chips
    /// stop after it. Without this step it would stop there again and again. If
    /// the access came together with a request to halt, QEMU already stands
    /// behind it. Then this step moves nothing, and a second one would leave the
    /// function, so this does not use `one_instruction`.
    fn finish_access(&mut self) -> Result<()> {
        for watchpoint in self.watched.clone() {
            self.point(
                false,
                kind_of(&watchpoint),
                watchpoint.address,
                watchpoint.size,
            )?;
        }
        self.request("s")?;
        for watchpoint in self.watched.clone() {
            self.point(
                true,
                kind_of(&watchpoint),
                watchpoint.address,
                watchpoint.size,
            )?;
        }
        Ok(())
    }

    /// While the computer is busy, QEMU 10.0 sometimes answers that it made a
    /// step and has executed nothing. Then the same breakpoint counts twice.
    /// Asking again does no harm to an instruction that jumps to itself.
    fn one_instruction(&mut self) -> Result<String> {
        let before = self.read_register(Register::PC)?;
        let stop = self.request("s")?;
        if watched_address(&stop).is_some() || self.read_register(Register::PC)? != before {
            return Ok(stop);
        }
        self.request("s")
    }

    pub fn halt(&mut self) -> Result<()> {
        if self.is_running()? {
            self.stream.write_all(&[3]).map_err(connection)?;
            let stop = self.packet()?;
            self.stopped(&stop)?;
            // When our request comes together with the access to a watched
            // variable, QEMU reports the access later, at a wrong place. One
            // more instruction brings it out.
            if self.reason == Halt::Request && !self.watched.is_empty() {
                self.step()?;
            }
        }
        Ok(())
    }

    pub fn run(&mut self) -> Result<()> {
        if !self.is_running()? {
            self.send("c")?;
            self.running = true;
        }
        Ok(())
    }

    pub fn step(&mut self) -> Result<()> {
        let stop = self.one_instruction()?;
        self.stopped(&stop)?;
        if self.hit.is_none() {
            self.reason = Halt::Request;
        }
        Ok(())
    }

    pub fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        let mut address = address;
        for part in data.chunks_mut(CHUNK) {
            let answer = self.request(&format!("m{address:x},{:x}", part.len()))?;
            let bytes = from_hex(&answer).filter(|bytes| bytes.len() == part.len());
            let Some(bytes) = bytes else {
                return Err(Error::Target(format!("cannot read {address:#010x}")));
            };
            part.copy_from_slice(&bytes);
            address = address.wrapping_add(part.len() as u32);
        }
        Ok(())
    }

    pub fn write_memory(&mut self, address: u32, data: &[u8]) -> Result<()> {
        let mut address = address;
        for part in data.chunks(CHUNK) {
            let text = to_hex(part);
            let answer = self.request(&format!("M{address:x},{:x}:{text}", part.len()))?;
            if answer != "OK" {
                return Err(Error::Target(format!("cannot write {address:#010x}")));
            }
            address = address.wrapping_add(part.len() as u32);
        }
        Ok(())
    }

    pub fn read_register(&mut self, register: Register) -> Result<u32> {
        let (number, half) = self.locate(register)?;
        let bytes = self.read_number(number, register)?;
        let start = if half == Some(true) { 4 } else { 0 };
        bytes
            .get(start..start + 4)
            .map(|bytes| u32::from_le_bytes(bytes.try_into().expect("four bytes")))
            .ok_or_else(|| Error::Target(format!("cannot read {}", register.name())))
    }

    fn read_number(&mut self, number: u32, register: Register) -> Result<Vec<u8>> {
        let answer = self.request(&format!("p{number:x}"))?;
        from_hex(&answer).ok_or_else(|| Error::Target(format!("cannot read {}", register.name())))
    }

    pub fn write_register(&mut self, register: Register, value: u32) -> Result<()> {
        let (number, half) = self.locate(register)?;
        let mut bytes = value.to_le_bytes().to_vec();
        if let Some(upper) = half {
            // The other half stays as it is.
            let mut both = self.read_number(number, register)?;
            let start = if upper { 4 } else { 0 };
            if let Some(part) = both.get_mut(start..start + 4) {
                part.copy_from_slice(&bytes);
            }
            bytes = both;
        }
        let answer = self.request(&format!("P{number:x}={}", to_hex(&bytes)))?;
        if answer != "OK" {
            return Err(Error::Target(format!("cannot write {}", register.name())));
        }
        Ok(())
    }

    pub fn breakpoint(&mut self, set: bool, address: u32) -> Result<()> {
        self.point(set, '1', address, 2)
    }

    pub fn watchpoint(&mut self, set: bool, watchpoint: &Watchpoint) -> Result<()> {
        let kind = kind_of(watchpoint);
        self.point(set, kind, watchpoint.address, watchpoint.size)?;
        self.watched.retain(|known| known != watchpoint);
        if set {
            self.watched.push(*watchpoint);
        }
        Ok(())
    }

    pub fn take_watchpoint_hit(&mut self) -> Option<u32> {
        self.hit.take()
    }

    /// `Z` sets and `z` clears. Both do nothing the second time.
    fn point(&mut self, set: bool, kind: char, address: u32, size: u32) -> Result<()> {
        let running = self.is_running()?;
        if running {
            self.halt()?;
        }
        let action = if set { 'Z' } else { 'z' };
        let answer = self.request(&format!("{action}{kind},{address:x},{size:x}"))?;
        if running && self.reason == Halt::Request {
            self.run()?;
        }
        if answer != "OK" && set {
            return Err(Error::Target(format!(
                "the emulator cannot stop at {address:#010x}"
            )));
        }
        Ok(())
    }

    fn request(&mut self, text: &str) -> Result<String> {
        self.send(text)?;
        self.packet()
    }

    fn send(&mut self, text: &str) -> Result<()> {
        let sum = checksum(text.as_bytes());
        let packet = format!("${text}#{sum:02x}");
        self.stream.write_all(packet.as_bytes()).map_err(connection)
    }

    fn packet(&mut self) -> Result<String> {
        let start = Instant::now();
        loop {
            if let Some(packet) = self.receive()? {
                return Ok(packet);
            }
            if start.elapsed() > TIMEOUT {
                return Err(connection("no answer"));
            }
        }
    }

    /// The next complete packet, or `None` when there is none yet.
    fn receive(&mut self) -> Result<Option<String>> {
        loop {
            if let Some((packet, used)) = parse(&self.received) {
                self.received.drain(..used);
                self.stream.write_all(b"+").map_err(connection)?;
                return Ok(Some(packet));
            }
            let mut buffer = [0; 4096];
            match self.stream.read(&mut buffer) {
                Ok(0) => return Err(connection("it has ended")),
                Ok(count) => self.received.extend_from_slice(&buffer[..count]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Ok(None);
                }
                Err(error) => return Err(connection(error)),
            }
        }
    }
}

/// The number of the protocol for each kind of access.
fn kind_of(watchpoint: &Watchpoint) -> char {
    match watchpoint.access {
        Access::Write => '2',
        Access::Read => '3',
        Access::Any => '4',
    }
}

/// `T05thread:01;watch:20000010;`, also `rwatch` and `awatch`.
fn watched_address(packet: &str) -> Option<u32> {
    let (_, rest) = packet.split_once("watch:")?;
    u32::from_str_radix(rest.split(';').next()?, 16).ok()
}

/// Registers without a number follow the one before.
fn read_numbers(file: &str, next: &mut u32, numbers: &mut HashMap<String, u32>) {
    for part in file.split("<reg ").skip(1) {
        let part = part.split('>').next().unwrap_or_default();
        if let Some(number) = attribute(part, "regnum").and_then(|n| n.parse().ok()) {
            *next = number;
        }
        if let Some(name) = attribute(part, "name") {
            numbers.insert(name, *next);
            *next += 1;
        }
    }
}

fn attribute(element: &str, name: &str) -> Option<String> {
    let (_, rest) = element.split_once(&format!("{name}=\""))?;
    Some(rest.split_once('"')?.0.to_owned())
}

fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, byte| sum.wrapping_add(*byte))
}

/// Returns the first packet and the number of bytes used.
fn parse(bytes: &[u8]) -> Option<(String, usize)> {
    let start = bytes.iter().position(|b| *b == b'$')?;
    let length = bytes[start..].iter().position(|b| *b == b'#')?;
    let end = start + length;
    if bytes.len() < end + 3 {
        return None;
    }
    let text = expand(&bytes[start + 1..end]);
    Some((String::from_utf8_lossy(&text).into_owned(), end + 3))
}

/// `0*` with a count character stands for many equal characters.
fn expand(text: &[u8]) -> Vec<u8> {
    let mut expanded = Vec::with_capacity(text.len());
    let mut bytes = text.iter();
    while let Some(&byte) = bytes.next() {
        match (byte, expanded.last().copied()) {
            (b'*', Some(last)) => {
                let count = bytes.next().map_or(0, |count| count.saturating_sub(29));
                expanded.extend(std::iter::repeat_n(last, count.into()));
            }
            _ => expanded.push(byte),
        }
    }
    expanded
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_packets_in_the_stream() {
        assert_eq!(parse(b"+$OK#9a+"), Some(("OK".into(), 7)));
        assert_eq!(parse(b"+$OK#9"), None);
        assert_eq!(parse(b"$0* #7a"), Some(("0000".into(), 7)));
        assert_eq!(checksum(b"OK"), 0x9a);
    }

    #[test]
    fn finds_the_watched_address() {
        let address = |packet| watched_address(packet);
        assert_eq!(address("T05thread:01;awatch:2000001c;"), Some(0x2000_001C));
        assert_eq!(address("T05thread:01;"), None);
    }

    #[test]
    fn numbers_registers_as_described() {
        let file = r#"<feature name="x"><reg name="r0" bitsize="32"/>
            <reg name="r1"/><reg name="xpsr" bitsize="32" regnum="25"/><reg name="d0"/>"#;
        let mut numbers = HashMap::new();
        read_numbers(file, &mut 0, &mut numbers);
        let number = |name: &str| numbers[name];
        assert_eq!(["r0", "r1", "xpsr", "d0"].map(number), [0, 1, 25, 26]);
    }

    #[test]
    fn hex_survives_both_ways() {
        assert_eq!(from_hex(&to_hex(&[0, 127, 255])), Some(vec![0, 127, 255]));
        assert_eq!(from_hex("E01"), None);
    }

    /// Speaks with an emulator that has made some steps, of which `answer` tells
    /// what stopped it and where it is. Returns how many it was asked for.
    #[cfg(unix)]
    fn steps(answer: fn(u32) -> (&'static str, u32), test: impl FnOnce(&mut Gdb)) -> u32 {
        let (stream, mut emulator) = Stream::pair().unwrap();
        let answering = thread::spawn(move || {
            let (mut received, mut steps) = (Vec::new(), 0);
            let mut buffer = [0; 64];
            while let Ok(count @ 1..) = emulator.read(&mut buffer) {
                received.extend_from_slice(&buffer[..count]);
                while let Some((request, used)) = parse(&received) {
                    received.drain(..used);
                    steps += u32::from(request == "s");
                    let (stop, place) = answer(steps);
                    let answer = match request.as_bytes()[0] {
                        b's' => stop.to_owned(),
                        b'p' => to_hex(&place.to_le_bytes()),
                        _ => "OK".to_owned(),
                    };
                    let sum = checksum(answer.as_bytes());
                    write!(emulator, "+${answer}#{sum:02x}").unwrap();
                }
            }
            steps
        });
        let mut gdb = Gdb {
            stream,
            received: Vec::new(),
            running: false,
            reason: Halt::Breakpoint,
            hit: None,
            watched: Vec::new(),
            numbers: HashMap::from([("pc".to_owned(), 15)]),
        };
        test(&mut gdb);
        drop(gdb);
        answering.join().unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn steps_again_if_nothing_was_executed() {
        let first_does_nothing = |steps| ("T05thread:01;", 0x100 + steps / 2 * 4);
        let steps = steps(first_does_nothing, |gdb| {
            gdb.step().unwrap();
            assert_eq!(gdb.read_register(Register::PC).unwrap(), 0x104);
            assert_eq!(gdb.reason(), Halt::Request);
        });
        assert_eq!(steps, 2);
    }

    #[cfg(unix)]
    #[test]
    fn stays_behind_an_access_that_is_reported_late() {
        let late = |steps| match steps {
            0 => ("", 0x100),
            1 => ("T05thread:01;watch:20000010;", 0x102),
            // The first step after it only finishes the access.
            _ => ("T05thread:01;", 0x102 + (steps - 2) * 2),
        };
        let steps = steps(late, |gdb| {
            gdb.step().unwrap();
            assert_eq!(gdb.read_register(Register::PC).unwrap(), 0x102);
            assert_eq!(gdb.reason(), Halt::Watchpoint);
        });
        assert_eq!(steps, 2);
    }
}
