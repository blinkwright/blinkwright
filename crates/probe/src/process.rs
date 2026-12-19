//! A program of a manufacturer that runs beside the engine and never stays
//! behind.

use std::{
    io,
    path::Path,
    process::{Child, ChildStderr, Command, Stdio},
};

pub struct Process(Child);

impl Process {
    pub fn start(program: &Path, arguments: &[String]) -> io::Result<Self> {
        let mut command = command(program);
        command.args(arguments);
        command.stdout(Stdio::null()).stderr(Stdio::piped());
        Ok(Self(command.spawn()?))
    }

    /// What it reports. Someone must read it, or it stops at some time. Only
    /// the first caller gets it.
    pub fn messages(&mut self) -> Option<ChildStderr> {
        self.0.stderr.take()
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if cfg!(not(unix)) {
            self.0.kill().ok();
        }
        // This also closes its input.
        self.0.wait().ok();
    }
}

/// A small shell script starts the program and waits until its input closes.
/// This happens also when the engine crashes. The program has two seconds to
/// end in order.
#[cfg(unix)]
fn command(program: &Path) -> Command {
    const SCRIPT: &str = r#"
exec 3<&0
"$0" "$@" </dev/null 3<&- &
program=$!
(read -r _ <&3; kill $program; sleep 2; kill -9 $program) >/dev/null 2>&1 &
guard=$!
exec 3<&- </dev/null
wait $program
kill $guard
"#;
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", SCRIPT])
        .arg(program)
        .stdin(Stdio::piped());
    command
}

#[cfg(not(unix))]
fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    command
}

#[cfg(all(test, unix))]
mod tests {
    use std::{
        thread,
        time::{Duration, Instant},
    };

    use super::*;

    #[test]
    fn ends_the_program() {
        let sleep = Path::new("/bin/sleep");
        let mut process = Process::start(sleep, &["60".into()]).unwrap();
        thread::sleep(Duration::from_millis(100));
        assert!(process.is_running());
        let start = Instant::now();
        drop(process);
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn notices_the_end() {
        let mut process = Process::start(Path::new("/usr/bin/true"), &[]).unwrap();
        let start = Instant::now();
        while process.is_running() {
            assert!(start.elapsed() < Duration::from_secs(2));
            thread::sleep(Duration::from_millis(10));
        }
    }
}
