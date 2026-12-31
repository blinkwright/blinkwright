//! Finds the probe that a project wants, and opens it.

use api::ProbeEntry;
use probe::{
    Options, Probe, ProbeInfo, ProbeKind,
    esp::{self, Family},
    pair::{self, Pair},
};
use project::Project;
use std::{
    fs::{self, File, TryLockError},
    path::{Path, PathBuf},
};
use tools::Tool;

use crate::{Error, Result, error, loaders, radio};

pub(crate) const EMULATOR: &str = "emulator";

/// An open probe and its name in the project file.
pub(crate) struct Opened {
    pub id: String,
    pub name: String,
    pub probe: Box<dyn Probe>,
    pub lease: Option<Lease>,
    /// Core and device of a saved state. Probes ask the chip.
    pub saved: Option<(String, Option<String>)>,
    /// What does not work with this connection, in words.
    pub note: Option<String>,
}

#[derive(Debug)]
pub(crate) struct Lease(File);

impl Drop for Lease {
    fn drop(&mut self) {
        // A concurrent process launch can briefly inherit a duplicate descriptor.
        self.0.unlock().ok();
    }
}

// Keep the inode in place so competing engines always lock the same file.
// The OS releases the lock even if an engine crashes during a USB handoff.
fn acquire(folder: &Path, id: &str) -> Result<Lease> {
    use std::fmt::Write as _;
    let mut name = String::new();
    for byte in id.bytes() {
        write!(name, "{byte:02x}").unwrap();
    }
    let problem = |e| {
        Error(format!(
            "cannot reserve {id}. Check permissions in {} ({e})",
            folder.display()
        ))
    };
    fs::create_dir_all(folder).map_err(problem)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join(name))
        .map_err(problem)?;
    match file.try_lock() {
        Ok(()) => Ok(Lease(file)),
        Err(TryLockError::WouldBlock) => error(format!(
            "{id} is in use. Disconnect it in the other Blinkwright project first"
        )),
        Err(TryLockError::Error(e)) => Err(problem(e)),
    }
}

/// Keeps other projects away from this probe.
pub(crate) fn reserve(id: &str) -> Result<Lease> {
    let folder = settings::folder().ok_or_else(|| {
        Error("set BLINKWRIGHT_CONFIG to a writable folder to reserve the probe".into())
    })?;
    acquire(&folder.join("probes"), id)
}

/// Opens it so that it can write these files. Calls `waiting` once if SEGGER's
/// library may be waiting for the user. With `unlock`, a locked chip is erased.
pub(crate) fn open(
    folder: &Path,
    project: &Project,
    files: &[PathBuf],
    unlock: bool,
    monitor: bool,
    waiting: &mut dyn FnMut(),
) -> Result<Opened> {
    let mut options = Options {
        chip: project.target.chip.clone(),
        interface: project.debug.interface,
        speed_khz: project.debug.speed_khz,
        under_reset: project.debug.under_reset,
        unlock,
        monitor,
        share: project.debug.share_probe,
        loader: None,
    };
    if project.debug.probe == EMULATOR {
        if options.chip.is_empty() {
            return error("choose the chip in the project settings first");
        }
        loaders::check_emulated(project, files)?;
        return Ok(Opened {
            lease: None,
            saved: None,
            note: None,
            id: EMULATOR.into(),
            name: "Emulated chip".into(),
            probe: Box::new(probe_emulator::Emulator::open(&options.chip)?),
        });
    }
    let info = find(project)?;
    if info.kind != ProbeKind::JLink {
        // SEGGER's library brings its own loaders.
        options.loader = loaders::needed(folder, project, files)?;
    }
    if monitor && info.kind != ProbeKind::JLink {
        return error(format!(
            "only a J-Link keeps the radio alive at a breakpoint, and a {} is connected. {}",
            info.kind.name(),
            radio::SWITCH_OFF
        ));
    }
    let lease = reserve(&info.id)?;
    let mut note = None;
    let probe: Box<dyn Probe> = match info.kind {
        _ if esp::is_esp(&options.chip) => Box::new(probe_esp::Esp::open(&info, &options)?),
        ProbeKind::JLink if options.chip.is_empty() => {
            return error("J-Link needs the name of the chip. Choose it in the project settings");
        }
        ProbeKind::JLink => {
            let first = Box::new(probe_jlink::JLink::open(&info, &options, waiting)?);
            let (probe, problem) = with_second_core(first, &info, &options);
            note = problem;
            probe
        }
        kind if !kind.fits(&options.chip) => {
            let name = kind.name();
            let chip = &options.chip;
            return Err(Error(format!(
                "{name} cannot debug {chip}. Choose another probe in the project settings"
            )));
        }
        _ => Box::new(probe_stlink::StLink::open(&info, &options)?),
    };
    Ok(Opened {
        name: info.kind.name().into(),
        lease: Some(lease),
        saved: None,
        note,
        id: info.id,
        probe,
    })
}

/// What nobody has tried yet, of the programs of others behind this connection.
pub(crate) fn untried(probe: &dyn Probe) -> Option<String> {
    let (name, version) = probe.relies_on()?;
    note(name, &version)
}

/// The same after a connection has failed, for the programs that tell their
/// version without one.
pub(crate) fn untried_after_failure(project: &Project) -> Option<String> {
    if project.debug.probe == EMULATOR {
        return None;
    }
    if esp::is_esp(&project.target.chip) {
        let (_, version) = tools::esp_idf()?.openocd()?;
        return note(tools::OPENOCD, &version);
    }
    let is_jlink = find(project).ok()?.kind == ProbeKind::JLink;
    let library = is_jlink.then(|| tools::find(Tool::JLink, None))??;
    note(Tool::JLink.name(), &tools::version(Tool::JLink, &library)?)
}

fn note(name: &str, version: &str) -> Option<String> {
    let note = tools::untried(name, version)?;
    Some(format!("{name} {version}: {note}.\n"))
}

/// Adds the other core of a chip whose cores run the same program. Without it,
/// the first one can still be debugged.
fn with_second_core(
    first: Box<dyn Probe>,
    info: &ProbeInfo,
    options: &Options,
) -> (Box<dyn Probe>, Option<String>) {
    let Some(chip) = pair::second_core(&options.chip) else {
        return (first, None);
    };
    let (info, mut options) = (info.clone(), options.clone());
    options.chip = chip;
    // The first core resets the chip.
    options.under_reset = false;
    let mut open: pair::Open = Box::new(move || {
        let second = probe_jlink::JLink::open(&info, &options, &mut || {})?;
        Ok(Box::new(second))
    });
    match open() {
        Ok(second) => (Box::new(Pair::new(first, second, open)), None),
        Err(problem) => {
            let note = format!("The second core cannot be debugged: {problem}\n");
            (first, Some(note))
        }
    }
}

/// The probe that the project wants.
pub(crate) fn find(project: &Project) -> Result<ProbeInfo> {
    choose(probe::list()?, &project.debug.probe, &project.target.chip)
}

/// Never guesses when several probes are connected.
fn choose(mut probes: Vec<ProbeInfo>, wanted: &str, chip: &str) -> Result<ProbeInfo> {
    let connected = probes.first().map(|probe| probe.kind.name());
    match wanted {
        "" | "auto" => probes.retain(|p| p.kind.fits(chip)),
        "jlink" => probes.retain(|p| p.kind == ProbeKind::JLink),
        "stlink" => probes.retain(|p| p.kind.is_st_link()),
        id => probes.retain(|p| p.id == id),
    }
    match (probes.len(), wanted) {
        (1, _) => Ok(probes.remove(0)),
        (0, "" | "auto") if esp::is_esp(chip) => Err(Error(missing_for_esp(chip))),
        (0, "" | "auto") if connected.is_some() && !chip.is_empty() => Err(Error(format!(
            "the connected {} cannot debug {chip}. Connect a J-Link, or choose the emulated chip \
             in the project settings",
            connected.unwrap_or_default()
        ))),
        (0, "" | "auto") => error(
            "no debug probe is connected. Connect one, or choose the emulated chip in the \
             project settings",
        ),
        (0, "jlink") => error("no J-Link is connected"),
        (0, "stlink") => error("no ST-LINK is connected"),
        (0, id) => Err(Error(format!("the probe {id} is not connected"))),
        _ => error("several probes are connected. Choose one in the project settings"),
    }
}

/// Many boards have two USB ports, and only one of them is for debugging.
fn missing_for_esp(chip: &str) -> String {
    let what = if Family::of(chip).is_some_and(|family| family.has_usb_probe) {
        "Connect the USB port of the chip itself, which is often marked USB and not UART"
    } else {
        "This chip needs an ESP-Prog or a J-Link at its JTAG pins"
    };
    format!("no debug probe is connected. {what}. Or choose the emulated chip")
}

/// The emulated chip and all connected probes.
pub(crate) fn list() -> Result<Vec<ProbeEntry>> {
    let mut entries = vec![ProbeEntry {
        id: EMULATOR.into(),
        name: "Emulated chip, no board".into(),
    }];
    entries.extend(probe::list()?.into_iter().map(|info| ProbeEntry {
        name: format!("{} {}", info.kind.name(), info.serial),
        id: info.id,
    }));
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_until_session_ends() {
        let folder =
            std::env::temp_dir().join(format!("blinkwright-leases-{}", std::process::id()));
        let first = acquire(&folder, "stlink:123").unwrap();
        assert!(
            acquire(&folder, "stlink:123")
                .unwrap_err()
                .0
                .contains("in use")
        );
        drop(acquire(&folder, "jlink:123").unwrap());
        drop(first);
        drop(acquire(&folder, "stlink:123").unwrap());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn another_process_cannot_take_a_reserved_probe() {
        const CHILD: &str = "BLINKWRIGHT_TEST_PROBE_LEASE";
        if let Some(folder) = std::env::var_os(CHILD) {
            let folder = Path::new(&folder);
            assert!(
                acquire(folder, "stlink:456")
                    .unwrap_err()
                    .0
                    .contains("in use")
            );
            let _lease = acquire(folder, "jlink:456").unwrap();
            // The OS must release the file even when Rust destructors do not run.
            std::process::exit(42);
        }
        let folder =
            std::env::temp_dir().join(format!("blinkwright-probe-child-{}", std::process::id()));
        let lease = acquire(&folder, "stlink:456").unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "open::tests::another_process_cannot_take_a_reserved_probe",
            ])
            .env(CHILD, &folder)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(42));
        drop(acquire(&folder, "jlink:456").unwrap());
        drop(lease);
        fs::remove_dir_all(&folder).unwrap();
    }

    fn probes() -> Vec<ProbeInfo> {
        let info = |id: &str, kind| ProbeInfo {
            id: id.into(),
            kind,
            serial: id.into(),
            vendor_id: 0,
            product_id: 0,
        };
        vec![
            info("jlink:1", ProbeKind::JLink),
            info("stlink:2", ProbeKind::StLinkV2),
            info("stlink:3", ProbeKind::StLinkV3),
            info("esp:4", ProbeKind::EspUsb),
        ]
    }

    /// The list says that these versions were tried, and `test-board` proves it.
    #[test]
    fn the_tried_versions_are_those_of_the_board_tests() {
        let results = include_str!("../../../hardware.toml");
        let of = |name: &str, marks: &[&str], before: &str| {
            let lines = results.lines().filter(|line| line.starts_with("probe = "));
            let lines = lines.filter(|line| marks.iter().any(|mark| line.contains(mark)));
            let ends = lines.filter_map(|line| line.split_once(before));
            let mut proven: Vec<_> = ends.map(|(_, end)| end.trim_end_matches('"')).collect();
            proven.sort();
            proven.dedup();
            let (_, mut tried) = tools::tried().find(|(own, _)| *own == name).unwrap();
            tried.sort();
            assert_eq!(
                tried, proven,
                "correct crates/tools/data/tried.txt for {name}"
            );
        };
        of(Tool::JLink.name(), &["J-Link, "], "SEGGER library ");
        of(tools::OPENOCD, &["OpenOCD "], "OpenOCD ");
        of(tools::STLINK_V2, &["ST-LINK/V2"], "firmware ");
        of(tools::STLINK_V3, &["STLINK-V3"], "firmware ");
    }

    #[test]
    fn never_guesses_between_probes() {
        let id = |wanted: &str| choose(probes(), wanted, "STM32F407VG").map(|info| info.id);
        assert_eq!(id("jlink").unwrap(), "jlink:1");
        assert_eq!(id("stlink:3").unwrap(), "stlink:3");
        assert!(id("stlink").unwrap_err().0.contains("several"));
        assert!(id("auto").unwrap_err().0.contains("several"));
        assert!(id("jlink:9").unwrap_err().0.contains("not connected"));
        // Both could debug it.
        assert!(choose(probes(), "auto", "ESP32-C3").is_err());
        let only = probes().split_off(1);
        assert_eq!(choose(only, "auto", "ESP32-C3").unwrap().id, "esp:4");
        let none = choose(Vec::new(), "auto", "ESP32-C3").unwrap_err().0;
        assert!(none.contains("marked USB"));
        assert!(choose(Vec::new(), "auto", "").is_err());
        let only = probes().drain(1..2).collect();
        let wrong = choose(only, "auto", "nRF5340_xxAA_APP").unwrap_err().0;
        assert!(wrong.contains("ST-LINK/V2 cannot debug nRF5340_xxAA_APP"));
        assert_eq!(choose(probes(), "auto", "RP2040").unwrap().id, "jlink:1");
    }
}
