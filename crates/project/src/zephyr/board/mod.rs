//! A board of your own in a Zephyr project, so that Git keeps it and nobody
//! changes the files of Zephyr. It begins as a copy of a board that exists, or
//! with only a chip and what is connected to it.

mod chip;
mod copy;
mod describe;

use std::{
    fs,
    path::{Path, PathBuf},
};

pub use chip::{CHIPS, Chip, Pin, Wiring, from_chip};
pub use copy::from_board;
use toml_edit::{DocumentMut, value};

/// Zephyr looks here, below each folder that `BOARD_ROOT` names.
const FOLDER: &str = "boards";
const LONGEST_NAME: usize = 40;

/// A board that is not written yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub name: String,
    /// What `west build -b` takes, such as `sensor/nrf52832`.
    pub id: String,
    /// Relative to the folder of the board.
    pub files: Vec<(PathBuf, Vec<u8>)>,
}

/// Also part of file names, and in capitals of options of Kconfig.
pub fn check_name(name: &str) -> Result<(), String> {
    let first = name.bytes().next().is_some_and(|c| c.is_ascii_lowercase());
    let rest = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_';
    let is_reserved = ["shields", "common", "deprecated"].contains(&name);
    if first && !is_reserved && name.len() <= LONGEST_NAME && name.bytes().all(rest) {
        return Ok(());
    }
    Err(format!(
        "Name the board with up to {LONGEST_NAME} small letters, digits and underscores, beginning \
         with a letter, such as my_sensor."
    ))
}

/// The text goes between quotes into files of Zephyr.
fn check_title(title: &str) -> Result<(), String> {
    let is_plain = !title.contains(|c: char| c.is_control() || "\"\\".contains(c));
    if is_plain && !title.trim().is_empty() && title.len() <= 80 {
        return Ok(());
    }
    Err("Describe the board in one short line without quotation marks.".into())
}

/// The folders of the boards that the project brings. VS Code puts them into
/// one more folder, with the name of the manufacturer.
pub fn own(project: &Path) -> Vec<PathBuf> {
    let children = |folder: &Path| -> Vec<PathBuf> {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        let folders = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
        folders.map(|entry| entry.path()).collect()
    };
    let is_board = |folder: &PathBuf| folder.join("board.yml").is_file();
    let (mut boards, groups): (Vec<_>, Vec<_>) = children(&project.join(FOLDER))
        .into_iter()
        .partition(is_board);
    boards.extend(
        groups
            .iter()
            .flat_map(|group| children(group))
            .filter(is_board),
    );
    boards.sort();
    boards
}

/// Whether Zephyr finds the boards of the project only if it is told where they
/// are. The extension of VS Code does that, so many projects do not.
pub fn needs_root(project: &Path) -> bool {
    let lists = fs::read_to_string(project.join("CMakeLists.txt")).unwrap_or_default();
    !own(project).is_empty() && matches!(with_board_root(&lists), Ok(Some(_)))
}

/// What `west build -b` takes, if the project has one board with one variant.
/// Then nobody needs to choose.
pub fn only(project: &Path) -> Option<String> {
    let [folder] = &own(project)[..] else {
        return None;
    };
    let entries = fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| entry.path());
    let is_yaml = |path: &PathBuf| path.extension().is_some_and(|e| e == "yaml" || e == "yml");
    let mut names = entries.filter(is_yaml).filter_map(|path| {
        let text = fs::read_to_string(path).ok()?;
        let name = text
            .lines()
            .find_map(|line| line.strip_prefix("identifier:"))?;
        Some(name.trim().trim_matches(['"', '\'']).to_owned())
    });
    names.next().filter(|_| names.next().is_none())
}

/// Tells CMake that the project has boards. `None` if it does already.
fn with_board_root(text: &str) -> Result<Option<String>, String> {
    let is_code = |line: &&str| !line.trim_start().starts_with('#');
    let mut lines = text.lines().filter(is_code);
    if lines.any(|line| line.contains("BOARD_ROOT") && line.contains("CMAKE_CURRENT_")) {
        return Ok(None);
    }
    let compact = |line: &str| line.replace([' ', '\t'], "").to_ascii_lowercase();
    let start = text
        .split_inclusive('\n')
        .scan(0, |start, line| {
            let here = *start;
            *start += line.len();
            Some((here, line))
        })
        .find(|(_, line)| compact(line).starts_with("find_package(zephyr"));
    let Some((start, _)) = start else {
        return Err(
            "CMakeLists.txt does not call find_package(Zephyr), so the board cannot be added."
                .into(),
        );
    };
    let ending = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let own = format!("list(APPEND BOARD_ROOT ${{CMAKE_CURRENT_LIST_DIR}}){ending}");
    Ok(Some(format!("{}{own}{}", &text[..start], &text[start..])))
}

/// The project file with the new board. The rest of the file stays as it is.
fn with_board(text: &str, id: &str) -> Result<String, String> {
    let mut file: DocumentMut = text
        .parse()
        .map_err(|why| format!("{} cannot be read: {why}", crate::FILE_NAME))?;
    file["target"]["board"] = value(id);
    // The chip that was chosen before can be another one.
    if file["target"].get("chip").is_some() {
        file["target"]["chip"] = value("");
    }
    Ok(file.to_string())
}

/// Writes the board into the project, and with `is_chosen` builds for it from
/// now on. Gives the folder of the board. Nothing is changed if a part fails.
pub fn write(project: &Path, draft: &Draft, is_chosen: bool) -> Result<PathBuf, String> {
    if crate::system(project) != crate::System::Zephyr {
        return Err("Only projects of Zephyr can have a board of their own.".into());
    }
    let failed = |path: &Path, why: std::io::Error| {
        format!("{}: {}", path.display(), storage::explain(&why))
    };
    let boards = project.join(FOLDER);
    let folder = boards.join(&draft.name);
    if folder.exists() {
        return Err(format!(
            "The project already has a folder boards/{}. Choose another name.",
            draft.name
        ));
    }
    let lists = project.join("CMakeLists.txt");
    let before = fs::read_to_string(&lists).map_err(|why| failed(&lists, why))?;
    let after = with_board_root(&before)?;
    let file = project.join(crate::FILE_NAME);
    let chosen = match is_chosen {
        true if file.is_file() => {
            let text = fs::read_to_string(&file).map_err(|why| failed(&file, why))?;
            Some(with_board(&text, &draft.id)?)
        }
        true => Some(with_board("", &draft.id)?),
        false => None,
    };
    // Zephyr must never find half a board.
    let half = boards.join(format!(".{}-new", draft.name));
    let work = || -> Result<(), String> {
        for (name, bytes) in &draft.files {
            let path = half.join(name);
            let parent = path.parent().unwrap_or(&half);
            fs::create_dir_all(parent).map_err(|why| failed(parent, why))?;
            fs::write(&path, bytes).map_err(|why| failed(&path, why))?;
        }
        fs::rename(&half, &folder).map_err(|why| failed(&folder, why))?;
        if let Some(text) = &after {
            storage::replace(&lists, text).map_err(|why| failed(&lists, why))?;
        }
        if let Some(text) = &chosen {
            storage::replace(&file, text).map_err(|why| failed(&file, why))?;
        }
        Ok(())
    };
    if let Err(why) = work() {
        // Both were made here, a moment ago.
        fs::remove_dir_all(&half).ok();
        fs::remove_dir_all(&folder).ok();
        if after.is_some() {
            storage::replace(&lists, &before).ok();
        }
        return Err(why);
    }
    Ok(folder)
}

#[cfg(test)]
mod tests;
