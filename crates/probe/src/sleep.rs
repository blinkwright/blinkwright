//! Some chips switch the bus to the memory off while the core sleeps. The
//! debugger then reads whatever was on the bus last, without any error.
//!
//! The STM32F4 does so, also with the bits for debugging in `DBGMCU_CR`. The
//! bus stays on while a DMA unit has its clock, and no other clock helps. This
//! was seen on an STM32F446, and ST's forum knows it for others.

use crate::{Error, Halt, Probe, Result};

const DHCSR: u32 = 0xE000_EDF0;
const S_SLEEP: u32 = 1 << 18;

/// The register with the clocks of the DMA units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BusClock {
    /// Followed by two others and a word that is always zero.
    register: u32,
    /// One of these is enough.
    units: u32,
    /// The one to switch on.
    unit: u32,
}

/// What such a chip needs, if it is one.
pub fn bus_clock(chip: &str) -> Option<BusClock> {
    let chip = chip.to_ascii_uppercase();
    let is_known = ["STM32F2", "STM32F4"]
        .iter()
        .any(|name| chip.starts_with(name));
    is_known.then_some(BusClock {
        register: 0x4002_3830,
        units: 0b11 << 21,
        unit: 1 << 21,
    })
}

impl BusClock {
    /// Keeps the bus on if the running core sleeps. It must stand still for a
    /// moment to change that. Returns true if a change was necessary.
    pub fn keep(self, probe: &mut dyn Probe) -> Result<bool> {
        if probe.read_u32(DHCSR)? & S_SLEEP == 0 || self.is_on(probe)? {
            return Ok(false);
        }
        probe.halt()?;
        let result = self.switch_on(probe);
        // It can have come to a breakpoint just before, and must stay there.
        if probe.halted()? == Some(Halt::Request) {
            probe.run()?;
        }
        result.map(|()| true)
    }

    /// The core must be halted.
    pub fn switch_on(self, probe: &mut dyn Probe) -> Result<()> {
        let clocks = probe.read_u32(self.register)?;
        if clocks & self.units != 0 {
            return Ok(());
        }
        let clocks = clocks | self.unit;
        probe.write_memory(self.register, &clocks.to_le_bytes())?;
        if probe.read_u32(self.register)? != clocks {
            return Err(Error::Target("cannot keep the bus of the chip on".into()));
        }
        Ok(())
    }

    /// With the bus off, all words are the same, so the last one is not zero.
    fn is_on(self, probe: &mut dyn Probe) -> Result<bool> {
        let mut words = [0; 16];
        probe.read_memory(self.register, &mut words)?;
        let word = |index: usize| u32::from_le_bytes(words[index..index + 4].try_into().unwrap());
        Ok(word(12) == 0 && word(0) & self.units != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_which_chips_need_it() {
        assert!(bus_clock("STM32F446RE").is_some());
        assert!(bus_clock("nRF52832_xxAA").is_none());
    }
}
