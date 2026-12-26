//! Writes the program of a test to a real board. Twister starts it for each
//! test, as a program of its own, and then reads the serial port.

use std::path::{Path, PathBuf};

use project::{Project, zephyr::twister::OUTPUT};

use crate::{Error, Result, error, open, session::Session, worker::check_chip};

/// Tells the start of this program apart. Twister puts its own arguments first.
const ARGUMENT: &str = "--blinkwright-write-test";
pub(crate) const PROBLEM: &str = "blinkwright-not-written.txt";

/// The value for Twister's `--flash-command`, which is a line of a CSV file.
pub(crate) fn command(own: &Path, folder: &Path) -> String {
    let quoted = |text: &str| format!("\"{}\"", text.replace('"', "\"\""));
    let parts = [
        &*own.to_string_lossy(),
        ARGUMENT,
        &*folder.to_string_lossy(),
    ];
    parts.map(quoted).join(",")
}

/// The build of the test and the folder of the project, if this program was
/// started to write a test.
fn wanted(arguments: &[String]) -> Option<(PathBuf, PathBuf)> {
    let after = |name: &str| {
        let at = arguments.iter().position(|one| one == name)?;
        arguments.get(at + 1).map(PathBuf::from)
    };
    Some((after("--build-dir")?, after(ARGUMENT)?))
}

/// Returns `None` in a normal start.
pub fn write_test() -> Option<std::result::Result<(), String>> {
    let arguments = std::env::args_os().skip(1);
    let arguments: Vec<_> = arguments
        .map(|one| one.to_string_lossy().into_owned())
        .collect();
    let (build, folder) = wanted(&arguments)?;
    // Whoever stops the tests must not cut off the writing.
    #[cfg(unix)]
    rustix::process::setsid().ok();
    let written = write(&folder, &build).map_err(|why| why.to_string());
    if let Err(why) = &written {
        // Twister only says that flashing failed.
        std::fs::write(folder.join(OUTPUT).join(PROBLEM), why).ok();
    }
    Some(written)
}

/// Why a test did not get to the device. The chip keeps what it has.
pub(crate) fn problem(folder: &Path) -> Option<String> {
    let why = std::fs::read_to_string(folder.join(OUTPUT).join(PROBLEM)).ok()?;
    Some(format!("A test was not written to the device: {why}"))
}

fn write(folder: &Path, build: &Path) -> Result<()> {
    let project = project(folder)?;
    let files = project::images_of_build(build);
    let Some(elf) = project::program_of_build(build) else {
        return error(format!("{} has no program", build.display()));
    };
    let (program, _) = symbols::Program::load(&elf)?;
    let opened = open::open(folder, &project, &files, false, false, &mut || {})?;
    let mut session = Session::new(opened, &project, &program)?;
    check_chip(session.connection.device.as_deref(), &project.target.chip)?;
    session.program(&files, &project::zephyr::slots::slots(build))?;
    session.run(&program)
}

/// With the chip that it is for.
pub(crate) fn project(folder: &Path) -> Result<Project> {
    let project = Project::load(folder).map_err(|why| Error(why.to_string()))?;
    let mut project = project.with_profile();
    project.target.chip = project.chip(folder);
    Ok(project)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_how_twister_starts_it() {
        let line = command(Path::new("/my, \"own\"/blinkwright"), Path::new("/p"));
        let expected = "\"/my, \"\"own\"\"/blinkwright\",\"--blinkwright-write-test\",\"/p\"";
        assert_eq!(line, expected);
        let started = ["--build-dir", "/b", "--board-id", "1", ARGUMENT, "/p"];
        let started = started.map(str::to_owned);
        assert_eq!(wanted(&started), Some(("/b".into(), "/p".into())));
        // `west build --build-dir` or a folder with this name.
        assert_eq!(wanted(&started[..4]), None);
        assert_eq!(wanted(&[]), None);
    }
}
