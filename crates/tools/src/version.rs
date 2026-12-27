//! Which version of a program is installed, and which others there are.

use std::{
    io::Read as _,
    path::{Path, PathBuf},
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

use crate::{
    Tool, cube, folders, idf_version,
    pico::{pico_tools_version, pico_version},
    program, zephyr_version,
};

/// A program that does not answer by then is not asked again.
const LONGEST: Duration = Duration::from_secs(10);

/// The version of the program that `find` returned, if it tells one.
pub fn version(tool: Tool, path: &Path) -> Option<String> {
    if let Some(package) = cube::package(tool) {
        return Some(package.version.to_owned());
    }
    match tool {
        Tool::PicoSdk => pico_version(path.parent()?),
        Tool::PicoTools => pico_tools_version(path.parent()?).or_else(|| {
            // Answers `picotool v2.3.1 (Darwin, …)`.
            let answer = ask(path, "version")?;
            answer
                .split_whitespace()
                .find_map(|word| number(word.strip_prefix('v')?))
        }),
        Tool::Zephyr => zephyr_version(path.parent()?.parent()?),
        Tool::ZephyrCompilers => crate::zephyr_compilers::version(path),
        Tool::EspIdf => idf_version(path.parent()?.parent()?),
        // A library, which tells its version only by its folder.
        Tool::JLink => segger(&dunce::canonicalize(path).ok()?),
        Tool::ProbeRules => None,
        // Would open its window.
        Tool::CubeMx => cube_mx(path),
        Tool::CubeMx2 => cube::cube_mx2_version(path),
        Tool::Compiler => number(&ask(path, "-dumpfullversion")?),
        _ => number(&ask(path, "--version")?),
    }
}

/// All copies of a program that `find` could choose, best first. A link and
/// its target count once.
pub fn installed(tool: Tool) -> Vec<PathBuf> {
    match tool {
        Tool::PicoSdk => {
            let all = crate::pico_sdks().into_iter();
            return all.map(|sdk| sdk.join(crate::pico::START)).collect();
        }
        Tool::EspIdf => {
            let all = crate::esp_idfs().into_iter();
            return all.map(|idf| idf.folder.join("tools/idf.py")).collect();
        }
        _ => {}
    }
    let places = folders(tool);
    let mut known = Vec::new();
    let mut found = Vec::new();
    for name in tool.programs() {
        for path in places.iter().map(|folder| program(folder, name)) {
            let Ok(real) = dunce::canonicalize(&path) else {
                continue;
            };
            if real.is_file() && !known.contains(&real) {
                known.push(real);
                found.push(path);
            }
        }
    }
    found
}

pub(crate) fn ask(path: &Path, argument: &str) -> Option<String> {
    let mut child = crate::background(path)
        .arg(argument)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    // The answers are short, so none fills the pipe.
    while child.try_wait().ok()?.is_none() {
        if start.elapsed() > LONGEST {
            child.kill().ok();
            child.wait().ok();
            return None;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let mut text = Vec::new();
    child.stdout?.read_to_end(&mut text).ok()?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

/// The first number with a dot in it.
fn number(text: &str) -> Option<String> {
    text.split_whitespace().find_map(|word| {
        let end = word.find(|c: char| !c.is_ascii_digit() && c != '.');
        let digits = word[..end.unwrap_or(word.len())].trim_end_matches('.');
        let is_version = digits.contains('.') && digits.starts_with(|c: char| c.is_ascii_digit());
        is_version.then(|| digits.to_owned())
    })
}

/// macOS knows the version of an application.
fn cube_mx(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path.parent()?.parent()?.join("Info.plist")).ok()?;
    let (_, rest) = text.split_once("<key>CFBundleShortVersionString</key>")?;
    number(rest.split_once("<string>")?.1.split('<').next()?)
}

/// SEGGER's folders have names such as `JLink_V1014` and `JLink_Linux_V810a_x86_64`.
fn segger(path: &Path) -> Option<String> {
    let folder = path.parent()?.file_name()?.to_str()?;
    let version = folder.split('_').find_map(|part| {
        let part = part.strip_prefix('V')?;
        let end = part.find(|c: char| !c.is_ascii_digit());
        let (digits, letter) = part.split_at(end.unwrap_or(part.len()));
        (digits.len() >= 3).then_some((digits, letter))
    });
    let (digits, letter) = version?;
    let (major, minor) = digits.split_at(digits.len() - 2);
    Some(format!("{major}.{minor}{letter}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_programs_answer() {
        for (text, version) in [
            ("16.2.1\n", "16.2.1"),
            ("cmake version 4.5.1\n\nCMake suite", "4.5.1"),
            ("1.13.0.git.kitware.jobserver-1\n", "1.13.0"),
            ("QEMU emulator version 11.2.0\n", "11.2.0"),
            ("Ubuntu clangd version 18.1.3 (1ubuntu1)", "18.1.3"),
            (
                "\u{1b}[39;49m\u{1b}[0mSTM32CubeProgrammer version: 2.24.0 \n",
                "2.24.0",
            ),
        ] {
            assert_eq!(number(text).as_deref(), Some(version), "{text}");
        }
        assert_eq!(number("no answer"), None);
    }

    #[test]
    fn reads_the_version_of_segger_from_its_folder() {
        let read = |folder: &str| segger(&Path::new("/opt").join(folder).join("lib.so"));
        assert_eq!(read("JLink_V1014").as_deref(), Some("10.14"));
        assert_eq!(read("JLink_Linux_V810a_x86_64").as_deref(), Some("8.10a"));
        assert_eq!(read("JLink"), None);
    }

    #[test]
    fn the_chosen_program_is_one_of_the_installed() {
        for tool in [Tool::Compiler, Tool::Clangd] {
            let found = crate::find(tool, None);
            assert_eq!(installed(tool).first().cloned(), found);
        }
    }
}
