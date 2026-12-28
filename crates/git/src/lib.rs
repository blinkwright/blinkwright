//! Version control with the `git` program of the user.
//!
//! Reading a repository starts none of the programs that it names. Writing
//! may start them, after the user has approved them on this computer. The
//! reasons are in `docs/git.md`.

pub mod ask;
pub mod graph;
mod history;
pub mod lines;
mod run;
mod sources;
mod status;
mod submodules;
mod trust;
mod watch;
mod write;

use std::{
    ffi::OsStr,
    fmt, io,
    path::{Path, PathBuf},
};

pub use history::{Branch, Commit, File, Origin, Scope, Stash};
pub use run::{Cancel, Output};
pub use sources::Sources;
pub use status::{Change, Content, Head, Kind, Operation, Side, Snapshot, Versions};
pub use submodules::{Problem, Submodule};
pub use trust::Programs;
pub use write::{Done, Pull, Push, clone, init};

/// What went wrong, in a form that the user interface can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Git is not installed.
    Missing,
    /// The repository names programs that the user has not approved yet.
    Untrusted(Programs),
    /// Another program is writing, or one has crashed while writing.
    Locked(PathBuf),
    /// The file is not the same as on the screen any more.
    Outdated,
    Cancelled,
    TimedOut,
    /// Git refused. The text is what it said.
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Missing => f.write_str(install_hint()),
            Self::Untrusted(_) => f.write_str("Approve the programs of this repository first."),
            Self::Locked(path) => write!(
                f,
                "Another program is using this repository. Try again. If no Git command is \
                 running, delete {}.",
                path.display()
            ),
            Self::Outdated => f.write_str("The file has changed meanwhile. Look at it again."),
            Self::Cancelled => f.write_str("Cancelled."),
            Self::TimedOut => f.write_str("Git did not finish in time. Try it in a terminal."),
            Self::Failed(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn install_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "Git is not installed. Run `xcode-select --install` in a terminal."
    } else if cfg!(windows) {
        "Git is not installed. Get it from git-scm.com."
    } else {
        "Git is not installed. Install the package `git` of your system."
    }
}

/// An open repository. Clones share the way to cancel what runs.
#[derive(Clone, Debug)]
pub struct Repository {
    pub(crate) program: PathBuf,
    /// The folder with the files.
    root: PathBuf,
    /// Belongs to this folder only, also in a linked worktree.
    git_dir: PathBuf,
    common_dir: PathBuf,
    /// The fingerprint of the programs that the user has approved.
    approved: Option<String>,
    cancel: Cancel,
    asker: Option<ask::Asker>,
}

impl Repository {
    /// The repository that `folder` belongs to, or `None`.
    pub fn find(folder: &Path) -> Result<Option<Self>> {
        // Without Git, only folders with a repository need the message.
        if !folder.ancestors().any(|f| f.join(".git").exists()) {
            return Ok(None);
        }
        let program = program().ok_or(Error::Missing)?;
        let mut repository = Self {
            program,
            root: folder.to_owned(),
            git_dir: PathBuf::new(),
            common_dir: PathBuf::new(),
            approved: None,
            cancel: Cancel::default(),
            asker: None,
        };
        let ask = |name: &str| -> Result<PathBuf> {
            let output = repository.read(["rev-parse", "--path-format=absolute", name])?;
            Ok(run::path(
                output.stdout.strip_suffix(b"\n").unwrap_or(&output.stdout),
            ))
        };
        let root = ask("--show-toplevel")?;
        let git_dir = ask("--git-dir")?;
        let common_dir = ask("--git-common-dir")?;
        (repository.root, repository.git_dir, repository.common_dir) = (root, git_dir, common_dir);
        Ok(Some(repository))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Stops what runs now.
    pub fn cancel(&self) {
        self.cancel.now();
    }

    /// Allows exactly these programs. Other ones need another approval.
    pub fn approve(&mut self, fingerprint: Option<String>) {
        self.approved = fingerprint;
    }

    /// Where questions about passwords go. Without it they are answered with no.
    pub fn ask(&mut self, asker: ask::Asker) {
        self.asker = Some(asker);
    }

    /// Runs a command that only reads, and starts no program of the repository.
    pub(crate) fn read<A: AsRef<OsStr>>(
        &self,
        arguments: impl IntoIterator<Item = A>,
    ) -> Result<Output> {
        let output = self.try_read(arguments, None)?;
        output.checked()
    }

    pub(crate) fn try_read<A: AsRef<OsStr>>(
        &self,
        arguments: impl IntoIterator<Item = A>,
        input: Option<Vec<u8>>,
    ) -> Result<Output> {
        let mut command = run::command(&self.program, &self.root);
        run::only_read(&mut command);
        command.args(arguments);
        // Reading must not be cancelled by the button that stops a pull.
        run::run(command, input, run::READ_TIME, &Cancel::default())
    }

    /// Runs a command that may start hooks and other programs of the user.
    pub(crate) fn act<A: AsRef<OsStr>>(
        &self,
        arguments: impl IntoIterator<Item = A>,
        input: Option<Vec<u8>>,
    ) -> Result<Output> {
        let programs = self.programs()?;
        if !programs.is_empty() && self.approved.as_ref() != Some(&programs.fingerprint) {
            return Err(Error::Untrusted(programs));
        }
        let mut command = run::command(&self.program, &self.root);
        let listening = match &self.asker {
            Some(asker) => Some(asker.listen(&mut command)?),
            None => None,
        };
        if listening.is_none() && !self.has_ssh_command()? {
            // Without a terminal, a question of ssh would wait forever.
            command.env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes");
        }
        command.args(arguments);
        let output = run::run(command, input, run::WRITE_TIME, &self.cancel)?;
        if !output.success() {
            if listening.is_some_and(|listening| listening.refused()) {
                return Err(Error::Cancelled);
            }
            // Git has no exit code for this, but the file itself is a proof.
            for lock in [
                self.git_dir.join("index.lock"),
                self.git_dir.join("HEAD.lock"),
            ] {
                if lock.exists() {
                    return Err(Error::Locked(lock));
                }
            }
        }
        Ok(output)
    }
}

/// The `git` program, or `None` if it is not installed.
pub fn program() -> Option<PathBuf> {
    let name = format!("git{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = std::env::split_paths(&path)
        .chain(more_folders())
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(&name))
        .find(|path| path.is_file())?;
    // On a new Mac this file only opens a window that offers the real one.
    if cfg!(target_os = "macos") && found == Path::new("/usr/bin/git") {
        let mut command = std::process::Command::new("/usr/bin/xcode-select");
        let output = command.arg("-p").output().ok()?;
        return output.status.success().then_some(found);
    }
    Some(found)
}

/// A program started from the desktop gets a shorter search path than a shell.
pub(crate) fn more_folders() -> Vec<PathBuf> {
    if cfg!(windows) {
        let folders = ["ProgramFiles", "LocalAppData"].map(std::env::var_os);
        let folders = folders.into_iter().flatten().map(PathBuf::from);
        folders
            .flat_map(|f| [f.join("Git/cmd"), f.join("Programs/Git/cmd")])
            .collect()
    } else {
        ["/opt/homebrew/bin", "/usr/local/bin"]
            .map(PathBuf::from)
            .into()
    }
}
