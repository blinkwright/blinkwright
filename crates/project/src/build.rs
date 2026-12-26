//! Finds out how a project is built and where its program goes.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use serde::Serialize;
use serde_json::Value;

use crate::{Project, System, makefile, system};

/// Folders that common tools build into.
const OUTPUT_FOLDERS: &[&str] = &[
    "build",
    "Build",
    "out",
    "Debug",
    "Release",
    "cmake-build-debug",
    "_build",
    "bin",
    "output",
];

/// The command for a shell, or `None` if the project gives no hint.
pub fn build_command(folder: &Path, project: &Project) -> Option<String> {
    if !project.build.command.is_empty() {
        return Some(project.build.command.clone());
    }
    let system = system(folder);
    if matches!(system, System::Zephyr | System::EspIdf) {
        return system::build_command(folder, project, system);
    }
    if let Some(command) = preset(folder) {
        return Some(command);
    }
    if system == System::Pico {
        return system::build_command(folder, project, system);
    }
    let has = |name: &str| folder.join(name).is_file();
    if has("CMakeLists.txt") {
        return Some("cmake -S . -B build && cmake --build build".into());
    }
    makefile::command(folder)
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

#[derive(Clone, Debug, Serialize)]
pub struct BuildProfile {
    pub name: String,
    pub configure: String,
    pub command: String,
    pub binary_dir: Option<String>,
    pub suggested_program: Option<String>,
    pub is_chosen: bool,
    /// Only for Zephyr.
    pub board: String,
    /// What the profile adds to the files that Zephyr takes by itself.
    pub files: Vec<String>,
}

fn relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['$', '\\', ':', '\0', '\r', '\n'])
        && Path::new(path)
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
}

/// Visible, explicitly paired CMake presets. Resolve only literal workspace paths.
pub fn build_profiles(folder: &Path, project: &Project) -> Result<Vec<BuildProfile>, String> {
    let path = folder.join("CMakePresets.json");
    let kind = system(folder);
    if kind == System::Zephyr {
        return Ok(crate::profiles::list(folder, project));
    }
    if !path.is_file() || kind == System::EspIdf {
        return Ok(Vec::new());
    }
    let text = read_presets(&path)?;
    let root: Value =
        serde_json::from_str(&text).map_err(|e| format!("Check CMakePresets.json ({e})."))?;
    let Some(configure) = root["configurePresets"].as_array() else {
        return Ok(Vec::new());
    };
    let Some(build) = root["buildPresets"].as_array() else {
        return Ok(Vec::new());
    };
    if configure.len() > 1024 || build.len() > 1024 {
        return Err("Too many CMake presets. Narrow the project configuration.".into());
    }
    let program = Path::new(&project.build.program).file_name();
    let program = program.map(|name| name.to_string_lossy().into_owned());
    let program = program.or_else(|| crate::cubemx2::program_name(folder));
    let mut profiles = Vec::new();
    for pair in build {
        let Some(name) = pair["name"].as_str().filter(|name| plain(name)) else {
            continue;
        };
        let Some(config) = pair["configurePreset"].as_str().filter(|name| plain(name)) else {
            continue;
        };
        if pair["hidden"] == Value::Bool(true)
            || build.iter().filter(|p| p["name"] == name).count() != 1
        {
            continue;
        }
        let mut matches = configure.iter().filter(|p| p["name"] == config);
        let Some(preset) = matches.next() else {
            continue;
        };
        if matches.next().is_some() || preset["hidden"] == Value::Bool(true) {
            continue;
        }
        let binary_dir = inherited(configure, preset, "binaryDir", 8)
            .and_then(Value::as_str)
            .map(|dir| {
                dir.strip_prefix("${sourceDir}/")
                    .unwrap_or(dir)
                    .replace("${presetName}", config)
            })
            .filter(|dir| relative(dir));
        let suggested_program = binary_dir
            .as_ref()
            .zip(program.as_ref())
            .map(|(dir, name)| format!("{dir}/{name}"));
        let command = format!("cmake --preset {config} && cmake --build --preset {name}");
        profiles.push(BuildProfile {
            name: name.into(),
            configure: config.into(),
            is_chosen: project.build.command == command,
            command,
            binary_dir,
            suggested_program,
            board: String::new(),
            files: Vec::new(),
        });
    }
    Ok(profiles)
}

/// A value of a preset, or of the presets that it inherits from, which can
/// also be hidden ones.
fn inherited<'a>(all: &'a [Value], preset: &'a Value, key: &str, depth: u32) -> Option<&'a Value> {
    if !preset[key].is_null() {
        return Some(&preset[key]);
    }
    let parents = match &preset["inherits"] {
        Value::Array(names) => names.as_slice(),
        name => std::slice::from_ref(name),
    };
    let depth = depth.checked_sub(1)?;
    parents
        .iter()
        .filter(|name| name.is_string())
        .find_map(|name| {
            let parent = all.iter().find(|preset| preset["name"] == *name)?;
            inherited(all, parent, key, depth)
        })
}

fn read_presets(path: &Path) -> Result<String, String> {
    use std::io::Read as _;
    let mut text = String::new();
    fs::File::open(path)
        .and_then(|file| file.take(1024 * 1024 + 1).read_to_string(&mut text))
        .map_err(|e| format!("Cannot read CMakePresets.json. {}", storage::explain(&e)))?;
    if text.len() > 1024 * 1024 {
        return Err("Choose a CMakePresets.json up to 1 MiB.".into());
    }
    Ok(text)
}

pub fn select_build_profile(folder: &Path, name: &str, program: &str) -> Result<bool, String> {
    if system(folder) == System::Zephyr {
        return crate::profiles::choose(folder, name);
    }
    let mut project = Project::load(folder).map_err(|e| storage::explain(&e))?;
    let profiles = build_profiles(folder, &project)?;
    let profile = profiles
        .iter()
        .find(|p| p.name == name)
        .ok_or("Choose a visible build preset with an explicit configure preset.")?;
    let program = program.trim();
    let path = Path::new(program);
    if !relative(program)
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("elf") || ext.eq_ignore_ascii_case("axf"))
    {
        return Err(
            "Choose an explicit workspace-relative ELF or AXF path for this profile.".into(),
        );
    }
    if let Some(dir) = &profile.binary_dir
        && (!path.starts_with(dir)
            || profiles.iter().any(|other| {
                other.binary_dir.as_ref().is_some_and(|other_dir| {
                    other_dir != dir
                        && Path::new(other_dir).starts_with(dir)
                        && path.starts_with(other_dir)
                })
            }))
    {
        return Err(format!(
            "Choose a firmware image inside the {name} build directory ({dir})."
        ));
    }
    if project.build.command == profile.command && project.build.program == program {
        return Ok(false);
    }
    project.build.command = profile.command.clone();
    project.build.program = program.into();
    project.save(folder).map_err(|e| storage::explain(&e))?;
    Ok(true)
}

/// Only offer a suggestion when the output is unambiguous.
pub fn program_file(folder: &Path, project: &Project) -> Option<PathBuf> {
    resolve_program(folder, project).ok().flatten()
}

pub fn resolve_program(folder: &Path, project: &Project) -> Result<Option<PathBuf>, String> {
    if !project.build.program.is_empty() && project.profile().is_none() {
        return Ok(Some(folder.join(&project.build.program)));
    }
    let kind = system(folder);
    if matches!(kind, System::Zephyr | System::EspIdf) {
        // An intermediate bootloader can exist before the application does.
        return Ok(system::program(folder, project, kind));
    }
    let mut programs = Vec::new();
    let mut seen = BTreeSet::new();
    for name in OUTPUT_FOLDERS {
        let path = folder.join(name);
        if let Ok(real) = dunce::canonicalize(&path)
            && seen.insert(real)
        {
            collect(&path, 4, &mut programs);
        }
    }
    if programs.is_empty() && makefile::file(folder).is_some() {
        // Small ones build beside their files.
        collect(folder, 0, &mut programs);
    }
    if programs.len() > 1 {
        programs.sort();
        let names = programs
            .iter()
            .take(5)
            .map(|p| p.strip_prefix(folder).unwrap_or(p).display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "several firmware images found ({names}). Set build.program in blinkwright.toml before debugging"
        ));
    }
    Ok(programs.pop())
}

fn collect(folder: &Path, depth: u32, programs: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        // Does not follow links, which could lead back here.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            // The SDK of the Pico builds a loader and tools in the others.
            let name = entry.file_name();
            let is_part = ["CMakeFiles", "pico-sdk", "_deps"]
                .iter()
                .any(|part| name == *part);
            if depth > 0 && !is_part {
                collect(&path, depth - 1, programs);
            }
        } else if kind.is_file() && is_program(&path) {
            programs.push(path);
        }
    }
}

fn is_program(path: &Path) -> bool {
    let ending = path.extension().unwrap_or_default();
    // The nRF5 SDK calls its programs `_build/nrf52832_xxaa.out`.
    let is_nordic = || {
        path.parent()
            .is_some_and(|parent| parent.ends_with("_build"))
    };
    ending == "elf" || ending == "axf" || (ending == "out" && is_nordic())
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
        fs::write(debug.join("loader.axf"), "").unwrap();
        assert_eq!(program_file(&folder, &project), None);
        let reason = resolve_program(&folder, &project).unwrap_err();
        assert!(reason.contains("loader.axf") && reason.contains("build.program"));
        fs::remove_file(debug.join("app.elf")).unwrap();
        fs::write(
            folder.join("CMakeLists.txt"),
            "find_package(Zephyr REQUIRED)",
        )
        .unwrap();
        assert_eq!(program_file(&folder, &project), None);
        project.build.program = "other.elf".into();
        assert_eq!(
            program_file(&folder, &project),
            Some(folder.join("other.elf"))
        );
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn selects_a_preset_and_its_explicit_image_together() {
        let parent = folder("profiles");
        let root = crate::create_project(&parent, "test", "stm32f401cc").unwrap();
        let project = Project::load(&root).unwrap();
        let profiles = build_profiles(&root, &project).unwrap();
        assert_eq!(profiles.len(), 2);
        assert_eq!(
            profiles[1].suggested_program.as_deref(),
            Some("build/release/firmware.elf")
        );
        assert!(select_build_profile(&root, "release", "build/firmware.elf").is_err());
        assert!(select_build_profile(&root, "debug", "build/release/firmware.elf").is_err());
        assert!(select_build_profile(&root, "unsafe; command", "build/firmware.elf").is_err());
        select_build_profile(&root, "release", "build/release/firmware.elf").unwrap();
        let project = Project::load(&root).unwrap();
        assert_eq!(
            project.build.command,
            "cmake --preset release && cmake --build --preset release"
        );
        assert_eq!(project.build.program, "build/release/firmware.elf");
        assert_eq!(
            resolve_program(&root, &project).unwrap(),
            Some(root.join("build/release/firmware.elf"))
        );
        fs::remove_dir_all(parent).unwrap();
    }
}
