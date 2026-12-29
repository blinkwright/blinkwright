//! What users download. Each system makes only its own package.

mod linux;
mod macos;
mod windows;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use crate::app;

/// The programs are in `target/release` already.
const BUILT: &str = "--built";
const UNSIGNED: &str = "not signed, only for this computer";

/// The package, and what is said about its signature.
type Made = (PathBuf, &'static str);

pub fn run(root: &Path, option: Option<&str>) -> Result<String, String> {
    if option.is_some_and(|option| option != BUILT) {
        return Err(format!("usage: cargo xtask package [{BUILT}]"));
    }
    let make = match (env::consts::OS, env::consts::ARCH) {
        ("macos", "aarch64") => {
            macos::check()?;
            macos::make
        }
        ("windows", "x86_64") => windows::make,
        ("linux", "x86_64" | "aarch64") => linux::make,
        _ => {
            return Err(
                "Packages can be made on a Mac with Apple Silicon, on Windows with a 64-bit \
                 processor of Intel or AMD, and on Linux with one of these or of Arm."
                    .into(),
            );
        }
    };
    let target = app::target(root);
    if option.is_none() {
        app::build(root, &["--release"])?;
    }
    let folder = target.join("package");
    if folder.exists() {
        fs::remove_dir_all(&folder).map_err(|error| error.to_string())?;
    }
    fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let (package, state) = make(root, &target.join("release"), &folder)?;
    Ok(format!("{} ({state})", package.display()))
}

fn execute(program: &str, options: &[&str], paths: &[&Path]) -> Result<(), String> {
    println!("> {program} {}", options.first().unwrap_or(&""));
    match Command::new(program).args(options).args(paths).status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{program} failed ({status})")),
        Err(error) => Err(format!("cannot start {program}: {error}")),
    }
}
