//! What has changed since the last commit, for the command line and assistants.

use std::path::Path;

use git::{Change, Content, Kind, Repository, Side, lines};
use serde::Serialize;

use crate::{Cost, Lost, cost, generated};

/// Counting lines reads each file.
const MOST_COUNTED: usize = 200;

#[derive(Clone, Debug, Serialize)]
pub struct Changes {
    /// `None` if a commit is checked out without a branch.
    pub branch: Option<String>,
    pub commit: Option<String>,
    /// Commits that the server does not have, and that it has for us.
    pub ahead: Option<usize>,
    pub behind: Option<usize>,
    pub unfinished: Option<&'static str>,
    pub files: Vec<ChangedFile>,
    /// Submodules that are missing or at another commit than expected.
    pub submodules: Vec<Submodule>,
    /// Code of the user that CubeMX has removed.
    pub lost: Vec<Lost>,
    /// Of the program that was built last. `None` without a build to compare.
    pub cost: Option<Cost>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Submodule {
    pub path: String,
    /// `missing` or `moved`.
    pub problem: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct ChangedFile {
    /// Starts at the root of the repository.
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub kind: &'static str,
    #[serde(skip)]
    pub letter: &'static str,
    /// `all`, `part` or `none` is in the next commit.
    pub staged: &'static str,
    /// Lines. `None` if the file is not text.
    pub added: Option<usize>,
    pub removed: Option<usize>,
    /// By CubeMX. The code of the user in it is the same as before.
    pub generated: bool,
}

fn open(folder: &Path) -> Result<Repository, String> {
    let repository = crate::repository(folder).map_err(|error| crate::explain(&error))?;
    repository.ok_or_else(|| "This folder is in no Git repository.".into())
}

pub fn changes(folder: &Path) -> Result<Changes, String> {
    let repository = open(folder)?;
    let snapshot = repository.snapshot().map_err(|error| error.to_string())?;
    let files = snapshot.changes.iter().enumerate();
    let generated = generated(&repository, &snapshot, folder);
    let files = files.map(|(index, change)| ChangedFile {
        generated: generated.files.contains(&change.path),
        ..file(&repository, change, index < MOST_COUNTED)
    });
    let submodules = snapshot.submodules.iter().map(|submodule| Submodule {
        path: submodule.path.to_string_lossy().into_owned(),
        problem: match submodule.problem {
            git::Problem::Missing => "missing",
            git::Problem::Moved => "moved",
        },
    });
    let (ahead, behind) = snapshot.head.distance.unzip();
    Ok(Changes {
        files: files.collect(),
        submodules: submodules.collect(),
        lost: generated.lost,
        branch: snapshot.head.branch,
        commit: snapshot.head.commit,
        ahead,
        behind,
        unfinished: snapshot.operation.map(git::Operation::name),
        cost: project::size::for_project(folder)
            .ok()
            .and_then(|report| cost(folder, &report).ok()?),
    })
}

fn file(repository: &Repository, change: &Change, count: bool) -> ChangedFile {
    let texts = count.then(|| texts(repository, change).ok()).flatten();
    let counted = texts.and_then(|(old, new)| {
        let (old, new) = (text(&old)?, text(&new)?);
        let hunks = lines::changes(old, new);
        let added = hunks.iter().map(|hunk| hunk.new.len()).sum();
        let removed = hunks.iter().map(|hunk| hunk.old.len()).sum();
        Some((added, removed))
    });
    let (added, removed) = counted.unzip();
    ChangedFile {
        path: change.path.to_string_lossy().into_owned(),
        from: change
            .from
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned()),
        kind: name(change.kind()),
        letter: if change.is_new() {
            "N"
        } else {
            change.kind().letter()
        },
        staged: match (change.staged, change.unstaged) {
            (Some(_), None) => "all",
            (Some(_), Some(_)) => "part",
            _ => "none",
        },
        added,
        removed,
        generated: false,
    }
}

fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::Added => "added",
        Kind::Modified => "modified",
        Kind::Deleted => "deleted",
        Kind::Renamed => "renamed",
        Kind::New => "new",
        Kind::Conflict => "conflict",
    }
}

pub(crate) fn texts(repository: &Repository, change: &Change) -> git::Result<(Content, Content)> {
    let from = change.from.as_ref().unwrap_or(&change.path);
    let old = repository.content(&Side::Commit("HEAD".into()), from)?;
    let new = if change.kind() == Kind::Deleted {
        Content::Missing
    } else {
        repository.working(&change.path, None, &old)?
    };
    Ok((old, new))
}

pub(crate) fn text(content: &Content) -> Option<&str> {
    match content {
        Content::Text(text) => Some(text),
        Content::Missing => Some(""),
        _ => None,
    }
}

/// The changed lines of one file, in the usual format. Only for files that are
/// in the list of changes, so nothing that Git ignores gets out.
pub fn patch(folder: &Path, path: &str) -> Result<String, String> {
    let repository = open(folder)?;
    let snapshot = repository.snapshot().map_err(|error| error.to_string())?;
    let change = snapshot
        .changes
        .iter()
        .find(|change| change.path == Path::new(path));
    let change = change
        .ok_or_else(|| format!("{path} has no changes. Use a path from the list of changes."))?;
    let (old, new) = texts(&repository, change).map_err(|error| error.to_string())?;
    let (Some(before), Some(after)) = (text(&old), text(&new)) else {
        return Err(format!("{path} is not text, or too large to compare."));
    };
    let some = |content: &Content, text| (*content != Content::Missing).then_some(text);
    Ok(lines::patch(path, some(&old, before), some(&new, after)))
}
