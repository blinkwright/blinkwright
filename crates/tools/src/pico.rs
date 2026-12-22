//! The SDK of Raspberry Pi for the RP2040 and the RP2350.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use crate::{
    Environment, children,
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

pub fn pico_sdk() -> Option<PathBuf> {
    let chosen = env::var_os("PICO_SDK_PATH").map(PathBuf::from);
    let mut places: Vec<_> = chosen.into_iter().collect();
    // Raspberry Pi's extension for VS Code has one folder for each version.
    for folder in homes(&[".pico-sdk/sdk"]) {
        places.extend(children(&folder, ""));
    }
    places.extend(homes(&["pico/pico-sdk", "pico-sdk"]));
    for folder in homes(&["opt", "pico", ""]) {
        places.extend(children(&folder, "pico-sdk"));
    }
    // The user's own installation is used first.
    places.extend(tools_folder().map(|tools| tools.join(PICO_SDK.folder)));
    let is_sdk = |folder: &PathBuf| folder.join(START).is_file();
    places.into_iter().find(is_sdk)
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

/// What a build needs. `picotool` turns a program into a UF2 file.
pub fn pico(sdk: PathBuf) -> Environment {
    let mut folders = Vec::new();
    for folder in homes(&[".pico-sdk/picotool"]) {
        let versions = children(&folder, "").into_iter();
        let versions = versions.map(|version| version.join("picotool"));
        folders.extend(versions.filter(|folder| program(folder, "picotool").is_file()));
    }
    Environment {
        folders,
        variables: vec![("PICO_SDK_PATH".into(), sdk.into())],
    }
}

pub fn missing_pico_sdk() -> io::Error {
    io::Error::other(
        "The Pico SDK was not found. Install it in Settings → Tools or with \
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
    fn reads_the_boards_of_the_sdk() {
        let old = "#define PICO_DEFAULT_LED_PIN 25\n";
        let new = "pico_board_cmake_set(PICO_PLATFORM, rp2350)\n#define PICO_RP2350A 1\n";
        assert_eq!(chip(old), "RP2040_M0_0");
        assert_eq!(chip(new), "RP2350A_M33_0");
        assert_eq!(chip(&new.replace("A 1", "A  0")), "RP2350B_M33_0");
    }
}
