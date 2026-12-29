//! Which boards stand first in a new project. No list of names is kept here:
//! the order is counted in the files of Zephyr and of ST, so a later version of
//! them changes it by itself.
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

use tools::ZephyrBoard;

use super::target::{Found, Target};
use crate::targets::Entry;

const CHIPS_OF_A_MAKER: usize = 2;
const RECENT: usize = 3;

pub(super) type First = Vec<(&'static str, Vec<String>)>;

/// The keys of the entries to show above all others.
pub(super) fn first(entries: &[Entry<Target>], found: &Found) -> First {
    let emulators = entries.iter().filter(|entry| entry.item.is_kind(3));
    let mut first = vec![
        ("Good to start with", common(entries, found)),
        (
            "No board at hand",
            emulators.map(|entry| entry.key.clone()).collect(),
        ),
    ];
    first.retain(|(_, keys)| !keys.is_empty());
    first
}

/// What the last projects were made for, also if no list knows it. Takes a
/// moment if a folder does not answer.
pub(super) fn recent(projects: &[PathBuf]) -> Vec<String> {
    let mut keys = Vec::new();
    for (_, key) in client::lately::ask(projects, target_of) {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

/// The same with the boards of the last projects at the top.
pub(super) fn after_recent(
    first: &First,
    recent: &[String],
    is_known: impl Fn(&str) -> bool,
) -> First {
    let recent = recent.iter().filter(|key| is_known(key));
    let recent: Vec<_> = recent.take(RECENT).cloned().collect();
    let recent = (!recent.is_empty()).then_some(("You used these lately", recent));
    recent.into_iter().chain(first.iter().cloned()).collect()
}

fn target_of(folder: &Path) -> Option<String> {
    let file = std::fs::read_to_string(folder.join(project::FILE_NAME)).ok()?;
    let value = |name| settings::text_in(&file, "target", name).filter(|text| !text.is_empty());
    Some(value("board").or_else(|| value("chip"))?.to_lowercase())
}

/// A board that the maker of the chip sells itself.
struct Candidate {
    key: String,
    maker: String,
    chip: String,
    /// How many boards of all makers carry its chip.
    carried: usize,
    /// How many samples are built for it.
    samples: u32,
    frameworks: usize,
}

/// Of each main maker the chips that are on the most boards, each with the board
/// for which the most samples are made.
fn common(entries: &[Entry<Target>], found: &Found) -> Vec<String> {
    let mut chips = BTreeMap::<(String, String), Candidate>::new();
    for one in candidates(entries, found) {
        let place = (one.maker.clone(), one.chip.clone());
        let is_better = |known: &Candidate| merit(&one) > merit(known);
        if chips.get(&place).is_none_or(is_better) {
            chips.insert(place, one);
        }
    }
    let mut keys = Vec::new();
    for maker in tools::FIRST_MAKERS {
        let own = chips.values().filter(|one| one.maker == maker);
        let mut own: Vec<_> = own.collect();
        own.sort_by_key(|one| Reverse((one.carried + one.samples as usize, one.frameworks)));
        let own = own.into_iter().take(CHIPS_OF_A_MAKER);
        keys.extend(own.map(|one| one.key.clone()));
    }
    keys
}

fn merit(one: &Candidate) -> (u32, usize, Reverse<usize>) {
    (one.samples, one.frameworks, Reverse(one.key.len()))
}

fn candidates(entries: &[Entry<Target>], found: &Found) -> Vec<Candidate> {
    let mut carriers = HashMap::<&str, HashSet<String>>::new();
    for board in &found.boards {
        let names = carriers.entry(&board.soc).or_default();
        names.insert(plain(&board.id));
    }
    let samples = |board: &ZephyrBoard| found.mentions.get(&board.id).copied().unwrap_or(0);
    let mut twins = HashMap::<String, &ZephyrBoard>::new();
    for board in found.boards.iter().filter(|board| is_of_maker(board)) {
        let twin = twins.entry(plain(&board.id)).or_insert(board);
        if samples(board) > samples(twin) {
            *twin = board;
        }
    }
    let new = |entry: &Entry<Target>, chip: &str, board: Option<&ZephyrBoard>| Candidate {
        key: entry.key.clone(),
        maker: entry.maker.to_string(),
        chip: chip.to_owned(),
        carried: board.map_or(0, |board| carriers[board.soc.as_str()].len()),
        samples: board.map_or(0, samples),
        frameworks: entry.frameworks.len(),
    };
    let known = entries.iter().filter_map(|entry| match &entry.item {
        Target::Board(board) if is_of_maker(board) => Some(new(entry, &board.soc, Some(board))),
        Target::Starter(one) if !one.emulated() && !one.chip.is_empty() => {
            // Zephyr knows the same board by nearly the same name.
            let twin = twins.get(&plain(one.board()?)).copied();
            let chip = twin.map_or(one.chip, |board| &board.soc);
            Some(new(entry, chip, twin))
        }
        _ => None,
    });
    known.collect()
}

fn is_of_maker(board: &ZephyrBoard) -> bool {
    tools::maker(&board.vendor) == board.manufacturer
}

/// `NUCLEO-F401RE` and `nucleo_f401re/stm32f401xe` are one board.
fn plain(name: &str) -> String {
    let name = name.split(['/', '@']).next().unwrap_or(name);
    let letters = name.chars().filter(char::is_ascii_alphanumeric);
    letters.map(|c| c.to_ascii_lowercase()).collect()
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, fs};

    use super::{super::target, Found, ZephyrBoard, after_recent, first, recent};

    fn board(id: &str, vendor: &str, maker: &str) -> ZephyrBoard {
        ZephyrBoard {
            id: id.into(),
            name: id.into(),
            soc: id.split('/').nth(1).unwrap().into(),
            vendor: vendor.into(),
            manufacturer: maker.into(),
            has_led: true,
            folder: id.split('/').next().unwrap().into(),
            ..ZephyrBoard::default()
        }
    }

    fn keys(found: &Found, title: &str) -> Vec<String> {
        let first = first(&target::entries(found), found);
        let own = first.into_iter().find(|(name, _)| *name == title);
        own.map(|(_, keys)| keys).unwrap_or_default()
    }

    #[test]
    fn what_is_installed_decides_what_stands_first() {
        let nordic = "Nordic Semiconductor";
        let mut found = Found {
            boards: vec![
                board("old/nrf51822", "nordic", nordic),
                board("rare/nrf52810", "nordic", nordic),
                board("dongle/nrf52840", "nordic", nordic),
                board("the_long_name_dk/nrf52840", "nordic", nordic),
                board("feather/nrf52840", "adafruit", nordic),
                board("other/nrf51822", "somebody", nordic),
            ],
            mentions: HashMap::from([("the_long_name_dk/nrf52840".into(), 5)]),
            ..Found::default()
        };
        let own = |found: &Found| {
            let mut keys = keys(found, "Good to start with");
            keys.retain(|key| key.contains("/nrf"));
            keys
        };
        assert_eq!(own(&found), ["the_long_name_dk/nrf52840", "old/nrf51822"]);
        // In the next version, another board is the one that all use.
        found.mentions = HashMap::from([("rare/nrf52810".into(), 9)]);
        assert_eq!(own(&found), ["rare/nrf52810", "dongle/nrf52840"]);
    }

    #[test]
    fn a_new_computer_has_something_to_start_with() {
        let found = target::built_in();
        let entries = target::entries(&found);
        let keys_of = keys(&found, "Good to start with");
        println!("{keys_of:?}");
        // Two chips of each main manufacturer, whatever the lists say.
        for maker in tools::FIRST_MAKERS {
            let own = |key: &&String| {
                let entry = entries.iter().find(|entry| entry.key == **key);
                entry.is_some_and(|entry| entry.maker == maker)
            };
            assert_eq!(
                keys_of.iter().filter(own).count(),
                2,
                "{maker}: {keys_of:?}"
            );
        }
        assert_eq!(keys(&found, "No board at hand"), ["qemu · stm32f407"]);
    }

    #[test]
    fn boards_of_the_last_projects_come_first() {
        let folder = std::env::temp_dir().join(format!("blinkwright-offer-{}", std::process::id()));
        let projects = ["a", "b", "gone"].map(|name| folder.join(name));
        for (project, chip) in projects.iter().zip(["STM32F401RE", "no such chip"]) {
            fs::create_dir_all(project).unwrap();
            let text = format!("[target]\nchip = \"{chip}\"\n");
            fs::write(project.join(project::FILE_NAME), text).unwrap();
        }
        let found = Found::default();
        let entries = target::entries(&found);
        let is_known = |key: &str| entries.iter().any(|entry| entry.key == key);
        let recent = || {
            let all = after_recent(&first(&entries, &found), &recent(&projects), is_known);
            assert_eq!(all[1].0, "Good to start with");
            all.into_iter().next().unwrap()
        };
        assert_eq!(recent().1, ["stm32f401re"]);
        // macOS holds the reader of a project on the desktop until the user has
        // answered. The boards are shown all the same.
        #[cfg(unix)]
        {
            let held = projects[1].join(project::FILE_NAME);
            fs::remove_file(&held).unwrap();
            let made = std::process::Command::new("mkfifo").arg(&held).status();
            assert!(made.unwrap().success());
            assert_eq!(recent().1, ["stm32f401re"]);
            fs::write(&held, "").unwrap();
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
