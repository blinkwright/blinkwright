//! The images that MCUboot starts: a header, the program, then a list of
//! entries, one of which is the hash.

use std::{fmt, fs, path::Path};

use sha2::{Digest, Sha256, Sha384, Sha512};

use crate::{Error, Result};

const MAGIC: u32 = 0x96f3_b83d;
const HEADER: usize = 32;
const ENTRIES: u16 = 0x6907;
const PROTECTED_ENTRIES: u16 = 0x6908;
/// Encrypted with one of two lengths of the key.
const ENCRYPTED: u32 = 0x4 | 0x8;
/// More than any microcontroller can store.
const LARGEST: u64 = 256 << 20;

/// What tells images apart, also those with the same version.
#[derive(Clone, PartialEq, Eq)]
pub struct Hash(pub Vec<u8>);

impl fmt::Display for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Hash({self})")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u8,
    pub minor: u8,
    pub revision: u16,
    pub build: u32,
}

/// As Zephyr writes it: without the number of the build if it is zero.
impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.revision)?;
        if self.build != 0 {
            write!(f, ".{}", self.build)?;
        }
        Ok(())
    }
}

/// A file for MCUboot that was checked.
#[derive(Clone, Debug)]
pub struct Image {
    bytes: Vec<u8>,
    pub version: Version,
    pub hash: Hash,
}

impl Image {
    pub fn read(path: &Path) -> Result<Self> {
        let failed = |error| Error::File(path.to_owned(), error);
        let size = fs::metadata(path).map_err(failed)?.len();
        if size > LARGEST {
            return Err(Error::NotAnImage("it is far too large".into()));
        }
        Self::parse(fs::read(path).map_err(failed)?)
    }

    pub fn parse(mut bytes: Vec<u8>) -> Result<Self> {
        if number(&bytes, 0) != Some(MAGIC) || bytes.len() < HEADER {
            return Err(Error::NotAnImage(what_else(&bytes).into()));
        }
        let cut = || Error::NotAnImage("it is cut off or damaged".into());
        let (hash, end) = entries(&bytes).ok_or_else(cut)?;
        // A file that fills its slot has marks of the bootloader at its end,
        // such as "confirmed". The device sets them itself.
        bytes.truncate(end);
        let hash = hash.ok_or_else(|| Error::NotAnImage("it has no hash".into()))?;
        Ok(Self {
            version: Version {
                major: bytes[20],
                minor: bytes[21],
                revision: short(&bytes, 22).ok_or_else(cut)?,
                build: number(&bytes, 24).ok_or_else(cut)?,
            },
            bytes,
            hash,
        })
    }

    /// What is sent to the device.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

fn short(bytes: &[u8], at: usize) -> Option<u16> {
    let bytes = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(bytes.try_into().ok()?))
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// What the file is instead.
fn what_else(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x7fELF") {
        "it is an ELF file"
    } else if bytes.starts_with(b":") {
        "it is a HEX file"
    } else if bytes.starts_with(b"UF2\n") {
        "it is a UF2 file"
    } else {
        "it does not begin like an image"
    }
}

/// The hash, and where the image ends. Nothing if the file is damaged.
fn entries(bytes: &[u8]) -> Option<(Option<Hash>, usize)> {
    let header = usize::from(short(bytes, 8)?);
    let protected = usize::from(short(bytes, 10)?);
    let size = usize::try_from(number(bytes, 12)?).ok()?;
    let encrypted = number(bytes, 16)? & ENCRYPTED != 0;
    let mut start = header.checked_add(size)?;
    if protected > 0 {
        if short(bytes, start)? != PROTECTED_ENTRIES {
            return None;
        }
        start = start.checked_add(protected)?;
    }
    if header < HEADER || short(bytes, start)? != ENTRIES {
        return None;
    }
    let end = start.checked_add(usize::from(short(bytes, start + 2)?))?;
    let hashed = bytes.get(..start)?;
    let hash = find_hash(bytes.get(start + 4..end)?)?;
    let Some((kind, hash)) = hash else {
        return Some((None, end));
    };
    // The hash of an encrypted image is that of the readable one.
    let intact = encrypted || compute(kind, hashed)? == hash;
    intact.then_some((Some(Hash(hash)), end))
}

fn find_hash(mut entries: &[u8]) -> Option<Option<(u16, Vec<u8>)>> {
    while !entries.is_empty() {
        let kind = short(entries, 0)?;
        let end = 4 + usize::from(short(entries, 2)?);
        let value = entries.get(4..end)?;
        if matches!(kind, 0x10..=0x12) {
            return Some(Some((kind, value.to_vec())));
        }
        entries = &entries[end..];
    }
    Some(None)
}

fn compute(kind: u16, data: &[u8]) -> Option<Vec<u8>> {
    match kind {
        0x10 => Some(Sha256::digest(data).to_vec()),
        0x11 => Some(Sha384::digest(data).to_vec()),
        0x12 => Some(Sha512::digest(data).to_vec()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::Image;

    fn sample() -> Vec<u8> {
        let mut bytes = vec![0; 32];
        bytes[..4].copy_from_slice(&0x96f3_b83d_u32.to_le_bytes());
        bytes[8] = 32;
        bytes[12] = 5;
        bytes[20..23].copy_from_slice(&[1, 2, 3]);
        bytes.extend(b"hello");
        let hash = Sha256::digest(&bytes);
        bytes.extend([0x07, 0x69, 44, 0, 0x01, 0, 0, 0, 0x10, 0, 32, 0]);
        bytes.extend(hash);
        bytes
    }

    fn reason(bytes: &[u8]) -> String {
        Image::parse(bytes.to_vec()).unwrap_err().to_string()
    }

    #[test]
    fn reads_version_and_hash_and_leaves_the_rest_of_the_slot() {
        let bytes = sample();
        let padded = [&bytes[..], &[0xff; 100]].concat();
        let image = Image::parse(padded).unwrap();
        assert_eq!(image.version.to_string(), "1.2.3");
        assert_eq!(image.hash.0, bytes[bytes.len() - 32..]);
        assert_eq!(image.bytes(), bytes);
    }

    #[test]
    fn says_what_a_wrong_file_is() {
        for (bytes, expected) in [
            (&b"\x7fELF\x01"[..], "ELF"),
            (b":10000000", "HEX"),
            (b"", "does not begin"),
            (&[0; 512], "does not begin"),
        ] {
            let reason = reason(bytes);
            assert!(reason.contains(expected), "{reason}");
            assert!(reason.contains("zephyr.signed.bin"), "{reason}");
        }
    }

    #[test]
    fn finds_every_damage() {
        let good = sample();
        for length in 0..good.len() {
            reason(&good[..length]);
        }
        let mut damaged = good.clone();
        damaged[34] ^= 1;
        assert!(reason(&damaged).contains("damaged"));
        // No length may lead outside of the file.
        for at in 8..16 {
            let mut wrong = good.clone();
            wrong[at] = 0xff;
            Image::parse(wrong).unwrap_err();
        }
    }
}
