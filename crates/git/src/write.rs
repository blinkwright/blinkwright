//! Everything that changes a repository or talks to a server.

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

use crate::{
    Cancel, Content, Error, Operation, Repository, Result, Side, ask::Asker, program, run,
    trust::list,
};

/// How a merge or something like it has ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    Complete,
    /// The user has to choose between two versions first.
    Conflicts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pull {
    /// Only if nothing has to be combined.
    FastForward,
    Merge,
    Rebase,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Push {
    /// To the branch that this one follows.
    Upstream,
    /// Creates the branch on this server, and follows it from now on.
    New { remote: String, branch: String },
    /// Replaces the branch on the server, if it is still the one we know.
    Replace,
}

const FROM_INPUT: [&str; 2] = ["--pathspec-from-file=-", "--pathspec-file-nul"];

impl Repository {
    fn perform<A: AsRef<OsStr>>(&self, arguments: impl IntoIterator<Item = A>) -> Result<()> {
        self.act(arguments, None)?.checked().map(drop)
    }

    /// For commands that can stop in the middle.
    fn combine<A: AsRef<OsStr>>(&self, arguments: impl IntoIterator<Item = A>) -> Result<Done> {
        let output = self.act(arguments, None)?;
        if output.success() {
            return Ok(Done::Complete);
        }
        if self.operation().is_some() && self.has_conflicts()? {
            return Ok(Done::Conflicts);
        }
        Err(output.error())
    }

    fn has_conflicts(&self) -> Result<bool> {
        Ok(!self
            .read(["ls-files", "--unmerged", "-z"])?
            .stdout
            .is_empty())
    }

    fn with_paths(&self, command: &[&str], paths: &[PathBuf]) -> Result<()> {
        // An empty list would mean every file.
        if paths.is_empty() {
            return Ok(());
        }
        let all = [&["--literal-pathspecs"], command, &FROM_INPUT].concat();
        self.act(all, Some(list(paths)))?.checked().map(drop)
    }

    // Choosing what to commit

    /// Puts files as they are now into the next commit.
    pub fn stage(&self, paths: &[PathBuf]) -> Result<()> {
        self.with_paths(&["add", "--all"], paths)
    }

    pub fn unstage(&self, paths: &[PathBuf]) -> Result<()> {
        self.with_paths(&["reset", "--quiet"], paths)
    }

    /// Puts another text of a file into the next commit, without touching the
    /// file itself. `shown` is the text that the user has seen there.
    pub fn stage_text(&self, path: &Path, shown: &str, text: &str) -> Result<()> {
        let name = run::joined("", path);
        let arguments: [&OsStr; 5] = [
            "ls-files".as_ref(),
            "--stage".as_ref(),
            "-z".as_ref(),
            "--".as_ref(),
            &name,
        ];
        let entry = self.read(arguments)?;
        let entry = String::from_utf8_lossy(&entry.stdout).into_owned();
        let mut fields = entry.split(['\t', ' ']);
        let (Some(mode), Some(old), Some("0")) = (fields.next(), fields.next(), fields.next())
        else {
            return Err(Error::Outdated);
        };
        if self.store(shown)? != old {
            return Err(Error::Outdated);
        }
        let new = self.store(text)?;
        let mut line = format!("{mode} {new}\t").into_bytes();
        line.extend(run::bytes(path));
        line.push(0);
        self.act(["update-index", "-z", "--index-info"], Some(line))?
            .checked()
            .map(drop)
    }

    fn store(&self, text: &str) -> Result<String> {
        let input = text.as_bytes().to_vec();
        let output = self.act(["hash-object", "-w", "--stdin"], Some(input))?;
        Ok(output.checked()?.text())
    }

    /// Brings files back as they are in the next commit. The caller keeps a copy.
    pub fn restore(&self, paths: &[PathBuf]) -> Result<()> {
        self.with_paths(&["restore", "--worktree"], paths)
    }

    /// Saves what is staged as a commit.
    pub fn commit(&self, message: &str, amend: bool) -> Result<()> {
        let mut arguments = vec!["commit", "--quiet", "--file=-"];
        if amend {
            arguments.push("--amend");
        }
        let input = message.as_bytes().to_vec();
        self.act(arguments, Some(input))?.checked().map(drop)
    }

    /// Name and e-mail for the commits in this repository.
    pub fn set_author(&self, name: &str, email: &str) -> Result<()> {
        self.perform(["config", "--local", "user.name", name])?;
        self.perform(["config", "--local", "user.email", email])
    }

    // Branches

    pub fn switch(&self, branch: &str) -> Result<()> {
        self.perform(["switch", "--no-guess", branch])
    }

    /// Creates a branch here that follows one of a server.
    pub fn follow(&self, name: &str, remote_branch: &str) -> Result<()> {
        self.perform(["switch", "--create", name, "--track", remote_branch])
    }

    /// Shows an old commit without a branch.
    pub fn visit(&self, commit: &str) -> Result<()> {
        self.perform(["switch", "--detach", commit])
    }

    pub fn create_branch(&self, name: &str, start: Option<&str>, switch: bool) -> Result<()> {
        self.check_name(name)?;
        let mut arguments = if switch {
            vec!["switch", "--no-track", "--create", name]
        } else {
            vec!["branch", "--no-track", name]
        };
        arguments.extend(start);
        self.perform(arguments)
    }

    /// A name that starts with `-` would be an option.
    fn check_name(&self, name: &str) -> Result<()> {
        let output = self.try_read(["check-ref-format", "--branch", name], None)?;
        if output.success() && !name.starts_with('-') {
            return Ok(());
        }
        Err(Error::Failed(format!(
            "“{name}” cannot be a branch. Use letters, digits, `-`, `_` and `/`."
        )))
    }

    pub fn rename_branch(&self, old: &str, new: &str) -> Result<()> {
        self.check_name(new)?;
        self.perform(["branch", "--move", old, new])
    }

    /// Also deletes commits that are nowhere else, so ask first.
    pub fn delete_branch(&self, name: &str) -> Result<()> {
        self.perform(["branch", "--delete", "--force", "--", name])
    }

    pub fn create_tag(&self, name: &str, commit: &str) -> Result<()> {
        self.check_name(name)?;
        self.perform(["tag", "--no-sign", name, commit])
    }

    // Combining

    pub fn merge(&self, branch: &str) -> Result<Done> {
        self.combine(["merge", "--no-edit", branch])
    }

    pub fn rebase(&self, branch: &str) -> Result<Done> {
        self.combine(["rebase", branch])
    }

    pub fn cherry_pick(&self, commit: &str) -> Result<Done> {
        self.combine(["cherry-pick", commit])
    }

    /// A new commit that takes back an old one.
    pub fn revert(&self, commit: &str) -> Result<Done> {
        self.combine(["revert", "--no-edit", commit])
    }

    /// Goes on after the conflicts are resolved.
    pub fn proceed(&self, operation: Operation, message: Option<&str>) -> Result<Done> {
        if operation == Operation::Merge {
            let message = message.map(str::to_owned);
            let text = message.or_else(|| self.snapshot().ok()?.message);
            return self
                .commit(&text.unwrap_or_else(|| "Merge".into()), false)
                .map(|()| Done::Complete);
        }
        self.combine([operation.command(), "--continue"])
    }

    /// Everything is again as before the operation.
    pub fn abort(&self, operation: Operation) -> Result<()> {
        self.perform([operation.command(), "--abort"])
    }

    /// Ends a conflict with one whole version, which can also be "deleted".
    /// In a rebase, "ours" is the new base.
    pub fn take(&self, path: &Path, ours: bool) -> Result<()> {
        let side = if ours { Side::Ours } else { Side::Theirs };
        let paths = [path.to_owned()];
        if self.content(&side, path)? == Content::Missing {
            return self.with_paths(&["rm", "--quiet", "--force"], &paths);
        }
        let side = if ours { "--ours" } else { "--theirs" };
        self.with_paths(&["checkout", "--quiet", side], &paths)?;
        self.stage(&paths)
    }

    // Unfinished work

    /// Puts all changes aside, new files too.
    pub fn stash(&self, name: &str) -> Result<()> {
        self.perform(["stash", "push", "--include-untracked", "--message", name])
    }

    /// Brings a stash back, and removes it when nothing is in conflict.
    pub fn unstash(&self, commit: &str) -> Result<Done> {
        let name = self.stash_name(commit)?;
        let output = self.act(["stash", "pop", &name], None)?;
        if output.success() {
            return Ok(Done::Complete);
        }
        if self.has_conflicts()? {
            return Ok(Done::Conflicts);
        }
        Err(output.error())
    }

    pub fn drop_stash(&self, commit: &str) -> Result<()> {
        let name = self.stash_name(commit)?;
        self.perform(["stash", "drop", &name])
    }

    /// The numbers of stashes move, so look for the commit each time.
    fn stash_name(&self, commit: &str) -> Result<String> {
        let stashes = self.stashes()?;
        let index = stashes.iter().position(|stash| stash.commit == commit);
        let index = index.ok_or(Error::Outdated)?;
        Ok(format!("stash@{{{index}}}"))
    }

    // Servers

    pub fn fetch(&self) -> Result<()> {
        self.perform(["fetch", "--all", "--quiet"])
    }

    pub fn pull(&self, how: Pull) -> Result<Done> {
        let how = match how {
            Pull::FastForward => ["--no-rebase", "--ff-only"],
            Pull::Merge => ["--no-rebase", "--ff"],
            Pull::Rebase => ["--rebase", "--no-autostash"],
        };
        self.combine(["pull", "--quiet", "--no-edit", how[0], how[1]])
    }

    pub fn push(&self, how: &Push) -> Result<()> {
        match how {
            Push::Upstream => {
                let (remote, target) = self.target()?;
                let refs = format!("HEAD:{target}");
                self.perform(["push", "--quiet", &remote, &refs])
            }
            Push::New { remote, branch } => {
                let refs = format!("refs/heads/{branch}:refs/heads/{branch}");
                self.perform(["push", "--quiet", "--set-upstream", "--", remote, &refs])
            }
            Push::Replace => {
                let (remote, target) = self.target()?;
                let refs = format!("HEAD:{target}");
                self.perform(["push", "--quiet", "--force-with-lease", &remote, &refs])
            }
        }
    }

    /// Where the current branch goes, whatever `push.default` says.
    fn target(&self) -> Result<(String, String)> {
        let output = self.read(["symbolic-ref", "--short", "HEAD"])?;
        let branch = output.text();
        let settings = self.settings()?;
        let value = |name: &str| {
            let key = format!("branch.{branch}.{name}");
            settings
                .iter()
                .rfind(|s| s.key == key)
                .map(|s| s.value.clone())
        };
        let missing = || Error::Failed(format!("“{branch}” has no branch on a server yet."));
        value("remote").zip(value("merge")).ok_or_else(missing)
    }

    pub fn add_remote(&self, name: &str, address: &str) -> Result<()> {
        self.perform(["remote", "add", "--", name, address])
    }

    /// Deletes a branch on the server.
    pub fn delete_remote_branch(&self, remote: &str, branch: &str) -> Result<()> {
        let name = format!("refs/heads/{branch}");
        self.perform(["push", "--quiet", "--delete", "--", remote, &name])
    }
}

/// Puts a folder under version control.
pub fn init(folder: &Path) -> Result<()> {
    let program = program().ok_or(Error::Missing)?;
    let mut command = run::command(&program, folder);
    command.args(["init", "--quiet"]);
    let output = run::run(command, None, run::READ_TIME, &Cancel::default())?;
    output.checked().map(drop)
}

/// Copies a repository with its submodules into a new folder.
pub fn clone(address: &str, folder: &Path, cancel: &Cancel, asker: Option<&Asker>) -> Result<()> {
    let program = program().ok_or(Error::Missing)?;
    let parent = folder.parent().filter(|parent| parent.is_dir());
    let parent = parent.ok_or_else(|| Error::Failed("Choose an existing folder.".into()))?;
    if folder.exists() {
        return Err(Error::Failed(format!(
            "{} already exists.",
            folder.display()
        )));
    }
    let mut command = run::command(&program, parent);
    let chosen = ["GIT_SSH_COMMAND", "GIT_SSH", "SSH_ASKPASS"];
    let listening = match asker {
        Some(asker) => Some(asker.listen(&mut command)?),
        None => None,
    };
    if listening.is_none() && !chosen.iter().any(|name| std::env::var_os(name).is_some()) {
        command.env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes");
    }
    command
        .args(["clone", "--quiet", "--recurse-submodules", "--", address])
        .arg(folder);
    let output = run::run(command, None, run::WRITE_TIME, cancel)?;
    if !output.success() && listening.is_some_and(|listening| listening.refused()) {
        return Err(Error::Cancelled);
    }
    output.checked().map(drop)
}
