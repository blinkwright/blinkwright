//! The helper that installs a new version while no window is open, and the small
//! window that tells about it meanwhile.
//!
//! Both are this program once more. The window has a process of its own, so that
//! the installation never depends on it.

use std::{
    env,
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::{place, ready, start, state, system::update};

const INSTALL: &str = "install-update";
const TELL: &str = "tell-installation";

/// `folder` is the project to open afterwards. The caller ends at once.
pub fn start_helper(folder: Option<&Path>) -> io::Result<()> {
    let started = start_with(INSTALL, folder.map(Path::as_os_str));
    if let Err(error) = &started {
        // No window is left to tell it. The next one does.
        let why = format!("The installation did not start: {error}");
        state::change(|state| state.postponed = Some(why));
    }
    started
}

fn start_with(argument: &str, folder: Option<&OsStr>) -> io::Result<()> {
    let mut command = Command::new(in_place(env::current_exe()?));
    command
        .arg(argument)
        .args(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command.spawn().map(drop)
}

/// Linux names a program that was replaced since its start `… (deleted)`. The
/// new one lies in its place.
fn in_place(program: PathBuf) -> PathBuf {
    let place = program
        .to_str()
        .and_then(|name| name.strip_suffix(" (deleted)"));
    match place {
        Some(place) if !program.exists() => place.into(),
        _ => program,
    }
}

/// Does the work of the helper. False in a normal start.
pub fn helper() -> bool {
    let mut arguments = env::args_os().skip(1);
    if arguments.next().is_none_or(|first| first != INSTALL) {
        start::tell();
        return false;
    }
    install(arguments.next());
    true
}

fn install(folder: Option<OsString>) {
    let turn = state::begin_installation();
    if let Ok(None) = turn {
        // The other helper opens the new version.
        return;
    }
    // Of an installation that was cut off.
    start::opened();
    start_with(TELL, None).ok();
    let app = place();
    let result = match &app {
        Ok(app) => update(app, folder.as_ref()),
        Err(why) => Err(why.advice().trim_end_matches('.').into()),
    };
    let Err(why) = result else {
        return;
    };
    state::change(|state| state.postponed = Some(why));
    // Otherwise the window would take this for an installation that goes on.
    drop(turn);
    match app {
        Ok(app) => crate::system::open(&app, folder.as_ref()).map(drop).ok(),
        Err(_) => again(folder.as_deref()).ok(),
    };
}

/// Opens this version, wherever it lies.
fn again(folder: Option<&OsStr>) -> io::Result<()> {
    let mut command = Command::new(in_place(env::current_exe()?));
    command.args(folder).spawn().map(drop)
}

/// Shows an installation that goes on, instead of a window that would be in its
/// way. False if there is none. `show` gets the new version.
pub fn tells(show: impl FnOnce(String)) -> bool {
    let is_asked = env::args_os().nth(1).is_some_and(|first| first == TELL);
    // The new version itself is not newer than this one.
    let goes_on = || ready().filter(|_| state::is_helped());
    if !is_asked && goes_on().is_none() {
        return false;
    }
    // One such window is enough.
    if let Ok(Some(_turn)) = state::begin_telling()
        && let Some(version) = goes_on()
    {
        show(version);
    }
    true
}

/// The new version comes now, or the helper has given up.
pub fn is_over() -> bool {
    !state::is_helped() || start::has_begun()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With the other name, nothing started after a package was replaced.
    #[test]
    fn finds_its_program_after_it_was_replaced() {
        let place = PathBuf::from("/usr/bin/blinkwright-gui");
        assert_eq!(in_place("/usr/bin/blinkwright-gui (deleted)".into()), place);
        assert_eq!(in_place(place.clone()), place);
        let folder = env::temp_dir().join(format!("blinkwright-place-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let odd = folder.join("mine (deleted)");
        std::fs::write(&odd, "").unwrap();
        assert_eq!(in_place(odd.clone()), odd, "somebody named it so");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
