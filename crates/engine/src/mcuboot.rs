//! What MCUboot still wants to do at the next restart. It stands at the end of
//! both slots, where writing a program does not reach. After an update that was
//! only on trial, it would put the old program back over the new one.

use std::{ops::Range, path::PathBuf};

use probe::{Probe, image::Part};
use project::export::{Format, Image};

use crate::{Error, Result};

pub(crate) const CANCELLED: &str = "The device had an update on trial or waiting. MCUboot would \
                                    have started another program than the one just written, so \
                                    Blinkwright cancelled that update.\n";
const MAGIC: [u8; 16] = [
    0x77, 0xc2, 0x95, 0xf3, 0x60, 0xd2, 0xef, 0x7f, 0x35, 0x52, 0x50, 0x0f, 0x2c, 0xb6, 0x79, 0x80,
];
/// Of chips that write more than 8 bytes at once. That number stands before it.
const WIDE_MAGIC: [u8; 14] = [
    0x2d, 0xe1, 0x5d, 0x29, 0x41, 0x0b, 0x8d, 0x77, 0x67, 0x9c, 0x11, 0x0f, 0x1f, 0x8a,
];
const SET: u8 = 1;
const ERASED: u8 = 0xFF;
/// Enough for all that is read here.
const END: usize = 256;

/// How many bytes to erase at the end of a slot, so that MCUboot leaves the
/// programs where they are. None if it does so already.
fn wish(end: &[u8], runs: bool) -> Option<usize> {
    let magic = end.last_chunk::<16>()?;
    let unit = match magic {
        magic if *magic == MAGIC => 8,
        [low, high, rest @ ..] if *rest == WIDE_MAGIC => {
            usize::from(u16::from_le_bytes([*low, *high]))
        }
        _ => return None,
    };
    if !matches!(unit, 8 | 16 | 32) {
        return None;
    }
    // From the end: the magic, then one unit for each of these.
    let confirmed = (magic.len() + unit).next_multiple_of(unit);
    let (copied, kind, size) = (confirmed + unit, confirmed + 2 * unit, confirmed + 3 * unit);
    let at = |place: usize| end[end.len() - place];
    let is_settled = at(confirmed) == SET && (at(copied) == SET || at(kind) == ERASED);
    // In the second slot, the magic alone asks for the update.
    (!runs || !is_settled).then_some(size)
}

/// Cancels it after `written` got into the first slot. The core is halted, and
/// has not run since. Returns whether there was something.
pub(crate) fn cancel(
    probe: &mut dyn Probe,
    slots: &[Range<u32>],
    written: &[Part],
) -> Result<bool> {
    let wishes = wishes(slots, written, |at, end| probe.read_memory(at, end))?;
    for (slot, size) in &wishes {
        erase_end(probe, slot, *size)?;
    }
    Ok(!wishes.is_empty())
}

/// The slots whose end has to go, and how much of it.
fn wishes(
    slots: &[Range<u32>],
    written: &[Part],
    mut read: impl FnMut(u32, &mut [u8]) -> probe::Result<()>,
) -> Result<Vec<(Range<u32>, usize)>> {
    let has = |address: u32| {
        let inside = |part: &Part| {
            let offset = address.checked_sub(part.address);
            offset.is_some_and(|offset| (offset as usize) < part.data.len())
        };
        written.iter().any(inside)
    };
    let mut found = Vec::new();
    // Else these are not the slots of this program.
    if !slots.first().is_some_and(|first| has(first.start)) {
        return Ok(found);
    }
    for (index, slot) in slots.iter().enumerate() {
        // Who writes this end wants it as it is.
        if slot.len() < END || has(slot.end - 1) {
            continue;
        }
        let mut end = [0; END];
        read(slot.end - END as u32, &mut end)?;
        if let Some(size) = wish(&end, index == 0) {
            found.push((slot.clone(), size));
        }
    }
    Ok(found)
}

/// Writes the whole slot again. In some chips its end shares a block with the
/// program, which is erased with it.
fn erase_end(probe: &mut dyn Probe, slot: &Range<u32>, size: usize) -> Result<()> {
    let mut data = vec![0; slot.len()];
    probe.read_memory(slot.start, &mut data)?;
    let start = data.len() - size;
    data[start..].fill(ERASED);
    let hex = Image::of(slot.start, data)
        .content(Format::Hex, ERASED)
        .map_err(Error)?;
    let file = File::new(&hex)?;
    Ok(probe.program(&file.0)?)
}

/// The probes write only files.
struct File(PathBuf);

impl File {
    fn new(content: &[u8]) -> Result<Self> {
        let name = format!("blinkwright-slot-{}.hex", std::process::id());
        let file = Self(std::env::temp_dir().join(name));
        std::fs::write(&file.0, content)
            .map_err(|why| Error(format!("{}: {}", file.0.display(), storage::explain(&why))))?;
        Ok(file)
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use probe::image::Part;

    use super::{END, ERASED, MAGIC, SET, WIDE_MAGIC, wish, wishes};

    /// The end of a slot, with these flags in the order of the addresses.
    fn end(unit: usize, [kind, copied, confirmed]: [u8; 3]) -> Vec<u8> {
        let mut end = vec![ERASED; END];
        let magic = match unit {
            8 => MAGIC.to_vec(),
            _ => [&(unit as u16).to_le_bytes()[..], &WIDE_MAGIC].concat(),
        };
        end[END - 16..].copy_from_slice(&magic);
        let confirmed_at = if unit == 32 {
            END - 64
        } else {
            END - 16 - unit
        };
        end[confirmed_at] = confirmed;
        end[confirmed_at - unit] = copied;
        end[confirmed_at - 2 * unit] = kind;
        end
    }

    #[test]
    fn knows_when_programs_would_be_swapped() {
        for (unit, size) in [(8, 48), (16, 80), (32, 160)] {
            // On trial, so the next restart brings the old one back.
            assert_eq!(wish(&end(unit, [2, SET, ERASED]), true), Some(size));
            // A swap that was cut off goes on.
            assert_eq!(wish(&end(unit, [3, ERASED, SET]), true), Some(size));
            // It was kept, or written with the end of a kept one.
            assert_eq!(wish(&end(unit, [2, SET, SET]), true), None);
            assert_eq!(wish(&end(unit, [ERASED, ERASED, SET]), true), None);
            // An update waits in the second slot, only to try it or to keep it.
            assert_eq!(wish(&end(unit, [2, ERASED, ERASED]), false), Some(size));
            assert_eq!(wish(&end(unit, [3, ERASED, SET]), false), Some(size));
        }
        assert_eq!(wish(&[ERASED; END], true), None);
        assert_eq!(wish(&[ERASED; END], false), None);
    }

    #[test]
    fn leaves_alone_what_it_did_not_write() {
        let slots = [0x1000..0x2000, 0x2000..0x3000];
        let part = |address, size| Part {
            address,
            data: vec![0; size],
        };
        let found = |slots: &[Range<u32>], written: &[Part]| {
            let trial = end(8, [2, SET, ERASED]);
            let read = |_, data: &mut [u8]| {
                data.copy_from_slice(&trial);
                Ok(())
            };
            let all = wishes(slots, written, read).unwrap();
            all.into_iter().map(|(slot, _)| slot).collect::<Vec<_>>()
        };
        assert_eq!(found(&slots, &[part(0, 0x100), part(0x1000, 0x80)]), slots);
        // The bootloader alone, or a program of another build.
        assert!(found(&slots, &[part(0, 0x100)]).is_empty());
        // The file brings its own end of the first slot.
        assert_eq!(found(&slots, &[part(0x1000, 0x1000)]), slots[1..]);
        assert!(found(&[], &[part(0x1000, 0x80)]).is_empty());
    }
}
