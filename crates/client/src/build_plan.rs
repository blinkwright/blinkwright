//! What a build will run, before it runs: the programs of the user, the build
//! command, and how the compiler and the linker are called.
//!
//! It reads files that the last build left. Nothing is built or changed.
use project::{Project, System};
use serde::{Deserialize, Serialize};
use settings::hooks::{FailurePolicy, Hooks, Program, Stage};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::SystemTime,
};
use tools::Tool;

const CALLS: &str = "compile_commands.json";
const DATABASE_LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Before,
    Build,
    After,
}

/// A program that runs, in the order of the list.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Step {
    pub kind: Kind,
    pub command: String,
    #[serde(skip)]
    program: String,
    pub folder: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u32>,
    /// The build goes on with the next program of its stage if this one fails.
    pub may_fail: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Source {
    /// Relative to the project if it is inside.
    pub file: String,
    pub folder: PathBuf,
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// Folders that come first in the search path, and variables that are set.
    pub folders: Vec<PathBuf>,
    pub variables: Vec<(String, String)>,
    pub sources: Vec<Source>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// What is missing or may have changed since the last build.
    pub notes: Vec<String>,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Before => "Before the build",
            Self::Build => "Build",
            Self::After => "After the build",
        }
    }
}

/// The plan with the compiler that the user chose in the settings.
pub fn for_project(folder: &Path) -> Result<Plan, String> {
    let settings = settings::folder().map(|folder| folder.join("settings.toml"));
    let settings = settings.and_then(|path| settings::Settings::load(&path).ok());
    let compiler = settings.and_then(|settings| settings.tools.compiler);
    plan(folder, compiler.as_deref())
}

fn plan(folder: &Path, compiler: Option<&Path>) -> Result<Plan, String> {
    let project = Project::load(folder).map_err(|e| e.to_string())?;
    let command = project::build_command(folder, &project)
        .ok_or("No build command. Set one in Chip, Probe and Build Settings.")?;
    let hooks = Hooks::load(folder).map_err(|e| e.to_string())?;
    let mut steps = stage(folder, Kind::Before, &hooks.before);
    steps.push(Step {
        kind: Kind::Build,
        command,
        program: String::new(),
        folder: folder.to_owned(),
        timeout_seconds: None,
        may_fail: false,
    });
    steps.extend(stage(folder, Kind::After, &hooks.after));
    let mut plan = Plan {
        steps,
        folders: compiler
            .and_then(Path::parent)
            .map(Path::to_owned)
            .into_iter()
            .collect(),
        variables: Vec::new(),
        sources: Vec::new(),
        link: None,
        notes: Vec::new(),
    };
    plan.add_framework(folder, compiler);
    plan.add_compiler(folder, &project);
    Ok(plan)
}

fn stage(folder: &Path, kind: Kind, stage: &Stage) -> Vec<Step> {
    let step = |hook: Program| Step {
        kind,
        command: line(&hook.args),
        program: hook.args.first().cloned().unwrap_or_default(),
        folder: hook.directory(folder),
        timeout_seconds: Some(hook.timeout_seconds),
        may_fail: hook.on_failure == FailurePolicy::ContinueStage,
    };
    stage.programs().into_iter().map(step).collect()
}

/// Arguments as one line that a shell would split in the same way.
fn line(args: &[String]) -> String {
    let quoted = args.iter().map(|arg| {
        let plain = |c: char| c.is_alphanumeric() || "-_./:=,+@%\\".contains(c);
        if !arg.is_empty() && arg.chars().all(plain) {
            arg.clone()
        } else if cfg!(windows) {
            format!("\"{}\"", arg.replace('"', "\\\""))
        } else {
            format!("'{}'", arg.replace('\'', r"'\''"))
        }
    });
    quoted.collect::<Vec<_>>().join(" ")
}

impl Plan {
    /// Hooks belong to the user, and their arguments can hold secrets. An
    /// assistant gets only the program.
    pub fn hide_hook_arguments(&mut self) {
        for step in self.steps.iter_mut().filter(|s| s.kind != Kind::Build) {
            step.command = step.program.clone();
        }
    }

    fn add_framework(&mut self, folder: &Path, compiler: Option<&Path>) {
        match project::system(folder) {
            System::Zephyr => match tools::zephyr(folder, compiler) {
                Ok(environment) => {
                    self.folders.splice(0..0, environment.folders);
                    let text = |(name, value): (String, std::ffi::OsString)| {
                        (name, value.to_string_lossy().into_owned())
                    };
                    self.variables = environment.variables.into_iter().map(text).collect();
                }
                Err(why) => self.notes.push(why.to_string()),
            },
            // Its own script decides, which may take half a minute.
            System::EspIdf => self.notes.push(match tools::esp_idf() {
                Some(idf) => format!(
                    "The build also gets the variables of ESP-IDF in {}.",
                    idf.folder.display()
                ),
                None => "ESP-IDF was not found. Install it before you build.".into(),
            }),
            System::Pico => match tools::pico_sdk() {
                Some(sdk) => {
                    let environment = tools::pico(sdk);
                    self.folders.splice(0..0, environment.folders);
                    let text = |(name, value): (String, std::ffi::OsString)| {
                        (name, value.to_string_lossy().into_owned())
                    };
                    self.variables = environment.variables.into_iter().map(text).collect();
                }
                None => self.notes.push(tools::missing_pico_sdk().to_string()),
            },
            System::Other => {}
        }
    }

    fn add_compiler(&mut self, folder: &Path, project: &Project) {
        let program = project::resolve_program(folder, project).ok().flatten();
        let Some(build) = build_folder(folder, program.as_deref()) else {
            self.notes.push("Build once to see how the compiler and the linker are called. This needs a project with CMake or a makefile.".into());
            return;
        };
        match sources(folder, &build.join("compile_commands.json")) {
            Ok(sources) => self.sources = sources,
            Err(why) => self.notes.push(why),
        }
        self.link = program.and_then(|program| link(&build, &program));
        if changed_since(folder, &build) {
            self.notes.push("The build files changed after the last build, so these compiler calls may be old. Build to refresh them.".into());
        }
    }
}

pub(crate) fn build_folder(folder: &Path, program: Option<&Path>) -> Option<PathBuf> {
    match program {
        Some(program) => configured(folder, program),
        None => Some(tools::output_folder(folder)).filter(|build| is_build(build)),
    }
}

/// The folder that CMake made for this program. Another one could belong to
/// another profile.
fn configured(folder: &Path, program: &Path) -> Option<PathBuf> {
    program
        .ancestors()
        .skip(1)
        .take_while(|parent| parent.starts_with(folder) && *parent != folder)
        // The folder of a profile that was never built is not there yet.
        .take_while(|parent| parent.is_dir())
        .find(|parent| is_build(parent))
        .map(Path::to_owned)
        // A makefile can put the program beside its files.
        .or_else(|| {
            let is_make = project::makefile::file(folder).is_some();
            let build = folder.join("build");
            if !is_make || folder.join("CMakeLists.txt").is_file() {
                return None;
            }
            build.join(CALLS).is_file().then_some(build)
        })
}

/// Made by CMake, or by the engine for a makefile.
fn is_build(folder: &Path) -> bool {
    ["CMakeCache.txt", CALLS]
        .iter()
        .any(|name| folder.join(name).is_file())
}

fn changed(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

pub(crate) fn changed_since(folder: &Path, build: &Path) -> bool {
    let made = ["build.ninja", "Makefile", "compile_commands.json"];
    let made = made.iter().filter_map(|n| changed(&build.join(n))).max();
    [
        "CMakeLists.txt",
        "CMakePresets.json",
        "prj.conf",
        "Makefile",
    ]
    .iter()
    .filter_map(|name| changed(&folder.join(name)))
    .any(|time| made.is_some_and(|made| time > made))
}

#[derive(Deserialize)]
pub(crate) struct Entry {
    pub directory: PathBuf,
    pub file: PathBuf,
    pub command: Option<String>,
    pub arguments: Option<Vec<String>>,
}

/// How the last build called the compiler for each file.
pub(crate) fn entries(database: &Path) -> Result<Vec<Entry>, String> {
    let missing = || {
        "CMake wrote no compile_commands.json. Add set(CMAKE_EXPORT_COMPILE_COMMANDS ON) to CMakeLists.txt to see the compiler calls.".to_owned()
    };
    let size = fs::metadata(database).map_err(|_| missing())?.len();
    if size > DATABASE_LIMIT {
        return Err("compile_commands.json is too large.".into());
    }
    let text = fs::read_to_string(database).map_err(|_| missing())?;
    serde_json::from_str(&text)
        .map_err(|e| format!("Cannot read compile_commands.json ({e}). Build again."))
}

fn sources(folder: &Path, database: &Path) -> Result<Vec<Source>, String> {
    let entries = entries(database)?;
    let real = dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
    let mut sources: Vec<_> = entries
        .into_iter()
        .map(|entry| {
            let path = entry.directory.join(&entry.file);
            let short = path
                .strip_prefix(folder)
                .or_else(|_| path.strip_prefix(&real));
            Source {
                file: short.unwrap_or(&path).display().to_string(),
                folder: entry.directory,
                command: entry
                    .command
                    .unwrap_or_else(|| line(&entry.arguments.unwrap_or_default())),
            }
        })
        .collect();
    // The files of the project come before those of a framework.
    sources.sort_by_key(|s| (Path::new(&s.file).is_absolute(), s.file.clone()));
    Ok(sources)
}

/// Ninja knows the last command for a file. This only prints it.
fn link(build: &Path, program: &Path) -> Option<String> {
    if !build.join("build.ninja").is_file() {
        return None;
    }
    let target = program.strip_prefix(build).ok()?;
    let output = tools::background(tools::find(Tool::Ninja, None)?)
        .current_dir(build)
        .args(["-t", "commands", "-s"])
        .arg(target)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let text = without_frame(&text);
    (output.status.success() && !text.is_empty()).then(|| text.to_owned())
}

/// CMake begins and ends with a command that does nothing. On Windows it also
/// starts the shell: `C:\WINDOWS\system32\cmd.exe /C "cd . && … && cd ."`.
fn without_frame(text: &str) -> &str {
    let text = text.trim();
    let windows = text
        .split_once(r#"cmd.exe /C "cd . && "#)
        .and_then(|(_, rest)| {
            let rest = rest.strip_suffix('"')?.trim_end();
            rest.strip_suffix("&& cd .")
        });
    let text = windows.unwrap_or(text);
    text.trim_start_matches(": && ")
        .trim_end_matches("&& :")
        .trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let name = format!("blinkwright-plan-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn leaves_out_what_cmake_puts_around_the_linker() {
        for text in [
            ": && gcc a.o -o a.elf && :\n",
            "C:\\WINDOWS\\system32\\cmd.exe /C \"cd . && gcc a.o -o a.elf   && cd .\"\r\n",
            "gcc a.o -o a.elf",
        ] {
            assert_eq!(without_frame(text), "gcc a.o -o a.elf");
        }
    }

    #[test]
    fn shows_arguments_as_a_shell_reads_them() {
        let args = ["/bin/echo", "a b", "", "it's", "-DX=1"].map(String::from);
        if cfg!(windows) {
            return;
        }
        let line = line(&args);
        assert_eq!(line, r"/bin/echo 'a b' '' 'it'\''s' -DX=1");
    }

    #[test]
    fn a_profile_without_a_build_borrows_nothing() {
        let parent = folder("profile");
        let root = project::create_project(&parent, "test", "stm32f401cc").unwrap();
        let before = plan(&root, None).unwrap();
        assert_eq!(before.steps.len(), 1);
        assert!(before.steps[0].command.contains("--preset debug"));
        assert!(before.sources.is_empty() && before.notes[0].starts_with("Build once"));

        let write = |name: &str, text: &str| fs::write(root.join("build").join(name), text);
        fs::create_dir(root.join("build")).unwrap();
        write("CMakeCache.txt", "").unwrap();
        let entry = |file: &Path| serde_json::json!({"directory": root.join("build"), "file": file, "arguments": ["gcc", "-c", "a b.c"]});
        let list = serde_json::json!([
            entry(Path::new("/sdk/hal.c")),
            entry(&root.join("src/main.c"))
        ]);
        write("compile_commands.json", &list.to_string()).unwrap();
        let debug = plan(&root, None).unwrap();
        assert_eq!(
            debug.sources[0].file,
            Path::new("src/main.c").display().to_string()
        );
        assert_eq!(debug.sources.len(), 2);
        assert_eq!(debug.notes, Vec::<String>::new());

        project::select_build_profile(&root, "release", "build/release/firmware.elf").unwrap();
        let release = plan(&root, None).unwrap();
        assert!(release.steps[0].command.contains("--preset release"));
        assert!(release.sources.is_empty());
        fs::remove_dir_all(parent).unwrap();
    }
}
