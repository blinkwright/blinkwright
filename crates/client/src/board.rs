//! Creates a board of your own in a Zephyr project.

use std::path::{Path, PathBuf};

use project::zephyr::board::{self, Chip, Draft, Wiring};
use serde::Serialize;

/// What the board begins with.
#[derive(Clone, Debug)]
pub enum Start {
    /// Another board, as `west` calls it.
    Board(String),
    /// Only a chip, and what is connected to it.
    Chip(String, Wiring),
}

#[derive(Clone, Debug, Serialize)]
pub struct Created {
    pub board: String,
    pub folder: PathBuf,
    pub files: Vec<String>,
}

/// With `is_chosen`, the project is built for the board from now on.
pub fn create(
    folder: &Path,
    start: &Start,
    name: &str,
    title: &str,
    is_chosen: bool,
) -> Result<Created, String> {
    let draft = draft(folder, start, name, title)?;
    let place = board::write(folder, &draft, is_chosen)?;
    let files = draft.files.iter();
    Ok(Created {
        board: draft.id,
        folder: place,
        files: files.map(|(name, _)| name.display().to_string()).collect(),
    })
}

fn draft(folder: &Path, start: &Start, name: &str, title: &str) -> Result<Draft, String> {
    board::check_name(name)?;
    let workspace = tools::zephyr_workspace(folder)
        .ok_or("Zephyr was not found. Install it with `blinkwright install zephyr`.")?;
    let boards = crate::setup::zephyr_boards(folder);
    let own_name = |id: &str| id.split(['/', '@']).next() == Some(name);
    if boards.iter().any(|board| own_name(&board.id)) {
        return Err(format!(
            "There is already a board with the name {name}. Choose another name."
        ));
    }
    let title = if title.trim().is_empty() {
        name
    } else {
        title.trim()
    };
    match start {
        Start::Board(id) => {
            let source = boards.iter().find(|board| board.id == *id).ok_or_else(|| {
                format!("Zephyr has no board {id}. Search it with `blinkwright starters --zephyr`.")
            })?;
            board::from_board(&source.folder, id, name, title)
        }
        Start::Chip(chip, wiring) => {
            let found = Chip::find(chip).ok_or_else(|| {
                format!(
                    "A board cannot begin with only {chip} yet. Begin with a board that has this \
                     chip."
                )
            })?;
            let mapped = "zephyr/dts/bindings/mtd/zephyr,mapped-partition.yaml";
            let is_mapped = workspace.join(mapped).is_file();
            board::from_chip(found, wiring, name, title, is_mapped)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// What a file includes from beside itself.
    fn included(text: &str) -> impl Iterator<Item = &str> {
        let lines = text.lines().map(str::trim_start);
        let names = lines.filter_map(|line| line.strip_prefix("#include \""));
        names.filter_map(|rest| rest.split('"').next())
    }

    #[test]
    #[ignore = "needs an installed Zephyr"]
    fn copies_every_board_with_what_it_needs() {
        let folder = std::env::temp_dir();
        let boards = crate::setup::zephyr_boards(&folder);
        assert!(boards.len() > 500, "{} boards", boards.len());
        let mut refused = Vec::new();
        for source in &boards {
            let draft = match board::from_board(&source.folder, &source.id, "my_own", "My own") {
                Ok(draft) => draft,
                Err(why) => {
                    refused.push(why);
                    continue;
                }
            };
            let names: HashSet<_> = draft.files.iter().map(|(name, _)| name.clone()).collect();
            assert_eq!(names.len(), draft.files.len(), "{}", source.id);
            let has = |name: &str| names.contains(Path::new(name));
            assert!(has("board.yml") && has("Kconfig.my_own"), "{}", source.id);
            let mut identifiers = Vec::new();
            for (name, bytes) in &draft.files {
                let text = String::from_utf8_lossy(bytes);
                identifiers.extend(
                    text.lines()
                        .filter_map(|l| l.strip_prefix("identifier: "))
                        .map(str::to_owned),
                );
                for wanted in included(&text) {
                    let mut beside = name.with_file_name("");
                    for part in wanted.split('/') {
                        match part {
                            ".." => assert!(beside.pop(), "{}: {wanted}", source.id),
                            part => beside.push(part),
                        }
                    }
                    let was_there = source.folder.join(&beside).is_file();
                    let is_there = names.contains(&beside);
                    let place = name.display();
                    assert!(
                        is_there || !was_there,
                        "{}: {place} needs {wanted}",
                        source.id
                    );
                }
            }
            assert!(
                identifiers.contains(&draft.id),
                "{}: {identifiers:?}",
                source.id
            );
        }
        println!("{} boards, refused: {refused:#?}", boards.len());
        assert!(refused.len() < boards.len() / 100);
    }
}
