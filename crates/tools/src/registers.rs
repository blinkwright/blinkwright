//! Descriptions of the registers of a chip, which ST, Nordic and Espressif
//! publish one by one. ST's tools bring those of STM32 chips too, except for
//! STM32CubeProgrammer on Linux on Arm.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use peripherals::best_file;

use crate::install::fetch_file;

const OF_ST: &str = include_str!("../data/stm32-registers.txt");

/// One version of Nordic's `nrfx`, so that the files never change.
macro_rules! nordic {
    ($file:literal) => {
        concat!(
            "https://raw.githubusercontent.com/NordicSemiconductor/nrfx/",
            "5822caf07442042310103c391dd91cbcaaaa1beb/bsp/stable/mdk/",
            $file,
            ".svd"
        )
    };
}

/// The same for Espressif's repository.
macro_rules! espressif {
    ($file:literal) => {
        concat!(
            "https://raw.githubusercontent.com/espressif/svd/",
            "be20aa12560889d6125d144cdb48cf615ac17628/svd/",
            $file,
            ".svd"
        )
    };
}

/// Their names start like those of others, but there is no description yet.
const WITHOUT: [&str; 5] = [
    "ESP32-C5",
    "ESP32-C61",
    "ESP32-H21",
    "ESP32-H4",
    "ESP32-S31",
];

/// The start of a chip name, then address, size and checksum of its file. The
/// first that fits is the right one.
const FILES: [(&str, &str, u64, &str); 21] = [
    (
        "NRF51",
        nordic!("nrf51/nrf51"),
        798_198,
        "296dc41a66cb7c76ddb5da57fc314fd4d7dc7c3471f0c591222d9495a28058cf",
    ),
    (
        "NRF52805",
        nordic!("nrf52/nrf52805/nrf52805"),
        1_238_018,
        "0ef5ad448779555cb98e2f7b5c01d7abe7747bc0f5f409511811083d48b4bb63",
    ),
    (
        "NRF52810",
        nordic!("nrf52/nrf52810/nrf52810"),
        1_365_497,
        "4ee4655a2bb9aca4ab5058dfe8e8fa47e12054474f4fedb5bc633d789ea5ffd5",
    ),
    (
        "NRF52811",
        nordic!("nrf52/nrf52811/nrf52811"),
        1_450_226,
        "5b3eb290b5c68ba4d7d20490c7b193d199d4586648b6e0afe10b12b942ce2494",
    ),
    (
        "NRF52820",
        nordic!("nrf52/nrf52820/nrf52820"),
        1_455_521,
        "76beaef9b22d63d84c0cadb7c5a7c0a3fda7834fc3aa2dcc0def2846656b2ff1",
    ),
    (
        "NRF52832",
        nordic!("nrf52/nrf52832/nrf52"),
        1_789_155,
        "d82d1fe46352173f6105dfec60f8c32d56eddb1f5d383b9b078617f7127f6699",
    ),
    (
        "NRF52833",
        nordic!("nrf52/nrf52833/nrf52833"),
        2_064_578,
        "c57589e40ccc10197e722b0894e065c2da2f69162c1bcf02479554fb4af7ce2f",
    ),
    (
        "NRF52840",
        nordic!("nrf52/nrf52840/nrf52840"),
        2_327_129,
        "36811b78ad002563d05f58c1467160e8dc4f7226b086c780583bc1a2204c485f",
    ),
    (
        "NRF5340_XXAA_NET",
        nordic!("nrf53/nrf5340/nrf5340_network"),
        1_517_860,
        "b00cc047516056cc9ab8d7ba459a34a647427252a25d6a6a5a689850d7aa1485",
    ),
    (
        "NRF5340",
        nordic!("nrf53/nrf5340/nrf5340_application"),
        2_538_864,
        "35735620b95d7cb5ebf36485ad5d5be52d4ea3e3bf81dcec62ea8c4d38d48c76",
    ),
    (
        "NRF54L05",
        nordic!("nrf54l/nrf54l05/nrf54l05_application"),
        3_542_863,
        "373259c8fc406bce6e5e6b639c0aa799f2552a9d2602118d9a15dedb3826c743",
    ),
    (
        "NRF54L10",
        nordic!("nrf54l/nrf54l10/nrf54l10_application"),
        3_542_863,
        "93566c25da6073528024f0c782755f97f3ba720c7640b37dd86811eb544fed54",
    ),
    (
        "NRF54L15",
        nordic!("nrf54l/nrf54l15/nrf54l15_application"),
        3_542_863,
        "b4787bb032b71c00341d5e00ad4ee64bb23bc3762879335570278a4e641ed44b",
    ),
    (
        "ESP32-C2",
        espressif!("esp32c2"),
        838_066,
        "966777659ac55db6ce5aff5b27198228ece570128fb3e5a8f4e0c56707f7c623",
    ),
    (
        "ESP32-C3",
        espressif!("esp32c3"),
        1_366_305,
        "9ef33dbff56d807996fd8edfa4aa4ad008b5a861c241d36280caa0dedbbca41a",
    ),
    (
        "ESP32-C6",
        espressif!("esp32c6"),
        2_823_563,
        "519b374c472483b170d6e5b479e48c07675c18af5bf2613c61eff888dc0fc8cd",
    ),
    (
        "ESP32-H2",
        espressif!("esp32h2"),
        2_125_669,
        "78b63a839a7968e178a61495a024857cb93f12c8b80c74fd70470c3e8671080a",
    ),
    (
        "ESP32-P4",
        espressif!("esp32p4"),
        5_383_915,
        "ef13fce373f783e17f64440c5ef945167c8fb40ea6ae4cc751d027993f5092da",
    ),
    (
        "ESP32-S2",
        espressif!("esp32s2"),
        1_856_197,
        "082b2ee12c2bf955ee330eb51a72b525962ea90d2174d0fa01d02d1cdd83a546",
    ),
    (
        "ESP32-S3",
        espressif!("esp32s3"),
        2_781_196,
        "d7629249eba2ad660a960530d124966e9274c8228341380dd4102f251e879e17",
    ),
    (
        "ESP32",
        espressif!("esp32"),
        1_726_634,
        "f80fb973c19896eb904c00efcead9242f0027deb0a297b7b427d6982172dfcac",
    ),
];

/// A file at the website of its manufacturer.
struct Published {
    url: String,
    size: u64,
    sha256: &'static str,
}

impl Published {
    fn name(&self) -> Option<&str> {
        self.url.rsplit('/').next()
    }
}

fn find(chip: &str) -> Option<Published> {
    let chip = chip.to_ascii_uppercase();
    if chip.starts_with("STM32") {
        return of_st(&chip);
    }
    if WITHOUT.iter().any(|name| chip.starts_with(name)) {
        return None;
    }
    let (_, url, size, sha256) = FILES.iter().find(|(start, ..)| chip.starts_with(start))?;
    Some(Published {
        url: (*url).to_owned(),
        size: *size,
        sha256,
    })
}

fn of_st(chip: &str) -> Option<Published> {
    let names: Vec<_> = files_of_st().map(|(name, _)| PathBuf::from(name)).collect();
    let best = best_file(chip, &names)?;
    files_of_st()
        .find(|(name, _)| best == Path::new(name))
        .map(|(_, file)| file)
}

/// The name of each file, as `STM32F401.svd`, and where it is.
fn files_of_st() -> impl Iterator<Item = (String, Published)> {
    let mut folder = "";
    let lines = OF_ST.lines().filter(|line| !line.starts_with('#'));
    lines.filter_map(move |line| {
        let mut parts = line.split(' ');
        let name = parts.next()?;
        let Some(size) = parts.next() else {
            folder = name;
            return None;
        };
        let name = format!("{name}.svd");
        let file = Published {
            url: format!("https://raw.githubusercontent.com/{folder}/{name}"),
            size: size.parse().ok()?,
            sha256: parts.next()?,
        };
        Some((name, file))
    })
}

/// The description for this chip, if its manufacturer offers it. Downloads it
/// the first time, which takes a moment.
pub fn download_registers(chip: &str) -> Option<io::Result<PathBuf>> {
    let file = find(chip)?;
    let folder = settings::folder()?.join("registers");
    if let Some(path) = kept_in(&folder, chip) {
        return Some(Ok(path));
    }
    let path = folder.join(file.name()?);
    let part = folder.join(format!("{}.part", std::process::id()));
    let result = fs::create_dir_all(&folder)
        .and_then(|()| fetch_file(&file.url, file.size, file.sha256, &part, |_| true))
        .and_then(|()| fs::rename(&part, &path));
    fs::remove_file(&part).ok();
    Some(result.map(|()| path))
}

/// What [`download_registers`] has brought before.
pub fn downloaded_registers(chip: &str) -> Option<PathBuf> {
    kept_in(&settings::folder()?.join("registers"), chip)
}

fn kept_in(folder: &Path, chip: &str) -> Option<PathBuf> {
    let path = folder.join(find(chip)?.name()?);
    path.is_file().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_downloaded_once() {
        let folder = std::env::temp_dir().join(format!("blinkwright-svd-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(kept_in(&folder, "nRF52832_xxAA"), None);
        let file = folder.join("nrf52.svd");
        fs::write(&file, "").unwrap();
        assert_eq!(kept_in(&folder, "nRF52832_xxAA"), Some(file));
        assert_eq!(kept_in(&folder, "nRF52840_xxAA"), None);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn finds_the_file_of_a_chip() {
        let name = |chip| Some(find(chip)?.name()?.to_owned());
        let is = |chip, file: &str| assert_eq!(name(chip).as_deref(), Some(file), "{chip}");
        is("nRF51822_xxAA", "nrf51.svd");
        is("nRF52832_xxAB", "nrf52.svd");
        is("nRF5340_xxAA_APP", "nrf5340_application.svd");
        is("nRF5340_xxAA_NET", "nrf5340_network.svd");
        is("ESP32-C3-MINI-1", "esp32c3.svd");
        is("ESP32-WROOM-32", "esp32.svd");
        assert_eq!(name("ESP32-C61"), None);
        is("STM32F401RE", "STM32F401.svd");
        is("STM32F103C8", "STM32F103.svd");
        is("STM32WBA22KE", "STM32WBA22.svd");
        is("stm32l431rc", "STM32L4x1.svd");
        is("STM32H745ZI", "STM32H745_CM7.svd");
        is("STM32WB55RG", "STM32WB55_CM4.svd");
        is("STM32C5A3ZG", "STM32C5A3.svd");
        assert_eq!(name("STM32MP157"), None);
        assert_eq!(name("RP2040"), None);
    }

    #[test]
    fn each_file_of_st_can_be_checked() {
        let files: Vec<_> = files_of_st().collect();
        let lines = OF_ST.lines().filter(|line| line.contains(' '));
        let expected = lines.filter(|line| !line.starts_with('#')).count();
        assert_eq!(files.len(), expected);
        for (name, file) in &files {
            assert_eq!(file.sha256.len(), 64, "{name}");
            // The repository, the commit, the folders and the file.
            assert!(file.url.split('/').count() >= 8, "{}", file.url);
            assert_eq!(files.iter().filter(|(other, _)| other == name).count(), 1);
        }
    }

    #[test]
    #[ignore = "needs the internet"]
    fn st_has_the_files() {
        let folder = std::env::temp_dir().join(format!("blinkwright-st-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        // One of Open-CMSIS-Pack, one of our own, and one of each of ST.
        for chip in ["F401RE", "F103C8", "C5A3ZG", "G563", "H7P5"] {
            let file = find(&format!("STM32{chip}")).unwrap();
            let path = folder.join(file.name().unwrap());
            fetch_file(&file.url, file.size, file.sha256, &path, |_| true).unwrap();
            let device = peripherals::Device::load(&path).unwrap();
            assert!(device.peripherals.len() > 10, "{chip}");
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
