//! What a project that is open needs, whichever tool made it, and what of it is
//! missing. Nothing is started or changed here.

use std::{fs, path::Path};

use project::{Project, System};
use serde::Serialize;
use tools::Tool;

use crate::{
    sdk,
    setup::{self, Check, Setup},
};

#[derive(Debug, Default, Serialize)]
pub struct Needs {
    /// `Zephyr`, `STM32CubeIDE` or another tool. Empty if nothing tells it.
    pub made_with: String,
    pub checks: Vec<Check>,
    /// What to do before the parts of the list matter.
    pub first: Option<String>,
    /// The same on the command line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_command: Option<&'static str>,
}

impl Needs {
    /// Whether one button can install something.
    pub fn can_install(&self) -> bool {
        let mut checks = self.checks.iter();
        checks.any(|check| check.package.is_some() || check.setup.is_some())
    }

    /// The parts without which the project cannot be built.
    pub fn missing(&self) -> impl Iterator<Item = &Check> {
        self.checks.iter().filter(|check| check.is_missing())
    }
}

/// With the compiler of the settings.
pub fn needs(folder: &Path) -> Needs {
    inspect(folder, setup::compiler().as_deref())
}

pub fn inspect(folder: &Path, compiler: Option<&Path>) -> Needs {
    let project = Project::load(folder).unwrap_or_default().with_profile();
    match project::system(folder) {
        System::Zephyr => zephyr(folder, &project, compiler),
        System::EspIdf => {
            let chip = match project.target.chip.is_empty() {
                true => project::suggest_chip(folder).unwrap_or_default(),
                false => project.target.chip.clone(),
            };
            let known = project::ESP_CHIPS.into_iter();
            let mut known = known.filter(|name| name.eq_ignore_ascii_case(&chip));
            let mut checks = setup::esp_idf(known.next().unwrap_or("ESP32"));
            if project.debug.probe != "emulator" {
                checks.extend(setup::rights(setup::ESPRESSIF));
            } else if Tool::EspEmulator.is_for_this_system() {
                checks.push(Check::host(Tool::EspEmulator, "debug", None));
            }
            Needs {
                made_with: "ESP-IDF".into(),
                checks,
                ..Needs::default()
            }
        }
        System::Pico => Needs {
            made_with: "Pico SDK".into(),
            checks: setup::pico(compiler),
            ..Needs::default()
        },
        System::Other => other(folder, &project, compiler),
    }
}

fn zephyr(folder: &Path, project: &Project, compiler: Option<&Path>) -> Needs {
    let versions = sdk::versions(folder);
    let workspace = tools::zephyr_workspace(folder);
    let mut checks = match &workspace {
        Some(workspace) => {
            let mut checks = match &project.target.board {
                board if board.is_empty() => setup::zephyr(folder, compiler),
                board => {
                    let mut boards = setup::zephyr_boards(folder).into_iter();
                    match boards.find(|one| one.id == *board) {
                        Some(board) => setup::inspect_board(folder, &board, compiler),
                        None => setup::zephyr(folder, compiler),
                    }
                }
            };
            let builds_riscv = tools::zephyr(folder, compiler)
                .is_ok_and(|zephyr| tools::zephyr_builds_for(&zephyr, "riscv"));
            let is_told = |check: &Check| check.name == Tool::ZephyrCompilers.name();
            if tools::needs_riscv(folder) && !builds_riscv && !checks.iter().any(is_told) {
                checks.extend(setup::riscv(folder));
            }
            let modules = tools::missing_modules(folder, workspace);
            for name in modules {
                if !checks.iter().any(|check| check.name == name) {
                    checks.push(setup::module(name));
                }
            }
            checks
        }
        // It brings west and the compiler, so these are no lines of their own.
        None => {
            let mut checks = setup::zephyr(folder, compiler);
            checks.remove(1);
            let wanted = versions.wanted.as_ref().or(versions.named.as_ref());
            if let Some(id) = wanted {
                checks[0] = version(id);
            }
            checks.extend(setup::for_installers(true));
            checks
        }
    };
    if let Some(used) = &versions.used {
        checks[0].name.clone_from(&used.name);
        checks[0].detected_version = None;
    }
    checks.push(setup::editor());
    // Any other version may do, so this one is only an advice.
    let named = versions.named.as_ref().filter(|id| {
        let is_used = versions.used.as_ref().is_some_and(|used| used.id == **id);
        workspace.is_some() && versions.wanted.is_none() && !is_used
    });
    let first = named.map(|id| {
        format!(
            "This project was made with {}. A newer version may need changes in the program. \
             Choose or install that version under Target.",
            tools::zephyr_name(id)
        )
    });
    // Only Nordic's SDK is named by such files.
    let used = versions.used.as_ref().map(|used| &used.id);
    let id = versions.named.as_ref().or(versions.wanted.as_ref());
    let id = id.or(used);
    let is_nordic = id.is_some_and(|id| id.starts_with("ncs-"));
    Needs {
        made_with: if is_nordic {
            "nRF Connect SDK"
        } else {
            "Zephyr"
        }
        .into(),
        checks,
        first_command: first.is_some().then_some("blinkwright sdk"),
        first,
    }
}

/// A version of Zephyr that the project asks for and that is not there.
fn version(id: &str) -> Check {
    let mut check = Check::sdk("", "build", false, "https://docs.nordicsemi.com");
    check.name = tools::zephyr_name(id);
    match sdk::installable(id) {
        Some(version) => check.setup = Some(Setup::Nordic(version.into())),
        None => {
            check.instructions = Some(
                "Blinkwright cannot install this version. Choose another one in Project settings → Target.",
            );
        }
    }
    check
}

/// Projects for CMake or make, and those of other tools.
fn other(folder: &Path, project: &Project, compiler: Option<&Path>) -> Needs {
    let has = |name: &str| folder.join(name).is_file();
    let host = |tool, role| Check::host(tool, role, compiler);
    let mut needs = Needs::default();
    let checks = &mut needs.checks;
    let imports = project::import::inspect(folder).unwrap_or_default();
    if has("CMakeLists.txt") {
        needs.made_with = if ends_with(folder, ".ioc") {
            "STM32CubeMX"
        } else if ends_with(folder, ".ioc2") {
            "STM32CubeMX2"
        } else {
            "CMake"
        }
        .into();
        let text = cmake(folder);
        match compiler_in(&text) {
            Some(tool) => checks.push(host(tool, "build")),
            None if text.contains("starm-clang") => checks.push(st_clang()),
            None => {}
        }
        checks.extend([host(Tool::Cmake, "build"), host(Tool::Ninja, "build")]);
        if !has("Drivers/package.xml") {
            checks.extend(cube(&text));
        }
    } else if project::makefile::file(folder).is_some()
        && !(needs_import(&imports) && !tools::is_in_path("make"))
    {
        needs.made_with = "a makefile".into();
        checks.extend([host(Tool::Compiler, "build"), make()]);
    } else if let Some(one) = imports.first() {
        let tool = one.tool.name();
        needs.made_with = tool.into();
        checks.extend([Tool::Compiler, Tool::Cmake, Tool::Ninja].map(|tool| host(tool, "build")));
        needs.first_command = one.builds().then_some("blinkwright import --write");
        needs.first = Some(match one.builds() {
            true if one.tool == project::import::Tool::Make => {
                "This computer has no `make`. Import the makefile first. That adds files for \
                 CMake, with which the project is built here."
                    .into()
            }
            true => format!(
                "Import the project of {tool} first. That adds files with which it is built here."
            ),
            false => {
                checks.clear();
                one.notes.join(" ")
            }
        });
    } else if ends_with(folder, ".ioc") {
        needs.made_with = "STM32CubeMX".into();
        needs.first = Some(
            "There is no code yet. Open the file .ioc in STM32CubeMX, choose CMake as the \
             toolchain in the Project Manager, and generate the code."
                .into(),
        );
        checks.push(host(Tool::CubeMx, "create"));
    } else {
        return needs;
    }
    needs.checks.extend(debuggers(folder, project));
    needs.checks.push(setup::editor());
    needs
}

/// Whether CMake, which Blinkwright installs, can take the place of make.
fn needs_import(imports: &[project::import::Candidate]) -> bool {
    imports.first().is_some_and(|one| one.builds())
}

fn make() -> Check {
    let link = "https://www.gnu.org/software/make/";
    let mut check = Check::sdk("make", "build", tools::is_in_path("make"), link);
    check.instructions = Some(match std::env::consts::OS {
        "macos" => "It comes with the Command Line Tools of Apple, which macOS offers to install.",
        "windows" => {
            "Windows has no make. Install one, for example with MSYS2, and add its folder to the \
             search path of Windows."
        }
        _ => "Install the package `make` of your Linux distribution.",
    });
    check
}

/// What writes and debugs the program, by the chosen probe and the chip.
fn debuggers(folder: &Path, project: &Project) -> Vec<Check> {
    let host = |tool, role| Check::host(tool, role, None);
    let probe = &project.debug.probe;
    let chip = match project.target.chip.is_empty() {
        true => project::suggest_chip(folder).unwrap_or_default(),
        false => project.target.chip.clone(),
    };
    if probe == "emulator" {
        return vec![host(Tool::Emulator, "debug")];
    }
    let mut list = Vec::new();
    if chip.starts_with("STM32") && !probe.starts_with("jlink") {
        list.push(host(Tool::StProgrammer, "ST-LINK flash"));
        if project.debug.share_probe {
            list.push(host(Tool::StlinkServer, "sharing"));
        }
        list.extend(setup::rights(setup::ST));
    }
    if !probe.starts_with("stlink") {
        list.push(host(Tool::JLink, "J-Link debug"));
    }
    list
}

fn ends_with(folder: &Path, end: &str) -> bool {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names = files.map(|file| file.file_name().to_string_lossy().into_owned());
    names.any(|name| name.ends_with(end))
}

/// The files that choose the compiler of a project for CMake.
fn cmake(folder: &Path) -> String {
    let mut text = String::new();
    for place in [folder.to_owned(), folder.join("cmake")] {
        let files = fs::read_dir(place).into_iter().flatten().flatten();
        for path in files.map(|file| file.path()) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let fits = name.ends_with(".cmake")
                || matches!(name.as_ref(), "CMakeLists.txt" | "CMakePresets.json");
            if fits {
                text += &fs::read_to_string(&path).unwrap_or_default();
            }
        }
    }
    text
}

/// CubeMX writes files for two compilers, and GCC is the one it uses first.
fn compiler_in(text: &str) -> Option<Tool> {
    if text.contains("arm-none-eabi") {
        return Some(Tool::Compiler);
    }
    (text.contains("clang") && !text.contains("starm-clang")).then_some(Tool::Llvm)
}

fn st_clang() -> Check {
    let link = "https://www.st.com/en/development-tools/stm32cubeclt.html";
    let found = tools::is_in_path("starm-clang");
    Check::sdk("ST's compiler starm-clang", "build", found, link)
}

/// The drivers of ST that a starter of Blinkwright copies at the first build.
fn cube(text: &str) -> Option<Check> {
    let starters = project::STARTERS.iter().chain(project::hal_starters());
    let cubes = starters.filter_map(|starter| starter.cube);
    let mut cubes = cubes.filter(|cube| {
        text.contains(&format!("STM32CUBE_{}_ROOT", cube.family)) && text.contains(cube.version)
    });
    cubes.next().map(Check::cube)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("blinkwright-needs-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn write(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn names(&self) -> (String, Vec<String>) {
            let needs = inspect(&self.0, None);
            let names = needs.checks.into_iter().map(|check| check.name);
            (needs.made_with, names.collect())
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn drivers_of_st_are_needed_only_until_the_project_has_them() {
        let folder = Folder::new("drivers");
        let made = project::create_project(&folder.0, "g0", "stm32g071rb-hal").unwrap();
        fs::remove_dir_all(made.join("Drivers")).ok();
        let needs = || {
            let checks = inspect(&made, None).checks.into_iter();
            checks.filter(|one| one.name.contains("CubeG0")).count()
        };
        assert_eq!(needs(), 1);
        fs::create_dir(made.join("Drivers")).unwrap();
        fs::write(made.join("Drivers/package.xml"), "").unwrap();
        assert_eq!(needs(), 0);
    }

    #[test]
    fn tells_what_a_project_of_another_tool_needs() {
        let folder = Folder::new("tools");
        assert_eq!(folder.names(), (String::new(), Vec::new()));

        folder.write("app.ioc", "Mcu.CPN=STM32F401RET6\n");
        let needs = inspect(&folder.0, None);
        assert!(needs.first.unwrap().contains("generate the code"));

        folder.write("CMakeLists.txt", "project(app C)\n");
        folder.write("cmake/gcc-arm-none-eabi.cmake", "set(P arm-none-eabi-)");
        folder.write("cmake/starm-clang.cmake", "set(P starm-)# clang");
        let (tool, names) = folder.names();
        assert_eq!(tool, "STM32CubeMX");
        assert_eq!(
            names[..3],
            [
                Tool::Compiler.name(),
                Tool::Cmake.name(),
                Tool::Ninja.name()
            ]
        );
    }

    #[test]
    fn asks_for_the_probe_that_was_chosen() {
        let folder = Folder::new("probe");
        folder.write("Makefile", "CC=arm-none-eabi-gcc\n");
        let set = |probe: &str| {
            let text = format!("[target]\nchip = \"STM32F401RE\"\n[debug]\nprobe = \"{probe}\"\n");
            folder.write("blinkwright.toml", &text);
            let (tool, names) = folder.names();
            assert_eq!(tool, "a makefile");
            assert_eq!(names.last().unwrap(), Tool::Clangd.name());
            // Depends on this computer.
            let rules = Tool::ProbeRules.name();
            names[2..names.len() - 1]
                .iter()
                .filter(|name| *name != rules)
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(set("stlink"), [Tool::StProgrammer.name()]);
        assert_eq!(set("jlink:1"), [Tool::JLink.name()]);
        assert_eq!(set("emulator"), [Tool::Emulator.name()]);
        assert_eq!(set("auto").len(), 2);
    }

    #[test]
    fn asks_for_the_version_and_the_modules_of_zephyr() {
        let folder = Folder::new("zephyr");
        let app = Folder(folder.0.join("app"));
        app.write("CMakeLists.txt", "find_package(Zephyr)\n");
        app.write("prj.conf", "CONFIG_USE_SEGGER_RTT=y\n");
        app.write("blinkwright.toml", "[build]\nzephyr = \"ncs-2.9.1\"\n");
        folder.write(".west/config", "");
        folder.write("zephyr/VERSION", "VERSION_MAJOR = 4\nVERSION_MINOR = 1\n");
        folder.write(
            "zephyr/west.yml",
            "- name: segger\n  path: modules/debug/segger\n",
        );
        folder.write("zephyr/modules/segger/Kconfig", "config USE_SEGGER_RTT\n");

        // Not there, unless this computer has it.
        let needs = inspect(&app.0, None);
        assert_eq!(needs.checks[0].name, "nRF Connect SDK 2.9.1");
        if !needs.checks[0].found {
            assert_eq!(needs.checks[0].setup, Some(Setup::Nordic("2.9.1".into())));
            assert!(needs.missing().count() >= 1);
        }

        app.write("blinkwright.toml", "");
        let needs = inspect(&app.0, None);
        assert_eq!(needs.made_with, "Zephyr");
        let module = needs.checks.iter().find(|check| check.name == "segger");
        let setup = Setup::Module("segger".into());
        assert_eq!(module.unwrap().setup, Some(setup));
    }
}
