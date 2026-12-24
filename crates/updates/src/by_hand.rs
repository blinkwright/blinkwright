//! Systems where Blinkwright does not replace itself yet. The user gets the new
//! version from the website or from the source code.

use std::{
    env, io,
    path::{Path, PathBuf},
};

use crate::{ByHand, Release, Result};

pub fn place() -> std::result::Result<PathBuf, ByHand> {
    Err(why())
}

fn why() -> ByHand {
    match env::current_exe() {
        Ok(program) if is_installed(&program) => ByHand::Installer,
        _ => ByHand::OwnBuild,
    }
}

/// By `xtask/src/package`. The installer for Windows leaves the program that
/// removes it, and packages of Linux have a folder that no build uses.
fn is_installed(program: &Path) -> bool {
    let folder = program.parent();
    folder.is_some_and(|at| at == Path::new("/usr/bin") || at.join("unins000.exe").is_file())
}

pub fn prepare(_: &Release, _: impl FnMut(u64) -> bool) -> Result<()> {
    Err(why().advice().into())
}

pub fn helper() -> bool {
    false
}

pub fn install_ready(_: Option<&Path>) -> bool {
    false
}

pub fn install_here() -> Result<String> {
    Err(why().advice().into())
}

pub fn start_helper(_: Option<&Path>) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

pub fn opened() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_an_installed_program() {
        let folder = env::temp_dir().join(format!("blinkwright-installed-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("blinkwright.exe");
        assert!(!is_installed(&program));
        std::fs::write(folder.join("unins000.exe"), "").unwrap();
        assert!(is_installed(&program));
        assert!(is_installed(Path::new("/usr/bin/blinkwright")));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
