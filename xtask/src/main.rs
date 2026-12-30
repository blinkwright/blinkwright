//! Development tasks. Run them with `cargo xtask <task>`.

mod app;
mod boards;
mod check;
mod clean;
mod features;
mod hardware;
mod licences;
mod notes;
mod package;
mod projects;
mod sdk_boards;
mod st_versions;
mod update_file;
mod update_key;
mod versions;

use std::{env, path::Path, process::ExitCode};

fn main() -> ExitCode {
    // This folder is always one level below the root of the repository.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let result = match env::args().nth(1).as_deref() {
        Some("check") => check::run(root),
        Some("features") => features::write(root),
        Some("hardware") => hardware::write(root),
        Some("app") => app::run(root),
        Some("package") => package::run(root, env::args().nth(2).as_deref()),
        Some("notes") => notes::run(root, env::args().nth(2).as_deref()),
        Some("update-file") => update_file::run(env::args().nth(2).as_deref()),
        Some("update-key") => update_key::create(root, env::args().nth(2).as_deref()),
        Some("sign-update") => update_key::sign(root, env::args().nth(2).as_deref()),
        Some("boards") => boards::run(root, env::args().nth(2).as_deref()),
        Some("versions") => versions::run(root),
        Some("projects") => projects::run(root, env::args().nth(2).as_deref()),
        Some("clean") => clean::run(root),
        _ => Err(
            "usage: cargo xtask check | features | hardware | app | package | notes | \
             update-file | update-key | sign-update | boards | versions | projects | \
             clean"
                .into(),
        ),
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
