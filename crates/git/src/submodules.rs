//! Repositories inside the repository, such as drivers of a vendor.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{Error, Repository, Result, run};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Problem {
    /// Its folder is empty.
    Missing,
    /// At another commit than the next commit of the project names.
    Moved,
}

/// A submodule that is not as the project expects it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Submodule {
    pub path: PathBuf,
    pub problem: Problem,
}

impl Repository {
    pub(crate) fn submodules(&self) -> Result<Vec<Submodule>> {
        let links = self.links()?.into_iter();
        let submodules = links.filter_map(|(path, expected)| {
            let problem = if !self.root().join(&path).join(".git").exists() {
                Problem::Missing
            } else if self.commit_of(&path).is_some_and(|now| now != expected) {
                Problem::Moved
            } else {
                return None;
            };
            Some(Submodule { path, problem })
        });
        Ok(submodules.collect())
    }

    /// All submodules, with the commit that belongs to the project.
    fn links(&self) -> Result<Vec<(PathBuf, String)>> {
        if !self.root().join(".gitmodules").is_file() {
            return Ok(Vec::new());
        }
        let output = self.read(["ls-files", "--stage", "-z"])?;
        let records = output.stdout.split(|byte| *byte == 0);
        let links = records.filter_map(|record| {
            let rest = record.strip_prefix(b"160000 ")?;
            let tab = rest.iter().position(|byte| *byte == b'\t')?;
            let mut fields = rest[..tab].split(|byte| *byte == b' ');
            let commit = String::from_utf8_lossy(fields.next()?).into_owned();
            // Other numbers are the sides of a conflict.
            (fields.next()? == b"0").then(|| (run::path(&rest[tab + 1..]), commit))
        });
        Ok(links.collect())
    }

    /// Mostly the commit is in a file, which is much faster than Git.
    fn commit_of(&self, path: &Path) -> Option<String> {
        let folder = self.root().join(path);
        let git = folder.join(".git");
        let git = match fs::read_to_string(&git) {
            Ok(text) => folder.join(text.strip_prefix("gitdir:")?.trim()),
            Err(_) => git,
        };
        let head = fs::read_to_string(git.join("HEAD")).ok()?;
        let head = head.trim();
        if !head.starts_with("ref:") {
            return Some(head.to_owned());
        }
        let output = self.inner(path).ok()??.read(["rev-parse", "HEAD"]).ok()?;
        Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    fn inner(&self, path: &Path) -> Result<Option<Self>> {
        let folder = self.root().join(path);
        if !folder.join(".git").exists() {
            return Ok(None);
        }
        Self::find(&folder)
    }

    /// Brings submodules to the commits that the project expects, and gets
    /// those that are missing. Changed files in them are never replaced.
    pub fn update_submodules(&self, paths: &[PathBuf]) -> Result<()> {
        for path in paths {
            self.check_submodule(path)?;
        }
        let mut arguments: Vec<_> = ["submodule", "update", "--quiet", "--init", "--recursive"]
            .map(std::ffi::OsString::from)
            .into();
        arguments.push("--".into());
        arguments.extend(paths.iter().map(|path| path.clone().into_os_string()));
        self.act(arguments, None)?.checked().map(drop)
    }

    /// The approval of the project does not count for programs that a
    /// submodule names, and commits without a branch would be hard to find.
    fn check_submodule(&self, path: &Path) -> Result<()> {
        let Some(inner) = self.inner(path)? else {
            return Ok(());
        };
        let name = path.display();
        let programs = inner.programs()?;
        if !programs.is_empty() {
            return Err(Error::Failed(format!(
                "{name} starts programs of its own: {}. Update it in a terminal, if you trust \
                 them.",
                programs.names.join(", ")
            )));
        }
        let own = "rev-list --max-count=1 HEAD --not --branches --tags --remotes";
        let own = inner.try_read(own.split(' '), None)?;
        if own.success() && !own.stdout.is_empty() {
            return Err(Error::Failed(format!(
                "{name} has commits that are on no branch. Open this folder and create a branch \
                 for them first."
            )));
        }
        for (path, _) in inner.links()? {
            inner.check_submodule(&path)?;
        }
        Ok(())
    }
}
