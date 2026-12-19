//! The parts of a program file that belong in the memory of the chip.

use std::{fs, path::Path};

use object::read::elf::ProgramHeader;

use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub address: u32,
    pub data: Vec<u8>,
}

/// Reads an ELF or Intel HEX file for a 32-bit chip.
pub fn parts(path: &Path) -> Result<Vec<Part>> {
    let is_hex = path
        .extension()
        .is_some_and(|end| end.eq_ignore_ascii_case("hex"));
    if !is_hex {
        return from_elf(path);
    }
    fs::read_to_string(path)
        .map_err(|error| error.to_string())
        .and_then(|text| from_hex(&text))
        .map_err(|why| Error::Target(format!("{}: {why}", path.display())))
}

/// Lines such as `:10010000214601360121470136007EFE09D2190140`.
fn from_hex(text: &str) -> std::result::Result<Vec<Part>, String> {
    let mut parts: Vec<Part> = Vec::new();
    let mut base = 0;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let wrong = || format!("line {} is damaged", index + 1);
        let digits = line.strip_prefix(':').ok_or_else(wrong)?;
        let bytes: Option<Vec<u8>> = (0..digits.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(digits.get(at..at + 2)?, 16).ok())
            .collect();
        let bytes = bytes.ok_or_else(wrong)?;
        let sum = bytes.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte));
        let [count, high, low, kind, data @ .., _] = bytes.as_slice() else {
            return Err(wrong());
        };
        if sum != 0 || data.len() != usize::from(*count) {
            return Err(wrong());
        }
        let number = data
            .iter()
            .fold(0u32, |n, byte| (n << 8) | u32::from(*byte));
        match kind {
            0 => {
                let address = base + u32::from_be_bytes([0, 0, *high, *low]);
                match parts.last_mut() {
                    Some(last) if last.address + last.data.len() as u32 == address => {
                        last.data.extend_from_slice(data);
                    }
                    _ => parts.push(Part {
                        address,
                        data: data.to_vec(),
                    }),
                }
            }
            1 => break,
            2 => base = number << 4,
            4 => base = number << 16,
            // The first instruction, which the program itself also tells.
            3 | 5 => {}
            _ => return Err(wrong()),
        }
    }
    Ok(parts)
}

fn from_elf(elf: &Path) -> Result<Vec<Part>> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_hex_files() {
        let text = ":020000040800F2\n:0400100001020304E2\r\n:020014000506DF\n\
                    :0100200007D8\n:00000001FF\n";
        let parts = from_hex(text).unwrap();
        let part = |address, data: &[u8]| Part {
            address,
            data: data.to_vec(),
        };
        assert_eq!(
            parts,
            [
                part(0x0800_0010, &[1, 2, 3, 4, 5, 6]),
                part(0x0800_0020, &[7])
            ]
        );
        assert!(from_hex(":0400100001020304E3\n").is_err());
        assert!(from_hex("\u{7f}ELF").is_err());
    }
}
