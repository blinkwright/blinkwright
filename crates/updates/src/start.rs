//! How a new version tells the helper that its window is there.

use std::{fs, io, path::PathBuf};

use crate::state;

/// In this file, the helper waits for the new version.
const FILE: &str = "start";
const WAITS: &str = "waits";

fn file() -> Option<PathBuf> {
    Some(state::folder().ok()?.join(FILE))
}

/// Tells the helper about this start, if one waits for it.
pub(crate) fn tell() {
    if let Some(file) = file()
        && fs::read_to_string(&file).is_ok_and(|text| text == WAITS)
    {
        fs::write(file, std::process::id().to_string()).ok();
    }
}

/// The window is there and stays, so this version works.
pub(crate) fn opened() {
    if let Some(file) = file() {
        fs::remove_file(file).ok();
    }
}

pub(crate) fn expect() -> io::Result<()> {
    let file = file().ok_or(io::ErrorKind::NotFound)?;
    fs::write(file, WAITS)
}

/// True after the new version has begun, and before its window has stayed.
pub(crate) fn has_begun() -> bool {
    text().is_some_and(|text| text != WAITS)
}

/// What the new version wrote. `None` as soon as its window is there.
pub(crate) fn text() -> Option<String> {
    fs::read_to_string(file()?).ok()
}

/// True if it had opened in the meantime.
pub(crate) fn stop_waiting() -> bool {
    file().is_none_or(|file| fs::remove_file(file).is_err())
}
