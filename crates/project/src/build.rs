//! Finds out how a project is built and where its program goes.

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use serde_json::Value;

use crate::{Project, System, system};

/// Folders that common tools build into.
const OUTPUT_FOLDERS: &[&str] = &[
    "build",
    "Build",
    "out",
    "Debug",
    "Release",
    "cmake-build-debug",
    ".pio/build",
];

/// The command for a shell, or `None` if the project gives no hint.
pub fn build_command(folder: &Path, project: &Project) -> Option<String> {
    if !project.build.command.is_empty() {
        return Some(project.build.command.clone());
    }
    let system = system(folder);
    if system != System::Other {
        return system::build_command(folder, project, system);
    }
    if let Some(command) = preset(folder) {
        return Some(command);
    }
    let has = |name: &str| folder.join(name).is_file();
    if has("CMakeLists.txt") {
        return Some("cmake -S . -B build && cmake --build build".into());
    }
    if has("platformio.ini") {
        return Some("pio run".into());
    }
    (has("Makefile") || has("makefile")).then(|| "make".into())
}

/// Whether a name can stand in a shell command.
pub(crate) fn plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "-_.".contains(c))
}

/// The first preset that can be used. Its name goes into a shell command, so
/// only plain names count.
fn preset(folder: &Path) -> Option<String> {
    let text = fs::read_to_string(folder.join("CMakePresets.json")).ok()?;
    let presets: Value = serde_json::from_str(&text).ok()?;
    let first = |kind: &str| {
        let visible = presets[kind]
            .as_array()?
            .iter()
            .find(|preset| preset["hidden"] != Value::Bool(true))?;
        Some(visible.clone())
    };
    let build = first("buildPresets");
    let configure = match &build {
        Some(build) => build["configurePreset"].as_str()?.to_owned(),
        None => first("configurePresets")?["name"].as_str()?.to_owned(),
    };
    if !plain(&configure) {
        return None;
    }
    let build = match build.as_ref().and_then(|b| b["name"].as_str()) {
        Some(name) if plain(name) => format!("cmake --build --preset {name}"),
        _ => "cmake --build build".into(),
    };
    Some(format!("cmake --preset {configure} && {build}"))
}

/// The program to debug: the configured one, or the newest that was built.
pub fn program_file(folder: &Path, project: &Project) -> Option<PathBuf> {
    if !project.build.program.is_empty() {
        return Some(folder.join(&project.build.program));
    }
    if let Some(program) = system::program(folder, system(folder)) {
        return Some(program);
    }
    let mut programs = Vec::new();
    for name in OUTPUT_FOLDERS {
        collect(&folder.join(name), 4, &mut programs);
    }
    // Of equal files, `max_by_key` keeps the last. The first name must win,
    // because "build" and "Build" can be the same folder.
    let newest = programs
        .into_iter()
        .rev()
        .max_by_key(|(_, changed)| *changed);
    newest.map(|(path, _)| path)
}

fn collect(folder: &Path, depth: u32, programs: &mut Vec<(PathBuf, SystemTime)>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        // Does not follow links, which could lead back here.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if depth > 0 && entry.file_name() != "CMakeFiles" {
                collect(&path, depth - 1, programs);
            }
        } else if path.extension().is_some_and(|e| e == "elf" || e == "axf")
            && let Ok(changed) = entry.metadata().and_then(|data| data.modified())
        {
            programs.push((path, changed));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::folder;

    #[test]
    fn knows_common_build_systems() {
        let folder = folder("build");
        let mut project = Project::default();
        let command = |project: &Project| build_command(&folder, project);
        assert_eq!(command(&project), None);
        fs::write(folder.join("Makefile"), "").unwrap();
        assert_eq!(command(&project).as_deref(), Some("make"));
        fs::write(
            folder.join("CMakePresets.json"),
            r#"{"configurePresets": [{"name": "base", "hidden": true}, {"name": "debug"}]}"#,
        )
        .unwrap();
        assert_eq!(
            command(&project).as_deref(),
            Some("cmake --preset debug && cmake --build build")
        );
        fs::write(
            folder.join("CMakePresets.json"),
            r#"{"configurePresets": [{"name": "x; rm y"}]}"#,
        )
        .unwrap();
        assert_eq!(command(&project).as_deref(), Some("make"));
        project.build.command = "./build.sh".into();
        assert_eq!(command(&project).as_deref(), Some("./build.sh"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn finds_the_program() {
        let folder = folder("program");
        let mut project = Project::default();
        assert_eq!(program_file(&folder, &project), None);
        let debug = folder.join("build/Debug");
        fs::create_dir_all(&debug).unwrap();
        fs::write(debug.join("app.elf"), "").unwrap();
        assert_eq!(program_file(&folder, &project), Some(debug.join("app.elf")));
        project.build.program = "other.elf".into();
        assert_eq!(
            program_file(&folder, &project),
            Some(folder.join("other.elf"))
        );
        fs::remove_dir_all(folder).unwrap();
    }
}
