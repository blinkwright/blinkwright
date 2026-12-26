//! Puts a package together from several files of a vendor, each of a fixed
//! version and with a checksum. Most are source code.

use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use serde::Serialize;

use crate::install::run;

/// Where a package with `.7z` archives has the program that unpacks them. It
/// comes before them.
pub(crate) const SEVEN_ZIP: &str = "zephyr-sdk-1.0.1/7zr.exe";

/// Such a package.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sources {
    /// Its folder among the downloaded tools.
    pub folder: &'static str,
    /// Where the vendor publishes this version.
    pub release: &'static str,
    /// Where the programs are in it, if it has some.
    pub programs: &'static str,
    pub parts: &'static [Part],
}

impl Sources {
    pub fn size(&self) -> u64 {
        self.parts.iter().map(|part| part.size).sum()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Part {
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    /// The folder to take out of an archive, or nothing for all of it.
    #[serde(skip)]
    pub(crate) from: &'static str,
    /// Where it belongs in the package.
    #[serde(skip)]
    pub(crate) to: &'static str,
}

macro_rules! archive {
    ($project:expr, $commit:literal) => {
        concat!("https://codeload.github.com/", $project, "/zip/", $commit)
    };
}

macro_rules! file {
    ($project:expr, $commit:literal, $file:expr) => {
        concat!(
            "https://raw.githubusercontent.com/",
            $project,
            "/",
            $commit,
            "/",
            $file
        )
    };
}

pub(crate) use {archive, file};

impl Part {
    /// Puts the downloaded file where it belongs in the package.
    pub(crate) fn place(&self, file: &Path, package: &Path) -> io::Result<()> {
        let target = package.join(self.to);
        if self.url.ends_with(".tar.gz") || self.url.ends_with(".tar.xz") {
            fs::create_dir_all(&target)?;
            // Only for macOS and Linux, where every system has it.
            return run(Command::new("tar")
                .arg("-xf")
                .arg(file)
                .args(["--strip-components=1", "-C"])
                .arg(&target));
        }
        if self.url.ends_with(".7z") {
            // It cannot leave out the folder in the archive.
            let mut folder = OsString::from("-o");
            folder.push(&target);
            let mut unpack = crate::background(package.join(SEVEN_ZIP));
            unpack.args(["x", "-y", "-bso0", "-bsp0"]).arg(folder);
            return run(unpack.arg(file));
        }
        if !self.url.contains("/zip/") && !self.url.ends_with(".zip") {
            fs::create_dir_all(target.parent().unwrap_or(package))?;
            return fs::copy(file, target).map(drop);
        }
        let mut archive = zip::ZipArchive::new(fs::File::open(file)?).map_err(io::Error::other)?;
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).map_err(io::Error::other)?;
            // Links are left out. So far only documents have some. A name that
            // leads out of the folder has no enclosed name.
            let wanted = entry.is_file() && !entry.is_symlink();
            let Some(name) = entry.enclosed_name().filter(|_| wanted) else {
                continue;
            };
            // GitHub puts everything in one folder with the commit in its name.
            // What is beside it does not belong to the package.
            let inner: PathBuf = name.components().skip(1).collect();
            if inner.as_os_str().is_empty() {
                continue;
            }
            let Ok(inner) = inner.strip_prefix(self.from) else {
                continue;
            };
            let path = target.join(inner);
            fs::create_dir_all(path.parent().unwrap_or(&target))?;
            io::copy(&mut entry, &mut fs::File::create(&path)?)?;
            // Scripts must stay programs.
            #[cfg(unix)]
            if entry.unix_mode().is_some_and(|mode| mode & 0o111 != 0) {
                use std::os::unix::fs::PermissionsExt as _;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;
    use crate::cube::{CUBE_F4, MANIFEST};

    #[test]
    fn takes_only_the_wanted_folder_of_an_archive() {
        use std::io::Write as _;
        let root = env::temp_dir().join(format!("blinkwright-part-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let file = root.join("core.zip");
        let mut archive = zip::ZipWriter::new(fs::File::create(&file).unwrap());
        for name in [
            ".keep",
            "core-1a2f/Include/core_cm4.h",
            "core-1a2f/DSP/Include/big.h",
        ] {
            let options = zip::write::SimpleFileOptions::default();
            archive.start_file(name, options).unwrap();
            archive.write_all(name.as_bytes()).unwrap();
        }
        let script = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        archive
            .start_file("core-1a2f/Include/run.sh", script)
            .unwrap();
        archive
            .start_file(
                "core-1a2f/Include/../../../out.h",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        archive.finish().unwrap();
        let package = root.join("package");
        let core = CUBE_F4.sources.parts[2];
        core.place(&file, &package).unwrap();
        let include = package.join("Drivers/CMSIS/Include");
        assert!(include.join("core_cm4.h").is_file());
        assert_eq!(fs::read_dir(&include).unwrap().count(), 2);
        assert_eq!(
            fs::read_dir(package.join("Drivers/CMSIS")).unwrap().count(),
            1
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |name| {
                fs::metadata(include.join(name))
                    .unwrap()
                    .permissions()
                    .mode()
            };
            assert!(mode("run.sh") & 0o111 != 0 && mode("core_cm4.h") & 0o111 == 0);
        }
        assert!(!root.join("out.h").exists());
        CUBE_F4.sources.parts[4].place(&file, &package).unwrap();
        assert!(package.join(MANIFEST).is_file());
        fs::remove_dir_all(root).unwrap();
    }
}
