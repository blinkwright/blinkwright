//! What each system needs to start and to end other programs.

use std::{ffi::OsStr, process::Command};
#[cfg(windows)]
use std::{
    io,
    path::PathBuf,
    process::{Child, Stdio},
};

/// How Python is called where nobody chose one.
pub const PYTHON: &str = if cfg!(windows) { "python" } else { "python3" };

/// For `creation_flags` of Windows, see `hide_console`.
#[cfg(windows)]
pub const NO_CONSOLE: u32 = 0x0800_0000;

/// A program that works in the background.
pub fn background(program: impl AsRef<OsStr>) -> Command {
    crate::let_signals_through();
    let mut command = Command::new(program);
    hide_console(&mut command);
    command
}

/// Without this, Windows opens a black console for each program that the window
/// starts.
pub fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(NO_CONSOLE);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Ends a program of Windows with all that it has started.
#[cfg(windows)]
pub fn end_tree(child: &mut Child) -> io::Result<()> {
    if child.try_wait()?.is_some() {
        return Ok(());
    }
    let root = std::env::var_os("SystemRoot").ok_or_else(|| io::Error::other("no SystemRoot"))?;
    let status = background(PathBuf::from(root).join("System32/taskkill.exe"))
        .args(["/T", "/F", "/PID", &child.id().to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() || child.try_wait()?.is_some() {
        return Ok(());
    }
    Err(io::Error::other(format!("taskkill failed with {status}")))
}

/// The process and all below it.
#[cfg(unix)]
pub fn process_family(id: u32) -> Vec<u32> {
    let list = Command::new("ps").args(["-A", "-o", "pid=,ppid="]).output();
    let list = list.map_or_else(|_| Vec::new(), |list| list.stdout);
    let list = String::from_utf8_lossy(&list);
    let pairs = list.lines().filter_map(|line| {
        let (child, parent) = line.trim().split_once(' ')?;
        Some((child.parse().ok()?, parent.trim().parse().ok()?))
    });
    let pairs: Vec<(u32, u32)> = pairs.collect();
    let mut found = vec![id];
    let mut next = 0;
    while let Some(parent) = found.get(next).copied() {
        let children = pairs.iter().filter(|(_, above)| *above == parent);
        found.extend(children.map(|(child, _)| *child));
        next += 1;
    }
    found
}
