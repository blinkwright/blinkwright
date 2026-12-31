//! `DBGMCU_CR` of an STM32: what the chip does for its debugger.
//!
//! In Stop and Standby, such a chip switches its clocks off, and the debugger
//! loses it. On an STM32F401, the next access failed as soon as the program was
//! in Stop, and only a reset brought the chip back. With the bits of this
//! register the connection stays, so STM32CubeIDE sets them unless its user
//! wants something else (AN4989, table 14), and so does OpenOCD. The addresses
//! and bits are those of ST's headers and reference manuals.
//!
//! The bits have a price, which the user must know:
//!
//! - `SysTick` goes on in Stop, and its interrupt wakes the program (ES0299,
//!   2.2.1). The chip also needs more current.
//! - The memory does not answer. On the STM32F401, RAM, flash and the registers
//!   of peripherals were zero without any error, whatever clocks were on. Only
//!   the registers of the core were right. So [`rest`] must tell whether what
//!   was read is true.
//! - A program that is halted in Stop has left the `WFI` when it goes on.
//!
//! Only power-on clears the register, not a reset.

use crate::{Error, Probe, Result};

const SCR: u32 = 0xE000_ED10;
const SLEEPDEEP: u32 = 1 << 2;
const DHCSR: u32 = 0xE000_EDF0;
const S_HALT: u32 = 1 << 17;
const S_SLEEP: u32 = 1 << 18;
const S_RESET_ST: u32 = 1 << 25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DebugControl {
    pub register: u32,
    /// Those that keep the clocks on in Sleep, Stop and Standby. Not each family
    /// has the first one.
    low_power: u32,
    /// Another register and its bit, without which this one ignores everything.
    /// A reset clears it.
    clock: Option<(u32, u32)>,
}

/// `None` for other chips, and for those whose register is not known here.
pub fn debug_control(chip: &str) -> Option<DebugControl> {
    const ALL: u32 = 0b111;
    const DEEP: u32 = 0b110;
    /// The clocks for debugging in both domains of an STM32H7, as in OpenOCD.
    const DOMAINS: u32 = 0b11 << 21;

    let chip = chip.to_ascii_uppercase();
    let is = |names: &[&str]| names.iter().any(|name| chip.starts_with(name));
    let small = |low_power, clock| (0x4001_5804, low_power, Some(clock));
    let (register, low_power, clock) = match () {
        () if is(&["STM32WL3"]) => return None,
        () if is(&[
            "STM32F1", "STM32F2", "STM32F3", "STM32F4", "STM32F7", "STM32G4", "STM32L1", "STM32L4",
            "STM32WB1", "STM32WB3", "STM32WB5", "STM32WL",
        ]) =>
        {
            (0xE004_2004, ALL, None)
        }
        () if is(&["STM32L5", "STM32U3", "STM32U5", "STM32WBA"]) => (0xE004_4004, DEEP, None),
        () if is(&["STM32H5"]) => (0x4402_4004, DEEP, None),
        () if is(&["STM32C5"]) => (0x4402_4004, ALL, None),
        () if is(&["STM32H7R", "STM32H7S"]) => (0x5C00_1004, ALL, None),
        // Both cores have their own bits, or the domain that runs by itself.
        () if is(&["STM32H745", "STM32H747", "STM32H755", "STM32H757"]) => {
            (0x5C00_1004, DOMAINS | ALL | ALL << 3, None)
        }
        () if is(&["STM32H7A", "STM32H7B"]) => (0x5C00_1004, DOMAINS | ALL | 0b11 << 7, None),
        () if is(&["STM32H7"]) => (0x5C00_1004, DOMAINS | ALL, None),
        () if is(&["STM32F0"]) => small(DEEP, (0x4002_1018, 1 << 22)),
        () if is(&["STM32L0"]) => small(ALL, (0x4002_1034, 1 << 22)),
        () if is(&["STM32C0", "STM32G0"]) => small(DEEP, (0x4002_103C, 1 << 27)),
        () if is(&["STM32U0"]) => small(DEEP, (0x4002_1050, 1)),
        () => return None,
    };
    Some(DebugControl {
        register,
        low_power,
        clock,
    })
}

impl DebugControl {
    /// Keeps the connection in Sleep, Stop and Standby. Returns the bits that
    /// were off before.
    ///
    /// `None` if that must wait for the next halt: the running program could
    /// switch another clock on in the same register at this moment, and lose it.
    pub fn keep_connection(self, probe: &mut dyn Probe, is_halted: bool) -> Result<Option<u32>> {
        if let Some((register, bit)) = self.clock {
            let clocks = probe.read_u32(register)?;
            if clocks & bit == 0 {
                if !is_halted {
                    return Ok(None);
                }
                probe.write_memory(register, &(clocks | bit).to_le_bytes())?;
            }
        }
        let old = probe.read_u32(self.register)?;
        let new = old | self.low_power;
        if new != old {
            probe.write_memory(self.register, &new.to_le_bytes())?;
            if probe.read_u32(self.register)? & self.low_power != self.low_power {
                return Err(Error::Target(format!(
                    "the chip ignores what is written to {:#010x}",
                    self.register
                )));
            }
        }
        Ok(Some(new & !old))
    }
}

/// Where nothing in a chip answers but the registers of its core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rest {
    Stop,
    /// Or somebody holds the button for the reset. The core tells the same.
    Standby,
}

/// `None` if the core runs, is halted, or only sleeps.
pub fn rest(probe: &mut dyn Probe) -> Result<Option<Rest>> {
    let status = probe.read_u32(DHCSR)?;
    if status & S_HALT != 0 {
        return Ok(None);
    }
    if status & S_SLEEP != 0 && probe.read_u32(SCR)? & SLEEPDEEP != 0 {
        return Ok(Some(Rest::Stop));
    }
    // Reading clears this bit, unless the chip still is in its reset.
    let is_held = status & S_RESET_ST != 0 && probe.read_u32(DHCSR)? & S_RESET_ST != 0;
    Ok(is_held.then_some(Rest::Standby))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_register_of_each_family() {
        let register = |chip| debug_control(chip).map(|control| control.register);
        for (chip, expected) in [
            ("STM32F401RE", Some(0xE004_2004)),
            ("STM32WB55RG", Some(0xE004_2004)),
            ("STM32WLE5JC", Some(0xE004_2004)),
            ("STM32WBA52CG", Some(0xE004_4004)),
            ("STM32H563ZI", Some(0x4402_4004)),
            ("STM32H743ZI", Some(0x5C00_1004)),
            ("STM32G071RB", Some(0x4001_5804)),
            // Not known here.
            ("STM32WB05KZ", None),
            ("STM32WL33CC", None),
            ("STM32N657X0", None),
            ("nRF52832_xxAA", None),
        ] {
            assert_eq!(register(chip), expected, "{chip}");
        }
    }

    /// Names that begin alike must not take the bits of each other.
    #[test]
    fn knows_the_bits_of_each_family() {
        let bits = |chip| debug_control(chip).unwrap().low_power;
        assert_eq!(bits("STM32F401RE"), 0b111);
        assert_eq!(bits("STM32H7S3L8"), 0b111);
        assert_eq!(bits("STM32H743ZI"), 0x0060_0007);
        assert_eq!(bits("STM32H745XI"), 0x0060_003F);
        assert_eq!(bits("STM32H7A3ZI"), 0x0060_0187);
        assert_eq!(bits("STM32C5A3ZG"), 0b111);
        // Without a bit for Sleep, as their headers say.
        for chip in ["STM32C031C6", "STM32H563ZI", "STM32U575ZI", "STM32F031K6"] {
            assert_eq!(bits(chip), 0b110, "{chip}");
        }
    }
}
