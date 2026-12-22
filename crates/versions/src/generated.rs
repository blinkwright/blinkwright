//! Tells what CubeMX has changed from what the user has changed.
//!
//! CubeMX keeps only the code between `USER CODE BEGIN` and `USER CODE END`.
//! If a feature is switched off, it removes these places with the code in them.

use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use git::{Change, Content, Kind, Repository, Snapshot};
use serde::Serialize;

use crate::changes::{text, texts};

const BEGIN: &str = "USER CODE BEGIN";
const END: &str = "USER CODE END";

/// Code of the user that is gone, because its place is gone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Lost {
    /// Starts at the root of the repository.
    pub path: PathBuf,
    /// The name of the place, such as `USART2_Init 2`.
    pub section: String,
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
    let folder = folder.canonicalize().unwrap_or_else(|_| folder.to_owned());
    if !has_ioc(&folder) {
        return generated;
    }
    let root = repository.root();
    let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());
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
        } else if let Some((old, new)) = sections_of(repository, change, &path) {
            if same(&old, &new) {
                generated.files.insert(change.path.clone());
            }
            let lost = old
                .into_iter()
                .filter(|(name, code)| !code.is_empty() && !new.contains_key(name));
            generated.lost.extend(lost.map(|(section, _)| Lost {
                path: change.path.clone(),
                section,
            }));
        }
    }
    generated
}

fn has_ioc(folder: &Path) -> bool {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names = entries.map(|entry| PathBuf::from(entry.file_name()));
    names.any(|name| is_ioc(&name))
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
fn sections_of(
    repository: &Repository,
    change: &Change,
    path: &Path,
) -> Option<(Sections, Sections)> {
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
    if !marked(text(&old)?) && !marked(text(&new)?) {
        return None;
    }
    let read = |content: &Content| text(content).map(sections);
    Some((read(&old)?, read(&new)?))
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
