//! User-owned, removable storage. Only the built-in catalog supplies hashes,
//! relative paths and download locations. No archive is opened on startup.
use super::{Download, Tool, install_from, tools_folder, verified_copy};
use serde::Serialize;
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::LazyLock,
};

const DIRECTORY: &str = "blinkwright-archives-v1";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Save,
    Check,
    Install,
}

#[derive(Serialize)]
pub struct Package {
    pub id: &'static str,
    pub tool: Tool,
    pub bytes: u64,
    pub files: Vec<File>,
}

#[derive(Serialize)]
pub struct File {
    pub sha256: &'static str,
    pub bytes: u64,
}

#[derive(Serialize)]
pub struct Catalog {
    pub format: u32,
    pub os: &'static str,
    pub arch: &'static str,
    pub packages: Vec<Package>,
}

fn parts(package: Download) -> impl Iterator<Item = Download> {
    let single = package.parts.is_empty().then_some(package);
    single.into_iter().chain(
        package
            .parts
            .iter()
            .map(|p| Download::file(p.url, p.size, p.sha256)),
    )
}

fn downloads(os: &str, arch: &str) -> impl Iterator<Item = (Tool, Download)> {
    let versions = move |tool| {
        let current = super::package(tool, os, arch);
        let previous = crate::cube::PREVIOUS
            .iter()
            .filter(move |cube| cube.tool == tool)
            .map(|cube| Download::from_sources(cube.sources));
        current
            .into_iter()
            .chain(previous)
            .map(move |package| (tool, package))
    };
    Tool::ALL
        .into_iter()
        .flat_map(versions)
        .filter(|(tool, package)| {
            super::licence(*tool).is_none()
                && parts(*package).all(|file| {
                    file.size > 0
                        && file.sha256.len() == 64
                        && file.sha256.bytes().all(|c| c.is_ascii_hexdigit())
                })
        })
}

pub fn catalog() -> &'static Catalog {
    static CATALOG: LazyLock<Catalog> = LazyLock::new(build_catalog);
    &CATALOG
}

fn build_catalog() -> Catalog {
    let packages = downloads(env::consts::OS, env::consts::ARCH)
        .map(|(tool, package)| {
            let files = parts(package)
                .map(|p| File {
                    sha256: p.sha256,
                    bytes: p.size,
                })
                .collect();
            Package {
                id: package.id(),
                tool,
                bytes: package.size,
                files,
            }
        })
        .collect();
    Catalog {
        format: 1,
        os: env::consts::OS,
        arch: env::consts::ARCH,
        packages,
    }
}

fn directory(parent: &Path, create: bool) -> io::Result<PathBuf> {
    let folder = if parent.ends_with(DIRECTORY) {
        parent.to_owned()
    } else {
        parent.join(DIRECTORY)
    };
    if create
        && let Err(error) = fs::create_dir(&folder)
        && error.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(error);
    }
    if !folder.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Err(io::Error::other(format!(
            "Choose a folder containing a regular {DIRECTORY} directory."
        )));
    }
    Ok(folder)
}

pub(super) fn read(
    folder: &Path,
    file: &Download,
    output: impl Write,
    progress: impl FnMut(u64) -> bool,
) -> io::Result<()> {
    let path = folder.join(file.sha256);
    if !path
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() == file.size)
    {
        return Err(io::Error::other(format!(
            "Missing or incomplete archive {}. Save a verified copy in another folder.",
            path.display()
        )));
    }
    verified_copy(
        fs::File::open(&path)?,
        file.size,
        file.sha256,
        output,
        progress,
    )
    .map_err(|why| match why.kind() {
        io::ErrorKind::Interrupted => why,
        io::ErrorKind::InvalidData => io::Error::new(
            why.kind(),
            format!(
                "{} is damaged or was changed. Delete it and save it again. {why}",
                path.display()
            ),
        ),
        _ => io::Error::new(
            why.kind(),
            format!(
                "Cannot verify {}. {}",
                path.display(),
                storage::explain(&why)
            ),
        ),
    })
}

fn save(folder: &Path, file: &Download, progress: impl FnMut(u64) -> bool) -> io::Result<()> {
    let path = folder.join(file.sha256);
    if path.try_exists()? {
        return read(folder, file, io::sink(), progress);
    }
    let response = super::agent(file.url)
        .get(file.url)
        .call()
        .map_err(io::Error::other)?;
    store(folder, file, response.into_body().into_reader(), progress)
}

fn store(
    folder: &Path,
    file: &Download,
    input: impl io::Read,
    progress: impl FnMut(u64) -> bool,
) -> io::Result<()> {
    let mut temp = storage::temporary(folder)?;
    verified_copy(input, file.size, file.sha256, &mut temp, progress)?;
    if temp.as_file().metadata()?.len() != file.size {
        return Err(io::Error::other(
            "Unexpected archive size. Check the package catalog.",
        ));
    }
    temp.as_file().sync_all()?;
    // Two windows may have downloaded the same part at once.
    match temp.persist_noclobber(folder.join(file.sha256)) {
        Ok(_) => Ok(()),
        Err(why) if why.error.kind() == io::ErrorKind::AlreadyExists => {
            read(folder, file, io::sink(), |_| true)
        }
        Err(why) => Err(why.error),
    }
}

/// Each action names one package. Only Save can reach the network.
pub fn run(
    action: Action,
    id: &str,
    parent: &Path,
    mut progress: impl FnMut(u64) -> bool,
) -> io::Result<PathBuf> {
    let (tool, package) = downloads(env::consts::OS, env::consts::ARCH)
        .find(|(_, package)| package.id() == id)
        .ok_or_else(|| {
            io::Error::other("Choose a supported package ID from the archive list for this system.")
        })?;
    let folder = directory(parent, action == Action::Save)?;
    if action == Action::Install {
        let tools =
            tools_folder().ok_or_else(|| io::Error::other("Choose a writable settings folder."))?;
        return install_from(
            &tools,
            tool,
            &package,
            env::consts::EXE_SUFFIX,
            Some(&folder),
            progress,
        );
    }
    let mut before = 0;
    for file in parts(package) {
        let report = |bytes| progress(before + bytes);
        if action == Action::Save {
            save(&folder, &file, report)?;
        } else {
            read(&folder, &file, io::sink(), report)?;
        }
        before += file.size;
    }
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::{collections::HashSet, io::Cursor};

    const HELLO: Download = Download::file(
        "invalid://never-download",
        5,
        "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
    );

    #[test]
    fn offline_packages_match_the_host_matrix() {
        for os in ["macos", "linux", "windows"] {
            for arch in ["x86_64", "aarch64"] {
                let mut ids = HashSet::new();
                let catalog: Vec<_> = downloads(os, arch).collect();
                for tool in Tool::ALL {
                    let available = catalog.iter().any(|(item, _)| *item == tool);
                    let expected = match tool {
                        Tool::Clangd => os == "macos" || arch == "x86_64",
                        Tool::Compiler
                        | Tool::Llvm
                        | Tool::Cmake
                        | Tool::Ninja
                        | Tool::PicoSdk
                        | Tool::PicoTools => true,
                        Tool::ZephyrCompilers => matches!(
                            (os, arch),
                            ("macos", "aarch64") | ("linux", _) | ("windows", "x86_64")
                        ),
                        _ => tool.is_cube_package(),
                    };
                    assert_eq!(available, expected, "{tool:?} on {os}/{arch}");
                }
                for (_, package) in catalog {
                    assert!(ids.insert(package.id()));
                    assert!(
                        package
                            .id()
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c))
                    );
                    assert_eq!(parts(package).map(|p| p.size).sum::<u64>(), package.size);
                    assert!(parts(package).all(|p| p.url.starts_with("https://")));
                }
            }
        }
    }

    #[test]
    fn old_cube_archives_stay_available_beside_the_default() {
        let current = super::super::download(Tool::CubeF4).unwrap();
        let packages = &catalog().packages;
        let mut versions = packages.iter().filter(|p| p.tool == Tool::CubeF4);
        assert_eq!(versions.next().unwrap().id, current.id());
        let old = versions.find(|p| p.id == "stm32cube-f4-1.28.3").unwrap();
        assert_eq!(old.files.len(), 5);
        assert_ne!(old.bytes, current.size);
    }

    #[test]
    fn only_known_archives_are_offered_without_installing() {
        let root = tempfile::tempdir().unwrap();
        let mut ids = HashSet::new();
        for package in &catalog().packages {
            assert!(ids.insert(package.id));
            assert_eq!(
                package.bytes,
                package.files.iter().map(|one| one.bytes).sum::<u64>()
            );
            assert!(super::super::licence(package.tool).is_none());
        }
        assert!(!ids.is_empty());
        for tool in [
            Tool::Zephyr,
            Tool::EspIdf,
            Tool::StProgrammer,
            Tool::StlinkServer,
        ] {
            assert!(!catalog().packages.iter().any(|p| p.tool == tool));
        }
        assert!(run(Action::Save, "../unknown", root.path(), |_| true).is_err());
        assert!(
            run(
                Action::Check,
                ids.iter().next().unwrap(),
                root.path(),
                |_| true
            )
            .is_err()
        );
        assert_eq!(root.path().read_dir().unwrap().count(), 0);
    }

    #[test]
    fn archives_are_shared_only_after_verification() {
        let root = tempfile::tempdir().unwrap();
        let folder = directory(root.path(), true).unwrap();
        let data = b"hello".as_slice();
        assert!(store(&folder, &HELLO, data, |_| false).is_err());
        assert!(store(&folder, &HELLO, b"wrong".as_slice(), |_| true).is_err());
        assert_eq!(folder.read_dir().unwrap().count(), 0);
        store(&folder, &HELLO, data, |_| true).unwrap();
        save(&folder, &HELLO, |_| true).unwrap();
        store(&folder, &HELLO, data, |_| true).unwrap();
        assert_eq!(directory(&folder, false).unwrap(), folder);
        assert_eq!(folder.read_dir().unwrap().count(), 1);
        let path = folder.join(HELLO.sha256);
        fs::write(&path, "other").unwrap();
        assert!(save(&folder, &HELLO, |_| true).is_err());
        assert!(store(&folder, &HELLO, data, |_| true).is_err());
        assert_eq!(fs::read(path).unwrap(), b"other");
    }

    #[test]
    fn a_moved_archive_installs_offline_and_never_replaces_a_tool() {
        let root = tempfile::tempdir().unwrap();
        let folder = directory(root.path(), true).unwrap();
        let tools = root.path().join("tools");
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("ninja", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"tool").unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        let hash: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let package = Download {
            url: "invalid://no-network.zip",
            folder: "ninja-1",
            sha256: Box::leak(hash.into_boxed_str()),
            size: bytes.len() as u64,
            ..HELLO
        };
        store(&folder, &package, bytes.as_slice(), |_| true).unwrap();
        let moved = root.path().join("new drive");
        fs::rename(folder, &moved).unwrap();
        let install = || install_from(&tools, Tool::Ninja, &package, "", Some(&moved), |_| true);
        let saved = moved.join(package.sha256);
        fs::write(&saved, vec![0; bytes.len()]).unwrap();
        assert!(install().is_err());
        assert!(!tools.join(package.id()).exists());
        assert!(!tools.join("ninja-1.zip.part").exists());
        fs::write(&saved, &bytes).unwrap();
        let installed = install().unwrap();
        assert_eq!(fs::read(&installed).unwrap(), b"tool");
        fs::write(&installed, b"keep").unwrap();
        let why = install().unwrap_err();
        let message = format!("{}: {why}", package.id());
        assert_eq!(message.matches(package.id()).count(), 1, "{message}");
        assert_eq!(fs::read(installed).unwrap(), b"keep");
        assert_eq!(fs::read(saved).unwrap(), bytes);
    }

    #[test]
    fn concurrent_archive_saves_publish_only_one_file() {
        let folder = tempfile::tempdir().unwrap();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope
                    .spawn(|| store(folder.path(), &HELLO, b"hello".as_slice(), |_| true).unwrap());
            }
        });
        assert_eq!(folder.path().read_dir().unwrap().count(), 1);
        read(folder.path(), &HELLO, io::sink(), |_| true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn archive_links_are_rejected() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("file");
        fs::write(&file, "hello").unwrap();
        symlink(file, root.path().join(HELLO.sha256)).unwrap();
        assert!(read(root.path(), &HELLO, io::sink(), |_| true).is_err());
        symlink(root.path(), root.path().join(DIRECTORY)).unwrap();
        assert!(directory(root.path(), true).is_err());
    }
}
