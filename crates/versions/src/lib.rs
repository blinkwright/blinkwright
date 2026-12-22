//! Connects version control with firmware: from which commit a program was
//! built, what changes cost in flash and RAM, and new repositories.

mod changes;
mod cost;
mod generated;
mod journal;
mod origin;
mod risks;
mod start;
mod time;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub use changes::{ChangedFile, Changes, changes, patch};
pub use cost::{Cost, cost};
pub use generated::{Generated, Lost, generated};
pub use journal::{Build, Journal, Part, Recorder};
pub use origin::{describe, describe_chip, origin};
pub use risks::{Risk, risks};
pub use start::{Started, can_start, start, start_project};
pub use time::{ago, now};

/// The approvals that the user has given in the window.
pub fn approvals() -> Option<PathBuf> {
    Some(settings::folder()?.join("repositories.toml"))
}

/// The repository of a project, with what the user has approved for it.
pub fn repository(folder: &Path) -> git::Result<Option<git::Repository>> {
    let Some(mut repository) = git::Repository::find(folder)? else {
        return Ok(None);
    };
    let approved: Option<BTreeMap<String, String>> =
        approvals().as_deref().and_then(settings::read);
    let root = repository.root().to_string_lossy().into_owned();
    repository.approve(approved.and_then(|all| all.get(&root).cloned()));
    Ok(Some(repository))
}

/// A Git error with the next step for somebody without the window.
pub fn explain(error: &git::Error) -> String {
    match error {
        git::Error::Untrusted(programs) => format!(
            "Git would start programs of this repository: {}. Allow them first in the Git panel \
             of the Blinkwright window.",
            programs.names.join(", ")
        ),
        error => error.to_string(),
    }
}

fn hex(bytes: impl AsRef<[u8]>) -> String {
    bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn digest(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    hex(sha2::Sha256::digest(bytes))
}
