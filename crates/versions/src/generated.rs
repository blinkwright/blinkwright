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
    // CubeMX2 has a list of its files instead of places for the user.
    let listed = project::cubemx2::generated_files(&folder);
    if !has_ioc(&folder) && listed.is_empty() {
        return generated;
    }
    let root = repository.root();
    let root = dunce::canonicalize(root).unwrap_or_else(|_| root.to_owned());
    let runs = Runs::new(repository, snapshot, &folder, &root);
    for change in &snapshot.changes {
        let path = root.join(&change.path);
        let Ok(inside) = path.strip_prefix(&folder) else {
            continue;
        };
        if change.conflict || change.submodule {
            continue;
        }
        if !listed.is_empty() {
            // A new list does not name what is gone.
            if listed.contains(inside) || inside.starts_with("generated") {
                generated.files.insert(change.path.clone());
            }
        } else if is_always_generated(inside) {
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
