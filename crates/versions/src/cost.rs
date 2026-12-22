//! What changes cost in flash and RAM.

use std::{collections::BTreeMap, path::Path};

use git::{Commit, Repository, Scope};
use project::size::Report;
use serde::Serialize;

use crate::{Build, Journal, journal};

/// Older builds say little about the present changes.
const MOST_COMMITS: usize = 100;
/// Each needs a question to Git.
const MOST_UNCOMMITTED: usize = 10;
const MOST_CHILDREN: usize = 5;

/// The difference to the build of an earlier commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Cost {
    pub commit: String,
    pub subject: String,
    pub flash: i64,
    pub ram: i64,
    /// By memory region, also those without a difference.
    pub regions: BTreeMap<String, i64>,
}

impl Cost {
    pub fn short(&self) -> &str {
        &self.commit[..self.commit.len().min(8)]
    }
}

/// Compares a program with the last commit before it that was built on this
/// computer. `None` if there is no such build. Builds nothing.
pub fn cost(folder: &Path, report: &Report) -> git::Result<Option<Cost>> {
    let journal = Journal::load(folder);
    if journal.builds.is_empty() {
        return Ok(None);
    }
    let Some(repository) = crate::repository(folder)? else {
        return Ok(None);
    };
    let commits = repository.log(&Scope::Branch("HEAD".into()), "", 0, MOST_COMMITS)?;
    let program = journal::name(folder, &report.program);
    let builds: Vec<&Build> = journal
        .builds
        .iter()
        .filter(|build| build.program == program)
        .collect();
    let first = match journal.of_program(&report.program) {
        // A commit is compared with the one before it.
        Some(own) => match place(&repository, own, &commits)? {
            Some(place) => place + 1,
            None => base(own, &commits).unwrap_or(0),
        },
        None => 0,
    };
    let mut found: Option<(usize, &Build)> = None;
    let mut uncommitted = 0;
    for build in builds {
        if !is_clean(build) {
            uncommitted += 1;
            if uncommitted > MOST_UNCOMMITTED {
                continue;
            }
        }
        let Some(place) = place(&repository, build, &commits)? else {
            continue;
        };
        if place >= first && found.is_none_or(|(best, _)| place < best) {
            found = Some((place, build));
        }
    }
    let Some((place, old)) = found else {
        return Ok(None);
    };
    let difference = |new: u64, old: u64| new as i64 - old as i64;
    let regions = report.regions.iter().filter_map(|region| {
        let (name, used) = old.regions.iter().find(|(name, _)| *name == region.name)?;
        Some((name.clone(), difference(region.used, *used)))
    });
    Ok(Some(Cost {
        commit: commits[place].id.clone(),
        subject: commits[place].subject.clone(),
        flash: difference(report.flash, old.flash),
        ram: difference(report.ram, old.ram),
        regions: regions.collect(),
    }))
}

fn is_clean(build: &Build) -> bool {
    build.sources.complete && build.sources.changed.is_empty()
}

fn base(build: &Build, commits: &[Commit]) -> Option<usize> {
    let commit = build.sources.commit.as_ref()?;
    commits.iter().position(|other| other.id == *commit)
}

/// Which of these commits has the sources of a build. People often build
/// first, and commit then.
pub(crate) fn place(
    repository: &Repository,
    build: &Build,
    commits: &[Commit],
) -> git::Result<Option<usize>> {
    let Some(base) = base(build, commits) else {
        return Ok(None);
    };
    if is_clean(build) {
        return Ok(Some(base));
    }
    for place in (0..base).rev().take(MOST_CHILDREN) {
        if repository.is_commit(&build.sources, &commits[place].id)? {
            return Ok(Some(place));
        }
    }
    Ok(None)
}
