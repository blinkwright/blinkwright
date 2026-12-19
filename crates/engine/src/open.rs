//! Finds the probe that a project wants, and opens it.

use api::ProbeEntry;
use probe::{
    Options, Probe, ProbeInfo, ProbeKind,
    esp::{self, Family},
};
use project::Project;

use crate::{Error, Result, error};

const EMULATOR: &str = "emulator";

/// An open probe and its name in the project file.
pub(crate) struct Opened {
    pub id: String,
    pub name: &'static str,
    pub probe: Box<dyn Probe>,
}

pub(crate) fn open(project: &Project) -> Result<Opened> {
    let options = Options {
        chip: project.target.chip.clone(),
        interface: project.debug.interface,
        speed_khz: project.debug.speed_khz,
        under_reset: project.debug.under_reset,
    };
    if project.debug.probe == EMULATOR {
        if options.chip.is_empty() {
            return error("choose the chip in the project settings first");
        }
        return Ok(Opened {
            id: EMULATOR.into(),
            name: "Emulated chip",
            probe: Box::new(probe_emulator::Emulator::open(&options.chip)?),
        });
    }
    let info = choose(probe::list()?, &project.debug.probe, &options.chip)?;
    let probe: Box<dyn Probe> = match info.kind {
        _ if esp::is_esp(&options.chip) => Box::new(probe_esp::Esp::open(&info, &options)?),
        ProbeKind::JLink if options.chip.is_empty() => {
            return error("J-Link needs the name of the chip. Choose it in the project settings");
        }
        ProbeKind::JLink => Box::new(probe_jlink::JLink::open(&info, &options)?),
        kind if !kind.fits(&options.chip) => {
            let name = kind.name();
            return Err(Error(format!("{name} can debug only ESP32 chips")));
        }
        _ => Box::new(probe_stlink::StLink::open(&info, &options)?),
    };
    Ok(Opened {
        name: info.kind.name(),
        id: info.id,
        probe,
    })
}

/// Never guesses when several probes are connected.
fn choose(mut probes: Vec<ProbeInfo>, wanted: &str, chip: &str) -> Result<ProbeInfo> {
    match wanted {
        "" | "auto" => probes.retain(|p| p.kind.fits(chip)),
        "jlink" => probes.retain(|p| p.kind == ProbeKind::JLink),
        "stlink" => probes.retain(|p| p.kind.is_st_link()),
        id => probes.retain(|p| p.id == id),
    }
    match (probes.len(), wanted) {
        (1, _) => Ok(probes.remove(0)),
        (0, "" | "auto") if esp::is_esp(chip) => Err(Error(missing_for_esp(chip))),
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
    }
}
