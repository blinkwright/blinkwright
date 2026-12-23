//! What Zephyr knows about the board and what it made of it, beside the files of
//! the project. Only to look at: the build replaces these files, and those of
//! the board belong to all projects.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::files::Entry;

/// Those that answer a question. The others are for the build itself.
const RESULTS: [&str; 6] = [
    "zephyr.dts",
    ".config",
    "include/generated/zephyr/autoconf.h",
    "include/generated/zephyr/devicetree_generated.h",
    "zephyr.map",
    "runners.yaml",
];
const BOARD: [&str; 5] = ["dts", "dtsi", "yml", "yaml", "cmake"];
const LARGEST: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Origin {
    Build,
    Zephyr,
}

impl Origin {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Build => {
                "Only to look at, because each build makes this file again. Your changes belong in the project."
            }
            Self::Zephyr => {
                "Only to look at, because all projects share this file. Your changes belong in an overlay."
            }
        }
    }
}

/// The folder in which Zephyr builds the program, also beside a bootloader.
fn build_folder(folder: &Path) -> Option<PathBuf> {
    let calls = language::compile_commands(folder)?;
    let build = calls.parent()?;
    build.join("zephyr").is_dir().then(|| build.to_owned())
}

/// The folders with the description of the board.
fn board_folders(build: &Path) -> Vec<PathBuf> {
    let file = build.join("build_info.yml");
    let is_small = fs::metadata(&file).is_ok_and(|about| about.len() <= LARGEST);
    let text = is_small.then(|| fs::read_to_string(file).ok()).flatten();
    let text = text.unwrap_or_default();
    let mut lines = text.lines().skip_while(|line| *line != "  board:").skip(1);
    let board: Vec<_> = lines
        .by_ref()
        .take_while(|line| line.starts_with("   "))
        .collect();
    let paths = board
        .iter()
        .skip_while(|line| line.trim() != "path:")
        .skip(1);
    let paths = paths.map_while(|line| line.trim().strip_prefix("- "));
    let paths = paths.map(|path| PathBuf::from(path.trim_matches(['\'', '"'])));
    paths.filter(|path| path.is_dir()).collect()
}

fn file(path: PathBuf) -> Option<Entry> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    path.is_file().then_some(Entry {
        name,
        path,
        children: None,
    })
}

fn folder(name: String, path: PathBuf, children: Vec<Entry>) -> Option<Entry> {
    (!children.is_empty()).then_some(Entry {
        name,
        path,
        children: Some(children),
    })
}

/// For the end of the file tree. `None` before the first build.
pub fn entry(project: &Path) -> Option<Entry> {
    let build = build_folder(project)?;
    let results = build.join("zephyr");
    let mut parts = Vec::new();
    for board in board_folders(&build) {
        let inside = fs::read_dir(&board).into_iter().flatten().flatten();
        let mut files: Vec<_> = inside.map(|entry| entry.path()).collect();
        files.retain(|path| {
            let kind = path.extension().and_then(|kind| kind.to_str());
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            kind.is_some_and(|kind| BOARD.contains(&kind))
                || name.starts_with("Kconfig")
                || name.ends_with("_defconfig")
        });
        files.sort();
        let name = board.file_name().unwrap_or_default().to_string_lossy();
        let files = files.into_iter().filter_map(file).collect();
        parts.extend(folder(format!("Board {name}"), board.clone(), files));
    }
    let made = RESULTS.iter().filter_map(|name| file(results.join(name)));
    let made = made.collect();
    parts.extend(folder("Result of the build".into(), results, made));
    folder("Zephyr (read only)".into(), project.join("build"), parts)
}

/// Whether a file is only to look at, and why.
pub fn origin(project: &Path, path: &Path) -> Option<Origin> {
    let build = build_folder(project)?;
    if path.starts_with(&build) {
        return Some(Origin::Build);
    }
    let boards = board_folders(&build);
    // A project can have boards of its own.
    let is_board = boards.iter().any(|board| path.starts_with(board));
    (is_board && !path.starts_with(project)).then_some(Origin::Zephyr)
}

#[cfg(test)]
mod tests {
    use super::{Origin, entry, origin};
    use std::fs;

    #[test]
    fn shows_the_board_and_what_the_build_made() {
        let folder = std::env::temp_dir().join(format!("blinkwright-built-{}", std::process::id()));
        let project = folder.join("app");
        let write = |name: &str, text: &str| {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        };
        let main = write("app/src/main.c", "");
        assert!(entry(&project).is_none() && origin(&project, &main).is_none());
        write("app/build/compile_commands.json", "[]");
        write("app/build/CMakeCache.txt", "");
        let result = write("app/build/zephyr/zephyr.dts", "/ { };");
        let board = write("zephyr/boards/nordic/dk/dk.dts", "/ { };");
        write("zephyr/boards/nordic/dk/doc.rst", "");
        let place = board.parent().unwrap().display();
        write(
            "app/build/build_info.yml",
            &format!(
                "cmake:\n  board:\n    name: 'dk'\n    path:\n     - '{place}'\n    revision: ''\n  devicetree:\n    files:\n     - '/x'\n"
            ),
        );
        let entry = entry(&project).unwrap();
        let parts = entry.children.unwrap();
        let names: Vec<_> = parts.iter().map(|part| part.name.as_str()).collect();
        assert_eq!(names, ["Board dk", "Result of the build"]);
        assert_eq!(parts[0].children.as_ref().unwrap().len(), 1);
        assert_eq!(origin(&project, &result), Some(Origin::Build));
        assert_eq!(origin(&project, &board), Some(Origin::Zephyr));
        assert_eq!(origin(&project, &main), None);
        fs::remove_dir_all(folder).unwrap();
    }
}
