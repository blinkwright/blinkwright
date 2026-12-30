//! Newer versions of Blinkwright: finds them, downloads them, and puts them in
//! the place of this one.
//!
//! `update.json` of the newest release on GitHub tells the version and its
//! packages. Whether a package is genuine is not decided by this file but by
//! a signature: of the app on macOS, see [`package`], and of the list itself on
//! the other systems, see [`signed`].

mod helper;
#[cfg(target_os = "macos")]
mod install;
#[cfg(not(target_os = "macos"))]
mod installer;
#[cfg(not(any(target_os = "macos", windows)))]
mod linux;
#[cfg(target_os = "macos")]
mod package;
#[cfg(not(target_os = "macos"))]
pub mod signed;
mod start;
mod state;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "macos")]
use install as system;
#[cfg(not(target_os = "macos"))]
use installer as system;

use std::{
    collections::BTreeMap,
    env,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

pub use helper::{helper, is_over, start_helper, tells};
#[cfg(target_os = "macos")]
pub use install::{install_here, install_ready, opened};
#[cfg(not(target_os = "macos"))]
pub use installer::{install_here, install_ready, opened, place, prepare};
#[cfg(target_os = "macos")]
pub use package::{place, prepare};
pub use state::{News, news, window_opens};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Where everybody finds the packages.
pub const PAGE: &str = "https://www.blinkwright.com/download/";
/// GitHub leaves drafts and pre-releases out of `latest`.
const ADDRESS: &str =
    "https://github.com/blinkwright/blinkwright/releases/latest/download/update.json";
/// Another address, for tests and for companies with a copy of their own. The
/// signature still has to be right.
const OTHER_ADDRESS: &str = "BLINKWRIGHT_UPDATES";
/// How often Blinkwright looks by itself.
pub const PAUSE: Duration = Duration::from_secs(24 * 60 * 60);
/// The system asks for it during the installation. So only the user starts that,
/// never the next start of the window.
pub const ASKS_FOR_PASSWORD: bool = cfg!(target_os = "linux");
/// More than `update.json` ever has.
const MOST_TEXT: u64 = 64 * 1024;

type Result<T> = std::result::Result<T, String>;

/// `update.json`, written by `cargo xtask update-file`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    /// The page that tells what is new.
    pub notes: String,
    /// By system and processor, such as `macos-aarch64`.
    pub packages: BTreeMap<String, Package>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Package {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

impl Release {
    fn read(text: &str) -> Result<Self> {
        let release: Self = serde_json::from_str(text)
            .map_err(|error| format!("The list of versions cannot be read: {error}"))?;
        // It is opened in the browser.
        if number(&release.version).is_none() || !release.notes.starts_with("https://") {
            return Err("The list of versions is not valid".into());
        }
        Ok(release)
    }

    pub fn is_newer(&self) -> bool {
        is_newer(&self.version, VERSION)
    }

    /// For this computer.
    pub fn package(&self) -> Option<&Package> {
        let system = format!("{}-{}", env::consts::OS, env::consts::ARCH);
        self.packages.get(&system)
    }
}

fn number(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|part| part.parse().ok());
    let number = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(number)
}

fn is_newer(version: &str, than: &str) -> bool {
    matches!((number(version), number(than)), (Some(a), Some(b)) if a > b)
}

/// Asks GitHub now. `None` if this is the newest version.
pub fn check() -> Result<Option<Release>> {
    let address = env::var(OTHER_ADDRESS).unwrap_or_else(|_| ADDRESS.into());
    let text = tools::fetch_text(&address, MOST_TEXT)
        .map_err(|error| format!("Cannot look for a newer version: {error}"))?;
    // Before the first release, there is no list.
    let release = text.as_deref().map(Release::read).transpose()?;
    let release = release.filter(Release::is_newer);
    state::change(|state| {
        state.checked = Some(now());
        state.found.clone_from(&release);
    });
    Ok(release)
}

/// What the last [`check`] found.
pub fn found() -> Option<Release> {
    state::load().found.filter(Release::is_newer)
}

/// The same for a start of the window: asks at most once a day, and leaves out
/// what the user skipped and what did not start.
pub fn check_by_itself() -> Result<Option<Release>> {
    let state = state::load();
    let is_recent = state.checked.is_some_and(|then| {
        // A clock that was wrong must not stop it for years.
        now()
            .checked_sub(then)
            .is_some_and(|age| age < PAUSE.as_secs())
    });
    let release = match is_recent {
        true => found(),
        false => check()?,
    };
    Ok(release.filter(|release| !state.is_unwanted(&release.version)))
}

/// Never tells about this version again, unless the user asks.
pub fn skip(release: &Release) {
    state::change(|state| state.skipped = Some(release.version.clone()));
}

fn now() -> u64 {
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    time.unwrap_or_default().as_secs()
}

/// The version that waits for the next start.
pub fn ready() -> Option<String> {
    let ready = state::load().ready?;
    is_newer(&ready, VERSION).then_some(ready)
}

/// What still stands against an installation now, besides the `own` project.
pub fn work(own: Option<&Path>) -> Option<String> {
    let others = "Another Blinkwright still has a window open";
    client::engines::work(own).or_else(|| state::others_have_windows().then(|| others.into()))
}

/// Why this copy cannot replace itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ByHand {
    /// Not from a package of a release.
    OwnBuild,
    /// From an installer or a package, but this computer or this version cannot
    /// install a new one by itself.
    Installer,
    /// Opened from the disk image, or macOS moved it aside.
    NotInstalled,
    /// Only an administrator may change it.
    NotAllowed,
}

impl ByHand {
    pub fn advice(self) -> &'static str {
        match self {
            Self::OwnBuild => {
                "You built this copy yourself. Get the new source code, or download a package if there is one for your system."
            }
            Self::Installer => {
                "Download the new version and install it over this one. Your settings and projects stay as they are."
            }
            Self::NotInstalled => {
                "Blinkwright was not opened from the Applications folder. Drag it there first, then it can update itself."
            }
            Self::NotAllowed => {
                "Your account may not change this app. Download the new version, or ask an administrator."
            }
        }
    }
}

/// For programs that ask whether there is a newer version.
#[derive(Serialize)]
pub struct Report {
    pub version: &'static str,
    /// `None` if this is the newest.
    pub newest: Option<String>,
    pub notes: Option<String>,
    /// Downloaded, and installed at the next start.
    pub ready: Option<String>,
    /// How the user gets it.
    pub advice: Option<&'static str>,
}

pub fn report() -> Result<Report> {
    let release = check()?;
    let advice = release.as_ref().map(|_| match place() {
        Ok(_) => {
            "In the window: Settings → Updates. On the command line: blinkwright update --install"
        }
        Err(why) => why.advice(),
    });
    Ok(Report {
        version: VERSION,
        newest: release.as_ref().map(|release| release.version.clone()),
        notes: release.map(|release| release.notes),
        ready: ready(),
        advice,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.99.0"));
        for (version, than) in [("0.1.0", "0.1.0"), ("0.1.0", "0.2.0")] {
            assert!(!is_newer(version, than));
        }
        for wrong in ["", "1", "1.2", "1.2.3.4", "1.2.3-beta", "v1.2.3", "-1.0.0"] {
            assert!(!is_newer(wrong, "0.0.0"), "{wrong}");
        }
    }

    #[test]
    fn refuses_a_list_that_could_open_something_else() {
        let list = |version: &str, notes: &str| {
            Release::read(&format!(
                r#"{{"version":"{version}","notes":"{notes}","packages":{{}}}}"#
            ))
        };
        assert!(list("9.0.0", "https://example.com").unwrap().is_newer());
        assert!(list("9.0.0", "file:///Applications").is_err());
        assert!(list("../9", "https://example.com").is_err());
        assert!(Release::read("<html>").is_err());
    }
}
