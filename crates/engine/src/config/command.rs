//! Finds in the files of a build how Zephyr and ESP-IDF call their own menu.

use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufRead as _, BufReader},
    path::{Path, PathBuf},
};

use serde::Serialize;

use crate::{Error, Result};

#[derive(Debug, PartialEq, Serialize)]
pub struct Menu {
    #[serde(skip)]
    pub python: PathBuf,
    pub environment: BTreeMap<String, String>,
    /// More variables, as JSON.
    pub environment_file: Option<String>,
    /// The folder of Zephyr's library. ESP-IDF has it in its Python.
    pub library: Option<PathBuf>,
    /// The first Kconfig file.
    pub root: String,
    /// Old names of options, which ESP-IDF also writes.
    pub renames: Option<String>,
}

pub fn is_there(build: &Path) -> bool {
    line(build).is_some()
}

pub fn read(build: &Path) -> Result<Menu> {
    line(build).and_then(|line| parse(&line)).ok_or_else(|| {
        Error(format!(
            "{} does not tell how to read the options. Build the project again",
            build.display()
        ))
    })
}

/// What Ninja runs for `menuconfig`.
fn line(build: &Path) -> Option<String> {
    let file = BufReader::new(File::open(build.join("build.ninja")).ok()?);
    file.lines().map_while(std::io::Result::ok).find(|line| {
        let is_menu = line.contains("menuconfig.py") || line.contains("--menuconfig");
        is_menu && line.contains("COMMAND = ") && line.contains(" -E env ")
    })
}

fn parse(line: &str) -> Option<Menu> {
    let line = line
        .replace("$ ", " ")
        .replace("$:", ":")
        .replace("$$", "$");
    let (_, line) = line.split_once(" -E env ")?;
    let words = words(line);
    let split = words.iter().position(|word| !word.contains('='))?;
    let (variables, mut command) = words.split_at(split);
    // On Windows, Zephyr puts the terminal of Git in front if it is installed.
    if command[0].to_lowercase().ends_with("winpty.exe") {
        command = &command[1..];
    }
    let variables = variables.iter().filter_map(|word| word.split_once('='));
    let after = |name: &str| {
        let place = command.iter().position(|word| word == name)?;
        command.get(place + 1).cloned()
    };
    let script = Path::new(command.get(1)?);
    let is_zephyr = script.ends_with("menuconfig.py");
    Some(Menu {
        python: command.first()?.into(),
        environment: variables.map(|(k, v)| (k.into(), v.into())).collect(),
        environment_file: after("--env-file"),
        library: script.parent().filter(|_| is_zephyr).map(Into::into),
        root: match is_zephyr {
            true => command.get(2)?.clone(),
            false => after("--kconfig")?,
        },
        renames: after("--sdkconfig-rename"),
    })
}

/// Splits a line as the shell does. On Windows, a backslash belongs to a path.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut letters = line.chars();
    while let Some(letter) = letters.next() {
        match (letter, quote) {
            (_, Some(open)) if letter == open => quote = None,
            ('"', None) | ('\'', None) if letter == '"' || !cfg!(windows) => {
                quote = Some(letter);
                word.get_or_insert_default();
            }
            ('\\', None | Some('"')) if !cfg!(windows) => {
                word.get_or_insert_default().extend(letters.next());
            }
            (' ', None) => words.extend(word.take()),
            _ => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_command_of_zephyr() {
        // CMake writes for the shell of the computer.
        let nothing = if cfg!(windows) { "\"\"" } else { "''" };
        let menu = parse(&format!(
            "  COMMAND = cd /b && /usr/bin/cmake -E env A=1 EMPTY= LIST={nothing} \
             \"BASE=/my$ files\" /venv/python3 /z/scripts/kconfig/menuconfig.py /z/Kconfig"
        ))
        .unwrap();
        assert_eq!(menu.python, Path::new("/venv/python3"));
        assert_eq!(menu.root, "/z/Kconfig");
        assert_eq!(menu.library, Some("/z/scripts/kconfig".into()));
        let wanted = [
            ("A", "1"),
            ("BASE", "/my files"),
            ("EMPTY", ""),
            ("LIST", ""),
        ];
        let found = menu.environment.iter().map(|(k, v)| (&**k, &**v));
        assert!(found.eq(wanted));
    }

    #[test]
    fn skips_the_terminal_of_git() {
        let menu = parse(
            "  COMMAND = C:\\WINDOWS\\system32\\cmd.exe /C \"cd /D C:\\b && C:\\cmake.exe -E env A=1 \
             \"C:/Program$ Files/Git/usr/bin/winpty.exe\" C:/venv/python.exe \
             C:/z/scripts/kconfig/menuconfig.py C:/z/Kconfig\"",
        )
        .unwrap();
        assert_eq!(menu.python, Path::new("C:/venv/python.exe"));
        assert_eq!(menu.library, Some("C:/z/scripts/kconfig".into()));
        assert_eq!(menu.root, "C:/z/Kconfig");
    }

    #[test]
    fn reads_the_command_of_esp_idf() {
        let menu = parse(
            "  COMMAND = python prepare.py && cmake -E env KCONFIG_CONFIG=/p/sdkconfig /e/python \
             -m kconfgen --kconfig /idf/Kconfig --sdkconfig-rename /idf/rename --env-file \
             /b/config.env --menuconfig",
        )
        .unwrap();
        assert_eq!(menu.root, "/idf/Kconfig");
        assert_eq!(menu.environment_file.as_deref(), Some("/b/config.env"));
        assert_eq!(menu.renames.as_deref(), Some("/idf/rename"));
        assert_eq!((menu.library, menu.python), (None, "/e/python".into()));
    }
}
