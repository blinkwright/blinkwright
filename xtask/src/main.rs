//! Development tasks. Run them with `cargo xtask <task>`.

mod features;

use std::{env, path::Path, process::ExitCode};

fn main() -> ExitCode {
    // This folder is always one level below the root of the repository.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    match env::args().nth(1).as_deref() {
        Some("features") => match features::write(root) {
            Ok(summary) => {
                println!("{summary}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("usage: cargo xtask features");
            ExitCode::FAILURE
        }
    }
}
