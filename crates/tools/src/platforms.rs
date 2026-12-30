//! Installs Zephyr and ESP-IDF. Both consist of many parts, which only their
//! own programs in Python know, so these run here one after the other.
//!
//! Their Python environments contain absolute paths. So each is built in its
//! last place, and counts only when a file says that it is complete.

use std::{
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use crate::{Tool, find, frameworks::scripts, install, program, search_path, zephyr_compilers};

/// The Zephyr that Blinkwright installs if nobody asks for another one.
pub const ZEPHYR: &str = "zephyr-4.5.1";
pub(crate) const ZEPHYR_URL: &str = "https://github.com/zephyrproject-rtos/zephyr";
/// Bootstrap version for a new workspace without saved constraints.
const WEST: &str = "west==1.5.0";
/// What Nordic's chips need, and the parts that many programs use. The drivers
/// of other vendors are large. The documents tell how to add them.
const ZEPHYR_MODULES: &str = "-.*,+cmsis,+cmsis_6,+hal_nordic,+segger,+mcuboot,+littlefs,\
    +mbedtls,+tf-psa-crypto,+zcbor";
/// The Python packages for builds. `west packages` would also install those
/// that check changes of Zephyr itself. One of them has to be compiled on
/// Linux, and that fails without the headers of Python.
const ZEPHYR_PACKAGES: &[&str] = &[
    "zephyr/scripts/requirements-base.txt",
    "zephyr/scripts/requirements-build-test.txt",
    "bootloader/mcuboot/zephyr/requirements.txt",
];

const NORDIC_URL: &str = "https://github.com/nrfconnect/sdk-nrf";
/// Zephyr is a module of Nordic's SDK. MCUboot and the cryptography are needed
/// for signed programs and Bluetooth.
const NORDIC_MODULES: &str = "-.*,+zephyr,+cmsis,+cmsis_6,+hal_nordic,+nrfxlib,+segger,+mcuboot,\
    +littlefs,+mbedtls,+oberon-psa-crypto,+tf-psa-crypto,+zcbor,+tinycrypt";
const NORDIC_PACKAGES: &[&str] = &[
    "zephyr/scripts/requirements-base.txt",
    "nrf/scripts/requirements-build.txt",
    "bootloader/mcuboot/scripts/requirements.txt",
];

pub(crate) const IDF: &str = "esp-idf-6.1.1";
pub(crate) const IDF_URL: &str =
    "https://github.com/espressif/esp-idf/releases/download/v6.1.1/esp-idf-v6.1.1.zip";
const IDF_SIZE: u64 = 327_907_855;
const IDF_SHA256: &str = "07572e75dd4ea96aea493af1614f3314ea90c5e205259b485d2c809e8d45986d";

/// Written last. A folder without it was cut off.
const COMPLETE: &str = "blinkwright-complete";
const CHECK: Duration = Duration::from_millis(100);
/// How often a folder is measured while it fills.
const LOOK: Duration = Duration::from_secs(2);
const MB: u64 = 1_000_000;

const UNPACKER: &str = "7zr.exe";
pub(crate) const UNPACKER_URL: &str =
    "https://github.com/ip7z/7zip/releases/download/26.06/7zr.exe";
pub(crate) const UNPACKER_SIZE: u64 = 600_064;
pub(crate) const UNPACKER_SHA256: &str =
    "e80db2dad715a6c5adabe292d31ed54e11f4e9b99ca349827b50573b175891bc";

/// Gets the bytes so far, and answers whether to go on.
type Progress<'a> = &'a mut dyn FnMut(u64) -> bool;

/// About what is downloaded. The parts are chosen by the programs of the
/// platform, so the exact size is not known before.
pub(crate) const ZEPHYR_SIZE: u64 = 500 * MB;
pub(crate) const IDF_TOTAL: u64 = 1_100 * MB;

/// Whether nothing of a package is missing. Others are put in place at once.
pub(crate) fn is_finished(folder: &Path, kind: &str) -> bool {
    !["ncs", "zephyr", "esp-idf"].contains(&kind) || folder.join(COMPLETE).is_file()
}

/// The versions of one SDK that Blinkwright installed, the newest first.
/// `kind` is `ncs` or `zephyr`.
pub(crate) fn installed(kind: &str) -> Vec<PathBuf> {
    let tools = install::tools_folder();
    tools.map_or_else(Vec::new, |tools| installed_in(&tools, kind))
}

fn installed_in(tools: &Path, kind: &str) -> Vec<PathBuf> {
    // Such as `zephyr-4.5.1`, and not `zephyr-compilers-1.0.1`.
    let is_version = |folder: &PathBuf| {
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        check_sdk(&name).is_ok()
    };
    let folders = crate::children(tools, &format!("{kind}-")).into_iter();
    let folders = folders.filter(is_version);
    let mut folders: Vec<_> = folders
        .filter(|folder| folder.join(COMPLETE).is_file())
        .collect();
    folders.sort_by_key(|folder| std::cmp::Reverse(crate::workspaces::numbers(folder)));
    folders
}

/// ESP-IDF of Blinkwright and the folder with its compilers, newest first.
pub(crate) fn own_idfs() -> Vec<(PathBuf, PathBuf)> {
    let all = crate::choice::own_folders(Tool::EspIdf).into_iter();
    let all = all.filter(|folder| is_finished(folder, "esp-idf"));
    all.map(|folder| (folder.join("esp-idf"), idf_tools(&folder)))
        .collect()
}

pub(crate) fn set_up(
    tools: &Path,
    tool: Tool,
    mut progress: impl FnMut(u64) -> bool,
) -> io::Result<PathBuf> {
    let folder = match tool {
        Tool::Zephyr => sdk_into(tools, ZEPHYR, &mut progress),
        _ => complete(tools, IDF, false, |steps| steps.idf(&mut progress)),
    };
    Ok(folder?.join(tool.programs()[0]))
}

/// All releases of the nRF Connect SDK that Blinkwright can install.
pub const NORDIC_VERSIONS: [&str; 27] = [
    "3.4.3", "3.4.2", "3.4.1", "3.4.0", "3.3.5", "3.3.4", "3.3.3", "3.3.2", "3.3.1", "3.3.0",
    "3.2.6", "3.2.5", "3.2.4", "3.2.3", "3.2.2", "3.2.1", "3.2.0", "3.1.1", "3.1.0", "3.0.2",
    "3.0.1", "3.0.0", "2.9.3", "2.9.2", "2.9.1", "2.9.0", "2.8.0",
];
/// The same for Zephyr.
pub const ZEPHYR_VERSIONS: [&str; 13] = [
    "4.5.1", "4.5.0", "4.4.3", "4.4.2", "4.4.1", "4.4.0", "4.3.2", "4.3.1", "4.3.0", "4.2.2",
    "4.2.1", "4.2.0", "4.1.0",
];
/// What `progress` counts to for one of them. Its steps have no exact size.
pub const SDK_SIZE: u64 = 500 * MB;
/// What the nRF Connect SDK 3.4.3 and Zephyr 4.5.1 took on the disk.
pub const SDK_ON_DISK: &str = "3 GB";

/// The names of all versions that can be installed, such as `ncs-3.4.3`. The
/// newest of each SDK first.
pub fn sdks() -> Vec<String> {
    let nordic = NORDIC_VERSIONS.iter().map(|one| format!("ncs-{one}"));
    let zephyr = ZEPHYR_VERSIONS.iter().map(|one| format!("zephyr-{one}"));
    nordic.chain(zephyr).collect()
}

/// `ncs-3.4.3` belongs to `ncs-3.4`. Most people want the last of a series.
pub fn series(id: &str) -> &str {
    id.rsplit_once('.').map_or(id, |(series, _)| series)
}

/// Installs a version of an SDK beside the others, and gives its folder.
pub fn install_sdk(id: &str, progress: impl FnMut(u64) -> bool) -> io::Result<PathBuf> {
    let tools = install::tools_folder();
    let tools = tools.ok_or_else(|| io::Error::other("there is no settings folder"))?;
    sdk_into(&tools, id, progress)
}

pub fn install_project_sdk(
    folder: &Path,
    id: &str,
    progress: impl FnMut(u64) -> bool,
) -> io::Result<PathBuf> {
    let tools =
        install::tools_folder().ok_or_else(|| io::Error::other("there is no settings folder"))?;
    let pins = crate::lock::constraints(folder, id)?;
    install_version(&tools, id, pins.as_ref().map(|file| file.path()), progress)
}

fn sdk_into(tools: &Path, id: &str, progress: impl FnMut(u64) -> bool) -> io::Result<PathBuf> {
    install_version(tools, id, None, progress)
}

fn install_version(
    tools: &Path,
    id: &str,
    pins: Option<&Path>,
    mut progress: impl FnMut(u64) -> bool,
) -> io::Result<PathBuf> {
    let (kind, version) = check_sdk(id).map_err(io::Error::other)?;
    // Each build with Nordic's SDK ends there.
    if cfg!(unix) && tools.to_string_lossy().contains(char::is_whitespace) {
        return Err(io::Error::other(format!(
            "Zephyr does not work in a folder with a space, such as {}. Let BLINKWRIGHT_CONFIG \
             name another folder",
            tools.display()
        )));
    }
    let release = format!("v{version}");
    let (url, modules, packages) = match kind {
        "ncs" => (NORDIC_URL, NORDIC_MODULES, NORDIC_PACKAGES),
        _ => (ZEPHYR_URL, ZEPHYR_MODULES, ZEPHYR_PACKAGES),
    };
    complete(tools, id, true, |steps| {
        steps.workspace(url, &release, modules, packages, pins, &mut progress)
    })
}

/// Whether Blinkwright can install it, with its kind and its version. The
/// version becomes part of a path and of a command. Those that are newer than
/// the lists are accepted too.
pub fn check_sdk(id: &str) -> Result<(&str, &str), String> {
    let (kind, version) = id.split_once('-').unwrap_or(("", id));
    let numbers: Vec<Option<u32>> = version.split('.').map(|part| part.parse().ok()).collect();
    let is_number = version.chars().all(|c| c.is_ascii_digit() || c == '.');
    let ([Some(major), Some(minor), Some(_)], true) = (&numbers[..], is_number) else {
        return Err("Write the version with three numbers, such as 2.9.2".into());
    };
    match (kind, (*major, *minor)) {
        ("ncs", (2, 8..) | (3.., _)) | ("zephyr", (4, 1..) | (5.., _)) => Ok((kind, version)),
        ("ncs", _) => Err(format!(
            "Blinkwright installs the nRF Connect SDK from version 2.8.0 on. Install {version} with \
             Nordic's nRF Connect for Desktop. Blinkwright finds it by itself"
        )),
        ("zephyr", _) => Err(format!(
            "Blinkwright installs Zephyr from version 4.1.0 on. Install {version} as its \
             documentation tells. Blinkwright finds it in zephyrproject in your home folder"
        )),
        _ => Err("Write which SDK it is, such as ncs-3.4.3 or zephyr-4.5.1".into()),
    }
}

/// Builds a platform in its own folder. One that was cut off does not count.
fn complete(
    tools: &Path,
    id: &str,
    is_zephyr: bool,
    install: impl FnOnce(&Steps) -> io::Result<()>,
) -> io::Result<PathBuf> {
    let python = python(least_python(is_zephyr))?;
    let mut needed = vec![];
    if is_zephyr {
        needed.push(git()?);
        let cmake = find(Tool::Cmake, None);
        needed.push(cmake.ok_or_else(|| io::Error::other("CMake is missing. Install it first"))?);
    }
    fs::create_dir_all(tools)?;
    let _installation = install::reserve(tools, id)?;
    let (folder, backup) = (tools.join(id), tools.join(format!("{id}.previous")));
    if folder.exists() && !folder.join(COMPLETE).is_file() {
        // An installation that was cut off.
        fs::remove_dir_all(&folder)?;
    }
    install::recover(&folder, &backup)?;
    if folder.exists() {
        fs::rename(&folder, &backup)?;
    }
    fs::create_dir(&folder)?;
    let steps = Steps {
        folder: &folder,
        python: &python,
        path: path(&needed)?,
    };
    let result = install(&steps).and_then(|()| fs::write(folder.join(COMPLETE), ""));
    if result.is_err() {
        fs::remove_dir_all(&folder).ok();
        if backup.exists() {
            fs::rename(&backup, &folder)?;
        }
    } else {
        fs::remove_dir_all(&backup).ok();
    }
    result.map(|()| folder)
}

/// Where the compilers of ESP-IDF go. Espressif's installer puts one more folder
/// with the name `tools` into this.
///
/// GCC for Windows takes no path with 260 letters, and writes the way to its C++
/// headers with many detours. For the ESP32-P4 only 15 letters are left for this
/// folder, less than any folder of a user has. Espressif uses `C:\Espressif`.
fn idf_tools(folder: &Path) -> PathBuf {
    if cfg!(not(windows)) {
        return folder.join("tools");
    }
    match env::var_os("BLINKWRIGHT_CONFIG") {
        Some(_) => folder.to_owned(),
        None => {
            let drive = env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
            format!(r"{drive}\bw-idf").into()
        }
    }
}

/// The folder of ESP-IDF's compilers, if it is not inside of `folder`.
pub(crate) fn separate_idf_tools(folder: &Path) -> Option<PathBuf> {
    let is_idf = folder.file_name().is_some_and(|name| name == IDF);
    let tools = idf_tools(folder);
    (is_idf && !tools.starts_with(folder) && tools.join(NOTE).is_file()).then_some(tools)
}

const NOTE: &str = "blinkwright.txt";

/// Everybody can change a new folder at the top of a drive, so this one gets
/// other rights before a program is in it.
fn prepare_idf_tools(folder: &Path) -> io::Result<()> {
    if folder.join(NOTE).is_file() {
        return Ok(());
    }
    fs::create_dir(folder).map_err(|why| {
        io::Error::other(format!(
            "The folder {} for the compilers of ESP-IDF cannot be created: {why}. If it is \
             there already, move it aside and try again",
            folder.display()
        ))
    })?;
    let user = |name| env::var(name).unwrap_or_default();
    let user = format!(r"{}\{}", user("USERDOMAIN"), user("USERNAME"));
    let system = ["*S-1-5-18", "*S-1-5-32-544"].map(String::from);
    let mut rights = crate::background("icacls");
    rights.arg(folder).args(["/inheritance:r", "/grant:r"]);
    rights.args(
        [user]
            .iter()
            .chain(&system)
            .map(|who| format!("{who}:(OI)(CI)F")),
    );
    let output = rights.output()?;
    if !output.status.success() {
        fs::remove_dir(folder).ok();
        return Err(io::Error::other(format!(
            "Windows does not protect the folder {} from other users: {}",
            folder.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let note = "The compilers of ESP-IDF, installed by Blinkwright. Windows needs a short path \
                here.\r\nRemove them in Blinkwright under Settings, Packages.\r\n";
    fs::write(folder.join(NOTE), note)
}

/// Whether GCC finds its own headers for all chips below this folder.
fn fits(folder: &Path) -> bool {
    folder.as_os_str().len() <= 15
}

struct Steps<'a> {
    folder: &'a Path,
    python: &'a Path,
    path: OsString,
}

impl Steps<'_> {
    /// Lets west get Zephyr with some of its modules. Then comes the compiler.
    fn workspace(
        &self,
        url: &str,
        release: &str,
        modules: &str,
        packages: &[&str],
        pins: Option<&Path>,
        progress: Progress<'_>,
    ) -> io::Result<()> {
        let folder = self.folder;
        let venv = folder.join(".venv");
        let own = scripts(&venv);
        let python = || self.command(&program(&own, "python"));
        let west = || {
            let mut west = python();
            west.args(["-m", "west"]);
            west
        };
        let shallow = "-o=--depth=1";
        let mut environment = self.command(self.python);
        environment.args(["-m", "venv"]).arg(&venv);
        let mut pip = python();
        let west_version = if let Some(path) = pins
            && fs::read_to_string(path)?
                .lines()
                .any(|pin| pin.starts_with("west=="))
        {
            "west"
        } else {
            WEST
        };
        pip.args(["-m", "pip", "install", "-q", west_version]);
        let mut init = west();
        init.args(["init", "-m", url, "--mr", release, shallow])
            .arg(".");
        let mut filter = west();
        filter.args(["config", "manifest.project-filter", "--", modules]);
        let mut update = west();
        update.args(["update", "--narrow", shallow]);
        let mut lists = python();
        lists.args(["-m", "pip", "install", "-q", west_version]);
        if let Some(path) = pins {
            pip.arg("-c").arg(path);
            lists.arg("-c").arg(path);
        }
        lists.args(packages.iter().flat_map(|list| ["-r", list]));
        self.run_all(
            [
                (environment, 5, 30),
                (pip, 10, 20),
                (init, 100, 400),
                (filter, 0, 0),
                (update, 235, 1200),
                (lists, 50, 150),
            ],
            0,
            &mut *progress,
        )?;
        let version = fs::read_to_string(folder.join("zephyr/SDK_VERSION"))?;
        self.compiler(version.trim(), 400 * MB, progress)
    }

    /// The compiler for Arm that this version of Zephyr was made for, as its
    /// makers publish it. `west sdk install` would take any that it finds on the
    /// computer, and tell every CMake of the user about it.
    fn compiler(&self, version: &str, mut done: u64, progress: Progress<'_>) -> io::Result<()> {
        let archives = zephyr_compilers::archives(version, env::consts::OS, env::consts::ARCH)?;
        for archive in archives {
            let package = self.folder.join(&archive.name);
            let most = 1 << 30;
            install::fetch_file(&archive.url, most, &archive.sha256, &package, |bytes| {
                progress(done + part(bytes, 90 * MB, 30 * MB))
            })?;
            done += 30 * MB;
            let folder = self.folder.join(&archive.to);
            fs::create_dir_all(&folder)?;
            let unpack = self.unpack(&package, &folder)?;
            self.run_all([(unpack, 20, 700)], done, &mut *progress)?;
            done += 20 * MB;
            fs::remove_file(package)?;
        }
        fs::remove_file(self.folder.join(UNPACKER)).ok();
        Ok(())
    }

    fn unpack(&self, package: &Path, folder: &Path) -> io::Result<Command> {
        if cfg!(not(windows)) {
            let mut tar = self.command(Path::new("tar"));
            tar.arg("-xf").arg(package).arg("-C").arg(folder);
            return Ok(tar);
        }
        // The `tar` of Windows fails at two files with Cyrillic names.
        let unpacker = self.folder.join(UNPACKER);
        if !unpacker.is_file() {
            let source = install::Download::file(UNPACKER_URL, UNPACKER_SIZE, UNPACKER_SHA256);
            install::fetch(&source, &unpacker, |_| true)?;
        }
        let mut target = OsString::from("-o");
        target.push(folder);
        let mut unpack = self.command(&unpacker);
        unpack.args(["x", "-y", "-bso0", "-bsp0"]).arg(target);
        unpack.arg(package);
        Ok(unpack)
    }

    fn idf(&self, progress: Progress<'_>) -> io::Result<()> {
        let tools = idf_tools(self.folder);
        if tools == self.folder && !fits(&tools) && !crate::long_paths_allowed() {
            return Err(io::Error::other(format!(
                "The path {} is too long for the compilers of ESP-IDF. Leave BLINKWRIGHT_CONFIG \
                 empty, or turn on long paths in Windows, and try again",
                tools.display()
            )));
        }
        if !tools.starts_with(self.folder) {
            prepare_idf_tools(&tools)?;
        }
        let source = install::Download::file(IDF_URL, IDF_SIZE, IDF_SHA256);
        let package = self.folder.join("esp-idf.zip.part");
        let unpacked = self.folder.join("unpacked");
        install::fetch(&source, &package, &mut *progress)?;
        fs::create_dir(&unpacked)?;
        install::unpack(&package, &unpacked)?;
        fs::remove_file(&package)?;
        let content = install::only_folder(&unpacked)?;
        let content = content.ok_or_else(|| io::Error::other("the package is not complete"))?;
        let idf = self.folder.join("esp-idf");
        fs::rename(content, &idf)?;
        fs::remove_dir(&unpacked)?;

        let program = |action: &[&str]| {
            let mut command = self.command(self.python);
            command
                .arg(idf.join("tools/idf_tools.py"))
                .arg("--non-interactive")
                .args(action)
                .env("IDF_PATH", &idf)
                .env("IDF_TOOLS_PATH", &tools);
            command
        };
        let steps = [
            (program(&["install", "--targets=all"]), 700, 3000),
            (program(&["install-python-env"]), 70, 200),
        ];
        self.run_all(steps, IDF_SIZE, progress)?;
        // The packages, which are unpacked now.
        fs::remove_dir_all(tools.join("dist")).ok();
        Ok(())
    }

    fn command(&self, program: &Path) -> Command {
        let mut command = crate::background(program);
        command
            .current_dir(self.folder)
            .env("PATH", &self.path)
            .env("PIP_DISABLE_PIP_VERSION_CHECK", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null());
        // They would lead to another installation.
        for name in [
            "PYTHONHOME",
            "PYTHONPATH",
            "VIRTUAL_ENV",
            "ZEPHYR_BASE",
            "ZEPHYR_SDK_INSTALL_DIR",
            "IDF_PYTHON_ENV_PATH",
            crate::frameworks::GIT_BASH,
        ] {
            command.env_remove(name);
        }
        command
    }

    /// Runs these commands with the number of megabytes that each gets in the
    /// progress, and about how many it brings to the disk.
    fn run_all<const N: usize>(
        &self,
        steps: [(Command, u64, u64); N],
        mut done: u64,
        progress: Progress<'_>,
    ) -> io::Result<()> {
        for (mut command, megabytes, brings) in steps {
            let mut growth = Growth::new(self.folder);
            run(&mut command, &self.folder.join("install.log"), || {
                progress(done + part(growth.look(), brings * MB, megabytes * MB))
            })?;
            done += megabytes * MB;
        }
        progress(done);
        fs::remove_file(self.folder.join("install.log")).ok();
        Ok(())
    }
}

/// How much a folder grew. The programs of the manufacturers do not tell how
/// far they are, and a single step of them can take many minutes.
struct Growth<'a> {
    folder: &'a Path,
    before: u64,
    now: u64,
    next: Instant,
}

impl<'a> Growth<'a> {
    fn new(folder: &'a Path) -> Self {
        let before = crate::packages::size(folder);
        Self {
            folder,
            before,
            now: before,
            next: Instant::now() + LOOK,
        }
    }

    fn look(&mut self) -> u64 {
        let start = Instant::now();
        if start >= self.next {
            // A step may also remove something, and nobody wants to go back.
            self.now = self.now.max(crate::packages::size(self.folder));
            // A folder with many files takes long, so look at it less often.
            self.next = Instant::now() + LOOK.max(start.elapsed() * 10);
        }
        self.now - self.before
    }
}

/// The part of `whole` for what came until now. Versions differ in their size,
/// so it only comes closer to the whole, and never stands still before.
fn part(grown: u64, expected: u64, whole: u64) -> u64 {
    let rest = expected / 4;
    match grown {
        0 => 0,
        _ => (whole as f64 * (grown as f64 / (grown + rest) as f64)) as u64,
    }
}

/// Runs a command to its end, or stops it with all that it has started.
pub(crate) fn run(
    command: &mut Command,
    log: &Path,
    mut go_on: impl FnMut() -> bool,
) -> io::Result<()> {
    let file = fs::File::create(log)?;
    crate::hide_console(command);
    crate::let_signals_through();
    let mut child = command.stdout(file.try_clone()?).stderr(file).spawn()?;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if !go_on() {
            stop(&mut child);
            child.kill().ok();
            child.wait().ok();
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        thread::sleep(CHECK);
    };
    if status.success() {
        return Ok(());
    }
    let text = fs::read(log)?;
    let text = String::from_utf8_lossy(&text);
    let lines: Vec<_> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let last = lines[lines.len().saturating_sub(4)..].join("\n");
    Err(io::Error::other(match last.is_empty() {
        true => format!("a step ended with {status}"),
        false => last,
    }))
}

/// Stops a process with all that it has started. They are in the group of
/// Blinkwright, so that Ctrl-C in a terminal reaches them too.
#[cfg(unix)]
fn stop(child: &mut Child) {
    let family = crate::process_family(child.id());
    let mut command = Command::new("kill");
    command.arg("-KILL").args(family.iter().map(u32::to_string));
    command.stdout(Stdio::null()).stderr(Stdio::null());
    command.status().ok();
}

#[cfg(windows)]
fn stop(child: &mut Child) {
    crate::end_tree(child).ok();
}

/// The search path, with the folders of these programs first.
fn path(programs: &[PathBuf]) -> io::Result<OsString> {
    let folders = programs.iter().filter_map(|program| program.parent());
    let folders = folders.map(Path::to_owned).chain(search_path());
    env::join_paths(folders).map_err(io::Error::other)
}

/// What the installation of Zephyr and ESP-IDF needs of the computer.
pub fn has_git() -> bool {
    git().is_ok()
}

/// Zephyr needs a newer Python than ESP-IDF.
pub fn has_python(is_zephyr: bool) -> bool {
    python(least_python(is_zephyr)).is_ok()
}

fn least_python(is_zephyr: bool) -> (u32, u32) {
    (3, if is_zephyr { 12 } else { 10 })
}

fn git() -> io::Result<PathBuf> {
    let mut folders = search_path();
    let git = folders.find_map(|folder| {
        let git = program(&folder, "git");
        git.is_file().then_some(git)
    });
    git.ok_or_else(|| {
        io::Error::other("Git is missing. Install it from https://git-scm.com and try again")
    })
}

/// A Python that is new enough. The newest one can come late in the search path.
fn python(least: (u32, u32)) -> io::Result<PathBuf> {
    let folders: Vec<_> = search_path().collect();
    let names = ["python3", "python"];
    let mut programs = names
        .iter()
        .flat_map(|name| folders.iter().map(|folder| program(folder, name)));
    let found = programs.find_map(|path| {
        let (version, real) = path.is_file().then(|| python_version(&path))??;
        (version >= least).then(|| if real.is_file() { real } else { path })
    });
    found.ok_or_else(|| {
        let (major, minor) = least;
        io::Error::other(format!(
            "Python {major}.{minor} or newer is missing. Install it from \
             https://www.python.org/downloads and try again"
        ))
    })
}

/// The version, and the program itself. In the search path of Windows is often
/// only a stand-in from the Microsoft Store, which sees some folders differently.
fn python_version(python: &Path) -> Option<((u32, u32), PathBuf)> {
    // Also tells whether it can make an environment, which Debian leaves out.
    let ask = "import sys, venv, ensurepip; print(*sys.version_info[:2], sys.executable)";
    let output = crate::background(python)
        .args(["-c", ask])
        // Otherwise a name with accents arrives in the letters of Windows.
        .env("PYTHONIOENCODING", "utf-8")
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let mut parts = text.trim().splitn(3, ' ');
    let mut number = || parts.next()?.parse().ok();
    let version = (number()?, number()?);
    Some((version, parts.next()?.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn the_folder_for_esp_idf_is_short_and_belongs_to_the_user() {
        assert!(fits(Path::new(r"C:\bw-idf")));
        assert!(!fits(Path::new(r"C:\Users\me\.blinkwright\esp-idf-6.1.1")));
        let folder = env::temp_dir().join(format!("blinkwright-rights-{}", std::process::id()));
        prepare_idf_tools(&folder).unwrap();
        prepare_idf_tools(&folder).unwrap();
        let rights = Command::new("icacls").arg(&folder).output().unwrap();
        let rights = String::from_utf8_lossy(&rights.stdout).into_owned();
        assert_eq!(rights.matches("(OI)(CI)(F)").count(), 3, "{rights}");
        fs::remove_file(folder.join(NOTE)).unwrap();
        // Without the note it belongs to somebody else.
        assert!(prepare_idf_tools(&folder).is_err());
        fs::remove_dir(folder).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn tells_why_a_step_failed_and_stops_all_of_it() {
        let log = env::temp_dir().join(format!("blinkwright-step-{}", std::process::id()));
        let shell = |text: &str| {
            let mut command = Command::new("sh");
            command.args(["-c", text]);
            command
        };
        assert!(run(&mut shell("echo fine"), &log, || true).is_ok());
        // The window installs from a thread that blocks signals.
        crate::signals::tests::block(&[libc::SIGUSR1]);
        assert!(run(&mut shell("kill -USR1 $$; exit 0"), &log, || true).is_err());
        let error = run(&mut shell("echo no space left; exit 3"), &log, || true);
        assert_eq!(error.unwrap_err().to_string(), "no space left");
        // The child of the shell must end too.
        let mark = log.with_extension("mark");
        let text = format!("(sleep 1; touch '{}') & wait", mark.display());
        let begin = std::time::Instant::now();
        let go_on = || begin.elapsed() < Duration::from_millis(300);
        let error = run(&mut shell(&text), &log, go_on).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        thread::sleep(Duration::from_millis(1500));
        assert!(!mark.exists());
        fs::remove_file(log).unwrap();
    }

    #[test]
    fn versions_are_checked_before_anything_is_downloaded() {
        for id in sdks() {
            check_sdk(&id).unwrap();
        }
        // Newest first, because the first one is offered to those who do not choose.
        for list in [&NORDIC_VERSIONS[..], &ZEPHYR_VERSIONS] {
            let numbers = |one: &&str| crate::workspaces::numbers(Path::new(one));
            assert!(list.iter().is_sorted_by(|a, b| numbers(a) > numbers(b)));
        }
        assert_eq!(ZEPHYR, format!("zephyr-{}", ZEPHYR_VERSIONS[0]));
        assert_eq!(series("ncs-3.4.3"), "ncs-3.4");
        let old = check_sdk("ncs-2.7.0").unwrap_err();
        assert!(old.contains("nRF Connect for Desktop"));
        let old = check_sdk("zephyr-3.7.2").unwrap_err();
        assert!(old.contains("from version 4.1.0"));
        for bad in [
            "",
            "ncs-3",
            "ncs-../x",
            "ncs-3.0.x",
            "zephyr-4.4.0; ls",
            "zephyr-+4.4.0",
            "3.4.3",
        ] {
            assert!(check_sdk(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn finds_all_versions_that_were_installed() {
        let tools = env::temp_dir().join(format!("blinkwright-versions-{}", std::process::id()));
        for name in [
            "zephyr-4.4.3",
            "zephyr-4.5.1",
            "zephyr-compilers-1.0.1",
            "ncs-2.9.2",
        ] {
            fs::create_dir_all(tools.join(name)).unwrap();
            fs::write(tools.join(name).join(COMPLETE), "").unwrap();
        }
        // Cut off.
        fs::create_dir(tools.join("zephyr-4.3.2")).unwrap();
        let names = |kind| {
            let found = installed_in(&tools, kind).into_iter();
            found
                .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(names("zephyr"), ["zephyr-4.5.1", "zephyr-4.4.3"]);
        assert_eq!(names("ncs"), ["ncs-2.9.2"]);
        fs::remove_dir_all(tools).unwrap();
    }

    /// Takes 3 GB on the disk: `cargo test -p tools -- --ignored installs_an_sdk`.
    /// `BLINKWRIGHT_SDK=zephyr-4.4.3` tries another one.
    #[test]
    #[ignore = "needs the internet"]
    fn installs_an_sdk() {
        let tools = env::temp_dir().join(format!("blinkwright-sdk-{}", std::process::id()));
        let own = format!("ncs-{}", NORDIC_VERSIONS[0]);
        let id = env::var("BLINKWRIGHT_SDK").unwrap_or(own);
        let folder = sdk_into(&tools, &id, |_| true).unwrap();
        let (kind, version) = check_sdk(&id).unwrap();
        let found = match kind {
            "ncs" => crate::nordic::version(&folder),
            _ => crate::zephyr_version(&folder),
        };
        assert_eq!(found.as_deref(), Some(version));
        if env::var_os("BLINKWRIGHT_KEEP").is_none() {
            fs::remove_dir_all(&tools).unwrap();
        }
    }

    /// Downloads 180 MB: `cargo test -p tools -- --ignored compiler_of_zephyr`.
    /// `BLINKWRIGHT_COMPILER=0.16.8` tries another one, such as the last one with
    /// other names and folders.
    #[test]
    #[ignore = "needs the internet"]
    fn installs_the_compiler_of_zephyr() {
        let version = env::var("BLINKWRIGHT_COMPILER").unwrap_or("1.0.1".into());
        let folder = env::temp_dir().join(format!("blinkwright-sdk-ng-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let steps = Steps {
            folder: &folder,
            python: Path::new("python3"),
            path: path(&[]).unwrap(),
        };
        let mut seen = 0;
        let mut progress = |bytes| {
            assert!(bytes >= seen);
            seen = bytes;
            true
        };
        steps.compiler(&version, 0, &mut progress).unwrap();
        assert_eq!(seen, 100 * MB);
        let left: Vec<_> = crate::children(&folder, "");
        let sdk = folder.join(format!("zephyr-sdk-{version}"));
        assert_eq!(left, std::slice::from_ref(&sdk));
        let found = fs::read_to_string(sdk.join("sdk_version")).unwrap();
        assert_eq!(found.trim(), version);
        let place = if version.starts_with("0.") { "" } else { "gnu" };
        let programs = sdk.join(place).join("arm-zephyr-eabi/bin");
        let gcc = program(&programs, "arm-zephyr-eabi-gcc");
        assert!(
            crate::background(gcc)
                .arg("--version")
                .status()
                .unwrap()
                .success()
        );
        fs::remove_dir_all(folder).unwrap();
    }

    /// Downloads 1.6 GB: `cargo test -p tools -- --ignored platforms`.
    #[test]
    #[ignore = "needs the internet"]
    fn installs_both_platforms() {
        let tools = env::temp_dir().join(format!("blinkwright-platforms-{}", std::process::id()));
        for tool in [Tool::Zephyr, Tool::EspIdf] {
            let mut seen = 0;
            let start = set_up(&tools, tool, |bytes| {
                assert!(bytes >= seen);
                seen = bytes;
                true
            });
            assert!(start.unwrap().is_file());
            // Together they need too much space.
            fs::remove_dir_all(&tools).unwrap();
        }
    }

    #[test]
    fn a_step_moves_while_its_folder_grows() {
        let folder = env::temp_dir().join(format!("blinkwright-growth-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("old"), vec![1; 100_000]).unwrap();
        let mut growth = Growth::new(&folder);
        growth.next = Instant::now();
        assert_eq!(growth.look(), 0);
        fs::write(folder.join("new"), vec![1; 300_000]).unwrap();
        growth.next = Instant::now();
        assert!(growth.look() >= 300_000);
        // Not back again.
        fs::remove_file(folder.join("new")).unwrap();
        growth.next = Instant::now();
        assert!(growth.look() >= 300_000);
        fs::remove_dir_all(&folder).unwrap();

        assert_eq!(part(0, 1200, 100), 0);
        assert!(part(300, 1200, 100) < part(600, 1200, 100));
        // Also a version that is much larger ends below the whole.
        assert!(part(5000, 1200, 100) < 100);
    }
}
