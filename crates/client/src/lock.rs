//! Shared actions for the build tools of one project.
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};
use tools::lock::{self, FILE, Lock};

pub const PAUSED: &str = "blinkwright.lock.paused";

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Check,
    Save,
    Cache,
    Restore,
    Pause,
    Resume,
}

#[derive(Serialize)]
pub struct Report {
    pub message: String,
    pub lock: Option<Lock>,
}

pub fn run(folder: &Path, action: Action) -> Result<Report, String> {
    perform(folder, action).map_err(|why| why.to_string())
}

fn perform(folder: &Path, action: Action) -> io::Result<Report> {
    let compiler = crate::setup::compiler();
    let compiler = compiler.as_deref();
    if matches!(action, Action::Pause | Action::Resume) {
        let (from, to, message) = if action == Action::Pause {
            (
                FILE,
                PAUSED,
                "The saved versions are paused. Builds use the usual settings.",
            )
        } else {
            (PAUSED, FILE, "Builds use the saved versions again.")
        };
        let from = folder.join(from);
        let to = folder.join(to);
        let is_there = |file: &Path| fs::symlink_metadata(file).is_ok_and(|meta| meta.is_file());
        if !is_there(&from) && is_there(&to) {
            return Err(io::Error::other(match action {
                Action::Pause => "The saved versions are paused already. Resume them to use them.",
                _ => "The saved versions are in use already.",
            }));
        }
        if !is_there(&from) && !to.try_exists()? {
            return Err(io::Error::other(
                "This project has no saved versions. Save the build tools first.",
            ));
        }
        if !is_there(&from) || to.try_exists()? {
            return Err(io::Error::other(
                "Check the two lock files. Move the one you want to keep aside first.",
            ));
        }
        // Never overwrite another lock, even if a second window raced us.
        fs::hard_link(&from, &to)?;
        fs::remove_file(from)?;
        return Ok(Report {
            message: message.into(),
            lock: None,
        });
    }
    let lock = if action == Action::Save {
        if folder.join(PAUSED).try_exists()? {
            return Err(io::Error::other(
                "Resume the paused lock or move it aside before saving another one.",
            ));
        }
        project::lock::create(folder, compiler)?
    } else {
        lock::read(folder)?.ok_or_else(|| {
            io::Error::other(
                "No active blinkwright.lock. Save the build tools or resume a paused lock.",
            )
        })?
    };
    let summary = lock
        .tools
        .iter()
        .map(|entry| format!("{} {}", entry.tool.name(), entry.version))
        .collect::<Vec<_>>()
        .join(", ");
    let message = match action {
        Action::Save => format!("Saved in {FILE}. {summary}"),
        Action::Cache | Action::Restore => {
            let ids = lock.offline(folder, compiler, action == Action::Restore)?;
            let root = tools::tools_folder().unwrap_or_default();
            let names = ids.join(", ");
            let mut message = if action == Action::Restore {
                format!("Available in {}. {names}", root.display())
            } else {
                format!("Saved in {}. {names}", root.join(".offline").display())
            };
            if ids.len() < lock.tools.len() {
                message.push_str(". Keep separate backups of tools installed outside Blinkwright.");
            }
            message
        }
        Action::Check => {
            project::lock::check(folder, &lock, compiler)?;
            format!("The saved versions are available. {summary}")
        }
        _ => unreachable!(),
    };
    Ok(Report {
        message,
        lock: Some(lock),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pausing_twice_says_so() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let run = |action| run(folder, action).map(|report| report.message);
        assert!(
            run(Action::Pause)
                .unwrap_err()
                .contains("no saved versions")
        );
        fs::write(folder.join(FILE), "").unwrap();
        assert!(run(Action::Resume).unwrap_err().contains("in use already"));
        run(Action::Pause).unwrap();
        assert!(!folder.join(FILE).exists());
        assert!(run(Action::Pause).unwrap_err().contains("paused already"));

        // Neither of two files may get lost.
        fs::write(folder.join(FILE), "other").unwrap();
        for action in [Action::Pause, Action::Resume] {
            assert!(run(action).unwrap_err().contains("two lock files"));
        }
        assert_eq!(fs::read(folder.join(FILE)).unwrap(), b"other");
    }
}
