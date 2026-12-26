//! Writes the flash of Nordic's nRF51 and nRF52 through any probe. These chips
//! need no vendor software for it: their flash controller is a few registers.

use std::{
    ops::Range,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use crate::{
    Architecture, Error, Probe, Result,
    image::{self, Part},
};

const PAGE_SIZE: u32 = 0x1000_0010;
const PAGE_COUNT: u32 = 0x1000_0014;
/// Settings that the chip reads when it starts, such as the reset pin.
const SETTINGS: Range<u32> = 0x1000_1000..0x1000_1400;

/// Whether the chip locks debuggers out, and the value that keeps it open.
const PROTECTION: u32 = 0x1000_1208;
const OPEN: u32 = 0xFFFF_FF5A;
/// The kind of the chip and its revision, as Nordic's own files read them.
const KIND: u32 = 0x1000_0130;
const REVISION: u32 = 0x1000_0134;

const READY: u32 = 0x4001_E400;
const CONFIG: u32 = 0x4001_E504;
const ERASE_PAGE: u32 = 0x4001_E508;
const ONLY_READ: u32 = 0;
const WRITE: u32 = 1;
const ERASE: u32 = 2;

/// Erasing a page takes 90 ms, writing one 200 ms.
const TIMEOUT: Duration = Duration::from_secs(2);

/// Copies words from RAM to flash, and waits for the flash after each.
/// r0 source, r1 destination, r2 count, r3 address of READY, r5 of the mark.
const LOADER: [u16; 12] = [
    0x6804, // next: ldr r4, [r0]
    0x600C, //       str r4, [r1]
    0x681C, // wait: ldr r4, [r3]
    0x2C00, //       cmp r4, #0
    0xD0FC, //       beq wait
    0x3004, //       adds r0, #4
    0x3104, //       adds r1, #4
    0x3A01, //       subs r2, #1
    0xD1F6, //       bne next
    0x602A, //       str r2, [r5]
    0xE7FE, // end:  b end
    0xBF00, //       nop
];
const RAM: u32 = 0x2000_0000;
/// Becomes zero when the loader is ready.
const MARK: u32 = RAM + 0x20;
const DATA: u32 = RAM + 0x40;

/// Whether [`program`] can write this chip.
pub fn supports(chip: &str) -> bool {
    let chip = chip.to_ascii_uppercase();
    chip.starts_with("NRF51") || chip.starts_with("NRF52")
}

/// Newer nRF52 lock themselves whenever they get power, unless their settings
/// say otherwise. Without this, a chip would have to be erased each time. The
/// program must agree as well, as the start code of Nordic does.
pub fn leave_open(probe: &mut dyn Probe) -> Result<()> {
    if !locks_itself(probe.read_u32(KIND)?, probe.read_u32(REVISION)?)
        || probe.read_u32(PROTECTION)? != u32::MAX
    {
        return Ok(());
    }
    set(probe, CONFIG, WRITE)?;
    let result = set(probe, PROTECTION, OPEN);
    result.and(set(probe, CONFIG, ONLY_READ))
}

/// Older revisions take [`OPEN`] for a lock. The numbers are those of Nordic,
/// `nrf52_configuration_249` in `nrf52_erratas.h`.
fn locks_itself(kind: u32, revision: u32) -> bool {
    let first = match kind {
        0x06 => 7,        // nRF52832
        0x08 => 5,        // nRF52840
        0x0A => 2,        // nRF52810
        0x0D..=0x0F => 1, // nRF52833, nRF52811, nRF52805
        0x10 => 3,        // nRF52820
        _ => return false,
    };
    revision >= first
}

/// Writes and verifies a program. Pages keep their content outside of it, and
/// pages that have the right content already are left alone.
pub fn program(probe: &mut dyn Probe, elf: &Path) -> Result<()> {
    let parts = image::parts(elf)?;
    // No interrupt of the old program may disturb, and no watchdog.
    probe.reset_and_halt()?;
    let result = write(probe, &parts);
    let locked = set(probe, CONFIG, ONLY_READ);
    result.and(locked)?;
    probe.reset_and_halt()
}

fn write(probe: &mut dyn Probe, parts: &[Part]) -> Result<()> {
    let size = probe.read_u32(PAGE_SIZE)?;
    let count = probe.read_u32(PAGE_COUNT)?;
    if !matches!(size, 1024 | 4096) || !(1..=1024).contains(&count) {
        return Err(Error::Target(
            "this is not an nRF51 or nRF52; check the chip in the project settings".into(),
        ));
    }
    let flash = 0..size * count;
    for part in parts {
        let range = part.address..part.address.saturating_add(part.data.len() as u32);
        let inside = |place: &Range<u32>| place.start <= range.start && range.end <= place.end;
        if !inside(&flash) && !inside(&SETTINGS) {
            return Err(Error::Target(format!(
                "the program has data at {:#010x}, but the chip has {} KB of flash",
                part.address,
                flash.end / 1024
            )));
        }
    }
    for start in flash.step_by(size as usize) {
        write_page(probe, start, size, parts)?;
    }
    write_settings(probe, parts)
}

/// Puts the parts that lie in `data` there. False if there are none.
fn overlay(parts: &[Part], start: u32, data: &mut [u8]) -> bool {
    let mut any = false;
    let end = start + data.len() as u32;
    for part in parts {
        let from = part.address.max(start);
        let to = (part.address + part.data.len() as u32).min(end);
        if from < to {
            let source = (from - part.address) as usize..(to - part.address) as usize;
            data[(from - start) as usize..(to - start) as usize]
                .copy_from_slice(&part.data[source]);
            any = true;
        }
    }
    any
}

fn write_page(probe: &mut dyn Probe, start: u32, size: u32, parts: &[Part]) -> Result<()> {
    // Most pages are not part of the program. Do not read them.
    if !overlay(parts, start, &mut vec![0; size as usize]) {
        return Ok(());
    }
    let mut old = vec![0; size as usize];
    probe.read_memory(start, &mut old)?;
    let mut new = old.clone();
    overlay(parts, start, &mut new);
    if new == old {
        return Ok(());
    }
    if old.iter().any(|&byte| byte != 0xFF) {
        set(probe, CONFIG, ERASE)?;
        set(probe, ERASE_PAGE, start)?;
    }
    set(probe, CONFIG, WRITE)?;
    load(probe, start, &new)?;
    probe.read_memory(start, &mut old)?;
    match new.iter().zip(&old).position(|(new, old)| new != old) {
        None => Ok(()),
        Some(at) => Err(Error::Target(format!(
            "the flash at {:#010x} did not take the program",
            start + at as u32
        ))),
    }
}

/// Lets the chip itself write one page.
fn load(probe: &mut dyn Probe, start: u32, data: &[u8]) -> Result<()> {
    let code: Vec<u8> = LOADER.iter().flat_map(|code| code.to_le_bytes()).collect();
    probe.write_memory(RAM, &code)?;
    probe.write_memory(MARK, &1u32.to_le_bytes())?;
    probe.write_memory(DATA, data)?;
    for (name, value) in [
        ("r0", DATA),
        ("r1", start),
        ("r2", data.len() as u32 / 4),
        ("r3", READY),
        ("r5", MARK),
        ("pc", RAM),
        // An empty chip has no valid first state.
        ("xpsr", 1 << 24),
    ] {
        let register = Architecture::Arm.register(name).expect("every core has it");
        probe.write_register(register, value)?;
    }
    probe.run()?;
    let begin = Instant::now();
    let result = loop {
        match probe.read_u32(MARK) {
            Ok(0) => break Ok(()),
            Ok(_) if begin.elapsed() > TIMEOUT => {
                break Err(Error::Target(format!(
                    "writing the flash at {start:#010x} took too long"
                )));
            }
            Ok(_) => thread::sleep(Duration::from_millis(2)),
            Err(error) => break Err(error),
        }
    };
    let halted = probe.halt();
    result.and(halted)
}

/// The settings can only be erased all together. So this only adds to them.
fn write_settings(probe: &mut dyn Probe, parts: &[Part]) -> Result<()> {
    let mut old = vec![0; SETTINGS.len()];
    if !overlay(parts, SETTINGS.start, &mut old) {
        return Ok(());
    }
    probe.read_memory(SETTINGS.start, &mut old)?;
    let mut new = old.clone();
    overlay(parts, SETTINGS.start, &mut new);
    if old.iter().zip(&new).any(|(old, new)| old & new != *new) {
        return Err(Error::Target(
            "the settings of the chip (UICR) have other values already; erase the chip first"
                .into(),
        ));
    }
    set(probe, CONFIG, WRITE)?;
    for (index, (old, new)) in old
        .as_chunks::<4>()
        .0
        .iter()
        .zip(new.as_chunks::<4>().0)
        .enumerate()
    {
        if old != new {
            let value = u32::from_le_bytes(*new);
            set(probe, SETTINGS.start + 4 * index as u32, value)?;
        }
    }
    Ok(())
}

/// Writes a word and waits until the flash controller is ready.
fn set(probe: &mut dyn Probe, address: u32, value: u32) -> Result<()> {
    probe.write_memory(address, &value.to_le_bytes())?;
    let begin = Instant::now();
    while probe.read_u32(READY)? & 1 == 0 {
        if begin.elapsed() > TIMEOUT {
            return Err(Error::Target("the flash controller does not answer".into()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_its_chips() {
        assert!(supports("nRF52840_xxAA") && supports("NRF51822"));
        assert!(!supports("nRF5340_xxAA_APP") && !supports("STM32F407VG") && !supports(""));
    }

    #[test]
    fn keeps_only_those_open_that_lock_themselves() {
        assert!(locks_itself(0x06, 7) && locks_itself(0x08, 5) && locks_itself(0x10, 9));
        assert!(!locks_itself(0x06, 6) && !locks_itself(0x08, 4) && !locks_itself(0x10, 2));
        assert!(!locks_itself(u32::MAX, u32::MAX) && !locks_itself(0, 0));
    }

    #[test]
    fn takes_the_parts_of_a_page() {
        let part = |address, data: &[u8]| Part {
            address,
            data: data.to_vec(),
        };
        let parts = [part(2, &[1, 2, 3, 4]), part(10, &[9])];
        let mut page = [0xFF; 4];
        assert!(overlay(&parts, 4, &mut page));
        assert_eq!(page, [3, 4, 0xFF, 0xFF]);
        assert!(!overlay(&parts, 12, &mut page));
    }
}
