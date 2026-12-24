//! Development tasks. Run them with `cargo xtask <task>`.

mod app;
mod check;
mod clean;
mod features;
mod hardware;
mod licences;
mod package;

use std::{env, path::Path, process::ExitCode};

fn main() -> ExitCode {
    // This folder is always one level below the root of the repository.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let result = match env::args().nth(1).as_deref() {
        Some("check") => check::run(root),
        Some("features") => features::write(root),
        Some("hardware") => hardware::write(root),
        Some("app") => app::run(root),
        Some("package") => package::run(root),
        Some("clean") => clean::run(root),
        _ => Err("usage: cargo xtask check | features | hardware | app | package | clean".into()),
    };
    match result {
        Ok(summary) => {
            println!("{summary}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
