//! Projects of STM32CubeMX2, which are different from those of STM32CubeMX.
//!
//! The file `.ioc2` lies in a folder of its own, and each export for a build
//! system in a folder beside it. The one for CMake can be opened as it is.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use serde::Deserialize;

use crate::{
    Project,
    cubemx::{CubeMx, part_number},
};

/// In each export, with all files that CubeMX2 has written.
pub const LIST: &str = ".settings/exported-files.json";
const TARGET: &str = "cmake/target.cmake";
/// Larger ones are nothing that CubeMX2 has made.
const LARGEST: u64 = 20_000_000;

/// The files of an export, as CubeMX2 has written them down.
#[derive(Debug, Deserialize)]
struct List {
    files: Vec<Listed>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    file_group: String,
    file: String,
    checksum: Option<Checksum>,
}

#[derive(Debug, Deserialize)]
struct Checksum {
    digest: String,
}

/// `None` if CubeMX2 has not made this folder.
pub fn inspect(folder: &Path) -> Result<Option<CubeMx>, String> {
    if is_export(folder) {
        let text = read(&folder.join(TARGET))?;
        let mut words = text.split(['(', ')', ' ', '\n', '\r']);
        let mut names = BTreeSet::new();
        while let Some(word) = words.next() {
            if word == "CMSIS_Dname" {
                names.extend(words.next().and_then(part_number));
            }
        }
        return Ok(Some(CubeMx {
            file: own_file(folder).unwrap_or_else(|| TARGET.into()),
            chip: single(names, TARGET)?,
            build_command: crate::build_command(folder, &Project::default()),
            configured: Project::exists(folder),
            export: None,
        }));
    }
    let mut files = descriptions(folder);
    let Some(path) = files.pop() else {
        return Ok(None);
    };
    if !files.is_empty() {
        return Err("Several .ioc2 files found. Open the folder of one CMake project.".into());
    }
    let name = file_name(&path);
    // The parts of the file are JSON and YAML, one after the other.
    let text = read(&path)?;
    let devices = text.lines().filter_map(|line| {
        let device = line
            .trim()
            .trim_start_matches("- ")
            .strip_prefix("device:")?;
        // Such as `STMicroelectronics::STM32C5A3ZGT6:cm33`.
        let device = device.rsplit("::").next().unwrap_or(device);
        part_number(device.split(':').next().unwrap_or(device))
    });
    Ok(Some(CubeMx {
        chip: single(devices.collect(), &name)?,
        file: name,
        build_command: None,
        configured: Project::exists(folder),
        export: export(folder).map(|path| file_name(&path)),
    }))
}

/// The CMake project beside the `.ioc2` file in this folder, which is the one
/// to open. `None` if there is none or a choice.
pub fn export(folder: &Path) -> Option<PathBuf> {
    if folder.join("CMakeLists.txt").exists() || descriptions(folder).is_empty() {
        return None;
    }
    let entries = fs::read_dir(folder).ok()?.flatten();
    let mut exports = entries
        .map(|entry| entry.path())
        .filter(|path| is_export(path));
    let first = exports.next()?;
    exports.next().is_none().then_some(first)
}

/// The files that CubeMX2 has written into an export.
#[derive(Debug, Default)]
pub struct Written(BTreeMap<String, Listed>);

impl Written {
    /// `None` if this is no export of CubeMX2.
    pub fn load(folder: &Path) -> Option<Self> {
        Self::parse(&read(&folder.join(LIST)).ok()?)
    }

    pub fn parse(text: &str) -> Option<Self> {
        let list: List = serde_json::from_str(text).ok()?;
        let files = list.files.into_iter();
        Some(Self(files.map(|one| (one.file.clone(), one)).collect()))
    }

    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// Whether it belongs to CubeMX2. The user owns the others, such as
    /// `main.c`, which CubeMX2 writes only once.
    pub fn owns(&self, file: &str) -> bool {
        self.0
            .get(file)
            .is_some_and(|one| one.file_group != "user_code")
    }

    /// Whether it comes unchanged from a package of ST.
    pub fn is_from_pack(&self, file: &str) -> bool {
        self.0.get(file).is_some_and(|one| one.file_group == "pack")
    }

    /// The SHA-256 of what CubeMX2 made. It leaves a file with other content
    /// as it is, unless the user lets it replace the file.
    pub fn digest(&self, file: &str) -> Option<&str> {
        Some(&self.0.get(file)?.checksum.as_ref()?.digest)
    }
}

/// What an export builds, seen from the folder of the build.
pub(crate) fn program_name(folder: &Path) -> Option<String> {
    if !is_export(folder) {
        return None;
    }
    let text = read(&folder.join("CMakeLists.txt")).ok()?;
    let (_, rest) = text.split_once("\nproject(")?;
    let name = rest.split([')', ' ', '\r', '\n']).next()?;
    crate::build::plain(name).then(|| format!("{name}.elf"))
}

fn is_export(folder: &Path) -> bool {
    [LIST, TARGET, "CMakeLists.txt"]
        .iter()
        .all(|file| folder.join(file).is_file())
}

/// The `.ioc2` files of a folder.
pub fn descriptions(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let paths = entries.map(|entry| entry.path());
    let is_description = |path: &PathBuf| {
        let kind = path.extension();
        kind.is_some_and(|kind| kind.eq_ignore_ascii_case("ioc2")) && path.is_file()
    };
    paths.filter(is_description).collect()
}

/// The file that an export was made from, seen from the export.
fn own_file(folder: &Path) -> Option<String> {
    let mut files = descriptions(folder.parent()?);
    let file = files.pop().filter(|_| files.is_empty())?;
    Some(format!("../{}", file_name(&file)))
}

fn single(mut chips: BTreeSet<String>, file: &str) -> Result<String, String> {
    match chips.len() {
        1 => Ok(chips.pop_first().unwrap_or_default()),
        0 => Err(format!("{file} names no STM32. Select the chip manually.")),
        _ => Err(format!("{file} names several chips. Select one manually.")),
    }
}

fn read(path: &Path) -> Result<String, String> {
    let problem =
        |error: std::io::Error| format!("{}: {}", path.display(), storage::explain(&error));
    if fs::metadata(path).map_err(problem)?.len() > LARGEST {
        return Err(format!("{} is too large.", path.display()));
    }
    fs::read_to_string(path).map_err(problem)
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cubemx, suggest_chip, tests::folder};

    /// As CubeMX2 writes them, but shorter.
    const DESCRIPTION: &str = "\"File: hello.csolution.yml\" = \"\"\"\nsolution:\n  target-types:\n    \
        - type: NUCLEO-C5A3ZG\n      device: STM32C5A3ZGT6\n\"\"\"";
    const FILES: &str = r#"{"version": "1.0.0", "files": [
        {"fileGroup": "project_file", "file": "CMakeLists.txt"},
        {"fileGroup": "generated", "file": "generated/hal/mx_rcc.c", "checksum": {"algo": "sha256", "digest": "12ab"}},
        {"fileGroup": "pack", "file": "stm32c5xx_dfp/README.md"},
        {"fileGroup": "user_code", "file": "main.c"},
        {"fileGroup": "RTE", "file": "user_modifiable/Device/STM32C5A3ZGT6/stm32c5a3xg_flash.ld"}
    ]}"#;
    const PRESETS: &str = r#"{"version": 3,
        "configurePresets": [{"name": "default", "hidden": true, "binaryDir": "${sourceDir}/build/${presetName}"},
            {"name": "debug_GCC_NUCLEO-C5A3ZG", "inherits": "default"}],
        "buildPresets": [{"name": "debug_GCC_NUCLEO-C5A3ZG", "configurePreset": "debug_GCC_NUCLEO-C5A3ZG"}]}"#;

    #[test]
    fn finds_the_cmake_project_of_cubemx2() {
        let root = folder("cubemx2");
        assert!(inspect(&root).unwrap().is_none());
        fs::write(root.join("hello.ioc2"), DESCRIPTION).unwrap();
        let info = inspect(&root).unwrap().unwrap();
        assert_eq!((info.chip.as_str(), info.export), ("STM32C5A3ZG", None));

        let cmake = root.join("hello_cmake");
        let write = |name: &str, text: &str| {
            let path = cmake.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(LIST, FILES);
        write("CMakePresets.json", PRESETS);
        write(
            "CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.30)\nproject(hello)\n",
        );
        write(TARGET, "if(A)\n  set(CMSIS_Dname STM32C5A3ZGT6)\nendif()");
        assert_eq!(export(&root), Some(cmake.clone()));
        let info = inspect(&root).unwrap().unwrap();
        assert_eq!(info.export.as_deref(), Some("hello_cmake"));
        let refused = cubemx::import(&root, "STM32C5A3ZG").unwrap_err();
        assert!(refused.contains("Open the folder hello_cmake"), "{refused}");

        assert_eq!(suggest_chip(&cmake).as_deref(), Some("STM32C5A3ZG"));
        let info = cubemx::import(&cmake, "STM32C5A3ZG").unwrap();
        assert_eq!(info.file, "../hello.ioc2");
        assert_eq!(
            info.build_command.as_deref(),
            Some(
                "cmake --preset debug_GCC_NUCLEO-C5A3ZG && \
                 cmake --build --preset debug_GCC_NUCLEO-C5A3ZG"
            )
        );
        assert!(info.configured && export(&cmake).is_none());

        let files = Written::load(&cmake).unwrap();
        assert!(
            files.owns("generated/hal/mx_rcc.c") && files.is_from_pack("stm32c5xx_dfp/README.md")
        );
        assert!(!files.owns("main.c") && !files.owns("own.c"));
        assert_eq!(files.digest("generated/hal/mx_rcc.c"), Some("12ab"));
        assert_eq!(program_name(&cmake).as_deref(), Some("hello.elf"));
        let profiles = crate::build_profiles(&cmake, &Project::default()).unwrap();
        assert_eq!(
            profiles[0].suggested_program.as_deref(),
            Some("build/debug_GCC_NUCLEO-C5A3ZG/hello.elf")
        );
        fs::remove_dir_all(root).unwrap();
    }
}
