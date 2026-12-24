//! The app in its package, and whether it is genuine.
//!
//! Two things make it so. The checksum of `update.json` shows that the download
//! is complete. The signature shows who made it: only the owner of the
//! certificate can sign it, not somebody who gets into the account on GitHub.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use rustix::fs::{Access, access};

use crate::{ByHand, Release, Result, VERSION, is_newer, state};

pub(crate) const APP: &str = "Blinkwright.app";
/// Signed by Apple's certificate for the team of Blinkwright, as this app.
const GENUINE: &str = "=anchor apple generic \
    and certificate 1[field.1.2.840.113635.100.6.2.6] exists \
    and certificate leaf[field.1.2.840.113635.100.6.1.13] exists \
    and certificate leaf[subject.OU] = \"JRR88GPY5U\" \
    and identifier \"com.blinkwright.app\"";

/// The app around the program that runs now, if it can be replaced.
pub fn place() -> std::result::Result<PathBuf, ByHand> {
    let program = env::current_exe().and_then(dunce::canonicalize);
    let program = program.map_err(|_| ByHand::OwnBuild)?;
    let app = app_around(&program).ok_or(ByHand::OwnBuild)?;
    check_signature(app).map_err(|_| ByHand::OwnBuild)?;
    let is_aside = app.components().any(|part| {
        // macOS runs an app from a copy there, until the user moves it.
        part.as_os_str() == "AppTranslocation"
    });
    if is_aside || app.starts_with("/Volumes") && !is_writable(app) {
        return Err(ByHand::NotInstalled);
    }
    if !is_writable(app) || !app.parent().is_some_and(is_writable) {
        return Err(ByHand::NotAllowed);
    }
    Ok(app.to_owned())
}

/// The window is in `Contents/MacOS`, the command line in `Contents/Helpers`.
fn app_around(program: &Path) -> Option<&Path> {
    let contents = program.parent()?.parent()?;
    let app = contents.parent()?;
    let is_app = contents.ends_with("Contents") && app.extension().is_some_and(|end| end == "app");
    is_app.then_some(app)
}

fn is_writable(path: &Path) -> bool {
    access(path, Access::WRITE_OK).is_ok()
}

fn check_signature(app: &Path) -> Result<()> {
    let mut command = Command::new("/usr/bin/codesign");
    let options = ["--verify", "--deep", "--strict", "--test-requirement"];
    command.args(options).arg(GENUINE).arg(app);
    tools::run(&mut command)
        .map_err(|error| format!("The signature of the new version is not valid ({error})"))
}

/// Refuses also a genuine app that is not the promised one, because an older
/// version could bring back a mistake that was corrected.
pub(crate) fn check(app: &Path, version: &str) -> Result<()> {
    check_signature(app)?;
    let list = app.join("Contents/Info.plist");
    let mut command = Command::new("/usr/bin/plutil");
    command.args(["-extract", "CFBundleShortVersionString", "raw", "-o", "-"]);
    let output = command.arg(list).output().map_err(|e| e.to_string())?;
    let found = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if found != version || !is_newer(version, VERSION) {
        return Err(format!(
            "The package has version {found} instead of {version}, so it was refused"
        ));
    }
    Ok(())
}

/// Where the app waits for the next start.
pub(crate) fn waiting() -> Result<PathBuf> {
    Ok(state::folder()?.join("ready").join(APP))
}

/// Downloads a version and checks it. It waits for `install_ready`.
/// `progress` stops the download by returning false.
pub fn prepare(release: &Release, progress: impl FnMut(u64) -> bool) -> Result<()> {
    let version = &release.version;
    let ready = waiting()?;
    if state::load().ready.as_ref() == Some(version) && check(&ready, version).is_ok() {
        return Ok(());
    }
    let package = release
        .package()
        .ok_or("There is no package of this version for your computer")?;
    let folder = state::folder()?;
    let turn = fs::File::create(folder.join("download.lock")).map_err(|e| e.to_string())?;
    if turn.try_lock().is_err() {
        return Err("Another window downloads it already".into());
    }
    let image = folder.join("package.dmg.part");
    let unpacked = folder.join("unpacked");
    let clean = || {
        fs::remove_file(&image).ok();
        fs::remove_dir_all(&unpacked).ok();
    };
    clean();
    let result = tools::fetch_file(
        &package.url,
        package.size,
        &package.sha256,
        &image,
        progress,
    )
    .and_then(|()| fs::create_dir(&unpacked))
    .and_then(|()| tools::unpack(&image, &unpacked))
    .map_err(|error| format!("The download failed: {error}"))
    .and_then(|()| check(&unpacked.join(APP), version))
    .and_then(|()| keep(&unpacked, &ready));
    clean();
    result?;
    state::change(|state| {
        state.ready = Some(version.clone());
        // The user wants it now, whatever was before.
        (state.skipped, state.failed, state.postponed) = (None, None, None);
    });
    Ok(())
}

fn keep(unpacked: &Path, ready: &Path) -> Result<()> {
    let folder = ready.parent().expect("it lies in a folder");
    state::change(|state| state.ready = None);
    if folder.exists() {
        fs::remove_dir_all(folder).map_err(|error| error.to_string())?;
    }
    fs::rename(unpacked, folder).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_app_around_both_programs() {
        for program in ["Contents/MacOS/Blinkwright", "Contents/Helpers/blinkwright"] {
            let app = Path::new("/Applications/Blinkwright.app");
            assert_eq!(app_around(&app.join(program)), Some(app));
        }
        for program in ["/repo/target/release/blinkwright", "/blinkwright", "/"] {
            assert_eq!(app_around(Path::new(program)), None);
        }
    }

    #[test]
    fn refuses_an_app_of_somebody_else() {
        // Genuine for Apple, and not ours.
        let app = Path::new("/System/Applications/Calculator.app");
        let why = check(app, "99.0.0").unwrap_err();
        assert!(why.contains("signature"), "{why}");
        // A build of this repository has no certificate.
        assert_eq!(place(), Err(ByHand::OwnBuild));
    }
}
