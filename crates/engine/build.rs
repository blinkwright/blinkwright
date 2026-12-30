//! Tells from which commit the engine and its drivers were built. The results
//! of real boards name it, because the version stays the same for many commits.

use std::{fs, path::Path, process::Command};

fn main() {
    let manifest = fs::read_to_string("Cargo.toml").expect("the manifest can be read");
    let names = manifest
        .lines()
        .filter_map(|line| line.split_once(".workspace"));
    let mut folders: Vec<_> = names.map(|(name, _)| format!("../{name}/src")).collect();
    folders.push("src".into());
    folders.retain(|folder| Path::new(folder).is_dir());
    println!("cargo::rerun-if-changed=build.rs");
    for folder in &folders {
        println!("cargo::rerun-if-changed={folder}");
    }
    // Every commit and every change of the branch adds a line there.
    let log = git(&["rev-parse", "--git-path", "logs/HEAD"]);
    if let Some(log) = log.filter(|log| Path::new(log).is_file()) {
        println!("cargo::rerun-if-changed={log}");
    }
    // Without Git, as from an archive of the source, there is none.
    let Some(commit) = git(&["rev-parse", "--short", "HEAD"]) else {
        return;
    };
    let mut status = vec!["status", "--porcelain", "--"];
    status.extend(folders.iter().map(String::as_str));
    let is_changed = git(&status).is_none_or(|changes| !changes.is_empty());
    let mark = if is_changed { " with changes" } else { "" };
    println!("cargo::rustc-env=BLINKWRIGHT_COMMIT={commit}{mark}");
}

fn git(arguments: &[&str]) -> Option<String> {
    // Without a lock, or it could disturb another Git at work.
    let mut command = Command::new("git");
    let output = command.arg("--no-optional-locks").args(arguments).output();
    let output = output.ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then(|| text.trim().to_owned())
}
