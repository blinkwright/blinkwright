//! Lets STM32CubeMX generate the code of a project again, without its window.

use std::{
    collections::BTreeMap,
    env, fs,
    hash::{DefaultHasher, Hash as _, Hasher as _},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::{Duration, Instant},
};

use serde::Serialize;

/// Enough for a slow computer. CubeMX can also wait for ever, for example for
/// a package that it does not have.
const TIME_LIMIT: Duration = Duration::from_secs(180);
const CHECK: Duration = Duration::from_millis(50);
/// Built files, and what Git keeps for itself.
const SKIPPED: [&str; 3] = [".git", "build", "Debug"];
const MISSING: &str = "STM32CubeMX was not found. Install it from \
    https://www.st.com/en/development-tools/stm32cubemx.html, or set STM32CubeMX_PATH to its folder.";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Generated {
    /// The project of CubeMX.
    pub file: String,
    pub seconds: f32,
    /// New, changed and removed files, relative to the folder.
    pub changed: Vec<String>,
}

/// The program must exist, because looking for it needs no time.
pub fn program() -> Result<PathBuf, String> {
    tools::cube_mx().ok_or_else(|| MISSING.to_owned())
}

/// Opens the project in the window of CubeMX.
pub fn open(folder: &Path) -> Result<String, String> {
    let info = inspect(folder)?;
    tools::open_with(&program()?, &folder.join(&info.file))
        .map_err(|error| format!("STM32CubeMX does not start: {error}"))?;
    Ok(info.file)
}

fn inspect(folder: &Path) -> Result<project::cubemx::CubeMx, String> {
    let info = project::cubemx::inspect(folder)?;
    let info = info.ok_or("Open the folder containing the CubeMX .ioc file.")?;
    if info.file.to_ascii_lowercase().ends_with(".ioc") {
        return Ok(info);
    }
    Err("A project of STM32CubeMX2 can only be generated in STM32CubeMX2 itself.".into())
}

pub fn generate(folder: &Path, is_cancelled: &dyn Fn() -> bool) -> Result<Generated, String> {
    let program = program()?;
    let info = inspect(folder)?;
    let folder = dunce::canonicalize(folder).map_err(|error| error.to_string())?;
    let file = folder.join(&info.file);
    let settings = fs::read(&file).map_err(|error| error.to_string())?;
    let settings = String::from_utf8_lossy(&settings);
    check_name(&file, &settings)?;
    check_package(&settings, &repository())?;
    let script = script(&file)?;
    let before = contents(&folder);
    let begin = Instant::now();
    let output = run(&program, &script, is_cancelled)?;
    judge(&output)?;
    let after = contents(&folder);
    Ok(Generated {
        file: info.file,
        seconds: begin.elapsed().as_secs_f32(),
        changed: differences(&before, &after),
    })
}

/// One of the lines `name=value` of a project.
fn value<'a>(settings: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = settings.lines().filter_map(|line| line.split_once('='));
    let (_, value) = lines.find(|(key, _)| *key == name)?;
    Some(value.trim())
}

/// Where CubeMX keeps the packages with ST's drivers.
fn repository() -> PathBuf {
    let home = env::home_dir().unwrap_or_default();
    let settings = home.join(".stm32cubemx/plugins/updater/updater.ini");
    let settings = fs::read_to_string(settings).unwrap_or_default();
    match value(&settings, "RepositoryPath") {
        // As in a Java file, where a backslash needs another one.
        Some(folder) => folder.replace(r"\\", r"\").replace(r"\:", ":").into(),
        None => home.join("STM32Cube/Repository"),
    }
}

/// Without the package, CubeMX would ask or download it.
fn check_package(settings: &str, repository: &Path) -> Result<(), String> {
    let own = value(settings, "ProjectManager.CustomerFirmwarePackage");
    let Some(package) = value(settings, "ProjectManager.FirmwarePackage") else {
        return Ok(());
    };
    if own.is_some_and(|folder| !folder.is_empty()) || package.is_empty() {
        return Ok(());
    }
    let folder = package.replace(' ', "_");
    let is_latest = value(settings, "ProjectManager.LastFirmware") == Some("true");
    let start = match folder.rsplit_once("_V") {
        Some((family, _)) if is_latest => format!("{family}_V"),
        _ => folder,
    };
    let mut all = fs::read_dir(repository).into_iter().flatten().flatten();
    let is_there = all.any(|entry| {
        let is_folder = entry.file_type().is_ok_and(|kind| !kind.is_file());
        let name = entry.file_name().to_string_lossy().into_owned();
        is_folder
            && if is_latest {
                name.starts_with(&start)
            } else {
                name == start
            }
    });
    if is_there {
        return Ok(());
    }
    Err(format!(
        "The project needs {package}, which is not installed. Install it in CubeMX under \
         Help → Manage embedded software packages."
    ))
}

/// CubeMX complains about such a name in a window, also when it was started
/// without one, and waits until somebody closes it.
fn check_name(file: &Path, settings: &str) -> Result<(), String> {
    let value = |name| value(settings, name);
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let name = value("ProjectManager.ProjectName").unwrap_or_default();
    let is_plain = |name: &str| {
        let mut all = name.chars();
        all.all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
    };
    let is_cmake = value("ProjectManager.TargetToolchain") == Some("CMake");
    if is_cmake && !(is_plain(&stem) && is_plain(name)) {
        return Err(format!(
            "CubeMX generates CMake projects only if their name has no spaces and no special \
             characters except - and _. Save `{stem}` under another name in CubeMX."
        ));
    }
    Ok(())
}

/// CubeMX splits a path at its spaces, unless it is in quotes.
fn script(file: &Path) -> Result<String, String> {
    let path = file.display().to_string();
    if path.contains(['"', '\n', '\r']) {
        return Err("CubeMX cannot read a path with quotes. Rename the folder.".into());
    }
    Ok(format!("config load \"{path}\"\nproject generate\nexit\n"))
}

/// CubeMX always ends without an error. It says `OK` or `KO` for each command.
fn judge(output: &str) -> Result<(), String> {
    let answers = output.lines().map(str::trim);
    let answers: Vec<_> = answers.filter(|line| ["OK", "KO"].contains(line)).collect();
    match answers.as_slice() {
        ["OK", "OK"] => return Ok(()),
        ["KO", ..] => return Err("CubeMX could not read the .ioc file. Open it in CubeMX.".into()),
        _ => {}
    }
    let mut lines = output.lines().rev();
    let why = lines.find(|line| line.contains("[ERROR") || line.contains("Exception"));
    let why = why.map(|line| format!(" It said: {}", line.trim()));
    Err(format!(
        "CubeMX could not generate the code. Open the .ioc file in CubeMX, where it asks for \
         what is missing.{}",
        why.unwrap_or_default()
    ))
}

fn run(program: &Path, script: &str, is_cancelled: &dyn Fn() -> bool) -> Result<String, String> {
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let name = format!("blinkwright-cubemx-{}-{number}", std::process::id());
    let (input, log) = (
        env::temp_dir().join(format!("{name}.txt")),
        env::temp_dir().join(format!("{name}.log")),
    );
    let result = run_script(program, script, &input, &log, is_cancelled);
    fs::remove_file(input).ok();
    fs::remove_file(log).ok();
    result
}

fn run_script(
    program: &Path,
    script: &str,
    input: &Path,
    log: &Path,
    is_cancelled: &dyn Fn() -> bool,
) -> Result<String, String> {
    let fails = |error: std::io::Error| format!("STM32CubeMX does not start: {error}");
    fs::write(input, script).map_err(fails)?;
    // It writes more than fits into a pipe.
    let output = fs::File::create(log).map_err(fails)?;
    let errors = output.try_clone().map_err(fails)?;
    let mut child = Command::new(program)
        .arg("-q")
        .arg(input)
        .stdin(Stdio::null())
        .stdout(output)
        .stderr(errors)
        .spawn()
        .map_err(fails)?;
    let begin = Instant::now();
    while child.try_wait().map_err(fails)?.is_none() {
        let why = match begin.elapsed() > TIME_LIMIT {
            true => "CubeMX took more than three minutes. Open the .ioc file in CubeMX to see why.",
            false if is_cancelled() => "Cancelled. Some files may have been written.",
            false => {
                thread::sleep(CHECK);
                continue;
            }
        };
        child.kill().ok();
        child.wait().ok();
        return Err(why.into());
    }
    let text = fs::read(log).map_err(fails)?;
    Ok(String::from_utf8_lossy(&text).into_owned())
}

type Contents = BTreeMap<PathBuf, u64>;

/// CubeMX writes all files again, so only their content tells what changed.
fn contents(folder: &Path) -> Contents {
    let mut contents = Contents::new();
    let mut waiting = vec![folder.to_owned()];
    while let Some(next) = waiting.pop() {
        for entry in fs::read_dir(next).into_iter().flatten().flatten() {
            let (path, name) = (entry.path(), entry.file_name());
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() && !SKIPPED.iter().any(|skipped| name == *skipped) {
                waiting.push(path);
            } else if kind.is_file()
                && let (Ok(bytes), Ok(inside)) = (fs::read(&path), path.strip_prefix(folder))
            {
                let mut hasher = DefaultHasher::new();
                bytes.hash(&mut hasher);
                contents.insert(inside.to_owned(), hasher.finish());
            }
        }
    }
    contents
}

fn differences(before: &Contents, after: &Contents) -> Vec<String> {
    let new = after
        .iter()
        .filter(|(path, hash)| before.get(*path) != Some(hash));
    let gone = before.iter().filter(|(path, _)| !after.contains_key(*path));
    let mut names: Vec<_> = new
        .chain(gone)
        .map(|(path, _)| path.display().to_string())
        .collect();
    names.sort();
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_answers_of_cubemx() {
        assert_eq!(judge("[INFO] a\nOK\n[INFO] b\nOK\nBye bye"), Ok(()));
        assert!(
            judge("KO\nKO\nBye bye")
                .unwrap_err()
                .contains("read the .ioc")
        );
        let failed = judge("OK\n[ERROR] no package\nKO\n").unwrap_err();
        assert!(failed.contains("no package"), "{failed}");
        assert!(judge("").is_err());
        let quoted = script(Path::new("/my projects/a.ioc")).unwrap();
        assert!(quoted.starts_with("config load \"/my projects/a.ioc\"\n"));
        assert!(script(Path::new("/a\"b.ioc")).is_err());
    }

    #[test]
    fn refuses_a_name_that_opens_a_window_of_cubemx() {
        let check = |file: &str, toolchain: &str, name: &str| {
            let text = format!(
                "ProjectManager.ProjectName={name}\r\nProjectManager.TargetToolchain={toolchain}\r\n"
            );
            check_name(Path::new(file), &text)
        };
        assert_eq!(check("my-motor_2.ioc", "CMake", "my-motor_2"), Ok(()));
        assert_eq!(check("my motor.ioc", "EWARM", "my motor"), Ok(()));
        assert!(check("my motor.ioc", "CMake", "my motor").is_err());
        assert!(check("motor.ioc", "CMake", "my motor").is_err());
    }

    #[test]
    fn asks_for_a_missing_package() {
        let folder = env::temp_dir().join(format!("blinkwright-packs-{}", std::process::id()));
        fs::create_dir_all(folder.join("STM32Cube_FW_F4_V1.28.3")).unwrap();
        let check = |package: &str, latest: bool| {
            let text = format!(
                "ProjectManager.CustomerFirmwarePackage=\n\
                 ProjectManager.FirmwarePackage={package}\nProjectManager.LastFirmware={latest}\n"
            );
            check_package(&text, &folder)
        };
        assert_eq!(check("STM32Cube FW_F4 V1.28.3", false), Ok(()));
        assert_eq!(check("STM32Cube FW_F4 V1.25.0", true), Ok(()));
        let missing = check("STM32Cube FW_F4 V1.25.0", false).unwrap_err();
        assert!(missing.contains("needs STM32Cube FW_F4 V1.25.0"));
        assert!(check("STM32Cube FW_G0 V1.6.0", true).is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    /// `BLINKWRIGHT_IOC=/folder/with/ioc cargo test -p client cubemx -- --ignored`
    #[test]
    #[ignore = "needs STM32CubeMX, and changes the project that the variable names"]
    fn generates_a_project_again() {
        let folder = PathBuf::from(env::var_os("BLINKWRIGHT_IOC").expect("BLINKWRIGHT_IOC"));
        let first = generate(&folder, &|| false).unwrap();
        // Nothing has changed since then.
        let main = folder.join(if folder.join("Core").is_dir() {
            "Core/Src/main.c"
        } else {
            "Src/main.c"
        });
        let text = fs::read_to_string(&main).unwrap();
        fs::write(
            &main,
            text.replacen("HAL_Init();", "HAL_Init(); /* gone */", 1),
        )
        .unwrap();
        let second = generate(&folder, &|| false).unwrap();
        assert_eq!(first.file, second.file);
        assert_eq!(fs::read_to_string(&main).unwrap(), text);
        let name = main.strip_prefix(&folder).unwrap().display().to_string();
        assert!(second.changed.contains(&name), "{:?}", second.changed);
    }
}
