//! Work on larger parts of the memory: search, fill, save and compare.

use std::{fs, path::Path};

use api::{Comparison, Difference};
use symbols::Program;

use probe::external::is_outside;

use crate::{Error, Result, core::Core, error};

/// Read and written at once.
const PART: usize = 4096;
const MOST: u32 = 16 * 1024 * 1024;
const MOST_RESULTS: usize = 1000;
/// Equal bytes between two differences that are still shown as one.
const GAP: usize = 4;
/// Bytes shown of one difference.
const SHOWN: usize = 64;

pub(crate) fn read(core: &mut Core, address: u32, length: u32) -> Result<Vec<u8>> {
    check(address, length)?;
    let mut data = vec![0; length as usize];
    for (index, part) in data.chunks_mut(PART).enumerate() {
        core.read_memory(address + (index * PART) as u32, part)?;
    }
    Ok(data)
}

fn check(address: u32, length: u32) -> Result<()> {
    if length > MOST {
        return error("too much memory at once");
    }
    // The last address may be used, but not more.
    match address.checked_add(length.saturating_sub(1)) {
        Some(_) => Ok(()),
        None => error("the memory ends before this length"),
    }
}

/// All places where the bytes are.
pub(crate) fn find(core: &mut Core, address: u32, length: u32, bytes: &[u8]) -> Result<Vec<u32>> {
    if bytes.is_empty() {
        return error("say which bytes to search");
    }
    check(address, length)?;
    let mut data = Vec::new();
    while data.len() < length as usize {
        let mut part = vec![0; PART.min(length as usize - data.len())];
        match core.read_memory(address + data.len() as u32, &mut part) {
            Ok(()) => data.extend(part),
            // The memory can end before the length.
            Err(_) if !data.is_empty() && core.refused().is_none() => break,
            Err(error) => return Err(error),
        }
    }
    let found = data.windows(bytes.len()).enumerate();
    let found = found.filter(|(_, window)| *window == bytes);
    let found = found.map(|(index, _)| address + index as u32);
    Ok(found.take(MOST_RESULTS).collect())
}

/// Writes the same bytes again and again.
pub(crate) fn fill(core: &mut Core, address: u32, length: u32, bytes: &[u8]) -> Result<()> {
    check(address, length)?;
    if bytes.is_empty() {
        return error("say which bytes to write");
    }
    let data: Vec<u8> = bytes
        .iter()
        .copied()
        .cycle()
        .take(length as usize)
        .collect();
    for (index, part) in data.chunks(PART).enumerate() {
        let at = address + (index * PART) as u32;
        core.probe.write_memory(at, part)?;
    }
    Ok(())
}

pub(crate) fn save(core: &mut Core, address: u32, length: u32, file: &Path) -> Result<()> {
    let data = read(core, address, length)?;
    fs::write(file, data).map_err(|error| Error(format!("{}: {error}", file.display())))
}

/// Compares the memory from an address with a file.
pub(crate) fn compare_file(core: &mut Core, address: u32, file: &Path) -> Result<Comparison> {
    let wanted = fs::read(file).map_err(|error| Error(format!("{}: {error}", file.display())))?;
    let length = u32::try_from(wanted.len()).unwrap_or(u32::MAX);
    let found = read(core, address, length)?;
    Ok(Comparison {
        compared: length,
        differences: differences(address, &wanted, &found),
    })
}

/// Compares the flash with the compiled program.
pub(crate) fn compare_program(core: &mut Core, program: &Program) -> Result<Comparison> {
    if program.sections().is_empty() {
        return error("there is no compiled program yet. Build the project first");
    }
    // Espressif's tool writes a checksum of the ELF file here when it makes the
    // file for the chip.
    let checksum = program.symbol("esp_app_desc").map(|start| start + 144);
    let mut result = Comparison::default();
    for (address, wanted) in program.sections() {
        let mut found = read(core, *address, wanted.len() as u32).map_err(|error| {
            if is_outside(*address) {
                Error(format!(
                    "the external flash at {address:#010x} cannot be read. Run the program until \
                     it has switched the memory on, then compare again ({error})"
                ))
            } else {
                error
            }
        })?;
        let place = checksum.and_then(|start| start.checked_sub(*address));
        let place = place.map(|start| start as usize..start as usize + 32);
        if let Some((wanted, found)) =
            place.and_then(|place| Some((wanted.get(place.clone())?, found.get_mut(place)?)))
        {
            found.copy_from_slice(wanted);
        }
        result.compared += wanted.len() as u32;
        let new = differences(*address, wanted, &found);
        result.differences.extend(new);
    }
    result.differences.truncate(MOST_RESULTS);
    Ok(result)
}

fn differences(address: u32, wanted: &[u8], found: &[u8]) -> Vec<Difference> {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let pairs = wanted.iter().zip(found).enumerate();
    for (index, _) in pairs.filter(|(_, (wanted, found))| wanted != found) {
        if let Some((_, end)) = ranges.last_mut()
            && index <= *end + GAP
        {
            *end = index + 1;
        } else if ranges.len() < MOST_RESULTS {
            ranges.push((index, index + 1));
        } else {
            break;
        }
    }
    let difference = |(start, end): (usize, usize)| {
        let shown = start..end.min(start + SHOWN);
        Difference {
            address: address + start as u32,
            length: (end - start) as u32,
            wanted: wanted[shown.clone()].to_vec(),
            found: found[shown].to_vec(),
        }
    };
    ranges.into_iter().map(difference).collect()
}

#[cfg(test)]
mod tests {
    use super::differences;

    #[test]
    fn near_differences_are_one() {
        let wanted = [0; 100];
        let mut found = wanted;
        (found[10], found[13], found[40], found[99]) = (1, 2, 3, 4);
        let result = differences(0x100, &wanted, &found);
        let places: Vec<_> = result.iter().map(|d| (d.address, d.length)).collect();
        assert_eq!(places, [(0x10A, 4), (0x128, 1), (0x163, 1)]);
        assert_eq!(result[0].found, [1, 0, 0, 2]);
        assert_eq!(result[0].wanted, [0; 4]);
    }
}
