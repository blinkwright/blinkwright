//! Commits, branches and stashes.

use std::path::{Path, PathBuf};

use crate::{Error, Kind, Repository, Result, run};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    /// Seconds since 1970.
    pub time: i64,
    /// Full names, such as `refs/heads/main`.
    pub refs: Vec<String>,
    /// This commit is checked out.
    pub head: bool,
    pub subject: String,
}

impl Commit {
    pub fn short(&self) -> &str {
        self.id.get(..8).unwrap_or(&self.id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    /// A full name, such as `refs/heads/main`.
    Branch(String),
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    /// Such as `refs/heads/main`.
    pub full: String,
    /// Such as `main` or `origin/main`.
    pub name: String,
    pub commit: String,
    pub current: bool,
    pub upstream: Option<String>,
    pub time: i64,
    pub subject: String,
}

impl Branch {
    pub fn is_remote(&self) -> bool {
        self.full.starts_with("refs/remotes/")
    }

    pub fn is_tag(&self) -> bool {
        self.full.starts_with("refs/tags/")
    }

    /// `main` of `origin/main`. Names of servers have no `/` by habit only,
    /// so the known ones decide.
    pub fn without_remote<'a>(&'a self, remotes: &[String]) -> &'a str {
        let known = remotes
            .iter()
            .filter_map(|r| self.name.strip_prefix(r.as_str())?.strip_prefix('/'));
        known.min_by_key(|rest| rest.len()).unwrap_or(&self.name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stash {
    /// Stays the same when another stash is added.
    pub commit: String,
    pub time: i64,
    pub subject: String,
}

/// A file that a commit has changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: PathBuf,
    pub from: Option<PathBuf>,
    pub kind: Kind,
}

/// Who wrote a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    /// `None` if the line is in no commit yet.
    pub commit: Option<String>,
    pub author: String,
    pub time: i64,
    pub subject: String,
}

const FORMAT: &str = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%D%x1f%s";

impl Repository {
    /// The newest commits first, without the first `skip` ones. `search` looks
    /// in the messages.
    pub fn log(
        &self,
        scope: &Scope,
        search: &str,
        skip: usize,
        count: usize,
    ) -> Result<Vec<Commit>> {
        let mut arguments: Vec<std::ffi::OsString> = [
            "log",
            "-z",
            // Would start the program for signatures.
            "--no-show-signature",
            "--decorate=full",
            "--date-order",
            FORMAT,
        ]
        .map(Into::into)
        .into();
        arguments.push(format!("--skip={skip}").into());
        arguments.push(format!("--max-count={count}").into());
        if !search.is_empty() {
            arguments.push("--fixed-strings".into());
            arguments.push("--regexp-ignore-case".into());
            arguments.push(format!("--grep={search}").into());
        }
        match scope {
            Scope::All => {
                arguments
                    .extend(["--branches", "--remotes", "--tags", "HEAD", "--"].map(Into::into));
            }
            Scope::Branch(name) => arguments.extend([name.into(), "--".into()]),
            Scope::File(path) => {
                arguments.extend([
                    "--follow".into(),
                    "HEAD".into(),
                    "--".into(),
                    run::joined("", path),
                ]);
            }
        }
        // `HEAD` has no meaning before the first commit.
        if !self.has_commit()? {
            return Ok(Vec::new());
        }
        let output = self.read(arguments)?;
        let text = String::from_utf8_lossy(&output.stdout);
        Ok(text.split('\0').filter_map(commit).collect())
    }

    pub(crate) fn has_commit(&self) -> Result<bool> {
        let output = self.try_read(["rev-parse", "--verify", "--quiet", "HEAD"], None)?;
        Ok(output.success())
    }

    /// The complete message of a commit.
    pub fn message(&self, commit: &str) -> Result<String> {
        let output = self.read([
            "log",
            "-1",
            "--no-show-signature",
            "--format=%B",
            commit,
            "--",
        ])?;
        Ok(output.text())
    }

    /// What a commit changed, compared with its first parent.
    pub fn files(&self, commit: &Commit) -> Result<Vec<File>> {
        let mut arguments = vec![
            "diff-tree",
            "-r",
            "-M",
            "-z",
            "--name-status",
            "--no-commit-id",
        ];
        match commit.parents.first() {
            Some(parent) => arguments.extend([parent, commit.id.as_str()]),
            None => arguments.extend(["--root", &commit.id]),
        }
        let output = self.read(arguments)?;
        let mut parts = output
            .stdout
            .split(|byte| *byte == 0)
            .filter(|part| !part.is_empty());
        let mut files = Vec::new();
        while let (Some(state), Some(name)) = (parts.next(), parts.next()) {
            let Some(kind) = Kind::from_letter(state[0]) else {
                continue;
            };
            // Renamed and copied files come with both names.
            let second = if matches!(state[0], b'R' | b'C') {
                parts.next()
            } else {
                None
            };
            files.push(File {
                path: run::path(second.unwrap_or(name)),
                from: second.map(|_| run::path(name)),
                kind,
            });
        }
        Ok(files)
    }

    /// Branches here, those of servers, and tags. The latest first.
    pub fn branches(&self) -> Result<Vec<Branch>> {
        let output = self.read([
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname)%1f%(refname:lstrip=2)%1f%(objectname)%1f%(*objectname)%1f%(HEAD)\
             %1f%(upstream:lstrip=2)%1f%(creatordate:unix)%1f%(symref)%1f%(contents:subject)%00",
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ])?;
        let text = String::from_utf8_lossy(&output.stdout);
        let branches = text.split('\0').filter_map(|line| {
            let mut fields = line.trim_start_matches('\n').splitn(9, '\x1f');
            let mut next = || fields.next().map(str::to_owned);
            let (full, name, object, target) = (next()?, next()?, next()?, next()?);
            let (head, upstream, time, link, subject) =
                (next()?, next()?, next()?, next()?, next()?);
            // `origin/HEAD` only repeats another one.
            link.is_empty().then(|| Branch {
                full,
                name,
                // A tag with a message points to the commit indirectly.
                commit: if target.is_empty() { object } else { target },
                current: head == "*",
                upstream: Some(upstream).filter(|name| !name.is_empty()),
                time: time.parse().unwrap_or(0),
                subject,
            })
        });
        Ok(branches.collect())
    }

    pub fn stashes(&self) -> Result<Vec<Stash>> {
        let exists = ["rev-parse", "--verify", "--quiet", "refs/stash"];
        if !self.try_read(exists, None)?.success() {
            return Ok(Vec::new());
        }
        let output = self.read([
            "log",
            "--walk-reflogs",
            "-z",
            "--no-show-signature",
            "--format=%H%x1f%at%x1f%gs",
            "refs/stash",
            "--",
        ])?;
        let text = String::from_utf8_lossy(&output.stdout);
        let stashes = text.split('\0').filter_map(|line| {
            let mut fields = line.splitn(3, '\x1f');
            Some(Stash {
                commit: fields.next()?.to_owned(),
                time: fields.next()?.parse().ok()?,
                subject: fields.next()?.to_owned(),
            })
        });
        Ok(stashes.collect())
    }

    /// Commits of `branch` that no other branch, server or tag has.
    pub fn only_in(&self, branch: &str) -> Result<usize> {
        let full = format!("refs/heads/{branch}");
        let others = self
            .branches()?
            .into_iter()
            .filter(|other| other.full != full);
        let mut arguments = vec![
            "rev-list".to_owned(),
            "--count".into(),
            full.clone(),
            "--not".into(),
        ];
        arguments.extend(others.map(|other| other.commit));
        self.count(arguments)
    }

    fn count(&self, arguments: Vec<String>) -> Result<usize> {
        let text = self.read(arguments)?.text();
        text.parse()
            .map_err(|_| Error::Failed(format!("Git answered {text:?}.")))
    }

    /// The commit that each line of the last commit of a file comes from.
    pub fn origins(&self, path: &Path) -> Result<Vec<String>> {
        let mut all: Vec<std::ffi::OsString> = Vec::new();
        all.extend(self.without_filters()?.into_iter().map(Into::into));
        all.extend(["blame", "--no-textconv", "--porcelain", "HEAD", "--"].map(Into::into));
        all.push(run::joined("", path));
        let output = self.read(all)?;
        let text = String::from_utf8_lossy(&output.stdout);
        let mut commits = Vec::new();
        let mut is_header = true;
        // The commit comes first, then details, then the line after a tab.
        for line in text.split('\n') {
            if is_header {
                commits.extend(line.split_once(' ').map(|(commit, _)| commit.to_owned()));
            }
            is_header = line.starts_with('\t');
        }
        Ok(commits)
    }

    /// All commits that changed one of these files.
    pub fn commits_of(&self, paths: &[PathBuf]) -> Result<Vec<String>> {
        let fixed = [
            "log",
            "--no-show-signature",
            "--format=%H",
            "--full-history",
        ];
        let mut all: Vec<std::ffi::OsString> = fixed.map(Into::into).into();
        all.extend(["HEAD", "--"].map(Into::into));
        all.extend(paths.iter().map(|path| run::joined("", path)));
        let output = self.read(all)?;
        Ok(output.text().lines().map(str::to_owned).collect())
    }

    /// Who wrote a line, counted from 0, of the text in the editor.
    pub fn origin(&self, path: &Path, text: &str, line: usize) -> Result<Origin> {
        let line = format!("{0},{0}", line + 1);
        let arguments: [std::ffi::OsString; 9] = [
            "blame".into(),
            "--no-textconv".into(),
            "--porcelain".into(),
            "--contents".into(),
            "-".into(),
            "-L".into(),
            line.into(),
            "--".into(),
            run::joined("", path),
        ];
        let input = text.as_bytes().to_vec();
        let mut all: Vec<std::ffi::OsString> = Vec::new();
        all.extend(self.without_filters()?.into_iter().map(Into::into));
        all.extend(arguments);
        let output = self.try_read(all, Some(input))?.checked()?.text();
        let field = |name: &str| {
            let mut lines = output.lines().skip(1);
            lines
                .find_map(|line| line.strip_prefix(name))
                .unwrap_or_default()
        };
        let id = output.split(' ').next().unwrap_or_default();
        Ok(Origin {
            commit: id.contains(|c| c != '0').then(|| id.to_owned()),
            author: field("author ").to_owned(),
            time: field("author-time ").parse().unwrap_or(0),
            subject: field("summary ").to_owned(),
        })
    }
}

fn commit(line: &str) -> Option<Commit> {
    let mut fields = line.splitn(7, '\x1f');
    let mut next = || fields.next();
    let id = next()?.trim_start().to_owned();
    let parents = next()?.split_whitespace().map(str::to_owned).collect();
    let (author, email) = (next()?.to_owned(), next()?.to_owned());
    let time = next()?.parse().ok()?;
    let names = next()?;
    let mut head = false;
    let mut refs = Vec::new();
    for name in names.split(", ").filter(|name| !name.is_empty()) {
        let name = name.strip_prefix("tag: ").unwrap_or(name);
        if name == "HEAD" {
            head = true;
        } else if let Some(name) = name.strip_prefix("HEAD -> ") {
            head = true;
            refs.push(name.to_owned());
        } else if !name.ends_with("/HEAD") {
            refs.push(name.to_owned());
        }
    }
    Some(Commit {
        id,
        parents,
        author,
        email,
        time,
        refs,
        head,
        subject: next()?.to_owned(),
    })
}
