//! Offline checks and explicit, versioned installs for the three project pickers.
//! Discovery never runs SDK scripts, including those in an unfamiliar workspace.
use project::{CubeChip, CubeTool, Starter, System};
use serde::Serialize;
use std::path::Path;
use tools::{Tool, ZephyrBoard};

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

#[derive(Debug, Serialize)]
pub struct Check {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detected_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required_version: Option<&'static str>,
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
    fn host(tool: Tool, purpose: &'static str, compiler: Option<&Path>) -> Self {
        let custom = if tool == Tool::Compiler {
            compiler
        } else {
            None
        };
        let found = tools::find(tool, custom).is_some();
        let package = if found || custom.is_some() {
            None
        } else {
            tools::download(tool)
        };
        let install = match (package, tool) {
            (Some(_), Tool::Compiler) => Some("blinkwright install compiler"),
            (Some(_), Tool::Cmake) => Some("blinkwright install cmake"),
            (Some(_), Tool::Ninja) => Some("blinkwright install ninja"),
            (Some(_), Tool::StProgrammer) => {
                Some("blinkwright install st-programmer --accept-licence")
            }
            _ => None,
        };
        Self {
            required_version: None,
            detected_version: None,
            instructions: if found || package.is_some() {
                None
            } else {
                match tool {
                    Tool::Compiler if custom.is_some() => Some(
                        "Correct the compiler path in Settings → Tools or reset it to automatic detection.",
                    ),
                    Tool::Emulator => Some(
                        "Install QEMU with Arm system emulation and make qemu-system-arm available on PATH.",
                    ),
                    Tool::StProgrammer => Some(
                        "For ST-LINK programming, install STM32CubeProgrammer with its command line tools.",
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

    fn sdk(name: &'static str, purpose: &'static str, found: bool, website: &'static str) -> Self {
        Self {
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

    fn cube(cube: project::Cube) -> Self {
        let (tool, install, variable, correct) = if cube.family == "F0" {
            (
                Tool::CubeF0,
                "blinkwright install cube-f0",
                "STM32CUBE_F0_ROOT",
                "STM32CUBE_F0_ROOT does not lead to this version. Correct it, or remove it to let Blinkwright install the package.",
            )
        } else {
            (
                Tool::CubeF4,
                "blinkwright install cube-f4",
                "STM32CUBE_F4_ROOT",
                "STM32CUBE_F4_ROOT does not lead to this version. Correct it, or remove it to let Blinkwright install the package.",
            )
        };
        let found = tools::cube_available(cube.family, cube.version, cube.device);
        let mut check = Self::sdk(tool.name(), "build", found, tool.website());
        check.required_version = Some(cube.version);
        // The folder that the user names wins, so another one would not help.
        if std::env::var_os(variable).is_some_and(|value| !value.is_empty()) {
            check.instructions = (!found).then_some(correct);
        } else if !found {
            check.offer(tool, install);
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

    pub fn summary(&self) -> String {
        let state = if self.found { "Found" } else { "Missing" };
        let mut line = format!("{state} · {} ({})", self.name, self.purpose);
        if let Some(version) = self.detected_version.as_deref().or(self.required_version) {
            line.push_str(&format!(" · {version}"));
        }
        if let (Some(size), Some(package)) = (self.download_bytes, self.package) {
            line.push_str(&format!(
                " · {} · {} MB",
                package.id,
                size.div_ceil(1_000_000)
            ));
        }
        line
    }
}

pub fn check(folder: &Path, starter: &Starter) -> Vec<Check> {
    let compiler = settings::folder()
        .and_then(|f| settings::Settings::load(&f.join("settings.toml")).ok())
        .and_then(|s| s.tools.compiler);
    inspect(folder, starter, compiler.as_deref())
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
    tools::install(package.tool, accepted, progress).map_err(|e| format!("{}: {e}", package.id))?;
    Ok(())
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
    list
}

/// Only STM32CubeMX itself installs the packages that it uses.
fn drivers(family: &str, installed: &[String]) -> Check {
    let mut versions = installed
        .iter()
        .filter_map(|package| package.split_once(' '));
    let version = versions.find(|(name, _)| *name == family);
    let mut check = Check::sdk("", "build", version.is_some(), Tool::CubeMx.website());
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

/// Those that have all the words in their name, chip or manufacturer.
pub fn find_zephyr_boards(folder: &Path, words: &str) -> Vec<ZephyrBoard> {
    let words = words.to_lowercase();
    let mut boards = zephyr_boards(folder);
    boards.retain(|board| {
        let text = format!("{} {} {}", board.id, board.name, board.manufacturer).to_lowercase();
        words.split_whitespace().all(|word| text.contains(word))
    });
    boards
}

/// As [`inspect`], for one board of Zephyr. Its core can need a compiler that is
/// not there.
pub fn inspect_board(folder: &Path, board: &ZephyrBoard, compiler: Option<&Path>) -> Vec<Check> {
    let starter = project::starter("zephyr").expect("a starter for Zephyr");
    let mut list = inspect(folder, starter, compiler);
    let can_build = tools::zephyr(folder, compiler)
        .is_ok_and(|zephyr| tools::zephyr_builds_for(&zephyr, &board.architecture));
    if let Some(check) = list.get_mut(1).filter(|check| check.found && !can_build) {
        check.found = false;
        check.instructions = Some(
            "The compiler here only builds for Arm. This core needs the Zephyr SDK with the toolchain for RISC-V or Xtensa.",
        );
    }
    let workspace = tools::zephyr_workspace(folder);
    let module = workspace.and_then(|zephyr| missing_drivers(&zephyr, &board.manufacturer));
    list.extend(module.map(|name| Check {
        detected_version: None,
        required_version: None,
        instructions: Some(
            "Zephyr is installed without these drivers of the manufacturer. Open a terminal in the folder of Zephyr and run `west update` with this name.",
        ),
        package: None,
        name,
        purpose: "build",
        found: false,
        website: "https://docs.zephyrproject.org/latest/develop/modules.html",
        download_bytes: None,
        install: None,
    }));
    list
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
    let host = |tool, role| Check::host(tool, role, compiler);
    let mut list = Vec::new();
    match starter.system() {
        System::Other => {
            list.push(host(Tool::Compiler, "build"));
            list.push(host(Tool::Cmake, "build"));
            list.push(host(Tool::Ninja, "build"));
            if let Some(cube) = starter.cube {
                list.push(Check::cube(cube));
            }
            if starter.emulated() {
                list.push(host(Tool::Emulator, "debug"));
            } else {
                list.push(host(Tool::StProgrammer, "ST-LINK flash"));
                list.push(host(Tool::JLink, "J-Link alternative"));
            }
        }
        System::Zephyr => {
            const GUIDE: &str =
                "https://docs.zephyrproject.org/latest/develop/getting_started/index.html";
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
        }
        System::Pico => {
            const GUIDE: &str = "https://github.com/raspberrypi/pico-sdk";
            let sdk = tools::pico_sdk();
            let mut check = Check::sdk("Pico SDK", "build", sdk.is_some(), GUIDE);
            check.detected_version = sdk.as_deref().and_then(tools::pico_version);
            if !check.found {
                check.offer(Tool::PicoSdk, "blinkwright install pico-sdk");
            }
            list.push(check);
            list.push(host(Tool::Compiler, "build"));
            list.push(host(Tool::Cmake, "build"));
            list.push(host(Tool::Ninja, "build"));
            list.push(host(Tool::JLink, "J-Link debug"));
        }
        System::EspIdf => {
            const GUIDE: &str = "https://docs.espressif.com/projects/idf-im-ui/en/latest/";
            let idf = tools::esp_idf();
            list.push(Check::sdk("ESP-IDF", "build", idf.is_some(), GUIDE));
            list[0].detected_version = idf.as_ref().and_then(|i| tools::idf_version(&i.folder));
            if idf.is_none() {
                list[0].offer(Tool::EspIdf, "blinkwright install esp-idf");
            }
            let target = project::esp_target(starter.chip).expect("ESP starter target");
            let mut support = Check::sdk(
                starter.chip,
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
            let compiler = starter
                .esp_compiler()
                .expect("ESP-IDF starters have a known architecture");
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
        }
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(!demo[0].found && demo[0].install.is_none());
        assert!(demo[0].instructions.is_some() && demo[0].package.is_none());
        let esp = project::starter("esp32").unwrap();
        assert!(install_package(&folder, esp, "ninja-1.13.2", true, |_| panic!()).is_err());
        assert!(
            install_package(&folder, esp, "https://invalid.example", true, |_| panic!()).is_err()
        );
        assert!(demo.iter().any(|c| c.name == "QEMU"));
        let board = checks("nucleo-f401re");
        assert!(board.iter().any(|c| c.name == "STM32CubeProgrammer"));
        assert!(!board.iter().any(|c| c.name == "QEMU"));
        for (id, compiler) in [
            ("esp32", "xtensa-esp-elf-gcc"),
            ("esp32c6-feather", "riscv32-esp-elf-gcc"),
        ] {
            let esp = checks(id);
            assert!(esp.iter().any(|c| c.name == compiler));
            assert!(!esp.iter().any(|c| c.name == Tool::Compiler.name()));
        }
    }
}
