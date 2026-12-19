//! Run SDK metadata queries independently of the probe. A query may start
//! subprocesses and fill both pipes before exiting.
use std::{
    io::{self, Read},
    process::{Child, Command, Output, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

const LIMIT: usize = 4 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(10);

pub(crate) fn query(command: &mut Command, stop: Option<&AtomicBool>) -> io::Result<Output> {
    run(command, stop, TIMEOUT)
}

fn check(stop: Option<&AtomicBool>, until: Instant) -> io::Result<()> {
    if stop.is_some_and(|s| s.load(Ordering::Acquire)) {
        return Err(io::Error::other(
            "SDK discovery cancelled. Build again to retry.",
        ));
    }
    if Instant::now() >= until {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "SDK discovery timed out. Check the SDK installation and try again.",
        ));
    }
    Ok(())
}

fn run(command: &mut Command, stop: Option<&AtomicBool>, timeout: Duration) -> io::Result<Output> {
    let until = Instant::now() + timeout;
    check(stop, until)?;
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let result = collect(&mut child, stop, until);
    if result.is_err() {
        // Keep the process group ID reserved until signalling the group.
        if super::build::stop_tree(&mut child).is_err() {
            child.kill().ok();
        }
        child.wait().ok();
    }
    result
}

fn collect(child: &mut Child, stop: Option<&AtomicBool>, until: Instant) -> io::Result<Output> {
    let out = child.stdout.take().expect("piped");
    let err = child.stderr.take().expect("piped");
    #[cfg(unix)]
    {
        use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
        use std::os::fd::AsFd as _;
        for fd in [out.as_fd(), err.as_fd()] {
            fcntl_setfl(fd, fcntl_getfl(fd)? | OFlags::NONBLOCK)?;
        }
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    let errors = sender.clone();
    thread::spawn(move || {
        sender.send((true, read(out, until))).ok();
    });
    thread::spawn(move || {
        errors.send((false, read(err, until))).ok();
    });
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    for _ in 0..2 {
        loop {
            check(stop, until)?;
            match receiver.recv_timeout(POLL) {
                Ok((true, data)) => stdout = data?,
                Ok((false, data)) => stderr = data?,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return Err(io::Error::other("SDK output interrupted. Retry discovery.")),
            }
            break;
        }
    }
    loop {
        check(stop, until)?;
        if let Some(status) = child.try_wait()? {
            return Ok(Output {
                status,
                stdout,
                stderr,
            });
        }
        thread::sleep(POLL);
    }
}

fn read(mut pipe: impl Read, until: Instant) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    let mut buf = [0; 16384];
    loop {
        check(None, until)?;
        match pipe.read(&mut buf) {
            Ok(0) => return Ok(data),
            Ok(n) if data.len() + n > LIMIT => {
                return Err(io::Error::other(
                    "SDK query exceeded 4 MiB. Check the SDK output and try again.",
                ));
            }
            Ok(n) => data.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL),
            Err(e) => return Err(e),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn captures_both_pipes_and_refuses_excess_output() {
        let output = query(&mut shell("printf hello; printf problem >&2; exit 2"), None).unwrap();
        assert_eq!(output.stdout, b"hello");
        assert_eq!(output.stderr, b"problem");
        assert_eq!(output.status.code(), Some(2));
        let error = query(&mut shell("yes board"), None).unwrap_err();
        assert!(error.to_string().contains("4 MiB"));
    }

    #[test]
    fn times_out_even_when_a_descendant_holds_the_pipe() {
        let begin = Instant::now();
        let err = run(
            &mut shell("sleep 20 & exit 0"),
            None,
            Duration::from_millis(150),
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(begin.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn cancellation_interrupts_discovery() {
        let stop = AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(150));
                stop.store(true, Ordering::Release);
            });
            let begin = Instant::now();
            let err = query(&mut shell("sleep 20"), Some(&stop)).unwrap_err();
            assert!(err.to_string().contains("cancelled"));
            assert!(begin.elapsed() < Duration::from_secs(4));
        });
    }
}
