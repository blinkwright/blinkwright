//! Downloads clangd from the LLVM project, for users who do not have it.

use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use sha2::{Digest, Sha256};

const VERSION: &str = "23.1.0";

/// An official package, known in advance so that a changed one is refused.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Download {
    pub url: &'static str,
    pub size: u64,
    sha256: &'static str,
}

/// The package for this computer. There is none for Arm computers with Linux
/// or Windows; their package managers have clangd.
pub fn clangd_download() -> Option<Download> {
    package(std::env::consts::OS, std::env::consts::ARCH)
}

fn package(os: &str, arch: &str) -> Option<Download> {
    Some(match (os, arch) {
        // One package for both kinds of Mac.
        ("macos", _) => Download {
            url: "https://github.com/clangd/clangd/releases/download/23.1.0/clangd-mac-23.1.0.zip",
            size: 100_060_151,
            sha256: "1082e6638223b785ca2daf0939f13afcd0bb95c84ee9a4bbaff4745365159253",
        },
        ("linux", "x86_64") => Download {
            url: "https://github.com/clangd/clangd/releases/download/23.1.0/clangd-linux-23.1.0.zip",
            size: 117_949_007,
            sha256: "e53b1a96196095faedb7642cf64964f7fb9ad4a0c1f00dd2c172a3d9dcbafdfd",
        },
        ("windows", "x86_64") => Download {
            url: "https://github.com/clangd/clangd/releases/download/23.1.0/clangd-windows-23.1.0.zip",
            size: 29_690_805,
            sha256: "23412a240756a162e7b98a282f36aa2a23a88db5ce16a0cbc4fef7253768c810",
        },
        _ => return None,
    })
}

/// Where the downloaded clangd is, if it was downloaded.
pub(crate) fn folder() -> Option<PathBuf> {
    Some(
        settings::folder()?
            .join("tools")
            .join(format!("clangd_{VERSION}")),
    )
}

/// Downloads and unpacks clangd. `progress` gets the number of bytes so far,
/// and stops the download by returning false.
pub fn install_clangd(progress: impl FnMut(u64) -> bool) -> io::Result<PathBuf> {
    let download = clangd_download()
        .ok_or_else(|| io::Error::other("there is no package for this computer"))?;
    let folder = folder().ok_or_else(|| io::Error::other("there is no settings folder"))?;
    let tools = folder.parent().expect("inside the tools folder");
    fs::create_dir_all(tools)?;
    let package = tools.join("clangd.zip.part");
    let result = fetch(&download, &package, progress).and_then(|()| unpack(&package, tools));
    fs::remove_file(&package).ok();
    result?;
    let program = folder
        .join("bin")
        .join(format!("clangd{}", std::env::consts::EXE_SUFFIX));
    if program.is_file() {
        Ok(program)
    } else {
        Err(io::Error::other("the package has no clangd in it"))
    }
}

fn fetch(download: &Download, package: &Path, progress: impl FnMut(u64) -> bool) -> io::Result<()> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .tls_config(encryption())
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .build()
        .into();
    let response = agent.get(download.url).call().map_err(io::Error::other)?;
    let reader = response.into_body().into_reader();
    copy(reader, download, package, progress)
}

#[cfg(any(target_os = "macos", windows))]
fn encryption() -> ureq::tls::TlsConfig {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build()
}

#[cfg(not(any(target_os = "macos", windows)))]
fn encryption() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::default()
}

/// Writes the package and checks that it is the expected one.
fn copy(
    reader: impl Read,
    download: &Download,
    package: &Path,
    mut progress: impl FnMut(u64) -> bool,
) -> io::Result<()> {
    // One byte more shows that the file is too long.
    let mut reader = reader.take(download.size + 1);
    let mut file = fs::File::create(package)?;
    let mut hash = Sha256::new();
    let mut total = 0;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        file.write_all(&buffer[..count])?;
        hash.update(&buffer[..count]);
        total += count as u64;
        if !progress(total) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
    }
    let found: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if found != download.sha256 {
        return Err(io::Error::other(
            "the downloaded file is not the expected one, so it was deleted",
        ));
    }
    Ok(())
}

fn unpack(package: &Path, folder: &Path) -> io::Result<()> {
    let mut archive = zip::ZipArchive::new(fs::File::open(package)?).map_err(io::Error::other)?;
    archive.extract(folder).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: Download = Download {
        url: "",
        size: 5,
        sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
    };

    #[test]
    fn accepts_only_the_expected_file() {
        let path = std::env::temp_dir().join(format!("blinkwright-get-{}", std::process::id()));
        let get = |data: &[u8], go_on: bool| copy(data, &HELLO, &path, |_| go_on);
        assert!(get(b"hello", true).is_ok());
        assert_eq!(fs::read(&path).unwrap(), b"hello");
        assert!(get(b"hellO", true).is_err());
        assert!(get(b"hello and more", true).is_err());
        let stopped = get(b"hello", false).unwrap_err();
        assert_eq!(stopped.kind(), io::ErrorKind::Interrupted);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn has_a_package_for_every_supported_system() {
        for (os, name) in [("macos", "mac"), ("linux", "linux"), ("windows", "windows")] {
            let url = package(os, "x86_64").unwrap().url;
            assert!(url.ends_with(&format!("clangd-{name}-{VERSION}.zip")));
        }
        assert_eq!(package("linux", "aarch64"), None);
    }
    /// Downloads 250 MB: `cargo test -p tools -- --ignored`.
    #[test]
    #[ignore = "needs the internet"]
    fn the_official_packages_contain_clangd() {
        let folder = std::env::temp_dir().join(format!("blinkwright-all-{}", std::process::id()));
        for (os, program) in [
            ("macos", "clangd"),
            ("linux", "clangd"),
            ("windows", "clangd.exe"),
        ] {
            let folder = folder.join(os);
            fs::create_dir_all(&folder).unwrap();
            let zip = folder.join("clangd.zip");
            fetch(&package(os, "x86_64").unwrap(), &zip, |_| true).unwrap();
            unpack(&zip, &folder).unwrap();
            let path = folder.join(format!("clangd_{VERSION}/bin")).join(program);
            assert!(path.is_file(), "{}", path.display());
            if os == std::env::consts::OS {
                let output = std::process::Command::new(path).arg("--version").output();
                let text = String::from_utf8(output.unwrap().stdout).unwrap();
                assert!(text.contains(VERSION), "{text}");
            }
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
