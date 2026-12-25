//! Windows and Linux: installs the package of a new version with the program of
//! the system for it, and opens it again.
//!
//! As on macOS, the old program does it once more as a helper, with
//! [`ARGUMENT`], after all windows are closed.

use std::{
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use sha2::{Digest as _, Sha256};

#[cfg(not(windows))]
use crate::linux as system;
#[cfg(windows)]
use crate::windows as system;
use crate::{
    ADDRESS, ASKS_FOR_PASSWORD, ByHand, MOST_TEXT, OTHER_ADDRESS, Package, Release, Result,
    VERSION, is_newer, ready, signed, start, state,
};

const ARGUMENT: &str = "install-update";
/// The old window gives its chip back first.
const CLOSING: Duration = Duration::from_secs(20);
/// An antivirus program looks at a new program at its first start.
const STARTING: Duration = Duration::from_secs(60);
const LIST: &str = "update.json";
const SIGNATURE: &str = "update.json.sig";

// The package

/// The folder of the program that runs now, if it can be replaced.
pub fn place() -> std::result::Result<PathBuf, ByHand> {
    let program = env::current_exe().map_err(|_| ByHand::OwnBuild)?;
    let folder = program.parent().filter(|at| system::is_installed(at));
    let folder = folder.ok_or(ByHand::OwnBuild)?;
    if !signed::has_key() {
        return Err(ByHand::Installer);
    }
    system::may_install(folder)?;
    Ok(folder.to_owned())
}

/// Where the package waits, together with its signed list.
fn waiting() -> Result<PathBuf> {
    Ok(state::folder()?.join("ready"))
}

/// Refuses also a genuine package that is not the promised one, because an
/// older version could bring back a mistake that was corrected.
fn check(folder: &Path, version: &str, key: &str) -> Result<Package> {
    let read = |name: &str| fs::read_to_string(folder.join(name)).map_err(|e| e.to_string());
    let release = signed::read(&read(LIST)?, &read(SIGNATURE)?, key)?;
    if release.version != version || !is_newer(version, VERSION) {
        return Err(format!(
            "The package has version {} instead of {version}, so it was refused",
            release.version
        ));
    }
    let package = release.package().ok_or(NO_PACKAGE)?;
    let content = fs::read(folder.join(system::PACKAGE)).map_err(|e| e.to_string())?;
    let sum: String = Sha256::digest(&content)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if sum != package.sha256 {
        return Err("The package was changed after the download, so it was refused".into());
    }
    Ok(package.clone())
}

const NO_PACKAGE: &str = "There is no package of this version for your computer";

/// The newest list with its signature, as they are on the server.
fn fetch_list() -> Result<(String, String)> {
    let address = env::var(OTHER_ADDRESS).unwrap_or_else(|_| ADDRESS.into());
    let fetch = |address: &str| {
        tools::fetch_text(address, MOST_TEXT)
            .map_err(|error| format!("The download failed: {error}"))?
            .ok_or_else(|| {
                "This version has no signature, so it cannot install itself. Download it from the \
                 website"
                    .to_owned()
            })
    };
    Ok((
        fetch(&address)?,
        fetch(&format!("{address}{}", signed::END))?,
    ))
}

/// Downloads a version and checks it. It waits for the installation.
/// `progress` stops the download by returning false.
pub fn prepare(release: &Release, progress: impl FnMut(u64) -> bool) -> Result<()> {
    let version = &release.version;
    let ready = waiting()?;
    if state::load().ready.as_ref() == Some(version) && check(&ready, version, signed::KEY).is_ok()
    {
        return Ok(());
    }
    let (list, signature) = fetch_list()?;
    // What was found before had no signature.
    let release = signed::read(&list, &signature, signed::KEY)?;
    if release.version != *version {
        return Err("There is another version by now. Look for it again".into());
    }
    let package = release.package().ok_or(NO_PACKAGE)?;
    let folder = state::folder()?;
    let turn = fs::File::create(folder.join("download.lock")).map_err(|e| e.to_string())?;
    if turn.try_lock().is_err() {
        return Err("Another window downloads it already".into());
    }
    let new = folder.join("unpacked");
    let clean = || fs::remove_dir_all(&new).ok();
    clean();
    let result = fs::create_dir(&new)
        .and_then(|()| {
            let file = new.join(system::PACKAGE);
            tools::fetch_file(&package.url, package.size, &package.sha256, &file, progress)
        })
        .and_then(|()| fs::write(new.join(LIST), &list))
        .and_then(|()| fs::write(new.join(SIGNATURE), &signature))
        .map_err(|error| format!("The download failed: {error}"))
        .and_then(|()| check(&new, version, signed::KEY))
        .and_then(|_| keep(&new, &ready));
    clean();
    result?;
    state::change(|state| {
        state.ready = Some(version.clone());
        // The user wants it now, whatever was before.
        (state.skipped, state.failed, state.postponed) = (None, None, None);
    });
    Ok(())
}

fn keep(new: &Path, ready: &Path) -> Result<()> {
    state::change(|state| state.ready = None);
    if ready.exists() {
        fs::remove_dir_all(ready).map_err(|error| error.to_string())?;
    }
    fs::rename(new, ready).map_err(|error| error.to_string())
}

// The installation

/// Starts the installation before a window opens. True if this program has to
/// end now.
pub fn install_ready(folder: Option<&Path>) -> bool {
    // A question for the password must not come out of nowhere.
    if ASKS_FOR_PASSWORD {
        return false;
    }
    let state = state::load();
    // It was put off a moment ago. The window tells why.
    if ready().is_none() || state.postponed.is_some() {
        return false;
    }
    let is_free = state::without_windows(Duration::ZERO).is_ok();
    is_free
        && place().is_ok()
        && client::engines::work(None).is_none()
        && start_helper(folder).is_ok()
}

/// `folder` is the project to open afterwards. The caller ends at once.
pub fn start_helper(folder: Option<&Path>) -> io::Result<()> {
    let mut command = quiet(&env::current_exe()?);
    command.arg(ARGUMENT).args(folder);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command.spawn().map(drop)
}

fn quiet(program: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// Does the work of the helper. False in a normal start.
pub fn helper() -> bool {
    let mut arguments = env::args_os().skip(1);
    if arguments.next().is_none_or(|first| first != ARGUMENT) {
        start::tell();
        return false;
    }
    let folder = arguments.next();
    let Ok(app) = place() else {
        return true;
    };
    match exchange(&app, CLOSING) {
        Ok(version) => {
            if starts(&app, folder.as_ref()) || !system::go_back(&app) {
                finish();
            } else {
                returned(&version);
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
    let app = place().map_err(|why| why.advice())?;
    let version = exchange(&app, Duration::ZERO)?;
    let answer = Command::new(program(&app, "blinkwright"))
        .arg("--version")
        .output();
    let says = answer.map(|answer| String::from_utf8_lossy(&answer.stdout).into_owned());
    if says.is_ok_and(|text| text.split_whitespace().any(|word| word == version)) {
        finish();
        return Ok(version);
    }
    if system::go_back(&app) {
        returned(&version);
        state::change(|state| state.returned = None);
        return Err(format!(
            "Version {version} does not start on this computer, so {VERSION} is back"
        ));
    }
    finish();
    Err(format!(
        "Version {version} is installed, but does not start on this computer"
    ))
}

/// Gives the version that is installed now.
fn exchange(app: &Path, wait: Duration) -> Result<String> {
    let version = ready().ok_or("There is no new version")?;
    // Until the exchange is done, no window opens and no other one begins.
    let _turn = state::without_windows(wait)?;
    client::engines::end()?;
    let new = waiting()?;
    // Somebody could have changed it since the download.
    let package = check(&new, &version, signed::KEY).inspect_err(|_| {
        state::change(|state| state.ready = None);
    })?;
    system::install(&new.join(system::PACKAGE), &package, app)?;
    Ok(version)
}

fn program(app: &Path, name: &str) -> PathBuf {
    app.join(format!("{name}{}", env::consts::EXE_SUFFIX))
}

fn open(app: &Path, folder: Option<&OsString>) -> io::Result<Child> {
    quiet(&program(app, "blinkwright-gui")).args(folder).spawn()
}

/// Opens the new version, and waits until it says that its window is there.
fn starts(app: &Path, folder: Option<&OsString>) -> bool {
    let opened = start::expect().and_then(|()| open(app, folder));
    let Ok(mut opened) = opened else {
        start::stop_waiting();
        return false;
    };
    let begin = Instant::now();
    while start::text().is_some() {
        let has_ended = !matches!(opened.try_wait(), Ok(None));
        if has_ended || begin.elapsed() > STARTING {
            // It could have opened and closed since the last look.
            let works = start::stop_waiting();
            if !works {
                opened.kill().ok();
                opened.wait().ok();
            }
            return works;
        }
        thread::sleep(Duration::from_millis(100));
    }
    true
}

/// The window is there and stays, so this version works.
pub fn opened() {
    start::opened();
    #[cfg(windows)]
    if let Ok(app) = place() {
        system::clean(&app);
    }
}

fn finish() {
    state::change(|state| (state.ready, state.found) = (None, None));
    remove_waiting();
}

fn returned(version: &str) {
    state::change(|state| {
        state.ready = None;
        state.failed = Some(version.to_owned());
        state.returned = Some(version.to_owned());
    });
    remove_waiting();
}

fn remove_waiting() {
    if let Ok(folder) = waiting() {
        fs::remove_dir_all(folder).ok();
    }
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};

    use super::*;

    #[test]
    fn refuses_a_package_that_was_changed() {
        let folder = env::temp_dir().join(format!("blinkwright-package-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let hex = |bytes: &[u8]| -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() };
        let pair = Ed25519KeyPair::generate().unwrap();
        let key = hex(pair.public_key().as_ref());
        let write = |version: &str| {
            let list = serde_json::json!({
                "version": version,
                "notes": "https://example.com",
                "packages": { format!("{}-{}", env::consts::OS, env::consts::ARCH): {
                    "url": "https://example.com/package",
                    "size": 5,
                    "sha256": hex(&Sha256::digest(b"hello")),
                }},
            });
            let list = list.to_string();
            fs::write(
                folder.join(SIGNATURE),
                hex(pair.sign(list.as_bytes()).as_ref()),
            )
            .unwrap();
            fs::write(folder.join(LIST), list).unwrap();
            fs::write(folder.join(system::PACKAGE), "hello").unwrap();
        };
        write("99.0.0");
        assert!(check(&folder, "99.0.0", &key).is_ok());
        assert!(check(&folder, "99.0.1", &key).is_err(), "not the promised");
        fs::write(folder.join(system::PACKAGE), "other").unwrap();
        let why = check(&folder, "99.0.0", &key).unwrap_err();
        assert!(why.contains("changed"), "{why}");
        write("0.0.1");
        assert!(check(&folder, "0.0.1", &key).is_err(), "an older version");
        fs::remove_dir_all(folder).unwrap();
    }
}
