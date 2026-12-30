//! The families of ESP32 chips, and the files of a program for them. Their flash has a table of partitions
//! and a bootloader, so an ELF file alone is not enough.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{Architecture, Error, Result};

/// Chips with the same core and registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Family {
    /// As Espressif writes it, for example `ESP32-C3`.
    pub name: &'static str,
    /// The same in the files of Espressif's tools.
    pub id: &'static str,
    pub architecture: Architecture,
    /// The chip itself is a debug probe, on its USB pins.
    pub has_usb_probe: bool,
    /// How many places the hardware observes: for code, and for data.
    pub units: (usize, usize),
}

const fn family(
    name: &'static str,
    id: &'static str,
    architecture: Architecture,
    has_usb_probe: bool,
    units: (usize, usize),
) -> Family {
    Family {
        name,
        id,
        architecture,
        has_usb_probe,
        units,
    }
}

/// Longer names come before their beginnings.
pub const FAMILIES: [Family; 13] = {
    use Architecture::{RiscV, Xtensa};
    [
        family("ESP32-C2", "esp32c2", RiscV, false, (2, 2)),
        family("ESP32-C3", "esp32c3", RiscV, true, (8, 8)),
        family("ESP32-C5", "esp32c5", RiscV, true, (4, 4)),
        family("ESP32-C61", "esp32c61", RiscV, true, (4, 4)),
        family("ESP32-C6", "esp32c6", RiscV, true, (4, 4)),
        family("ESP32-H21", "esp32h21", RiscV, true, (4, 4)),
        family("ESP32-H2", "esp32h2", RiscV, true, (4, 4)),
        family("ESP32-H4", "esp32h4", RiscV, true, (4, 4)),
        family("ESP32-P4", "esp32p4", RiscV, true, (4, 4)),
        family("ESP32-S2", "esp32s2", Xtensa, false, (2, 2)),
        family("ESP32-S31", "esp32s31", RiscV, true, (4, 4)),
        family("ESP32-S3", "esp32s3", Xtensa, true, (2, 2)),
        family("ESP32", "esp32", Xtensa, false, (2, 2)),
    ]
};

impl Family {
    /// `None` if the chip is something else, or too new. Modules have the name
    /// of their chip, such as `ESP32-C3-MINI-1` and `ESP32-WROOM-32`.
    pub fn of(chip: &str) -> Option<Self> {
        let letters = |name: &str| {
            let plain = name.chars().filter(|c| c.is_alphanumeric());
            plain.collect::<String>().to_ascii_lowercase()
        };
        let chip = letters(chip);
        let found = FAMILIES.iter().find(|family| chip.starts_with(family.id))?;
        let rest = &chip[found.id.len()..];
        // The first chip has no letter of its own, so that others look like it.
        let known = found.id != "esp32"
            || rest.is_empty()
            || rest.starts_with("pico")
            || rest.starts_with(['w', 'd', 'u', 'm']);
        known.then_some(*found)
    }
}

/// Whether the chip is from Espressif.
pub fn is_esp(chip: &str) -> bool {
    chip.to_ascii_uppercase().starts_with("ESP32")
}

/// What to write, with the places in the flash. The build lists it beside the
/// program.
pub fn images(elf: &Path) -> Result<Vec<(u32, PathBuf)>> {
    let wrong = |what: &str| Error::Target(format!("{}: {what}", elf.display()));
    let folder = elf.parent().unwrap_or(Path::new("."));
    if elf.file_name().is_some_and(|name| name == "zephyr.elf") {
        return zephyr(folder).ok_or_else(|| wrong("the file zephyr.bin is missing"));
    }
    let list = fs::read_to_string(folder.join("flasher_args.json"));
    let list =
        list.map_err(|_| wrong("build it with ESP-IDF, the list of its parts is missing"))?;
    let list: serde_json::Value =
        serde_json::from_str(&list).map_err(|error| wrong(&error.to_string()))?;
    let files = list["flash_files"].as_object();
    let files = files.ok_or_else(|| wrong("the list of its parts is damaged"))?;
    let part = |(offset, file): (&String, &serde_json::Value)| {
        let offset = u32::from_str_radix(offset.trim_start_matches("0x"), 16).ok()?;
        Some((offset, folder.join(file.as_str()?)))
    };
    let parts: Option<Vec<_>> = files.iter().map(part).collect();
    let mut parts = parts.ok_or_else(|| wrong("the list of its parts is damaged"))?;
    parts.sort();
    Ok(parts)
}

/// Zephyr has everything in one file, unless a bootloader was asked for.
fn zephyr(folder: &Path) -> Option<Vec<(u32, PathBuf)>> {
    let file = folder.join("zephyr.bin");
    let settings = fs::read_to_string(folder.join(".config")).unwrap_or_default();
    let is_set = |name: &str| settings.lines().any(|line| line == format!("{name}=y"));
    // The ROM of the first two families looks behind the first 4 KB.
    let first = is_set("CONFIG_SOC_SERIES_ESP32") || is_set("CONFIG_SOC_SERIES_ESP32S2");
    file.is_file()
        .then(|| vec![(if first { 0x1000 } else { 0 }, file)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_family() {
        let name = |chip| Family::of(chip).map(|family| family.name);
        assert_eq!(name("ESP32-C3-MINI-1"), Some("ESP32-C3"));
        assert_eq!(name("esp32c61"), Some("ESP32-C61"));
        assert_eq!(name("ESP32-WROOM-32"), Some("ESP32"));
        assert_eq!(name("ESP32-PICO-D4"), Some("ESP32"));
        assert_eq!(name("ESP32-P4"), Some("ESP32-P4"));
        assert_eq!(name("ESP32-X9"), None);
        assert_eq!(name("STM32F407VG"), None);
    }

    #[test]
    fn reads_the_list_of_the_build() {
        let folder = std::env::temp_dir().join(format!("blinkwright-esp-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let elf = folder.join("demo.elf");
        assert!(images(&elf).is_err());
        let list = r#"{"flash_files": {"0x10000": "demo.bin", "0x0": "boot/boot.bin"}}"#;
        fs::write(folder.join("flasher_args.json"), list).unwrap();
        let parts = images(&elf).unwrap();
        assert_eq!(parts[0], (0, folder.join("boot/boot.bin")));
        assert_eq!(parts[1].0, 0x1_0000);
        fs::remove_dir_all(folder).unwrap();
    }
}
