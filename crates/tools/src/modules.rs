//! Zephyr consists of many modules, and an installation can leave some out.
//! This finds those that a project needs, and lets west get them.

use std::{
    cell::OnceCell,
    collections::{BTreeSet, HashMap},
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde::{Deserialize, Serialize};

use crate::{frameworks, install, platforms, program, search_path_for_builds, zephyr_workspace};

/// What the last build of a project missed, one name in a line. Some modules
/// are needed only by other options, which only Kconfig can tell.
const NOTED: &str = "blinkwright-modules.txt";

/// What an installation has begun, in the workspace. It stays there only if
/// Blinkwright was killed: the folders look installed then, but may be empty.
const BEGUN: &str = ".west/blinkwright-modules.toml";

#[derive(Default, Serialize, Deserialize)]
struct Begun {
    /// The configuration of west before.
    config: String,
    /// The folders that were not there before.
    folders: Vec<String>,
}

impl Begun {
    fn read(workspace: &Path) -> Option<Self> {
        let begun: Self = toml::from_str(&fs::read_to_string(workspace.join(BEGUN)).ok()?).ok()?;
        begun
            .folders
            .iter()
            .all(|path| is_inside(path))
            .then_some(begun)
    }

    fn write(&self, workspace: &Path) -> io::Result<()> {
        let text = toml::to_string(self).map_err(io::Error::other)?;
        storage::replace(&workspace.join(BEGUN), text)
    }

    /// Everything is as it was before, or an error tells what is left.
    fn undo(&self, workspace: &Path) -> io::Result<()> {
        let config = workspace.join(".west/config");
        let mut failed = Vec::new();
        if storage::replace(&config, &self.config).is_err() {
            failed.push(config);
        }
        for path in self.folders.iter().map(|path| workspace.join(path)) {
            if let Err(error) = fs::remove_dir_all(&path)
                && error.kind() != io::ErrorKind::NotFound
            {
                failed.push(path);
            }
        }
        if failed.is_empty() {
            return finished(workspace);
        }
        let paths: Vec<_> = failed.iter().map(|p| p.display().to_string()).collect();
        Err(io::Error::other(format!(
            "Could not undo the installation. Check {} before retrying.",
            paths.join(", ")
        )))
    }
}

fn finished(workspace: &Path) -> io::Result<()> {
    match fs::remove_file(workspace.join(BEGUN)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Whether a path of `west.yml` stays below the workspace.
fn is_inside(path: &str) -> bool {
    let is_name = |part| matches!(part, std::path::Component::Normal(_));
    !path.is_empty() && Path::new(path).components().all(is_name)
}

/// A short-lived index. A new check sees a changed SDK, and a check that
/// never looks for a module never opens the manifest.
pub struct ModuleIndex<'a> {
    workspace: &'a Path,
    paths: OnceCell<HashMap<String, String>>,
    begun: OnceCell<Vec<String>>,
}

impl<'a> ModuleIndex<'a> {
    pub fn new(workspace: &'a Path) -> Self {
        Self {
            workspace,
            paths: OnceCell::new(),
            begun: OnceCell::new(),
        }
    }

    fn path(&self, name: &str) -> Option<&str> {
        let paths = self.paths.get_or_init(|| {
            let text =
                fs::read_to_string(self.workspace.join("zephyr/west.yml")).unwrap_or_default();
            index(&text)
        });
        paths.get(name).map(String::as_str)
    }

    pub fn missing(&self, name: &str) -> bool {
        self.path(name)
            .is_some_and(|path| !self.workspace.join(path).is_dir() || self.has_begun(path))
    }

    /// Its folder is there, but the installation never came to its end.
    fn has_begun(&self, path: &str) -> bool {
        let begun = self
            .begun
            .get_or_init(|| Begun::read(self.workspace).unwrap_or_default().folders);
        begun.iter().any(|one| one == path)
    }
}

fn index(list: &str) -> HashMap<String, String> {
    let mut paths = HashMap::new();
    for item in crate::west_manifest::projects(list) {
        if !item.name.is_empty() && !item.path.is_empty() {
            paths
                .entry(item.name.to_owned())
                .or_insert_with(|| item.path.to_owned());
        }
    }
    paths
}

pub fn module_path(workspace: &Path, name: &str) -> Option<String> {
    ModuleIndex::new(workspace).path(name).map(str::to_owned)
}

pub fn is_missing_module(workspace: &Path, name: &str) -> bool {
    ModuleIndex::new(workspace).missing(name)
}

/// Writes down what a build missed. An empty list removes the note.
pub fn note_missing_modules(folder: &Path, names: &[String]) {
    let build = crate::output_folder(folder);
    let note = build.join(NOTED);
    if names.is_empty() {
        fs::remove_file(note).ok();
    } else if build.is_dir() {
        // Without the note, the messages of the build still tell it.
        fs::write(note, names.join("\n")).ok();
    }
}

/// The modules that this project needs and that are not installed: those whose
/// options it switches on, and those that its last build missed.
pub fn missing_modules(folder: &Path, workspace: &Path) -> Vec<String> {
    let noted = fs::read_to_string(crate::output_folder(folder).join(NOTED)).unwrap_or_default();
    let mut names: BTreeSet<String> = noted.lines().map(str::to_owned).collect();
    let index = ModuleIndex::new(workspace);
    let wanted = switched_on(folder);
    let modules = fs::read_dir(workspace.join("zephyr/modules"));
    for module in modules.into_iter().flatten().flatten() {
        // A folder for each, or for some only a file such as `Kconfig.mcuboot`.
        let name = module.file_name().to_string_lossy().into_owned();
        let name = name.strip_prefix("Kconfig.").unwrap_or(&name).to_owned();
        // Only a few are missing, and reading all of them takes time.
        if !wanted.is_empty() && index.missing(&name) && defines(&module.path(), &wanted) {
            names.insert(name);
        }
    }
    // The bootloader is chosen in a file of its own.
    let sysbuild = fs::read_to_string(folder.join("sysbuild.conf")).unwrap_or_default();
    let mut lines = sysbuild.lines().map(str::trim);
    if lines.any(|line| line == "SB_CONFIG_BOOTLOADER_MCUBOOT=y") {
        names.insert("mcuboot".into());
    }
    names.retain(|name| index.missing(name));
    names.into_iter().collect()
}

/// The options that the files of a project set to `y`.
fn switched_on(folder: &Path) -> BTreeSet<String> {
    let boards = fs::read_dir(folder.join("boards")).into_iter().flatten();
    let boards = boards.flatten().map(|entry| entry.path());
    let boards = boards.filter(|path| path.extension().is_some_and(|end| end == "conf"));
    let files = [folder.join("prj.conf")].into_iter().chain(boards);
    let text: Vec<_> = files
        .filter_map(|path| fs::read_to_string(path).ok())
        .collect();
    let lines = text.iter().flat_map(|text| text.lines());
    lines
        .filter_map(|line| {
            let (name, value) = line.trim().strip_prefix("CONFIG_")?.split_once('=')?;
            (value.trim() == "y").then(|| name.to_owned())
        })
        .collect()
}

/// `module` is a folder with files of Kconfig, or such a file.
fn defines(module: &Path, wanted: &BTreeSet<String>) -> bool {
    let is_kconfig = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().starts_with("Kconfig")
    };
    let files = fs::read_dir(module).into_iter().flatten().flatten();
    let files = files.map(|file| file.path()).chain([module.to_owned()]);
    let mut files = files.filter(is_kconfig);
    files.any(|file| {
        let text = fs::read_to_string(file).unwrap_or_default();
        text.lines().any(|line| {
            let line = line.trim_start();
            let name = line
                .strip_prefix("config ")
                .or(line.strip_prefix("menuconfig "));
            name.is_some_and(|name| wanted.contains(name.trim()))
        })
    })
}

/// Use the same lock as replacement and removal of a managed SDK. A workspace
/// installed elsewhere need only be writable inside its own folder.
fn reserve_workspace(workspace: &Path, tools: Option<&Path>) -> io::Result<install::Installation> {
    let path = dunce::canonicalize(workspace)?;
    if let Some(tools) = tools.and_then(|folder| dunce::canonicalize(folder).ok())
        && path.parent() == Some(tools.as_path())
        && let Some(id) = path.file_name().and_then(|name| name.to_str())
    {
        return install::reserve(&tools, id);
    }
    install::reserve(&path.join(".west"), "blinkwright-modules")
}

/// Lets west get these modules for the Zephyr that builds this project.
pub fn install_modules(
    folder: &Path,
    names: &[String],
    mut go_on: impl FnMut() -> bool,
) -> io::Result<()> {
    let workspace =
        zephyr_workspace(folder).ok_or_else(|| io::Error::other("Zephyr was not found"))?;
    if let Some(name) = names.iter().find(|name| !is_name(name)) {
        return Err(io::Error::other(format!("{name} is no name of a module")));
    }
    if names.is_empty() {
        return Ok(());
    }
    let _installation = reserve_workspace(&workspace, install::tools_folder().as_deref())?;
    if let Some(begun) = Begun::read(&workspace) {
        begun.undo(&workspace)?;
    }
    let index = ModuleIndex::new(&workspace);
    let mut new = Vec::new();
    for name in names {
        let path = index.path(name);
        let path = path.ok_or_else(|| {
            io::Error::other(format!("This version of Zephyr has no module {name}"))
        })?;
        if !is_inside(path) {
            return Err(io::Error::other(format!(
                "Check the path of {name} in zephyr/west.yml"
            )));
        }
        if !workspace.join(path).try_exists()? {
            new.push(path.to_owned());
        }
    }
    let pins = match crate::build_zephyr(folder) {
        Some(id) => crate::lock::constraints(folder, &id)?,
        None => None,
    };
    let environment = frameworks::zephyr(folder, None)?;
    let command = |name: &str| {
        let own = environment
            .folders
            .iter()
            .map(|folder| program(folder, name));
        let own = own.into_iter().find(|path| path.is_file());
        let mut command = Command::new(own.unwrap_or_else(|| PathBuf::from(name)));
        environment.apply(&mut command, search_path_for_builds(None));
        if name == "python"
            && let Some(file) = &pins
        {
            command.env("PIP_CONSTRAINT", file.path());
        }
        command
            .current_dir(&workspace)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("PIP_DISABLE_PIP_VERSION_CHECK", "1")
            .stdin(Stdio::null());
        command
    };
    let log = workspace.join(".west/blinkwright-modules.log");
    let mut run = |command: &mut Command| platforms::run(command, &log, &mut go_on);
    let result = update(&workspace, names, new, command, &mut run);
    fs::remove_file(&log).ok();
    result
}

fn update(
    workspace: &Path,
    names: &[String],
    new: Vec<String>,
    command: impl Fn(&str) -> Command,
    mut run: impl FnMut(&mut Command) -> io::Result<()>,
) -> io::Result<()> {
    let begun = Begun {
        config: fs::read_to_string(workspace.join(".west/config"))?,
        folders: new,
    };
    // A folder left behind would be mistaken for an installed module.
    begun.write(workspace)?;
    let result = (|| {
        // Without this, west gets the parts but does not use them.
        if let Some(filter) = filter(&begun.config, names) {
            let mut west = command("west");
            run(west.args(["config", "manifest.project-filter", "--", &filter]))?;
        }
        let mut west = command("west");
        run(west
            .args(["update", "--narrow", "-o=--depth=1"])
            .args(names))?;
        // MCUboot signs programs with a script that needs more of Python.
        for path in &begun.folders {
            let list = workspace.join(path).join("scripts/requirements.txt");
            if list.is_file() {
                let mut python = command("python");
                run(python.args(["-m", "pip", "install", "-q", "-r"]).arg(list))?;
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => finished(workspace),
        Err(why) => match begun.undo(workspace) {
            Ok(()) => Err(why),
            Err(left) => Err(io::Error::other(format!("{why}. {left}"))),
        },
    }
}

/// The rule of west that chooses modules, with these added. `None` if there is
/// no rule, because all are used then.
fn filter(config: &str, names: &[String]) -> Option<String> {
    let mut lines = config.lines().filter_map(|line| line.split_once('='));
    let (_, filter) = lines.find(|(key, _)| key.trim() == "project-filter")?;
    let names = names.iter().map(|name| format!(",+{name}"));
    Some(format!("{}{}", filter.trim(), names.collect::<String>()))
}

/// It becomes part of a command and of a rule of west.
fn is_name(name: &str) -> bool {
    let is_letter = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
    !name.is_empty() && !name.starts_with('-') && name.bytes().all(is_letter)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    fn write(root: &Path, name: &str, text: &str) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
    }

    #[test]
    fn one_manifest_read_per_check_even_for_many_modules() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("zephyr/west.yml");
        let text = (0..1000)
            .map(|i| format!("- name: module{i}\n  path: modules/{i}\n"))
            .collect::<String>();
        write(root.path(), "zephyr/west.yml", &text);
        let index = ModuleIndex::new(root.path());
        let start = std::time::Instant::now();
        assert_eq!(index.path("module0"), Some("modules/0"));
        fs::remove_file(file).unwrap();
        for i in 1..1000 {
            assert_eq!(
                index.path(&format!("module{i}")),
                Some(format!("modules/{i}").as_str())
            );
        }
        eprintln!("Index and 1000 module lookups took {:?}", start.elapsed());
        assert!(!ModuleIndex::new(root.path()).missing("module0"));
    }

    #[test]
    fn finds_the_modules_that_a_project_needs() {
        let root = env::temp_dir().join(format!("blinkwright-modules-{}", std::process::id()));
        let list = "    - name: segger\n      path: modules/debug/segger\n\
                    \x20   - name: littlefs\n      path: modules/fs/littlefs\n\
                    \x20   - name: mbedtls\n      path: modules/crypto/mbedtls\n\
                    \x20   - name: mcuboot\n      path: bootloader/mcuboot\n";
        write(&root, "zephyr/west.yml", list);
        write(
            &root,
            "zephyr/modules/segger/Kconfig",
            "config USE_SEGGER_RTT\n\tbool\n",
        );
        write(&root, "zephyr/modules/littlefs/Kconfig", "config LFS\n");
        write(
            &root,
            "zephyr/modules/other/Kconfig",
            "config USE_SEGGER_RTT\n",
        );
        let app = root.join("app");
        write(
            &app,
            "prj.conf",
            "CONFIG_USE_SEGGER_RTT=y\n# CONFIG_LFS=y\nCONFIG_LFS=n\n",
        );
        assert_eq!(missing_modules(&app, &root), ["segger"]);

        write(
            &root,
            "zephyr/modules/Kconfig.littlefs",
            "menuconfig FILES\n",
        );
        write(&app, "boards/one.conf", "CONFIG_FILES=y\n");
        assert_eq!(missing_modules(&app, &root), ["littlefs", "segger"]);
        fs::remove_dir_all(app.join("boards")).unwrap();

        // What only the build could tell.
        write(&app, "build/CMakeCache.txt", "");
        note_missing_modules(&app, &["mbedtls".into(), "unknown".into()]);
        assert_eq!(missing_modules(&app, &root), ["mbedtls", "segger"]);
        fs::create_dir_all(root.join("modules/debug/segger")).unwrap();
        assert_eq!(missing_modules(&app, &root), ["mbedtls"]);
        note_missing_modules(&app, &[]);
        assert!(missing_modules(&app, &root).is_empty());
        write(&app, "sysbuild.conf", "SB_CONFIG_BOOTLOADER_MCUBOOT=y\n");
        assert_eq!(missing_modules(&app, &root), ["mcuboot"]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn two_projects_cannot_install_modules_into_the_same_workspace_at_once() {
        let root = env::temp_dir().join(format!("blinkwright-module-lock-{}", std::process::id()));
        write(&root, ".west/config", "[manifest]\n");
        write(
            &root,
            "zephyr/VERSION",
            "VERSION_MAJOR = 4\nVERSION_MINOR = 5\nPATCHLEVEL = 1\n",
        );
        let busy = crate::install::reserve(&root.join(".west"), "blinkwright-modules").unwrap();
        let install = || install_modules(&root, &["absent".into()], || true).unwrap_err();
        assert!(install().to_string().contains("being installed"));
        drop(busy);
        assert!(install().to_string().contains("no module"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn managed_modules_share_the_lock_for_replacing_the_sdk() {
        let tools = env::temp_dir().join(format!("blinkwright-sdk-lock-{}", std::process::id()));
        let workspace = tools.join("ncs-3.4.3");
        write(&workspace, ".west/config", "");
        let busy = reserve_workspace(&workspace, Some(&tools)).unwrap();
        assert!(install::reserve(&tools, "ncs-3.4.3").is_err());
        drop(busy);
        install::reserve(&tools, "ncs-3.4.3").unwrap();
        fs::remove_dir_all(tools).unwrap();
    }

    #[test]
    fn cancelling_west_restores_the_filter_and_removes_only_new_modules() {
        let root = env::temp_dir().join(format!("blinkwright-undo-{}", std::process::id()));
        let config = "[manifest]\nproject-filter = -.*,+old\n";
        write(&root, ".west/config", config);
        write(&root, "modules/old/keep", "original");
        let new = root.join("modules/new");
        let result = update(
            &root,
            &["new".into()],
            vec!["modules/new".into()],
            |name| Command::new(name),
            |command| {
                if command.get_args().next().unwrap() == "config" {
                    write(&root, ".west/config", "changed");
                    return Ok(());
                }
                write(&root, "modules/new/part", "incomplete");
                Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"))
            },
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert_eq!(
            fs::read_to_string(root.join(".west/config")).unwrap(),
            config
        );
        assert!(!new.exists());
        assert_eq!(
            fs::read_to_string(root.join("modules/old/keep")).unwrap(),
            "original"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_killed_installation_is_missing_and_begins_anew() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let config = "[manifest]\nproject-filter = -.*\n";
        write(root, ".west/config", config);
        write(
            root,
            "zephyr/west.yml",
            "- name: new\n  path: modules/new\n- name: old\n  path: modules/old\n",
        );
        write(root, "modules/old/keep", "original");
        // Nothing after this line runs if Blinkwright is killed here.
        let killed = std::panic::AssertUnwindSafe(|| {
            update(
                root,
                &["new".into()],
                vec!["modules/new".into()],
                |name| Command::new(name),
                |command| {
                    if command.get_args().next().unwrap() == "config" {
                        write(root, ".west/config", "changed");
                        return Ok(());
                    }
                    write(root, "modules/new/.git/HEAD", "ref: refs/heads/main");
                    panic!("killed")
                },
            )
        });
        assert!(std::panic::catch_unwind(killed).is_err());
        assert!(root.join("modules/new").is_dir());
        assert!(is_missing_module(root, "new") && !is_missing_module(root, "old"));

        Begun::read(root).unwrap().undo(root).unwrap();
        assert!(!root.join("modules/new").exists() && Begun::read(root).is_none());
        let text = |name: &str| fs::read_to_string(root.join(name)).unwrap();
        assert_eq!(text(".west/config"), config);
        assert_eq!(text("modules/old/keep"), "original");

        let bring = |_: &mut Command| {
            fs::create_dir_all(root.join("modules/new")).unwrap();
            Ok(())
        };
        let new = vec!["modules/new".into()];
        update(root, &["new".into()], new, |name| Command::new(name), bring).unwrap();
        assert!(!is_missing_module(root, "new"));
    }

    #[test]
    fn only_folders_of_the_workspace_are_removed() {
        let root = tempfile::tempdir().unwrap();
        for path in ["../other", "/other", "", "."] {
            let begun = Begun {
                config: String::new(),
                folders: vec![path.into()],
            };
            write(root.path(), BEGUN, &toml::to_string(&begun).unwrap());
            assert!(Begun::read(root.path()).is_none(), "{path:?}");
        }
    }

    #[test]
    fn extends_the_rule_of_west() {
        let names = ["segger".to_owned(), "mcuboot".to_owned()];
        let config = "[manifest]\npath = zephyr\nproject-filter = -.*,+cmsis\n";
        assert_eq!(
            filter(config, &names).as_deref(),
            Some("-.*,+cmsis,+segger,+mcuboot")
        );
        assert_eq!(filter("[manifest]\npath = zephyr\n", &names), None);
        assert!(is_name("hal_rpi_pico") && !is_name("--all") && !is_name("a;b"));
    }
}
