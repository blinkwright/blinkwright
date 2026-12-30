//! What Blinkwright remembers about updates, in a folder beside the settings.

use std::{
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, PoisonError},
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

/// Every program with a window shares it, so that nobody replaces that program.
const WINDOWS: &str = "windows.lock";
/// The helper has it, from its start until the new window is there.
const INSTALLATION: &str = "installation.lock";
/// Somebody can look at a lock in the moment when it is wanted.
const LOOK: Duration = Duration::from_secs(1);

/// Until this program ends.
static OPEN: OnceLock<File> = OnceLock::new();

/// Tells the other programs that this one has windows now.
pub fn window_opens() {
    if let Ok(file) = lock_file(WINDOWS)
        && file.try_lock_shared().is_ok()
    {
        OPEN.set(file).ok();
    }
}

/// True if a program that was started on its own has windows too. An
/// installation would wait for them in vain.
pub(crate) fn others_have_windows() -> bool {
    OPEN.get().is_some_and(is_shared)
}

/// Gives the own part back for a moment, and takes it again.
fn is_shared(own: &File) -> bool {
    let is_shared = own.unlock().is_ok() && is_held(own.try_lock());
    // After an attempt in vain nothing is held, which Windows calls an error.
    own.unlock().ok();
    own.lock_shared().ok();
    is_shared
}

fn is_held(attempt: std::result::Result<(), TryLockError>) -> bool {
    matches!(attempt, Err(TryLockError::WouldBlock))
}

fn lock_file(name: &str) -> Result<File> {
    open_lock(&folder()?.join(name))
}

fn open_lock(path: &Path) -> Result<File> {
    let mut options = File::options();
    let file = options.create(true).truncate(false).write(true).open(path);
    file.map_err(|error| error.to_string())
}

/// Waits until all windows are closed.
pub(crate) fn without_windows(wait: Duration) -> Result<File> {
    take(lock_file(WINDOWS)?, wait)?.ok_or_else(|| "A window of Blinkwright is open".into())
}

/// The turn to install, or `None` if another helper has it.
pub(crate) fn begin_installation() -> Result<Option<File>> {
    take(lock_file(INSTALLATION)?, LOOK)
}

/// The turn to tell about an installation, or `None` if a window does already.
pub(crate) fn begin_telling() -> Result<Option<File>> {
    take(lock_file("telling.lock")?, Duration::ZERO)
}

/// True while a helper is at work.
pub(crate) fn is_helped() -> bool {
    lock_file(INSTALLATION).is_ok_and(|file| is_held(file.try_lock_shared()))
}

/// `None` if somebody still has it after this time.
fn take(file: File, wait: Duration) -> Result<Option<File>> {
    let begin = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) if begin.elapsed() >= wait => return Ok(None),
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(50)),
            Err(TryLockError::Error(error)) => return Err(io::Error::to_string(&error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lock(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("blinkwright-{name}-{}.lock", std::process::id()))
    }

    #[test]
    fn only_one_installs() {
        let path = lock("turn");
        let turn = || take(open_lock(&path).unwrap(), Duration::ZERO).unwrap();
        let first = turn();
        assert!(first.is_some());
        assert!(turn().is_none(), "a second one would begin");
        assert!(is_held(open_lock(&path).unwrap().try_lock_shared()));
        drop(first);
        // A program that another test starts just now holds it until it runs.
        assert!(take(open_lock(&path).unwrap(), LOOK).unwrap().is_some());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn finds_the_windows_of_another_start() {
        let path = lock("windows");
        let window = || {
            let file = open_lock(&path).unwrap();
            file.try_lock_shared().unwrap();
            file
        };
        let own = window();
        assert!(!is_shared(&own));
        let other = window();
        assert!(is_shared(&own));
        drop(other);
        // As above.
        let begin = Instant::now();
        while is_shared(&own) {
            assert!(begin.elapsed() < LOOK, "nobody else has a window");
        }
        let helper = open_lock(&path).unwrap();
        assert!(is_held(helper.try_lock()), "the own window still counts");
        fs::remove_file(path).unwrap();
    }
}
