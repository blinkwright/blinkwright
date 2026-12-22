//! Which sources a build has used, to find the commit of a program later.

use std::collections::BTreeMap;

use crate::{Repository, Result, Snapshot};

/// More changed files than anybody makes by hand.
const MOST_FILES: usize = 500;

/// The last commit and what was different from it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Sources {
    pub commit: Option<String>,
    /// Changed files that Git knows, with the name of their content. `None`
    /// for a deleted file.
    pub changed: BTreeMap<String, Option<String>>,
    /// Files that Git does not know yet.
    pub new: BTreeMap<String, Option<String>>,
    /// All differences are listed above.
    pub complete: bool,
}

impl Repository {
    pub fn sources(&self, snapshot: &Snapshot) -> Result<Sources> {
        let mut sources = Sources {
            commit: snapshot.head.commit.clone(),
            complete: snapshot.changes.len() <= MOST_FILES,
            ..Sources::default()
        };
        let mut names = Vec::new();
        for change in snapshot.changes.iter().take(MOST_FILES) {
            for path in change.paths() {
                let Some(name) = path.to_str().map(|name| name.replace('\\', "/")) else {
                    sources.complete = false;
                    continue;
                };
                let file = self.root().join(&path).symlink_metadata();
                let is_file = file.as_ref().is_ok_and(|data| data.is_file());
                // The commit of a submodule or the target of a link would need
                // other questions. A line break would end the name below.
                let difficult = change.submodule || change.conflict || name.contains('\n');
                if difficult || (file.is_ok() && !is_file) {
                    sources.complete = false;
                } else if is_file {
                    names.push(name.clone());
                }
                let list = if change.is_new() {
                    &mut sources.new
                } else {
                    &mut sources.changed
                };
                list.insert(name, None);
            }
        }
        for (name, content) in names.iter().zip(self.names_of_content(&names)?) {
            for list in [&mut sources.changed, &mut sources.new] {
                if let Some(place) = list.get_mut(name) {
                    *place = Some(content.clone());
                }
            }
        }
        Ok(sources)
    }

    /// The names that Git would give to the content of these files.
    fn names_of_content(&self, files: &[String]) -> Result<Vec<String>> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let mut arguments = self.without_filters()?;
        arguments.extend(["hash-object", "--stdin-paths"].map(str::to_owned));
        let input = files.iter().flat_map(|name| [name.as_bytes(), b"\n"]);
        let input = input.flatten().copied().collect();
        let output = self.try_read(arguments, Some(input))?.checked()?;
        Ok(output.text().lines().map(str::to_owned).collect())
    }

    /// Whether these sources are exactly those of a commit. True for changes
    /// that were built first and committed afterwards. Files that Git still
    /// does not know do not count.
    pub fn is_commit(&self, sources: &Sources, commit: &str) -> Result<bool> {
        let Some(base) = &sources.commit else {
            return Ok(false);
        };
        if !sources.complete {
            return Ok(false);
        }
        if base == commit {
            return Ok(sources.changed.is_empty());
        }
        let arguments = [
            "diff-tree",
            "-r",
            "-z",
            "--raw",
            "--no-renames",
            "--no-abbrev",
        ];
        let output = self.try_read(arguments.into_iter().chain([base, commit]), None)?;
        if !output.success() {
            // The commit is gone, for example after a rebase.
            return Ok(false);
        }
        let mut parts = output.stdout.split(|byte| *byte == 0);
        let mut committed = 0;
        while let (Some(entry), Some(name)) = (parts.next(), parts.next()) {
            let entry = String::from_utf8_lossy(entry);
            let new = entry.split(' ').nth(3).unwrap_or_default();
            let new = Some(new.to_owned()).filter(|name| !name.bytes().all(|byte| byte == b'0'));
            let name = String::from_utf8_lossy(name);
            if let Some(built) = sources.changed.get(&*name) {
                committed += 1;
                if *built != new {
                    return Ok(false);
                }
            } else if sources.new.get(&*name) != Some(&new) {
                return Ok(false);
            }
        }
        Ok(committed == sources.changed.len())
    }

    /// One commit, or `None` if it is gone.
    pub fn find_commit(&self, id: &str) -> Result<Option<crate::Commit>> {
        let found = self.log(&crate::Scope::Branch(id.to_owned()), "", 0, 1);
        Ok(found.ok().and_then(|commits| commits.into_iter().next()))
    }
}
