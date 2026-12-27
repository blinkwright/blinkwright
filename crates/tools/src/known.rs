//! The boards of the SDKs that Blinkwright installs, for a computer that has
//! none of them yet. `cargo xtask boards --write` makes both lists.

use std::sync::LazyLock;

use crate::{PicoBoard, ZephyrBoard, family};

/// Its first lines tell the versions that it was made from.
const ZEPHYR: &str = include_str!("../data/zephyr.txt");
const PICO: &str = include_str!("../data/pico.txt");

/// A board of Zephyr, and what describes it.
pub struct KnownBoard {
    pub board: ZephyrBoard,
    /// In how many samples it is named.
    pub samples: u32,
    /// The first series with it that Blinkwright can install, of Zephyr and of
    /// the nRF Connect SDK. All later ones have it too.
    zephyr: Option<(u32, u32)>,
    nordic: Option<(u32, u32)>,
}

impl KnownBoard {
    /// Whether an SDK such as `ncs-3.4.3` can build for it.
    pub fn is_in(&self, id: &str) -> bool {
        let Ok((kind, version)) = crate::check_sdk(id) else {
            return false;
        };
        let since = match kind {
            "ncs" => self.nordic,
            _ => self.zephyr,
        };
        since.is_some_and(|since| series(version).is_some_and(|own| own >= since))
    }
}

/// `4.5` or `4.5.1`.
fn series(version: &str) -> Option<(u32, u32)> {
    let mut parts = version.split('.').map(|part| part.parse().ok());
    Some((parts.next()??, parts.next()??))
}

static BOARDS: LazyLock<Vec<KnownBoard>> = LazyLock::new(|| {
    let lines = ZEPHYR.lines().filter(|line| !line.starts_with('#'));
    lines.filter_map(read).collect()
});

static PICO_BOARDS: LazyLock<Vec<PicoBoard>> = LazyLock::new(|| {
    let lines = PICO.lines().filter(|line| !line.starts_with('#'));
    let boards = lines.filter_map(|line| {
        let (id, chip) = line.split_once(' ')?;
        let id = id.to_owned();
        Some(PicoBoard { id, chip })
    });
    boards.collect()
});

/// In the order of their names for `west`.
pub fn known_boards() -> &'static [KnownBoard] {
    &BOARDS
}

pub fn known_board(id: &str) -> Option<&'static KnownBoard> {
    let at = BOARDS.binary_search_by(|one| one.board.id.as_str().cmp(id));
    at.ok().map(|at| &BOARDS[at])
}

pub fn known_pico_boards() -> &'static [PicoBoard] {
    &PICO_BOARDS
}

fn read(line: &str) -> Option<KnownBoard> {
    let words: Vec<_> = line.split('\t').collect();
    let [
        id,
        name,
        soc,
        manufacturer,
        vendor,
        architecture,
        flash,
        ram,
        light,
        samples,
        sdks,
    ] = words[..]
    else {
        return None;
    };
    // Such as `zephyr-4.1,ncs-2.8`.
    let since = |kind: &str| {
        let mut all = sdks.split(',').filter_map(|sdk| sdk.split_once('-'));
        all.find(|(own, _)| *own == kind)
            .and_then(|(_, version)| series(version))
    };
    Some(KnownBoard {
        board: ZephyrBoard {
            id: id.into(),
            name: name.into(),
            soc: soc.into(),
            manufacturer: manufacturer.into(),
            vendor: vendor.into(),
            family: family(soc),
            flash_kib: flash.parse().ok()?,
            ram_kib: ram.parse().ok()?,
            architecture: architecture.into(),
            has_led: light == "light",
            to_install: true,
            ..ZephyrBoard::default()
        },
        samples: samples.parse().ok()?,
        zephyr: since("zephyr"),
        nordic: since("ncs"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NORDIC_VERSIONS, platforms};

    #[test]
    fn the_lists_fit_the_versions_that_are_installed() {
        let own = format!("ncs-{}", NORDIC_VERSIONS[0]);
        for version in [platforms::ZEPHYR, own.as_str()] {
            let is_there = ZEPHYR.lines().next().unwrap().contains(version);
            assert!(is_there, "run `cargo xtask boards --write` for {version}");
        }
        let pico = crate::download(crate::Tool::PicoSdk).unwrap().id();
        let is_there = PICO.lines().next().unwrap().contains(pico);
        assert!(is_there, "run `cargo xtask boards --write` for {pico}");
    }

    #[test]
    fn each_line_is_a_board() {
        let count = |list: &str| list.lines().filter(|line| !line.starts_with('#')).count();
        assert_eq!(known_boards().len(), count(ZEPHYR));
        assert_eq!(known_pico_boards().len(), count(PICO));
        assert!(known_boards().is_sorted_by(|a, b| a.board.id < b.board.id));
        for one in known_boards() {
            assert!(one.zephyr.or(one.nordic).is_some(), "{}", one.board.id);
            assert!(!one.board.manufacturer.is_empty(), "{}", one.board.id);
        }
        let dk = known_board("nrf54l15dk/nrf54l15/cpuapp").unwrap();
        assert!(dk.board.has_led);
        assert!(crate::sdks().iter().all(|id| dk.is_in(id)));
        // Newer than the list.
        assert!(dk.is_in("zephyr-5.0.0") && !dk.is_in("zephyr-3.7.0"));
        assert_eq!(dk.board.name, "nRF54L15 DK");
        assert!(known_board("no such board").is_none());
        let pico = known_pico_boards().iter().find(|one| one.id == "pico2");
        assert_eq!(pico.unwrap().chip, "RP2350A_M33_0");
    }
}
