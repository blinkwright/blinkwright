//! Downloads official packages of the tools that firmware development needs,
//! for users who do not have them.

use std::{
    env,
    ffi::OsStr,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

use sha2::{Digest, Sha256};
use ureq::tls::{RootCerts, TlsConfig};

use crate::Tool;

/// An official package, known in advance so that a changed one is refused.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Download {
    pub url: &'static str,
    pub size: u64,
    sha256: &'static str,
    /// The folder that it becomes.
    folder: &'static str,
    /// Where the programs are in it.
    programs: &'static str,
}

impl Download {
    /// A single file, which needs no unpacking.
    pub(crate) fn file(url: &'static str, size: u64, sha256: &'static str) -> Self {
        Self {
            url,
            size,
            sha256,
            folder: "",
            programs: "",
        }
    }
}

/// The package for this computer, if there is one.
pub fn download(tool: Tool) -> Option<Download> {
    package(tool, env::consts::OS, env::consts::ARCH)
}

macro_rules! arm {
    ($version:literal, $system:literal, $end:literal) => {
        concat!(
            "https://gitlab.arm.com/api/v4/projects/tooling%2Fgnu-toolchains-for-arm/packages/",
            "generic/gnu-toolchain/",
            $version,
            "/arm-gnu-toolchain-",
            $version,
            "-",
            $system,
            "-arm-none-eabi.",
            $end
        )
    };
}

macro_rules! github {
    ($project:literal, $file:literal) => {
        concat!(
            "https://github.com/",
            $project,
            "/releases/download/",
            $file
        )
    };
}

fn package(tool: Tool, os: &str, arch: &str) -> Option<Download> {
    let (folder, programs, url, size, sha256) = match (tool, os, arch) {
        (Tool::Compiler, "macos", "aarch64") => (
            "arm-gnu-16.2",
            "bin",
            arm!("16.2.rel1", "darwin-arm64", "tar.xz"),
            164_596_288,
            "1660cffd8c92f8d57b3f04149c80604a3b5825c7cefa998f2f346a4d599ed29a",
        ),
        // The last version for Macs with Intel processors.
        (Tool::Compiler, "macos", "x86_64") => (
            "arm-gnu-14.2",
            "bin",
            arm!("14.2.rel1", "darwin-x86_64", "tar.xz"),
            145_118_692,
            "2d9e717dd4f7751d18936ae1365d25916534105ebcb7583039eff1092b824505",
        ),
        (Tool::Compiler, "linux", "x86_64") => (
            "arm-gnu-16.2",
            "bin",
            arm!("16.2.rel1", "x86_64", "tar.xz"),
            173_141_872,
            "1d5335acd8f4174f7bade99840a136b6996e5c6156147d41356939dc4d13c2d2",
        ),
        (Tool::Compiler, "linux", "aarch64") => (
            "arm-gnu-16.2",
            "bin",
            arm!("16.2.rel1", "aarch64", "tar.xz"),
            166_466_064,
            "c31a799867bd47b532e24d3d330ca12f61799343e1140a0ab522f03847cc30e2",
        ),
        // Windows on Arm runs programs for x86.
        (Tool::Compiler, "windows", _) => (
            "arm-gnu-16.2",
            "bin",
            arm!("16.2.rel1", "mingw-w64-x86_64", "zip"),
            322_716_687,
            "0e6e7ee43b38a3a108c4afd37b0418d28688e5b85a79b6b0bde60154717087a1",
        ),
        (Tool::Cmake, "macos", _) => (
            "cmake-4.5.2",
            "CMake.app/Contents/bin",
            github!("Kitware/CMake", "v4.5.2/cmake-4.5.2-macos-universal.tar.gz"),
            92_800_526,
            "55d0cc30ab949dfa074a84cce5b90b45554ed035e032cd6470bc8dae09e86778",
        ),
        (Tool::Cmake, "linux", "x86_64") => (
            "cmake-4.5.2",
            "bin",
            github!("Kitware/CMake", "v4.5.2/cmake-4.5.2-linux-x86_64.tar.gz"),
            66_999_551,
            "0a00a79ae6bf9f829d9b88a9b1a770db7a5d6fc188cc18cdec698916ec9c257a",
        ),
        (Tool::Cmake, "linux", "aarch64") => (
            "cmake-4.5.2",
            "bin",
            github!("Kitware/CMake", "v4.5.2/cmake-4.5.2-linux-aarch64.tar.gz"),
            53_727_815,
            "293b43e1be5c99147cdbe5eac3b217991df9da70657f45f04bf017d809faf553",
        ),
        (Tool::Cmake, "windows", "x86_64") => (
            "cmake-4.5.2",
            "bin",
            github!("Kitware/CMake", "v4.5.2/cmake-4.5.2-windows-x86_64.zip"),
            56_586_402,
            "146cb18047db605762c0ac1297fc52236d6d03ac0b866a40bbd680534d96d01d",
        ),
        (Tool::Cmake, "windows", "aarch64") => (
            "cmake-4.5.2",
            "bin",
            github!("Kitware/CMake", "v4.5.2/cmake-4.5.2-windows-arm64.zip"),
            54_265_917,
            "696fd67ef8458fa2884e2f04062045d042be4cd6eff7340bb1103dda5cdeca81",
        ),
        (Tool::Ninja, "macos", _) => (
            "ninja-1.13.2",
            "",
            github!("ninja-build/ninja", "v1.13.2/ninja-mac.zip"),
            314_051,
            "c99048673aa765960a99cf10c6ddb9f1fad506099ff0a0e137ad8960a88f321b",
        ),
        (Tool::Ninja, "linux", "x86_64") => (
            "ninja-1.13.2",
            "",
            github!("ninja-build/ninja", "v1.13.2/ninja-linux.zip"),
            134_040,
            "5749cbc4e668273514150a80e387a957f933c6ed3f5f11e03fb30955e2bbead6",
        ),
        (Tool::Ninja, "linux", "aarch64") => (
            "ninja-1.13.2",
            "",
            github!("ninja-build/ninja", "v1.13.2/ninja-linux-aarch64.zip"),
            126_256,
            "fd2cacc8050a7f12a16a2e48f9e06fca5c14fc4c2bee2babb67b58be17a607fc",
        ),
        (Tool::Ninja, "windows", "x86_64") => (
            "ninja-1.13.2",
            "",
            github!("ninja-build/ninja", "v1.13.2/ninja-win.zip"),
            291_570,
            "07fc8261b42b20e71d1720b39068c2e14ffcee6396b76fb7a795fb460b78dc65",
        ),
        (Tool::Ninja, "windows", "aarch64") => (
            "ninja-1.13.2",
            "",
            github!("ninja-build/ninja", "v1.13.2/ninja-winarm64.zip"),
            270_354,
            "e52f0bdef9dfb1003229dbd6508a508c4073fd017247002adc66e5e806cb0391",
        ),
        // One package for both kinds of Mac. There is none for Arm computers
        // with Linux or Windows; their package managers have clangd.
        (Tool::Clangd, "macos", _) => (
            "clangd-23.1.0",
            "bin",
            github!("clangd/clangd", "23.1.0/clangd-mac-23.1.0.zip"),
            100_060_151,
            "1082e6638223b785ca2daf0939f13afcd0bb95c84ee9a4bbaff4745365159253",
        ),
        (Tool::Clangd, "linux", "x86_64") => (
            "clangd-23.1.0",
            "bin",
            github!("clangd/clangd", "23.1.0/clangd-linux-23.1.0.zip"),
            117_949_007,
            "e53b1a96196095faedb7642cf64964f7fb9ad4a0c1f00dd2c172a3d9dcbafdfd",
        ),
        (Tool::Clangd, "windows", "x86_64") => (
            "clangd-23.1.0",
            "bin",
            github!("clangd/clangd", "23.1.0/clangd-windows-23.1.0.zip"),
            29_690_805,
            "23412a240756a162e7b98a282f36aa2a23a88db5ce16a0cbc4fef7253768c810",
        ),
        _ => return None,
    };
    Some(Download {
        url,
        size,
        sha256,
        folder,
        programs,
    })
}

/// Where the programs of a downloaded tool are, or would be.
pub(crate) fn folder(tool: Tool) -> Option<PathBuf> {
    let download = download(tool)?;
    let tools = settings::folder()?.join("tools");
    Some(tools.join(download.folder).join(download.programs))
}

/// Downloads and unpacks a tool. `progress` gets the number of bytes so far,
/// and stops the download by returning false.
pub fn install(tool: Tool, progress: impl FnMut(u64) -> bool) -> io::Result<PathBuf> {
    let download =
        download(tool).ok_or_else(|| io::Error::other("there is no package for this computer"))?;
    let tools = settings::folder()
        .ok_or_else(|| io::Error::other("there is no settings folder"))?
        .join("tools");
    install_into(&tools, tool, &download, env::consts::EXE_SUFFIX, progress)
}

fn install_into(
    tools: &Path,
    tool: Tool,
    download: &Download,
    suffix: &str,
    progress: impl FnMut(u64) -> bool,
) -> io::Result<PathBuf> {
    fs::create_dir_all(tools)?;
    let end = match download.url.rsplit('.').next() {
        Some("zip") => "zip",
        _ => "tar",
    };
    let package = tools.join(format!("{}.{end}.part", download.folder));
    let unpacked = tools.join(format!("{}.part", download.folder));
    fs::remove_dir_all(&unpacked).ok();
    let folder = tools.join(download.folder);
    // The tool appears under its name only when it is complete.
    let result = fetch(download, &package, progress)
        .and_then(|()| fs::create_dir_all(&unpacked))
        .and_then(|()| unpack(&package, &unpacked))
        .and_then(|()| {
            let name = format!("{}{suffix}", tool.programs()[0]);
            let content = only_folder(&unpacked)?.unwrap_or_else(|| unpacked.clone());
            if !content.join(download.programs).join(&name).is_file() {
                return Err(io::Error::other(format!("the package has no {name} in it")));
            }
            fs::remove_dir_all(&folder).ok();
            fs::rename(content, &folder)?;
            Ok(folder.join(download.programs).join(name))
        });
    fs::remove_file(&package).ok();
    fs::remove_dir_all(&unpacked).ok();
    result
}

/// Most packages have everything in one folder with a long name.
fn only_folder(folder: &Path) -> io::Result<Option<PathBuf>> {
    let mut entries = fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>()?;
    let single = entries.len() == 1 && entries[0].file_type()?.is_dir();
    Ok(single.then(|| entries.remove(0).path()))
}

pub(crate) fn fetch(
    download: &Download,
    package: &Path,
    progress: impl FnMut(u64) -> bool,
) -> io::Result<()> {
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

/// Not the encryption of the system, because macOS does not offer the newest
/// version, which Arm's server demands. But its certificates, which include
/// those of a company network.
fn encryption() -> TlsConfig {
    TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .build()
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
    let name = package.file_name().and_then(OsStr::to_str);
    if name.is_some_and(|name| name.ends_with(".zip.part")) {
        let file = fs::File::open(package)?;
        let mut archive = zip::ZipArchive::new(file).map_err(io::Error::other)?;
        return archive.extract(folder).map_err(io::Error::other);
    }
    // Only for macOS and Linux, where every system has it.
    let output = Command::new("tar")
        .arg("-xf")
        .arg(package)
        .arg("-C")
        .arg(folder)
        .stdin(Stdio::null())
        .output()?;
    if output.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&output.stderr);
    Err(io::Error::other(format!("tar: {}", why.trim())))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: Download = Download {
        url: "",
        size: 5,
        sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
        folder: "",
        programs: "",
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

    const TOOLS: [Tool; 4] = [Tool::Compiler, Tool::Cmake, Tool::Ninja, Tool::Clangd];

    #[test]
    fn has_packages_for_every_supported_system() {
        for os in ["macos", "linux", "windows"] {
            for arch in ["x86_64", "aarch64"] {
                for tool in TOOLS {
                    let found = package(tool, os, arch);
                    let expected = tool != Tool::Clangd || arch == "x86_64" || os == "macos";
                    assert_eq!(found.is_some(), expected, "{tool:?} {os} {arch}");
                    if let Some(found) = found {
                        assert_eq!(found.sha256.len(), 64);
                        // Windows has no program for other archives.
                        assert!(os != "windows" || found.url.ends_with(".zip"));
                    }
                }
            }
        }
        assert_eq!(package(Tool::JLink, "linux", "x86_64"), None);
    }

    /// Downloads 2 GB: `cargo test -p tools -- --ignored`.
    #[test]
    #[ignore = "needs the internet"]
    fn the_official_packages_contain_the_tools() {
        let folder = env::temp_dir().join(format!("blinkwright-all-{}", std::process::id()));
        for os in ["macos", "linux", "windows"] {
            for arch in ["x86_64", "aarch64"] {
                let suffix = if os == "windows" { ".exe" } else { "" };
                for tool in TOOLS {
                    let Some(download) = package(tool, os, arch) else {
                        continue;
                    };
                    let place = folder.join(format!("{os}-{arch}"));
                    let program = install_into(&place, tool, &download, suffix, |_| true);
                    let program = program.unwrap_or_else(|e| panic!("{}: {e}", download.url));
                    println!("{}", program.display());
                    if (os, arch) == (env::consts::OS, env::consts::ARCH) {
                        let output = Command::new(program).arg("--version").output();
                        assert!(output.unwrap().status.success());
                    }
                }
                fs::remove_dir_all(folder.join(format!("{os}-{arch}"))).unwrap();
            }
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
