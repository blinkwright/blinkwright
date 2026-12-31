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
//!
//! In an STM32C5, "clocks to CPU and buses are disabled automatically in Sleep
//! mode" (RM0522, 49.12). Its manual says that `DBG_SLEEP` prevents that, but on
//! an STM32C5A3 all of 300 blocks were wrong with it. With the clock of LPDMA1,
//! which stays on in sleep (RM0522, 9.4), all of 1200 were right, and without it
//! some programs crashed while they were read.
//!
//! ST names the same remedy, one bus master with its clock on, where `DBG_SLEEP`
//! lets a program run wrong instructions as it wakes up: ES0299, 2.2.3.

use std::time::{Duration, Instant};

use crate::{Error, Halt, Probe, Result, cortex_m::Words, dbgmcu, dbgmcu::debug_control};

/// What keeps the bus on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BusClock {
    /// `None` if `DBG_SLEEP` is enough.
    dma: Option<DmaClock>,
    /// `DBGMCU_CR`. Its lowest bit keeps the clocks of the core on.
    debug: u32,
}

/// The register with the clocks of the DMA units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DmaClock {
    register: u32,
    /// How many bytes behind it a reserved word is, which is always zero.
    zero: usize,
    /// One of these is enough.
    units: u32,
    /// The one to switch on.
    unit: u32,
    /// Whether each bit has an address of its own. A Cortex-M33 has none.
    has_alias: bool,
}

const DBG_SLEEP: u32 = 1;
const CPUID: u32 = 0xE000_ED00;
const DHCSR: u32 = 0xE000_EDF0;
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
        zero: 12,
        units: 0b11 << 21,
        unit: 1 << 21,
        has_alias: true,
    };
    let low_power_dma = DmaClock {
        register: 0x4402_0C88,
        zero: 8,
        units: 0b11,
        unit: 1,
        has_alias: false,
    };
    let dma = match () {
        () if is(&["STM32F2", "STM32F4"]) => Some(dma),
        () if is(&["STM32F7"]) => None,
        () if is(&["STM32C5"]) => Some(low_power_dma),
        () => return None,
    };
    let debug = debug_control(&chip)?.register;
    Some(BusClock { dma, debug })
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

    fn read_again(&mut self, address: u32, count: usize) -> Result<Vec<u32>> {
        self.0.read_again(address, count)
    }
}

/// The word, or `None` if the bus may have been off. It then repeats the last
/// one, so only a word that is not the last of `other` is certainly new.
fn new_word(target: &mut impl Words, address: u32, other: u32) -> Result<Option<u32>> {
    // Also many, because after a single one that met the core asleep, the last
    // word is often still the one before.
    let last = target.read_again(other, AGAIN)?.pop();
    let words = target.read_again(address, AGAIN)?;
    Ok(words.into_iter().find(|word| Some(*word) != last))
}

/// Reads a word of a chip that may sleep and is not known yet, so nothing can be
/// written to keep it awake.
pub(crate) fn read_awake(probe: &mut dyn Probe, address: u32) -> Result<u32> {
    awake_word(&mut ByProbe(probe), address)
}

fn awake_word(target: &mut impl Words, address: u32) -> Result<u32> {
    let other = if address == CPUID { DHCSR } else { CPUID };
    let start = Instant::now();
    while start.elapsed() < AWAKE {
        if let Some(word) = new_word(target, address, other)? {
            return Ok(word);
        }
    }
    Err(asleep())
}

fn asleep() -> Error {
    Error::Target(
        "the program sleeps too much, so the chip does not answer. Connect under reset".into(),
    )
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
            match new_word(target, self.debug, CPUID)? {
                Some(control) if control & DBG_SLEEP != 0 => return Ok(()),
                Some(control) => {
                    target.write_again(self.debug, control | DBG_SLEEP, AGAIN)?;
                }
                None => {}
            }
        }
        Err(asleep())
    }

    /// The same for the engine, which knows only a probe.
    pub fn wake_through(self, probe: &mut dyn Probe) -> Result<()> {
        self.wake(&mut ByProbe(probe))
    }

    /// The bits of `DBGMCU_CR` that `wake` has set. Nobody could read the
    /// register before.
    pub fn bits_of_wake(self) -> u32 {
        match self.dma {
            Some(_) => 0,
            None => DBG_SLEEP,
        }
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
        if dma.has_alias {
            probe.write_memory(dma.alias(), &1_u32.to_le_bytes())?;
            if dma.is_on(probe)? {
                return Ok(true);
            }
        }
        // In Stop the clock seems to be off too, and a halt would wake the
        // program. Twice, because it can wake up and go to sleep between them.
        for _ in 0..2 {
            if dbgmcu::rest(probe)?.is_some() || dma.is_on(probe)? {
                return Ok(false);
            }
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

    /// With the bus off, all words are the same or zero, so either the reserved
    /// one is not zero, or the unit seems to be off.
    /// Looks twice, because the core can wake up between two words.
    fn is_on(self, probe: &mut dyn Probe) -> Result<bool> {
        for _ in 0..2 {
            let mut words = [0; 16];
            probe.read_memory(self.register, &mut words)?;
            let word =
                |index: usize| u32::from_le_bytes(words[index..index + 4].try_into().unwrap());
            if word(self.zero) != 0 || word(0) & self.units == 0 {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Register, Watchpoint, WatchpointLimits};

    #[test]
    fn knows_which_chips_need_it() {
        assert!(bus_clock("STM32F446RE").is_some());
        assert!(bus_clock("nRF52832_xxAA").is_none());
    }

    /// A running core whose bus is off until it is halted.
    struct Dozer {
        clocks: u32,
        halted: bool,
        halts: u32,
        in_stop: bool,
    }

    impl Dozer {
        fn bus_is_on(&self) -> bool {
            self.halted || self.clocks & 0b11 != 0 && !self.in_stop
        }
    }

    impl Probe for Dozer {
        fn version(&self) -> String {
            String::new()
        }

        fn target_voltage_mv(&mut self) -> Result<Option<u32>> {
            Ok(None)
        }

        fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
            data.fill(0);
            let word = match address {
                0x4402_0C88 if self.bus_is_on() => self.clocks,
                0x4402_0C88 => 0,
                DHCSR => 1 << 18,
                0xE000_ED10 => u32::from(self.in_stop) << 2,
                _ => unreachable!(),
            };
            data[..4].copy_from_slice(&word.to_le_bytes());
            Ok(())
        }

        fn write_memory(&mut self, address: u32, data: &[u8]) -> Result<()> {
            assert_eq!(address, 0x4402_0C88);
            if self.bus_is_on() {
                self.clocks = u32::from_le_bytes(data.try_into().unwrap());
            }
            Ok(())
        }

        fn halted(&mut self) -> Result<Option<Halt>> {
            Ok(self.halted.then_some(Halt::Request))
        }

        fn halt(&mut self) -> Result<()> {
            self.halted = true;
            self.halts += 1;
            Ok(())
        }

        fn run(&mut self) -> Result<()> {
            self.halted = false;
            Ok(())
        }

        fn step(&mut self) -> Result<()> {
            unreachable!()
        }

        fn reset_and_halt(&mut self) -> Result<()> {
            unreachable!()
        }

        fn read_register(&mut self, _: Register) -> Result<u32> {
            unreachable!()
        }

        fn write_register(&mut self, _: Register, _: u32) -> Result<()> {
            unreachable!()
        }

        fn breakpoint_limit(&mut self) -> Result<usize> {
            unreachable!()
        }

        fn set_breakpoint(&mut self, _: u32) -> Result<()> {
            unreachable!()
        }

        fn clear_breakpoint(&mut self, _: u32) -> Result<()> {
            unreachable!()
        }

        fn watchpoint_limits(&mut self) -> Result<WatchpointLimits> {
            unreachable!()
        }

        fn set_watchpoint(&mut self, _: &Watchpoint) -> Result<()> {
            unreachable!()
        }

        fn clear_watchpoint(&mut self, _: &Watchpoint) -> Result<()> {
            unreachable!()
        }

        fn watchpoint_hit(&mut self) -> Result<Option<u32>> {
            unreachable!()
        }

        fn program(&mut self, _: &std::path::Path) -> Result<()> {
            unreachable!()
        }
    }

    #[test]
    fn a_chip_without_addresses_of_bits_is_halted_once() {
        let bus = bus_clock("STM32C5A3ZG").unwrap();
        let mut chip = Dozer {
            clocks: 0xC000_0100,
            halted: false,
            halts: 0,
            in_stop: false,
        };
        assert!(bus.keep(&mut chip).unwrap());
        assert_eq!(
            (chip.clocks, chip.halted, chip.halts),
            (0xC000_0101, false, 1)
        );
        assert!(!bus.keep(&mut chip).unwrap());
        assert_eq!(chip.halts, 1);
    }

    /// The clock seems to be off, but only because nothing answers.
    #[test]
    fn a_program_in_stop_is_not_woken() {
        let bus = bus_clock("STM32C5A3ZG").unwrap();
        let mut chip = Dozer {
            clocks: 0xC000_0101,
            halted: false,
            halts: 0,
            in_stop: true,
        };
        assert!(!bus.keep(&mut chip).unwrap());
        assert_eq!(chip.halts, 0);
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

    #[test]
    fn reads_a_sleeping_core_without_a_change() {
        const DEVICE: u32 = 0xE004_2000;
        for start in 0..40 {
            let mut chip = Sleeper {
                control: 0x1001_6448,
                last: 0xA05F_0001,
                count: start,
                wakes: true,
            };
            assert_eq!(awake_word(&mut chip, CPUID).unwrap(), 0x410F_C271);
            assert_eq!(awake_word(&mut chip, DEVICE).unwrap(), 0x1001_6448);
            assert_eq!(chip.control, 0x1001_6448, "from {start}");
        }
    }
}
