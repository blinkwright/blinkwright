//! Work on larger parts of the memory: search, fill, save and compare.

use std::{
    fs,
    io::{Read, Write as _},
    path::Path,
};

use api::{Comparison, Difference, Matches};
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

/// Search only the new windows, including those spanning two reads. The end of
/// the memory also ends the search.
pub(crate) fn find(
    core: &mut Core,
    address: u32,
    length: u32,
    bytes: &[u8],
    first_only: bool,
) -> Result<Matches> {
    search(address, length, bytes, first_only, |at, part| {
        core.read_available(at, part)
    })
}

fn search(
    address: u32,
    length: u32,
    bytes: &[u8],
    first_only: bool,
    mut read: impl FnMut(u32, &mut [u8]) -> Result<(usize, Option<Error>)>,
) -> Result<Matches> {
    if bytes.is_empty() {
        return error("say which bytes to search");
    }
    check(address, length)?;
    let mut matches = Matches::default();
    let mut data = Vec::new();
    let mut start = 0;
    let mut offset = 0;
    while offset < length as usize {
        let before = data.len();
        let at = address + offset as u32;
        let count = PART.min(length as usize - offset);
        data.resize(before + count, 0);
        let (count, end) = read(at, &mut data[before..]).map_err(|why| stopped(at, offset, why))?;
        if let Some(why) = end {
            // Without the byte before it, the chip is gone and not its memory.
            let is_end = count > 0 || (offset > 0 && matches!(read(at - 1, &mut [0]), Ok((1, _))));
            if !is_end {
                return Err(stopped(at, offset, why));
            }
            matches.end = Some(at + count as u32);
            data.truncate(before + count);
        }
        let places = data[start..]
            .windows(bytes.len())
            .enumerate()
            .filter(|(_, window)| *window == bytes)
            .map(|(index, _)| address + (offset - before + start + index) as u32);
        matches.found.extend(places.take(if first_only {
            1
        } else {
            MOST_RESULTS - matches.found.len()
        }));
        if matches.end.is_some() || (first_only && !matches.found.is_empty()) {
            break;
        }
        offset += count;
        start = data.len().saturating_sub(bytes.len() - 1);
        // Keep the overlap. For long patterns move it only once per pattern length.
        if start >= bytes.len() {
            data.drain(..start);
            start = 0;
        }
    }
    Ok(matches)
}

fn stopped(at: u32, offset: usize, why: Error) -> Error {
    if offset == 0 || why.0 == probe::LOCKED {
        return why;
    }
    Error(format!(
        "Search stopped at {at:#010x} after {offset} bytes. Check the probe and its cable, then \
         try again. {why}"
    ))
}

/// Writes the same bytes again and again.
pub(crate) fn fill(core: &mut Core, address: u32, length: u32, bytes: &[u8]) -> Result<()> {
    fill_with(address, length, bytes, |at, part| {
        Ok(core.probe.write_memory(at, part)?)
    })
}

fn fill_with(
    address: u32,
    length: u32,
    bytes: &[u8],
    mut write: impl FnMut(u32, &[u8]) -> Result<()>,
) -> Result<()> {
    check(address, length)?;
    if bytes.is_empty() {
        return error("say which bytes to write");
    }
    let mut block = [0; PART];
    // Most fills repeat one byte or one word. Build that block only once.
    let reuse = PART.is_multiple_of(bytes.len());
    for offset in (0..length).step_by(PART) {
        let count = PART.min((length - offset) as usize);
        let part = &mut block[..count];
        if offset == 0 || !reuse {
            let from = offset as usize % bytes.len();
            let first = count.min(bytes.len() - from);
            part[..first].copy_from_slice(&bytes[from..from + first]);
            let mut used = count.min(bytes.len());
            part[first..used].copy_from_slice(&bytes[..used - first]);
            while used < count {
                let next = used.min(count - used);
                part.copy_within(..next, used);
                used += next;
            }
        }
        let at = address + offset;
        write(at, part).map_err(|why| {
            if offset == 0 || why.0 == probe::LOCKED {
                return why;
            }
            Error(format!(
                "Fill stopped at {at:#010x} after {offset} bytes. \
                 Check the written range before retrying. {why}"
            ))
        })?;
    }
    Ok(())
}

pub(crate) fn save(core: &mut Core, address: u32, length: u32, file: &Path) -> Result<()> {
    check(address, length)?;
    let failure = |why| Error(format!("{}: {}", file.display(), storage::explain(&why)));
    let mut output = storage::Replacement::begin(file).map_err(failure)?;
    let mut block = [0; PART];
    for offset in (0..length).step_by(PART) {
        let count = PART.min((length - offset) as usize);
        let part = &mut block[..count];
        core.read_memory(address + offset, part)?;
        output.file().write_all(part).map_err(failure)?;
    }
    output.commit().map_err(failure)
}

/// Compares the memory from an address with a file.
pub(crate) fn compare_file(core: &mut Core, address: u32, file: &Path) -> Result<Comparison> {
    let failure = |why| Error(format!("{}: {}", file.display(), storage::explain(&why)));
    let mut input = fs::File::open(file).map_err(failure)?;
    let size = input.metadata().map_err(failure)?.len();
    if size > u64::from(MOST) {
        return error("Choose a file of at most 16 MiB to compare with memory.");
    }
    let length = size as u32;
    check(address, length)?;
    let mut wanted = [0; PART];
    let mut found = [0; PART];
    let mut changes = Differences::default();
    for offset in (0..length).step_by(PART) {
        let count = PART.min((length - offset) as usize);
        input.read_exact(&mut wanted[..count]).map_err(failure)?;
        core.read_memory(address + offset, &mut found[..count])?;
        changes.add(address + offset, &wanted[..count], &found[..count]);
    }
    if input.read(&mut wanted[..1]).map_err(failure)? != 0 {
        return error(
            "The file grew during comparison. Wait for it to finish writing and try again.",
        );
    }
    Ok(Comparison {
        compared: length,
        differences: changes.items,
    })
}

/// Compares the flash with the compiled program.
pub(crate) fn compare_program(core: &mut Core, program: &Program) -> Result<Comparison> {
    if program.sections().is_empty() {
        return error("there is no compiled program yet. Build the project first");
    }
    let checksum = checksum(program);
    let mut result = Comparison::default();
    for (address, wanted) in program.sections() {
        let changes = compare_section(core, *address, wanted, checksum).map_err(|why| {
            if is_outside(*address) {
                Error(format!(
                    "the external flash at {address:#010x} cannot be read. Run the program until \
                     it has switched the memory on, then compare again ({why})"
                ))
            } else {
                why
            }
        })?;
        result.compared += wanted.len() as u32;
        let left = MOST_RESULTS - result.differences.len();
        result.differences.extend(changes.into_iter().take(left));
    }
    Ok(result)
}

/// Espressif's tool writes a checksum of the ELF file here when it makes the
/// file for the chip. In the ELF file itself, it is empty.
pub(crate) fn checksum(program: &Program) -> Option<u32> {
    program.symbol("esp_app_desc")?.checked_add(144)
}

pub(crate) fn compare_section(
    core: &mut Core,
    address: u32,
    wanted: &[u8],
    checksum: Option<u32>,
) -> Result<Vec<Difference>> {
    check(address, u32::try_from(wanted.len()).unwrap_or(u32::MAX))?;
    let skip = checksum
        .and_then(|start| start.checked_sub(address))
        .map(|offset| offset as usize)
        .filter(|&offset| offset + 32 <= wanted.len());
    let mut found = [0; PART];
    let mut changes = Differences::default();
    for (index, part) in wanted.chunks(PART).enumerate() {
        let offset = index * PART;
        let at = address + offset as u32;
        let data = &mut found[..part.len()];
        core.read_memory(at, data)?;
        if let Some(start) = skip {
            let from = start.saturating_sub(offset);
            let to = (start + 32).saturating_sub(offset).min(part.len());
            if from < to {
                data[from..to].copy_from_slice(&part[from..to]);
            }
        }
        changes.add(at, part, data);
    }
    Ok(changes.items)
}

#[derive(Default)]
struct Differences {
    items: Vec<Difference>,
    gap: Vec<u8>,
}

impl Differences {
    fn add(&mut self, address: u32, wanted: &[u8], found: &[u8]) {
        for (index, (&expected, &actual)) in wanted.iter().zip(found).enumerate() {
            if expected == actual {
                if self.gap.len() <= GAP {
                    self.gap.push(expected);
                }
                continue;
            }
            if let Some(last) = self.items.last_mut()
                && self.gap.len() <= GAP
            {
                last.length += self.gap.len() as u32 + 1;
                let room = SHOWN - last.wanted.len();
                if room == 0 {
                    self.gap.clear();
                    continue;
                }
                last.wanted
                    .extend(self.gap.iter().copied().chain([expected]).take(room));
                last.found
                    .extend(self.gap.iter().copied().chain([actual]).take(room));
            } else if self.items.len() < MOST_RESULTS {
                self.items.push(Difference {
                    address: address + index as u32,
                    length: 1,
                    wanted: vec![expected],
                    found: vec![actual],
                });
            } else {
                break;
            }
            self.gap.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Differences, MOST_RESULTS, PART, SHOWN, search};

    #[test]
    fn filling_uses_bounded_blocks_and_keeps_the_pattern() {
        for size in [1, 3, 67, PART + 1] {
            let pattern = (0..size).map(|i| i as u8).collect::<Vec<_>>();
            let mut written = 0;
            let length = PART * 3 + 15;
            let base = u32::MAX - (length as u32 - 1);
            super::fill_with(base, length as u32, &pattern, |at, part| {
                assert_eq!(at - base, written as u32);
                assert!(part.len() <= PART);
                for byte in part {
                    assert_eq!(*byte, pattern[written % size]);
                    written += 1;
                }
                Ok(())
            })
            .unwrap();
            assert_eq!(written, length);
        }
        let mut calls = 0;
        let failure = super::fill_with(0, 9000, &[1], |_, _| {
            calls += 1;
            if calls == 2 {
                crate::error("unplugged")
            } else {
                Ok(())
            }
        })
        .unwrap_err();
        assert_eq!(calls, 2);
        assert!(failure.0.contains("after 4096 bytes"));
        assert!(super::fill_with(u32::MAX, 2, &[1], |_, _| panic!()).is_err());
    }

    #[test]
    fn a_full_range_fill_has_a_fixed_transfer_budget() {
        let mut calls = 0;
        let mut largest = 0;
        let start = std::time::Instant::now();
        super::fill_with(0, super::MOST, &[0x55, 0xaa, 0x33], |_, part| {
            calls += 1;
            largest = largest.max(std::hint::black_box(part).len());
            Ok(())
        })
        .unwrap();
        eprintln!(
            "16 MiB fill in {calls} transfers took {:?}",
            start.elapsed()
        );
        assert_eq!((calls, largest), (4096, 4096));
    }

    #[test]
    fn unplugging_the_probe_during_a_search_is_an_error() {
        let failure = search(0x1000, 8192, &[1], false, |at, part| {
            if at == 0x1000 {
                Ok((part.len(), None))
            } else {
                Err(probe::Error::Usb("disconnected".into()).into())
            }
        })
        .unwrap_err();
        assert!(failure.0.contains("0x00002000") && failure.0.contains("disconnected"));
    }

    #[test]
    fn a_chip_that_stops_answering_is_not_the_end_of_its_memory() {
        let mut is_gone = false;
        let failure = search(0x1000, 8192, &[1], false, |at, part| {
            is_gone |= at > 0x1000;
            let why = || probe::Error::Target("no answer".into()).into();
            match is_gone {
                true => Ok((0, Some(why()))),
                false => Ok((part.len(), None)),
            }
        })
        .unwrap_err();
        assert!(failure.0.contains("0x00002000") && failure.0.contains("no answer"));
    }

    #[test]
    fn finds_overlapping_and_long_patterns_across_reads() {
        let mut data = vec![0; PART * 6 + 13];
        data[PART - 2..PART + 3].fill(1);
        data[PART * 3 + 12] = 2;
        for pattern in [
            &[1, 1, 1][..],
            &[0],
            &data[PART - 2..PART * 3 + 13],
            &[2, 0],
            &[3],
        ] {
            let expected = data
                .windows(pattern.len())
                .enumerate()
                .filter(|(_, bytes)| *bytes == pattern)
                .map(|(index, _)| index as u32)
                .take(MOST_RESULTS)
                .collect::<Vec<_>>();
            let all = search(0, data.len() as u32, pattern, false, |at, part| {
                part.copy_from_slice(&data[at as usize..][..part.len()]);
                Ok((part.len(), None))
            })
            .unwrap();
            assert_eq!(all.found, expected);
        }
    }

    #[test]
    fn limits_the_number_and_preview_of_differences() {
        let mut changes = Differences::default();
        changes.add(0, &[1; 100], &[0; 100]);
        for i in 0..1100 {
            changes.add(100 + i * 6, &[0; 6], &[0, 0, 0, 0, 0, 1]);
        }
        assert_eq!(changes.items.len(), MOST_RESULTS);
        assert_eq!(changes.items[0].length, 100);
        assert_eq!(changes.items[0].wanted.len(), SHOWN);
        assert_eq!(changes.items[0].found.len(), SHOWN);
    }

    #[test]
    fn near_differences_are_one() {
        let wanted = [0; 100];
        let mut found = wanted;
        (found[10], found[13], found[40], found[99]) = (1, 2, 3, 4);
        let mut changes = Differences::default();
        changes.add(0x100, &wanted, &found);
        let result = changes.items;
        let places: Vec<_> = result.iter().map(|d| (d.address, d.length)).collect();
        assert_eq!(places, [(0x10A, 4), (0x128, 1), (0x163, 1)]);
        assert_eq!(result[0].found, [1, 0, 0, 2]);
        assert_eq!(result[0].wanted, [0; 4]);
    }
}
