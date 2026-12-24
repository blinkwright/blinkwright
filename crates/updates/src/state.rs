//! What Blinkwright remembers about updates, in a folder beside the settings.

use std::{
    fs::{self, File, TryLockError},
    io,
    path::PathBuf,
    sync::{Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::{Release, Result, VERSION, is_newer};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(crate) struct State {
    /// Seconds since 1970 of the last look at GitHub.
    pub checked: Option<u64>,
    pub skipped: Option<String>,
    /// The last one that did not start.
    pub failed: Option<String>,
    /// Downloaded and checked.
    pub ready: Option<String>,
    /// Why the last installation was put off. The next window tells it.
    pub postponed: Option<String>,
    /// The version that gave its place back. The next window tells it.
    pub returned: Option<String>,
    pub found: Option<Release>,
}

impl State {
    pub fn is_unwanted(&self, version: &str) -> bool {
        [&self.skipped, &self.failed]
            .into_iter()
            .flatten()
            .any(|unwanted| unwanted == version)
    }
}

pub(crate) fn folder() -> Result<PathBuf> {
    let settings = settings::folder().ok_or("There is no folder for the settings")?;
    let folder = settings.join("updates");
    fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    Ok(folder)
}

pub(crate) fn load() -> State {
    let file = folder().ok().map(|folder| folder.join("state.toml"));
    file.and_then(|file| settings::read(&file))
        .unwrap_or_default()
}

/// Losing it does no harm: Blinkwright looks and downloads again.
pub(crate) fn change(change: impl FnOnce(&mut State)) {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let mut state = load();
    change(&mut state);
    if let Ok(folder) = folder() {
        settings::write(&folder.join("state.toml"), &state).ok();
    }
}

/// What the user should know after a start.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// This is the new version, and this page tells what is new.
    Updated(Option<String>),
    /// This version did not start, so the previous one is back.
    Returned(String),
    /// Why this version waits for another start.
    Postponed(String, String),
}

/// Tells it only once.
pub fn news() -> Option<News> {
    let state = load();
    if state.ready.as_deref() == Some(VERSION) {
        // The installation, which still runs, takes care of the rest.
        let release = state.found.filter(|found| found.version == VERSION);
        return Some(News::Updated(release.map(|release| release.notes)));
    }
    let news = match (state.returned, state.postponed, state.ready) {
        (Some(version), ..) => Some(News::Returned(version)),
        (_, Some(why), Some(version)) if is_newer(&version, VERSION) => {
            Some(News::Postponed(version, why))
        }
        _ => None,
    };
    if news.is_some() {
        change(|state| (state.returned, state.postponed) = (None, None));
    }
    news
}

/// Exists as long as a window is open, so that nobody replaces its program.
pub struct WindowOpen(#[allow(dead_code)] File);

impl WindowOpen {
    /// `None` if the app is being replaced now, or files cannot be locked.
    pub fn begin() -> Option<Self> {
        let file = lock_file().ok()?;
        file.try_lock_shared().ok()?;
        Some(Self(file))
    }
}

fn lock_file() -> Result<File> {
    let path = folder()?.join("windows.lock");
    let mut options = File::options();
    let file = options.create(true).truncate(false).write(true).open(path);
    file.map_err(|error| error.to_string())
}

/// Waits until all windows are closed.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn without_windows(wait: Duration) -> Result<File> {
    let file = lock_file()?;
    let begin = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if begin.elapsed() >= wait => {
                return Err("A window of Blinkwright is open".into());
            }
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(50)),
            Err(TryLockError::Error(error)) => return Err(io::Error::to_string(&error)),
        }
    }
}
