//! The options of a Zephyr or ESP-IDF project, which both describe in the
//! language Kconfig. The library of the system itself reads them, so the result
//! is the same as in its own menu. The last build tells how to call it.

mod command;
mod lines;

use std::{
    env, fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use api::{Config, ConfigChange, ConfigEffect, ConfigEntry};
use project::{Project, System};
use serde::{Deserialize, Serialize};

use crate::{Error, Result, error};
use command::Menu;
use lines::Edit;

const SCRIPT: &str = include_str!("read.py");

#[derive(Serialize)]
struct Ask<'a> {
    #[serde(flatten)]
    menu: &'a Menu,
    build_info: Option<PathBuf>,
    changes: &'a [ConfigChange],
    search: &'a str,
    output: Option<&'a Path>,
}

#[derive(Deserialize)]
struct Answer {
    entries: Vec<ConfigEntry>,
    unavailable: Vec<ConfigEntry>,
    effects: Vec<ConfigEffect>,
    problems: Vec<String>,
    /// Those of the user, the last one counts.
    files: Vec<PathBuf>,
    edits: Vec<Edit>,
}

/// What to do, on a thread of its own.
pub(crate) struct Job {
    pub folder: PathBuf,
    pub project: Project,
    pub changes: Vec<ConfigChange>,
    pub search: String,
    pub saves: bool,
}

impl Job {
    /// Reads the options as they are with the changes, and saves these if asked.
    pub fn run(&self) -> Result<Config> {
        let system = project::system(&self.folder);
        if system == System::Other {
            return error("only projects of Zephyr and ESP-IDF have these options");
        }
        let build = build_folder(&self.folder, &self.project)?;
        let menu = command::read(&build)?;
        let answer = self.ask(&menu, &build, system, None)?;
        let place = self.place(&answer)?;
        if self.saves {
            if let Some(problem) = answer.problems.first() {
                return error(problem.clone());
            }
            match system {
                System::EspIdf => self.save_all(&menu, &build, &place)?,
                _ => self.save_lines(&answer.edits, &place)?,
            }
        }
        Ok(Config {
            file: shown(&self.folder, &place),
            entries: answer.entries,
            unavailable: answer.unavailable,
            effects: answer.effects,
            problems: answer.problems,
        })
    }

    fn ask(
        &self,
        menu: &Menu,
        build: &Path,
        system: System,
        output: Option<&Path>,
    ) -> Result<Answer> {
        let info = build.join("build_info.yml");
        let ask = Ask {
            menu,
            build_info: (system == System::Zephyr && info.is_file()).then_some(info),
            changes: &self.changes,
            search: &self.search,
            output,
        };
        let failed = |why: String| Error(format!("the options cannot be read: {why}"));
        let mut child = Command::new(&menu.python)
            .args(["-I", "-c", SCRIPT])
            .env("PYTHONUTF8", "1")
            .current_dir(build)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| failed(format!("{}: {e}", menu.python.display())))?;
        let question = serde_json::to_vec(&ask).map_err(|e| failed(e.to_string()))?;
        // It is read completely before anything is written back. If the
        // script ends early, its own message tells more.
        if let Some(mut input) = child.stdin.take() {
            input.write_all(&question).ok();
        }
        let output = child
            .wait_with_output()
            .map_err(|e| failed(e.to_string()))?;
        if !output.status.success() {
            let text = String::from_utf8_lossy(&output.stderr);
            let last = text.lines().rev().find(|line| !line.trim().is_empty());
            return Err(failed(format!(
                "{}. Build the project, then try again",
                last.unwrap_or("Python gave no reason").trim()
            )));
        }
        serde_json::from_slice(&output.stdout).map_err(|e| failed(e.to_string()))
    }

    /// The file of the project that keeps the options.
    fn place(&self, answer: &Answer) -> Result<PathBuf> {
        let mut own = answer.files.iter().filter(|file| self.is_own(file));
        let first = own.next().cloned();
        first.ok_or_else(|| {
            Error("the project has no file for its options, such as prj.conf. Add one".into())
        })
    }

    fn is_own(&self, file: &Path) -> bool {
        let real = |path: &Path| dunce::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        real(file).starts_with(real(&self.folder))
    }

    /// Changes only the lines of these options, and keeps the comments.
    fn save_lines(&self, edits: &[Edit], usual: &Path) -> Result<()> {
        let mut texts: Vec<(PathBuf, String)> = Vec::new();
        for edit in edits {
            let file = edit.file.as_deref().unwrap_or(usual);
            if !self.is_own(file) {
                return error(format!(
                    "CONFIG_{} is set in {}, outside of the project. Change it there",
                    edit.name,
                    file.display()
                ));
            }
            if !texts.iter().any(|(path, _)| path == file) {
                let text = fs::read_to_string(file).map_err(|e| broken(file, &e))?;
                texts.push((file.to_owned(), text));
            }
            if let Some((_, text)) = texts.iter_mut().find(|(path, _)| path == file) {
                *text = lines::apply(text, edit);
            }
        }
        for (file, text) in texts {
            storage::replace(&file, text).map_err(|e| broken(&file, &e))?;
        }
        Ok(())
    }

    /// ESP-IDF keeps all options in one file, which its library writes.
    fn save_all(&self, menu: &Menu, build: &Path, file: &Path) -> Result<()> {
        let new = env::temp_dir().join(format!("blinkwright-sdkconfig-{}", std::process::id()));
        let result = self
            .ask(menu, build, System::EspIdf, Some(&new))
            .and_then(|_| fs::read(&new).map_err(|e| broken(&new, &e)))
            .and_then(|text| storage::replace(file, text).map_err(|e| broken(file, &e)));
        fs::remove_file(&new).ok();
        result
    }
}

fn broken(file: &Path, error: &std::io::Error) -> Error {
    Error(format!("{}: {error}", file.display()))
}

fn shown(folder: &Path, file: &Path) -> String {
    let real = |path: &Path| dunce::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let (folder, file) = (real(folder), real(file));
    let inside = file.strip_prefix(&folder).unwrap_or(&file);
    inside.display().to_string()
}

/// The folder of the last build. With a bootloader, each program has its own.
fn build_folder(folder: &Path, project: &Project) -> Result<PathBuf> {
    let program = project::resolve_program(folder, project).ok().flatten();
    let above = program.iter().flat_map(|file| file.ancestors().skip(1));
    let usual = folder.join("build");
    above
        .take_while(|place| *place != folder)
        .chain([usual.as_path()])
        .find(|place| command::is_there(place))
        .map(Path::to_owned)
        .ok_or_else(|| Error("build the project once. Only then its options are known".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads a project of this repository. Needs its build.
    fn read(name: &str, changes: &[(&str, &str)], search: &str) -> Option<Config> {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware");
        let folder = dunce::canonicalize(folder.join(name)).unwrap();
        if !command::is_there(&folder.join("build")) {
            eprintln!("skipped: {name} was not built");
            return None;
        }
        let change = |(name, value): &(&str, &str)| ConfigChange {
            name: (*name).into(),
            value: (*value).into(),
        };
        let job = Job {
            project: Project::load(&folder).unwrap(),
            folder,
            changes: changes.iter().map(change).collect(),
            search: search.into(),
            saves: false,
        };
        Some(job.run().unwrap())
    }

    fn value<'a>(config: &'a Config, name: &str) -> Option<&'a str> {
        let mut all = config.entries.iter();
        all.find(|e| e.name == name).map(|e| e.value.as_str())
    }

    #[test]
    fn tries_changes_of_a_zephyr_project() {
        let Some(old) = read("zephyr", &[], "") else {
            return;
        };
        assert_eq!(old.file, "prj.conf");
        assert_eq!(value(&old, "EVENTS"), Some("y"));
        assert_eq!(value(&old, "SHELL_STACK_SIZE"), None);
        assert!(old.entries.iter().any(|e| e.name == "EVENTS" && e.own));
        assert!(
            old.entries
                .iter()
                .any(|e| e.name == "MAIN_STACK_SIZE" && !e.own)
        );

        let new = read("zephyr", &[("SHELL", "y")], "").unwrap();
        assert_eq!(value(&new, "SHELL"), Some("y"));
        assert!(value(&new, "SHELL_STACK_SIZE").is_some());
        assert!(new.problems.is_empty());

        let wrong = [("NOTHING", "y"), ("MAIN_STACK_SIZE", "much")];
        assert_eq!(read("zephyr", &wrong, "").unwrap().problems.len(), 2);
        let locked = read("zephyr", &[("SHELL_STACK_SIZE", "4096")], "shell_stack").unwrap();
        assert!(
            locked.problems[0].contains("needs SHELL"),
            "{:?}",
            locked.problems
        );
        let found = locked
            .unavailable
            .iter()
            .find(|e| e.name == "SHELL_STACK_SIZE");
        assert_eq!(found.unwrap().needs, ["SHELL"]);
    }

    #[test]
    fn tries_changes_of_an_esp_idf_project() {
        let Some(old) = read("esp-idf", &[], "") else {
            return;
        };
        assert_eq!(old.file, "sdkconfig");
        let rate = value(&old, "FREERTOS_HZ").unwrap();
        let other = if rate == "500" { "250" } else { "500" };
        let new = read("esp-idf", &[("FREERTOS_HZ", other)], "").unwrap();
        assert_eq!(value(&new, "FREERTOS_HZ"), Some(other));
        assert!(new.problems.is_empty());
        let wrong = read("esp-idf", &[("FREERTOS_HZ", "5000000")], "").unwrap();
        assert!(
            wrong.problems[0].contains("between"),
            "{:?}",
            wrong.problems
        );
    }
}
