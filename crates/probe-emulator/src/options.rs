//! The option bytes of an STM32F405 or F407, which QEMU does not have. They
//! follow ST's reference manual RM0090, to try changes without a real chip.
//! They are new after each start. What the program itself writes there is lost.

use probe::{Error, Result, image::Part, option_bytes};

const IDCODE: u32 = 0xE004_2000;
/// `FLASH_OPTCR`.
pub const WORD: u32 = 0x4002_3C14;
pub const FLASH: u32 = 0x0800_0000;
pub const FLASH_SIZE: u32 = 1 << 20;
/// How a new chip leaves the factory.
const NEW: u32 = 0x0FFF_AAED;
/// `OPTLOCK` and `OPTSTRT` are no options.
const CONTROL: u32 = 0b11;
#[derive(Clone, Copy, Debug, PartialEq)]
enum Level {
    Open,
    /// The debugger cannot read the flash.
    Protected,
    /// For ever.
    Locked,
}

pub struct Options {
    word: u32,
}

impl Options {
    pub fn new() -> Self {
        Self { word: NEW }
    }

    fn level_of(word: u32) -> Level {
        match word >> 8 & 0xFF {
            0xAA => Level::Open,
            0xCC => Level::Locked,
            _ => Level::Protected,
        }
    }

    /// Puts the words that QEMU does not have into what was read.
    pub fn show(&self, address: u32, data: &mut [u8]) {
        for (place, word) in [(IDCODE, 0x1007_6413), (WORD, self.word)] {
            for (byte, at) in word.to_le_bytes().into_iter().zip(place..) {
                let index = at.checked_sub(address).map(|index| index as usize);
                if let Some(target) = index.and_then(|index| data.get_mut(index)) {
                    *target = byte;
                }
            }
        }
    }

    pub fn allow_read(&self, address: u32, length: usize) -> Result<()> {
        let end = u64::from(address) + length as u64;
        let in_flash = address < FLASH + FLASH_SIZE && end > u64::from(FLASH);
        if in_flash && Self::level_of(self.word) != Level::Open {
            return Err(Error::Target(
                "the read protection of the chip does not allow reading its flash".into(),
            ));
        }
        Ok(())
    }

    pub fn allow_program(&self, parts: &[Part]) -> Result<()> {
        for part in parts.iter().filter(|part| part.address >= FLASH) {
            self.allow_read(part.address, part.data.len())?;
        }
        option_bytes::check_program(self.word, FLASH_SIZE / 1024, parts)
    }

    /// Takes the names that ST's program knows. Returns true if the chip erases
    /// its flash because of this.
    pub fn set_named(&mut self, changes: &[(String, u32)]) -> Result<bool> {
        let mut word = self.word;
        for (name, value) in changes {
            let (bit, width) = place(name)
                .ok_or_else(|| Error::Target(format!("this chip has no option `{name}`")))?;
            let mask = u32::MAX >> (32 - width) << bit;
            word = word & !mask | value << bit & mask;
        }
        self.set(word)
    }

    fn set(&mut self, value: u32) -> Result<bool> {
        let before = Self::level_of(self.word);
        if before == Level::Locked {
            return Err(Error::Target(
                "protection level 2 is active, so nothing can change any more".into(),
            ));
        }
        self.word = value & !CONTROL | NEW & CONTROL;
        Ok(before == Level::Protected && Self::level_of(self.word) == Level::Open)
    }
}

/// The lowest bit of an option, and how many it has. Each sector has a name.
fn place(name: &str) -> Option<(u32, u32)> {
    Some(match name {
        "BOR_LEV" => (2, 2),
        "WDG_SW" => (5, 1),
        "nRST_STOP" => (6, 1),
        "nRST_STDBY" => (7, 1),
        "RDP" => (8, 8),
        _ => {
            let sector: u32 = name.strip_prefix("WRP")?.parse().ok()?;
            (16 + sector, u32::from(sector < 12))
        }
    })
    .filter(|(_, width)| *width > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(options: &Options, protection: u32) -> u32 {
        options.word & !0xFF00 | protection << 8
    }

    #[test]
    fn shows_its_words_inside_of_others() {
        let options = Options::new();
        let mut data = [0; 12];
        options.show(WORD - 4, &mut data);
        assert_eq!(data[..4], [0; 4]);
        assert_eq!(data[4..8], NEW.to_le_bytes());
        assert_eq!(data[8..], [0; 4]);
        let mut half = [0; 2];
        options.show(WORD + 1, &mut half);
        assert_eq!(half, [0xAA, 0xFF]);
    }

    #[test]
    fn protects_the_flash_and_erases_it_on_the_way_back() {
        let mut options = Options::new();
        assert!(options.allow_read(FLASH, 4).is_ok());
        assert!(!options.set(with(&options, 0xBB)).unwrap());
        assert!(options.allow_read(FLASH, 4).is_err());
        assert!(options.allow_read(FLASH - 2, 4).is_err());
        assert!(options.allow_read(0x2000_0000, 4).is_ok());
        assert!(options.set(with(&options, 0xAA)).unwrap());
        assert!(options.allow_read(FLASH, 4).is_ok());
    }

    #[test]
    fn knows_the_names_of_st() {
        let mut options = Options::new();
        let changes = [("BOR_LEV", 1), ("WRP3", 0), ("WDG_SW", 0)];
        let changes = changes.map(|(name, value)| (name.to_owned(), value));
        assert!(!options.set_named(&changes).unwrap());
        assert_eq!(options.word, NEW & !(1 << 3) & !(1 << 19) & !(1 << 5));
        for name in ["WRP12", "nWRP0", "PCROP"] {
            assert!(options.set_named(&[(name.into(), 0)]).is_err(), "{name}");
        }
    }

    #[test]
    fn level_2_is_for_ever() {
        let mut options = Options::new();
        options.set(with(&options, 0xCC)).unwrap();
        assert!(options.set(NEW).is_err());
    }

    #[test]
    fn refuses_programs_in_protected_sectors() {
        let mut options = Options::new();
        let part = |address, length| {
            vec![Part {
                address,
                data: vec![0; length],
            }]
        };
        options.set(NEW & !(1 << 17)).unwrap();
        assert!(options.allow_program(&part(FLASH, 0x4000)).is_ok());
        assert!(options.allow_program(&part(FLASH, 0x4001)).is_err());
        assert!(options.allow_program(&part(FLASH + 0x8000, 4)).is_ok());
        assert!(options.allow_program(&part(0x2000_0000, 4)).is_ok());
    }
}
