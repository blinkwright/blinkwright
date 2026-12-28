//! What is checked out, and what has changed.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{Commit, Error, File, Repository, Result, Submodule, run};

const MAX_TEXT: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Added,
    Modified,
    Deleted,
    Renamed,
    /// Git does not know the file yet.
    New,
    Conflict,
}

impl Kind {
    /// The letter that Git uses.
    pub fn letter(self) -> &'static str {
        match self {
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::New => "?",
            Self::Conflict => "!",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Modified => "Modified",
            Self::Deleted => "Deleted",
            Self::Renamed => "Renamed",
            Self::New => "New file, not under version control",
            Self::Conflict => "Conflict",
        }
    }

    pub(crate) fn from_letter(letter: u8) -> Option<Self> {
        Some(match letter {
            b'A' | b'C' => Self::Added,
            b'M' | b'T' => Self::Modified,
            b'D' => Self::Deleted,
            b'R' => Self::Renamed,
            _ => return None,
        })
    }
}

/// A changed file. Paths start at the root of the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: PathBuf,
    /// The old name of a renamed file.
    pub from: Option<PathBuf>,
    /// What the next commit will contain.
    pub staged: Option<Kind>,
    /// What it will not contain yet.
    pub unstaged: Option<Kind>,
    pub conflict: bool,
    pub submodule: bool,
}

impl Change {
    pub fn kind(&self) -> Kind {
        if self.conflict {
            return Kind::Conflict;
        }
        match (self.staged, self.unstaged) {
            (_, Some(Kind::Deleted)) => Kind::Deleted,
            (Some(kind), _) | (None, Some(kind)) => kind,
            (None, None) => Kind::Modified,
        }
    }

    pub fn is_new(&self) -> bool {
        self.unstaged == Some(Kind::New)
    }

    /// Every name that the change touches.
    pub fn paths(&self) -> impl Iterator<Item = PathBuf> {
        [Some(self.path.clone()), self.from.clone()]
            .into_iter()
            .flatten()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Head {
    /// `None` while an old commit is checked out.
    pub branch: Option<String>,
    /// `None` before the first commit.
    pub commit: Option<String>,
    /// Such as `origin/main`.
    pub upstream: Option<String>,
    /// Commits that only we have, and that only the server has. `None` when
    /// the server has no such branch.
    pub distance: Option<(usize, usize)>,
}

/// Something that Git has begun and not finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl Operation {
    pub fn name(self) -> &'static str {
        match self {
            Self::Merge => "Merge",
            Self::Rebase => "Rebase",
            Self::CherryPick => "Cherry-pick",
            Self::Revert => "Revert",
        }
    }

    pub(crate) fn command(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Rebase => "rebase",
            Self::CherryPick => "cherry-pick",
            Self::Revert => "revert",
        }
    }
}

/// The state of a repository at one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub head: Head,
    pub changes: Vec<Change>,
    /// Files and whole folders.
    pub ignored: Vec<PathBuf>,
    pub operation: Option<Operation>,
    pub remotes: Vec<String>,
    /// Name and e-mail for commits.
    pub author: Option<(String, String)>,
    /// The message that Git has prepared for a merge.
    pub message: Option<String>,
    /// Only those that are not as the project expects them.
    pub submodules: Vec<Submodule>,
}

impl Snapshot {
    pub fn conflicts(&self) -> usize {
        self.changes.iter().filter(|change| change.conflict).count()
    }
}

/// Which version of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Side {
    /// In a commit, such as `HEAD`.
    Commit(String),
    /// What the next commit will contain.
    Index,
    /// The three versions of a conflict.
    Base,
    Ours,
    Theirs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Missing,
    Text(String),
    Binary,
    TooLarge,
    /// Stored in another form, such as with Git LFS.
    Filtered,
}

impl Content {
    fn of(bytes: Vec<u8>) -> Self {
        if bytes.len() as u64 > MAX_TEXT {
            return Self::TooLarge;
        }
        if bytes.contains(&0) {
            return Self::Binary;
        }
        String::from_utf8(bytes).map_or(Self::Binary, Self::Text)
    }

    /// With the line ends that Git would store. Those of `stored` stay.
    fn like(self, stored: &Self, converts: bool) -> Self {
        let stored_crlf = matches!(stored, Self::Text(text) if text.contains("\r\n"));
        match self {
            Self::Text(text) if converts && !stored_crlf && text.contains("\r\n") => {
                Self::Text(text.replace("\r\n", "\n"))
            }
            content => content,
        }
    }
}

/// One file in the last commit, in the next one, and now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Versions {
    pub committed: Content,
    pub index: Content,
    pub now: Content,
}

impl Repository {
    pub fn snapshot(&self) -> Result<Snapshot> {
        let mut arguments = Vec::new();
        let approved = self.approved.is_some()
            && self.approved.as_ref() == Some(&self.programs()?.fingerprint);
        if !approved {
            arguments = self.without_filters()?;
        }
        let status = [
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=all",
            "--ignored=matching",
            // The filters of a submodule would still start.
            "--ignore-submodules=dirty",
        ];
        arguments.extend(status.map(str::to_owned));
        let output = self.read(arguments)?;
        let mut snapshot = parse(&output.stdout);
        snapshot.operation = self.operation();
        snapshot.submodules = self.submodules()?;
        let settings = self.settings()?;
        let last = |key: &str| {
            let found = settings.iter().rfind(|s| s.key == key);
            found
                .map(|s| s.value.clone())
                .filter(|value| !value.is_empty())
        };
        snapshot.author = last("user.name").zip(last("user.email"));
        for setting in &settings {
            let name = setting.key.strip_prefix("remote.");
            if let Some(name) = name.and_then(|name| name.strip_suffix(".url"))
                && !snapshot.remotes.iter().any(|known| known == name)
            {
                snapshot.remotes.push(name.to_owned());
            }
        }
        if snapshot.operation.is_some() {
            let text = fs::read_to_string(self.git_dir.join("MERGE_MSG")).unwrap_or_default();
            let lines = text.lines().filter(|line| !line.starts_with('#'));
            let text = lines.collect::<Vec<_>>().join("\n").trim().to_owned();
            snapshot.message = Some(text).filter(|text| !text.is_empty());
        }
        Ok(snapshot)
    }

    pub(crate) fn operation(&self) -> Option<Operation> {
        let has = |name: &str| self.git_dir.join(name).exists();
        if has("rebase-merge") || has("rebase-apply") {
            Some(Operation::Rebase)
        } else if has("MERGE_HEAD") {
            Some(Operation::Merge)
        } else if has("CHERRY_PICK_HEAD") {
            Some(Operation::CherryPick)
        } else if has("REVERT_HEAD") {
            Some(Operation::Revert)
        } else {
            None
        }
    }

    /// The stored text of a file, exactly as Git has it.
    pub fn content(&self, side: &Side, path: &Path) -> Result<Content> {
        let prefix = match side {
            Side::Commit(commit) => format!("{commit}:"),
            Side::Index => ":0:".into(),
            Side::Base => ":1:".into(),
            Side::Ours => ":2:".into(),
            Side::Theirs => ":3:".into(),
        };
        let name = run::joined(&prefix, path);
        let output = self.try_read(
            ["cat-file".as_ref(), "blob".as_ref(), name.as_os_str()],
            None,
        )?;
        if !output.success() {
            // Also a submodule, which is a commit and not a file.
            return Ok(Content::Missing);
        }
        Ok(Content::of(output.stdout))
    }

    /// The file on the disk, or `text` from an editor, as Git would store it.
    /// `stored` is the version to compare with.
    pub fn working(&self, path: &Path, text: Option<String>, stored: &Content) -> Result<Content> {
        let (now, converts) = self.now(path, text)?;
        Ok(now.like(stored, converts))
    }

    /// All versions of a file. `from` is its name in the last commit, and
    /// `text` what an editor has.
    pub fn versions(&self, path: &Path, from: &Path, text: Option<String>) -> Result<Versions> {
        let head = Side::Commit("HEAD".into());
        let ((committed, index), now) = run::both(
            || {
                run::both(
                    || self.content(&head, from),
                    || self.content(&Side::Index, path),
                )
            },
            || self.now(path, text),
        );
        let (committed, (now, converts)) = (committed?, now?);
        Ok(Versions {
            now: now.like(&committed, converts),
            index: index?,
            committed,
        })
    }

    /// A file before a commit and in it.
    pub fn versions_in(&self, commit: &Commit, file: &File) -> Result<(Content, Content)> {
        let before = || match commit.parents.first() {
            Some(parent) => {
                let from = file.from.as_ref().unwrap_or(&file.path);
                self.content(&Side::Commit(parent.clone()), from)
            }
            None => Ok(Content::Missing),
        };
        let side = Side::Commit(commit.id.clone());
        let (before, after) = run::both(before, || self.content(&side, &file.path));
        Ok((before?, after?))
    }

    /// The present file, and whether Git stores its lines with LF only.
    fn now(&self, path: &Path, text: Option<String>) -> Result<(Content, bool)> {
        let content = match text {
            Some(text) => Content::Text(text),
            None => on_disk(&self.root.join(path))?,
        };
        if !matches!(content, Content::Text(_)) {
            return Ok((content, false));
        }
        let rules = self.attributes(path)?;
        if rules.filtered {
            return Ok((Content::Filtered, false));
        }
        Ok((content, rules.converts))
    }

    fn attributes(&self, path: &Path) -> Result<Rules> {
        let names = ["filter", "text", "eol", "working-tree-encoding"];
        let mut arguments = vec!["check-attr".into(), "-z".into()];
        arguments.extend(names.map(std::ffi::OsString::from));
        arguments.push("--".into());
        arguments.push(run::joined("", path));
        // Most files have no rule, and then the settings decide.
        let (output, settings) = run::both(|| self.read(arguments), || self.settings());
        let output = output?;
        let parts: Vec<_> = output.stdout.split(|byte| *byte == 0).collect();
        let value = |name: &str| {
            let found = parts
                .chunks(3)
                .find(|c| c.len() == 3 && c[1] == name.as_bytes());
            let value = found.map(|chunk| String::from_utf8_lossy(chunk[2]).into_owned());
            value.filter(|value| value != "unspecified")
        };
        let set = |name: &str| value(name).filter(|value| value != "unset");
        let converts = match value("text").as_deref() {
            Some("unset") => false,
            Some(_) => true,
            None if value("eol").is_some() => true,
            None => {
                let settings = settings?;
                let found = settings.iter().rfind(|s| s.key == "core.autocrlf");
                found.is_some_and(|s| !matches!(s.value.as_str(), "false" | "no" | "off" | "0"))
            }
        };
        Ok(Rules {
            filtered: set("filter").is_some() || set("working-tree-encoding").is_some(),
            converts,
        })
    }
}

struct Rules {
    filtered: bool,
    /// Git stores the lines with LF only.
    converts: bool,
}

fn on_disk(path: &Path) -> Result<Content> {
    let data = match fs::symlink_metadata(path) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Content::Missing),
        Err(error) => return Err(error.into()),
    };
    if data.is_symlink() {
        // Git stores where a link points to, not what is there.
        return Ok(Content::of(run::bytes(&fs::read_link(path)?)));
    }
    if data.is_dir() {
        return Ok(Content::Missing);
    }
    if data.len() > MAX_TEXT {
        return Ok(Content::TooLarge);
    }
    fs::read(path).map(Content::of).map_err(Error::from)
}

fn parse(bytes: &[u8]) -> Snapshot {
    let mut snapshot = Snapshot::default();
    let mut records = bytes
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty());
    while let Some(record) = records.next() {
        // The name is the last field and can contain spaces.
        let fields = |count| {
            let mut fields = record.splitn(count, |byte| *byte == b' ');
            let state = fields.nth(1);
            let submodule = fields.next().is_some_and(|field| field.starts_with(b"S"));
            Some((state?, submodule, run::path(fields.last()?)))
        };
        match record[0] {
            b'#' => header(&String::from_utf8_lossy(record), &mut snapshot.head),
            b'1' => {
                if let Some((state, submodule, path)) = fields(9) {
                    snapshot.changes.push(change(state, submodule, path, None));
                }
            }
            b'2' => {
                let from = records.next().map(run::path);
                if let Some((state, submodule, path)) = fields(10) {
                    snapshot.changes.push(change(state, submodule, path, from));
                }
            }
            b'u' => {
                if let Some((_, submodule, path)) = fields(11) {
                    let mut change = change(b"..", submodule, path, None);
                    change.conflict = true;
                    snapshot.changes.push(change);
                }
            }
            b'?' => {
                let mut change = change(b"..", false, run::path(&record[2..]), None);
                change.unstaged = Some(Kind::New);
                snapshot.changes.push(change);
            }
            b'!' => {
                let name = record[2..].strip_suffix(b"/").unwrap_or(&record[2..]);
                snapshot.ignored.push(run::path(name));
            }
            _ => {}
        }
    }
    snapshot
}

fn change(state: &[u8], submodule: bool, path: PathBuf, from: Option<PathBuf>) -> Change {
    let kind = |index: usize| state.get(index).copied().and_then(Kind::from_letter);
    Change {
        path,
        from,
        staged: kind(0),
        unstaged: kind(1),
        conflict: false,
        submodule,
    }
}

fn header(line: &str, head: &mut Head) {
    let Some((name, value)) = line.trim_start_matches("# ").split_once(' ') else {
        return;
    };
    match name {
        "branch.oid" => head.commit = (value != "(initial)").then(|| value.to_owned()),
        "branch.head" => head.branch = (value != "(detached)").then(|| value.to_owned()),
        "branch.upstream" => head.upstream = Some(value.to_owned()),
        "branch.ab" => {
            let mut numbers = value.split(' ').filter_map(|n| n[1..].parse().ok());
            head.distance = numbers.next().zip(numbers.next());
        }
        _ => {}
    }
}
