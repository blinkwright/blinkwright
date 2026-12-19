//! Identifies an STM32 through any probe, using memory reads only.

use serde::Serialize;

use crate::{Error, Probe, Result};

const CPUID: u32 = 0xE000_ED00;
const ARM_IMPLEMENTER: u32 = 0x41;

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
    identify_with(|address| probe.read_u32(address))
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

    Ok(TargetInfo {
        cpuid,
        core,
        device_id,
        revision_id: idcode.map(|v| (v >> 16) as u16),
        device: device_id.and_then(device_name),
    })
}

/// Returns the core name and the possible addresses of `DBGMCU_IDCODE`.
fn core_details(part: u32) -> (&'static str, &'static [u32]) {
    match part {
        0xC20 => ("Cortex-M0", &[0x4001_5800]),
        0xC60 => ("Cortex-M0+", &[0x4001_5800]),
        0xC23 => ("Cortex-M3", &[0xE004_2000]),
        0xC24 => ("Cortex-M4", &[0xE004_2000]),
        0xC27 => ("Cortex-M7", &[0xE004_2000, 0x5C00_1000]),
        0xD21 => ("Cortex-M33", &[0xE004_4000]),
        _ => ("unknown Arm core", &[]),
    }
}

/// Names follow the device database of STM32CubeProgrammer.
fn device_name(id: u16) -> Option<&'static str> {
    Some(match id {
        0x410 => "STM32F101/F102/F103 medium-density",
        0x411 => "STM32F2xx",
        0x413 => "STM32F405/F407/F415/F417",
        0x414 => "STM32F101/F103 high-density",
        0x415 => "STM32L4x1/L475/L476/L486",
        0x419 => "STM32F42x/F43x",
        0x421 => "STM32F446",
        0x422 => "STM32F302xB-xC/F303xB-xC/F358",
        0x423 => "STM32F401xB/C",
        0x431 => "STM32F411xC/E",
        0x433 => "STM32F401xD/E",
        0x435 => "STM32L43x/L44x",
        0x440 => "STM32F05x/F030x8",
        0x449 => "STM32F74x/F75x",
        0x450 => "STM32H7xx",
        0x468 => "STM32G43x/G44x",
        0x469 => "STM32G47x/G48x",
        0x482 => "STM32U575/U585",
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
    fn identifies_stm32f407() {
        let target: FakeTarget = vec![(CPUID, 0x410F_C241), (0xE004_2000, 0x1007_6413)];
        let info = identify_with(|a| read(&target, a)).unwrap();
        assert_eq!(info.core, "Cortex-M4");
        assert_eq!(info.device_id, Some(0x413));
        assert_eq!(info.revision_id, Some(0x1007));
        assert_eq!(info.device, Some("STM32F405/F407/F415/F417"));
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
