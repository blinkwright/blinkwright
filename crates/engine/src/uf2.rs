//! The drive that a Raspberry Pi Pico in its BOOTSEL mode shows to the computer.
//!
//! `picotool` reaches an RP2040 on Windows only with a driver that Windows does
//! not bring. A program copied to this drive needs none.

use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives},
    System::WindowsProgramming::DRIVE_REMOVABLE,
};

use crate::{Result, error};

const INFORMATION: &str = "INFO_UF2.TXT";
/// `picotool` can just have sent the board to its BOOTSEL mode.
const APPEARS: Duration = Duration::from_secs(4);
const RESTARTS: Duration = Duration::from_secs(15);

/// The drive of the only board that waits for a program.
pub(crate) fn find() -> Result<Option<PathBuf>> {
    let end = Instant::now() + APPEARS;
    loop {
        let found: Vec<_> = removable().filter(|drive| is_waiting(drive)).collect();
        match found.as_slice() {
            [] if Instant::now() < end => thread::sleep(Duration::from_millis(200)),
            [] => return Ok(None),
            [drive] => return Ok(Some(drive.clone())),
            _ => return error("several boards wait in BOOTSEL mode. Disconnect all but one"),
        }
    }
}

/// Asking any other drive could wait long for a computer in the network.
fn removable() -> impl Iterator<Item = PathBuf> {
    // SAFETY: the function takes nothing and only returns a number.
    let present = unsafe { GetLogicalDrives() };
    let letters = ('A'..='Z').enumerate();
    letters
        .filter(move |(bit, _)| present & (1 << bit) != 0)
        .map(|(_, letter)| format!("{letter}:\\"))
        .filter(|root| {
            let wide: Vec<u16> = root.encode_utf16().chain([0]).collect();
            // SAFETY: the text ends with a zero and lives longer than the call.
            unsafe { GetDriveTypeW(wide.as_ptr()) == DRIVE_REMOVABLE }
        })
        .map(PathBuf::from)
}

fn is_waiting(drive: &Path) -> bool {
    fs::read_to_string(drive.join(INFORMATION)).is_ok_and(|text| is_pico(&text))
}

/// Boards of other manufacturers have such a drive too.
fn is_pico(information: &str) -> bool {
    let mut lines = information.lines();
    lines.any(|line| matches!(line.trim(), "Board-ID: RPI-RP2" | "Board-ID: RP2350"))
}

/// Copies the program, which starts the board again.
pub(crate) fn copy(file: &Path, drive: &Path) -> Result<()> {
    let failed = |problem: std::io::Error| {
        crate::Error(format!(
            "{} cannot be written: {problem}. Hold the button BOOTSEL while you connect the \
             board, then upload again",
            drive.display()
        ))
    };
    let content = fs::read(file).map_err(failed)?;
    let mut target = fs::File::create(drive.join("program.uf2")).map_err(failed)?;
    target.write_all(&content).map_err(failed)?;
    // The board leaves with the last block, before Windows has finished. Only
    // whether it leaves tells that it took the program.
    target.sync_all().ok();
    drop(target);
    let end = Instant::now() + RESTARTS;
    while is_waiting(drive) {
        if Instant::now() > end {
            return error(
                "the board did not take the program. Check that the project is for its chip, \
                 RP2040 or RP2350",
            );
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::is_pico;

    #[test]
    fn knows_the_drive_of_a_pico() {
        let text =
            |id: &str| format!("UF2 Bootloader v3.0\r\nModel: a board\r\nBoard-ID: {id}\r\n");
        assert!(is_pico(&text("RPI-RP2")));
        assert!(is_pico(&text("RP2350")));
        assert!(!is_pico(&text("nRF52840-Feather-revE")));
        assert!(!is_pico(""));
    }
}
