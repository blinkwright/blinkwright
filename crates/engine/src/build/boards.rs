//! Zephyr board discovery, separate from the build and its compiler.
use std::{collections::HashMap, io, path::Path, process::Command, sync::atomic::AtomicBool};

use crate::{Result, error};
use api::BoardEntry;

const MAX_BOARDS: usize = 32768;
const MAX_BYTES: usize = 4 * 1024 * 1024;

pub(super) fn zephyr(
    folder: &Path,
    compiler: Option<&Path>,
    stop: &AtomicBool,
) -> Result<Vec<BoardEntry>> {
    let workspace = tools::zephyr_workspace(folder);
    let environment = match tools::zephyr(folder, compiler) {
        Ok(environment) => environment,
        Err(why) => return local(folder, workspace.as_deref(), why),
    };
    let program = super::west(&environment);
    let ask = |with_own: bool| {
        let mut west = Command::new(&program);
        environment.apply(&mut west, tools::search_path_for_builds(compiler));
        if let Some(workspace) = &workspace {
            west.current_dir(workspace);
        }
        west.args(["boards", "-f", "{name}|{full_name}|{qualifiers}"]);
        if with_own {
            west.arg("--board-root").arg(folder);
        }
        crate::discovery::query(&mut west, Some(stop))
    };
    let has_own = !project::zephyr::board::own(folder).is_empty();
    let mut output = match ask(has_own) {
        Err(why) if why.kind() == io::ErrorKind::NotFound => {
            return local(folder, workspace.as_deref(), why);
        }
        result => result?,
    };
    // One bad board of the project must not hide all of Zephyr.
    let is_bad = has_own && !output.status.success();
    if is_bad {
        output = ask(false)?;
    }
    if !output.status.success() {
        let why = String::from_utf8_lossy(&output.stderr);
        return error(format!("west: {}", why.trim()));
    }
    let mut boards = read_boards(&String::from_utf8_lossy(&output.stdout))?;
    if let Some(workspace) = workspace {
        let mut described = tools::zephyr_boards(&workspace);
        let own = tools::own_boards(folder, &workspace);
        if is_bad {
            // The build tells what is wrong with it.
            boards.extend(own.iter().map(|board| BoardEntry {
                id: board.id.clone(),
                name: board.name.clone(),
                manufacturer: String::new(),
                family: String::new(),
            }));
        }
        described.extend(own);
        add_makers(&mut boards, &described);
    }
    Ok(boards)
}

/// Without west or a compiler, offer only identifiers written by the SDK
/// or the project. Missing SDK versions must still be reported.
fn local(folder: &Path, workspace: Option<&Path>, why: io::Error) -> Result<Vec<BoardEntry>> {
    let Some(workspace) = workspace else {
        return Err(why.into());
    };
    let mut found = tools::own_boards(folder, workspace);
    found.extend(tools::zephyr_boards(workspace));
    if found.is_empty() {
        return Err(why.into());
    }
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found.dedup_by(|a, b| a.id == b.id);
    let mut bytes = 0;
    for board in &found {
        bytes += board.id.len() + board.name.len() + board.manufacturer.len() + board.family.len();
        if found.len() > MAX_BOARDS || bytes > MAX_BYTES {
            return error("Zephyr board list is too large. Check the board metadata.");
        }
    }
    Ok(found
        .into_iter()
        .map(|one| BoardEntry {
            id: one.id,
            name: one.name,
            manufacturer: one.manufacturer,
            family: one.family,
        })
        .collect())
}

/// West does not tell who makes the chip of a board.
fn add_makers(boards: &mut [BoardEntry], described: &[tools::ZephyrBoard]) {
    let short = |id: &str| id.split(['/', '@']).next().unwrap_or_default().to_owned();
    let known: HashMap<_, _> = described.iter().map(|one| (short(&one.id), one)).collect();
    for board in boards {
        let one = known.get(&short(&board.id));
        board.manufacturer = one.map_or("Other", |one| &one.manufacturer).into();
        board.family = one.map_or(String::new(), |one| one.family.clone());
    }
}

/// A board with several chips or cores has several names.
fn read_boards(text: &str) -> Result<Vec<BoardEntry>> {
    let mut budget = MAX_BYTES;
    let mut boards = Vec::new();
    for line in text.lines() {
        let mut parts = line.split('|');
        let (Some(id), Some(name), Some(variants)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let id = id.trim();
        if id.is_empty() || parts.next().is_some() || variants.contains("{qualifiers}") {
            return error("Unexpected board format. Check the output of west boards.");
        }
        let variants = variants.split(',').map(str::trim).filter(|v| !v.is_empty());
        let name = name.trim();
        let mut add = |id: String| -> Result<()> {
            // A long board name can be repeated for thousands of qualifiers.
            let bytes = id.len() + name.len();
            if boards.len() >= MAX_BOARDS || bytes > budget {
                return error("Zephyr board list is too large. Check the output of west boards.");
            }
            budget -= bytes;
            boards.push(BoardEntry {
                id,
                name: name.to_owned(),
                manufacturer: String::new(),
                family: String::new(),
            });
            Ok(())
        };
        if variants.clone().nth(1).is_none() {
            add(id.to_owned())?;
        } else {
            for variant in variants {
                add(format!("{id}/{variant}"))?;
            }
        }
    }
    if boards.is_empty() {
        return error("No board descriptions found. Check the SDK and the output of west boards.");
    }
    boards.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(boards)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rejects_excessive_board_name_expansion() {
        let line = format!("board|{}|{}", "a".repeat(8192), "cpu,".repeat(1024));
        assert!(read_boards(&line).is_err());
    }

    #[test]
    fn lists_boards_with_their_variants() {
        let text = "bbc_microbit|micro:bit|nrf51822\n\
                    nrf5340dk|nRF5340 DK|nrf5340/cpuapp,nrf5340/cpunet\n";
        let boards = read_boards(text).unwrap();
        let ids: Vec<_> = boards.iter().map(|board| board.id.as_str()).collect();
        let dk = ["nrf5340dk/nrf5340/cpuapp", "nrf5340dk/nrf5340/cpunet"];
        assert_eq!(ids, ["bbc_microbit", dk[0], dk[1]]);
        assert_eq!(boards[0].name, "micro:bit");
    }

    #[test]
    fn west_preserves_qualified_names_and_rejects_an_unknown_format() {
        let sample = include_str!("../../tests/fixtures/west-boards-4.4.txt");
        let text = sample.replace(',', ", ").replace('\n', "\r\n");
        let boards = read_boards(&text).unwrap();
        assert_eq!(boards.len(), 6);
        assert_eq!(boards[2].id, "nrf5340dk/nrf5340/cpuapp/ns");
        assert!(read_boards("name,board,variants").is_err());
        assert!(read_boards("board|test|{qualifiers}").is_err());
    }

    #[test]
    fn lists_local_boards_without_a_compiler_or_west() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let project = root.join("app");
        let list = || local(&project, Some(root), io::Error::other("missing west"));
        assert_eq!(list().unwrap_err().to_string(), "missing west");
        let own = project.join("boards/acme/custom");
        let sdk = root.join("zephyr/boards/acme/example");
        for (dir, id) in [(own, "custom"), (sdk, "example/soc/cpu0")] {
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("board.yml"), "board:\n  name: board\n").unwrap();
            fs::write(
                dir.join("board.yaml"),
                format!("identifier: {id}\narch: arm\n"),
            )
            .unwrap();
        }
        let boards = list().unwrap();
        assert_eq!(boards.len(), 2);
        assert_eq!(boards[0].id, "custom");
        assert_eq!(boards[1].id, "example/soc/cpu0");
    }
}
