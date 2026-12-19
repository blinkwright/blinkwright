//! Descriptions of the registers of a chip, which Nordic publishes one by one.
//! Those of STM32 chips come with ST's tools.

use std::{fs, io, path::PathBuf};

use crate::install::{Download, fetch};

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

/// The start of a chip name, then address, size and checksum of its file. The
/// first that fits is the right one.
const FILES: [(&str, &str, u64, &str); 13] = [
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
];

fn find(chip: &str) -> Option<Download> {
    let chip = chip.to_ascii_uppercase();
    let (_, url, size, sha256) = FILES.iter().find(|(start, ..)| chip.starts_with(start))?;
    Some(Download::file(url, *size, sha256))
}

/// The description for this chip, if its manufacturer offers it. Downloads it
/// the first time, which takes a moment.
pub fn download_registers(chip: &str) -> Option<io::Result<PathBuf>> {
    let download = find(chip)?;
    let folder = settings::folder()?.join("registers");
    let path = folder.join(download.url.rsplit('/').next()?);
    if path.is_file() {
        return Some(Ok(path));
    }
    let part = folder.join(format!("{}.part", std::process::id()));
    let result = fs::create_dir_all(&folder)
        .and_then(|()| fetch(&download, &part, |_| true))
        .and_then(|()| fs::rename(&part, &path));
    fs::remove_file(&part).ok();
    Some(result.map(|()| path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_file_of_a_chip() {
        let name = |chip| find(chip)?.url.rsplit('/').next();
        assert_eq!(name("nRF51822_xxAA"), Some("nrf51.svd"));
        assert_eq!(name("nRF52832_xxAB"), Some("nrf52.svd"));
        assert_eq!(name("nRF5340_xxAA_APP"), Some("nrf5340_application.svd"));
        assert_eq!(name("nRF5340_xxAA_NET"), Some("nrf5340_network.svd"));
        assert_eq!(name("STM32F407VG"), None);
    }
}
