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
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use crate::{Tool, find, frameworks::scripts, install, program, search_path};

pub(crate) const ZEPHYR: &str = "zephyr-4.5.1";
pub(crate) const ZEPHYR_URL: &str = "https://github.com/zephyrproject-rtos/zephyr";
const ZEPHYR_RELEASE: &str = "v4.5.1";
/// What Nordic's chips need, and the parts that many programs use. The drivers
/// of other vendors are large. The documents tell how to add them.
const ZEPHYR_MODULES: &str = "-.*,+cmsis,+cmsis_6,+hal_nordic,+segger,+mcuboot,+littlefs,\
    +mbedtls,+tf-psa-crypto";

const NORDIC_URL: &str = "https://github.com/nrfconnect/sdk-nrf";
/// Zephyr is a module of Nordic's SDK. MCUboot and the cryptography are needed
/// for signed programs and Bluetooth.
const NORDIC_MODULES: &str = "-.*,+zephyr,+cmsis,+cmsis_6,+hal_nordic,+nrfxlib,+segger,+mcuboot,\
    +littlefs,+mbedtls,+oberon-psa-crypto,+tf-psa-crypto,+zcbor,+tinycrypt";

pub(crate) const IDF: &str = "esp-idf-6.1.1";
pub(crate) const IDF_URL: &str =
    "https://github.com/espressif/esp-idf/releases/download/v6.1.1/esp-idf-v6.1.1.zip";
const IDF_SIZE: u64 = 327_907_855;
const IDF_SHA256: &str = "07572e75dd4ea96aea493af1614f3314ea90c5e205259b485d2c809e8d45986d";

/// Written last. A folder without it was cut off.
const COMPLETE: &str = "blinkwright-complete";
const CHECK: Duration = Duration::from_millis(100);
const MB: u64 = 1_000_000;

/// Gets the bytes so far, and answers whether to go on.
type Progress<'a> = &'a mut dyn FnMut(u64) -> bool;

/// About what is downloaded. The parts are chosen by the programs of the
/// platform, so the exact size is not known before.
pub(crate) const ZEPHYR_SIZE: u64 = 500 * MB;
pub(crate) const IDF_TOTAL: u64 = 1_100 * MB;

/// The folder of an installation by Blinkwright.
pub(crate) fn own(id: &str) -> Option<PathBuf> {
    let folder = install::tools_folder()?.join(id);
    folder.join(COMPLETE).is_file().then_some(folder)
}

/// Whether nothing of a package is missing. Others are put in place at once.
pub(crate) fn is_finished(folder: &Path, kind: &str) -> bool {
    !["ncs", "zephyr", "esp-idf"].contains(&kind) || folder.join(COMPLETE).is_file()
}

/// The versions of Nordic's SDK that Blinkwright installed, the newest first.
pub(crate) fn nordic() -> Vec<PathBuf> {
    let tools = install::tools_folder();
    let folders = tools.map_or_else(Vec::new, |tools| crate::children(&tools, "ncs-"));
    let mut folders: Vec<_> = folders
        .into_iter()
        .filter(|folder| folder.join(COMPLETE).is_file())
        .collect();
    folders.sort_by_key(|folder| std::cmp::Reverse(crate::workspaces::numbers(folder)));
    folders
}

pub(crate) fn own_idf() -> Option<(PathBuf, PathBuf)> {
    let folder = own(IDF)?;
    Some((folder.join("esp-idf"), folder.join("tools")))
}

pub(crate) fn set_up(
    tools: &Path,
    tool: Tool,
    mut progress: impl FnMut(u64) -> bool,
) -> io::Result<PathBuf> {
    let folder = match tool {
        Tool::Zephyr => complete(tools, ZEPHYR, true, |steps| steps.zephyr(&mut progress)),
        _ => complete(tools, IDF, false, |steps| steps.idf(&mut progress)),
    };
    Ok(folder?.join(tool.programs()[0]))
}

/// Versions of the nRF Connect SDK to choose from: the last of each series.
pub const NORDIC_VERSIONS: [&str; 7] = [
    "3.4.3", "3.3.5", "3.2.6", "3.1.1", "3.0.2", "2.9.2", "2.8.0",
];
/// What `progress` counts to for one of them. Its steps have no exact size.
pub const NORDIC_SIZE: u64 = 500 * MB;
/// What 3.4.3 took on the disk.
pub const NORDIC_ON_DISK: &str = "3 GB";

/// Installs a version of the nRF Connect SDK beside the others, and gives its
/// folder.
pub fn install_nordic(version: &str, progress: impl FnMut(u64) -> bool) -> io::Result<PathBuf> {
    let tools = install::tools_folder();
    let tools = tools.ok_or_else(|| io::Error::other("there is no settings folder"))?;
    nordic_into(&tools, version, progress)
}

fn nordic_into(
    tools: &Path,
    version: &str,
    mut progress: impl FnMut(u64) -> bool,
) -> io::Result<PathBuf> {
    check_nordic(version).map_err(io::Error::other)?;
    let id = format!("ncs-{version}");
    complete(tools, &id, true, |steps| {
        steps.nordic(version, &mut progress)
    })
}

/// The version becomes part of a path and of a command.
pub fn check_nordic(version: &str) -> Result<(), String> {
    let numbers: Vec<Option<u32>> = version.split('.').map(|part| part.parse().ok()).collect();
    match numbers[..] {
        [Some(major), Some(minor), Some(_)] if (major, minor) >= (2, 8) => Ok(()),
        [Some(_), Some(_), Some(_)] => Err(format!(
            "Blinkwright installs the nRF Connect SDK from version 2.8.0 on. Install {version} with \
             Nordic's nRF Connect for Desktop. Blinkwright finds it by itself"
        )),
        _ => Err("Write the version with three numbers, such as 2.9.2".into()),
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

struct Steps<'a> {
    folder: &'a Path,
    python: &'a Path,
    path: OsString,
}

impl Steps<'_> {
    fn zephyr(&self, progress: Progress<'_>) -> io::Result<()> {
        self.workspace(
            ZEPHYR_URL,
            ZEPHYR_RELEASE,
            ZEPHYR_MODULES,
            progress,
            |west| {
                let mut packages = west();
                packages.args(["packages", "pip", "--install", "--", "-q"]);
                packages
            },
        )
    }

    fn nordic(&self, version: &str, progress: Progress<'_>) -> io::Result<()> {
        let release = format!("v{version}");
        self.workspace(NORDIC_URL, &release, NORDIC_MODULES, progress, |_| {
            // `west packages` of Nordic's older versions does not know these.
            let mut pip = self.command(&program(&scripts(&self.folder.join(".venv")), "python"));
            pip.args(["-m", "pip", "install", "-q"]);
            for list in [
                "zephyr/scripts/requirements-base.txt",
                "nrf/scripts/requirements-build.txt",
                "bootloader/mcuboot/scripts/requirements.txt",
            ] {
                pip.args(["-r", list]);
            }
            pip
        })
    }

    /// Lets west get Zephyr with some of its modules, and the compiler for Arm.
    fn workspace(
        &self,
        url: &str,
        release: &str,
        modules: &str,
        progress: Progress<'_>,
        packages: impl FnOnce(&dyn Fn() -> Command) -> Command,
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
        // West makes the SDK known to every CMake of the user, by a file in the
        // home folder. Blinkwright names the SDK itself.
        let home = folder.join("home");
        fs::create_dir(&home)?;
        let shallow = "-o=--depth=1";
        let mut environment = self.command(self.python);
        environment.args(["-m", "venv"]).arg(&venv);
        let mut pip = python();
        pip.args(["-m", "pip", "install", "-q", "west"]);
        let mut init = west();
        init.args(["init", "-m", url, "--mr", release, shallow])
            .arg(".");
        let mut filter = west();
        filter.args(["config", "manifest.project-filter", "--", modules]);
        let mut update = west();
        update.args(["update", "--narrow", shallow]);
        self.run_all(
            [
                (environment, 5),
                (pip, 10),
                (init, 150),
                (filter, 0),
                (update, 45),
                (packages(&west), 190),
            ],
            0,
            &mut *progress,
        )?;
        // The compiler that this version of Zephyr was made for.
        let version = fs::read_to_string(folder.join("zephyr/SDK_VERSION"))?;
        let sdk = folder.join(format!("zephyr-sdk-{}", version.trim()));
        let mut compiler = west();
        compiler
            .args(["sdk", "install", "-t", "arm-zephyr-eabi", "-H", "-d"])
            .arg(&sdk)
            .env("HOME", &home);
        self.run_all([(compiler, 100)], 400 * MB, progress)?;
        fs::remove_dir_all(home).ok();
        let is_there = sdk.join("sdk_version").is_file();
        is_there.then_some(()).ok_or_else(|| {
            io::Error::other("Zephyr's program did not install the compiler. Try again")
        })
    }

    fn idf(&self, progress: Progress<'_>) -> io::Result<()> {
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

        let tools = self.folder.join("tools");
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
            (program(&["install", "--targets=all"]), 700),
            (program(&["install-python-env"]), 70),
        ];
        self.run_all(steps, IDF_SIZE, progress)?;
        // The packages, which are unpacked now.
        fs::remove_dir_all(tools.join("dist")).ok();
        Ok(())
    }

    fn command(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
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
        ] {
            command.env_remove(name);
        }
        command
    }

    /// Runs these commands with the number of megabytes that each gets.
    fn run_all<const N: usize>(
        &self,
        steps: [(Command, u64); N],
        mut done: u64,
        progress: Progress<'_>,
    ) -> io::Result<()> {
        for (mut command, megabytes) in steps {
            run(&mut command, &self.folder.join("install.log"), || {
                progress(done)
            })?;
            done += megabytes * MB;
        }
        progress(done);
        fs::remove_file(self.folder.join("install.log")).ok();
        Ok(())
    }
}

/// Runs a command to its end, or stops it with all that it has started.
pub(crate) fn run(
    command: &mut Command,
    log: &Path,
    mut go_on: impl FnMut() -> bool,
) -> io::Result<()> {
    let file = fs::File::create(log)?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.stdout(file.try_clone()?).stderr(file).spawn()?;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if !go_on() {
            stop(child.id());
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
fn stop(id: u32) {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("taskkill");
        command.args(["/T", "/F", "/PID", &id.to_string()]);
        command
    } else {
        let mut command = Command::new("kill");
        command.arg("-KILL").args(family(id));
        command
    };
    command.stdout(Stdio::null()).stderr(Stdio::null());
    command.status().ok();
}

/// The process and all below it.
fn family(id: u32) -> Vec<String> {
    let mut found = vec![id.to_string()];
    let list = Command::new("ps").args(["-A", "-o", "pid=,ppid="]).output();
    let list = list.map_or_else(|_| Vec::new(), |list| list.stdout);
    let list = String::from_utf8_lossy(&list);
    let mut next = 0;
    while let Some(parent) = found.get(next).cloned() {
        let pairs = list.lines().filter_map(|line| line.trim().split_once(' '));
        let children = pairs.filter(|(_, above)| above.trim() == parent);
        found.extend(children.map(|(child, _)| child.to_owned()));
        next += 1;
    }
    found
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
    let found = programs.find(|path| {
        path.is_file() && python_version(path).is_some_and(|version| version >= least)
    });
    found.ok_or_else(|| {
        let (major, minor) = least;
        io::Error::other(format!(
            "Python {major}.{minor} or newer is missing. Install it from \
             https://www.python.org/downloads and try again"
        ))
    })
}

fn python_version(python: &Path) -> Option<(u32, u32)> {
    // Also tells whether it can make an environment, which Debian leaves out.
    let ask = "import sys, venv, ensurepip; print(*sys.version_info[:2])";
    let output = Command::new(python).args(["-c", ask]).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let mut numbers = text.split_whitespace().map(|number| number.parse().ok());
    Some((numbers.next()??, numbers.next()??))
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn nordic_versions_are_checked_before_anything_is_downloaded() {
        for version in NORDIC_VERSIONS {
            check_nordic(version).unwrap();
        }
        assert!(
            check_nordic("2.7.0")
                .unwrap_err()
                .contains("nRF Connect for Desktop")
        );
        for bad in ["", "3", "../x", "3.0.x", "3.0.0; ls"] {
            assert!(check_nordic(bad).is_err(), "{bad}");
        }
    }

    /// Takes 3 GB on the disk: `cargo test -p tools -- --ignored installs_nordic`.
    #[test]
    #[ignore = "needs the internet"]
    fn installs_nordics_sdk() {
        let tools = env::temp_dir().join(format!("blinkwright-nordic-{}", std::process::id()));
        let version = env::var("BLINKWRIGHT_NORDIC").unwrap_or(NORDIC_VERSIONS[0].into());
        let folder = nordic_into(&tools, &version, |_| true).unwrap();
        assert_eq!(crate::nordic::version(&folder).as_deref(), Some(&*version));
        if env::var_os("BLINKWRIGHT_KEEP").is_none() {
            fs::remove_dir_all(&tools).unwrap();
        }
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
}
