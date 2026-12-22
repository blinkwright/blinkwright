//! The SDK of Raspberry Pi for the RP2040 and the RP2350.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use crate::{Environment, children, frameworks::homes, program};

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
    let is_sdk = |folder: &PathBuf| folder.join("pico_sdk_init.cmake").is_file();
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
        "The Pico SDK was not found. Get it with `git clone --recurse-submodules \
         https://github.com/raspberrypi/pico-sdk` in your home folder, or set PICO_SDK_PATH",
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
