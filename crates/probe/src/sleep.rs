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
//!
//! In an STM32F7 even the registers of the core are behind that bus, so nothing
//! works before `DBG_SLEEP` is set. On an STM32F746 whose program slept, only 2
//! or 3 of 100 accesses met it awake. The others repeated the last word. With
//! `DBG_SLEEP`, which is enough there, all of 48000 were right. Its core has no
//! bits with an address of their own.

use std::time::{Duration, Instant};

use crate::{Error, Halt, Probe, Result, cortex_m::Words};

/// What keeps the bus on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BusClock {
    /// `None` if `DBG_SLEEP` is enough.
    dma: Option<DmaClock>,
    /// `DBGMCU_CR`. Its lowest bit keeps the clocks of the core on. A reset
    /// does not clear it.
    debug: u32,
}

/// The register with the clocks of the DMA units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DmaClock {
    /// Followed by two others and a word that is always zero.
    register: u32,
    /// One of these is enough.
    units: u32,
    /// The one to switch on.
    unit: u32,
}

const DBG_SLEEP: u32 = 1;
const CPUID: u32 = 0xE000_ED00;
/// Accesses in a row, which take a few milliseconds. The core is awake for only
/// some of them, but nearly never when a single one comes from the computer.
const AGAIN: usize = 512;
/// Longest time to wait until a sleeping program is awake for a moment.
const AWAKE: Duration = Duration::from_secs(2);

/// What such a chip needs, if it is one.
pub fn bus_clock(chip: &str) -> Option<BusClock> {
    let chip = chip.to_ascii_uppercase();
    let is = |names: &[&str]| names.iter().any(|name| chip.starts_with(name));
    let dma = DmaClock {
        register: 0x4002_3830,
        units: 0b11 << 21,
        unit: 1 << 21,
    };
    let dma = match () {
        () if is(&["STM32F2", "STM32F4"]) => Some(dma),
        () if is(&["STM32F7"]) => None,
        () => return None,
    };
    Some(BusClock {
        dma,
        debug: 0xE004_2004,
    })
}

/// The registers of the core, through any probe.
struct ByProbe<'a>(&'a mut dyn Probe);

impl Words for ByProbe<'_> {
    fn read_word(&mut self, address: u32) -> Result<u32> {
        self.0.read_u32(address)
    }

    fn write_word(&mut self, address: u32, value: u32) -> Result<()> {
        self.0.write_memory(address, &value.to_le_bytes())
    }
}

impl BusClock {
    /// For chips whose core does not answer in its sleep. Must come before
    /// anything else, also before halting.
    pub fn wake(self, target: &mut impl Words) -> Result<()> {
        if self.dma.is_some() {
            return Ok(());
        }
        let start = Instant::now();
        while start.elapsed() < AWAKE {
            match self.control(target)? {
                Some(control) if control & DBG_SLEEP != 0 => return Ok(()),
                Some(control) => {
                    target.write_again(self.debug, control | DBG_SLEEP, AGAIN)?;
                }
                None => {}
            }
        }
        Err(Error::Target(
            "the program sleeps too much, so the chip does not answer. Connect under reset".into(),
        ))
    }

    /// The register, or `None` if the bus may have been off. It then repeats
    /// the last word, so only another one is certainly new.
    fn control(self, target: &mut impl Words) -> Result<Option<u32>> {
        // Also many, because after a single one that met the core asleep, the
        // last word is often still this register.
        let last = target.read_again(CPUID, AGAIN)?.pop();
        let words = target.read_again(self.debug, AGAIN)?;
        Ok(words.into_iter().find(|word| Some(*word) != last))
    }

    /// Lets the clocks of the core run while it sleeps, or not. Works while
    /// the program runs. Returns true if that was a change.
    pub fn debug_sleep(self, probe: &mut dyn Probe, on: bool) -> Result<bool> {
        if self.dma.is_none() && on {
            // The driver has done it before, so nobody knows the old value.
            return self.wake(&mut ByProbe(probe)).map(|()| true);
        }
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
        let Some(dma) = self.dma else {
            return Ok(false);
        };
        if dma.is_on(probe)? {
            return Ok(false);
        }
        probe.write_memory(dma.alias(), &1_u32.to_le_bytes())?;
        if dma.is_on(probe)? {
            return Ok(true);
        }
        // The write is lost while the bus is off, so the core must wake up.
        probe.halt()?;
        let result = dma.switch_on(probe);
        // It can have come to a breakpoint just before, and must stay there.
        if probe.halted()? == Some(Halt::Request) {
            probe.run()?;
        }
        result.map(|()| true)
    }

    /// The core must be halted.
    pub fn switch_on(self, probe: &mut dyn Probe) -> Result<()> {
        self.dma.map_or(Ok(()), |dma| dma.switch_on(probe))
    }
}

impl DmaClock {
    /// The word that changes only the bit of `unit`, in one access. The program
    /// can so change other bits of the register at the same time.
    fn alias(self) -> u32 {
        const PERIPHERALS: u32 = 0x4000_0000;
        const ALIASES: u32 = 0x4200_0000;
        ALIASES + (self.register - PERIPHERALS) * 32 + self.unit.trailing_zeros() * 4
    }

    /// The core must be halted.
    fn switch_on(self, probe: &mut dyn Probe) -> Result<()> {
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
        assert_eq!(
            bus_clock("STM32F401RE").unwrap().dma.unwrap().alias(),
            0x4247_0654
        );
    }

    /// Answers only one of nine accesses, and repeats the last word otherwise.
    struct Sleeper {
        control: u32,
        last: u32,
        count: u32,
        wakes: bool,
    }

    impl Sleeper {
        fn is_awake(&mut self) -> bool {
            self.count += 1;
            self.wakes && (self.count.is_multiple_of(9) || self.control & DBG_SLEEP != 0)
        }
    }

    impl Words for Sleeper {
        fn read_word(&mut self, address: u32) -> Result<u32> {
            if self.is_awake() {
                self.last = match address {
                    CPUID => 0x410F_C271,
                    _ => self.control,
                };
            }
            Ok(self.last)
        }

        fn write_word(&mut self, _: u32, value: u32) -> Result<()> {
            self.last = value;
            if self.is_awake() {
                self.control = value;
            }
            Ok(())
        }
    }

    #[test]
    fn wakes_a_core_that_repeats_old_words() {
        let bus = bus_clock("STM32F746NG").unwrap();
        for start in 0..40 {
            let mut chip = Sleeper {
                control: 0x20,
                last: 0xA05F_0001,
                count: start,
                wakes: true,
            };
            bus.wake(&mut chip).unwrap();
            assert_eq!(chip.control, 0x21, "from {start}");
        }
        let mut chip = Sleeper {
            control: 0,
            last: 1,
            count: 0,
            wakes: false,
        };
        assert!(bus.wake(&mut chip).is_err());
    }
}
