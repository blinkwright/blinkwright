//! Puts the new app in the place of the old one, and back if it does not start.
//!
//! A program cannot watch its own replacement, so a helper does it: the old
//! program once more, with [`ARGUMENT`]. It waits until all windows are closed,
//! exchanges both apps in one step, opens the new one and waits for its window.

use std::{
    env,
    ffi::OsString,
    fs, io,
    os::unix::process::CommandExt as _,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use rustix::{
    fs::{CWD, RenameFlags, renameat_with},
    io::Errno,
    process::{Pid, Signal, kill_process},
};

use crate::{
    OTHER_ADDRESS, Result, VERSION,
    package::{self, check, waiting},
    ready, state,
};

const ARGUMENT: &str = "install-update";
/// The old window gives its chip back first.
const CLOSING: Duration = Duration::from_secs(20);
/// macOS checks a new app at its first start.
const STARTING: Duration = Duration::from_secs(60);
const COMMAND_LINE: &str = "Contents/Helpers/blinkwright";
/// In this file, the helper waits for the new version.
const START_FILE: &str = "start";
const WAITS: &str = "waits";

/// Starts the installation before a window opens. True if this program has to
/// end now.
pub fn install_ready(folder: Option<&Path>) -> bool {
    let state = state::load();
    // It was put off a moment ago. The window tells why.
    if ready().is_none() || state.postponed.is_some() {
        return false;
    }
    let is_free = state::without_windows(Duration::ZERO).is_ok();
    is_free && package::place().is_ok() && client::engines::work(None).is_none() && {
        start_helper(folder).is_ok()
    }
}

/// `folder` is the project to open afterwards. The caller ends at once.
pub fn start_helper(folder: Option<&Path>) -> io::Result<()> {
    let mut command = Command::new(env::current_exe()?);
    command.arg(ARGUMENT).args(folder);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.process_group(0).spawn().map(drop)
}

/// Does the work of the helper. False in a normal start.
pub fn helper() -> bool {
    let mut arguments = env::args_os().skip(1);
    if arguments.next().is_none_or(|first| first != ARGUMENT) {
        tell_start(&format!("{}", std::process::id()));
        return false;
    }
    let folder = arguments.next();
    let Ok(app) = package::place() else {
        return true;
    };
    match exchange(&app, CLOSING) {
        Ok(version) => {
            if starts(&app, folder.as_ref()) {
                finish();
            } else {
                go_back(&app, &version);
                open(&app, folder.as_ref()).ok();
            }
        }
        Err(why) => {
            state::change(|state| state.postponed = Some(why));
            open(&app, folder.as_ref()).ok();
        }
    }
    true
}

/// The same from the command line, without a window. Gives the new version.
pub fn install_here() -> Result<String> {
    let app = package::place().map_err(|why| why.advice())?;
    let version = exchange(&app, Duration::ZERO)?;
    let answer = Command::new(app.join(COMMAND_LINE))
        .arg("--version")
        .output();
    let says = answer.map(|answer| String::from_utf8_lossy(&answer.stdout).into_owned());
    if says.is_ok_and(|text| text.split_whitespace().any(|word| word == version)) {
        finish();
        return Ok(version);
    }
    go_back(&app, &version);
    state::change(|state| state.returned = None);
    Err(format!(
        "Version {version} does not start on this computer, so {VERSION} is back"
    ))
}

/// Gives the version that is in place now. The old app then lies in the
/// folder of the new one.
fn exchange(app: &Path, wait: Duration) -> Result<String> {
    let version = ready().ok_or("There is no new version")?;
    // Until the exchange is done, no window opens and no other one begins.
    let _turn = state::without_windows(wait)?;
    client::engines::end()?;
    let new = waiting()?;
    // Somebody could have changed it since the download.
    if let Err(why) = check(&new, &version) {
        state::change(|state| state.ready = None);
        return Err(why);
    }
    swap(&new, app).map_err(|error| format!("The app cannot be replaced: {error}"))?;
    Ok(version)
}

/// In one step, so that there always is a whole app.
fn swap(new: &Path, app: &Path) -> io::Result<()> {
    match renameat_with(CWD, new, CWD, app, RenameFlags::EXCHANGE) {
        Err(Errno::XDEV) => {}
        result => return Ok(result?),
    }
    // Another disk. A copy beside the app makes it one step again.
    let beside = app.with_extension("new.app");
    if beside.exists() {
        fs::remove_dir_all(&beside)?;
    }
    let copy =
        |from: &Path, to: &Path| tools::run(Command::new("/bin/cp").arg("-Rp").arg(from).arg(to));
    let result = copy(new, &beside)
        .and_then(|()| {
            Ok(renameat_with(
                CWD,
                &beside,
                CWD,
                app,
                RenameFlags::EXCHANGE,
            )?)
        })
        .and_then(|()| {
            fs::remove_dir_all(new)?;
            copy(&beside, new)
        });
    fs::remove_dir_all(&beside).ok();
    result
}

fn start_file() -> Option<PathBuf> {
    Some(state::folder().ok()?.join(START_FILE))
}

/// Tells the helper about this start, if one waits for it.
fn tell_start(text: &str) {
    if let Some(file) = start_file()
        && fs::read_to_string(&file).is_ok_and(|text| text == WAITS)
    {
        fs::write(file, text).ok();
    }
}

/// The window is there and stays, so this version works.
pub fn opened() {
    if let Some(file) = start_file() {
        fs::remove_file(file).ok();
    }
}

/// The process that it gives ends together with the app.
fn open(app: &Path, folder: Option<&OsString>) -> io::Result<Child> {
    let mut command = Command::new("/usr/bin/open");
    command.args(["-n", "-W"]);
    // `open` gives the app none of the variables of this program.
    for name in ["BLINKWRIGHT_CONFIG", OTHER_ADDRESS] {
        if let Ok(value) = env::var(name) {
            command.arg("--env").arg(format!("{name}={value}"));
        }
    }
    command.arg(app);
    if let Some(folder) = folder {
        command.arg("--args").arg(folder);
    }
    command.stderr(Stdio::null()).spawn()
}

/// Opens the new version, and waits until it says that its window is there.
fn starts(app: &Path, folder: Option<&OsString>) -> bool {
    let Some(file) = start_file() else {
        return false;
    };
    let opened = fs::write(&file, WAITS).and_then(|()| open(app, folder));
    let Ok(mut opened) = opened else {
        fs::remove_file(file).ok();
        return false;
    };
    let begin = Instant::now();
    let mut works = true;
    while let Ok(text) = fs::read_to_string(&file) {
        let has_ended = !matches!(opened.try_wait(), Ok(None));
        if has_ended || begin.elapsed() > STARTING {
            let pid = text.parse().ok().and_then(Pid::from_raw);
            if let Some(pid) = pid.filter(|_| !has_ended) {
                kill_process(pid, Signal::KILL).ok();
            }
            // A last look, because it could have opened and closed in between.
            works = fs::remove_file(&file).is_err();
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    // Only waits for the app, which goes on.
    opened.kill().ok();
    opened.wait().ok();
    works
}

fn finish() {
    state::change(|state| (state.ready, state.found) = (None, None));
    remove_waiting();
}

fn go_back(app: &Path, version: &str) {
    let back = waiting().map_err(io::Error::other);
    let is_back = back.and_then(|old| swap(&old, app)).is_ok();
    state::change(|state| {
        state.ready = None;
        state.failed = Some(version.to_owned());
        state.returned = Some(version.to_owned());
    });
    // Otherwise the only copy that works lies there.
    if is_back {
        remove_waiting();
    }
}

fn remove_waiting() {
    if let Ok(app) = waiting()
        && let Some(folder) = app.parent()
    {
        fs::remove_dir_all(folder).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_apps_change_places_and_back() {
        let root = env::temp_dir().join(format!("blinkwright-swap-{}", std::process::id()));
        let (new, app) = (root.join("ready/New.app"), root.join("Old.app"));
        for (path, text) in [(&new, "new"), (&app, "old")] {
            fs::create_dir_all(path).unwrap();
            fs::write(path.join("text"), text).unwrap();
        }
        let read = |path: &Path| fs::read_to_string(path.join("text")).unwrap();
        swap(&new, &app).unwrap();
        assert_eq!((read(&app), read(&new)), ("new".into(), "old".into()));
        swap(&new, &app).unwrap();
        assert_eq!((read(&app), read(&new)), ("old".into(), "new".into()));
        fs::remove_dir_all(&new).unwrap();
        assert!(swap(&new, &app).is_err());
        assert_eq!(read(&app), "old", "a failure leaves the app");
        fs::remove_dir_all(root).unwrap();
    }
}
