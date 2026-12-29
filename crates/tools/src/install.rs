//! Downloads official packages of the tools that firmware development needs,
//! for users who do not have them.

pub mod archives;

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

use crate::{Tool, cube, linux, pico, platforms, sources, sources::Part};

/// More than any licence has.
const MOST_LICENCE: u64 = 4 * 1024 * 1024;

/// An official package, known in advance so that a changed one is refused.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Download {
    pub url: &'static str,
    pub size: u64,
    /// Empty if it is put together from several parts, which have their own.
    sha256: &'static str,
    pub parts: &'static [Part],
    /// The folder that it becomes.
    pub(crate) folder: &'static str,
    /// Where the programs are in it.
    pub(crate) programs: &'static str,
}

impl Download {
    fn from_sources(sources: sources::Sources) -> Self {
        Self {
            url: sources.release,
            size: sources.size(),
            sha256: "",
            parts: sources.parts,
            folder: sources.folder,
            programs: sources.programs,
        }
    }

    /// Versioned identifier of a managed package on this host.
    pub fn id(&self) -> &'static str {
        self.folder
    }

    pub fn checksum(&self) -> &'static str {
        self.sha256
    }

    /// A single file, which needs no unpacking.
    pub(crate) const fn file(url: &'static str, size: u64, sha256: &'static str) -> Self {
        Self {
            url,
            size,
            sha256,
            parts: &[],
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

macro_rules! st {
    ($file:literal) => {
        concat!("https://developer.st.com/bundles/", $file, ".bundle")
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

macro_rules! atfe {
    ($file:literal) => {
        concat!(
            "https://github.com/arm/arm-toolchain/releases/download/",
            "release-23.1.0-ATfE/ATfE-23.1.0-",
            $file
        )
    };
}

fn package(tool: Tool, os: &str, arch: &str) -> Option<Download> {
    if let Some(sources) = sources(tool, os, arch) {
        return Some(Download::from_sources(sources));
    }
    let (folder, programs, url, size, sha256) = match (tool, os, arch) {
        // Put together by their own programs. See `platforms`.
        (Tool::Zephyr, ..) => (
            platforms::ZEPHYR,
            "",
            platforms::ZEPHYR_URL,
            platforms::ZEPHYR_SIZE,
            "",
        ),
        (Tool::EspIdf, ..) => (
            platforms::IDF,
            "",
            platforms::IDF_URL,
            platforms::IDF_TOTAL,
            "",
        ),
        // From ESP-IDF and from Blinkwright itself. See `linux`.
        (Tool::EspEmulator, "linux", "x86_64" | "aarch64") => (
            "esp-emulator",
            "",
            "https://github.com/espressif/qemu/releases",
            34_000_000,
            "",
        ),
        (Tool::ProbeRules, "linux", _) => ("probe-rules", "", tool.website(), 0, ""),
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
        // One package for both kinds of Mac, as a disk image.
        (Tool::Llvm, "macos", _) => (
            "arm-llvm-23.1.0",
            "bin",
            atfe!("Darwin-universal.dmg"),
            754_450_184,
            "6b7ec8861cd7afdd0f872eed661cf87a6ffd289289de314df53b9a43b0547e00",
        ),
        (Tool::Llvm, "linux", "x86_64") => (
            "arm-llvm-23.1.0",
            "bin",
            atfe!("Linux-x86_64.tar.xz"),
            213_607_916,
            "a7be511613af15151c93961ad39c8cf9ae6889a453c8b547f42f4051a416dc8e",
        ),
        (Tool::Llvm, "linux", "aarch64") => (
            "arm-llvm-23.1.0",
            "bin",
            atfe!("Linux-AArch64.tar.xz"),
            203_200_044,
            "df3b055d05659d8fda710d820e6c1ceff7bca3234c5067abe82a16e781d8de99",
        ),
        (Tool::Llvm, "windows", _) => (
            "arm-llvm-23.1.0",
            "bin",
            atfe!("Windows-x86_64.zip"),
            696_697_233,
            "f1aec4fd8ae5c74186c00f620a8c1eea9d03d4d51db2eba5bcd4e707b4c19fe7",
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
        // From Debian and Ubuntu, because the clangd project has none for Arm
        // computers with Linux. See `linux`.
        (Tool::Clangd, "linux", "aarch64") => ("clangd", "", tool.website(), 0, ""),
        // One package for both kinds of Mac. There is none for Arm computers
        // with Windows.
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
        // The same packages that ST's own `cube` command installs. For Linux on
        // Arm, ST has only a package of Debian, behind a login on its website.
        (Tool::StProgrammer, "macos", "aarch64") => (
            "stm32-programmer-2.24.0",
            "bin",
            st!("p/programmer-2.24.0%2Bst.1-aarch64-darwin"),
            51_399_047,
            "6ed480542badd1f52990f776c6e53a730dd5726427d6696be52a76024e27cb71",
        ),
        (Tool::StProgrammer, "macos", "x86_64") => (
            "stm32-programmer-2.24.0",
            "bin",
            st!("p/programmer-2.24.0%2Bst.1-x86_64-darwin"),
            38_620_218,
            "9291ebac4c3ed71504842fd542ea2b682476c6584bf4c6dea1be26e5347bad27",
        ),
        (Tool::StProgrammer, "linux", "x86_64") => (
            "stm32-programmer-2.24.0",
            "bin",
            st!("p/programmer-2.24.0%2Bst.1-x86_64-linux"),
            63_530_268,
            "9a70efe16d2b1a89a51b1b20bf92eb3bdf23311d624cb38e801b345b09f47943",
        ),
        (Tool::StProgrammer, "windows", _) => (
            "stm32-programmer-2.24.0",
            "bin",
            st!("p/programmer-2.24.0%2Bst.1-x86_64-windows"),
            34_417_166,
            "768dd58b45edf33c05f8f16b9f39defbc199e2b70681d3205c60f7bc16e1b38e",
        ),
        // For macOS, one package fits both processors.
        (Tool::StlinkServer, "macos", _) => (
            "stlink-server-2.1.2",
            "bin",
            st!("s/stlink-server-2.1.2%2Bst.2-darwin"),
            162_317,
            "85bf022988f73d6db6625813b60df2783ca3845193ca1a4c60c26aaaa92332f1",
        ),
        (Tool::StlinkServer, "linux", "x86_64") => (
            "stlink-server-2.1.1",
            "bin",
            st!("s/stlink-server-2.1.1%2Bst.8-x86_64-linux"),
            59_583,
            "0c82f63dca5f82452001426d2fce2786ca7134bdd426f280cd43ec91f495b3af",
        ),
        (Tool::StlinkServer, "windows", _) => (
            "stlink-server-2.1.1",
            "bin",
            st!("s/stlink-server-2.1.1%2Bst.8-x86_64-windows"),
            1_149_766,
            "1651c6b6d9fabb3619f33a025d6be259eca80a31c14bd7a59f24f2a25a0ad3c1",
        ),
        _ => return None,
    };
    Some(Download {
        url,
        size,
        sha256,
        parts: &[],
        folder,
        programs,
    })
}

/// Where all downloaded tools are. Most programs for Windows take no path with
/// 260 letters or more, and those of ESP-IDF alone have up to 202.
pub fn tools_folder() -> Option<PathBuf> {
    let beside_settings = settings::folder()?.join("tools");
    if env::var_os("BLINKWRIGHT_CONFIG").is_some() {
        return Some(beside_settings);
    }
    let short = env::home_dir()?.join(".blinkwright");
    if cfg!(windows) {
        return Some(short);
    }
    if cfg!(target_os = "linux") {
        let data = env::var_os("XDG_DATA_HOME").map(PathBuf::from);
        return Some(on_linux(beside_settings, data, &env::home_dir()?));
    }
    Some(on_mac(beside_settings, short))
}

/// The SDK of Nordic and the compilers of Zephyr do not work in a folder with a
/// space, such as `Application Support`, where all tools were up to 0.4.0. They
/// move, and a link stays, because projects and Python name the old folder.
fn on_mac(old: PathBuf, short: PathBuf) -> PathBuf {
    let is_there = fs::symlink_metadata(&old).is_ok_and(|data| data.is_dir());
    if !is_there || short.exists() {
        return short;
    }
    match fs::rename(&old, &short) {
        Ok(()) => {
            #[cfg(unix)]
            std::os::unix::fs::symlink(&short, &old).ok();
            short
        }
        // Another process of Blinkwright was faster.
        Err(_) if short.is_dir() => short,
        Err(_) => old,
    }
}

/// Linux has a folder for settings, which many people copy or save, and another
/// one for what is large. Up to 0.4.0 all went into the first. What is there
/// stays in use, because Python and CMake write down where they are.
fn on_linux(old: PathBuf, data: Option<PathBuf>, home: &Path) -> PathBuf {
    // The files that lock an installation stay after a tool was removed.
    let is_used = fs::read_dir(&old)
        .is_ok_and(|entries| entries.flatten().any(|entry| entry.path().is_dir()));
    if is_used {
        return old;
    }
    let data = data.filter(|folder| folder.is_absolute());
    let data = data.unwrap_or_else(|| home.join(".local/share"));
    data.join("Blinkwright/tools")
}

/// Where the programs of a downloaded tool are, or would be.
pub(crate) fn folder(tool: Tool) -> Option<PathBuf> {
    let download = download(tool)?;
    Some(
        tools_folder()?
            .join(download.folder)
            .join(download.programs),
    )
}

/// The licence that the user must accept before a tool is downloaded. The
/// others are free software.
pub fn licence(tool: Tool) -> Option<&'static str> {
    match tool {
        Tool::StProgrammer => Some("STMicroelectronics SLA0048 Rev6"),
        Tool::StlinkServer => Some("STMicroelectronics SLA0048 Rev5"),
        _ => None,
    }
}

/// What to do if Blinkwright has no download of a tool for this computer.
pub fn from_its_website(tool: Tool) -> String {
    let website = tool.website();
    match tool {
        Tool::StProgrammer if is_linux_on_arm() => {
            format!("Get “Linux Arm” from {website}, and install the package in it")
        }
        _ => format!("Get it from {website}"),
    }
}

fn is_linux_on_arm() -> bool {
    (env::consts::OS, env::consts::ARCH) == ("linux", "aarch64")
}

/// Its name on the command line, for those with a licence.
pub fn licensed_name(tool: Tool) -> &'static str {
    match tool {
        Tool::StlinkServer => "stlink-server",
        _ => "st-programmer",
    }
}

/// The whole text of this licence, from the vendor.
pub fn licence_text(tool: Tool) -> io::Result<String> {
    let download = download(tool).filter(|_| licence(tool).is_some());
    let download = download.ok_or_else(|| io::Error::other("there is no licence to accept"))?;
    let url = format!("{}.license", download.url);
    let response = agent(&url).get(&url).call().map_err(io::Error::other)?;
    let mut data = Vec::new();
    let reader = response.into_body().into_reader();
    reader.take(MOST_LICENCE).read_to_end(&mut data)?;
    read_licence(&data)
}

fn read_licence(package: &[u8]) -> io::Result<String> {
    let mut archive = zip::ZipArchive::new(io::Cursor::new(package)).map_err(io::Error::other)?;
    let mut text = String::new();
    for name in ["LICENSE", "LICENSE.THIRDPARTY"] {
        let Ok(file) = archive.by_name(name) else {
            continue;
        };
        let mut data = Vec::new();
        file.take(MOST_LICENCE).read_to_end(&mut data)?;
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&String::from_utf8_lossy(&data));
    }
    if text.trim().is_empty() {
        return Err(io::Error::other("the licence has no text"));
    }
    Ok(text)
}

/// Whether the package manager of the system installs it, not Blinkwright.
pub(crate) fn is_from_system(tool: Tool, os: &str, arch: &str) -> bool {
    (tool, os, arch) == (Tool::Clangd, "linux", "aarch64")
}

/// Downloads and unpacks a tool. `progress` gets the number of bytes so far,
/// and stops the download by returning false. `accepted` is true if the user
/// has accepted its [`licence`]. Nobody else can.
pub fn install(
    tool: Tool,
    accepted: bool,
    progress: impl FnMut(u64) -> bool,
) -> io::Result<PathBuf> {
    let download = download(tool).ok_or_else(|| io::Error::other(from_its_website(tool)))?;
    if let Some(licence) = licence(tool).filter(|_| !accepted) {
        return Err(io::Error::other(format!(
            "its licence ({licence}) was not accepted. Read and accept it in Settings → Tools, or \
             with `blinkwright install {} --accept-licence`",
            licensed_name(tool)
        )));
    }
    let tools = tools_folder().ok_or_else(|| io::Error::other("there is no settings folder"))?;
    let installed = match tool {
        Tool::Zephyr | Tool::EspIdf => platforms::set_up(&tools, tool, progress),
        Tool::EspEmulator => linux::install_emulator(&tools, progress),
        Tool::ProbeRules => linux::install_rules(),
        Tool::Clangd if tool.may_ask_for_password() => linux::install_clangd(),
        _ => install_into(&tools, tool, &download, env::consts::EXE_SUFFIX, progress),
    }?;
    crate::choice::forget(tool)?;
    Ok(installed)
}

// Never unlink the lock file. Competing installers must use the same inode.
pub(crate) struct Installation(fs::File);

impl Drop for Installation {
    fn drop(&mut self) {
        self.0.unlock().ok();
    }
}

pub(crate) fn reserve(tools: &Path, id: &str) -> io::Result<Installation> {
    let file = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(tools.join(format!("{id}.lock")))?;
    match file.try_lock() {
        Ok(()) => Ok(Installation(file)),
        Err(fs::TryLockError::WouldBlock) => Err(io::Error::other(format!(
            "{id} is being installed. Wait for the other installation and check again."
        ))),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

pub(crate) fn recover(folder: &Path, backup: &Path) -> io::Result<()> {
    if backup.try_exists()? {
        if folder.try_exists()? {
            return Err(io::Error::other(format!(
                "Both package copies exist. Check {} and move {} aside before retrying.",
                folder.display(),
                backup.display()
            )));
        }
        fs::rename(backup, folder)?;
    }
    Ok(())
}

pub(crate) fn publish(content: &Path, folder: &Path, backup: &Path) -> io::Result<()> {
    if !folder.try_exists()? {
        return fs::rename(content, folder);
    }
    fs::rename(folder, backup)?;
    if let Err(error) = fs::rename(content, folder) {
        if let Err(restore) = fs::rename(backup, folder) {
            return Err(io::Error::other(format!(
                "{error}. Restoring the previous package failed ({restore}). Recover it from {}.",
                backup.display()
            )));
        }
        return Err(error);
    }
    fs::remove_dir_all(backup).map_err(|error| {
        io::Error::other(format!(
            "New package installed. Check the previous copy in {} before removing it ({error}).",
            backup.display()
        ))
    })
}

fn install_into(
    tools: &Path,
    tool: Tool,
    download: &Download,
    suffix: &str,
    progress: impl FnMut(u64) -> bool,
) -> io::Result<PathBuf> {
    install_from(tools, tool, download, suffix, None, progress)
}

fn install_from(
    tools: &Path,
    tool: Tool,
    download: &Download,
    suffix: &str,
    archive: Option<&Path>,
    progress: impl FnMut(u64) -> bool,
) -> io::Result<PathBuf> {
    fs::create_dir_all(tools)?;
    let _installation = reserve(tools, download.folder)?;
    let folder = tools.join(download.folder);
    let backup = tools.join(format!("{}.previous", download.folder));
    recover(&folder, &backup)?;
    if archive.is_some() && folder.try_exists()? {
        return Err(io::Error::other(
            "This package is already installed. Check it in Settings before removing it.",
        ));
    }
    let end = match download.url.rsplit('.').next() {
        Some("zip" | "bundle") => "zip",
        Some("dmg") => "dmg",
        _ => "tar",
    };
    let package = tools.join(format!("{}.{end}.part", download.folder));
    let unpacked = tools.join(format!("{}.part", download.folder));
    if unpacked.try_exists()? {
        fs::remove_dir_all(&unpacked)?;
    }
    // The tool appears under its name only when it is complete.
    let result = fs::create_dir_all(&unpacked)
        .and_then(|()| match download.parts {
            parts @ [_, ..] => fetch_parts(parts, &package, &unpacked, archive, progress),
            [] => obtain(download, &package, archive, progress)
                .and_then(|()| unpack(&package, &unpacked)),
        })
        .and_then(|()| {
            let complete = match tool {
                Tool::PicoSdk => pico::is_complete(&unpacked),
                tool if tool.is_cube_package() => cube::all_cubes()
                    .chain(cube::PREVIOUS.iter().copied())
                    .find(|cube| cube.tool == tool && cube.sources.folder == download.id())
                    .is_some_and(|cube| cube.is_complete(&unpacked)),
                _ => true,
            };
            if !complete {
                return Err(io::Error::other("the package is not complete"));
            }
            // Of source code, a file shows that it is there.
            let is_program = download.parts.is_empty() || tool == Tool::PicoTools;
            let suffix = if is_program { suffix } else { "" };
            let name = format!("{}{suffix}", tool.programs()[0]);
            let content = only_folder(&unpacked)?.unwrap_or_else(|| unpacked.clone());
            if !content.join(download.programs).join(&name).is_file() {
                return Err(io::Error::other(format!("the package has no {name} in it")));
            }
            publish(&content, &folder, &backup)?;
            Ok(folder.join(download.programs).join(name))
        });
    fs::remove_file(&package).ok();
    fs::remove_dir_all(&unpacked).ok();
    result
}

fn obtain(
    download: &Download,
    file: &Path,
    archive: Option<&Path>,
    progress: impl FnMut(u64) -> bool,
) -> io::Result<()> {
    match archive {
        Some(folder) => archives::read(folder, download, fs::File::create(file)?, progress),
        None => fetch(download, file, progress),
    }
}

/// Downloads the parts one after the other. `progress` sees them as one file.
fn fetch_parts(
    parts: &[Part],
    file: &Path,
    folder: &Path,
    archive: Option<&Path>,
    mut progress: impl FnMut(u64) -> bool,
) -> io::Result<()> {
    let mut before = 0;
    for part in parts {
        let download = Download::file(part.url, part.size, part.sha256);
        obtain(&download, file, archive, |bytes| progress(before + bytes))?;
        part.place(file, folder)?;
        before += part.size;
    }
    Ok(())
}

/// Most packages have everything in one folder with a long name.
pub(crate) fn only_folder(folder: &Path) -> io::Result<Option<PathBuf>> {
    let mut entries = fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>()?;
    let single = entries.len() == 1 && entries[0].file_type()?.is_dir();
    Ok(single.then(|| entries.remove(0).path()))
}

pub(crate) fn fetch(
    download: &Download,
    package: &Path,
    progress: impl FnMut(u64) -> bool,
) -> io::Result<()> {
    fetch_file(
        download.url,
        download.size,
        download.sha256,
        package,
        progress,
    )
}

/// Downloads one file, and deletes it if it is not the expected one.
pub fn fetch_file(
    url: &str,
    size: u64,
    sha256: &str,
    file: &Path,
    progress: impl FnMut(u64) -> bool,
) -> io::Result<()> {
    let response = agent(url).get(url).call().map_err(io::Error::other)?;
    let reader = response.into_body().into_reader();
    let copied = copy(reader, size, sha256, file, progress);
    if copied.is_err() {
        fs::remove_file(file).ok();
    }
    copied
}

/// A small text. `None` if the server does not have it.
pub fn fetch_text(url: &str, most: u64) -> io::Result<Option<String>> {
    let body = match agent(url).get(url).call() {
        Ok(response) => response.into_body(),
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(error) => return Err(io::Error::other(error)),
    };
    let body = body.into_with_config().limit(most);
    body.read_to_string().map(Some).map_err(io::Error::other)
}

pub(crate) fn agent(url: &str) -> ureq::Agent {
    // Nobody can change what stays on this computer. Tests use it.
    let is_local = url.starts_with("http://127.0.0.1:");
    ureq::Agent::config_builder()
        .https_only(!is_local)
        .tls_config(encryption())
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .build()
        .into()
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
    size: u64,
    sha256: &str,
    package: &Path,
    progress: impl FnMut(u64) -> bool,
) -> io::Result<()> {
    verified_copy(reader, size, sha256, fs::File::create(package)?, progress)
}

fn verified_copy(
    reader: impl Read,
    size: u64,
    sha256: &str,
    mut file: impl Write,
    mut progress: impl FnMut(u64) -> bool,
) -> io::Result<()> {
    // One byte more shows that the file is too long.
    let mut reader = reader.take(size + 1);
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
    if found != sha256 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "The file does not match the expected SHA-256 checksum. Obtain a fresh copy",
        ));
    }
    Ok(())
}

/// Windows lets only administrators and developers create links, and the
/// package of ESP-IDF has some. A copy takes the place of each one.
fn unzip_without_links<R: Read + io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    folder: &Path,
) -> io::Result<()> {
    let mut links = Vec::new();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(io::Error::other)?;
        let name = file.enclosed_name();
        let name = name.ok_or_else(|| io::Error::other("the package has a file outside of it"))?;
        let path = folder.join(name);
        if file.is_dir() {
            fs::create_dir_all(path)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        if file.is_symlink() {
            let mut target = String::new();
            file.read_to_string(&mut target)?;
            links.push((path, target));
        } else {
            io::copy(&mut file, &mut fs::File::create(path)?)?;
        }
    }
    // A link can lead to another one, which must become a copy first.
    while !links.is_empty() {
        let before = links.len();
        let waiting: Vec<_> = links.iter().map(|(path, _)| path.clone()).collect();
        let mut left = Vec::new();
        for (path, target) in links {
            match link_target(folder, &path, &target) {
                Some(real) if waiting.iter().any(|one| one.starts_with(&real)) => {
                    left.push((path, target));
                }
                Some(real) if real.is_dir() && !path.starts_with(&real) => copy_all(&real, &path)?,
                Some(real) if real.is_file() => {
                    fs::copy(real, path)?;
                }
                // Leads nowhere. Git for Windows writes the same.
                _ => fs::write(path, target)?,
            }
        }
        links = left;
        if links.len() == before {
            // They lead to each other or to a folder around them.
            for (path, target) in links {
                fs::write(path, target)?;
            }
            break;
        }
    }
    Ok(())
}

/// Where a link leads, if it stays in the folder.
fn link_target(folder: &Path, link: &Path, target: &str) -> Option<PathBuf> {
    use std::path::Component;
    let mut real = link.parent()?.to_owned();
    for part in Path::new(target).components() {
        match part {
            Component::Normal(name) => real.push(name),
            Component::CurDir => {}
            Component::ParentDir if real != folder => {
                real.pop();
            }
            _ => return None,
        }
    }
    Some(real)
}

fn copy_all(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        match entry.file_type()?.is_dir() {
            true => copy_all(&entry.path(), &to)?,
            false => {
                fs::copy(entry.path(), to)?;
            }
        }
    }
    Ok(())
}

/// `package` ends with `.zip.part`, `.dmg.part`, or is something for `tar`.
pub fn unpack(package: &Path, folder: &Path) -> io::Result<()> {
    let name = package.file_name().and_then(OsStr::to_str);
    if name.is_some_and(|name| name.ends_with(".zip.part")) {
        let file = fs::File::open(package)?;
        let mut archive = zip::ZipArchive::new(file).map_err(io::Error::other)?;
        return match cfg!(windows) {
            true => unzip_without_links(&mut archive, folder),
            false => archive.extract(folder).map_err(io::Error::other),
        };
    }
    if name.is_some_and(|name| name.ends_with(".dmg.part")) {
        return copy_image(package, folder);
    }
    // Only for macOS and Linux, where every system has it.
    run(Command::new("tar")
        .arg("-xf")
        .arg(package)
        .arg("-C")
        .arg(folder))
}

/// Runs a program of the system, and gives what it complains about.
pub fn run(command: &mut Command) -> io::Result<()> {
    crate::let_signals_through();
    let output = command.stdin(Stdio::null()).output()?;
    if output.status.success() {
        return Ok(());
    }
    let name = command.get_program().to_string_lossy().into_owned();
    let why = String::from_utf8_lossy(&output.stderr);
    Err(io::Error::other(format!("{name}: {}", why.trim())))
}

/// Copies the content of a disk image of macOS.
fn copy_image(image: &Path, folder: &Path) -> io::Result<()> {
    // Beside the folder, so that the copy does not contain it.
    let place = folder.with_extension("image");
    fs::create_dir_all(&place)?;
    // Left over if an installation was cut off.
    run(Command::new("hdiutil").arg("detach").arg(&place)).ok();
    let attached = run(Command::new("hdiutil")
        .args([
            "attach",
            "-readonly",
            "-nobrowse",
            "-noautoopen",
            "-mountpoint",
        ])
        .arg(&place)
        .arg(image));
    let copied = attached.and_then(|()| {
        let copied = copy_content(&place, folder);
        let detached = run(Command::new("hdiutil").arg("detach").arg(&place));
        // A program that looks at new disks can keep it busy for a moment.
        let detached = detached.or_else(|_| {
            run(Command::new("hdiutil")
                .args(["detach", "-force"])
                .arg(&place))
        });
        copied.and(detached)
    });
    // Only an empty folder can be removed this way.
    fs::remove_dir(&place).ok();
    copied
}

/// Without what belongs only to the disk image: hidden files, and the link to
/// the applications.
fn copy_content(place: &Path, folder: &Path) -> io::Result<()> {
    for entry in fs::read_dir(place)? {
        let entry = entry?;
        let is_hidden = entry.file_name().to_string_lossy().starts_with('.');
        if !is_hidden && !entry.file_type()?.is_symlink() {
            // Keeps links and permissions, and shares the space where it can.
            run(Command::new("cp").arg("-Rp").arg(entry.path()).arg(folder))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: Download = Download {
        url: "",
        size: 5,
        sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
        parts: &[],
        folder: "",
        programs: "",
    };

    #[test]
    fn tells_where_to_get_what_it_cannot_download() {
        let way = from_its_website(Tool::StProgrammer);
        assert!(way.contains(Tool::StProgrammer.website()), "{way}");
        assert_eq!(way.contains("Linux Arm"), is_linux_on_arm());
    }

    #[test]
    fn exclusive_install_rolls_back_and_recovers_after_interruption() {
        let root = env::temp_dir().join(format!("blinkwright-install-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let lease = reserve(&root, "test-1").unwrap();
        assert!(reserve(&root, "test-1").is_err());
        assert!(reserve(&root, "test-2").is_ok());
        drop(lease);
        assert!(reserve(&root, "test-1").is_ok());
        let folder = root.join("test-1");
        let backup = root.join("test-1.previous");
        let content = root.join("test-1.part");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("old"), "original").unwrap();
        assert!(publish(&content, &folder, &backup).is_err());
        assert!(folder.join("old").exists());
        fs::rename(&folder, &backup).unwrap();
        recover(&folder, &backup).unwrap();
        assert_eq!(fs::read_to_string(folder.join("old")).unwrap(), "original");
        fs::create_dir(&content).unwrap();
        fs::write(content.join("new"), "replacement").unwrap();
        publish(&content, &folder, &backup).unwrap();
        assert!(folder.join("new").exists() && !backup.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn accepts_only_the_expected_file() {
        let path = std::env::temp_dir().join(format!("blinkwright-get-{}", std::process::id()));
        let get = |data: &[u8], go_on: bool| copy(data, HELLO.size, HELLO.sha256, &path, |_| go_on);
        assert!(get(b"hello", true).is_ok());
        assert_eq!(fs::read(&path).unwrap(), b"hello");
        assert!(get(b"hellO", true).is_err());
        assert!(get(b"hello and more", true).is_err());
        let stopped = get(b"hello", false).unwrap_err();
        assert_eq!(stopped.kind(), io::ErrorKind::Interrupted);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn needs_the_licence_to_be_accepted() {
        for tool in Tool::ALL {
            let is_from_st = [Tool::StProgrammer, Tool::StlinkServer].contains(&tool);
            assert_eq!(licence(tool).is_some(), is_from_st);
        }
        if download(Tool::StProgrammer).is_some() {
            let error = install(Tool::StProgrammer, false, |_| panic!()).unwrap_err();
            assert!(error.to_string().contains("--accept-licence"), "{error}");
        } else {
            let error = install(Tool::StProgrammer, true, |_| panic!()).unwrap_err();
            assert!(error.to_string().contains("www.st.com"), "{error}");
        }
        assert!(licence_text(Tool::Ninja).is_err());
    }

    #[test]
    fn reads_all_parts_of_a_licence() {
        let mut file = io::Cursor::new(Vec::new());
        let mut archive = zip::ZipWriter::new(&mut file);
        for (name, text) in [("LICENSE.THIRDPARTY", "others"), ("LICENSE", "own")] {
            let options = zip::write::SimpleFileOptions::default();
            archive.start_file(name, options).unwrap();
            archive.write_all(text.as_bytes()).unwrap();
        }
        archive.finish().unwrap();
        assert_eq!(read_licence(file.get_ref()).unwrap(), "own\n\nothers");
        assert!(read_licence(b"<Error/>").is_err());
    }

    #[test]
    fn copies_take_the_place_of_links_in_a_package() {
        let folder = env::temp_dir().join(format!("blinkwright-links-{}", std::process::id()));
        let mut file = io::Cursor::new(Vec::new());
        let mut archive = zip::ZipWriter::new(&mut file);
        let options = zip::write::SimpleFileOptions::default();
        for (name, target) in [
            ("idf/first", "second"),
            ("idf/second", "real/a.txt"),
            ("idf/folder", "./real"),
            ("idf/outside", "../../secret"),
            ("idf/nowhere", "missing"),
            ("idf/around", "."),
        ] {
            archive.add_symlink(name, target, options).unwrap();
        }
        archive.start_file("idf/real/a.txt", options).unwrap();
        archive.write_all(b"text").unwrap();
        archive.finish().unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        unzip_without_links(&mut archive, &folder).unwrap();
        let read = |name: &str| fs::read_to_string(folder.join("idf").join(name)).unwrap();
        for name in ["first", "second", "folder/a.txt"] {
            assert_eq!(read(name), "text", "{name}");
        }
        assert_eq!(read("outside"), "../../secret");
        assert_eq!(read("nowhere"), "missing");
        assert_eq!(read("around"), ".");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn unpacks_a_disk_image() {
        let root = env::temp_dir().join(format!("blinkwright-image-{}", std::process::id()));
        let source = root.join("source");
        fs::create_dir_all(source.join("Tool 1/bin")).unwrap();
        fs::write(source.join("Tool 1/bin/clang-1"), "program").unwrap();
        std::os::unix::fs::symlink("clang-1", source.join("Tool 1/bin/clang")).unwrap();
        std::os::unix::fs::symlink("/Applications", source.join("Applications")).unwrap();
        let image = root.join("tool.dmg");
        run(Command::new("hdiutil")
            .args(["create", "-quiet", "-fs", "HFS+", "-srcfolder"])
            .arg(&source)
            .arg(&image))
        .unwrap();
        // The name that it has while it is installed.
        let package = root.join("tool.dmg.part");
        fs::rename(&image, &package).unwrap();
        let folder = root.join("tool.part");
        fs::create_dir(&folder).unwrap();
        unpack(&package, &folder).unwrap();
        let content = only_folder(&folder).unwrap().unwrap();
        assert!(content.ends_with("Tool 1"));
        let link = content.join("bin/clang");
        assert!(link.is_symlink());
        assert_eq!(fs::read_to_string(link).unwrap(), "program");
        assert!(!root.join("tool.image").exists());
        fs::write(&package, "no image").unwrap();
        let error = unpack(&package, &folder).unwrap_err().to_string();
        assert!(error.starts_with("hdiutil: "), "{error}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "needs the internet"]
    fn the_vendor_has_the_licence() {
        // Another revision must be shown under its own name.
        for tool in [Tool::StProgrammer, Tool::StlinkServer] {
            let text = licence_text(tool).unwrap();
            let name = licence(tool).unwrap();
            assert!(name.split(' ').skip(1).all(|part| text.contains(part)));
            assert!(text.len() > 5_000, "{tool:?}");
        }
    }

    /// Without those whose licence a user must accept first.
    const FREE: [Tool; 6] = [
        Tool::Compiler,
        Tool::Llvm,
        Tool::Cmake,
        Tool::Ninja,
        Tool::Clangd,
        Tool::PicoTools,
    ];

    #[test]
    fn has_packages_for_every_supported_system() {
        for os in ["macos", "linux", "windows"] {
            for arch in ["x86_64", "aarch64"] {
                for tool in FREE
                    .into_iter()
                    .chain([Tool::StProgrammer, Tool::StlinkServer])
                {
                    let found = package(tool, os, arch);
                    if is_from_system(tool, os, arch) {
                        assert_eq!(found.unwrap().size, 0);
                        continue;
                    }
                    let expected = match tool {
                        Tool::Clangd => arch == "x86_64" || os == "macos",
                        Tool::StProgrammer | Tool::StlinkServer => {
                            arch == "x86_64" || os != "linux"
                        }
                        _ => true,
                    };
                    assert_eq!(found.is_some(), expected, "{tool:?} {os} {arch}");
                    if let Some(found) = found {
                        if let [first, ..] = found.parts {
                            assert!(os != "windows" || first.url.ends_with(".zip"));
                            assert!(found.parts.iter().all(|part| part.sha256.len() == 64));
                            continue;
                        }
                        assert_eq!(found.sha256.len(), 64);
                        // Windows has no program for other archives.
                        let is_zip = [".zip", ".bundle"]
                            .iter()
                            .any(|end| found.url.ends_with(end));
                        assert!(os != "windows" || is_zip);
                    }
                }
            }
        }
        assert_eq!(package(Tool::JLink, "linux", "x86_64"), None);
    }

    /// Downloads 65 MB: `cargo test -p tools -- --ignored source_packages`.
    #[test]
    #[ignore = "needs the internet"]
    fn the_source_packages_are_complete() {
        let folder = env::temp_dir().join(format!("blinkwright-sources-{}", std::process::id()));
        for tool in [Tool::CubeF0, Tool::CubeF4, Tool::PicoSdk] {
            let download = download(tool).unwrap();
            let mut seen = 0;
            let manifest = install_into(&folder, tool, &download, ".exe", |bytes| {
                assert!(bytes >= seen);
                seen = bytes;
                true
            });
            assert!(manifest.unwrap().ends_with(tool.programs()[0]));
            assert_eq!(seen, download.size);
        }
        fs::remove_dir_all(folder).unwrap();
    }

    /// Downloads 5 GB: `cargo test -p tools -- --ignored`.
    #[test]
    #[ignore = "needs the internet"]
    fn the_official_packages_contain_the_tools() {
        let folder = env::temp_dir().join(format!("blinkwright-all-{}", std::process::id()));
        for os in ["macos", "linux", "windows"] {
            for arch in ["x86_64", "aarch64"] {
                let suffix = if os == "windows" { ".exe" } else { "" };
                for tool in FREE {
                    let Some(download) = package(tool, os, arch) else {
                        continue;
                    };
                    if is_from_system(tool, os, arch) {
                        continue;
                    }
                    let place = folder.join(format!("{os}-{arch}"));
                    let program = install_into(&place, tool, &download, suffix, |_| true);
                    let program = program.unwrap_or_else(|e| panic!("{}: {e}", download.url));
                    println!("{}", program.display());
                    if (os, arch) == (env::consts::OS, env::consts::ARCH) {
                        let question = match tool {
                            Tool::PicoTools => "version",
                            _ => "--version",
                        };
                        let output = Command::new(program).arg(question).output();
                        assert!(output.unwrap().status.success());
                    }
                }
                fs::remove_dir_all(folder.join(format!("{os}-{arch}"))).unwrap();
            }
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn linux_keeps_the_tools_apart_from_the_settings() {
        let home = env::temp_dir().join(format!("blinkwright-linux-{}", std::process::id()));
        let old = home.join(".config/Blinkwright/tools");
        fs::create_dir_all(&old).unwrap();
        let place = |data: Option<&str>| on_linux(old.clone(), data.map(PathBuf::from), &home);
        let usual = home.join(".local/share/Blinkwright/tools");
        assert_eq!(place(None), usual);
        assert_eq!(place(Some("")), usual);
        let own = env::temp_dir().join("data");
        let there = on_linux(old.clone(), Some(own.clone()), &home);
        assert_eq!(there, own.join("Blinkwright/tools"));
        // An installation of an older version is not lost.
        fs::write(old.join("cmake-4.lock"), "").unwrap();
        assert_eq!(place(None), usual);
        fs::create_dir(old.join("cmake-4")).unwrap();
        assert_eq!(place(None), old);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_mac_moves_the_tools_out_of_the_folder_with_a_space() {
        let home = env::temp_dir().join(format!("blinkwright-mac-{}", std::process::id()));
        let (old, short) = (
            home.join("Application Support/tools"),
            home.join(".blinkwright"),
        );
        assert_eq!(on_mac(old.clone(), short.clone()), short);
        assert!(!short.exists());
        fs::create_dir_all(old.join("cmake-4")).unwrap();
        fs::write(old.join("cmake-4/program"), "cmake").unwrap();
        for _ in 0..2 {
            assert_eq!(on_mac(old.clone(), short.clone()), short);
            // Projects still find it at the old place.
            for folder in [&old, &short] {
                assert_eq!(fs::read(folder.join("cmake-4/program")).unwrap(), b"cmake");
            }
        }
        fs::remove_dir_all(&home).unwrap();
    }
}
