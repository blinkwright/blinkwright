//! Starts Git, with limits for time and size.

use std::{
    io::{Read, Write as _},
    panic::resume_unwind,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use crate::{Error, Result};

pub const READ_TIME: Duration = Duration::from_secs(60);
/// Hooks can build a project, and a clone can be slow.
pub const WRITE_TIME: Duration = Duration::from_secs(60 * 60);
const OUTPUT: u64 = 64 * 1024 * 1024;
const MESSAGES: u64 = 256 * 1024;
/// A program that a hook left behind can hold the output open forever.
const LAST_OUTPUT: Duration = Duration::from_secs(2);
/// Between two looks whether Git has ended.
const SHORTEST_PAUSE: Duration = Duration::from_millis(1);
const LONGEST_PAUSE: Duration = Duration::from_millis(20);

/// Stops the commands that are running when it is used, and no later ones.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicU64>);

impl Cancel {
    pub fn now(&self) {
        self.0.fetch_add(1, Ordering::Release);
    }

    fn count(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Debug)]
pub struct Output {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    pub(crate) messages: String,
}

impl Output {
    pub(crate) fn success(&self) -> bool {
        self.code == Some(0)
    }

    pub(crate) fn checked(self) -> Result<Self> {
        if self.success() {
            return Ok(self);
        }
        Err(self.error())
    }

    /// What Git and its hooks said. Some of them use the normal output.
    pub(crate) fn error(&self) -> Error {
        let text = match self.messages.trim() {
            "" => String::from_utf8_lossy(&self.stdout).trim().to_owned(),
            text => text.to_owned(),
        };
        if text.is_empty() {
            return Error::Failed(match self.code {
                Some(code) => format!("Git ended with code {code} and no message."),
                None => "Git was stopped.".into(),
            });
        }
        Error::Failed(text)
    }

    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).trim_end().to_owned()
    }
}

/// Git in this folder, without questions, a pager or an editor.
pub fn command(program: &Path, folder: &Path) -> Command {
    let mut command = Command::new(program);
    command.current_dir(folder);
    // Set when Blinkwright itself was started by a hook.
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_NAMESPACE",
        "GIT_PREFIX",
        "GIT_EXTERNAL_DIFF",
    ] {
        command.env_remove(name);
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let folders = std::env::split_paths(&path).chain(crate::more_folders());
    if let Ok(path) = std::env::join_paths(folders) {
        command.env("PATH", path);
    }
    command
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .env("GIT_SEQUENCE_EDITOR", "true")
        .arg("--no-pager");
    command
}

/// Switches off what a repository can start while it is only read.
pub fn only_read(command: &mut Command) {
    command
        // A partial clone would fetch what is missing.
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "none")
        .args(["--no-optional-locks", "--literal-pathspecs"])
        .args(["-c", "core.fsmonitor=false"])
        .args(["-c", "core.hooksPath=/dev/null"]);
}

pub fn run(
    mut command: Command,
    input: Option<Vec<u8>>,
    limit: Duration,
    cancel: &Cancel,
) -> Result<Output> {
    own_group(&mut command);
    let stdin = if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    };
    command
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let asked = cancel.count();
    // A hook of the repository can start anything, also CMake.
    tools::let_signals_through();
    let mut child = command.spawn()?;
    if let (Some(mut stdin), Some(input)) = (child.stdin.take(), input) {
        // Git can end before it has read everything, and then says why.
        thread::spawn(move || stdin.write_all(&input).ok());
    }
    let stdout = collect(child.stdout.take(), OUTPUT);
    let stderr = collect(child.stderr.take(), MESSAGES);
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        let stopped = if cancel.count() != asked {
            Some(Error::Cancelled)
        } else {
            (started.elapsed() > limit).then_some(Error::TimedOut)
        };
        if let Some(reason) = stopped {
            stop(&mut child);
            return Err(reason);
        }
        // Never much later than Git, whether it needs 10 ms or an hour.
        thread::sleep((started.elapsed() / 8).clamp(SHORTEST_PAUSE, LONGEST_PAUSE));
    };
    let (stdout, complete) = stdout.recv_timeout(LAST_OUTPUT).unwrap_or_default();
    if !complete && status.success() {
        return Err(Error::Failed(
            "Git gave no complete answer. Try it in a terminal.".into(),
        ));
    }
    let (messages, _) = stderr.recv_timeout(LAST_OUTPUT).unwrap_or_default();
    Ok(Output {
        code: status.code(),
        stdout,
        messages: String::from_utf8_lossy(&messages).into_owned(),
    })
}

/// Both at once. To start Git takes longer than what it does for one file.
pub fn both<A: Send, B>(first: impl FnOnce() -> A + Send, second: impl FnOnce() -> B) -> (A, B) {
    thread::scope(|scope| {
        let first = scope.spawn(first);
        let second = second();
        let first = first.join().unwrap_or_else(|panic| resume_unwind(panic));
        (first, second)
    })
}

/// The bytes, and whether these are all.
fn collect(
    stream: Option<impl Read + Send + 'static>,
    limit: u64,
) -> mpsc::Receiver<(Vec<u8>, bool)> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let Some(mut stream) = stream else { return };
        let mut bytes = Vec::new();
        let read = stream.by_ref().take(limit).read_to_end(&mut bytes);
        // Reading on lets the program end instead of waiting for us.
        let rest = std::io::copy(&mut stream, &mut std::io::sink()).unwrap_or(0);
        sender.send((bytes, read.is_ok() && rest == 0)).ok();
    });
    receiver
}

#[cfg(unix)]
fn own_group(command: &mut Command) {
    use std::os::unix::process::CommandExt as _;
    command.process_group(0);
}

#[cfg(windows)]
fn own_group(command: &mut Command) {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

/// Also stops hooks and the programs that talk to a server.
#[cfg(unix)]
fn stop(child: &mut Child) {
    use rustix::process::{Pid, Signal, kill_process_group};
    // Git removes its lock files when it is asked to end.
    kill_process_group(Pid::from_child(child), Signal::TERM).ok();
    let asked = Instant::now();
    while asked.elapsed() < Duration::from_secs(2) {
        if !matches!(child.try_wait(), Ok(None)) {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    kill_process_group(Pid::from_child(child), Signal::KILL).ok();
    child.wait().ok();
}

#[cfg(windows)]
fn stop(child: &mut Child) {
    use std::os::windows::process::CommandExt as _;
    if let Some(root) = std::env::var_os("SystemRoot") {
        Command::new(PathBuf::from(root).join("System32/taskkill.exe"))
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .ok();
    }
    child.kill().ok();
    child.wait().ok();
}

/// Names of files are bytes. Only Unix can use those that are not UTF-8.
#[cfg(unix)]
pub fn path(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt as _;
    std::ffi::OsStr::from_bytes(bytes).into()
}

#[cfg(not(unix))]
pub fn path(bytes: &[u8]) -> PathBuf {
    String::from_utf8_lossy(bytes).into_owned().into()
}

/// A path as Git writes it, with `/` on every system.
pub fn bytes(path: &Path) -> Vec<u8> {
    let bytes = path.as_os_str().as_encoded_bytes().to_vec();
    if cfg!(windows) {
        return bytes
            .into_iter()
            .map(|b| if b == b'\\' { b'/' } else { b })
            .collect();
    }
    bytes
}

/// `prefix` and a path as one argument, such as `HEAD:src/main.c`.
pub fn joined(prefix: &str, path: &Path) -> std::ffi::OsString {
    let mut all = std::ffi::OsString::from(prefix);
    if cfg!(windows) {
        all.push(path.to_string_lossy().replace('\\', "/"));
    } else {
        all.push(path);
    }
    all
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// The window of macOS calls Git from threads that block signals. A hook
    /// that runs CMake would then never end.
    #[test]
    fn hooks_get_their_signals() {
        // SAFETY: the set is filled before it is used, and stays here. Only the
        // thread of this test blocks the signal.
        unsafe {
            let mut set = std::mem::zeroed();
            libc::sigemptyset(&raw mut set);
            libc::sigaddset(&raw mut set, libc::SIGUSR1);
            libc::pthread_sigmask(libc::SIG_BLOCK, &raw const set, std::ptr::null_mut());
        }
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", "trap 'echo arrived' USR1; kill -USR1 $$; exit 0"]);
        let limit = Duration::from_secs(10);
        let output = run(shell, None, limit, &Cancel::default()).unwrap();
        assert_eq!(output.text(), "arrived");
    }
}
