//! Recognizes a program by the bytes in flash.

use std::collections::BTreeMap;

use versions::{Build, Part};

use crate::{Error, Result, core::Core, memory};

/// What was read already, by the first address.
type Known = BTreeMap<u32, Vec<u8>>;

/// The newest of these builds that is on the chip.
pub(crate) fn find<'a>(core: &mut Core, builds: &'a [Build]) -> Result<Option<&'a Build>> {
    let read = |address, length| memory::read(core, address, length);
    find_with(read, builds)
}

fn find_with(
    mut read: impl FnMut(u32, u32) -> Result<Vec<u8>>,
    builds: &[Build],
) -> Result<Option<&Build>> {
    let mut known = Known::new();
    let mut tried: Vec<&[Part]> = Vec::new();
    let mut worked = false;
    let mut problem: Option<Error> = None;
    for build in builds {
        // Many builds make the same program.
        if build.parts.is_empty() || tried.contains(&build.parts.as_slice()) {
            continue;
        }
        tried.push(&build.parts);
        match matches(&mut read, &mut known, &build.parts) {
            Ok(true) => return Ok(Some(build)),
            Ok(false) => worked = true,
            // It was for a chip with more flash.
            Err(error) => problem = Some(error),
        }
    }
    match problem {
        Some(error) if !worked => Err(error),
        _ => Ok(None),
    }
}

fn matches(
    read: &mut impl FnMut(u32, u32) -> Result<Vec<u8>>,
    known: &mut Known,
    parts: &[Part],
) -> Result<bool> {
    // A short part decides quickly.
    let mut parts: Vec<_> = parts.iter().collect();
    parts.sort_by_key(|part| part.length);
    for part in parts {
        let bytes = known.entry(part.address).or_default();
        let there = bytes.len() as u32;
        if there < part.length {
            bytes.extend(read(part.address + there, part.length - there)?);
        }
        if !part.is(&bytes[..part.length as usize]) {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(program: &str, parts: &[(u32, &[u8])]) -> Build {
        Build {
            time: 0,
            program: program.into(),
            digest: program.into(),
            sources: Default::default(),
            parts: parts
                .iter()
                .map(|(address, bytes)| Part::of(*address, bytes))
                .collect(),
            flash: 0,
            ram: 0,
            regions: Vec::new(),
        }
    }

    #[test]
    fn finds_the_newest_build_with_these_bytes() {
        let flash: Vec<u8> = (0..64).collect();
        let mut asked = 0;
        let mut read = |address: u32, length: u32| {
            asked += length;
            let start = address as usize;
            let bytes = flash.get(start..start + length as usize);
            bytes.map(<[u8]>::to_vec).ok_or(Error("no memory".into()))
        };
        let builds = [
            build("empty", &[]),
            build("larger chip", &[(60, &[0; 20])]),
            build("other", &[(0, &[9; 8])]),
            build("longer", &[(0, &[9; 16])]),
            build("this", &[(0, &flash[..32]), (40, &flash[40..44])]),
            build("older", &[(0, &flash[..32])]),
        ];
        let found = find_with(&mut read, &builds).unwrap().unwrap();
        assert_eq!(found.program, "this");
        assert!(find_with(&mut read, &builds[..4]).unwrap().is_none());
        assert!(find_with(&mut read, &builds[1..2]).is_err());
        // Bytes are read once: 32 + 4, then 16, and what does not exist.
        assert_eq!(asked, 32 + 4 + 20 + 16 + 20 + 20);
    }
}
