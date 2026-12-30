//! Finds out which chips and boards are connected, without a project. Only
//! reads, so that their programs go on.

use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use probe::{Interface, Options, Probe, ProbeInfo, ProbeKind, target};
use serde::Serialize;

use crate::open;

/// A probe that does not answer must not hide the others.
const LIMIT: Duration = Duration::from_secs(12);
/// Nobody knows the wires, so slowly.
const SPEED_KHZ: u32 = 1000;

/// What hangs at one probe.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct FoundTarget {
    /// For the project file, such as `stlink:066D…`.
    pub probe: String,
    pub probe_name: String,
    /// Such as `NUCLEO-F401RE`. Empty if nothing tells it.
    pub board: String,
    /// For the project file. Empty if only the family is known.
    pub chip: String,
    /// What the chip says about itself, such as `STM32F401xD/E`.
    pub device: String,
    pub core: String,
    /// With what the lists of chips and boards are searched for it.
    pub search: String,
    /// Why nothing was found, and what to do.
    pub problem: String,
}

impl FoundTarget {
    /// The most exact name that is known.
    pub fn name(&self) -> &str {
        let names = [&self.board, &self.chip, &self.device, &self.core];
        let known = names.into_iter().find(|name| !name.is_empty());
        known.map_or("", String::as_str)
    }

    pub fn is_known(&self) -> bool {
        !self.search.is_empty()
    }
}

/// Whether there is something to look at. Quick, because it opens nothing.
pub fn has_probe() -> bool {
    probe::list().is_ok_and(|probes| !probes.is_empty())
}

/// Asks all connected probes at the same time.
pub fn targets() -> Result<Vec<FoundTarget>, String> {
    let probes = probe::list().map_err(|why| why.to_string())?;
    let (sender, receiver) = mpsc::channel();
    for (index, info) in probes.iter().cloned().enumerate() {
        let sender = sender.clone();
        thread::spawn(move || sender.send((index, look(&info))).ok());
    }
    drop(sender);
    let mut found: Vec<_> = probes.iter().map(silent).collect();
    let end = Instant::now() + LIMIT;
    while let Ok((index, target)) =
        receiver.recv_timeout(end.saturating_duration_since(Instant::now()))
    {
        found[index] = target;
    }
    // Those that the user can choose come first.
    found.sort_by_key(|target| !target.is_known());
    Ok(found)
}

fn unknown(info: &ProbeInfo) -> FoundTarget {
    FoundTarget {
        probe: info.id.clone(),
        probe_name: info.kind.name().into(),
        ..Default::default()
    }
}

fn silent(info: &ProbeInfo) -> FoundTarget {
    FoundTarget {
        problem: "The probe does not answer. Unplug it, connect it again, and look once more"
            .into(),
        ..unknown(info)
    }
}

fn look(info: &ProbeInfo) -> FoundTarget {
    let failed = |problem: String| FoundTarget {
        problem,
        ..unknown(info)
    };
    // Nobody else may use it meanwhile, and a session must not be disturbed.
    let _lease = match open::reserve(&info.id) {
        Ok(lease) => lease,
        Err(why) => return failed(why.to_string()),
    };
    match info.kind {
        ProbeKind::EspUsb => match probe_esp::identify(info) {
            Ok(chip) => FoundTarget {
                chip: chip.into(),
                device: chip.into(),
                search: chip.into(),
                ..unknown(info)
            },
            Err(why) => failed(reason(why)),
        },
        ProbeKind::EspProg | ProbeKind::EspProg2 => {
            failed("An ESP-Prog does not tell which chip it is connected to. Choose it".into())
        }
        _ => match arm(info) {
            Ok(target) => target,
            Err(why) => failed(reason(why)),
        },
    }
}

/// Without the words that only tell a developer where it happened.
fn reason(why: probe::Error) -> String {
    match why {
        probe::Error::Locked => {
            "A chip of Nordic that is locked against debuggers. Choose it from the list. When you \
             start debugging, Blinkwright asks before it erases the chip to unlock it"
                .into()
        }
        probe::Error::VendorLibrary(text) | probe::Error::Target(text) => text,
        other => other.to_string(),
    }
}

fn arm(info: &ProbeInfo) -> probe::Result<FoundTarget> {
    let mut options = Options {
        chip: String::new(),
        interface: Interface::Swd,
        speed_khz: SPEED_KHZ,
        under_reset: false,
        unlock: false,
        monitor: false,
        share: false,
        loader: None,
    };
    let mut probe: Box<dyn Probe> = match info.kind {
        ProbeKind::JLink => {
            // The library needs a name, and takes this one for every Cortex-M.
            options.chip = "Cortex-M4".into();
            Box::new(probe_jlink::JLink::look(info, &options)?)
        }
        _ => Box::new(probe_stlink::StLink::open(info, &options)?),
    };
    let chip = target::identify(probe.as_mut())?;
    drop(probe);
    let device = chip.device.unwrap_or_default().to_owned();
    let board = match info.kind.is_st_link() {
        true => probe_stlink::board_name(&info.serial).unwrap_or_default(),
        false => String::new(),
    };
    Ok(FoundTarget {
        core: chip.core.into(),
        ..named(info, &device, &board)
    })
}

/// Puts together what the chip and the probe on the board say.
fn named(info: &ProbeInfo, device: &str, board: &str) -> FoundTarget {
    // The probe of a board can also be connected to the chip of another one.
    let board = known_board(board)
        .filter(|(_, chip)| !device.is_empty() && !target::is_other(device, chip));
    let (board, chip) = match board {
        Some((name, chip)) => (name, chip.to_owned()),
        None => (String::new(), exact(device)),
    };
    let search = match board.is_empty() {
        true => common_part(device),
        false => board.clone(),
    };
    FoundTarget {
        board,
        chip,
        device: device.into(),
        search,
        ..unknown(info)
    }
}

/// The names of Nordic need no end, because all packages are programmed alike,
/// and there is only one RP2040.
fn exact(device: &str) -> String {
    match device {
        "RP2040" => "RP2040_M0_0".into(),
        _ if device.starts_with("nRF52") => format!("{device}_xxAA"),
        _ => String::new(),
    }
}

/// The name and the chip of a board, as in our lists. ST's tools write some
/// names in another way: `32F746GDISCOVERY` is the `STM32F746G-DISCO`.
fn known_board(name: &str) -> Option<(String, &'static str)> {
    let plain = |name: &str| {
        let letters = name.chars().filter(|c| c.is_alphanumeric());
        let name = letters.collect::<String>().to_ascii_uppercase();
        let name = name.strip_prefix("STM").unwrap_or(&name).to_owned();
        name.replace("DISCOVERY", "DISCO")
    };
    let wanted = plain(name);
    let mut all = project::starters();
    all.find_map(|starter| {
        let board = starter.board()?;
        let is_it = !wanted.is_empty() && plain(board) == wanted;
        is_it.then(|| (starter.target_name(), starter.chip))
    })
}

/// What all chips have in common that a device can be: `STM32F40` of
/// `STM32F405/F407/F415/F417` is not enough, but `STM32F4` is.
fn common_part(device: &str) -> String {
    let device = device.split(' ').next().unwrap_or_default();
    let mut names = device.split('/');
    let first = names.next().unwrap_or_default();
    // A small letter stands for any other: `STM32F401xD`.
    let end = match first.strip_prefix("STM32") {
        Some(rest) => rest.find(|c: char| c.is_ascii_lowercase()),
        None => None,
    };
    let mut common = end.map_or(first, |end| &first[..end + "STM32".len()]);
    for name in names.filter(|name| name.len() > 2) {
        let rest = common.strip_prefix("STM32").unwrap_or(common);
        let name = name.strip_prefix("STM32").unwrap_or(name);
        let same = rest.chars().zip(name.chars());
        let same = same.take_while(|(a, b)| a == b).count();
        common = &common[..common.len() - rest.len() + same];
    }
    common.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(id: &str, kind: ProbeKind) -> ProbeInfo {
        ProbeInfo {
            id: id.into(),
            kind,
            serial: "1".into(),
            vendor_id: 0,
            product_id: 0,
        }
    }

    #[test]
    fn a_board_of_st_tells_its_exact_chip() {
        let info = info("stlink:1", ProbeKind::StLinkV21);
        let found = named(&info, "STM32F401xD/E", "NUCLEO-F401RE");
        assert_eq!(
            (found.name(), &*found.chip),
            ("NUCLEO-F401RE", "STM32F401RE")
        );
        assert_eq!(found.search, "NUCLEO-F401RE");
        let found = named(&info, "STM32F03x", "NUCLEO-F031K6");
        assert_eq!(found.chip, "STM32F031K6");
        let found = named(&info, "STM32F74x/F75x", "32F746GDISCOVERY");
        assert_eq!(found.chip, "STM32F746NG", "{found:?}");
    }

    #[test]
    fn a_probe_that_is_wired_to_another_chip_names_no_board() {
        let info = info("stlink:1", ProbeKind::StLinkV21);
        let found = named(&info, "nRF52840", "NUCLEO-F401RE");
        assert_eq!((&*found.board, &*found.chip), ("", "nRF52840_xxAA"));
        let found = named(&info, "STM32G47x/G48x", "NUCLEO-F401RE");
        assert_eq!(
            (found.name(), &*found.search),
            ("STM32G47x/G48x", "STM32G4")
        );
        assert!(found.chip.is_empty());
        assert!(!named(&info, "", "NUCLEO-F401RE").is_known());
    }

    #[test]
    fn searches_for_what_all_possible_chips_share() {
        for (device, search) in [
            ("STM32F401xD/E", "STM32F401"),
            ("STM32F405/F407/F415/F417", "STM32F4"),
            ("STM32F101/F102/F103 medium-density", "STM32F10"),
            ("STM32F05x/F030x8", "STM32F0"),
            ("STM32H7xx", "STM32H7"),
            ("STM32F446", "STM32F446"),
            ("nRF54L15", "nRF54L15"),
            ("", ""),
        ] {
            assert_eq!(common_part(device), search, "{device}");
        }
    }
}
