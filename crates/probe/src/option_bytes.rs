//! Reads the option bytes of an STM32F4 for certain, and leaves its protected
//! sectors alone. ST's reference manuals RM0090, RM0368 and RM0390 describe them.
//! The program of ST changes them, for all families.

use crate::{Error, Probe, Result, image::Part};

/// `FLASH_OPTCR`, and `FLASH_OPTCR1` of chips with a second bank.
pub const CONTROL: u32 = 0x4002_3C14;
const SECOND_BANK: u32 = 0x4002_3C18;

const LOCK: u32 = 1;
const START: u32 = 1 << 1;
const OPEN: u32 = 0xAA;
const PCROP: u32 = 1 << 31;

const FLASH: u32 = 0x0800_0000;
/// The upper half has the size of the flash in KiB.
pub const SIZE: u32 = 0x1FFF_7A20;
/// Where the sectors of the first bank end, in KiB.
const SECTOR_ENDS: [u32; 12] = [16, 32, 48, 64, 128, 256, 384, 512, 640, 768, 896, 1024];

/// Lets the watchdog wait while the core is halted. It would reset the chip in
/// the middle of a change. Stays until the chip loses its power, because the
/// change may have switched the watchdog on.
const FREEZE: u32 = 0xE004_2008;
const WATCHDOG: u32 = 1 << 12;
/// `RCC_CR`, on the same bus.
const CLOCKS: u32 = 0x4002_3800;
/// How often to try with a chip that sleeps or that the watchdog resets.
const ATTEMPTS: usize = 20;

/// Whether options stand there.
pub fn is_register(address: u32) -> bool {
    address == CONTROL || address == SECOND_BANK
}

/// The sectors of the first bank that cannot be written, from `FLASH_OPTCR`.
fn protected_sectors(control: u32, size: u32) -> impl Iterator<Item = usize> {
    // With PCROP the same bits mean the opposite.
    let bits = if control & PCROP == 0 { !control } else { 0 };
    // The bits of sectors that the chip does not have can be anything.
    let count = SECTOR_ENDS.iter().filter(|end| **end <= size).count();
    (0..count).filter(move |sector| bits >> (16 + sector) & 1 != 0)
}

/// SEGGER's library takes the write protection away without a word when it
/// erases the chip. So Blinkwright looks before, with every probe.
pub fn check_erase(control: u32, size: u32) -> Result<()> {
    match protected_sectors(control, size).next() {
        // A locked chip opens only like this, and the user was asked.
        Some(sector) if protection(control) == OPEN => Err(write_protected(sector)),
        _ => Ok(()),
    }
}

/// Whether a program can be written, or lies in protected sectors. `size` is that
/// of the flash in KiB.
pub fn check_program(control: u32, size: u32, parts: &[Part]) -> Result<()> {
    for sector in protected_sectors(control, size) {
        let start = sector.checked_sub(1).map_or(0, |last| SECTOR_ENDS[last]);
        let bounds = FLASH + start * 1024..FLASH + SECTOR_ENDS[sector] * 1024;
        let is_there = |part: &Part| {
            let end = u64::from(part.address) + part.data.len() as u64;
            part.address < bounds.end && end > u64::from(bounds.start)
        };
        if parts.iter().any(is_there) {
            return Err(write_protected(sector));
        }
    }
    Ok(())
}

fn write_protected(sector: usize) -> Error {
    Error::Target(format!(
        "sector {sector} of the flash is write-protected by the option bytes, so nothing was \
         changed. Take the protection away first: Debug → Read the Option Bytes, or \
         `blinkwright options`"
    ))
}

/// Reads a word that nobody has to doubt. While the core sleeps, the bus is
/// off, and then it answers with zeros or with a word that was read before.
pub fn read_word(mut read: impl FnMut(u32) -> Result<u32>, address: u32) -> Result<u32> {
    for _ in 0..ATTEMPTS {
        let words = [address, CLOCKS, address, CLOCKS].map(&mut read);
        let [Ok(word), Ok(clocks), Ok(again), Ok(clocks_again)] = words else {
            continue;
        };
        // The clocks are never all off, so this word cannot be zero.
        let bus_is_on = clocks != 0 && clocks == clocks_again && clocks != word;
        let is_possible = address != CONTROL || word & (LOCK | START) == LOCK;
        if bus_is_on && word == again && is_possible {
            return Ok(word);
        }
    }
    refuse(
        "the option bytes cannot be read for certain now, because the chip sleeps or is reset \
         again and again. Reset the chip, and try again while it is halted",
    )
}

/// Halts the core for a change by the program of ST. The watchdog waits too, or
/// it would reset the chip in between.
pub fn hold(probe: &mut (impl Probe + ?Sized)) -> Result<()> {
    for _ in 0..ATTEMPTS {
        probe.halt()?;
        let frozen = probe.read_u32(FREEZE)?;
        probe.write_memory(FREEZE, &(frozen | WATCHDOG).to_le_bytes())?;
        let waits = probe.read_u32(FREEZE)? & WATCHDOG != 0;
        if waits && probe.halted()?.is_some() {
            return Ok(());
        }
    }
    refuse("the chip is reset again and again, so its option bytes stay as they are")
}

fn protection(word: u32) -> u32 {
    word >> 8 & 0xFF
}

fn refuse<T>(why: impl Into<String>) -> Result<T> {
    Err(Error::Target(why.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Halt, Register, Watchpoint, WatchpointLimits};

    const NEW: u32 = 0x0FFF_AAED;

    /// An STM32F401 that its watchdog reset answered with old words, and all of
    /// its options were once replaced with zeros.
    #[test]
    fn trusts_no_word_of_a_chip_whose_bus_is_off() {
        let read = |control: u32, clocks: u32| {
            let answer = move |address| Ok(if address == CONTROL { control } else { clocks });
            read_word(answer, CONTROL)
        };
        assert_eq!(read(NEW, 0x0300_FF83), Ok(NEW));
        for old in [0, 1, NEW] {
            assert!(read(old, old).is_err(), "{old:#x}");
        }
    }

    #[test]
    fn protected_sectors_are_left_alone() {
        let part = |address, length| {
            vec![Part {
                address,
                data: vec![0; length],
            }]
        };
        let second = NEW & !(1 << 17);
        assert!(check_erase(NEW, 512).is_ok() && check_erase(second, 512).is_err());
        assert!(check_program(second, 1024, &part(FLASH, 0x4000)).is_ok());
        assert!(check_program(second, 1024, &part(FLASH, 0x4001)).is_err());
        assert!(check_program(second, 1024, &part(FLASH + 0x8000, 4)).is_ok());
        assert!(check_program(second, 1024, &part(0x2000_0000, 4)).is_ok());
        assert!(check_erase(second | PCROP, 512).is_ok());
        let ninth = NEW & !(1 << 24);
        assert!(check_erase(ninth, 512).is_ok() && check_erase(ninth, 1024).is_err());
        let locked = second & !0xFF00;
        assert!(check_erase(locked, 512).is_ok(), "erasing opens it");
    }

    /// A core that its watchdog resets, so many times.
    struct Resetting {
        resets: u32,
        freeze: u32,
        is_halted: bool,
    }

    impl Probe for Resetting {
        fn version(&self) -> String {
            String::new()
        }

        fn target_voltage_mv(&mut self) -> Result<Option<u32>> {
            Ok(None)
        }

        fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
            assert_eq!(address, FREEZE);
            data.copy_from_slice(&self.freeze.to_le_bytes());
            Ok(())
        }

        fn write_memory(&mut self, address: u32, data: &[u8]) -> Result<()> {
            assert_eq!(address, FREEZE);
            self.freeze = u32::from_le_bytes(data.try_into().unwrap());
            if self.resets > 0 {
                self.resets -= 1;
                self.is_halted = false;
            }
            Ok(())
        }

        fn halted(&mut self) -> Result<Option<Halt>> {
            Ok(self.is_halted.then_some(Halt::Request))
        }

        fn halt(&mut self) -> Result<()> {
            self.is_halted = true;
            Ok(())
        }

        fn run(&mut self) -> Result<()> {
            unreachable!()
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
    fn halts_a_chip_that_the_watchdog_resets() {
        let chip = |resets| Resetting {
            resets,
            freeze: 1,
            is_halted: false,
        };
        let mut some = chip(3);
        some.hold().unwrap();
        assert!(some.is_halted);
        assert_eq!(some.freeze, 1 | WATCHDOG, "others keep their bits");
        assert!(chip(u32::MAX).hold().is_err());
    }
}
