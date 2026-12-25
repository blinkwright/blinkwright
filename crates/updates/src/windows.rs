//! The installer for Windows, without its window.
//!
//! Windows replaces no program that runs, but allows to rename it. So the old
//! programs move aside first, also the one that does this, and come back if the
//! new version does not start.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use crate::{ByHand, Package, Result, VERSION};

pub(crate) const PACKAGE: &str = "Blinkwright.exe";
const PROGRAMS: [&str; 2] = ["blinkwright.exe", "blinkwright-gui.exe"];
/// `assets/windows/installer.iss` removes these folders with the program.
const ASIDE: &str = "previous-";
/// The programs of the system that remove Blinkwright know this one.
const REMOVER: &str = "unins000.exe";

pub(crate) fn is_installed(folder: &Path) -> bool {
    folder.join(REMOVER).is_file()
}

pub(crate) fn may_install(folder: &Path) -> std::result::Result<(), ByHand> {
    let trial = folder.join(format!("{ASIDE}trial-{}", std::process::id()));
    fs::create_dir(&trial).map_err(|_| ByHand::NotAllowed)?;
    fs::remove_dir(trial).ok();
    Ok(())
}

fn aside(app: &Path) -> PathBuf {
    app.join(format!("{ASIDE}{VERSION}"))
}

pub(crate) fn install(package: &Path, _: &Package, app: &Path) -> Result<()> {
    let result = move_aside(app)
        .map_err(|error| format!("The programs cannot be replaced: {error}"))
        .and_then(|()| run(package, app));
    if result.is_err() {
        go_back(app);
    }
    result
}

fn move_aside(app: &Path) -> io::Result<()> {
    clean(app);
    let aside = aside(app);
    fs::create_dir_all(&aside)?;
    PROGRAMS
        .iter()
        .try_for_each(|name| fs::rename(app.join(name), aside.join(name)))
}

fn run(package: &Path, app: &Path) -> Result<()> {
    let mut place = std::ffi::OsString::from("/DIR=");
    place.push(app);
    let mut command = Command::new(package);
    command
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
        .arg(place)
        .current_dir(env::temp_dir());
    let status = command.status().map_err(|error| {
        format!("Windows did not start the installer ({error}). Download it from the website")
    })?;
    let is_there = PROGRAMS.iter().all(|name| app.join(name).is_file());
    if !status.success() || !is_there {
        return Err(
            "The installer did not finish. Download it from the website if this happens again"
                .into(),
        );
    }
    Ok(())
}

/// Puts the old programs over the new ones. True if all are back.
pub(crate) fn go_back(app: &Path) -> bool {
    let aside = aside(app);
    // Each one, also if another fails.
    let back = PROGRAMS.map(|name| {
        let old = aside.join(name);
        !old.exists() || fs::rename(old, app.join(name)).is_ok()
    });
    fs::remove_dir(aside).ok();
    back.iter().all(|is_back| *is_back)
}

/// Removes old programs, but not those that still run.
pub(crate) fn clean(app: &Path) {
    let entries = fs::read_dir(app).into_iter().flatten().flatten();
    for entry in entries {
        if entry.file_name().to_string_lossy().starts_with(ASIDE) {
            fs::remove_dir_all(entry.path()).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = env::temp_dir().join(format!("blinkwright-{name}-{}", std::process::id()));
        fs::remove_dir_all(&folder).ok();
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn knows_an_installed_program() {
        let app = folder("installed");
        assert!(!is_installed(&app));
        fs::write(app.join(REMOVER), "").unwrap();
        assert!(is_installed(&app));
        assert_eq!(may_install(&app), Ok(()));
        assert_eq!(fs::read_dir(&app).unwrap().count(), 1, "nothing is left");
        fs::remove_dir_all(app).unwrap();
    }

    #[test]
    fn a_failed_installation_leaves_the_old_programs() {
        let app = folder("failed");
        let read = |name: &str| fs::read_to_string(app.join(name)).unwrap();
        for name in PROGRAMS {
            fs::write(app.join(name), "old").unwrap();
        }
        let package = Package {
            url: String::new(),
            size: 0,
            sha256: String::new(),
        };
        assert!(install(&app.join("nothing.exe"), &package, &app).is_err());
        assert_eq!(PROGRAMS.map(read), ["old", "old"]);

        // The new version is there, and does not start.
        move_aside(&app).unwrap();
        for name in PROGRAMS {
            fs::write(app.join(name), "new").unwrap();
        }
        assert!(go_back(&app));
        assert_eq!(PROGRAMS.map(read), ["old", "old"]);
        assert_eq!(fs::read_dir(&app).unwrap().count(), 2, "nothing is left");
        fs::remove_dir_all(app).unwrap();
    }
}
