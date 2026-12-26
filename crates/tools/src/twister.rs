//! What Zephyr's test program Twister needs beside Zephyr. It goes into a
//! folder of Blinkwright, so an installation of the user stays as it is.

use std::{fs, io, path::PathBuf, process::Stdio};

use crate::{frameworks::Environment, install, platforms, program, search_path_for_builds};

/// Another number after a change of the list.
const FOLDER: &str = "twister-2";
const OLDER: [&str; 1] = ["twister-1"];
const COMPLETE: &str = "blinkwright-complete";
/// None of them has to be compiled.
const PACKAGES: [&str; 6] = [
    "natsort==8.4.0",
    "junitparser==5.0.3",
    "ply==3.11",
    "pytest==9.2.0",
    // Only for real boards.
    "pyserial==3.5",
    "tabulate==0.9.0",
];

/// For `PYTHONPATH`.
pub fn twister_packages() -> Option<PathBuf> {
    let folder = install::tools_folder()?.join(FOLDER);
    folder.join(COMPLETE).is_file().then_some(folder)
}

/// Uses the Python of the Zephyr that builds the project.
pub fn install_twister(environment: &Environment, go_on: impl FnMut() -> bool) -> io::Result<()> {
    if twister_packages().is_some() {
        return Ok(());
    }
    let tools = install::tools_folder().ok_or_else(|| io::Error::other("no folder for tools"))?;
    fs::create_dir_all(&tools)?;
    let _installation = install::reserve(&tools, FOLDER)?;
    let folder = tools.join(FOLDER);
    // What is there was cut off.
    if folder.exists() {
        fs::remove_dir_all(&folder)?;
    }
    let names = if cfg!(windows) {
        ["python", "python3"]
    } else {
        ["python3", "python"]
    };
    let mut own = environment
        .folders
        .iter()
        .flat_map(|folder| names.map(|name| program(folder, name)));
    let python = own.find(|path| path.is_file());
    let mut command = crate::background(python.unwrap_or_else(|| names[0].into()));
    environment.apply(&mut command, search_path_for_builds(None));
    command
        .args([
            "-m",
            "pip",
            "install",
            "-q",
            "--only-binary=:all:",
            "--target",
        ])
        .arg(&folder)
        .args(PACKAGES)
        .env("PIP_DISABLE_PIP_VERSION_CHECK", "1")
        // Settings of the user must not lead it to another place.
        .env("PIP_USER", "0")
        .stdin(Stdio::null());
    let log = tools.join(format!("{FOLDER}.log"));
    platforms::run(&mut command, &log, go_on)?;
    fs::remove_file(log).ok();
    for older in OLDER {
        fs::remove_dir_all(tools.join(older)).ok();
    }
    fs::write(folder.join(COMPLETE), "")
}
