//! Lets the program go on through the GDB server of OpenOCD.
//!
//! The commands `resume` and `step` are for a `break` that stands in the program
//! itself, so they go on behind it. After a breakpoint in the memory of an
//! Xtensa core, that leaves out an instruction of the program. What GDB sends
//! runs it.

use std::{
    io::{ErrorKind, Read, Write},
    net::TcpStream,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::{Duration, Instant},
};

use probe::{
    Error, Result,
    gdb::{packet, parse},
};

use crate::openocd::OpenOcd;

const START: Duration = Duration::from_secs(5);
const ANSWER: Duration = Duration::from_secs(5);

pub struct Gdb {
    stream: TcpStream,
    answers: Receiver<String>,
}

impl Gdb {
    /// Before the first breakpoint, because OpenOCD removes all of them here.
    pub fn connect(port: u16) -> Result<Self> {
        let start = Instant::now();
        let stream = loop {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(stream) => break stream,
                Err(error) if start.elapsed() > START => return Err(connection(error)),
                Err(_) => thread::sleep(Duration::from_millis(10)),
            }
        };
        stream.set_nodelay(true).map_err(connection)?;
        let reader = stream.try_clone().map_err(connection)?;
        let (sender, answers) = channel();
        thread::spawn(move || collect(reader, &sender));
        let mut gdb = Self { stream, answers };
        // OpenOCD waits for this sign, and afterwards for none of them.
        gdb.stream.write_all(b"+").map_err(connection)?;
        gdb.ask("QStartNoAckMode")?;
        Ok(gdb)
    }

    pub fn go_on(&mut self, core: usize, openocd: &mut OpenOcd) -> Result<()> {
        self.choose(core)?;
        self.send("c")?;
        let start = Instant::now();
        // An answer comes only when the program stops again.
        while openocd.run("[target current] curstate")? == "halted" {
            if self.answers.try_iter().any(|answer| is_stop(&answer)) {
                return Ok(());
            }
            if start.elapsed() > ANSWER {
                return Err(connection("the program does not go on"));
            }
        }
        Ok(())
    }

    /// Runs one instruction on this core.
    pub fn step(&mut self, core: usize) -> Result<()> {
        let thread = self.choose(core)?;
        self.send(&format!("vCont;s:{thread:x}"))?;
        self.wait(is_stop)
    }

    /// OpenOCD tells of each stop, also of those that a command has asked for.
    /// What came before this answer is old. The threads of GDB begin with 1.
    fn choose(&mut self, core: usize) -> Result<usize> {
        let thread = core + 1;
        self.ask(&format!("Hg{thread:x}"))?;
        Ok(thread)
    }

    fn ask(&mut self, text: &str) -> Result<()> {
        self.send(text)?;
        self.wait(|answer| answer == "OK")
    }

    fn send(&mut self, text: &str) -> Result<()> {
        self.stream.write_all(&packet(text)).map_err(connection)
    }

    fn wait(&mut self, is_wanted: fn(&str) -> bool) -> Result<()> {
        let start = Instant::now();
        loop {
            let rest = ANSWER.saturating_sub(start.elapsed());
            let answer = self.answers.recv_timeout(rest).map_err(connection)?;
            if is_wanted(&answer) {
                return Ok(());
            }
            if answer.starts_with('E') {
                return Err(connection(answer));
            }
        }
    }
}

/// Reads all the time, as GDB does while the program runs. OpenOCD sends each of
/// its messages here too, and closes a connection that nobody reads.
fn collect(mut stream: TcpStream, answers: &Sender<String>) {
    let mut received = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => return,
            Ok(count) => received.extend_from_slice(&buffer[..count]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return,
        }
        while let Some((packet, used)) = parse(&received) {
            received.drain(..used);
            let is_message = packet.starts_with('O') && packet != "OK";
            if !is_message && answers.send(packet).is_err() {
                return;
            }
        }
    }
}

/// `T05`, or `S05`.
fn is_stop(answer: &str) -> bool {
    answer.starts_with(['T', 'S'])
}

fn connection(error: impl std::fmt::Display) -> Error {
    Error::Target(format!("OpenOCD does not run the program: {error}"))
}
