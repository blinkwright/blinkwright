//! Tells what CubeMX has changed from what the user has changed.
//!
//! CubeMX keeps only the code between `USER CODE BEGIN` and `USER CODE END`.
//! If a feature is switched off, it removes these places with the code in them.
//! It always removes what the user wrote elsewhere.

use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use git::{Change, Kind, Repository, Snapshot};
use project::cubemx2::{self, Written};
use serde::Serialize;

use crate::changes::{text, texts};

const BEGIN: &str = "USER CODE BEGIN";
const END: &str = "USER CODE END";

/// Code of the user that is gone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Lost {
    /// Starts at the root of the repository.
    pub path: PathBuf,
    /// The name of its place, such as `USART2_Init 2`, which is gone too.
    /// `None` for code that was outside of all places.
    pub section: Option<String>,
    pub code: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Generated {
    /// Changed files in which the code of the user is the same as before.
    pub files: HashSet<PathBuf>,
    pub lost: Vec<Lost>,
}

/// Empty unless `folder` is a project of CubeMX.
pub fn generated(repository: &Repository, snapshot: &Snapshot, folder: &Path) -> Generated {
    let mut generated = Generated::default();
    let folder = dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
    // The outer folder of CubeMX2 has the project in it.
    let folder = cubemx2::export(&folder).unwrap_or(folder);
    let written = Written::load(&folder);
    if !has_ioc(&folder) && written.is_none() {
        return generated;
    }
    let root = repository.root();
    let root = dunce::canonicalize(root).unwrap_or_else(|_| root.to_owned());
    let runs = Runs::new(repository, snapshot, &folder, &root);
    if let Some(written) = written {
        let export = Export {
            folder: &folder,
            root: &root,
            before: before(repository, snapshot, &folder.join(cubemx2::LIST), &root),
            written,
            runs,
        };
        export.judge(repository, snapshot, &mut generated);
        return generated;
    }
    for change in &snapshot.changes {
        let path = root.join(&change.path);
        let Ok(inside) = path.strip_prefix(&folder) else {
            continue;
        };
        if change.conflict || change.submodule {
            continue;
        }
        if is_always_generated(inside) {
            generated.files.insert(change.path.clone());
        } else if let Some((old_text, new_text)) = texts_with_places(repository, change, &path) {
            let (old, new) = (sections(&old_text), sections(&new_text));
            if same(&old, &new) {
                generated.files.insert(change.path.clone());
            }
            let lost = old
                .into_iter()
                .filter(|(name, code)| !code.is_empty() && !new.contains_key(name));
            generated.lost.extend(lost.map(|(section, code)| Lost {
                path: change.path.clone(),
                section: Some(section),
                code,
            }));
            let outside = runs
                .as_ref()
                .and_then(|runs| runs.lost(change, &old_text, &new_text));
            generated.lost.extend(outside.map(|code| Lost {
                path: change.path.clone(),
                section: None,
                code,
            }));
        }
    }
    generated
}

/// What the commits tell about earlier runs of CubeMX.
struct Runs<'a> {
    repository: &'a Repository,
    commits: HashSet<String>,
}

impl<'a> Runs<'a> {
    /// `None` if CubeMX has probably not run since the last commit.
    fn new(
        repository: &'a Repository,
        snapshot: &Snapshot,
        folder: &Path,
        root: &Path,
    ) -> Option<Self> {
        let mut files = vec![folder.join(".mxproject")];
        files.extend(iocs(folder).map(|name| folder.join(name)));
        files.push(folder.join(cubemx2::LIST));
        let inside = files.iter().filter_map(|path| path.strip_prefix(root).ok());
        let files: Vec<PathBuf> = inside.map(Path::to_owned).collect();
        let has_run = snapshot.changes.iter().any(|c| files.contains(&c.path));
        let commits = has_run
            .then(|| repository.commits_of(&files).ok())
            .flatten()?;
        Some(Self {
            repository,
            commits: commits.into_iter().collect(),
        })
    }

    /// Lines outside of all places that are gone, and that came with a commit
    /// in which CubeMX did not run. Those are from the user.
    fn lost(&self, change: &Change, old: &str, new: &str) -> Option<String> {
        let outside = outside(old);
        let kept: HashSet<&str> = new.lines().map(str::trim).collect();
        let is_gone = |line: &str| !kept.contains(line.trim());
        if !outside.iter().any(|(_, line)| is_gone(line)) {
            return None;
        }
        let from = change.from.as_ref().unwrap_or(&change.path);
        let origins = self.repository.origins(from).ok()?;
        let is_own = |row: usize| {
            let commit = origins.get(row);
            commit.is_some_and(|commit| !self.commits.contains(commit))
        };
        let own = outside.into_iter().filter(|(row, _)| is_own(*row));
        let own: Vec<&str> = own.map(|(_, line)| line).collect();
        // CubeMX leaves none of them. If one is there, the user has changed
        // the others.
        let all_gone = !own.is_empty() && own.iter().all(|line| is_gone(line));
        all_gone.then(|| own.join("\n"))
    }
}

/// The changes in an export of CubeMX2, which has a list of its files instead
/// of places for the user.
struct Export<'a> {
    folder: &'a Path,
    root: &'a Path,
    written: Written,
    /// The list of the last commit, which also names what is gone now.
    before: Option<Written>,
    runs: Option<Runs<'a>>,
}

impl Export<'_> {
    fn judge(&self, repository: &Repository, snapshot: &Snapshot, generated: &mut Generated) {
        for change in &snapshot.changes {
            if change.conflict || change.submodule || !self.is_generated(change) {
                continue;
            }
            generated.files.insert(change.path.clone());
            if let Some(code) = self.lost(repository, change) {
                generated.lost.push(Lost {
                    path: change.path.clone(),
                    section: None,
                    code,
                });
            }
        }
    }

    /// As in the list. Slashes are the same on all systems there.
    fn name(&self, change: &Change) -> Option<String> {
        let path = self.root.join(&change.path);
        let inside = path.strip_prefix(self.folder).ok()?;
        Some(inside.to_string_lossy().replace('\\', "/"))
    }

    fn is_generated(&self, change: &Change) -> bool {
        let path = self.root.join(&change.path);
        let Some(name) = self.name(change) else {
            let is_description = path.extension().is_some_and(|kind| kind == "ioc2");
            return is_description && path.parent() == self.folder.parent();
        };
        if name == cubemx2::LIST {
            return true;
        }
        if change.kind() == Kind::Deleted {
            let was_there = |list: &Written| list.owns(&name);
            return self.before.as_ref().is_some_and(was_there) && !self.written.owns(&name);
        }
        // It can keep the old content under this name.
        if let Some(original) = name.strip_suffix("_bckp") {
            return self.written.owns(original);
        }
        let digest = self.written.digest(&name);
        let is_same = |digest| fs::read(&path).is_ok_and(|bytes| crate::digest(&bytes) == digest);
        self.written.owns(&name) && digest.is_some_and(is_same)
    }

    /// Lines of the user in a file that CubeMX2 has replaced.
    fn lost(&self, repository: &Repository, change: &Change) -> Option<String> {
        // Packages can have hundreds of files, and asking Git is slow.
        if change.kind() != Kind::Modified || self.written.is_from_pack(&self.name(change)?) {
            return None;
        }
        let runs = self.runs.as_ref()?;
        let (old, new) = texts(repository, change).ok()?;
        runs.lost(change, text(&old)?, text(&new)?)
    }
}

fn before(
    repository: &Repository,
    snapshot: &Snapshot,
    list: &Path,
    root: &Path,
) -> Option<Written> {
    let path = list.strip_prefix(root).ok()?;
    let change = snapshot.changes.iter().find(|change| change.path == path)?;
    let (old, _) = texts(repository, change).ok()?;
    Written::parse(text(&old)?)
}

/// The lines with code that are in no place for the user, counted from 0.
fn outside(text: &str) -> Vec<(usize, &str)> {
    let mut is_inside = false;
    let mut lines = Vec::new();
    for (row, line) in text.lines().enumerate() {
        if line.contains(BEGIN) {
            is_inside = true;
        } else if line.contains(END) {
            is_inside = false;
        } else if !is_inside && line.contains(char::is_alphanumeric) {
            lines.push((row, line));
        }
    }
    lines
}

fn has_ioc(folder: &Path) -> bool {
    iocs(folder).next().is_some()
}

fn iocs(folder: &Path) -> impl Iterator<Item = PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let names = entries.map(|entry| PathBuf::from(entry.file_name()));
    names.filter(|name| is_ioc(name))
}

fn is_ioc(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("ioc"))
}

/// Files that CubeMX writes as a whole. The linker script is not among them,
/// because many people change it by hand.
fn is_always_generated(path: &Path) -> bool {
    let name = path.to_string_lossy().replace('\\', "/");
    let file = name.rsplit('/').next().unwrap_or(&name);
    is_ioc(path)
        || name == ".mxproject"
        || name.starts_with("cmake/stm32cubemx/")
        || name.starts_with("Drivers/CMSIS/")
        || (name.starts_with("Drivers/STM32") && name.contains("_HAL_Driver/"))
        || name.starts_with("Middlewares/ST/")
        || name.starts_with("Middlewares/Third_Party/")
        || (file.starts_with("startup_stm32") && file.ends_with(".s"))
}

type Sections = BTreeMap<String, String>;

/// Before and after. `None` for files without places for code of the user.
fn texts_with_places(
    repository: &Repository,
    change: &Change,
    path: &Path,
) -> Option<(String, String)> {
    let is_source = path.extension().is_some_and(|extension| {
        ["c", "h", "cpp", "hpp", "s"]
            .iter()
            .any(|e| extension == *e)
    });
    if !is_source {
        return None;
    }
    // Asking Git is slow, and most files of the user have no such places.
    let marked = |text: &str| text.contains(BEGIN);
    if change.kind() != Kind::Deleted && !marked(&fs::read_to_string(path).ok()?) {
        return None;
    }
    let (old, new) = texts(repository, change).ok()?;
    let (old, new) = (text(&old)?, text(&new)?);
    (marked(old) || marked(new)).then(|| (old.to_owned(), new.to_owned()))
}

/// The code of the user by the name of its place. Spaces around do not count.
fn sections(text: &str) -> Sections {
    let mut sections = Sections::new();
    let mut open: Option<(String, String)> = None;
    for line in text.lines() {
        if let Some((_, rest)) = line.split_once(BEGIN) {
            let name = rest.split("*/").next().unwrap_or(rest).trim();
            open = Some((name.to_owned(), String::new()));
        } else if line.contains(END) {
            if let Some((name, code)) = open.take() {
                sections.insert(name, code.trim().to_owned());
            }
        } else if let Some((_, code)) = &mut open {
            code.push_str(line.trim_end());
            code.push('\n');
        }
    }
    sections
}

/// A place that is new or gone counts as an empty one.
fn same(old: &Sections, new: &Sections) -> bool {
    let code = |sections: &Sections| -> Sections {
        let filled = sections.iter().filter(|(_, code)| !code.is_empty());
        filled.map(|(k, v)| (k.clone(), v.clone())).collect()
    };
    code(old) == code(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_code_of_the_user() {
        let old = "/* USER CODE BEGIN Includes */\r\n#include \"a.h\"\r\n/* USER CODE END Includes */\r\n\
                   int x;\n  /* USER CODE BEGIN 2 */\n\n  /* USER CODE END 2 */\n";
        let new = "/* USER CODE BEGIN Includes */\n#include \"a.h\"\n\n/* USER CODE END Includes */\n\
                   int y;\n";
        let (old, new) = (sections(old), sections(new));
        assert_eq!(old["Includes"], "#include \"a.h\"");
        assert_eq!(old["2"], "");
        assert!(same(&old, &new));
        assert!(!same(&old, &Sections::new()));
    }

    #[test]
    fn knows_the_files_that_cubemx_owns() {
        for name in [
            "motor.ioc",
            ".mxproject",
            "cmake/stm32cubemx/CMakeLists.txt",
            "Drivers/STM32F4xx_HAL_Driver/Src/stm32f4xx_hal.c",
            "startup_stm32f401xe.s",
        ] {
            assert!(is_always_generated(Path::new(name)), "{name}");
        }
        for name in [
            "CMakeLists.txt",
            "Drivers/display/oled.c",
            "Core/Src/main.c",
            "STM32F401XX_FLASH.ld",
        ] {
            assert!(!is_always_generated(Path::new(name)), "{name}");
        }
    }
}
