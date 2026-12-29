//! Offline checks and explicit, versioned installs for the three project pickers.
//! Discovery never runs SDK scripts, including those in an unfamiliar workspace.
use project::{CubeChip, CubeTool, Starter, System};
use serde::Serialize;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};
use tools::{Tool, ZephyrBoard};

use crate::sdk::Choice;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Package {
    pub id: &'static str,
    pub tool: Tool,
    pub url: &'static str,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub sha256: &'static str,
    /// The files of a package that is put together from several.
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub parts: &'static [tools::Part],
    /// The user has to accept it before the download.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub licence: Option<&'static str>,
}

impl Package {
    pub fn new(tool: Tool, download: tools::Download) -> Self {
        Self {
            id: download.id(),
            tool,
            url: download.url,
            sha256: download.checksum(),
            parts: download.parts,
            licence: tools::licence(tool),
        }
    }
}

/// What the programs of a framework install, in place of a package.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Setup {
    /// This version of an SDK, such as `ncs-3.4.3`, which the project then uses.
    Sdk(String),
    /// This version of ST's drivers, beside the others.
    Drivers { family: String, version: String },
    /// This module, into the Zephyr that builds the project.
    Module(String),
}

impl Setup {
    pub fn name(&self) -> String {
        match self {
            Self::Sdk(id) => tools::zephyr_name(id),
            Self::Drivers { family, version } => format!("STM32Cube{family} {version}"),
            Self::Module(name) => format!("the part {name} of Zephyr"),
        }
    }

    /// Installs it for this project. `progress` gets a part of 100, or `None`
    /// while nobody knows it, and answers whether to go on.
    pub fn install(
        &self,
        folder: &Path,
        progress: impl Fn(Option<u64>) -> bool + Sync,
    ) -> Result<(), String> {
        let result = match self {
            Self::Sdk(id) => tools::install_project_sdk(folder, id, |bytes| {
                progress(Some((bytes * 100 / tools::SDK_SIZE).min(100)))
            })
            .map(drop),
            Self::Drivers { family, version } => {
                tools::install_own_cube(family, version, |bytes, all| {
                    progress(Some((bytes * 100 / all.max(1)).min(100)))
                })
                .map(drop)
            }
            Self::Module(name) => {
                tools::install_modules(folder, std::slice::from_ref(name), || progress(None))
            }
        };
        result.map_err(|why| format!("{}: {why}", self.name()))
    }
}

#[derive(Debug, Serialize)]
pub struct Check {
    /// Installs what is missing, if no package does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup: Option<Setup>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detected_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required_version: Option<String>,
    pub instructions: Option<&'static str>,
    pub package: Option<Package>,
    pub name: String,
    pub purpose: &'static str,
    pub found: bool,
    pub website: &'static str,
    pub download_bytes: Option<u64>,
    pub install: Option<&'static str>,
}

impl Check {
    pub(crate) fn host(tool: Tool, purpose: &'static str, compiler: Option<&Path>) -> Self {
        let custom = if tool == Tool::Compiler {
            compiler
        } else {
            None
        };
        let found = tools::find(tool, custom).is_some();
        // An installation takes the place of a chosen copy that is gone.
        let package = (!found).then(|| tools::download(tool)).flatten();
        let install = match (package, tool) {
            (Some(_), Tool::Compiler) => Some("blinkwright install compiler"),
            (Some(_), Tool::Cmake) => Some("blinkwright install cmake"),
            (Some(_), Tool::Ninja) => Some("blinkwright install ninja"),
            (Some(_), Tool::ZephyrCompilers) => Some("blinkwright install zephyr-compilers"),
            (Some(_), Tool::PicoTools) => Some("blinkwright install pico-tools"),
            (Some(_), Tool::EspEmulator) => Some("blinkwright install esp-emulator"),
            (Some(_), Tool::Clangd) => Some("blinkwright install clangd"),
            (Some(_), Tool::ProbeRules) => Some("blinkwright install probe-rules"),
            (Some(_), Tool::StProgrammer) => {
                Some("blinkwright install st-programmer --accept-licence")
            }
            (Some(_), Tool::StlinkServer) => {
                Some("blinkwright install stlink-server --accept-licence")
            }
            _ => None,
        };
        Self {
            setup: None,
            required_version: None,
            detected_version: None,
            instructions: if found || package.is_some() {
                None
            } else {
                match tool {
                    Tool::Emulator => Some(
                        "Install QEMU with Arm system emulation and make qemu-system-arm available on PATH.",
                    ),
                    // Only for Linux on Arm, ST has no package without a login.
                    Tool::StProgrammer => Some(
                        "For ST-LINK programming, get “Linux Arm” of STM32CubeProgrammer from ST, and install the package in it.",
                    ),
                    Tool::JLink => Some(
                        "For a J-Link probe, install the SEGGER J-Link Software and Documentation Pack.",
                    ),
                    _ => None,
                }
            },
            package: package.map(|download| Package::new(tool, download)),
            name: tool.name().into(),
            purpose,
            found,
            website: tool.website(),
            download_bytes: package.map(|p| p.size),
            install,
        }
    }

    pub(crate) fn sdk(
        name: &'static str,
        purpose: &'static str,
        found: bool,
        website: &'static str,
    ) -> Self {
        Self {
            setup: None,
            required_version: None,
            detected_version: None,
            package: None,
            instructions: None,
            name: name.into(),
            purpose,
            found,
            website,
            download_bytes: None,
            install: None,
        }
    }

    /// `version` can be another one than the recommended.
    pub fn cube(cube: project::Cube, version: &str) -> Self {
        let Some(package) = tools::cube_package(cube.family) else {
            return Self::sdk("", "build", true, "");
        };
        let tool = package.tool;
        let found = tools::cube_available(cube.family, version, cube.device);
        let mut check = Self::sdk(tool.name(), "build", found, tool.website());
        check.required_version = Some(version.to_owned());
        // The folder that the user names wins, so another one would not help.
        if std::env::var_os(package.variable).is_some_and(|value| !value.is_empty()) {
            check.instructions = (!found).then_some(package.wrong_variable);
        } else if !found && version == cube.version {
            check.offer(tool, package.command);
        } else if !found {
            check.setup = Some(Setup::Drivers {
                family: cube.family.into(),
                version: version.into(),
            });
        }
        check
    }

    /// Lets the user install what is missing.
    fn offer(&mut self, tool: Tool, command: &'static str) {
        if let Some(download) = tools::download(tool) {
            self.package = Some(Package::new(tool, download));
            self.download_bytes = Some(download.size);
            self.install = Some(command);
        }
    }

    /// For a sentence about it.
    pub fn full_name(&self) -> String {
        match &self.setup {
            Some(setup) => setup.name(),
            None => self.name.clone(),
        }
    }

    /// Whether the project cannot be made or built without it.
    pub fn is_missing(&self) -> bool {
        !self.found && ["build", "create"].contains(&self.purpose)
    }

    pub fn summary(&self) -> String {
        let state = if self.found { "Found" } else { "Missing" };
        let mut line = format!("{state} · {} ({})", self.name, self.purpose);
        if let Some(version) = self
            .detected_version
            .as_ref()
            .or(self.required_version.as_ref())
        {
            line.push_str(&format!(" · {version}"));
        }
        let size = self.download_bytes.filter(|size| *size > 0);
        if let (Some(size), Some(package)) = (size, self.package) {
            line.push_str(&format!(
                " · {} · {} MB",
                package.id,
                size.div_ceil(1_000_000)
            ));
        }
        line
    }
}

const ZEPHYR_GUIDE: &str =
    "https://docs.zephyrproject.org/latest/develop/getting_started/index.html";

/// USB vendors of the probes that a board has or needs.
pub(crate) const ST: &str = "0483";
pub(crate) const ESPRESSIF: &str = "303a";

/// The rules without which Linux keeps a probe of this vendor for itself.
pub(crate) fn rights(vendor: &str) -> Option<Check> {
    tools::needs_probe_rules(vendor).then(|| Check::host(Tool::ProbeRules, "rights", None))
}

/// Something for which a new project can be made, by the name that a user, a
/// script or an assistant gives.
pub enum Target {
    Starter(&'static Starter),
    Zephyr(Box<ZephyrBoard>),
}

/// Boards of ST, Raspberry Pi and Zephyr are all found in the same way.
pub fn target(folder: &Path, id: &str) -> Result<Target, String> {
    let why = match project::starter(id) {
        Ok(starter) => return Ok(Target::Starter(starter)),
        Err(why) => why,
    };
    let mut boards = all_zephyr_boards(folder).into_iter();
    let board = boards.find(|board| board.id == id);
    board
        .map(|board| Target::Zephyr(Box::new(board)))
        .ok_or(why)
}

impl Target {
    pub fn check(&self, folder: &Path) -> Vec<Check> {
        match self {
            Self::Starter(starter) => check(folder, starter),
            Self::Zephyr(board) => {
                let choices = crate::sdk::choices(folder, Some(board));
                let choice = choices.first();
                let compiler = compiler();
                choice.map_or_else(
                    || inspect_board(folder, board, compiler.as_deref()),
                    |one| inspect_choice(one, Some(board), compiler.as_deref()),
                )
            }
        }
    }

    /// The folder whose Zephyr gets the parts that are missing.
    pub fn place(&self, folder: &Path) -> PathBuf {
        let best = match self {
            Self::Starter(_) => None,
            Self::Zephyr(board) => crate::sdk::choices(folder, Some(board)).into_iter().next(),
        };
        best.and_then(|one| one.folder)
            .unwrap_or_else(|| folder.to_owned())
    }

    /// The starter that writes the project, and what the board adds to the
    /// options.
    pub fn complete(
        &self,
        folder: &Path,
        options: &mut project::Creation,
    ) -> Result<&'static Starter, String> {
        let named = options.zephyr_board.clone();
        let (starter, board) = match self {
            Self::Starter(starter) if starter.id == "zephyr" => {
                let mut boards = all_zephyr_boards(folder).into_iter();
                (*starter, boards.find(|board| board.id == named))
            }
            Self::Starter(starter) => {
                if let Some(cube) = starter.cube.filter(|_| !options.drivers.is_empty()) {
                    crate::drivers::check_version(cube.family, &options.drivers)?;
                }
                return Ok(starter);
            }
            Self::Zephyr(board) if named.is_empty() => {
                options.zephyr_board.clone_from(&board.id);
                options.blink |= board.has_led;
                (project::starter("zephyr")?, Some((**board).clone()))
            }
            Self::Zephyr(_) => return Err("Name only one board.".into()),
        };
        if let Some(board) = board {
            options.zephyr = crate::sdk::chosen(folder, &board, &options.zephyr)?;
        }
        Ok(starter)
    }
}

pub fn check(folder: &Path, starter: &Starter) -> Vec<Check> {
    inspect(folder, starter, compiler().as_deref())
}

/// The one that the user chose in the settings.
pub(crate) fn compiler() -> Option<std::path::PathBuf> {
    let settings = settings::folder()?.join("settings.toml");
    settings::Settings::load(&settings).ok()?.tools.compiler
}

/// Zephyr is put together with CMake, so everything else comes before it.
pub fn in_order(mut packages: Vec<Package>) -> Vec<Package> {
    packages.sort_by_key(|package| package.tool == Tool::Zephyr);
    packages
}

/// Accept only a package returned by a fresh check for this starter. A stale
/// plan must never turn into a reinstall or a download from a caller's URL.
pub fn install_package(
    folder: &Path,
    starter: &Starter,
    id: &str,
    accepted: bool,
    progress: impl FnMut(u64) -> bool,
) -> Result<(), String> {
    let package = check(folder, starter)
        .into_iter()
        .filter_map(|c| c.package)
        .find(|p| p.id == id)
        .ok_or("Package unavailable or already installed. Check the starter requirements again.")?;
    if let Some(why) = needs_the_user(package.tool) {
        return Err(why);
    }
    tools::install(package.tool, accepted, progress).map_err(|e| format!("{}: {e}", package.id))?;
    Ok(())
}

/// Why neither an assistant nor a script may install it: the system would ask
/// for the password of the user, who did not name this tool.
pub fn needs_the_user(tool: Tool) -> Option<String> {
    if !tool.may_ask_for_password() {
        return None;
    }
    let command = match tool {
        Tool::Clangd => "blinkwright install clangd",
        Tool::EspEmulator => "blinkwright install esp-emulator",
        Tool::ProbeRules => "blinkwright install probe-rules",
        _ => return None,
    };
    Some(format!(
        "{} was not installed, because Linux may ask for your password. Install it in Settings → \
         Tools, or with `{command}`",
        tool.name()
    ))
}

/// What a project needs that CubeMX creates.
pub fn inspect_chip(chip: &CubeChip, compiler: Option<&Path>) -> Vec<Check> {
    let host = |tool, role| Check::host(tool, role, compiler);
    let mut list = match chip.tool {
        CubeTool::CubeMx => vec![
            host(Tool::CubeMx, "create"),
            drivers(chip.family(), &tools::cube_packages()),
        ],
        // Only chips of installed families are offered.
        CubeTool::CubeMx2 => vec![host(Tool::CubeMx2, "create")],
    };
    list.push(host(Tool::Compiler, "build"));
    list.push(host(Tool::Cmake, "build"));
    list.push(host(Tool::Ninja, "build"));
    list.push(host(Tool::StProgrammer, "ST-LINK flash"));
    list.push(host(Tool::JLink, "J-Link alternative"));
    list.extend(rights(ST));
    list.push(editor());
    list
}

/// Only STM32CubeMX itself installs the packages that it uses. Without the one
/// for the family it creates no code.
fn drivers(family: &str, installed: &[String]) -> Check {
    let mut versions = installed
        .iter()
        .filter_map(|package| package.split_once(' '));
    let version = versions.find(|(name, _)| *name == family);
    let mut check = Check::sdk("", "create", version.is_some(), Tool::CubeMx.website());
    check.name = format!("STM32Cube{family}");
    check.detected_version = version.map(|(_, version)| version.to_owned());
    if version.is_none() {
        check.instructions = Some(
            "Open STM32CubeMX, choose Help → Manage embedded software packages, and install the newest version for this family.",
        );
    }
    check
}

/// All chips that a probe, a framework or a starter knows. Needs no engine.
pub fn chips(folder: &Path) -> Vec<api::ChipEntry> {
    engine::chips(folder)
}

/// The boards for which the installed Zephyr can build, those of the project first.
pub fn zephyr_boards(folder: &Path) -> Vec<ZephyrBoard> {
    let workspace = tools::zephyr_workspace(folder);
    workspace.map_or_else(Vec::new, |workspace| {
        let mut boards = tools::own_boards(folder, &workspace);
        boards.extend(tools::zephyr_boards(&workspace));
        boards
    })
}

/// The boards of all installed versions, those of the project first, and then
/// the ones for which Blinkwright can install an SDK. So a new computer shows the
/// same boards as any other.
pub fn all_zephyr_boards(folder: &Path) -> Vec<ZephyrBoard> {
    let installed = tools::zephyr_installations(folder);
    let mut boards = match tools::zephyr_workspace(folder) {
        Some(workspace) => tools::own_boards(folder, &workspace),
        None => Vec::new(),
    };
    let found = std::thread::scope(|threads| {
        let read = |one| threads.spawn(move || tools::zephyr_boards(one));
        let all: Vec<_> = installed.iter().map(|one| read(&one.folder)).collect();
        let all = all.into_iter().map(|one| one.join().unwrap_or_default());
        all.collect::<Vec<_>>()
    });
    let known = tools::known_boards().iter().map(|one| one.board.clone());
    let mut ids: HashSet<String> = boards.iter().map(|board| board.id.clone()).collect();
    let others = found.into_iter().flatten().chain(known);
    boards.extend(others.filter(|board| ids.insert(board.id.clone())));
    boards
}

/// Those that have all the words in their name, chip or manufacturer.
pub fn find_zephyr_boards(folder: &Path, words: &str) -> Vec<ZephyrBoard> {
    let words = words.to_lowercase();
    let mut boards = all_zephyr_boards(folder);
    boards.retain(|board| {
        let text = format!("{} {} {}", board.id, board.name, board.manufacturer).to_lowercase();
        words.split_whitespace().all(|word| text.contains(word))
    });
    boards
}

/// A line in the list of everything that a new project can be made for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FoundBoard {
    /// For `blinkwright new --board`, or `board` of the tool `create_project`.
    pub id: String,
    pub name: String,
    pub framework: &'static str,
}

/// Chips and boards of all manufacturers that have all the words, also those
/// whose SDK is not installed yet.
pub fn find_boards(folder: &Path, words: &str) -> Vec<FoundBoard> {
    let words = words.to_lowercase();
    let starters = project::starters().map(|one| {
        let maker = tools::maker_of(one.chip).unwrap_or_default();
        let text = format!("{} {} {} {maker}", one.id, one.label, one.framework);
        let name = format!("{} · {}", one.target_name(), one.hardware());
        (text, one.id.to_owned(), name, one.framework)
    });
    let boards = all_zephyr_boards(folder).into_iter().map(|one| {
        let text = format!("{} {} {} zephyr", one.id, one.name, one.manufacturer);
        let name = one.hardware();
        (text, one.id, name, "zephyr")
    });
    let fits = |text: &str| {
        let text = text.to_lowercase();
        words.split_whitespace().all(|word| text.contains(word))
    };
    starters
        .chain(boards)
        .filter(|(text, ..)| fits(text))
        .map(|(_, id, name, framework)| FoundBoard {
            id,
            name,
            framework,
        })
        .collect()
}

/// As [`inspect`], for one board of Zephyr. Its core can need a compiler that is
/// not there.
pub fn inspect_board(folder: &Path, board: &ZephyrBoard, compiler: Option<&Path>) -> Vec<Check> {
    let starter = project::starter("zephyr").expect("a starter for Zephyr");
    let mut list = inspect(folder, starter, compiler);
    let can_build = tools::zephyr(folder, compiler)
        .is_ok_and(|zephyr| tools::zephyr_builds_for(&zephyr, &board.architecture));
    if can_build {
        // Nothing is missing.
    } else if tools::is_small_core(&board.id) {
        list.extend(riscv(folder));
    } else if let Some(check) = list.get_mut(1).filter(|check| check.found) {
        check.found = false;
        check.instructions = Some(
            "The compiler here only builds for Arm. This core needs the Zephyr SDK with the toolchain for RISC-V or Xtensa.",
        );
    }
    let workspace = tools::zephyr_workspace(folder);
    let module = workspace.and_then(|zephyr| missing_drivers(&zephyr, &board.manufacturer));
    list.extend(module.map(self::module));
    list
}

/// As [`inspect_board`], with the version that was chosen for a new project.
pub fn inspect_choice(
    choice: &Choice,
    board: Option<&ZephyrBoard>,
    compiler: Option<&Path>,
) -> Vec<Check> {
    if let Some(folder) = &choice.folder {
        // The first installation that is found from its own folder is itself.
        let any = || project::starter("zephyr").expect("a starter for Zephyr");
        let mut list = match board {
            Some(board) => inspect_board(folder, board, compiler),
            None => inspect(folder, any(), compiler),
        };
        list[0].name.clone_from(&choice.name);
        list[0].detected_version = None;
        return list;
    }
    let sdk = version(&choice.id, false);
    // It brings west and the compiler.
    let host = |tool, role| Check::host(tool, role, compiler);
    let mut list = vec![
        sdk,
        host(Tool::Cmake, "build"),
        host(Tool::Ninja, "build"),
        host(Tool::JLink, "J-Link debug"),
    ];
    list.extend(for_installers(true));
    list.push(editor());
    list
}

/// A version of Zephyr that is not there.
pub(crate) fn version(id: &str, locked: bool) -> Check {
    let mut check = Check::sdk("", "build", false, ZEPHYR_GUIDE);
    check.name = tools::zephyr_name(id);
    if id.starts_with("ncs-") {
        check.website = "https://docs.nordicsemi.com";
    }
    if !locked && id == tools::ZEPHYR && tools::find(Tool::Zephyr, None).is_none() {
        // The package that everybody gets who does not choose.
        check.offer(Tool::Zephyr, "blinkwright install zephyr");
    } else if crate::sdk::installable(id) {
        check.setup = Some(Setup::Sdk(id.into()));
    } else {
        check.instructions = Some(
            "Blinkwright cannot install this version. Choose another one in Project settings → Target.",
        );
    }
    check
}

/// The compilers for a small RISC-V core beside an Arm one, if they are missing.
pub(crate) fn riscv(folder: &Path) -> Option<Check> {
    if tools::can_have_riscv(folder) {
        return None;
    }
    let mut check = Check::host(Tool::ZephyrCompilers, "build", None);
    check.found = false;
    let workspace = tools::zephyr_workspace(folder);
    if workspace.is_some_and(|workspace| tools::takes_compilers(&workspace)) {
        check.offer(
            Tool::ZephyrCompilers,
            "blinkwright install zephyr-compilers",
        );
    }
    check.instructions = check.package.is_none().then_some(
        "One core of this chip is a RISC-V. Install the Zephyr SDK with the toolchain for RISC-V, in the version that this Zephyr asks for.",
    );
    Some(check)
}

/// A module that Zephyr was installed without.
pub(crate) fn module(name: String) -> Check {
    let link = "https://docs.zephyrproject.org/latest/develop/modules.html";
    let mut check = Check::sdk("", "build", false, link);
    check.setup = Some(Setup::Module(name.clone()));
    check.name = name;
    check
}

/// What an installation of Zephyr or ESP-IDF needs of the computer.
pub(crate) fn for_installers(is_zephyr: bool) -> Vec<Check> {
    let python = match is_zephyr {
        true => "Python 3.12 or newer",
        false => "Python 3.10 or newer",
    };
    let git = Check::sdk("Git", "install", tools::has_git(), "https://git-scm.com");
    let link = "https://www.python.org/downloads";
    let python = Check::sdk(python, "install", tools::has_python(is_zephyr), link);
    let all = [is_zephyr.then_some(git), Some(python)];
    all.into_iter()
        .flatten()
        .filter(|check| !check.found)
        .collect()
}

/// Zephyr has the drivers of each manufacturer in a module of its own, and an
/// installation can leave some out. The build then fails without naming it.
fn missing_drivers(workspace: &Path, manufacturer: &str) -> Option<String> {
    const MODULES: [(&str, &str); 14] = [
        ("Ambiq", "ambiq"),
        ("Analog Devices", "adi"),
        ("Espressif", "espressif"),
        ("GigaDevice", "gigadevice"),
        ("Infineon", "infineon"),
        ("NXP", "nxp"),
        ("Nordic Semiconductor", "nordic"),
        ("Nuvoton", "nuvoton"),
        ("Raspberry Pi", "rpi_pico"),
        ("Renesas", "renesas"),
        ("STMicroelectronics", "stm32"),
        ("Silicon Labs", "silabs"),
        ("Texas Instruments", "ti"),
        ("WCH", "wch"),
    ];
    let (_, name) = MODULES.iter().find(|(maker, _)| *maker == manufacturer)?;
    let place = format!("modules/hal/{name}");
    let known = std::fs::read_to_string(workspace.join("zephyr/west.yml")).ok()?;
    let is_known = known
        .lines()
        .any(|line| line.trim().strip_prefix("path: ") == Some(&place));
    (is_known && !workspace.join(place).is_dir()).then(|| format!("hal_{name}"))
}

pub fn inspect(folder: &Path, starter: &Starter, compiler: Option<&Path>) -> Vec<Check> {
    let mut list = match starter.system() {
        System::Other => bare(starter, compiler),
        System::Zephyr => zephyr(folder, compiler),
        System::Pico => pico(compiler),
        System::EspIdf => {
            let mut list = esp_idf(starter.chip);
            list.extend(rights(ESPRESSIF));
            return list;
        }
    };
    list.push(editor());
    list
}

/// Without it, the editor suggests nothing and shows no errors. A computer that
/// has nothing yet lacks it too. ESP-IDF brings its own.
pub(crate) fn editor() -> Check {
    Check::host(Tool::Clangd, "editor", None)
}

fn bare(starter: &Starter, compiler: Option<&Path>) -> Vec<Check> {
    let host = |tool, role| Check::host(tool, role, compiler);
    let mut list = Vec::new();
    list.push(host(Tool::Compiler, "build"));
    list.push(host(Tool::Cmake, "build"));
    list.push(host(Tool::Ninja, "build"));
    if let Some(cube) = starter.cube {
        list.push(Check::cube(cube, cube.version));
    }
    if starter.emulated() {
        list.push(host(Tool::Emulator, "debug"));
    } else {
        list.push(host(Tool::StProgrammer, "ST-LINK flash"));
        list.push(host(Tool::JLink, "J-Link alternative"));
        list.extend(rights(ST));
    }
    list
}

pub(crate) fn zephyr(folder: &Path, compiler: Option<&Path>) -> Vec<Check> {
    let host = |tool, role| Check::host(tool, role, compiler);
    let mut list = Vec::new();
    const GUIDE: &str = ZEPHYR_GUIDE;
    let workspace = tools::zephyr_workspace(folder);
    list.push(Check::sdk(
        "Zephyr workspace",
        "build",
        workspace.is_some(),
        GUIDE,
    ));
    list[0].detected_version = workspace.as_deref().and_then(tools::zephyr_version);
    list.push(Check::sdk(
        "west and toolchain",
        "build",
        tools::zephyr(folder, compiler).is_ok(),
        GUIDE,
    ));
    list.push(host(Tool::Cmake, "build"));
    list.push(host(Tool::Ninja, "build"));
    list.push(host(Tool::JLink, "J-Link debug"));
    if !list[0].found {
        // It brings the compiler too.
        list[0].offer(Tool::Zephyr, "blinkwright install zephyr");
        list[0].instructions = Some(
            "Install it here, or follow the Zephyr guide for your OS. Create the zephyrproject workspace in your home folder with west, then run west update and install the Python dependencies.",
        );
    }
    if !list[1].found {
        list[1].instructions = Some(
            "Use the workspace .venv for west. Follow the SDK installation step and include the toolchain of your chip, such as Arm for Nordic.",
        );
    }
    list
}

pub(crate) fn pico(compiler: Option<&Path>) -> Vec<Check> {
    let host = |tool, role| Check::host(tool, role, compiler);
    let mut list = Vec::new();
    const GUIDE: &str = "https://github.com/raspberrypi/pico-sdk";
    let sdk = tools::pico_sdk();
    let mut check = Check::sdk("Pico SDK", "build", sdk.is_some(), GUIDE);
    check.detected_version = sdk.as_deref().and_then(tools::pico_version);
    if !check.found {
        check.offer(Tool::PicoSdk, "blinkwright install pico-sdk");
    }
    list.push(check);
    if tools::wants_pico_tools(sdk.as_deref()) {
        list.push(host(Tool::PicoTools, "build"));
    }
    list.push(host(Tool::Compiler, "build"));
    list.push(host(Tool::Cmake, "build"));
    list.push(host(Tool::Ninja, "build"));
    list.push(host(Tool::JLink, "J-Link debug"));
    list
}

/// `chip` is one of those that ESP-IDF knows.
pub(crate) fn esp_idf(chip: &'static str) -> Vec<Check> {
    let mut list = Vec::new();
    const GUIDE: &str = "https://docs.espressif.com/projects/idf-im-ui/en/latest/";
    let idf = tools::esp_idf();
    list.push(Check::sdk("ESP-IDF", "build", idf.is_some(), GUIDE));
    list[0].detected_version = idf.as_ref().and_then(|i| tools::idf_version(&i.folder));
    if idf.is_none() {
        list[0].offer(Tool::EspIdf, "blinkwright install esp-idf");
    }
    let target = project::esp_target(chip).expect("a chip of ESP-IDF");
    let mut support = Check::sdk(
        chip,
        "build",
        idf.as_ref()
            .is_some_and(|i| tools::idf_stable_target(&i.folder, &target)),
        GUIDE,
    );
    if idf.is_some() && !support.found {
        support.instructions = Some(
            "Cannot verify stable target support. Check idf.py --list-targets and the SoC headers. You can still create the project and build manually.",
        );
    }
    list.push(support);
    list.push(Check::sdk(
        "ESP-IDF Python",
        "build",
        idf.as_ref().and_then(|idf| idf.python()).is_some(),
        GUIDE,
    ));
    let compiler = project::esp_compiler(chip).expect("ESP-IDF chips have a known architecture");
    let executable = format!("{compiler}{}", std::env::consts::EXE_SUFFIX);
    let found = idf.as_ref().is_some_and(|idf| {
        idf.compilers()
            .iter()
            .any(|folder| folder.join(&executable).is_file())
    });
    list.push(Check::sdk(compiler, "build", found, GUIDE));
    list.push(Check::sdk(
        "OpenOCD",
        "debug",
        idf.as_ref()
            .and_then(|idf| idf.program("openocd"))
            .is_some(),
        GUIDE,
    ));
    if let Some(first) = list
        .iter_mut()
        .find(|c| !c.found && c.instructions.is_none())
    {
        first.instructions = Some(if idf.is_none() {
            "Install it here, or with Espressif Installation Manager."
        } else if compiler == "riscv32-esp-elf-gcc" {
            "Open Espressif Installation Manager. Install or repair ESP-IDF with the selected target, the RISC-V toolchain, Python environment and OpenOCD."
        } else {
            "Open Espressif Installation Manager. Install or repair ESP-IDF with the selected target, the Xtensa toolchain, Python environment and OpenOCD."
        });
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locked_default_sdk_uses_the_project_installer() {
        let check = version(tools::ZEPHYR, true);
        assert!(check.package.is_none());
        assert_eq!(check.setup, Some(Setup::Sdk(tools::ZEPHYR.into())));
    }

    #[test]
    fn names_the_drivers_that_zephyr_lacks() {
        let folder = std::env::temp_dir().join(format!("blinkwright-hal-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("zephyr")).unwrap();
        std::fs::create_dir_all(folder.join("modules/hal/nordic")).unwrap();
        let list = "      path: modules/hal/nordic\n      path: modules/hal/rpi_pico\n";
        std::fs::write(folder.join("zephyr/west.yml"), list).unwrap();
        let missing = |maker| missing_drivers(&folder, maker);
        assert_eq!(missing("Raspberry Pi").as_deref(), Some("hal_rpi_pico"));
        assert_eq!(missing("Nordic Semiconductor"), None);
        // This Zephyr does not know the module, or it has another name.
        assert_eq!(missing("NXP"), None);
        assert_eq!(missing("Holtek"), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn finds_the_drivers_of_a_family() {
        let installed = ["F4 1.28.3", "F4 1.27.1", "WBA 1.6.0"].map(String::from);
        let found = drivers("F4", &installed);
        assert!(found.found && found.detected_version.as_deref() == Some("1.28.3"));
        let missing = drivers("WB", &installed);
        assert!(!missing.found && missing.name == "STM32CubeWB");
        assert!(missing.instructions.unwrap().contains("Manage embedded"));
        assert_eq!(missing.purpose, "create");
    }

    #[test]
    fn only_the_user_starts_what_asks_for_a_password() {
        for tool in Tool::ALL {
            let why = needs_the_user(tool);
            assert_eq!(why.is_some(), tool.may_ask_for_password(), "{tool:?}");
        }
    }

    #[test]
    fn distinguishes_compilers_and_respects_an_explicit_path() {
        let folder = std::env::temp_dir();
        let checks = |id| {
            inspect(
                &folder,
                project::starter(id).unwrap(),
                Some(&folder.join("missing-gcc-for-blinkwright")),
            )
        };
        let demo = checks("emulator");
        // Another copy is not taken without a word, but one can be installed.
        assert!(!demo[0].found);
        let can_install = tools::download(Tool::Compiler).is_some();
        assert_eq!(demo[0].package.is_some(), can_install);
        let esp = project::starter("esp32").unwrap();
        assert!(install_package(&folder, esp, "ninja-1.13.2", true, |_| panic!()).is_err());
        assert!(
            install_package(&folder, esp, "https://invalid.example", true, |_| panic!()).is_err()
        );
        assert!(demo.iter().any(|c| c.name == "QEMU"));
        let board = checks("nucleo-f401re");
        assert!(board.iter().any(|c| c.name == "STM32CubeProgrammer"));
        assert!(!board.iter().any(|c| c.name == "QEMU"));
        let editor = board.iter().find(|c| c.name == "clangd").unwrap();
        assert!(!editor.is_missing(), "a project is built without it");
        assert!(editor.found || editor.package.is_some());
        for (id, compiler) in [
            ("esp32", "xtensa-esp-elf-gcc"),
            ("esp32c6", "riscv32-esp-elf-gcc"),
        ] {
            let esp = checks(id);
            assert!(esp.iter().any(|c| c.name == compiler));
            assert!(!esp.iter().any(|c| c.name == Tool::Compiler.name()));
        }
    }
}
