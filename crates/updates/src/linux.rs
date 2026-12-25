//! The package for Debian and Ubuntu, which `apt` installs after the system has
//! asked for the password.

use std::{fs, path::Path};

use crate::{ByHand, Package, Result};

pub(crate) const PACKAGE: &str = "Blinkwright.deb";

/// Only packages of the system put programs there.
pub(crate) fn is_installed(folder: &Path) -> bool {
    folder == Path::new("/usr/bin")
}

pub(crate) fn may_install(_: &Path) -> std::result::Result<(), ByHand> {
    let has_all = ["apt-get", "pkexec"].into_iter().all(tools::is_in_path);
    has_all.then_some(()).ok_or(ByHand::Installer)
}

pub(crate) fn install(file: &Path, package: &Package, _: &Path) -> Result<()> {
    let content = fs::read(file).map_err(|error| error.to_string())?;
    tools::install_system_package(&content, &package.sha256).map_err(|error| error.to_string())
}

/// It would need the package of the old version, and the password once more.
pub(crate) fn go_back(_: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_an_installed_program() {
        assert!(is_installed(Path::new("/usr/bin")));
        assert!(!is_installed(Path::new(
            "/home/me/blinkwright/target/release"
        )));
    }
}
