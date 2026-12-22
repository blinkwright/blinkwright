//! What was open when a project was used last: its files and breakpoints. It
//! belongs to the user, so it is kept beside the settings and not in the
//! project.

use std::path::{Path, PathBuf};

use api::{LineBreakpoint, Watchpoint};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Desk {
    pub folder: PathBuf,
    /// The file in front.
    pub active: Option<PathBuf>,
    /// The file beside it, if the editor is divided.
    pub beside: Option<PathBuf>,
    /// The file in front is the right one of both.
    pub right: bool,
    pub files: Vec<OpenFile>,
    pub breakpoints: Vec<SavedBreakpoint>,
    pub variables: Vec<SavedVariable>,
}

/// Paths are relative to the project, where possible.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenFile {
    pub path: PathBuf,
    /// Position of the cursor, counting from 0.
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedBreakpoint {
    pub file: PathBuf,
    pub enabled: bool,
    #[serde(flatten)]
    pub at: LineBreakpoint,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedVariable {
    pub enabled: bool,
    #[serde(flatten)]
    pub watchpoint: Watchpoint,
}

/// Stays the same in all versions of Rust, unlike its own hashes.
pub fn fingerprint(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

impl Desk {
    /// The file for a project, beside the history.
    fn file(history: &Path, folder: &Path) -> PathBuf {
        let hash = fingerprint(&folder.to_string_lossy());
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        let name = format!("{name}-{hash:016x}.toml");
        history.with_file_name("projects").join(name)
    }

    pub fn recovery(history: &Path, folder: &Path) -> PathBuf {
        Self::file(history, folder).with_extension("recovery")
    }

    pub fn load(history: &Path, folder: &Path) -> Option<Self> {
        let desk: Self = settings::read(&Self::file(history, folder))?;
        (desk.folder == folder).then_some(desk)
    }

    /// Losing it does no harm.
    pub fn save(&self, history: &Path) {
        settings::write(&Self::file(history, &self.folder), self).ok();
    }

    pub fn shorten(&self, path: &Path) -> PathBuf {
        path.strip_prefix(&self.folder).unwrap_or(path).to_owned()
    }

    /// The file itself, if it is still there.
    pub fn find(&self, path: &Path) -> Option<PathBuf> {
        Some(self.folder.join(path)).filter(|path| path.is_file())
    }
}
