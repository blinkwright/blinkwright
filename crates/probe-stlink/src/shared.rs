//! Uses an ST-LINK together with other programs, such as STM32CubeProgrammer
//! or STM32CubeMonitor. Only one program can hold the USB device, so all of
//! them send their commands to `stlink-server` of ST, which holds it.
//!
//! ST does not document its messages. These are the ones that OpenOCD uses.

use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use probe::{Error, Result};
use tools::Tool;

use crate::{COMMAND_LEN, Transport};

/// Where all programs of ST look for it. It listens only on this computer.
const PORT: u16 = 7184;
const TIMEOUT: Duration = Duration::from_secs(3);
const START: Duration = Duration::from_secs(5);

/// Our version of the protocol.
const API: u8 = 1;
const OK: u32 = 1;
const BUSY: u32 = 0x2004;

mod ask {
    pub const REFRESH: u8 = 0;
    pub const COUNT: u8 = 1;
    pub const INFO: u8 = 2;
    pub const OPEN: u8 = 3;
    pub const CLOSE: u8 = 4;
    pub const TRANSFER: u8 = 5;
    pub const VERSION: u8 = 6;
    pub const CLIENTS: u8 = 7;
}

/// What a transfer does.
const WRITE: u8 = 0;
const READ: u8 = 1;
const READ_TRACE: u8 = 3;

/// Key, serial number, two numbers of USB, and whether one program has it alone.
const INFO_LEN: usize = 41;
const SERIAL: std::ops::Range<usize> = 4..36;

pub struct Server {
    stream: TcpStream,
    /// Name of the probe for the server.
    probe: u32,
    /// Name of this connection to the probe.
    link: u32,
}

impl Server {
    /// Through a server that runs. With `start`, ST's program is started.
    pub fn open(serial: &str, start: bool) -> Result<Self> {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, PORT));
        let stream = match connect(address) {
            Err(_) if start => start_server(address)?,
            stream => stream.map_err(lost)?,
        };
        Self::use_probe(stream, serial)
    }

    fn use_probe(stream: TcpStream, serial: &str) -> Result<Self> {
        stream.set_nodelay(true).map_err(lost)?;
        stream.set_read_timeout(Some(TIMEOUT)).map_err(lost)?;
        stream.set_write_timeout(Some(TIMEOUT)).map_err(lost)?;
        let mut server = Self {
            stream,
            probe: 0,
            link: 0,
        };
        server.exchange(&[ask::VERSION, API, 0, 0], 16)?;
        // The second byte would close the probes of all others.
        server.checked(&[ask::REFRESH, 0], 0)?;
        server.probe = server.find(serial)?;
        let opened = server.checked(&about(ask::OPEN, server.probe), 4)?;
        server.link = number(&opened);
        Ok(server)
    }

    fn find(&mut self, serial: &str) -> Result<u32> {
        let count = number(&self.exchange(&[ask::COUNT], 4)?).min(255) as u8;
        for index in 0..count {
            let size = (INFO_LEN as u32).to_le_bytes();
            let message = [&[ask::INFO, index, 0, 0], &size[..]].concat();
            let info = self.checked(&message, INFO_LEN)?;
            // Behind the zero, the server leaves whatever was there.
            let name = info[SERIAL].split(|byte| *byte == 0).next();
            if !name.is_some_and(|name| name.eq_ignore_ascii_case(serial.as_bytes())) {
                continue;
            }
            if info[INFO_LEN - 1] != 0 {
                return Err(Error::Usb(
                    "another program uses this ST-LINK alone. Close it, or let it share the probe"
                        .into(),
                ));
            }
            return Ok(number(&info));
        }
        Err(Error::ProbeNotFound(serial.into()))
    }

    /// The answer behind its status.
    fn checked(&mut self, message: &[u8], size: usize) -> Result<Vec<u8>> {
        // After an error, nothing follows its status.
        let status = number(&self.exchange(message, 4)?);
        match status {
            OK => self.receive(size),
            BUSY => Err(Error::Usb(
                "another program is using the shared ST-LINK at this moment. Try again".into(),
            )),
            _ => Err(Error::Usb(format!(
                "ST's stlink-server reports the error {status:#x}. Pull out the cable of the \
                 ST-LINK and connect it again"
            ))),
        }
    }

    fn exchange(&mut self, message: &[u8], size: usize) -> Result<Vec<u8>> {
        self.stream.write_all(message).map_err(lost)?;
        self.receive(size)
    }

    fn receive(&mut self, size: usize) -> Result<Vec<u8>> {
        let mut answer = vec![0; size];
        self.stream.read_exact(&mut answer).map_err(lost)?;
        Ok(answer)
    }

    fn pass_on(&mut self, command: &[u8], kind: u8, data: &[u8], size: usize) -> Result<Vec<u8>> {
        let mut message = about(ask::TRANSFER, self.link).to_vec();
        message.extend(command);
        message.extend([kind, 0, 0, 0]);
        message.extend((data.len().max(size) as u32).to_le_bytes());
        message.extend(data);
        self.checked(&message, size)
    }
}

impl Transport for Server {
    fn transfer(
        &mut self,
        command: &[u8; COMMAND_LEN],
        data: &[u8],
        reply: &mut [u8],
    ) -> Result<()> {
        let kind = if reply.is_empty() { WRITE } else { READ };
        let answer = self.pass_on(command, kind, data, reply.len())?;
        reply.copy_from_slice(&answer);
        Ok(())
    }

    fn receive_trace(&mut self, data: &mut [u8]) -> Result<()> {
        let answer = self.pass_on(&[0; COMMAND_LEN], READ_TRACE, &[], data.len())?;
        data.copy_from_slice(&answer);
        Ok(())
    }

    fn is_shared(&self) -> bool {
        true
    }

    fn has_others(&mut self) -> bool {
        let clients = self.exchange(&about(ask::CLIENTS, self.probe), 4);
        clients.is_ok_and(|clients| number(&clients) > 1)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.link != 0 {
            let _ = self.exchange(&about(ask::CLOSE, self.link), 4);
        }
    }
}

/// A question about a probe or a connection.
fn about(question: u8, name: u32) -> [u8; 8] {
    let [a, b, c, d] = name.to_le_bytes();
    [question, 0, 0, 0, a, b, c, d]
}

/// The first one in an answer.
fn number(answer: &[u8]) -> u32 {
    let bytes = answer.first_chunk().copied();
    u32::from_le_bytes(bytes.unwrap_or_default())
}

fn connect(address: SocketAddr) -> std::io::Result<TcpStream> {
    TcpStream::connect_timeout(&address, Duration::from_millis(500))
}

/// It ends by itself some time after the last program has left it, so nobody
/// may stop it here: others can be using it.
fn start_server(address: SocketAddr) -> Result<TcpStream> {
    let program = tools::find(Tool::StlinkServer, None).ok_or_else(|| {
        Error::VendorLibrary(
            "ST's stlink-server is missing, which shares an ST-LINK between programs. Install it \
             in Settings → Tools, or with `blinkwright install stlink-server`"
                .into(),
        )
    })?;
    let failed = |why: String| Error::VendorLibrary(format!("{}: {why}", program.display()));
    let mut command: Command = tools::background(program.clone());
    command.arg("--auto-exit");
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().map_err(|error| failed(error.to_string()))?;
    let end = Instant::now() + START;
    while Instant::now() < end {
        if let Ok(stream) = connect(address) {
            // Takes its exit code when it ends.
            thread::spawn(move || child.wait());
            return Ok(stream);
        }
        thread::sleep(Duration::from_millis(50));
    }
    child.kill().ok();
    child.wait().ok();
    Err(failed("it was started and does not answer".into()))
}

fn lost(error: std::io::Error) -> Error {
    Error::Usb(format!("no connection to ST's stlink-server: {error}"))
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    /// Plays the server: expects each question and gives its answer.
    fn server(script: Vec<(Vec<u8>, Vec<u8>)>) -> (TcpStream, thread::JoinHandle<()>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let play = thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            for (question, answer) in script {
                let mut asked = vec![0; question.len()];
                client.read_exact(&mut asked).unwrap();
                assert_eq!(asked, question);
                client.write_all(&answer).unwrap();
            }
        });
        (stream, play)
    }

    fn info(key: u32, serial: &str, is_alone: bool) -> Vec<u8> {
        let mut info = [OK.to_le_bytes(), key.to_le_bytes()].concat();
        info.extend(
            serial
                .bytes()
                .chain([0])
                .chain(std::iter::repeat(0x98))
                .take(32),
        );
        info.extend([0x83, 0x04, 0x4B, 0x37, is_alone.into()]);
        info
    }

    fn begin(probes: &[Vec<u8>]) -> Vec<(Vec<u8>, Vec<u8>)> {
        let mut script = vec![
            (vec![6, 1, 0, 0], vec![0; 16]),
            (vec![0, 0], vec![1, 0, 0, 0]),
            (vec![1], vec![probes.len() as u8, 0, 0, 0]),
        ];
        for (index, info) in (0..).zip(probes) {
            script.push((vec![2, index, 0, 0, 41, 0, 0, 0], info.clone()));
        }
        script
    }

    #[test]
    fn shares_the_right_probe() {
        let mut script = begin(&[info(7, "AA", true), info(9, "066EFF", false)]);
        script.push((vec![3, 0, 0, 0, 9, 0, 0, 0], vec![1, 0, 0, 0, 0, 1, 0, 0]));
        // Reads, then writes.
        let read = [&[5, 0, 0, 0, 0, 1, 0, 0, 0xF1], &[0; 15][..]].concat();
        let read = [&read, &[1, 0, 0, 0, 2, 0, 0, 0][..]].concat();
        script.push((read, vec![1, 0, 0, 0, 0x2A, 0x1B]));
        let write = [&[5, 0, 0, 0, 0, 1, 0, 0, 0xF2], &[0; 15][..]].concat();
        let write = [&write, &[0, 0, 0, 0, 3, 0, 0, 0, 7, 8, 9][..]].concat();
        script.push((write, vec![1, 0, 0, 0]));
        script.push((vec![7, 0, 0, 0, 9, 0, 0, 0], vec![2, 0, 0, 0]));
        script.push((vec![4, 0, 0, 0, 0, 1, 0, 0], vec![1, 0, 0, 0]));
        let (stream, play) = server(script);
        let mut shared = Server::use_probe(stream, "066eff").unwrap();
        let command = |first| {
            let mut command = [0; COMMAND_LEN];
            command[0] = first;
            command
        };
        let mut reply = [0; 2];
        shared.transfer(&command(0xF1), &[], &mut reply).unwrap();
        assert_eq!(reply, [0x2A, 0x1B]);
        shared
            .transfer(&command(0xF2), &[7, 8, 9], &mut [])
            .unwrap();
        assert!(shared.has_others());
        drop(shared);
        play.join().unwrap();
    }

    #[test]
    fn tells_who_has_the_probe() {
        let (stream, play) = server(begin(&[info(7, "AA", true)]));
        let error = Server::use_probe(stream, "AA").err().unwrap().to_string();
        assert!(error.contains("Close it"), "{error}");
        play.join().unwrap();
        let (stream, play) = server(begin(&[info(7, "AA", false)]));
        let error = Server::use_probe(stream, "BB").err().unwrap();
        assert!(matches!(error, Error::ProbeNotFound(_)));
        play.join().unwrap();
    }
}
