//! What an assistant may do with version control. It never gets the content of
//! ignored files, and never pushes, pulls, discards or approves anything.

use std::path::{Path, PathBuf};

use git::{Repository, Scope};
use serde_json::{Value, json};

use crate::chip::Result;

const MOST_COMMITS: usize = 50;

fn open(folder: &Path) -> Result<Repository> {
    let repository = ::versions::repository(folder).map_err(|error| ::versions::explain(&error))?;
    repository.ok_or_else(|| "This project is in no Git repository.".into())
}

fn done<T>(result: git::Result<T>) -> Result<T> {
    result.map_err(|error| ::versions::explain(&error))
}

pub fn history(folder: &Path, path: Option<String>, limit: usize) -> Result<Value> {
    if !(1..=MOST_COMMITS).contains(&limit) {
        return Err(format!("Use a limit between 1 and {MOST_COMMITS}."));
    }
    let scope = match path {
        Some(path) => Scope::File(path.into()),
        None => Scope::Branch("HEAD".into()),
    };
    let commits = done(open(folder)?.log(&scope, "", 0, limit))?;
    let commits = commits.iter().map(|commit| {
        json!({"id": commit.id, "subject": commit.subject, "author": commit.author,
            "time": commit.time, "refs": commit.refs})
    });
    Ok(commits.collect())
}

pub fn stage(folder: &Path, paths: &[String]) -> Result<Value> {
    let repository = open(folder)?;
    let snapshot = done(repository.snapshot())?;
    let mut files: Vec<PathBuf> = Vec::new();
    for path in paths {
        let change = snapshot.changes.iter().find(|c| c.path == Path::new(path));
        let change = change.ok_or_else(|| {
            format!("{path} has no changes. Use the paths that git_changes lists.")
        })?;
        if change.conflict {
            return Err(format!("{path} has a conflict. The user has to solve it."));
        }
        files.extend(change.paths());
    }
    refuse_risks(&repository, &files, false)?;
    done(repository.stage(&files))?;
    Ok(json!({"staged": paths}))
}

pub fn commit(folder: &Path, message: &str) -> Result<Value> {
    if message.trim().is_empty() {
        return Err("Write a message that says what changes.".into());
    }
    let repository = open(folder)?;
    let snapshot = done(repository.snapshot())?;
    if let Some(operation) = snapshot.operation {
        let name = operation.name().to_lowercase();
        return Err(format!(
            "A {name} is not finished. The user has to finish it."
        ));
    }
    if snapshot.author.is_none() {
        return Err(
            "Git does not know the user. They can set name and e-mail in the Git panel.".into(),
        );
    }
    let staged = snapshot.changes.iter().filter(|c| c.staged.is_some());
    let files: Vec<_> = staged.map(|change| change.path.clone()).collect();
    if files.is_empty() {
        return Err("Nothing is staged. Choose the files with git_stage first.".into());
    }
    refuse_risks(&repository, &files, true)?;
    done(repository.commit(message, false))?;
    let commit = done(repository.log(&Scope::Branch("HEAD".into()), "", 0, 1))?;
    let id = commit.first().map(|commit| commit.id.clone());
    Ok(json!({"commit": id, "files": files}))
}

fn refuse_risks(repository: &Repository, files: &[PathBuf], staged: bool) -> Result<()> {
    let risks = ::versions::risks(repository, files, staged);
    if risks.is_empty() {
        return Ok(());
    }
    let risks: Vec<_> = risks.iter().map(ToString::to_string).collect();
    Err(format!(
        "{}. This would stay in the history forever, so only the user can commit it.",
        risks.join(", ")
    ))
}

pub fn create_branch(folder: &Path, name: &str, switch: bool) -> Result<Value> {
    done(open(folder)?.create_branch(name, None, switch))?;
    Ok(json!({"branch": name, "switched": switch}))
}
