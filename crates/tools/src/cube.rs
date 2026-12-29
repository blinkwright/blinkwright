//! Check the same local package and patch level as the generated CMake project.
use std::{
    env, fs,
    io::Read as _,
    path::{Path, PathBuf},
};

use crate::{
    Tool,
    frameworks::homes,
    install::tools_folder,
    sources::{Part, Sources, archive, file},
};
use packages::package as cube_of;

mod packages;
mod previous;
mod versions;

pub(crate) use previous::PREVIOUS;

pub use versions::{
    cube_versions, install_cube, install_own_cube, is_cube_version, known_cube_versions,
    renew_cube_versions,
};

/// The file that names the version of a package.
pub(crate) const MANIFEST: &str = "package.xml";

/// Tells a build where the packages are that Blinkwright has downloaded.
/// `hal.cmake` looks there before the folder of STM32CubeMX.
pub const TOOLS_VARIABLE: &str = "BLINKWRIGHT_TOOLS";

/// The package of one family of chips that the starters use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubePackage {
    pub tool: Tool,
    pub family: &'static str,
    pub version: &'static str,
    pub name: &'static str,
    pub(crate) purpose: &'static str,
    pub website: &'static str,
    /// Installs it from the command line.
    pub command: &'static str,
    /// Lets the user name another folder.
    pub variable: &'static str,
    /// What to tell if that folder is wrong.
    pub wrong_variable: &'static str,
    /// Its CMSIS header, such as `cm4`.
    core: &'static str,
    /// Any chip of the family, because a package has the files of all.
    device: &'static str,
    /// ST's own package has 1.7 GB, nearly all of it examples. These are the
    /// same drivers, from the repositories that ST's release names.
    pub(crate) sources: Sources,
}

/// The two that ran on real boards from the beginning.
pub const CUBE_F0: CubePackage = cube_of!(
    CubeF0,
    "F0",
    "f0",
    "1.12.0",
    "cm0",
    "STM32F031x6",
    &[
        Part {
            url: archive!(
                "STMicroelectronics/stm32f0xx-hal-driver",
                "524eba1a193e76e16d5a7c250468c5e0ee719df5"
            ),
            size: 916_655,
            sha256: "4463078ddd14334d34de8c79143ae0e3b80a7ca50cd71b6c25e4960683594acc",
            from: "",
            to: "Drivers/STM32F0xx_HAL_Driver",
        },
        Part {
            url: archive!(
                "STMicroelectronics/cmsis-device-f0",
                "f6fbbfcdc80797779a7a1eec87f1002516ef0483"
            ),
            size: 1_303_716,
            sha256: "b45e987a19b4024c38f4ef17375cbfcfe25879fcf06d62cef7410f8e1e46ef30",
            from: "",
            to: "Drivers/CMSIS/Device/ST/STM32F0xx",
        },
        // Version 5.4.0, whose headers are those of the release.
        Part {
            url: archive!(
                "STMicroelectronics/cmsis-core",
                "441e54248dcc50353d18124dfdd8d8fca4900cfd"
            ),
            size: 16_544_124,
            sha256: "1377162f14fde918d374438f1468e01ac8c173152112a8681b3f0d72feb61ae8",
            from: "Include",
            to: "Drivers/CMSIS/Include",
        },
        Part {
            url: file!(
                "STMicroelectronics/STM32CubeF0",
                "693b250128d3505fe0ecf00c6271e2fa1d38f74f",
                "Drivers/CMSIS/LICENSE.txt"
            ),
            size: 11_357,
            sha256: "b40930bbcf80744c86c46a12bc9da056641d722716c378f5659b9e555ef833e1",
            from: "",
            to: "Drivers/CMSIS/LICENSE.txt",
        },
        Part {
            url: file!(
                "STMicroelectronics/STM32CubeF0",
                "693b250128d3505fe0ecf00c6271e2fa1d38f74f",
                "package.xml"
            ),
            size: 199,
            sha256: "6b527e3aaa4380560a77aa33dd3441e729f65e92dd198e25b29d398aa03d7194",
            from: "",
            to: MANIFEST,
        },
    ]
);

pub const CUBE_F4: CubePackage = cube_of!(
    CubeF4,
    "F4",
    "f4",
    "1.29.0",
    "cm4",
    "STM32F401xE",
    &[
        Part {
            url: archive!(
                "STMicroelectronics/stm32f4xx-hal-driver",
                "6ef30cf0ef6cc29ad518f37b9e6de89b6b815f90"
            ),
            size: 1_504_905,
            sha256: "1d494608c79644efd4c7f86a4c6812e39c9e526781c14ba0517816eaced542ae",
            from: "",
            to: "Drivers/STM32F4xx_HAL_Driver",
        },
        Part {
            url: archive!(
                "STMicroelectronics/cmsis-device-f4",
                "8c79dcf2f1d866d139a5d66240083ae6194b6dd1"
            ),
            size: 3_121_958,
            sha256: "98ecf33456d824b9e52c90488a8c1b17bc2ae4158db7cda7b48fc228bd745ee7",
            from: "",
            to: "Drivers/CMSIS/Device/ST/STM32F4xx",
        },
        // Version 5.9.0_20250520, whose headers are those of the release.
        Part {
            url: archive!(
                "STMicroelectronics/cmsis-core",
                "b7487de1303e2eb77c402432e368691e9dcfb5f0"
            ),
            size: 4_802_288,
            sha256: "86a675d5666ef607d82ec331654b702cb65089ca71fc252a63fee44a5ec95862",
            from: "Include",
            to: "Drivers/CMSIS/Include",
        },
        Part {
            url: file!(
                "STMicroelectronics/STM32CubeF4",
                "94895b5f5f42522741f49d902ad9b8af32ded191",
                "Drivers/CMSIS/LICENSE.txt"
            ),
            size: 11_357,
            sha256: "b40930bbcf80744c86c46a12bc9da056641d722716c378f5659b9e555ef833e1",
            from: "",
            to: "Drivers/CMSIS/LICENSE.txt",
        },
        Part {
            url: file!(
                "STMicroelectronics/STM32CubeF4",
                "94895b5f5f42522741f49d902ad9b8af32ded191",
                "package.xml"
            ),
            size: 198,
            sha256: "5d573c5e7e84482db817c9596e823c9215546a7deb8c96d74a9647b38bc37333",
            from: "",
            to: MANIFEST,
        },
    ]
);

/// Where STM32CubeMX keeps the packages with ST's drivers.
pub fn cube_repository() -> PathBuf {
    let home = env::home_dir().unwrap_or_default();
    let settings = home.join(".stm32cubemx/plugins/updater/updater.ini");
    let settings = fs::read_to_string(settings).unwrap_or_default();
    let mut lines = settings.lines().filter_map(|line| line.split_once('='));
    match lines.find(|(name, _)| *name == "RepositoryPath") {
        // As in a Java file, where a backslash needs another one.
        Some((_, folder)) => folder
            .trim()
            .replace(r"\\", r"\")
            .replace(r"\:", ":")
            .into(),
        None => home.join("STM32Cube/Repository"),
    }
}

/// The packages in it, such as `F4 1.28.3`, newest version first.
pub fn cube_packages() -> Vec<String> {
    packages_in(&cube_repository())
}

fn packages_in(repository: &Path) -> Vec<String> {
    let folders = crate::children(repository, "STM32Cube_FW_").into_iter();
    let folders = folders.filter(|folder| folder.join(MANIFEST).is_file());
    let mut names: Vec<_> = folders
        .filter_map(|folder| {
            let name = folder.file_name()?.to_str()?;
            let (family, version) = name.strip_prefix("STM32Cube_FW_")?.rsplit_once("_V")?;
            let parts: Vec<u32> = version.split('.').filter_map(|n| n.parse().ok()).collect();
            Some((
                family.to_owned(),
                std::cmp::Reverse(parts),
                version.to_owned(),
            ))
        })
        .collect();
    names.sort();
    let names = names.into_iter();
    names
        .map(|(family, _, version)| format!("{family} {version}"))
        .collect()
}

/// The list of all chips that STM32CubeMX knows.
pub fn cube_database() -> Option<PathBuf> {
    if let Some(path) = env::var_os("STM32CUBEMX_DB") {
        return Some(path.into());
    }
    let mut roots = vec![
        PathBuf::from("/Applications/STMicroelectronics/STM32CubeMX.app/Contents/Resources"),
        PathBuf::from("/opt/st/stm32cubemx"),
        PathBuf::from("/usr/local/STMicroelectronics/STM32Cube/STM32CubeMX"),
    ];
    // First beside the program that is used, so that both have one version.
    let program = cube_mx();
    let beside = program.as_deref().and_then(Path::parent);
    roots.splice(0..0, beside.map(Path::to_owned));
    roots.extend(homes(&CUBE_MX_HOMES));
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(root) = env::var_os(var) {
            roots.push(PathBuf::from(root).join("STMicroelectronics/STM32Cube/STM32CubeMX"));
        }
    }
    roots
        .into_iter()
        .map(|root| root.join("db/mcu/families.xml"))
        .find(|p| p.is_file())
}

/// ST's command `cube`, which leads to STM32CubeMX2 if that is installed too.
pub fn cube_mx2() -> Option<PathBuf> {
    if !Tool::CubeMx2.is_for_this_system() {
        return None;
    }
    let name = format!("cube{}", env::consts::EXE_SUFFIX);
    let folders = homes(&[".local/stm32cube/bin"]).into_iter();
    let mut programs = folders
        .chain(crate::search_path())
        .map(|folder| folder.join(&name));
    programs.find(|path| path.is_file() && cube_mx2_version(path).is_some())
}

/// `cube` lists what it can start, as in `mx  stm32cubemx-application@1.2.0`.
pub(crate) fn cube_mx2_version(cube: &Path) -> Option<String> {
    let text = crate::version::ask(cube, "--list")?;
    let (_, rest) = text.split_once("stm32cubemx-application@")?;
    Some(rest.split_whitespace().next()?.to_owned())
}

/// Where STM32CubeMX is if it was installed for one user only. The last one is
/// on Windows, and does not need administrator rights.
const CUBE_MX_HOMES: [&str; 3] = [
    "STM32CubeMX",
    "STMicroelectronics/STM32Cube/STM32CubeMX",
    "AppData/Local/Programs/STM32CubeMX",
];

/// The program STM32CubeMX. Its installer sets the variable on Windows, but
/// programs that run already do not see it.
pub fn cube_mx() -> Option<PathBuf> {
    // A copy from another computer does not start.
    if !Tool::CubeMx.is_for_this_system() {
        return None;
    }
    let name = format!("STM32CubeMX{}", env::consts::EXE_SUFFIX);
    let chosen = env::var_os("STM32CubeMX_PATH").map(PathBuf::from);
    let mut folders: Vec<_> = chosen.into_iter().collect();
    for app in ["STMicroelectronics/STM32CubeMX.app", "STM32CubeMX.app"] {
        folders.push(Path::new("/Applications").join(app).join("Contents/MacOs"));
    }
    folders.push(r"C:\Program Files\STMicroelectronics\STM32Cube\STM32CubeMX".into());
    folders.extend(homes(&CUBE_MX_HOMES));
    let programs = folders.into_iter().map(|folder| folder.join(&name));
    programs.into_iter().find(|path| path.is_file())
}

pub(crate) fn package(tool: Tool) -> Option<CubePackage> {
    all_cubes().find(|package| package.tool == tool)
}

/// One for each family.
pub fn all_cubes() -> impl Iterator<Item = CubePackage> {
    [CUBE_F0, CUBE_F4]
        .into_iter()
        .chain(packages::PACKAGES.iter().copied())
}

/// The drivers for a family such as `G0`.
pub fn cube_package(family: &str) -> Option<CubePackage> {
    all_cubes().find(|package| package.family == family)
}

impl CubePackage {
    pub(crate) fn find(self) -> Option<PathBuf> {
        let root = cube_root(self.family, self.version, self.device)?;
        Some(root.join(MANIFEST))
    }

    pub(crate) fn is_complete(self, root: &Path) -> bool {
        matches_package(root, self.family, self.version, self.device)
    }
}

pub fn cube_available(family: &str, version: &str, device: &str) -> bool {
    cube_root(family, version, device).is_some()
}

/// The folder that the user names wins, then the one that Blinkwright has
/// downloaded, then that of STM32CubeMX.
pub fn cube_root(family: &str, version: &str, device: &str) -> Option<PathBuf> {
    let fits =
        |root: &PathBuf| root.is_absolute() && matches_package(root, family, version, device);
    let custom = env::var_os(format!("STM32CUBE_{family}_ROOT")).filter(|value| !value.is_empty());
    if let Some(custom) = custom {
        return Some(PathBuf::from(custom)).filter(fits);
    }
    let installed = env::home_dir().map(|home| {
        home.join("STM32Cube/Repository")
            .join(format!("STM32Cube_FW_{family}_V{version}"))
    });
    own_cube(family, version, device).or_else(|| installed.filter(fits))
}

/// The one that Blinkwright has downloaded.
fn own_cube(family: &str, version: &str, device: &str) -> Option<PathBuf> {
    let folder = format!("stm32cube-{}-{version}", family.to_ascii_lowercase());
    let folder = tools_folder()?.join(folder);
    matches_package(&folder, family, version, device).then_some(folder)
}

fn matches_package(root: &Path, family: &str, version: &str, device: &str) -> bool {
    let Ok(file) = fs::File::open(root.join(MANIFEST)) else {
        return false;
    };
    let mut buffer = Vec::new();
    if file.take(16384).read_to_end(&mut buffer).is_err() {
        return false;
    }
    let text = String::from_utf8_lossy(&buffer);
    let get = |key| {
        let start = format!("{key}=\"FW.{family}.");
        Some(text.split_once(&start)?.1.split_once('"')?.0)
    };
    if get("Patch").or_else(|| get("Release")) != Some(version) {
        return false;
    }
    let lower = family.to_ascii_lowercase();
    let drivers = root.join("Drivers");
    let hal = drivers.join(format!("STM32{family}xx_HAL_Driver"));
    let cmsis = drivers.join("CMSIS");
    let chip = cmsis.join(format!("Device/ST/STM32{family}xx"));
    let Some(CubePackage { core, .. }) = cube_package(family) else {
        return false;
    };
    cmsis.join(format!("Include/core_{core}.h")).is_file()
        && chip
            .join(format!("Include/{}.h", device.to_ascii_lowercase()))
            .is_file()
        && chip
            .join(format!("Source/Templates/system_stm32{lower}xx.c"))
            .is_file()
        && hal.join(format!("Inc/stm32{lower}xx_hal.h")).is_file()
        && ["", "_cortex", "_gpio"].iter().all(|suffix| {
            hal.join(format!("Src/stm32{lower}xx_hal{suffix}.c"))
                .is_file()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_patch_level_and_missing_components() {
        let root = env::temp_dir().join(format!("blinkwright-cube-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::write(
            root.join("package.xml"),
            r#"<PackDescription Release="FW.F4.1.28.0" Patch="FW.F4.1.28.3"/>"#,
        )
        .unwrap();
        let check = |version| matches_package(&root, "F4", version, "STM32F401xE");
        assert!(!check("1.28.3"));
        for file in [
            "CMSIS/Include/core_cm4.h",
            "CMSIS/Device/ST/STM32F4xx/Include/stm32f401xe.h",
            "CMSIS/Device/ST/STM32F4xx/Source/Templates/system_stm32f4xx.c",
            "STM32F4xx_HAL_Driver/Inc/stm32f4xx_hal.h",
            "STM32F4xx_HAL_Driver/Src/stm32f4xx_hal.c",
            "STM32F4xx_HAL_Driver/Src/stm32f4xx_hal_cortex.c",
            "STM32F4xx_HAL_Driver/Src/stm32f4xx_hal_gpio.c",
        ] {
            let path = root.join("Drivers").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        assert!(!check("1.28.0"));
        assert!(check("1.28.3"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn lists_the_packages_of_cubemx() {
        let root = env::temp_dir().join(format!("blinkwright-repository-{}", std::process::id()));
        for name in ["F4_V1.9.0", "F4_V1.28.3", "G0_V1.6.3", "L4_V1.0.0"] {
            let folder = root.join(format!("STM32Cube_FW_{name}"));
            fs::create_dir_all(&folder).unwrap();
            if name != "L4_V1.0.0" {
                fs::write(folder.join(MANIFEST), "").unwrap();
            }
        }
        assert_eq!(packages_in(&root), ["F4 1.28.3", "F4 1.9.0", "G0 1.6.3"]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn folder_names_agree_with_the_search() {
        for package in all_cubes() {
            assert!(Tool::ALL.contains(&package.tool));
            let family = package.family.to_ascii_lowercase();
            assert_eq!(
                package.sources.folder,
                format!("stm32cube-{family}-{}", package.version)
            );
            assert!(
                package
                    .sources
                    .release
                    .ends_with(&format!("v{}", package.version))
            );
            assert!(
                package
                    .sources
                    .parts
                    .iter()
                    .all(|part| part.sha256.len() == 64)
            );
        }
    }
}
