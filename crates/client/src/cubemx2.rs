//! STM32CubeMX2 without its window, through ST's command `cube`.

use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    time::Instant,
};

use project::{
    CubeChip,
    cubemx2::{LIST, Written},
};
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use tools::Tool;

use crate::{
    Follower, Part,
    cubemx::{Created, Generated, contents, differences, finish, missing, temporary},
};

const MISSING: &str = "STM32CubeMX2 was not found through ST's command `cube`. Install it from \
    https://www.st.com/en/development-tools/stm32cubemx2.html.";

pub(crate) fn program() -> Result<PathBuf, String> {
    tools::cube_mx2().ok_or_else(|| missing(Tool::CubeMx2, MISSING))
}

/// The first command starts a program that stays in the background.
struct Cube<'a> {
    program: PathBuf,
    follower: &'a dyn Follower,
}

impl Cube<'_> {
    fn call(&self, arguments: &[&str]) -> Result<Value, String> {
        self.ask(arguments, self.follower)
    }

    fn ask(&self, arguments: &[&str], follower: &dyn Follower) -> Result<Value, String> {
        let mut command = tools::background(&self.program);
        command.arg("mx").args(arguments);
        // It starts `cube` again by its name alone. A program that ran before
        // the installation does not see its folder yet.
        if let Some(path) = with_folder_of(&self.program, std::env::var_os("PATH")) {
            command.env("PATH", path);
        }
        answer(&finish(command, follower)?)
    }

    /// Where it listens, for each one that runs.
    fn ports(&self) -> Result<Vec<u64>, String> {
        let running = self.ask(&["list-running-instances"], &|| false)?;
        let all = running.as_array().into_iter().flatten();
        Ok(all.filter_map(|one| one["port"].as_u64()).collect())
    }

    /// Works with a project, and leaves nothing running that did not run
    /// before. The user may have the window open.
    fn work<T>(&self, file: &str, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let was_quiet = self.ports()?.is_empty();
        let result = work();
        // With an open project, a part of the program would stay.
        self.ask(&["project", "close", "-p", file], &|| false).ok();
        if was_quiet
            && let Ok(ports) = self.ports()
            && let [port] = ports.as_slice()
        {
            let port = port.to_string();
            self.ask(&["shutdown", "--port", &port], &|| false).ok();
        }
        result
    }

    /// Debug and release, for the compiler that Blinkwright uses.
    fn targets(&self, file: &str) -> Result<Vec<String>, String> {
        let all = self.call(&["ide-project", "build-target", "list", "-p", file])?;
        let all = all.as_array().into_iter().flatten();
        let ours = all
            .filter_map(Value::as_str)
            .filter(|target| target.contains("GCC"));
        Ok(ours.map(str::to_owned).collect())
    }

    /// Only from packages that are installed, so nothing is downloaded.
    /// The folder must be new, because CubeMX2 never replaces a file.
    fn export(&self, file: &str, folder: &str, targets: &[String]) -> Result<(), String> {
        let mut arguments = vec![
            "ide-project",
            "generate",
            "-p",
            file,
            "--format",
            "CMake",
            "--destination",
            folder,
            "--source",
            "include-packs-from-local",
        ];
        if !targets.is_empty() {
            arguments.push("--build-target");
            arguments.extend(targets.iter().map(String::as_str));
        }
        self.call(&arguments)?;
        Ok(())
    }
}

/// The search path, with the folder of a program first.
fn with_folder_of(program: &Path, path: Option<OsString>) -> Option<OsString> {
    let folder = program.parent()?.to_owned();
    let others = path.unwrap_or_default();
    let others = std::env::split_paths(&others).filter(|other| *other != folder);
    std::env::join_paths(std::iter::once(folder.clone()).chain(others)).ok()
}

/// `cube` writes hints around its answer.
fn answer(output: &str) -> Result<Value, String> {
    let starts = output.match_indices('{').map(|(index, _)| &output[index..]);
    let mut answers = starts.filter_map(|text| {
        let mut values = serde_json::Deserializer::from_str(text).into_iter::<Value>();
        values
            .next()?
            .ok()
            .filter(|value| value["status"].is_string())
    });
    let Some(mut answer) = answers.next() else {
        let last = output.lines().rev().find(|line| !line.trim().is_empty());
        let last = last.unwrap_or("nothing").trim();
        return Err(format!("STM32CubeMX2 gave no answer. It said: {last}"));
    };
    if answer["status"] == "success" {
        return Ok(answer["data"].take());
    }
    let why = answer["errorMessage"]
        .as_str()
        .unwrap_or("an unknown problem");
    Err(format!("STM32CubeMX2 reports: {why}"))
}

fn text(path: &Path) -> Result<&str, String> {
    let problem = "STM32CubeMX2 cannot read this path. Rename the folder.";
    path.to_str().ok_or_else(|| problem.into())
}

pub(crate) fn create(
    program: PathBuf,
    folder: &Path,
    name: &str,
    chip: &CubeChip,
    follower: &dyn Follower,
) -> Result<Created, String> {
    let cube = Cube { program, follower };
    let (file, project) = (
        folder.join(format!("{name}.ioc2")),
        folder.join(format!("{name}_cmake")),
    );
    let (file, export) = (text(&file)?, text(&project)?);
    follower.begins(Part::Chip);
    cube.work(file, || {
        // A board comes with its lights, buttons and connections.
        let (command, wanted) = match chip.board.as_str() {
            "" => ("create-from-mcu", &chip.reference),
            _ => ("create-from-board", &chip.board),
        };
        cube.call(&[
            "project",
            command,
            "--cpn",
            wanted,
            "--project-location",
            text(folder)?,
            "--project-name",
            name,
        ])?;
        follower.begins(Part::Code);
        let targets = cube.targets(file)?;
        cube.export(file, export, &targets)?;
        cube.call(&["project", "save", "-p", file])
    })?;
    follower.begins(Part::Prepare);
    project::cubemx::import(&project, &chip.part)?;
    Ok(Created {
        folder: folder.to_owned(),
        project,
        note: None,
    })
}

/// `folder` has the `.ioc2` file or is an export beside it.
///
/// CubeMX2 leaves each file that is already there as it is, also its own ones
/// from the last time, and then a new peripheral is not built. So it works
/// with a copy in an empty folder, and the result is put together here.
pub(crate) fn generate(
    folder: &Path,
    name: String,
    follower: &dyn Follower,
) -> Result<Generated, String> {
    let program = program()?;
    let file = dunce::canonicalize(folder.join(&name)).map_err(|error| error.to_string())?;
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let project = if name.starts_with("../") {
        folder.to_owned()
    } else {
        let usual = || folder.join(format!("{stem}_cmake"));
        project::cubemx2::export(folder).unwrap_or_else(usual)
    };
    let cube = Cube { program, follower };
    let begin = Instant::now();
    let before = contents(&project);
    let copy = temporary("project");
    let presets = fs::read_to_string(project.join("CMakePresets.json")).unwrap_or_default();
    let made = export_copy(&cube, &file, &copy, &presets);
    let kept = made.and_then(|made| {
        merge(&made, &project).map_err(|error| format!("Cannot write the new files: {error}"))
    });
    fs::remove_dir_all(&copy).ok();
    Ok(Generated {
        file: name,
        kept: kept?,
        seconds: begin.elapsed().as_secs_f32(),
        changed: differences(&before, &contents(&project)),
    })
}

fn export_copy(cube: &Cube, file: &Path, folder: &Path, presets: &str) -> Result<PathBuf, String> {
    let problem = |error: io::Error| format!("Cannot copy the project: {error}");
    fs::create_dir(folder).map_err(problem)?;
    let folder = dunce::canonicalize(folder).map_err(problem)?;
    let copy = folder.join(file.file_name().unwrap_or_default());
    fs::copy(file, &copy).map_err(problem)?;
    let made = folder.join("export");
    let path = text(&copy)?;
    cube.work(path, || {
        // CubeMX2 does not remember them, and would leave out the release.
        let targets = same_targets(cube.targets(path)?, presets);
        cube.export(path, text(&made)?, &targets)
    })?;
    Ok(made)
}

/// Those that the project had before, or all if it is new. The preset of
/// `.debug_GCC+STM32C5A3ZGT6` is `debug_GCC_STM32C5A3ZGT6`.
fn same_targets(all: Vec<String>, presets: &str) -> Vec<String> {
    let has = |target: &&String| {
        let name = target.trim_start_matches('.').replace('+', "_");
        presets.contains(&format!("\"{name}\""))
    };
    let same: Vec<_> = all.iter().filter(has).cloned().collect();
    if same.is_empty() { all } else { same }
}

/// Brings a new export into the one of the user. Returns generated files that
/// the user has changed, and which therefore stay.
fn merge(made: &Path, project: &Path) -> io::Result<Vec<String>> {
    let old = Written::load(project).unwrap_or_default();
    let new = Written::load(made)
        .ok_or_else(|| io::Error::other("CubeMX2 has made no list of its files"))?;
    let is_untouched = |name: &str, bytes: &[u8]| {
        let digest = digest(bytes);
        old.digest(name)
            .is_some_and(|own| own.eq_ignore_ascii_case(&digest))
    };
    let mut kept = Vec::new();
    for path in contents(made).keys() {
        let name = path.to_string_lossy().replace('\\', "/");
        if name == LIST {
            continue;
        }
        let (target, bytes) = (project.join(path), fs::read(made.join(path))?);
        match fs::read(&target) {
            Ok(own) if own == bytes => {}
            // Such as `main.c`.
            Ok(_) if !new.owns(&name) => {}
            Ok(own) if !is_untouched(&name, &own) => kept.push(name),
            _ => write(&target, &bytes)?,
        }
    }
    let gone = old
        .files()
        .filter(|name| old.owns(name) && !made.join(name).exists());
    for name in gone {
        let target = project.join(name);
        if fs::read(&target).is_ok_and(|own| is_untouched(name, &own)) {
            fs::remove_file(target)?;
        }
    }
    // At the end, so that a merge that was interrupted can be repeated.
    let (list, own) = (fs::read_to_string(made.join(LIST))?, project.join(LIST));
    let without_time = |text: &str| -> Vec<String> {
        let lines = text.lines().filter(|line| !line.contains("\"timestamp\""));
        lines.map(str::to_owned).collect()
    };
    // Otherwise Git would show a change each time.
    let is_same = |old: String| without_time(&old) == without_time(&list);
    if !fs::read_to_string(&own).is_ok_and(is_same) {
        write(&own, list.as_bytes())?;
    }
    Ok(kept)
}

fn digest(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap_or(path))?;
    fs::write(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An export with these files: name, group and content.
    fn export(folder: &Path, files: &[(&str, &str, &str)]) {
        let list = files.iter().map(|(name, group, text)| {
            write(&folder.join(name), text.as_bytes()).unwrap();
            let digest = digest(text.as_bytes());
            serde_json::json!({"fileGroup": group, "file": name,
                "checksum": {"algorithm": "SHA-256", "digest": digest}})
        });
        let list = serde_json::json!({ "files": list.collect::<Vec<_>>() });
        write(&folder.join(LIST), list.to_string().as_bytes()).unwrap();
    }

    #[test]
    fn cubemx2_finds_cube_by_its_name() {
        let (own, other) = (PathBuf::from("own"), PathBuf::from("other"));
        let path = std::env::join_paths([&other, &own]).unwrap();
        let path = with_folder_of(&own.join("cube"), Some(path)).unwrap();
        let found: Vec<_> = std::env::split_paths(&path).collect();
        assert_eq!(found, [own, other]);
    }

    #[test]
    fn replaces_what_only_cubemx2_has_written() {
        let root = temporary("merge");
        let (own, made) = (root.join("own"), root.join("made"));
        export(
            &own,
            &[
                ("main.c", "user_code", "main 1"),
                ("hal/mx_system.c", "generated", "system 1"),
                ("hal/mx_rcc.c", "generated", "rcc 1"),
                ("hal/mx_spi.c", "generated", "spi"),
                ("hal/mx_i2c.c", "generated", "i2c"),
            ],
        );
        fs::write(own.join("main.c"), "mine").unwrap();
        fs::write(own.join("hal/mx_rcc.c"), "mine").unwrap();
        fs::write(own.join("hal/mx_i2c.c"), "mine").unwrap();
        fs::write(own.join("motor.c"), "mine").unwrap();
        export(
            &made,
            &[
                ("main.c", "user_code", "main 2"),
                ("hal/mx_system.c", "generated", "system 2"),
                ("hal/mx_rcc.c", "generated", "rcc 2"),
                ("hal/mx_crc.c", "generated", "crc"),
            ],
        );
        for _ in 0..2 {
            assert_eq!(merge(&made, &own).unwrap(), ["hal/mx_rcc.c"]);
            let read = |name: &str| fs::read_to_string(own.join(name)).ok();
            for name in ["main.c", "hal/mx_rcc.c", "hal/mx_i2c.c", "motor.c"] {
                assert_eq!(read(name).as_deref(), Some("mine"), "{name}");
            }
            assert_eq!(read("hal/mx_system.c").as_deref(), Some("system 2"));
            assert_eq!(read("hal/mx_crc.c").as_deref(), Some("crc"));
            assert_eq!(read("hal/mx_spi.c"), None, "no longer used");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn keeps_the_configurations_of_the_project() {
        let all = || {
            vec![
                ".debug_GCC+STM32C5A3ZGT6".into(),
                ".release_GCC+STM32C5A3ZGT6".into(),
            ]
        };
        let presets = r#"{"configurePresets":[{"name":"release_GCC_STM32C5A3ZGT6"}]}"#;
        assert_eq!(same_targets(all(), presets), [".release_GCC+STM32C5A3ZGT6"]);
        assert_eq!(same_targets(all(), ""), all());
    }

    #[test]
    fn finds_the_answer_between_the_hints() {
        let good = "By executing {this} command\n{\"status\":\"success\",\"data\":[1]}\nBye";
        assert_eq!(answer(good), Ok(serde_json::json!([1])));
        let bad = r#"{"status":"error","errorMessage":"Device not found"}"#;
        assert!(answer(bad).unwrap_err().contains("Device not found"));
        assert!(
            answer("no\nsuch command\n")
                .unwrap_err()
                .contains("such command")
        );
        assert!(answer("").is_err());
    }
}
