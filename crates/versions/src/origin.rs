//! From which sources a program was built, in data and in words.

use std::path::Path;

use api::{ProgramOrigin, SourceCommit};
use git::Scope;

use crate::{Build, cost::place};

const MOST_COMMITS: usize = 200;
const MOST_NAMES: usize = 20;

/// Adds what the repository knows today. The commit can be gone.
pub fn origin(folder: &Path, build: &Build, is_current: bool) -> ProgramOrigin {
    let mut origin = ProgramOrigin {
        known: true,
        is_current,
        built: Some(build.time),
        program: build.program.clone(),
        certain: build.sources.complete,
        ..ProgramOrigin::default()
    };
    let mut commit = build.sources.commit.clone();
    let mut changed = build.sources.changed.keys();
    if let Ok(Some(repository)) = crate::repository(folder) {
        let head = repository.log(&Scope::Branch("HEAD".into()), "", 0, MOST_COMMITS);
        let commits = head.unwrap_or_default();
        if let Ok(Some(place)) = place(&repository, build, &commits) {
            // Its changes were committed after the build.
            commit = Some(commits[place].id.clone());
            changed = Default::default();
        }
        if let Some(id) = &commit
            && let Ok(Some(found)) = repository.find_commit(id)
        {
            origin.commit = Some(SourceCommit {
                id: found.id,
                subject: found.subject,
                author: found.author,
                time: found.time,
            });
        }
    }
    if origin.commit.is_none() {
        origin.commit = commit.map(|id| SourceCommit {
            id,
            ..SourceCommit::default()
        });
    }
    origin.number_changed = changed.len();
    origin.changed = changed.take(MOST_NAMES).cloned().collect();
    origin
}

/// What the chip has, and from which commit it is.
pub fn describe_chip(origin: &ProgramOrigin) -> String {
    if origin.is_empty {
        return "The chip has no program: its flash is empty.".into();
    }
    let text = match (origin.known, origin.is_current) {
        (true, true) => "The chip has the last build.",
        (true, false) => "The chip has another build of this project.",
        (false, true) => {
            "The chip has the last build. Its commit was not noted. Build again in a Git \
             repository to note it."
        }
        (false, false) => {
            "The chip has a program that this computer has not built, or no longer remembers."
        }
    };
    if origin.known {
        format!("{text} {}", describe(origin))
    } else {
        text.into()
    }
}

/// The commit of a known build.
pub fn describe(origin: &ProgramOrigin) -> String {
    let Some(commit) = &origin.commit else {
        return "Built before the first commit.".into();
    };
    let short = &commit.id[..commit.id.len().min(8)];
    let name = if commit.subject.is_empty() {
        format!("commit {short}, which is not in this repository any more")
    } else {
        format!("commit {short}, “{}”", commit.subject)
    };
    let changes = match origin.number_changed {
        0 if origin.certain => String::new(),
        0 => ", and sources that changed during the build".into(),
        1 => ", with changes in 1 file".into(),
        count => format!(", with changes in {count} files"),
    };
    format!("Built from {name}{changes}.")
}
