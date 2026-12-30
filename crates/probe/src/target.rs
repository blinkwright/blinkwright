//! Identifies an STM32, a Nordic chip or an RP2040 through any probe, using memory
//! reads only.

use serde::Serialize;

use crate::{Architecture, Error, Probe, Result, sleep};

const CPUID: u32 = 0xE000_ED00;
const ARM_IMPLEMENTER: u32 = 0x41;
/// Where the flash and the RAM of each STM32 begin.
const STM32_FLASH: u32 = 0x0800_0000;
const STM32_RAM: u32 = 0x2000_0000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TargetInfo {
    pub cpuid: u32,
    pub core: &'static str,
    /// STM32 device identifier, from the DBGMCU peripheral.
    pub device_id: Option<u16>,
    pub revision_id: Option<u16>,
    pub device: Option<&'static str>,
}

/// Reads the CPU and device identifiers. Does not halt the core.
pub fn identify(probe: &mut dyn Probe) -> Result<TargetInfo> {
    let core = match probe.architecture() {
        Architecture::Arm => return identify_arm(probe),
        Architecture::RiscV => "RISC-V",
        Architecture::Xtensa => "Xtensa",
    };
    Ok(TargetInfo {
        cpuid: 0,
        core,
        device_id: None,
        revision_id: None,
        device: probe.chip(),
    })
}

/// While the program of an STM32F7 sleeps, even the registers of its core repeat
/// an old word, see `sleep`. That takes longer, so only if the first look fails.
fn identify_arm(probe: &mut dyn Probe) -> Result<TargetInfo> {
    let found = identify_with(|address| probe.read_u32(address));
    let may_sleep = match &found {
        Ok(info) => info.core == "Cortex-M7" && info.device.is_none(),
        Err(why) => matches!(why, Error::Target(_)),
    };
    if !may_sleep {
        return found;
    }
    identify_with(|address| sleep::read_awake(probe, address)).or(found)
}

/// Whether an STM32 has read protection level 1. A debugger then reaches the
/// core and the RAM, but not the flash.
pub fn is_read_protected(probe: &mut dyn Probe) -> bool {
    probe.architecture() == Architecture::Arm
        && is_protected_with(|address| probe.read_u32(address))
}

fn is_protected_with(mut read: impl FnMut(u32) -> Result<u32>) -> bool {
    let is_stm32 = identify_with(&mut read).is_ok_and(|info| info.device_id.is_some());
    is_stm32 && read(STM32_RAM).is_ok() && matches!(read(STM32_FLASH), Err(Error::Target(_)))
}

fn identify_with(mut read: impl FnMut(u32) -> Result<u32>) -> Result<TargetInfo> {
    let cpuid = read(CPUID)?;
    if cpuid >> 24 != ARM_IMPLEMENTER {
        return Err(Error::Target(format!(
            "unexpected CPUID value {cpuid:#010x}; check power and SWD wiring"
        )));
    }
    let (core, id_addresses) = core_details((cpuid >> 4) & 0xFFF);

    // The register address depends on the STM32 family. A wrong address
    // either fails or reads as zero, so each candidate is checked.
    let idcode = id_addresses.iter().find_map(|&address| {
        let value = read(address).ok()?;
        (value != 0 && value != u32::MAX).then_some(value)
    });
    let device_id = idcode.map(|v| (v & 0xFFF) as u16);

    let device = match device_id {
        Some(id) => device_name(id),
        None => nordic(core, &mut read).or_else(|| raspberry(core, &mut read)),
    };

    Ok(TargetInfo {
        cpuid,
        core,
        device_id,
        revision_id: idcode.map(|v| (v >> 16) as u16),
        device,
    })
}

/// Whether the chip that was found is surely not the one of the project. Both are
/// compared only by their series, because a board can stand in for a smaller
/// chip, as the nRF52840-DK does for an nRF52811.
pub fn is_other(found: &str, wanted: &str) -> bool {
    matches!((series(found), series(wanted)), (Some(found), Some(wanted)) if found != wanted)
}

/// `STM32F4` or `NRF52`. `None` for names that say nothing, such as `Cortex-M4`.
fn series(chip: &str) -> Option<String> {
    let chip = chip.to_ascii_uppercase();
    let length = if chip.starts_with("STM32") { 7 } else { 5 };
    let is_known = chip.starts_with("STM32") || chip.starts_with("NRF");
    chip.get(..length).filter(|_| is_known).map(str::to_owned)
}

/// Returns the core name and the possible addresses of `DBGMCU_IDCODE`.
fn core_details(part: u32) -> (&'static str, &'static [u32]) {
    match part {
        0xC20 => ("Cortex-M0", &[0x4001_5800]),
        0xC60 => ("Cortex-M0+", &[0x4001_5800]),
        0xC23 => ("Cortex-M3", &[0xE004_2000]),
        0xC24 => ("Cortex-M4", &[0xE004_2000]),
        0xC27 => ("Cortex-M7", &[0xE004_2000, 0x5C00_1000]),
        0xD21 => ("Cortex-M33", &[0xE004_4000, 0x4402_4000]),
        _ => ("unknown Arm core", &[]),
    }
}

/// Nordic's chips keep their name in a description from the factory.
fn nordic(core: &str, read: &mut impl FnMut(u32) -> Result<u32>) -> Option<&'static str> {
    let mut is = |address, value| read(address).is_ok_and(|found| found == value);
    match core {
        // It has no name, but the size of a page and their number.
        "Cortex-M0" => {
            let sizes = [128, 256];
            let known = is(0x1000_0010, 1024) && sizes.iter().any(|size| is(0x1000_0014, *size));
            known.then_some("nRF51")
        }
        "Cortex-M4" => match read(0x1000_0100).ok()? {
            0x52805 => Some("nRF52805"),
            0x52810 => Some("nRF52810"),
            0x52811 => Some("nRF52811"),
            0x52820 => Some("nRF52820"),
            0x52832 => Some("nRF52832"),
            0x52833 => Some("nRF52833"),
            0x52840 => Some("nRF52840"),
            _ => None,
        },
        "Cortex-M33" if is(0x00FF_020C, 0x5340) || is(0x01FF_020C, 0x5340) => Some("nRF5340"),
        "Cortex-M33" => match read(0x00FF_C31C).ok()? {
            0x54B05 => Some("nRF54L05"),
            0x54B10 => Some("nRF54L10"),
            0x54B15 => Some("nRF54L15"),
            _ => None,
        },
        _ => None,
    }
}

/// `CHIP_ID` of an RP2040, whose highest digit is the revision.
fn raspberry(core: &str, read: &mut impl FnMut(u32) -> Result<u32>) -> Option<&'static str> {
    let id = (core == "Cortex-M0+").then(|| read(0x4000_0000).ok())??;
    (id & 0x0FFF_FFFF == 0x0000_2927).then_some("RP2040")
}

/// Names follow the device database of STM32CubeProgrammer.
fn device_name(id: u16) -> Option<&'static str> {
    Some(match id {
        0x410 => "STM32F101/F102/F103 medium-density",
        0x411 => "STM32F2xx",
        0x412 => "STM32F101/F102/F103 Low-density",
        0x413 => "STM32F405/F407/F415/F417",
        0x414 => "STM32F101/F103 high-density",
        0x415 => "STM32L4x1/L475/L476/L486",
        0x416 => "STM32L100x8/L100xB/L15xx6/L15xx8/L15xxB",
        0x417 => "STM32L05x/L06x/L010",
        0x418 => "STM32F105/F107 Connectivity Line",
        0x419 => "STM32F42x/F43x",
        0x420 => "STM32F100 Low/Medium density Value Line",
        0x421 => "STM32F446",
        0x422 => "STM32F302xB-xC/F303xB-xC/F358",
        0x423 => "STM32F401xB/C",
        0x425 => "STM32L03x/L04x/L010",
        0x427 => "STM32L100xC/L15xxC/L162xC",
        0x428 => "STM32F100 High-density Value Line",
        0x429 => "STM32L100x6xxA/L100x8xxA/L100xBxxA/L15xx6xxA/L15xx8xxA/L15xxBxxA",
        0x42A => "STM32U3C5/STM32U3B5",
        0x42B => "STM32U356/STM32U366",
        0x42C => "STM32U335/STM32U345",
        0x42D => "STM32U396/STM32U3A6",
        0x430 => "STM32F101/F103 XL-density",
        0x431 => "STM32F411xC/E",
        0x432 => "STM32F37xx",
        0x433 => "STM32F401xD/E",
        0x434 => "STM32F469xx/F467xx",
        0x435 => "STM32L43x/L44x",
        0x436 => "STM32L15xxD/L162xD",
        0x437 => "STM32L15xxE/L162xE",
        0x438 => "STM32F303x4-x6-x8/F328xx/F334xx",
        0x439 => "STM32F301x4-x6-x8/F302x4-x6-x8/F318xx",
        0x440 => "STM32F05x/F030x8",
        0x441 => "STM32F412",
        0x442 => "STM32F09x/F030xC",
        0x443 => "STM32C01x",
        0x444 => "STM32F03x",
        0x445 => "STM32F04x/F070x6",
        0x446 => "STM32F302xE/F303xE/F398xx",
        0x447 => "STM32L07x/L08x/L010",
        0x448 => "STM32F07x",
        0x449 => "STM32F74x/F75x",
        0x44A => "STM32G55x/56x",
        0x44B => "STM32G53x/54x",
        0x44C => "STM32C05x",
        0x44D => "STM32C09x",
        0x44E => "STM32C5x",
        0x44F => "STM32C53x/542",
        0x450 => "STM32H7xx",
        0x451 => "STM32F76x/F77x",
        0x452 => "STM32F72x/F73x",
        0x453 => "STM32C03x",
        0x454 => "STM32U375/STM32U385",
        0x455 => "STM32U535/U545",
        0x456 => "STM32G051/G061",
        0x457 => "STM32L01x/L02x",
        0x458 => "STM32F410",
        0x459 => "STM32U031",
        0x45A => "STM32C59x/5A3",
        0x45C => "STM32C5J1xx",
        0x45E => "STM32C5Pxxx",
        0x460 => "STM32G07x/G08x",
        0x461 => "STM32L496xx/L4A6xx",
        0x462 => "STM32L45x/L46x",
        0x463 => "STM32F413/F423",
        0x464 => "STM32L41x",
        0x466 => "STM32G03x/G04x",
        0x467 => "STM32G0B0xx/B1xx/C1xx",
        0x468 => "STM32G43x/G44x",
        0x469 => "STM32G47x/G48x",
        0x470 => "STM32L4Rxxx/L4Sxxx",
        0x471 => "STM32L4Pxxx/L4Qxxx",
        0x472 => "STM32L5xx",
        0x474 => "STM32H50x",
        0x476 => "STM32U5Fx/5Gx",
        0x478 => "STM32H533/523",
        0x479 => "STM32G491xC/E",
        0x47A => "STM32H5F4xJ/H5F5xJ/H5E4xJ/H5E5xJ",
        0x47B => "STM32H7Pxxx",
        0x47C => "STM32H5x",
        0x480 => "STM32H7A/B",
        0x481 => "STM32U5xx",
        0x482 => "STM32U575/U585",
        0x483 => "STM32H72x/H73x",
        0x484 => "STM32H5xx",
        0x485 => "STM32H7RSxx",
        0x486 => "STM32N6xx",
        0x489 => "STM32U073/STM32U083",
        0x492 => "STM32WBA52/54/55",
        0x493 => "STM32C07x",
        0x494 => "STM32WB1xxx",
        0x495 => "STM32WB5x/35xx",
        0x496 => "STM32WB35xx",
        0x497 => "STM32WLxx",
        0x499 => "STM32V8xx",
        0x49A => "STM32WL4x",
        0x4B0 => "STM32WBA6",
        0x4B2 => "STM32WBA2",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    type FakeTarget = Vec<(u32, u32)>;

    fn read(target: &FakeTarget, address: u32) -> Result<u32> {
        let found = target.iter().find(|(a, _)| *a == address);
        found
            .map(|(_, v)| *v)
            .ok_or(Error::Target("bus fault".into()))
    }

    #[test]
    fn notices_the_board_of_another_project() {
        assert!(is_other("nRF54L15", "nRF52832_xxAA"));
        assert!(is_other("STM32F405/F407/F415/F417", "nRF52832_xxAA"));
        assert!(is_other("STM32F446", "STM32F746NG"));
        for (found, wanted) in [
            ("nRF52840", "nRF52811_xxAA"),
            ("nRF5340", "NRF5340_XXAA_APP"),
            ("STM32H7xx", "STM32H745ZI_M4"),
            ("STM32F446", "Cortex-M4"),
            ("nRF51", ""),
            ("nRF52832", "RP2040"),
        ] {
            assert!(!is_other(found, wanted), "{found} {wanted}");
        }
    }

    #[test]
    fn a_protected_stm32_shows_its_ram_but_not_its_flash() {
        let mut target: FakeTarget = vec![
            (CPUID, 0x410F_C241),
            (0xE004_2000, 0x1007_6433),
            (STM32_RAM, 0),
        ];
        assert!(is_protected_with(|a| read(&target, a)));
        target.push((STM32_FLASH, 0x2001_8000));
        assert!(!is_protected_with(|a| read(&target, a)));
        let unreachable = vec![(CPUID, 0x410F_C241), (0xE004_2000, 0x1007_6433)];
        assert!(!is_protected_with(|a| read(&unreachable, a)));
    }

    #[test]
    fn identifies_stm32f407() {
        let target: FakeTarget = vec![(CPUID, 0x410F_C241), (0xE004_2000, 0x1007_6413)];
        let info = identify_with(|a| read(&target, a)).unwrap();
        assert_eq!(info.core, "Cortex-M4");
        assert_eq!(info.device_id, Some(0x413));
        assert_eq!(info.revision_id, Some(0x1007));
        assert_eq!(info.device, Some("STM32F405/F407/F415/F417"));
    }

    #[test]
    fn identifies_an_rp2040_of_each_revision() {
        for id in [0x1000_2927, 0x2000_2927, 0x3000_2927] {
            let target: FakeTarget =
                vec![(CPUID, 0x410C_C601), (0x4001_5800, 0), (0x4000_0000, id)];
            let info = identify_with(|a| read(&target, a)).unwrap();
            assert_eq!((info.core, info.device), ("Cortex-M0+", Some("RP2040")));
        }
        // The first timer of a small STM32 is at the same place.
        let other: FakeTarget = vec![(CPUID, 0x410C_C601), (0x4000_0000, 0x81)];
        assert_eq!(identify_with(|a| read(&other, a)).unwrap().device, None);
    }

    #[test]
    fn identifies_an_stm32_with_a_cortex_m0() {
        let target: FakeTarget = vec![(CPUID, 0x410C_C200), (0x4001_5800, 0x1000_6444)];
        let info = identify_with(|a| read(&target, a)).unwrap();
        assert_eq!((info.core, info.device), ("Cortex-M0", Some("STM32F03x")));
    }

    #[test]
    fn identifies_nordic_chips() {
        let device = |target: FakeTarget| identify_with(|a| read(&target, a)).unwrap().device;
        let nrf52 = vec![(CPUID, 0x410F_C241), (0x1000_0100, 0x52840)];
        assert_eq!(device(nrf52), Some("nRF52840"));
        let nrf51 = vec![
            (CPUID, 0x410C_C200),
            (0x1000_0010, 1024),
            (0x1000_0014, 256),
        ];
        assert_eq!(device(nrf51), Some("nRF51"));
        let nrf53 = vec![(CPUID, 0x410F_D212), (0x00FF_020C, 0x5340)];
        assert_eq!(device(nrf53), Some("nRF5340"));
        let nrf54 = vec![(CPUID, 0x411F_D210), (0x00FF_C31C, 0x54B15)];
        assert_eq!(device(nrf54), Some("nRF54L15"));
    }

    #[test]
    fn finds_the_identity_that_a_newer_family_has_elsewhere() {
        let target: FakeTarget = vec![
            (CPUID, 0x410F_D214),
            (0xE004_4000, 0),
            (0x4402_4000, 0x1001_645A),
        ];
        let info = identify_with(|a| read(&target, a)).unwrap();
        assert_eq!(info.device_id, Some(0x45A));
        assert!(info.device.unwrap().starts_with("STM32C5"));
    }

    #[test]
    fn tries_next_address_when_first_fails() {
        let target: FakeTarget = vec![(CPUID, 0x411F_C271), (0x5C00_1000, 0x2003_6450)];
        assert_eq!(
            identify_with(|a| read(&target, a)).unwrap().device,
            Some("STM32H7xx")
        );
    }

    #[test]
    fn unreadable_device_id_is_not_an_error() {
        let info = identify_with(|a| read(&vec![(CPUID, 0x410F_C241)], a)).unwrap();
        assert_eq!((info.device_id, info.device), (None, None));
    }

    #[test]
    fn rejects_floating_bus() {
        let target: FakeTarget = vec![(CPUID, u32::MAX)];
        assert!(matches!(
            identify_with(|a| read(&target, a)),
            Err(Error::Target(_))
        ));
    }
}
