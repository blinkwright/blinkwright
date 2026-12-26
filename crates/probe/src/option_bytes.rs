//! Changes the option bytes of an STM32F4 through the registers of its flash,
//! as ST's reference manuals RM0090, RM0368 and RM0390 describe it.
//!
//! What a change does is planned and confirmed elsewhere. This only makes sure
//! that no way leads to protection level 2.

use std::{
    thread,
    time::{Duration, Instant},
};

use crate::{
    Error, Result,
    cortex_m::{self, Words},
    image::Part,
};

const KEYS: u32 = 0x4002_3C08;
const STATUS: u32 = 0x4002_3C0C;
/// `FLASH_OPTCR`, and `FLASH_OPTCR1` of chips with a second bank.
pub const CONTROL: u32 = 0x4002_3C14;
const SECOND_BANK: u32 = 0x4002_3C18;

const FIRST_KEY: u32 = 0x0819_2A3B;
const SECOND_KEY: u32 = 0x4C5D_6E7F;
const BUSY: u32 = 1 << 16;
const LOCK: u32 = 1;
const START: u32 = 1 << 1;
const OPEN: u32 = 0xAA;
const FOR_EVER: u32 = 0xCC;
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

const PAUSE: Duration = Duration::from_millis(5);
/// Without protection, the chip erases its flash first. 2 MB need up to 32 s.
const PATIENCE: Duration = Duration::from_secs(60);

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

/// Replaces a word with option bytes, if it still is `from`. The core needs a
/// reset afterwards, also after an error.
pub fn set_word(target: &mut impl Words, address: u32, from: u32, to: u32) -> Result<()> {
    if !is_register(address) {
        return refuse(format!("{address:#010x} has no option bytes"));
    }
    if address == CONTROL && protection(to) == FOR_EVER {
        return refuse("protection level 2 would lock the chip for ever, so it is never set");
    }
    halt(target)?;
    let control = read_word(|address| target.read_word(address), CONTROL)?;
    if protection(control) == FOR_EVER {
        return refuse("protection level 2 is active, so nothing can change any more");
    }
    if (read_word(|address| target.read_word(address), address)? ^ from) & !(LOCK | START) != 0 {
        return refuse(
            "the chip has other option bytes than those that were read before. Nothing was \
             changed. Look at them again",
        );
    }
    let result = unlock(target).and_then(|()| change(target, address, to));
    // Also if something went wrong.
    let word = target.read_word(CONTROL)?;
    result.and(target.write_word(CONTROL, word & !START | LOCK))
}

/// A reset by the watchdog lets the core run again, until the watchdog waits.
fn halt(target: &mut impl Words) -> Result<()> {
    for _ in 0..ATTEMPTS {
        cortex_m::halt(target)?;
        let frozen = target.read_word(FREEZE)?;
        target.write_word(FREEZE, frozen | WATCHDOG)?;
        let waits = target.read_word(FREEZE)? & WATCHDOG != 0;
        if waits && cortex_m::halted(target)?.is_some() {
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

fn unlock(target: &mut impl Words) -> Result<()> {
    wait(target)?;
    target.write_word(KEYS, FIRST_KEY)?;
    target.write_word(KEYS, SECOND_KEY)?;
    if target.read_word(CONTROL)? & LOCK != 0 {
        return refuse(
            "the chip does not allow changes of its option bytes now. Nothing was changed. Reset \
             it and try again",
        );
    }
    Ok(())
}

fn change(target: &mut impl Words, address: u32, value: u32) -> Result<()> {
    let wanted = if address == CONTROL {
        value & !(LOCK | START)
    } else {
        value
    };
    target.write_word(address, wanted)?;
    // Nothing is stored before the start, so a wrong word does no harm yet.
    let control = target.read_word(CONTROL)?;
    if target.read_word(address)? != wanted || protection(control) == FOR_EVER {
        return refuse("the chip did not take the new option bytes. Nothing was changed");
    }
    target.write_word(CONTROL, control | START)?;
    wait(target)
}

fn wait(target: &mut impl Words) -> Result<()> {
    let start = Instant::now();
    loop {
        // While the chip erases itself, it may not answer.
        let status = target.read_word(STATUS);
        if status.as_ref().is_ok_and(|status| status & BUSY == 0) {
            return Ok(());
        }
        if start.elapsed() > PATIENCE {
            status?;
            return refuse(
                "the chip does not finish changing its option bytes. Do not switch it off, and \
                 look at them again",
            );
        }
        thread::sleep(PAUSE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: u32 = 0x0FFF_AAED;
    const DHCSR: u32 = 0xE000_EDF0;
    const HALTED: u32 = 1 << 17;

    /// Stores the options only after the keys and the start.
    struct Chip {
        control: u32,
        stored: u32,
        second: u32,
        freeze: u32,
        keys: Vec<u32>,
        busy: u32,
        /// Bits that do not take a new value.
        stuck: u32,
        starts: usize,
        /// So many times, the watchdog lets the core run again.
        resets: u32,
        is_halted: bool,
        /// What the bus answers while it is off.
        asleep: Option<u32>,
    }

    impl Chip {
        fn new(control: u32) -> Self {
            Self {
                control,
                stored: control,
                second: 0x0FFF_0000,
                freeze: 0,
                keys: Vec::new(),
                busy: 0,
                stuck: 0,
                starts: 0,
                resets: 0,
                is_halted: false,
                asleep: None,
            }
        }
    }

    impl Words for Chip {
        fn read_word(&mut self, address: u32) -> Result<u32> {
            Ok(match address {
                DHCSR => u32::from(self.is_halted) * HALTED,
                FREEZE => self.freeze,
                CONTROL | SECOND_BANK | CLOCKS if self.asleep.is_some() => self.asleep.unwrap(),
                CLOCKS => 0x0300_FF83,
                CONTROL => self.control,
                SECOND_BANK => self.second,
                STATUS if self.busy > 0 => {
                    self.busy -= 1;
                    BUSY
                }
                _ => 0,
            })
        }

        fn write_word(&mut self, address: u32, value: u32) -> Result<()> {
            match address {
                DHCSR => self.is_halted = true,
                KEYS => {
                    self.keys.push(value);
                    if self.keys.ends_with(&[FIRST_KEY, SECOND_KEY]) {
                        self.control &= !LOCK;
                    }
                }
                FREEZE => {
                    self.freeze = value;
                    if self.resets > 0 {
                        self.resets -= 1;
                        self.is_halted = false;
                    }
                }
                SECOND_BANK if self.control & LOCK == 0 => self.second = value,
                CONTROL if self.control & LOCK == 0 => {
                    self.control = value & !self.stuck | self.control & self.stuck;
                    if value & START != 0 {
                        assert!(self.is_halted && self.freeze & WATCHDOG != 0);
                        self.control &= !START;
                        self.stored = self.control;
                        self.busy = 2;
                        self.starts += 1;
                    }
                }
                _ => {}
            }
            Ok(())
        }
    }

    fn with_level(level: u32) -> u32 {
        NEW & !0xFF00 | level << 8
    }

    #[test]
    fn stores_a_word_and_locks_the_register_again() {
        let mut chip = Chip::new(NEW);
        let wanted = with_level(0xBB);
        set_word(&mut chip, CONTROL, NEW, wanted).unwrap();
        assert_eq!(chip.stored & !LOCK, wanted & !LOCK);
        assert_eq!((chip.control, chip.starts), (wanted, 1));
        set_word(&mut chip, SECOND_BANK, 0x0FFF_0000, 0x0FFE_0000).unwrap();
        assert_eq!((chip.second, chip.starts), (0x0FFE_0000, 2));
        assert_eq!(chip.control, wanted);
    }

    #[test]
    fn never_sets_level_2() {
        let mut chip = Chip::new(NEW);
        assert!(set_word(&mut chip, CONTROL, NEW, with_level(0xCC)).is_err());
        let mut locked = Chip::new(with_level(0xCC));
        assert!(set_word(&mut locked, CONTROL, with_level(0xCC), NEW).is_err());
        assert!(set_word(&mut chip, 0x4002_3C10, 0, 0).is_err());
        assert!(chip.keys.is_empty() && locked.keys.is_empty());
    }

    #[test]
    fn starts_nothing_that_the_chip_did_not_take() {
        let mut chip = Chip::new(NEW);
        chip.stuck = 1 << 8;
        assert!(set_word(&mut chip, CONTROL, NEW, with_level(0xBB)).is_err());
        assert_eq!((chip.starts, chip.stored), (0, NEW));
        assert_ne!(chip.control & LOCK, 0);
    }

    /// An STM32F401 that its watchdog reset did so, and all of its options were
    /// replaced with zeros.
    #[test]
    fn writes_nothing_that_was_made_of_a_wrong_word() {
        let mut chip = Chip::new(NEW);
        assert!(set_word(&mut chip, CONTROL, 0, 1 << 5).is_err());
        for wrong in [0, 1, NEW] {
            chip.asleep = Some(wrong);
            assert!(set_word(&mut chip, CONTROL, wrong, wrong | 1 << 5).is_err());
        }
        assert_eq!((chip.starts, chip.stored), (0, NEW));
        assert!(chip.keys.is_empty());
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

    #[test]
    fn halts_a_chip_that_the_watchdog_resets() {
        let mut chip = Chip::new(NEW);
        chip.resets = 3;
        set_word(&mut chip, CONTROL, NEW, NEW & !(1 << 5)).unwrap();
        assert_eq!(chip.starts, 1);
        chip.resets = u32::MAX;
        assert!(set_word(&mut chip, CONTROL, NEW & !(1 << 5), NEW).is_err());
        assert_eq!(chip.starts, 1);
    }
}
