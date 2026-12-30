//! Finds the programs that firmware development needs, and says how to get the
//! missing ones.

mod boards;
mod choice;
mod cube;
mod frameworks;
mod install;
pub use install::archives;
mod kept;
mod known;
mod linux;
pub mod lock;
mod long_paths;
mod makers;
mod modules;
mod nordic;
mod packages;
mod pico;
mod platforms;
mod registers;
mod sdk;
mod signals;
mod sources;
mod twister;
mod version;
mod west_manifest;
mod workspaces;
mod zephyr_compilers;

use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

pub use boards::{Carriers, ZephyrBoard, own_boards, zephyr_boards, zephyr_has_board};
pub use choice::{
    can_choose, choose, chosen, first_in, forget_folder, is_copy_of, origin, own_version,
    program_name,
};
pub use cube::{
    CUBE_F0, CUBE_F4, CubePackage, TOOLS_VARIABLE, all_cubes, cube_available, cube_database,
    cube_mx, cube_mx2, cube_package, cube_packages, cube_repository, cube_root, cube_versions,
    install_cube, install_own_cube, is_cube_version, known_cube_versions, renew_cube_versions,
};
pub use frameworks::{
    Environment, EspIdf, esp_idf, esp_idfs, framework_compilers, zephyr, zephyr_builds_for,
};
pub use install::{
    Download, download, fetch_file, fetch_text, from_its_website, install, licence, licence_text,
    licensed_name, run, tools_folder, unpack,
};
pub use kept::{Kept, at_once};
pub use known::{KnownBoard, known_board, known_boards, known_pico_boards};
pub use linux::{has_emulator_libraries, install_system_package, needs_probe_rules};
pub use long_paths::{allow_long_paths, long_paths_allowed};
pub use makers::{FIRST_MAKERS, GENERIC_MAKER, family, maker, maker_of};
pub use modules::{
    ModuleIndex, install_modules, is_missing_module, missing_modules, module_path,
    note_missing_modules,
};
pub use packages::{Package, measure, packages, remove_package};
pub use pico::{
    PicoBoard, missing_pico_sdk, pico, pico_boards, pico_sdk, pico_sdks, pico_version,
    wants_pico_tools, with_tools as pico_with_tools,
};
pub use platforms::{
    NORDIC_VERSIONS, SDK_ON_DISK, SDK_SIZE, ZEPHYR, ZEPHYR_VERSIONS, check_sdk, has_git,
    has_python, install_project_sdk, install_sdk, process_family, sdks, series,
};
pub use registers::{download_registers, downloaded_registers};
pub use sdk::{idf_stable_target, idf_version, read_sdk_metadata, zephyr_version};
pub use signals::let_signals_through;
pub use sources::Part;
pub use twister::{install_twister, twister_packages};
pub use version::{installed, version};
pub use workspaces::{
    ZephyrInstallation, build_zephyr, named_zephyr, output_folder, wanted_zephyr,
    zephyr_installations, zephyr_name, zephyr_workspace,
};
pub use zephyr_compilers::{can_have_riscv, fits as takes_compilers, is_small_core, needs_riscv};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tool {
    Compiler,
    /// Another compiler for the same chips, for projects that ask for it.
    Llvm,
    Cmake,
    Ninja,
    Clangd,
    JLink,
    StProgrammer,
    /// Lets several programs use one ST-LINK.
    StlinkServer,
    Emulator,
    /// Finds what the compiler does not, and checks MISRA C.
    Cppcheck,
    CubeMx,
    /// Found by ST's command `cube`.
    CubeMx2,
    /// ST's drivers for a family of chips, for projects that use them.
    CubeF0,
    CubeF4,
    CubeC0,
    CubeF1,
    CubeF2,
    CubeF3,
    CubeF7,
    CubeG0,
    CubeG4,
    CubeH5,
    CubeH7,
    CubeH7rs,
    CubeL0,
    CubeL1,
    CubeL4,
    CubeL5,
    CubeU0,
    CubeU3,
    CubeU5,
    CubeWb,
    CubeWba,
    CubeWl,
    PicoSdk,
    /// Two programs that the Pico SDK would otherwise compile for this computer.
    PicoTools,
    /// With its modules for Nordic's chips and a compiler.
    Zephyr,
    /// Zephyr's own ones for Arm and RISC-V.
    ZephyrCompilers,
    EspIdf,
    /// Espressif's own QEMU, with the libraries that Linux may lack.
    EspEmulator,
    /// Let the user reach debug probes on Linux.
    ProbeRules,
}

/// Where the user looks for a tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Basics,
    Probes,
    St,
    Frameworks,
    Extras,
}

impl Group {
    pub const ALL: [Self; 5] = [
        Self::Basics,
        Self::Probes,
        Self::St,
        Self::Frameworks,
        Self::Extras,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Basics => "Build and write code",
            Self::Probes => "Debug probes",
            Self::St => "STM32",
            Self::Frameworks => "Other chips",
            Self::Extras => "Extras",
        }
    }
}

impl Tool {
    /// In the order of the groups.
    pub const ALL: [Self; 41] = [
        Self::Compiler,
        Self::Cmake,
        Self::Ninja,
        Self::Clangd,
        Self::JLink,
        Self::StProgrammer,
        Self::StlinkServer,
        Self::ProbeRules,
        Self::CubeMx,
        Self::CubeMx2,
        Self::CubeF0,
        Self::CubeF4,
        Self::CubeC0,
        Self::CubeF1,
        Self::CubeF2,
        Self::CubeF3,
        Self::CubeF7,
        Self::CubeG0,
        Self::CubeG4,
        Self::CubeH5,
        Self::CubeH7,
        Self::CubeH7rs,
        Self::CubeL0,
        Self::CubeL1,
        Self::CubeL4,
        Self::CubeL5,
        Self::CubeU0,
        Self::CubeU3,
        Self::CubeU5,
        Self::CubeWb,
        Self::CubeWba,
        Self::CubeWl,
        Self::PicoSdk,
        Self::PicoTools,
        Self::Zephyr,
        Self::ZephyrCompilers,
        Self::EspIdf,
        Self::EspEmulator,
        Self::Emulator,
        Self::Llvm,
        Self::Cppcheck,
    ];

    /// Whether this computer has a use for it. The others install or allow it
    /// in another way, or its maker has nothing for them.
    pub fn is_for_this_system(self) -> bool {
        self.is_for(env::consts::OS, env::consts::ARCH)
    }

    fn is_for(self, os: &str, arch: &str) -> bool {
        match self {
            Self::EspEmulator | Self::ProbeRules => os == "linux",
            Self::CubeMx | Self::CubeMx2 => (os, arch) != ("linux", "aarch64"),
            _ => true,
        }
    }

    /// Whether the system may ask for the password of an administrator.
    pub fn may_ask_for_password(self) -> bool {
        match self {
            Self::EspEmulator | Self::ProbeRules => true,
            Self::Clangd => install::is_from_system(self, env::consts::OS, env::consts::ARCH),
            _ => false,
        }
    }

    /// The drivers for a family of STM32. There are many, so a list of all tools
    /// names only those that are here.
    pub fn is_cube_package(self) -> bool {
        cube::package(self).is_some()
    }

    pub fn group(self) -> Group {
        if self.is_cube_package() {
            return Group::St;
        }
        match self {
            Self::Compiler | Self::Cmake | Self::Ninja | Self::Clangd => Group::Basics,
            Self::JLink | Self::StProgrammer | Self::StlinkServer | Self::ProbeRules => {
                Group::Probes
            }
            Self::CubeMx | Self::CubeMx2 => Group::St,
            Self::PicoSdk
            | Self::PicoTools
            | Self::Zephyr
            | Self::ZephyrCompilers
            | Self::EspIdf
            | Self::EspEmulator => Group::Frameworks,
            _ => Group::Extras,
        }
    }

    /// What projects are built with, such as drivers. The window has these under
    /// Packages, and programs under Tools.
    pub fn is_sdk(self) -> bool {
        self.is_cube_package()
            || matches!(
                self,
                Self::PicoSdk | Self::Zephyr | Self::ZephyrCompilers | Self::EspIdf
            )
    }

    /// Only some projects want it, so nothing is wrong without it.
    pub fn is_optional(self) -> bool {
        self.is_cube_package()
            || matches!(
                self,
                Self::Llvm
                    | Self::StlinkServer
                    | Self::Cppcheck
                    | Self::CubeMx
                    | Self::CubeMx2
                    | Self::PicoSdk
                    | Self::PicoTools
                    | Self::Zephyr
                    | Self::ZephyrCompilers
                    | Self::EspIdf
                    | Self::EspEmulator
                    | Self::ProbeRules
            )
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Compiler => "Arm GNU compiler",
            Self::Llvm => "Arm LLVM compiler",
            Self::Cmake => "CMake",
            Self::Ninja => "Ninja",
            Self::Clangd => "clangd",
            Self::JLink => "J-Link Software",
            Self::StProgrammer => "STM32CubeProgrammer",
            Self::StlinkServer => "ST-LINK server",
            Self::Emulator => "QEMU",
            Self::Cppcheck => "Cppcheck",
            Self::CubeMx => "STM32CubeMX",
            Self::CubeMx2 => "STM32CubeMX2",
            Self::PicoSdk => "Pico SDK",
            Self::PicoTools => "Pico tools",
            Self::Zephyr => "Zephyr",
            Self::ZephyrCompilers => "Zephyr compilers",
            Self::EspIdf => "ESP-IDF",
            Self::EspEmulator => "ESP32 emulator",
            Self::ProbeRules => "Rules for probes",
            _ => cube::package(self).map_or("", |package| package.name),
        }
    }

    /// Why the user wants it.
    pub fn purpose(self) -> &'static str {
        match self {
            Self::Compiler => "Turns your code into a program for the chip",
            Self::Llvm => "Optional, for projects that use Clang",
            Self::Cmake | Self::Ninja => "Build projects that use CMake",
            Self::Clangd => "Code completion, errors while typing, definitions",
            Self::JLink => "Needed for J-Link probes",
            Self::StProgrammer => "Writes programs through ST-LINK probes",
            Self::StlinkServer => "Optional, lets several programs use one ST-LINK together",
            Self::Emulator => "Runs programs on an emulated chip, without a board",
            Self::Cppcheck => "Optional, checks the rules of MISRA C",
            Self::CubeMx => "Optional, sets up pins and clocks, for nearly all STM32",
            Self::CubeMx2 => "Optional, the same for the newest families, such as the STM32C5",
            Self::PicoSdk => "Optional, for the Raspberry Pi Pico",
            Self::PicoTools => "Optional, picotool and pioasm, which the Pico SDK builds with",
            Self::Zephyr => "Optional, for Nordic's chips, with a compiler. Needs 3 GB",
            Self::ZephyrCompilers => {
                "Optional, for the small RISC-V core of an nRF54. Needs 2.5 GB"
            }
            Self::EspIdf => "Optional, for all ESP32 chips, with compilers. Needs 6 GB",
            Self::EspEmulator => "Optional, runs programs for the ESP32, C3 and S3 without a board",
            Self::ProbeRules => "Optional, lets you use ST-LINK and ESP32 boards on Linux",
            _ => cube::package(self).map_or("", |package| package.purpose),
        }
    }

    pub fn website(self) -> &'static str {
        match self {
            Self::Compiler => "https://developer.arm.com/downloads/-/arm-gnu-toolchain-downloads",
            Self::Llvm => "https://github.com/arm/arm-toolchain/releases",
            Self::Cmake => "https://cmake.org/download/",
            Self::Ninja => "https://ninja-build.org/",
            Self::Clangd => "https://clangd.llvm.org/installation",
            Self::JLink => "https://www.segger.com/downloads/jlink/",
            Self::StProgrammer => "https://www.st.com/en/development-tools/stm32cubeprog.html",
            Self::StlinkServer => "https://www.st.com/en/development-tools/st-link-server.html",
            Self::Emulator => "https://www.qemu.org/download/",
            Self::Cppcheck => "https://cppcheck.sourceforge.io",
            Self::CubeMx => "https://www.st.com/en/development-tools/stm32cubemx.html",
            Self::CubeMx2 => "https://www.st.com/en/development-tools/stm32cubemx2.html",
            Self::PicoSdk => "https://github.com/raspberrypi/pico-sdk",
            Self::PicoTools => "https://github.com/raspberrypi/pico-sdk-tools",
            Self::Zephyr => "https://docs.zephyrproject.org/latest/develop/getting_started/",
            Self::ZephyrCompilers => "https://github.com/zephyrproject-rtos/sdk-ng/releases",
            Self::EspIdf => "https://docs.espressif.com/projects/esp-idf/en/stable/",
            Self::EspEmulator => "https://github.com/espressif/qemu",
            Self::ProbeRules => "https://github.com/blinkwright/blinkwright",
            _ => cube::package(self).map_or("", |package| package.website),
        }
    }

    /// Names of the program, best first.
    fn programs(self) -> &'static [&'static str] {
        match self {
            Self::Compiler => &["arm-none-eabi-gcc"],
            Self::Llvm => &["clang"],
            Self::Cmake => &["cmake"],
            Self::Ninja => &["ninja"],
            Self::Clangd => &["clangd"],
            Self::StProgrammer => &["STM32_Programmer_CLI"],
            // The first name is the one on Windows.
            Self::StlinkServer => &["stlinkserver", "stlink-server"],
            Self::Emulator => &["qemu-system-arm"],
            Self::Cppcheck => &["cppcheck"],
            Self::CubeMx => &["STM32CubeMX"],
            Self::CubeMx2 => &["cube"],
            Self::PicoSdk => &[pico::START],
            Self::PicoTools => &["picotool"],
            Self::Zephyr => &["zephyr/VERSION"],
            Self::ZephyrCompilers => &[zephyr_compilers::START],
            Self::EspIdf => &["esp-idf/tools/idf.py"],
            Self::EspEmulator => &linux::EMULATORS,
            Self::ProbeRules => &[linux::RULES],
            Self::JLink if cfg!(target_os = "macos") => &["libjlinkarm.dylib"],
            Self::JLink if cfg!(windows) => &["JLink_x64.dll"],
            Self::JLink => &["libjlinkarm.so"],
            // The drivers of ST.
            _ => &[cube::MANIFEST],
        }
    }

    /// Replaces the search, for unusual installations.
    fn variable(self) -> Option<&'static str> {
        match self {
            Self::JLink => Some("JLINK_LIBRARY"),
            Self::StProgrammer => Some("STM32_PROGRAMMER_CLI"),
            _ => None,
        }
    }
}

/// What a tool is made of if it comes in several parts.
pub(crate) fn sources(tool: Tool, os: &str, arch: &str) -> Option<sources::Sources> {
    match tool {
        Tool::PicoTools => pico::pico_tools(os, arch),
        Tool::PicoSdk => Some(pico::PICO_SDK),
        Tool::ZephyrCompilers => zephyr_compilers::sources(os, arch),
        _ => Some(cube::package(tool)?.sources),
    }
}

/// `configured` comes from the settings. It wins over the search, and a wrong
/// one is reported as missing instead of being replaced.
pub fn find(tool: Tool, configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(package) = cube::package(tool) {
        return package.find();
    }
    if tool == Tool::PicoSdk {
        return Some(pico_sdk()?.join(pico::START));
    }
    match tool {
        // Not one around a project, which only this project can use.
        Tool::Zephyr => {
            let folder = zephyr_workspace(&install::tools_folder()?)?;
            return Some(folder.join("zephyr/VERSION"));
        }
        // Only the package. An SDK of the user is found with Zephyr.
        Tool::ZephyrCompilers => {
            let file = install::folder(tool)?.join(zephyr_compilers::START);
            return file.is_file().then_some(file);
        }
        Tool::EspIdf => return Some(esp_idf()?.folder.join("tools/idf.py")),
        Tool::EspEmulator => return linux::emulator(),
        Tool::ProbeRules => return linux::rules(),
        Tool::CubeMx => return cube_mx(),
        Tool::CubeMx2 => return cube_mx2(),
        Tool::Cppcheck => return cppcheck(),
        _ => {}
    }
    let variable = || env::var_os(tool.variable()?).map(PathBuf::from);
    let configured = configured.map(Path::to_owned);
    let settings = || choice::from_settings(tool);
    if let Some(path) = configured.or_else(variable).or_else(settings) {
        return is_usable(tool, &path).then_some(path);
    }
    let names = tool.programs().iter().map(|name| match tool {
        Tool::JLink => (*name).to_owned(),
        _ => format!("{name}{}", env::consts::EXE_SUFFIX),
    });
    let names: Vec<_> = names.collect();
    let found = folders(tool)
        .iter()
        .flat_map(|folder| names.iter().map(move |name| folder.join(name)))
        .find(|path| is_usable(tool, path));
    found.or_else(|| numbered(tool))
}

fn is_usable(tool: Tool, path: &Path) -> bool {
    match tool {
        // A library, which nobody starts.
        Tool::JLink => path.is_file(),
        _ => can_start(path),
    }
}

/// Whether the system starts this file. A terminal and Ninja go on to the next
/// one with the same name if somebody took its right to run.
pub(crate) fn can_start(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::metadata(path)
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    path.is_file()
}

/// A program for tests, which the system may start.
#[cfg(test)]
pub(crate) fn write_program(path: &Path) {
    fs::write(path, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Linux distributions can install `clangd-20` without a plain `clangd`.
fn numbered(tool: Tool) -> Option<PathBuf> {
    if tool != Tool::Clangd || !cfg!(target_os = "linux") {
        return None;
    }
    let version = |path: &PathBuf| -> Option<u32> {
        let name = path.file_name()?.to_str()?;
        name.strip_prefix("clangd-")?.parse().ok()
    };
    children(Path::new("/usr/bin"), "clangd-")
        .into_iter()
        .filter(|path| version(path).is_some())
        .max_by_key(version)
}

/// Looks for mistakes in the source. It comes with clangd in LLVM's packages,
/// but not in all others. `clangd` is the one from the settings.
pub fn clang_tidy(clangd: Option<&Path>) -> Option<PathBuf> {
    let beside = clangd.and_then(Path::parent).map(Path::to_owned);
    let mut folders: Vec<_> = beside.into_iter().chain(folders(Tool::Clangd)).collect();
    // Homebrew keeps older versions, such as llvm@22, out of the search path.
    for parent in ["/opt/homebrew/opt", "/usr/local/opt"] {
        let versions = children(Path::new(parent), "llvm@").into_iter();
        folders.extend(versions.map(|folder| folder.join("bin")));
    }
    // Linux distributions have a folder for each version.
    let versions = children(Path::new("/usr/lib"), "llvm-").into_iter();
    folders.extend(versions.map(|folder| folder.join("bin")));
    let programs = folders.iter().map(|folder| program(folder, "clang-tidy"));
    programs.into_iter().find(|path| path.is_file())
}

/// Cppcheck, which also needs Python for its MISRA addon.
pub fn cppcheck() -> Option<PathBuf> {
    let mut programs = cppcheck_folders(search_path()).map(|folder| program(&folder, "cppcheck"));
    programs.find(|path| path.is_file())
}

/// The installer for Windows does not add its folder to the search path, where
/// Strawberry Perl may have an old one.
fn cppcheck_folders(path: impl Iterator<Item = PathBuf>) -> impl Iterator<Item = PathBuf> {
    let official = PathBuf::from(r"C:\Program Files\Cppcheck");
    let usual = ["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from);
    [official].into_iter().chain(path).chain(usual)
}

/// A program that works in the background. Without this, Windows opens a black
/// console for each one that the window starts.
pub fn background(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let_signals_through();
    #[cfg_attr(not(windows), expect(unused_mut))]
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Whether a program without settings of its own can be started, such as `make`.
pub fn is_in_path(name: &str) -> bool {
    search_path().any(|folder| program(&folder, name).is_file())
}

/// Where to look, best first. Blinkwright's own packages have known versions,
/// and nobody has them who did not ask for them.
fn folders(tool: Tool) -> Vec<PathBuf> {
    let mut folders = match can_choose(tool) {
        true => choice::own_folders(tool),
        false => Vec::new(),
    };
    match tool {
        Tool::Clangd => folders.extend(
            [
                "/opt/homebrew/opt/llvm/bin",
                "/usr/local/opt/llvm/bin",
                r"C:\Program Files\LLVM\bin",
            ]
            .map(PathBuf::from),
        ),
        Tool::JLink if cfg!(target_os = "macos") => {
            return vec!["/Applications/SEGGER/JLink".into()];
        }
        Tool::JLink if cfg!(windows) => {
            let parents = [r"C:\Program Files\SEGGER", r"C:\Program Files (x86)\SEGGER"];
            return parents
                .iter()
                .flat_map(|parent| segger_folders(Path::new(parent)))
                .collect();
        }
        Tool::JLink => return vec!["/opt/SEGGER/JLink".into()],
        Tool::PicoTools => {
            folders.extend(pico::own_picotools());
            folders.extend(search_path());
            return folders;
        }
        // Another `clang` in the search path has no libraries for Arm chips.
        Tool::Llvm => return llvm_compilers(),
        _ => {}
    }
    folders.extend(search_path());
    match tool {
        Tool::Compiler => folders.extend(compilers()),
        Tool::StProgrammer => folders.extend(programmers()),
        Tool::StlinkServer => {
            // An app on macOS does not have the first in its search path.
            folders.push("/usr/local/bin".into());
            folders.push(r"C:\Program Files (x86)\STMicroelectronics\stlink_server".into());
            folders.extend(install::folder(tool));
            folders.extend(cube_bundles("stlink-server"));
        }
        Tool::Emulator => folders.push(r"C:\Program Files\qemu".into()),
        Tool::Cmake => {
            folders.push("/Applications/CMake.app/Contents/bin".into());
            folders.push(r"C:\Program Files\CMake\bin".into());
            folders.extend(cube_tools("cmake"));
        }
        Tool::Ninja => folders.extend(cube_tools("ninja")),
        // On macOS, /usr/bin/clangd is a stub that offers to install Xcode if
        // it is absent. Use the real programs only.
        Tool::Clangd if cfg!(target_os = "macos") => {
            folders.retain(|folder| folder != Path::new("/usr/bin"));
            folders.push(
                "/Applications/Xcode.app/Contents/Developer/Toolchains/\
                 XcodeDefault.xctoolchain/usr/bin"
                    .into(),
            );
            folders.push("/Library/Developer/CommandLineTools/usr/bin".into());
        }
        _ => {}
    }
    folders
}

/// All folders with an Arm compiler.
pub fn compiler_folders(configured: Option<&Path>) -> Vec<PathBuf> {
    let has_compiler = |folder: &PathBuf| {
        ["arm-none-eabi-gcc", "starm-clang"]
            .iter()
            .any(|name| program(folder, name).is_file())
    };
    let mut folders: Vec<_> = configured
        .and_then(Path::parent)
        .map(Path::to_owned)
        .into_iter()
        .chain(folders(Tool::Compiler))
        .filter(has_compiler)
        .collect();
    // A link such as Homebrew's leads to the folder that clangd will see.
    let real: Vec<_> = folders
        .iter()
        .filter_map(|f| dunce::canonicalize(f).ok())
        .collect();
    folders.extend(real);
    folders.extend(llvm_folder());
    folders.extend(frameworks::framework_compilers());
    let mut known = Vec::new();
    folders.retain(|folder| {
        let new = !known.contains(folder);
        known.push(folder.clone());
        new
    });
    folders
}

/// Shows the instructions of a program. It belongs to the compiler.
pub fn disassembler(name: &str, compiler: Option<&Path>) -> Option<PathBuf> {
    let folders = compiler_folders(compiler).into_iter();
    // Zephyr has its own compiler for Arm.
    let names = [name, &name.replace("none", "zephyr")];
    let mut programs = folders.flat_map(|folder| names.map(|name| program(&folder, name)));
    programs.find(|path| path.is_file())
}

/// The search path for build commands, with the tools found here in it. For all
/// other programs, the order of the user stays.
pub fn search_path_for_builds(compiler: Option<&Path>) -> OsString {
    let mut folders: Vec<PathBuf> = Vec::new();
    folders.extend(compiler.and_then(Path::parent).map(Path::to_owned));
    folders.extend(search_path());
    let wanted = [Tool::Compiler, Tool::Cmake, Tool::Ninja].into_iter();
    let wanted = wanted
        .filter(|tool| *tool != Tool::Compiler || compiler.is_none())
        .filter_map(|tool| {
            let folder = find(tool, None)?.parent()?.to_owned();
            Some((tool.programs()[0], folder))
        });
    choice::put_first(&mut folders, wanted.collect());
    env::join_paths(folders).unwrap_or_else(|_| env::var_os("PATH").unwrap_or_default())
}

/// Tells a build where Arm's LLVM compiler is. It is not in the search path,
/// because its `clang` would replace that of the computer, or the other way
/// round.
pub const LLVM_VARIABLE: &str = "ARM_LLVM_BIN";

/// The folder with the programs of Arm's LLVM compiler.
pub fn llvm_folder() -> Option<PathBuf> {
    Some(find(Tool::Llvm, None)?.parent()?.to_owned())
}

fn program(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}{}", env::consts::EXE_SUFFIX))
}

/// A program that a terminal finds by its name alone.
pub fn by_name(name: &str) -> Option<PathBuf> {
    let name = name.strip_suffix(env::consts::EXE_SUFFIX).unwrap_or(name);
    search_path()
        .map(|folder| program(&folder, name))
        .find(|path| path.is_file())
}

fn search_path() -> impl Iterator<Item = PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    // Programs started from the Finder get a short PATH without Homebrew.
    let extra = ["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from);
    env::split_paths(&path)
        .filter(|folder| folder.is_absolute())
        .chain(extra.into_iter().filter(|_| cfg!(target_os = "macos")))
        .collect::<Vec<_>>()
        .into_iter()
}

/// Where the installers of compilers put them.
fn compilers() -> Vec<PathBuf> {
    let mut parents: Vec<PathBuf> = vec![
        "/Applications/ArmGNUToolchain".into(),
        r"C:\Program Files (x86)\Arm GNU Toolchain arm-none-eabi".into(),
        r"C:\Program Files\Arm GNU Toolchain arm-none-eabi".into(),
        "/opt".into(),
    ];
    parents.extend(env::home_dir().map(|home| home.join("opt")));
    let installed = parents.iter().flat_map(|parent| children(parent, ""));
    let installed = installed.flat_map(|f| [f.join("bin"), f.join("arm-none-eabi/bin")]);
    installed
        .filter(|folder| program(folder, "arm-none-eabi-gcc").is_file())
        .chain(cube_tools("gnu-tools-for-stm32"))
        .collect()
}

/// Arm's packages of LLVM have folders such as `ATfE-23.1.0-Linux-x86_64`.
fn llvm_compilers() -> Vec<PathBuf> {
    let mut parents: Vec<PathBuf> = vec!["/Applications".into(), "/opt".into()];
    parents.extend(env::home_dir().map(|home| home.join("opt")));
    let installed = parents.iter().flat_map(|parent| children(parent, "ATfE-"));
    let downloaded = install::folder(Tool::Llvm).into_iter();
    downloaded
        .chain(installed.map(|folder| folder.join("bin")))
        .collect()
}

fn programmers() -> Vec<PathBuf> {
    let own = if cfg!(target_os = "macos") {
        // Newer versions keep it in the resources.
        let app = Path::new(
            "/Applications/STMicroelectronics/STM32Cube/STM32CubeProgrammer/\
             STM32CubeProgrammer.app/Contents",
        );
        let folders = ["Resources/bin", "MacOs/bin"].map(|folder| app.join(folder));
        let is_there = |folder: &&PathBuf| program(folder, "STM32_Programmer_CLI").is_file();
        folders.iter().find(is_there).unwrap_or(&folders[0]).clone()
    } else if cfg!(windows) {
        r"C:\Program Files\STMicroelectronics\STM32Cube\STM32CubeProgrammer\bin".into()
    } else {
        let home = env::home_dir().unwrap_or_default();
        home.join("STMicroelectronics/STM32Cube/STM32CubeProgrammer/bin")
    };
    [own]
        .into_iter()
        .chain(install::folder(Tool::StProgrammer))
        .chain(cube_bundles("programmer"))
        .chain(cube_tools("cubeprogrammer"))
        .chain(linux::programmer_of_system())
        .collect()
}

/// Where ST's `cube` command puts its packages, newest version first.
fn cube_bundles(name: &str) -> Vec<PathBuf> {
    let own = env::var_os("CUBE_BUNDLE_PATH").map(PathBuf::from);
    let usual = || {
        Some(if cfg!(target_os = "macos") {
            env::home_dir()?.join("Library/Application Support/stm32cube/bundles")
        } else if cfg!(windows) {
            PathBuf::from(env::var_os("LOCALAPPDATA")?).join(r"stm32cube\bundles")
        } else {
            env::home_dir()?.join(".local/share/stm32cube/bundles")
        })
    };
    let Some(folder) = own.or_else(usual) else {
        return Vec::new();
    };
    let versions = children(&folder.join(name), "").into_iter();
    versions.map(|version| version.join("bin")).collect()
}

/// SEGGER's installer for Windows makes a folder for each version, such as
/// `JLink_V898`. The one without a version comes first, then the newest.
fn segger_folders(parent: &Path) -> Vec<PathBuf> {
    // By number, because `V1014` is newer than `V898`.
    let version = |folder: &PathBuf| {
        let name = folder.file_name()?.to_str()?.strip_prefix("JLink_V")?;
        let end = name.find(|c: char| !c.is_ascii_digit());
        let (digits, letter) = name.split_at(end.unwrap_or(name.len()));
        Some((digits.parse::<u32>().ok()?, letter.to_owned()))
    };
    let mut versions = children(parent, "JLink_V");
    versions.retain(|folder| version(folder).is_some());
    versions.sort_by_cached_key(|folder| std::cmp::Reverse(version(folder)));
    [parent.join("JLink")].into_iter().chain(versions).collect()
}

/// ST's descriptions of the option bytes, one for each kind of chip. They come
/// with STM32CubeProgrammer.
pub fn option_byte_files() -> Vec<PathBuf> {
    let folders = beside_programmer("Data_Base").into_iter();
    folders
        .flat_map(|folder| children(&folder, "STM32_Prog_DB_"))
        .collect()
}

/// The places where STM32CubeProgrammer can have a folder with data.
fn beside_programmer(name: &str) -> Vec<PathBuf> {
    let found = find(Tool::StProgrammer, None);
    let found = found.and_then(|program| program.parent().map(Path::to_owned));
    // The one that is used is mostly also one of the usual ones.
    let mut programs: Vec<_> = found.into_iter().collect();
    for bin in programmers() {
        if !programs.contains(&bin) {
            programs.push(bin);
        }
    }
    let folders = programs.iter().filter_map(|bin| bin.parent());
    folders
        .flat_map(|folder| [folder.join(name), folder.join("../Resources").join(name)])
        .collect()
}

/// The library of SEGGER that comes with STM32CubeProgrammer, for a J-Link.
pub fn jlink_library_of_programmer() -> Option<PathBuf> {
    let program = find(Tool::StProgrammer, None)?;
    let bin = program.parent()?;
    let folders = [bin.to_owned(), bin.join("../lib")];
    let names = Tool::JLink.programs();
    let files = folders
        .iter()
        .flat_map(|folder| names.iter().map(|name| folder.join(name)));
    files.into_iter().find(|file| file.is_file())
}

/// ST's loaders for flash memories beside the chip. They come with
/// STM32CubeProgrammer.
pub fn flash_loaders() -> Vec<PathBuf> {
    let found = find(Tool::StProgrammer, None);
    let own = found.and_then(|program| program.parent().map(Path::to_owned));
    let mut files: Vec<PathBuf> = Vec::new();
    for folder in own.into_iter().chain(programmers()) {
        for file in children(&folder.join("ExternalLoader"), "") {
            let is_loader = file.extension().is_some_and(|end| end == "stldr");
            let is_new = |file: &PathBuf| files.iter().all(|f| f.file_name() != file.file_name());
            if is_loader && is_new(&file) {
                files.push(file);
            }
        }
    }
    files
}

/// The description for the identifier that a chip gives itself.
pub fn option_byte_file(device_id: u16) -> Option<PathBuf> {
    let mut files = option_byte_files().into_iter();
    files.find(|file| describes(file, device_id))
}

/// ST writes the letters of the identifier large in some names.
fn describes(file: &Path, device_id: u16) -> bool {
    let name = format!("STM32_Prog_DB_{device_id:#05x}.xml");
    file.file_name()
        .is_some_and(|found| found.eq_ignore_ascii_case(&name))
}

/// Descriptions of the registers of chips, in SVD format. They come with
/// STM32CubeIDE and STM32CubeCLT, newest version first, with STM32CubeMX2 for
/// the new families, with STM32CubeProgrammer, and with the SDK of the
/// Raspberry Pi Pico.
pub fn register_files() -> Vec<PathBuf> {
    let from_ide = cube_plugins()
        .into_iter()
        .flat_map(|folder| children(&folder, "com.st.stm32cube.ide.mcu.productdb.debug_"))
        .map(|folder| folder.join("resources/cmsis"));
    let parent = if cfg!(windows) {
        r"C:\ST"
    } else if cfg!(target_os = "macos") {
        "/opt/ST"
    } else {
        "/opt/st"
    };
    let from_tools = ["STM32CubeCLT", "stm32cubeclt"]
        .into_iter()
        .flat_map(|name| children(Path::new(parent), name));
    let from_pico = pico_sdk().into_iter().flat_map(|sdk| {
        [
            "rp2040/hardware_regs/RP2040.svd",
            "rp2350/hardware_regs/RP2350.svd",
        ]
        .map(|file| sdk.join("src").join(file))
    });
    from_ide
        .chain(from_tools)
        .map(|folder| folder.join("STMicroelectronics_CMSIS_SVD"))
        .chain(device_packs().into_iter().map(|pack| pack.join("SVD")))
        .chain(beside_programmer("SVD"))
        .flat_map(|folder| children(&folder, ""))
        .chain(from_pico.filter(|file| file.is_file()))
        .filter(|file| file.extension().is_some_and(|end| end == "svd"))
        .collect()
}

/// What STM32CubeMX2 has installed for each family, newest version first.
pub fn device_packs() -> Vec<PathBuf> {
    packs_in(&st_packs(), "stm32", "_dfp")
}

/// The boards that are installed for STM32CubeMX2, newest version first.
pub fn board_packs() -> Vec<PathBuf> {
    packs_in(&st_packs(), "", "_hw-board")
}

fn st_packs() -> PathBuf {
    let variable = |name| std::env::var_os(name).map(PathBuf::from);
    let data = if cfg!(target_os = "macos") {
        variable("HOME").map(|home| home.join("Library/Application Support"))
    } else if cfg!(windows) {
        variable("LOCALAPPDATA")
    } else {
        variable("HOME").map(|home| home.join(".local/share"))
    };
    let data = data.unwrap_or_default();
    data.join("stm32cube/packs/STMicroelectronics")
}

fn packs_in(folder: &Path, start: &str, end: &str) -> Vec<PathBuf> {
    let packs = children(folder, start).into_iter();
    let packs = packs.filter(|pack| pack.to_string_lossy().ends_with(end));
    packs.flat_map(|pack| children(&pack, "")).collect()
}

/// Programs that STM32CubeIDE brings along.
fn cube_tools(name: &str) -> Vec<PathBuf> {
    let plugin = format!("com.st.stm32cube.ide.mcu.externaltools.{name}.");
    cube_plugins()
        .iter()
        .flat_map(|folder| children(folder, &plugin))
        .map(|folder| folder.join("tools/bin"))
        .collect()
}

fn cube_plugins() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        vec!["/Applications/STMicroelectronics/STM32CubeIDE.app/Contents/Eclipse/plugins".into()]
    } else if cfg!(windows) {
        let found = children(Path::new(r"C:\ST"), "STM32CubeIDE");
        let plugins = found.into_iter().map(|f| f.join(r"STM32CubeIDE\plugins"));
        plugins.collect()
    } else {
        let found = children(Path::new("/opt/st"), "stm32cubeide");
        found.into_iter().map(|f| f.join("plugins")).collect()
    }
}

/// Opens a program without a file.
pub fn start(program: &Path) -> std::io::Result<()> {
    open_with_all(program, None)
}

/// Opens a file in a program. On macOS, a program is a folder that ends in
/// `.app`, and the path can also lead into it.
pub fn open_with(program: &Path, file: &Path) -> std::io::Result<()> {
    open_with_all(program, Some(file))
}

fn open_with_all(program: &Path, file: Option<&Path>) -> std::io::Result<()> {
    let is_app = |folder: &&Path| folder.extension().is_some_and(|kind| kind == "app");
    let app = program.ancestors().find(is_app);
    let mut command = match app.filter(|_| cfg!(target_os = "macos")) {
        Some(app) => {
            let mut command = std::process::Command::new("open");
            command.arg("-a").arg(app);
            command
        }
        None => std::process::Command::new(program),
    };
    let null = std::process::Stdio::null;
    command
        .args(file)
        .stdin(null())
        .stdout(null())
        .stderr(null());
    let_signals_through();
    let mut child = command.spawn()?;
    // Nobody waits for the program itself, but `open` ends at once.
    if app.is_some() && cfg!(target_os = "macos") && !child.wait()?.success() {
        return Err(std::io::Error::other(
            "macOS could not open the application",
        ));
    }
    Ok(())
}

/// Folders whose name starts with `prefix`, newest version first.
fn children(folder: &Path, prefix: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<_> = entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(prefix))
        .map(|entry| entry.path())
        .collect();
    found.sort();
    found.reverse();
    found
}

/// Removes the color codes that many logging libraries send.
pub fn without_colors(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains("\x1b[") {
        return text.into();
    }
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("\x1b[") {
        result.push_str(&rest[..start]);
        rest = &rest[start + 2..];
        let end = rest.find(|c: char| ('@'..='~').contains(&c));
        rest = end.map_or("", |end| &rest[end + 1..]);
    }
    result.push_str(rest);
    result.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_file_of_a_chip_with_letters_in_its_identifier() {
        let file = Path::new("Data_Base/STM32_Prog_DB_0x45A.xml");
        assert!(describes(file, 0x45A) && !describes(file, 0x45B));
        assert!(describes(Path::new("STM32_Prog_DB_0x433.xml"), 0x433));
    }

    #[test]
    fn offers_only_what_exists_for_the_system() {
        for tool in [Tool::CubeMx, Tool::CubeMx2] {
            assert!(!tool.is_for("linux", "aarch64"));
            assert!(tool.is_for("linux", "x86_64"));
            assert!(tool.is_for("macos", "aarch64"));
            assert!(tool.is_for("windows", "x86_64"));
        }
        assert!(Tool::StProgrammer.is_for("linux", "aarch64"));
        assert!(!Tool::ProbeRules.is_for("macos", "aarch64"));
    }

    #[test]
    fn finds_the_packs_of_cubemx2() {
        let folder = std::env::temp_dir().join(format!("blinkwright-packs-{}", std::process::id()));
        for name in [
            "stm32c5xx_dfp/2.1.0",
            "stm32c5xx_dfp/2.2.0",
            "stm32c5xx_hal_drivers/2.2.0",
        ] {
            std::fs::create_dir_all(folder.join(name)).unwrap();
        }
        let family = folder.join("stm32c5xx_dfp");
        assert_eq!(
            packs_in(&folder, "stm32", "_dfp"),
            [family.join("2.2.0"), family.join("2.1.0")]
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn names_each_file_of_the_programmer_once() {
        let mut folders = beside_programmer("SVD");
        assert!(!folders.is_empty());
        let count = folders.len();
        folders.sort();
        folders.dedup();
        assert_eq!(folders.len(), count);
    }

    #[test]
    fn finds_the_newest_version_of_segger_on_windows() {
        let parent = env::temp_dir().join(format!("blinkwright-segger-{}", std::process::id()));
        for name in ["JLink_V898", "JLink_V1014", "JLink_V898a", "JLink_Viewer"] {
            std::fs::create_dir_all(parent.join(name)).unwrap();
        }
        assert_eq!(
            segger_folders(&parent),
            ["JLink", "JLink_V1014", "JLink_V898a", "JLink_V898"].map(|name| parent.join(name))
        );
        std::fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn a_wrong_configured_path_is_not_replaced() {
        assert_eq!(find(Tool::Clangd, Some(Path::new("/missing/clangd"))), None);
    }

    #[test]
    fn the_official_cppcheck_comes_before_the_one_of_perl() {
        let perl = PathBuf::from(r"C:\Strawberry\c\bin");
        let folders: Vec<_> = cppcheck_folders([perl.clone()].into_iter()).collect();
        assert_eq!(folders[0], Path::new(r"C:\Program Files\Cppcheck"));
        assert_eq!(folders[1], perl);
    }

    #[test]
    fn builds_find_the_chosen_compiler_first() {
        let path = search_path_for_builds(Some(Path::new("/my/bin/arm-none-eabi-gcc")));
        let first = env::split_paths(&path).next();
        assert_eq!(first.as_deref(), Some(Path::new("/my/bin")));
    }
}
