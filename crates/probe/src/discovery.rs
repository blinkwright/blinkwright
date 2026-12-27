//! Finds debug probes by USB identifier, without opening them.

use nusb::MaybeFuture;
use serde::{Deserialize, Serialize};

use crate::{Error, Result, esp, nordic};

const VENDOR_SEGGER: u16 = 0x1366;
const VENDOR_ST: u16 = 0x0483;
const VENDOR_ESPRESSIF: u16 = 0x303A;
const VENDOR_FTDI: u16 = 0x0403;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProbeKind {
    JLink,
    StLinkV1,
    StLinkV2,
    StLinkV21,
    StLinkV3,
    /// The probe inside an ESP32 chip.
    EspUsb,
    /// The chip FT2232H, which other adapters have too.
    EspProg,
    EspProg2,
}

impl ProbeKind {
    fn from_usb(vendor: u16, product: u16) -> Option<Self> {
        match (vendor, product) {
            (VENDOR_SEGGER, _) => Some(Self::JLink),
            (VENDOR_ST, 0x3744) => Some(Self::StLinkV1),
            (VENDOR_ST, 0x3748) => Some(Self::StLinkV2),
            (VENDOR_ST, 0x374b | 0x3752) => Some(Self::StLinkV21),
            (VENDOR_ST, 0x374d | 0x374e | 0x374f | 0x3753 | 0x3754 | 0x3757) => {
                Some(Self::StLinkV3)
            }
            (VENDOR_ESPRESSIF, 0x1001) => Some(Self::EspUsb),
            (VENDOR_ESPRESSIF, 0x1002) => Some(Self::EspProg2),
            (VENDOR_FTDI, 0x6010) => Some(Self::EspProg),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::JLink => "J-Link",
            Self::StLinkV1 => "ST-LINK/V1",
            Self::StLinkV2 => "ST-LINK/V2",
            Self::StLinkV21 => "ST-LINK/V2-1",
            Self::StLinkV3 => "STLINK-V3",
            Self::EspUsb => "ESP32 USB",
            Self::EspProg => "ESP-Prog",
            Self::EspProg2 => "ESP-Prog-2",
        }
    }

    pub fn is_st_link(self) -> bool {
        self.id_prefix() == "stlink"
    }

    /// Whether it can debug this chip.
    pub fn fits(self, chip: &str) -> bool {
        fits(self.id_prefix(), chip)
    }

    /// The first part of [`ProbeInfo::id`].
    fn id_prefix(self) -> &'static str {
        match self {
            Self::JLink => "jlink",
            Self::EspUsb | Self::EspProg | Self::EspProg2 => "esp",
            _ => "stlink",
        }
    }
}

/// Whether a probe can write and debug a chip. `probe` is its identifier or only
/// the kind in it, such as `stlink`.
pub fn fits(probe: &str, chip: &str) -> bool {
    match probe.split(':').next() {
        Some("esp") => esp::is_esp(chip),
        // ST's programmer takes only chips of ST. For Nordic we have our own.
        Some("stlink") => {
            let chip = chip.to_ascii_uppercase();
            let is_st = chip.starts_with("STM32") && !chip.starts_with("STM32MP");
            // Projects without a chip, or with only its core, may try.
            let is_open = chip.is_empty() || chip.starts_with("CORTEX");
            is_st || is_open || nordic::supports(&chip)
        }
        _ => true,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeInfo {
    /// Stable identifier, for example `jlink:260112345`.
    pub id: String,
    pub kind: ProbeKind,
    pub serial: String,
    pub vendor_id: u16,
    pub product_id: u16,
}

impl ProbeInfo {
    fn new(kind: ProbeKind, vendor_id: u16, product_id: u16, raw_serial: &str) -> Self {
        let serial = normalize_serial(kind, raw_serial);
        Self {
            id: format!("{}:{serial}", kind.id_prefix()),
            kind,
            serial,
            vendor_id,
            product_id,
        }
    }

    /// Describes a USB device, or returns `None` if it is not a known probe.
    pub fn from_usb_device(device: &nusb::DeviceInfo) -> Option<Self> {
        let (vendor, product) = (device.vendor_id(), device.product_id());
        let kind = ProbeKind::from_usb(vendor, product)?;
        let serial = device.serial_number().unwrap_or("unknown");
        Some(Self::new(kind, vendor, product, serial))
    }
}

/// Lists connected probes, sorted by identifier.
pub fn list() -> Result<Vec<ProbeInfo>> {
    let devices = nusb::list_devices()
        .wait()
        .map_err(|e| Error::Usb(e.to_string()))?;
    let mut probes: Vec<_> = devices
        .filter_map(|d| ProbeInfo::from_usb_device(&d))
        .collect();
    probes.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(probes)
}

/// J-Link pads its serial number with zeros. Some ST-LINK/V2 units report raw
/// bytes instead of text, so those are shown in hexadecimal.
fn normalize_serial(kind: ProbeKind, raw: &str) -> String {
    if kind == ProbeKind::JLink
        && let Ok(number) = raw.parse::<u32>()
    {
        return number.to_string();
    }
    // An ESP32 uses its network address, such as `7C:DF:A1:00:00:00`.
    if kind == ProbeKind::EspUsb {
        return raw.to_owned();
    }
    if !raw.is_empty() && raw.chars().all(|c| c.is_ascii_alphanumeric()) {
        return raw.to_owned();
    }
    raw.chars().map(|c| format!("{:02X}", c as u32)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rules_for_linux_name_every_probe() {
        let rules = include_str!("../../../assets/linux/70-blinkwright-probes.rules");
        for vendor in [VENDOR_ST, VENDOR_ESPRESSIF, VENDOR_FTDI] {
            let vendor_rule = format!("ATTRS{{idVendor}}==\"{vendor:04x}\"");
            let lines = rules.lines().filter(|line| line.starts_with(&vendor_rule));
            let lines: Vec<_> = lines.collect();
            for product in 0..=u16::MAX {
                let known = ProbeKind::from_usb(vendor, product).is_some();
                let named = format!("{product:04x}");
                let listed = lines.iter().any(|line| {
                    let products = line.split('"').nth(3).unwrap();
                    products.split('|').any(|one| one == named)
                });
                assert_eq!(listed, known, "{vendor:04x}:{named}");
            }
        }
    }

    #[test]
    fn no_probe_is_taken_for_a_modem() {
        let rules = include_str!("../../../assets/linux/70-blinkwright-probes.rules");
        for vendor in [VENDOR_ST, VENDOR_ESPRESSIF, VENDOR_FTDI, VENDOR_SEGGER] {
            let vendor_rule = format!("ATTRS{{idVendor}}==\"{vendor:04x}\"");
            let mut lines = rules.lines().filter(|line| line.starts_with(&vendor_rule));
            let ignored = |line: &str| line.ends_with("ENV{ID_MM_DEVICE_IGNORE}=\"1\"");
            assert!(
                lines.clone().count() > 0 && lines.all(ignored),
                "{vendor:04x}"
            );
        }
    }

    #[test]
    fn recognises_known_probes() {
        assert_eq!(ProbeKind::from_usb(0x1366, 0x0101), Some(ProbeKind::JLink));
        assert_eq!(
            ProbeKind::from_usb(0x0483, 0x3744),
            Some(ProbeKind::StLinkV1)
        );
        assert_eq!(
            ProbeKind::from_usb(0x0483, 0x3748),
            Some(ProbeKind::StLinkV2)
        );
        assert_eq!(
            ProbeKind::from_usb(0x0483, 0x5740),
            None,
            "ST virtual COM port"
        );
    }

    #[test]
    fn knows_the_chips_of_a_probe() {
        let own = ProbeKind::from_usb(0x303A, 0x1001).unwrap();
        assert!(own.fits("ESP32-C3") && !own.fits("STM32F407VG"));
        assert!(ProbeKind::JLink.fits("ESP32") && ProbeKind::JLink.fits("nRF52840_xxAA"));
        assert!(ProbeKind::StLinkV2.fits("STM32F407VG") && !ProbeKind::StLinkV2.fits("ESP32"));
        assert!(fits("stlink:1", "nRF52832_xxAA") && !fits("stlink:1", "nRF5340_xxAA_APP"));
        assert!(!fits("stlink", "RP2040") && fits("stlink", "") && fits("emulator", "RP2040"));
        let info = ProbeInfo::new(own, 0x303A, 0x1001, "7C:DF:A1:00:00:01");
        assert_eq!(info.id, "esp:7C:DF:A1:00:00:01");
    }

    #[test]
    fn removes_padding_from_jlink_serial() {
        let info = ProbeInfo::new(ProbeKind::JLink, 0x1366, 0x0101, "000260112345");
        assert_eq!(info.id, "jlink:260112345");
    }

    #[test]
    fn shows_binary_stlink_serial_as_hex() {
        assert_eq!(
            normalize_serial(ProbeKind::StLinkV2, "H\u{ff}\u{6}"),
            "48FF06"
        );
    }
}
