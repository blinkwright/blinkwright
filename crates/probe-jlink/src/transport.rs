//! One outstanding request. Both writing a large request and reading the
//! answer must be interruptible if the vendor library stops responding.
use std::{
    io::{self, Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

use probe::{Error, Result};
use serde::de::DeserializeOwned;

use crate::Call;

const MAX_FRAME: usize = 8 << 20;
const TIMEOUT: &str = "timeout";
const GRACE: Duration = Duration::from_secs(2);
/// A probe answers sooner, also a slow one. After it, the user hears why.
const SILENCE: Duration = Duration::from_secs(5);
/// SEGGER can ask to accept its terms of use, which somebody has to read.
const READING: Duration = Duration::from_secs(180);

pub(super) fn write(writer: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > MAX_FRAME {
        return Err(io::Error::other("J-Link message too large"));
    }
    writer.write_all(&(bytes.len() as u32).to_le_bytes())?;
    writer.write_all(bytes)?;
    writer.flush()
}

pub(super) fn read(reader: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut header = [0; 4];
    reader.read_exact(&mut header)?;
    let len = u32::from_le_bytes(header) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::other("invalid J-Link message length"));
    }
    let mut data = vec![0; len];
    reader.read_exact(&mut data)?;
    Ok(data)
}

pub(super) struct Helper {
    child: Child,
    commands: Option<Sender<Vec<u8>>>,
    replies: Receiver<io::Result<Vec<u8>>>,
}

fn launch_error(error: io::Error) -> Error {
    Error::VendorLibrary(format!(
        "cannot start J-Link helper ({error}). Check the Blinkwright installation"
    ))
}

impl Helper {
    pub fn start() -> Result<Self> {
        let mut command = Command::new(std::env::current_exe().map_err(launch_error)?);
        command.arg(crate::ARGUMENT);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            command.creation_flags(0x0800_0000);
        }
        Self::spawn(command).map_err(launch_error)
    }

    fn spawn(mut command: Command) -> io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut input = child.stdin.take().expect("piped");
        let mut output = child.stdout.take().expect("piped");
        let (commands, requests) = mpsc::channel::<Vec<u8>>();
        let (answers, replies) = mpsc::channel();
        let helper = Self {
            child,
            commands: Some(commands),
            replies,
        };
        thread::Builder::new()
            .name("J-Link pipe".into())
            .spawn(move || {
                for bytes in requests {
                    let answer = write(&mut input, &bytes).and_then(|()| read(&mut output));
                    let failed = answer.is_err();
                    if answers.send(answer).is_err() || failed {
                        break;
                    }
                }
            })?;
        Ok(helper)
    }

    /// macOS kills a program whose file changed. Nobody else sends this signal
    /// before the helper was ended on purpose.
    #[cfg(target_os = "macos")]
    fn was_killed(&mut self) -> bool {
        use std::os::unix::process::ExitStatusExt as _;
        const SIGKILL: i32 = 9;
        // The pipe closes a moment before the end is known.
        thread::sleep(Duration::from_millis(50));
        let status = self.child.try_wait().ok().flatten();
        status.is_some_and(|status| status.signal() == Some(SIGKILL))
    }

    #[cfg(not(target_os = "macos"))]
    fn was_killed(&mut self) -> bool {
        false
    }

    pub fn active(&self) -> bool {
        self.commands.is_some()
    }

    pub fn call<T: DeserializeOwned>(&mut self, call: Call) -> Result<T> {
        let seconds = match call {
            Call::Program(_) | Call::Erase => 540,
            Call::Chips | Call::Info | Call::FirmwareFor(..) => 30,
            _ => 10,
        };
        self.exchange(call, Duration::from_secs(seconds))
    }

    /// Calls `waiting` once if the library takes long.
    pub fn open(&mut self, call: Call, waiting: &mut dyn FnMut()) -> Result<String> {
        self.exchange_telling(call, SILENCE, READING, waiting)
    }

    /// Gives up if the library takes long.
    pub fn look(&mut self, call: Call) -> Result<String> {
        self.exchange(call, SILENCE)
    }

    fn exchange<T: DeserializeOwned>(&mut self, call: Call, limit: Duration) -> Result<T> {
        self.exchange_telling(call, limit, limit, &mut || {})
    }

    fn exchange_telling<T: DeserializeOwned>(
        &mut self,
        call: Call,
        silence: Duration,
        limit: Duration,
        waiting: &mut dyn FnMut(),
    ) -> Result<T> {
        let Some(commands) = &self.commands else {
            return Err(Error::Usb(
                "J-Link helper stopped. Reconnect the probe".into(),
            ));
        };
        let request = serde_json::to_vec(&call).map_err(|e| Error::Unsupported(e.to_string()))?;
        let failure = if commands.send(request).is_err() {
            "pipe closed".into()
        } else {
            let mut reply = self.replies.recv_timeout(silence);
            if limit > silence && matches!(reply, Err(mpsc::RecvTimeoutError::Timeout)) {
                waiting();
                reply = self.replies.recv_timeout(limit - silence);
            }
            match reply {
                Ok(Ok(reply)) => match serde_json::from_slice::<Result<T>>(&reply) {
                    Ok(answer) => return answer,
                    Err(error) => format!("invalid answer ({error})"),
                },
                Ok(Err(error)) => error.to_string(),
                Err(mpsc::RecvTimeoutError::Disconnected) => "helper exited".into(),
                Err(mpsc::RecvTimeoutError::Timeout) => TIMEOUT.into(),
            }
        };
        let was_killed = self.was_killed();
        self.terminate();
        if was_killed && matches!(call, Call::Open(..) | Call::Chips | Call::Info) {
            return Err(Error::VendorLibrary(
                "macOS stopped the J-Link helper, because Blinkwright was replaced while it ran. \
                 Quit Blinkwright, build or install it again, then open it"
                    .into(),
            ));
        }
        if matches!(call, Call::Open(..)) && failure == TIMEOUT {
            return Err(Error::VendorLibrary(
                "SEGGER's library did not answer. If it asked in a window of its own to accept \
                 its terms of use, connect again and answer there. Otherwise reconnect the probe"
                    .into(),
            ));
        }
        let next = if matches!(call, Call::Program(_) | Call::Erase) {
            "Flash contents are uncertain. Reconnect and verify before retrying"
        } else {
            "Check the connection and reconnect the probe"
        };
        Err(Error::Usb(format!(
            "J-Link helper stopped ({failure}). {next}"
        )))
    }

    fn terminate(&mut self) {
        self.commands.take();
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.end();
    }
}

impl Helper {
    /// Gives the probe back.
    pub fn end(&mut self) {
        // EOF asks the driver to clear breakpoints, release faults and resume.
        if self.commands.take().is_none() {
            return;
        }
        let start = Instant::now();
        while start.elapsed() < GRACE {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => thread::sleep(Duration::from_millis(5)),
                Err(_) => break,
            }
        }
        self.terminate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn rejects_partial_and_oversized_frames() {
        let mut frame = Vec::new();
        write(&mut frame, b"one").unwrap();
        write(&mut frame, b"two").unwrap();
        frame.pop();
        let mut source = Cursor::new(frame);
        assert_eq!(read(&mut source).unwrap(), b"one");
        assert_eq!(
            read(&mut source).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert!(read(&mut u32::MAX.to_le_bytes().as_slice()).is_err());
    }

    #[cfg(unix)]
    fn script(code: &str) -> Helper {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", code]);
        Helper::spawn(command).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn kills_and_reaps_blocked_helpers_even_during_a_pipe_write() {
        for call in [
            Call::Program("app.elf".into()),
            Call::Write(0, vec![255; 1 << 20]),
        ] {
            let programming = matches!(call, Call::Program(_));
            let mut helper = script("exec /bin/sleep 30");
            let failure = helper
                .exchange::<()>(call, Duration::from_millis(50))
                .unwrap_err();
            assert!(failure.to_string().contains("timeout"));
            if programming {
                assert!(failure.to_string().contains("verify before retrying"));
            }
            assert!(!helper.active());
            assert!(helper.child.try_wait().unwrap().is_some());
            assert!(helper.call::<()>(Call::Run).is_err());
        }
    }

    /// SEGGER's window with the terms of use holds the answer back.
    #[cfg(unix)]
    #[test]
    fn waits_for_the_user_and_says_why() {
        let open = || Call::Open(probe_info(), probe::Options::default());
        let short = Duration::from_millis(50);
        let mut reply = Vec::new();
        write(&mut reply, &crate::encode(Ok("10.16")).unwrap()).unwrap();
        let bytes: String = reply.iter().map(|b| format!("\\{b:03o}")).collect();

        let mut told = 0;
        let mut helper = script(&format!("sleep 0.5; printf '{bytes}'; exec /bin/cat"));
        let version: Result<String> =
            helper.exchange_telling(open(), short, Duration::from_secs(20), &mut || told += 1);
        assert_eq!((version, told), (Ok("10.16".into()), 1));

        let mut helper = script("exec /bin/sleep 30");
        let failure = helper
            .exchange_telling::<String>(open(), short, short * 2, &mut || told += 1)
            .unwrap_err()
            .to_string();
        assert!(failure.contains("terms of use"), "{failure}");
        assert_eq!(told, 2);
        assert!(!helper.active());
    }

    #[cfg(unix)]
    fn probe_info() -> probe::ProbeInfo {
        probe::ProbeInfo {
            id: "jlink:1".into(),
            kind: probe::ProbeKind::JLink,
            serial: "1".into(),
            vendor_id: 0x1366,
            product_id: 0x0105,
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn tells_that_the_program_was_replaced() {
        let mut helper = script("kill -9 $$");
        let failure = helper.call::<()>(Call::Chips).unwrap_err().to_string();
        assert!(failure.contains("replaced while it ran"), "{failure}");
    }

    #[cfg(unix)]
    #[test]
    fn exits_and_malformed_replies_end_the_session() {
        for code in [
            "exit 2",
            r#"printf '\003\000\000\000bad'; exec /bin/sleep 30"#,
        ] {
            let mut helper = script(code);
            assert!(helper.call::<()>(Call::Step).is_err());
            assert!(!helper.active());
            assert!(helper.child.try_wait().unwrap().is_some());
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_target_error_keeps_the_session_and_the_next_reply() {
        use probe::{Probe, Register};
        let failure = Error::Target("no memory here".into());
        let mut replies = Vec::new();
        write(
            &mut replies,
            &crate::encode::<()>(Err(failure.clone())).unwrap(),
        )
        .unwrap();
        write(&mut replies, &crate::encode(Ok(42u32)).unwrap()).unwrap();
        let bytes: String = replies.iter().map(|b| format!("\\{b:03o}")).collect();
        let helper = script(&format!("printf '{bytes}'; exec /bin/cat >/dev/null"));
        let options = probe::Options::default();
        let mut probe = crate::JLink::new("test".into(), helper, &probe_info(), &options);
        assert_eq!(probe.halt(), Err(failure));
        assert!(probe.is_connected());
        assert_eq!(probe.read_register(Register::PC), Ok(42));
    }
}
