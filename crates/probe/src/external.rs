//! Flash memories beside an STM32, and ST's loaders that write them. A loader
//! is an ELF file that runs in the RAM of the chip. It knows the memory and the
//! pins of one board, and tells in `StorageInfo` where the memory lies.

use std::{fs, ops::Range, path::Path, path::PathBuf};

use object::{Object as _, ObjectSection as _, ObjectSymbol as _};
use serde::{Deserialize, Serialize};

use crate::{Error, Result, image::Part};

/// Where Arm's architecture puts memories outside of the chip.
const OUTSIDE: Range<u32> = 0x6000_0000..0xE000_0000;
/// The name, five numbers, and at least one kind of sector.
const INFO_SIZE: u64 = 128;
const NAME_SIZE: usize = 100;
/// More kinds of sectors do not fit into ST's structure.
const MOST_SECTORS: u64 = 10;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loader {
    pub file: PathBuf,
    /// The name of the file, such as `MX25L512G_STM32F723E-DISCO`.
    pub name: String,
    pub address: u32,
    pub size: u32,
    /// The largest piece that is erased together.
    pub sector: u32,
    /// False for RAM, which forgets the program without power.
    pub is_flash: bool,
}

/// Whether an address of an Arm chip belongs to a memory outside of it.
pub fn is_outside(address: u32) -> bool {
    OUTSIDE.contains(&address)
}

impl Loader {
    pub fn read(file: &Path) -> Result<Self> {
        let bad = |why: &str| Error::Target(format!("{}: {why}", file.display()));
        let data = fs::read(file).map_err(|error| bad(&error.to_string()))?;
        let (kind, [address, size, sector]) =
            storage(&data).ok_or_else(|| bad("not a loader for STM32CubeProgrammer"))?;
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        Ok(Self {
            file: file.to_owned(),
            name: name.into_owned(),
            address,
            size,
            sector,
            // NAND, NOR and SPI flash in ST's list of kinds.
            is_flash: matches!(kind, 2 | 3 | 7),
        })
    }

    /// The board or chip in the name, such as `STM32F723E-DISCO`.
    pub fn board(&self) -> Option<&str> {
        self.name.rfind("STM32").map(|start| &self.name[start..])
    }

    /// Loaders for the secure installation of firmware are no choice here.
    pub fn is_ordinary(&self) -> bool {
        self.is_flash && !self.name.to_uppercase().contains("-SFI")
    }

    /// False if the name tells that it is for another family of chips. Such a
    /// loader would drive the wrong pins.
    pub fn fits_family(&self, chip: &str) -> bool {
        match (self.board().and_then(family), family(chip)) {
            (Some(own), Some(other)) => own == other,
            _ => true,
        }
    }

    /// Whether it is made for a board with this chip.
    pub fn is_for(&self, chip: &str) -> bool {
        let line = |name: &str| Some(series(name)?.chars().take(4).collect::<String>());
        let own = self.board().and_then(line);
        own.is_some() && own == line(chip)
    }

    pub fn holds(&self, part: &Part) -> bool {
        let start = u64::from(self.address);
        let first = u64::from(part.address);
        first >= start && first + part.data.len() as u64 <= start + u64::from(self.size)
    }
}

/// `F723E-DISCO` of `STM32F723E-DISCO`. Older boards leave out the F.
fn series(name: &str) -> Option<String> {
    let name = name.to_ascii_uppercase();
    let rest = name.strip_prefix("STM32")?;
    let is_old = rest.starts_with(|first: char| first.is_ascii_digit());
    Some(if is_old {
        format!("F{rest}")
    } else {
        rest.into()
    })
}

/// `F7` or `WL5`.
fn family(name: &str) -> Option<String> {
    let series = series(name)?;
    let digit = series.find(|c: char| c.is_ascii_digit())?;
    Some(series[..=digit].into())
}

/// The kind, and the address, the size and the largest sector.
fn storage(data: &[u8]) -> Option<(u16, [u32; 3])> {
    let object::File::Elf32(elf) = object::File::parse(data).ok()? else {
        return None;
    };
    let symbol = elf.symbols().find(|s| s.name() == Ok("StorageInfo"))?;
    let section = elf.section_by_index(symbol.section_index()?).ok()?;
    let from = symbol.address().checked_sub(section.address())?;
    let all = section.data().ok()?.get(from as usize..)?;
    if (all.len() as u64) < INFO_SIZE {
        return None;
    }
    let number = |at: usize| Some(u32::from_le_bytes(*all.get(at..)?.first_chunk()?));
    let kind = u16::from_le_bytes(*all.get(NAME_SIZE..)?.first_chunk()?);
    // After the page size and the value of empty bytes.
    let sectors = (0..MOST_SECTORS as usize).map_while(|index| {
        let at = NAME_SIZE + 20 + index * 8;
        number(at)
            .zip(number(at + 4))
            .filter(|(count, size)| *count > 0 && *size > 0)
    });
    let sector = sectors.map(|(_, size)| size).max()?;
    let (address, size) = (number(NAME_SIZE + 4)?, number(NAME_SIZE + 8)?);
    (size > 0).then_some((kind, [address, size, sector]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> Loader {
        Loader {
            file: PathBuf::new(),
            name: name.into(),
            address: 0x9000_0000,
            size: 0x100_0000,
            sector: 0x1_0000,
            is_flash: true,
        }
    }

    #[test]
    fn reads_what_a_loader_tells_about_its_memory() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/loader");
        let loader = Loader::read(&folder.join("SIMULATED_STM32F407.stldr")).unwrap();
        let wanted = Loader {
            file: loader.file.clone(),
            ..named("SIMULATED_STM32F407")
        };
        assert_eq!(loader, wanted);
        assert!(Loader::read(&folder.join("loader.c")).is_err());
    }

    #[test]
    fn compares_the_family_of_chips() {
        let loader = named("MX25L512G_STM32F723E-DISCO");
        assert!(loader.is_for("STM32F723IE") && loader.fits_family("STM32F746ZG"));
        assert!(!loader.is_for("STM32F746ZG") && !loader.fits_family("STM32F407VG"));
        let old = named("MT25QL512A_STM32769I-EVAL");
        assert!(old.is_for("STM32F769NI") && !old.fits_family("STM32H743ZI"));
        let own = named("my-board");
        assert!(own.fits_family("STM32F407VG") && !own.is_for("STM32F407VG"));
        assert!(!named("MX25LM51245G_STM32H573I-DK-RevB-SFIx").is_ordinary());
    }

    #[test]
    fn knows_what_fits_into_the_memory() {
        let part = |address, length| Part {
            address,
            data: vec![0; length],
        };
        let loader = named("a");
        assert!(loader.holds(&part(0x90FF_FFFF, 1)));
        assert!(!loader.holds(&part(0x90FF_FFFF, 2)) && !loader.holds(&part(0x8FFF_FFFF, 1)));
        assert!(is_outside(0x9000_0000) && !is_outside(0x0800_0000));
        assert!(!is_outside(0x2000_0000) && !is_outside(0xE000_0000));
    }
}
