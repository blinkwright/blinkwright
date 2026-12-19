//! The parts of a program file that belong in the memory of the chip.

use std::{fs, path::Path};

use object::read::elf::ProgramHeader;

use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub address: u32,
    pub data: Vec<u8>,
}

/// Reads an ELF file for a 32-bit chip.
pub fn parts(elf: &Path) -> Result<Vec<Part>> {
    let bad = |why: String| Error::Target(format!("{}: {why}", elf.display()));
    let file = fs::read(elf).map_err(|e| bad(e.to_string()))?;
    let object = object::File::parse(&*file).map_err(|e| bad(e.to_string()))?;
    let foreign = || bad("not a program for this chip".into());
    let object::File::Elf32(elf) = object else {
        return Err(foreign());
    };
    let endian = elf.endian();
    let mut parts = Vec::new();
    for header in elf.elf_program_headers() {
        if header.p_type(endian) != object::elf::PT_LOAD {
            continue;
        }
        let data = header.data(endian, elf.data()).map_err(|()| foreign())?;
        if !data.is_empty() {
            parts.push(Part {
                // Initial values of variables lie in flash until the start.
                address: header.p_paddr(endian),
                data: data.to_vec(),
            });
        }
    }
    Ok(parts)
}
