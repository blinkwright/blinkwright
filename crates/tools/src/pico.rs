//! The SDK of Raspberry Pi for the RP2040 and the RP2350.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use crate::{
    Environment, Tool, children, find,
    frameworks::homes,
    install::tools_folder,
    program,
    sources::{Part, Sources, archive},
};

/// The file that every project includes.
pub(crate) const START: &str = "pico_sdk_init.cmake";

/// The SDK with the submodules that its release names. Without BTstack, which
/// is four times as large as all others and only for Bluetooth.
pub(crate) const PICO_SDK: Sources = Sources {
    folder: "pico-sdk-2.3.1",
    release: "https://github.com/raspberrypi/pico-sdk/tree/2.3.1",
    programs: "",
    parts: &[
        Part {
            url: archive!(
                "raspberrypi/pico-sdk",
                "079c6f39023649b154152db30f1d781e884879bc"
            ),
            size: 3_626_545,
            sha256: "9099bba9a43462d6d0db66745700d5ac019925a22d0c83aac3da8a7a35d61941",
            from: "",
            to: "",
        },
        Part {
            url: archive!(
                "hathach/tinyusb",
                "86ad6e56c1700e85f1c5678607a762cfe3aa2f47"
            ),
            size: 4_934_193,
            sha256: "3011c90c128988012b553e5d2f0a90bc0b64046591c964bc1f9f6659edcd7e4b",
            from: "",
            to: "lib/tinyusb",
        },
        Part {
            url: archive!(
                "georgerobotics/cyw43-driver",
                "055d64274b014dd7b1c2fc94d26e8a18face7124"
            ),
            size: 1_809_773,
            sha256: "4e23b6e47abffda02e622d4c1b8ad57cd85de239431b71fc9acafcbe6bc46635",
            from: "",
            to: "lib/cyw43-driver",
        },
        Part {
            url: archive!(
                "lwip-tcpip/lwip",
                "77dcd25a72509eb83f72b033d219b1d40cd8eb95"
            ),
            size: 2_280_830,
            sha256: "e09bf3518f1d23204cdd38203e1bdbbb5c634a1dce8dde487b7eaca3f2407245",
            from: "",
            to: "lib/lwip",
        },
        Part {
            url: archive!(
                "Mbed-TLS/mbedtls",
                "0bebf8b8c7f07abe3571ded48a11aa907a1ffb20"
            ),
            size: 6_263_100,
            sha256: "a23ca4e0f21fe871378cc2e97ba40107fcd19584f6ba1ac5a9b8c92db4cace01",
            from: "",
            to: "lib/mbedtls",
        },
    ],
};

/// The folder of `picotool` in its package.
const PICOTOOL: &str = "picotool";
const TOOLS_VERSION: [u32; 3] = [2, 3, 1];

/// Raspberry Pi's own builds of what the SDK would compile for this computer.
/// That needs a second compiler, which most users of Windows do not have.
/// `picotool` makes the UF2 file, and `pioasm` translates programs for the PIO.
pub(crate) fn pico_tools(os: &str, arch: &str) -> Option<Sources> {
    macro_rules! tools {
        ($end:literal, $size:literal, $sum:literal, $pioasm_size:literal, $pioasm_sum:literal) => {
            &[
                Part {
                    url: concat!(
                        "https://github.com/raspberrypi/pico-sdk-tools/releases/download/",
                        "v2.3.1-0/picotool-2.3.1-",
                        $end
                    ),
                    size: $size,
                    sha256: $sum,
                    from: "",
                    to: PICOTOOL,
                },
                Part {
                    url: concat!(
                        "https://github.com/raspberrypi/pico-sdk-tools/releases/download/",
                        "v2.3.1-0/pico-sdk-tools-2.3.1-",
                        $end
                    ),
                    size: $pioasm_size,
                    sha256: $pioasm_sum,
                    from: "",
                    to: "pioasm",
                },
            ]
        };
    }
    let parts: &'static [Part] = match (os, arch) {
        ("macos", _) => tools!(
            "mac.zip",
            1_894_547,
            "7bb3cea5d9f1b000fc758cf4b54774fda5c16a9899d342ef6b0c30138988793b",
            214_334,
            "7d4c8966f8f47b08c7b2aaf513648f321a15753fab6e8f30bd79d1e6c921aa2f"
        ),
        // Windows on Arm runs programs for x86.
        ("windows", _) => tools!(
            "x64-win.zip",
            1_733_188,
            "68730be0813f8f35be2cca147cf7f1572662d5dcf0f5ba468e02a6dd9e85db2b",
            764_074,
            "c5d18dae371eb088da61a038ccf56a23fbd19171a319461efebeae1646c06ade"
        ),
        ("linux", "x86_64") => tools!(
            "x86_64-lin.tar.gz",
            1_027_494,
            "878a1a1e7d8336b8be60300c7218f366d9790c0d3a211b181d6d172e80b1248e",
            154_580,
            "39758f147a8e615f8c77586ce3c85a25c6728910a86612eea184fc86eb606992"
        ),
        ("linux", "aarch64") => tools!(
            "aarch64-lin.tar.gz",
            970_927,
            "8cce5579c92e77c0439f34d4f49d37b1dc7d1e7c455233398f2e7b49599f67aa",
            140_559,
            "108a3e1d15ea8ace1a7efc8751b36d0a2b5e1d8e1cf230ee2f061e3c8f1c8276"
        ),
        _ => return None,
    };
    Some(Sources {
        folder: "pico-tools-2.3.1",
        release: "https://github.com/raspberrypi/pico-sdk-tools/releases/tag/v2.3.1-0",
        programs: PICOTOOL,
        parts,
    })
}

/// Whether an installation has all parts that Blinkwright downloads.
pub(crate) fn is_complete(root: &Path) -> bool {
    [
        START,
        "lib/tinyusb/src/tusb.c",
        "lib/cyw43-driver/src/cyw43_ctrl.c",
        "lib/lwip/src/Filelists.cmake",
        "lib/mbedtls/library/sha256.c",
    ]
    .iter()
    .all(|file| root.join(file).is_file())
}

/// A board that the SDK knows, such as `pico2_w`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PicoBoard {
    pub id: String,
    /// The name of its first core for J-Link, which others understand too.
    pub chip: &'static str,
}

impl PicoBoard {
    /// Whether it can be offered. `none` of the SDK describes no board and no
    /// pins, for projects that bring their own.
    pub fn is_real(&self) -> bool {
        self.id != "none"
    }
}

/// The one that the user chose, or else the first. A wrong choice is not
/// replaced by another copy.
pub fn pico_sdk() -> Option<PathBuf> {
    match crate::choice::from_settings(Tool::PicoSdk) {
        Some(folder) => folder.join(START).is_file().then_some(folder),
        None => pico_sdks().into_iter().next(),
    }
}

/// All copies of the Pico SDK, best first.
pub fn pico_sdks() -> Vec<PathBuf> {
    let chosen = env::var_os("PICO_SDK_PATH").map(PathBuf::from);
    let mut places: Vec<_> = chosen.into_iter().collect();
    places.extend(crate::choice::own_folders(Tool::PicoSdk));
    // Raspberry Pi's extension for VS Code has one folder for each version.
    for folder in homes(&[".pico-sdk/sdk"]) {
        places.extend(children(&folder, ""));
    }
    places.extend(homes(&["pico/pico-sdk", "pico-sdk"]));
    for folder in homes(&["opt", "pico", ""]) {
        places.extend(children(&folder, "pico-sdk"));
    }
    let mut known = Vec::new();
    places.retain(|folder| {
        let Ok(real) = dunce::canonicalize(folder.join(START)) else {
            return false;
        };
        let is_new = !known.contains(&real);
        known.push(real);
        is_new
    });
    places
}

pub fn pico_version(sdk: &Path) -> Option<String> {
    let text = fs::read_to_string(sdk.join("pico_sdk_version.cmake")).ok()?;
    let number = |part: &str| {
        let (_, rest) = text.split_once(&format!("set(PICO_SDK_VERSION_{part} "))?;
        Some(rest.split(')').next()?.trim().to_owned())
    };
    let all = [number("MAJOR")?, number("MINOR")?, number("REVISION")?];
    Some(all.join("."))
}

/// Those of Raspberry Pi's extension for VS Code, one for each version.
pub(crate) fn own_picotools() -> Vec<PathBuf> {
    let homes = homes(&[".pico-sdk/picotool"]).into_iter();
    homes
        .flat_map(|folder| children(&folder, ""))
        .map(|version| version.join(PICOTOOL))
        .filter(|folder| program(folder, "picotool").is_file())
        .collect()
}

/// The version of the package around `folder`, as CMake reads it.
pub(crate) fn pico_tools_version(folder: &Path) -> Option<String> {
    let text = fs::read_to_string(folder.join("picotoolConfigVersion.cmake")).ok()?;
    let (_, rest) = text.split_once("set(PACKAGE_VERSION \"")?;
    Some(rest.split('"').next()?.to_owned())
}

/// Whether Blinkwright's `picotool` is for this SDK, or for the one that it
/// installs. Versions before 2 use none, and newer ones refuse an older one.
pub fn wants_pico_tools(sdk: Option<&Path>) -> bool {
    let Some(sdk) = sdk else { return true };
    let version = pico_version(sdk).unwrap_or_default();
    let numbers: Vec<u32> = version.split('.').flat_map(str::parse).collect();
    numbers.first() == Some(&TOOLS_VERSION[0]) && numbers.as_slice() <= &TOOLS_VERSION[..]
}

/// What a build needs.
pub fn pico(sdk: PathBuf) -> Environment {
    setup(sdk, find(Tool::PicoTools, None), false)
}

pub fn with_tools(sdk: PathBuf, picotool: Option<PathBuf>) -> Environment {
    setup(sdk, picotool, true)
}

fn setup(sdk: PathBuf, picotool: Option<PathBuf>, locked: bool) -> Environment {
    let tools = tools_folder().and_then(|tools| {
        if locked
            && let Some(path) = &picotool
            && let Some(id) = crate::lock::offline::managed(Tool::PicoTools, path)
        {
            return Some(tools.join(id));
        }
        let own = pico_tools(env::consts::OS, env::consts::ARCH)?;
        Some(tools.join(own.folder))
    });
    environment(sdk, own_picotools(), tools, picotool)
}

/// `tools` is Blinkwright's package, and `picotool` the one that is used.
fn environment(
    sdk: PathBuf,
    mut folders: Vec<PathBuf>,
    tools: Option<PathBuf>,
    picotool: Option<PathBuf>,
) -> Environment {
    let mut variables = Vec::new();
    // One that the user chose somewhere else. CMake looks into the search path
    // too, where another one can come first.
    let is_own = |picotool: &PathBuf| tools.as_ref().is_some_and(|at| picotool.starts_with(at));
    if let Some(picotool) = picotool.as_ref().filter(|picotool| !is_own(picotool))
        && let Some(package) = cmake_package(picotool)
    {
        variables.push(("picotool_DIR".into(), package.into()));
        // Those of the extension would hide it from commands.
        let is_there = |folder: &PathBuf| picotool.starts_with(folder);
        match folders.iter().position(is_there) {
            Some(at) => folders.swap(0, at),
            None => folders.clear(),
        }
    }
    if let Some(tools) = tools.filter(|_| wants_pico_tools(Some(&sdk))) {
        // CMake takes these variables as places of its packages.
        if picotool.is_some_and(|picotool| picotool.starts_with(&tools)) {
            let folder = tools.join(PICOTOOL);
            variables.push(("picotool_DIR".into(), folder.clone().into()));
            folders.insert(0, folder);
        }
        // The SDK compiles its own one if this has another version.
        let pioasm = tools.join("pioasm");
        if pioasm.is_dir() {
            variables.push(("pioasm_DIR".into(), pioasm.into()));
        }
    }
    variables.push(("PICO_SDK_PATH".into(), sdk.into()));
    Environment { folders, variables }
}

/// Where a `picotool` tells CMake about itself: beside the program, or as
/// Homebrew and Linux do it.
fn cmake_package(picotool: &Path) -> Option<PathBuf> {
    let folder = picotool.parent()?;
    let places = [
        folder.to_owned(),
        folder.parent()?.join("lib/cmake/picotool"),
    ];
    let has_package = |place: &PathBuf| place.join("picotoolConfig.cmake").is_file();
    places.into_iter().find(has_package)
}

pub fn missing_pico_sdk() -> io::Error {
    io::Error::other(
        "The Pico SDK was not found. Install it in Settings → Packages or with \
         `blinkwright install pico-sdk`, or set PICO_SDK_PATH to your own",
    )
}

/// All boards of the SDK, in order.
pub fn pico_boards(sdk: &Path) -> Vec<PicoBoard> {
    let folder = sdk.join("src/boards/include/boards");
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut boards: Vec<_> = entries
        .filter_map(|entry| {
            let path = entry.path();
            let is_header = path.extension().is_some_and(|kind| kind == "h");
            let id = path.file_stem()?.to_str().filter(|_| is_header)?.to_owned();
            let chip = chip(&fs::read_to_string(&path).ok()?);
            Some(PicoBoard { id, chip })
        })
        .collect();
    boards.sort_by(|a, b| a.id.cmp(&b.id));
    boards
}

/// The header of a board names its chip in a line for CMake.
fn chip(header: &str) -> &'static str {
    let words = |line: &str| line.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut lines = header.lines().map(words);
    if !header.contains("PICO_PLATFORM, rp2350") {
        return "RP2040_M0_0";
    }
    // The larger package has more pins.
    match lines.any(|line| line == "#define PICO_RP2350A 0") {
        true => "RP2350B_M33_0",
        false => "RP2350A_M33_0",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_the_build_the_downloaded_tools_that_suit_the_sdk() {
        let root = env::temp_dir().join(format!("blinkwright-pico-tools-{}", std::process::id()));
        let tools = root.join("pico-tools-2.3.1");
        fs::create_dir_all(tools.join("pioasm")).unwrap();
        let names = |version: &str, picotool: &Path| -> Vec<String> {
            let [major, minor, revision] = version.split('.').collect::<Vec<_>>()[..] else {
                panic!("{version}");
            };
            let text = format!(
                "set(PICO_SDK_VERSION_MAJOR {major})\nset(PICO_SDK_VERSION_MINOR {minor})\n\
                 set(PICO_SDK_VERSION_REVISION {revision})\n"
            );
            fs::write(root.join("pico_sdk_version.cmake"), text).unwrap();
            let picotool = Some(picotool.to_owned());
            let found = environment(root.clone(), Vec::new(), Some(tools.clone()), picotool);
            assert_eq!(found.folders.len(), found.variables.len().saturating_sub(2));
            let names = found.variables.into_iter().map(|(name, _)| name);
            names.collect()
        };
        let own = tools.join("picotool/picotool");
        let all = ["picotool_DIR", "pioasm_DIR", "PICO_SDK_PATH"];
        assert_eq!(names("2.3.1", &own), all);
        assert_eq!(names("2.1.0", &own), all);
        // The picotool of the user stays the one that is used.
        assert_eq!(names("2.3.1", &root.join("bin/picotool")), all[1..]);
        // An older picotool would end the build with an error.
        assert_eq!(names("2.4.0", &own), all[2..]);
        assert_eq!(names("1.5.1", &own), all[2..]);
        assert!(wants_pico_tools(None));
        // One that brings its description for CMake is named, also if another
        // one comes first in the search path.
        let package = root.join("lib/cmake/picotool");
        fs::create_dir_all(&package).unwrap();
        fs::write(package.join("picotoolConfig.cmake"), "").unwrap();
        let chosen = Some(root.join("bin/picotool"));
        let extension = vec![root.join("extension")];
        let found = environment(root.clone(), extension, Some(tools), chosen);
        assert_eq!(found.variables[0], ("picotool_DIR".into(), package.into()));
        assert!(found.folders.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reads_the_boards_of_the_sdk() {
        let old = "#define PICO_DEFAULT_LED_PIN 25\n";
        let new = "pico_board_cmake_set(PICO_PLATFORM, rp2350)\n#define PICO_RP2350A 1\n";
        assert_eq!(chip(old), "RP2040_M0_0");
        assert_eq!(chip(new), "RP2350A_M33_0");
        assert_eq!(chip(&new.replace("A 1", "A  0")), "RP2350B_M33_0");
    }
}
