//! What a new project can be made for, from all lists on this computer.
use std::{collections::HashMap, path::Path};

use api::ChipEntry;
use project::{CubeChip, STARTERS, Starter, System, hal_starters};
use tools::ZephyrBoard;

use crate::targets::{Entry, Framework, List};

#[derive(Clone)]
pub(super) enum Target {
    Starter(&'static Starter),
    /// For Zephyr.
    Board(ZephyrBoard),
    /// Only CubeMX has something for it. The first of its packages.
    Cube(CubeChip),
    /// A probe or a framework knows its name, but nothing here creates a
    /// project for exactly this chip.
    Chip(ChipEntry),
}

/// The tabs above the list.
pub(super) const KINDS: [&str; 4] = ["All", "Chips", "Boards", "Emulator"];

impl Target {
    pub fn is_kind(&self, kind: usize) -> bool {
        match (kind, self) {
            (1, Self::Starter(s)) => s.board().is_none() && !s.emulated() && !s.chip.is_empty(),
            (1, Self::Cube(chip)) => chip.board.is_empty(),
            (1, target) => !matches!(target, Self::Board(_)),
            (2, Self::Starter(s)) => s.board().is_some() || s.chip.is_empty(),
            (2, Self::Cube(chip)) => !chip.board.is_empty(),
            (2, target) => matches!(target, Self::Board(_)),
            (3, Self::Starter(s)) => s.emulated(),
            (3, _) => false,
            _ => true,
        }
    }
}

/// Of the projects that a starter creates.
pub(super) fn framework(starter: &Starter) -> Framework {
    match starter.framework {
        "stm32-hal" => Framework::Hal,
        "zephyr" => Framework::Zephyr,
        "esp-idf" => Framework::EspIdf,
        "pico-sdk" => Framework::Pico,
        _ => Framework::BareMetal,
    }
}

/// What was found on this computer.
#[derive(Default)]
pub(super) struct Found {
    pub boards: Vec<ZephyrBoard>,
    /// In how many samples of Zephyr each of them is named.
    pub mentions: HashMap<String, u32>,
    pub cubes: Vec<CubeChip>,
    pub chips: Vec<ChipEntry>,
}

/// Takes a moment. Tests see only the boards of their own folder.
pub(super) fn look(folder: &Path) -> Found {
    if cfg!(test) {
        let is_own = folder.join(".west").is_dir();
        let boards = is_own.then(|| client::setup::zephyr_boards(folder));
        let boards = boards.unwrap_or_default();
        return Found {
            boards,
            ..Found::default()
        };
    }
    let boards = client::setup::zephyr_boards(folder);
    let workspace = tools::zephyr_workspace(folder);
    let mentions = workspace.map(|one| client::samples::mentions(&one, &boards));
    Found {
        mentions: mentions.unwrap_or_default(),
        boards,
        cubes: project::cube_chips(),
        chips: client::setup::chips(folder),
    }
}

/// Of several entries for one target, the first one wins.
pub(super) fn entries(found: &Found) -> Vec<Entry<Target>> {
    let mut entries: Vec<_> = found.boards.iter().map(board).collect();
    entries.extend(STARTERS.iter().map(starter));
    entries.extend(hal_starters().iter().map(hal));
    entries.extend(found.cubes.iter().map(cube));
    entries.extend(found.chips.iter().map(|one| chip(one, &found.boards)));
    List::sorted(entries)
}

fn starter(starter: &'static Starter) -> Entry<Target> {
    let (maker, family) = match starter.chip {
        "" => (tools::GENERIC_MAKER, "Zephyr".to_owned()),
        chip => (tools::maker_of(chip).unwrap_or(""), tools::family(chip)),
    };
    let own = STARTERS.iter();
    let own = own.filter(|other| other.target_name() == starter.target_name());
    let words = own.fold(starter.chip.to_owned(), |text, one| {
        format!(
            "{text} {} {} {} {}",
            one.id,
            one.label,
            one.framework,
            one.example().0
        )
    });
    Entry::new(
        Target::Starter(starter),
        starter.target_name(),
        starter.hardware(),
        maker,
        &family,
    )
    .on(framework(starter))
    .weighing(starter.board().is_some().into())
    .also(&words)
}

/// Any STM32 or board of ST. A starter above can have the same name, and then it
/// leads to both.
fn hal(starter: &'static Starter) -> Entry<Target> {
    Entry::new(
        Target::Starter(starter),
        starter.target_name(),
        starter.hardware(),
        tools::maker_of(starter.chip).unwrap_or(""),
        &tools::family(starter.chip),
    )
    .on(Framework::Hal)
    .weighing(starter.board().is_some().into())
    .also(starter.id)
}

fn board(board: &ZephyrBoard) -> Entry<Target> {
    let is_own = tools::maker(&board.vendor) == board.manufacturer;
    let about = board.hardware();
    let about = about.strip_prefix(&board.name).unwrap_or_default();
    Entry::new(
        Target::Board(board.clone()),
        board.name.clone(),
        format!("{}{about}", board.id),
        &board.manufacturer,
        &board.family,
    )
    .keyed(&board.id)
    .on(Framework::Zephyr)
    .also(&board.vendor)
    .weighing(1)
    .ranked(if is_own { 1 } else { 3 })
}

fn cube(chip: &CubeChip) -> Entry<Target> {
    Entry::new(
        Target::Cube(chip.clone()),
        chip.name().to_owned(),
        match chip.board.as_str() {
            "" => format!("{} · {}", chip.hardware(), chip.tool.name()),
            _ => format!("{} · {} · {}", chip.part, chip.hardware(), chip.tool.name()),
        },
        tools::maker_of(&chip.part).unwrap_or(""),
        &tools::family(&chip.part),
    )
    .on(Framework::Hal)
    .also(&chip.reference)
    .ranked(2)
}

fn chip(chip: &ChipEntry, boards: &[ZephyrBoard]) -> Entry<Target> {
    let count = boards.iter().filter(|b| b.has_chip(&chip.name)).count();
    let start = match count {
        0 => "For a project that exists".to_owned(),
        1 => "1 board of Zephyr to start from".to_owned(),
        count => format!("{count} boards of Zephyr to start from"),
    };
    let probes = match chip.probes.is_empty() {
        true => "No debugging yet".to_owned(),
        false => chip.probes.join(", "),
    };
    let entry = Entry::new(
        Target::Chip(chip.clone()),
        chip.name.clone(),
        format!("{start} · {probes}"),
        &chip.manufacturer,
        &chip.family,
    )
    .ranked(2);
    match count {
        0 => entry.ranked(4),
        _ => entry.on(Framework::Zephyr),
    }
}

/// Prepares a folder with a project for this chip. Another chip that somebody
/// chose before stays.
pub(super) fn use_chip(folder: &Path, chip: &str) -> Result<(), String> {
    if project::system(folder).has_boards() {
        // There the board tells the chip.
        return Ok(());
    }
    if project::system(folder) == System::EspIdf && !project::esp_family_name(chip) {
        return Err(format!(
            "This is a project of ESP-IDF, which cannot build for the {chip}. Choose another folder."
        ));
    }
    let mut file = project::Project::load(folder).map_err(|error| storage::explain(&error))?;
    let own = &file.target.chip;
    if own.eq_ignore_ascii_case(chip) {
        return Ok(());
    }
    if !own.is_empty() {
        return Err(format!(
            "This project is for the {own}. Open it, and choose the {chip} in Project settings \
             → Target."
        ));
    }
    file.target.chip = chip.into();
    file.save(folder).map_err(|error| storage::explain(&error))
}

#[cfg(test)]
mod tests {
    use super::{Found, Target, entries, use_chip};
    use crate::targets::List;

    fn list(found: &Found) -> List<Target> {
        let mut list = List::default();
        list.set(entries(found));
        list
    }

    fn first_id(kind: usize, query: &str) -> Option<&'static str> {
        let mut list = list(&Found::default());
        list.filter(query, |entry| entry.item.is_kind(kind));
        list.shown().find_map(|entry| match entry.item {
            Target::Starter(starter) => Some(starter.id),
            _ => None,
        })
    }

    #[test]
    fn search_distinguishes_custom_pcbs_boards_and_emulated_targets() {
        assert_eq!(first_id(1, "esp32-c6"), Some("esp32c6"));
        assert_eq!(first_id(1, "ESP32-S3"), Some("esp32s3"));
        assert_eq!(first_id(2, "401re"), Some("nucleo-f401re"));
        assert_eq!(first_id(2, "401re hal"), Some("nucleo-f401re"));
        assert_eq!(first_id(2, "g071rb"), Some("nucleo-g071rb-hal"));
        assert_eq!(first_id(2, "f407g-disc1"), Some("stm32f407g-disc1-hal"));
        assert_eq!(first_id(1, "401re"), Some("stm32f401re"));
        // One entry for a chip, also if it has two starters.
        assert_eq!(first_id(1, "g071rb"), Some("stm32g071rb-hal"));
        let list = list(&Found::default());
        let own = |target: &&Target| matches!(target, Target::Starter(one) if one.chip == "STM32F401RE" && one.board().is_none());
        assert_eq!(list.all().map(|entry| &entry.item).filter(own).count(), 1);
        assert_eq!(first_id(1, "blink"), None);
        assert_eq!(first_id(3, ""), Some("emulator"));
        assert_eq!(first_id(0, "no-such-part"), None);
    }

    #[test]
    fn each_target_names_its_frameworks() {
        use crate::targets::Framework::{BareMetal, EspIdf, Hal, Zephyr};
        let board = |id: &str| tools::ZephyrBoard {
            id: id.into(),
            name: "Nucleo F401RE".into(),
            ..Default::default()
        };
        let mut list = list(&Found {
            boards: vec![board("nucleo_f401re/stm32f401xe")],
            ..Default::default()
        });
        let of = |key: &str| list.get(key).unwrap().frameworks.clone();
        // Two starters with one name are one line.
        assert_eq!(of("nucleo-f401re"), [Hal, BareMetal]);
        assert_eq!(of("nucleo_f401re/stm32f401xe"), [Zephyr]);
        assert_eq!(of("nucleo-g071rb"), [Hal]);
        assert_eq!(of("esp32-c6"), [EspIdf]);
        list.filter("f401re", |entry| entry.frameworks.contains(&Zephyr));
        assert_eq!(list.shown().count(), 1);
        for entry in list.all() {
            assert!(!entry.frameworks.is_empty(), "{}", entry.name);
        }
    }

    #[test]
    fn a_chip_tells_how_to_start() {
        let chip = |name: &str, probes: &[&str]| api::ChipEntry {
            name: name.into(),
            manufacturer: "Nordic Semiconductor".into(),
            family: "nRF52".into(),
            probes: probes.iter().map(|probe| (*probe).into()).collect(),
            ..Default::default()
        };
        let board = tools::ZephyrBoard {
            id: "dk/nrf52840".into(),
            name: "DK".into(),
            soc: "nrf52840".into(),
            ..Default::default()
        };
        let list = list(&Found {
            boards: vec![board],
            chips: vec![chip("nRF52840_xxAA", &["J-Link"]), chip("nRF52811", &[])],
            ..Default::default()
        });
        let about = |key: &str| list.get(key).unwrap().about.to_string();
        assert_eq!(
            about("nrf52840_xxaa"),
            "1 board of Zephyr to start from · J-Link"
        );
        assert_eq!(
            about("nrf52811"),
            "For a project that exists · No debugging yet"
        );
    }

    #[test]
    fn an_existing_project_keeps_the_chip_that_was_chosen() {
        let folder = std::env::temp_dir().join(format!("blinkwright-use-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        use_chip(&folder, "LPC1768").unwrap();
        use_chip(&folder, "lpc1768").unwrap();
        assert!(
            use_chip(&folder, "LPC1769")
                .unwrap_err()
                .contains("LPC1768")
        );
        assert_eq!(
            project::Project::load(&folder).unwrap().target.chip,
            "LPC1768"
        );
        std::fs::remove_dir_all(folder).unwrap();
    }
}
