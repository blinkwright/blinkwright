//! Some chips switch the bus to the memory off while the core sleeps. The
//! debugger then reads whatever was on the bus last, without any error.
//!
//! The STM32F4 does so, also with the bits for debugging in `DBGMCU_CR`. The
//! bus stays on while a DMA unit has its clock, and no other clock helps. This
//! was seen on an STM32F446, and ST's forum knows it for others.
//!
//! That is not enough. On an STM32F401 with only the clock of the DMA unit,
//! about 3 of 10000 words were zero, in RAM and in flash, because the core fell
//! asleep or woke up at that moment. With `DBG_SLEEP` too, none of 76800 were.

use crate::{Error, Halt, Probe, Result};

/// The register with the clocks of the DMA units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BusClock {
    /// Followed by two others and a word that is always zero.
    register: u32,
    /// One of these is enough.
    units: u32,
    /// The one to switch on.
    unit: u32,
    /// `DBGMCU_CR`. Its lowest bit keeps the clocks of the core on. A reset
    /// does not clear it.
    debug: u32,
}

const DBG_SLEEP: u32 = 1;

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
        debug: 0xE004_2004,
    })
}

impl BusClock {
    /// Lets the clocks of the core run while it sleeps, or not. Works while
    /// the program runs. Returns true if that was a change.
    pub fn debug_sleep(self, probe: &mut dyn Probe, on: bool) -> Result<bool> {
        let old = probe.read_u32(self.debug)?;
        let new = if on {
            old | DBG_SLEEP
        } else {
            old & !DBG_SLEEP
        };
        if new != old {
            probe.write_memory(self.debug, &new.to_le_bytes())?;
        }
        Ok(new != old)
    }

    /// Keeps the bus on, also if the running core is awake now: it can fall
    /// asleep in the middle of the next read. Returns true if a change was
    /// necessary.
    pub fn keep(self, probe: &mut dyn Probe) -> Result<bool> {
        if self.is_on(probe)? {
            return Ok(false);
        }
        probe.write_memory(self.alias(), &1_u32.to_le_bytes())?;
        if self.is_on(probe)? {
            return Ok(true);
        }
        // The write is lost while the bus is off, so the core must wake up.
        probe.halt()?;
        let result = self.switch_on(probe);
        // It can have come to a breakpoint just before, and must stay there.
        if probe.halted()? == Some(Halt::Request) {
            probe.run()?;
        }
        result.map(|()| true)
    }

    /// The word that changes only the bit of `unit`, in one access. The program
    /// can so change other bits of the register at the same time.
    fn alias(self) -> u32 {
        const PERIPHERALS: u32 = 0x4000_0000;
        const ALIASES: u32 = 0x4200_0000;
        ALIASES + (self.register - PERIPHERALS) * 32 + self.unit.trailing_zeros() * 4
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
    /// Looks twice, because the core can wake up between two words.
    fn is_on(self, probe: &mut dyn Probe) -> Result<bool> {
        for _ in 0..2 {
            let mut words = [0; 16];
            probe.read_memory(self.register, &mut words)?;
            let word =
                |index: usize| u32::from_le_bytes(words[index..index + 4].try_into().unwrap());
            if word(12) != 0 || word(0) & self.units == 0 {
                return Ok(false);
            }
        }
        Ok(true)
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

    #[test]
    fn the_alias_is_the_clock_of_dma1() {
        assert_eq!(bus_clock("STM32F401RE").unwrap().alias(), 0x4247_0654);
    }
}
