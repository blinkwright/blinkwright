//! What only Linux needs: libraries of the system for Espressif's emulators,
//! and rules that let the user reach debug probes. Both need the password of
//! an administrator. The system asks for it, and Blinkwright never sees it.

use std::{
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::{EspIdf, Tool, esp_idf, install, is_in_path, platforms};

pub(crate) const RULES: &str = "70-blinkwright-probes.rules";
const RULES_TEXT: &str = include_str!("../../../assets/linux/70-blinkwright-probes.rules");
/// Where the system keeps such rules, those of the user first.
const RULES_FOLDERS: [&str; 3] = [
    "/etc/udev/rules.d",
    "/usr/lib/udev/rules.d",
    "/lib/udev/rules.d",
];
/// The rules come through the input, so that no other program can change them
/// after the user has given the password.
const WRITE_RULES: &str = "install -m 644 /dev/stdin \
    /etc/udev/rules.d/70-blinkwright-probes.rules \
    && udevadm control --reload-rules && udevadm trigger";

pub(crate) const EMULATORS: [&str; 2] = ["qemu-system-riscv32", "qemu-system-xtensa"];
/// Libraries of the emulators, with their packages in Debian and Ubuntu.
const LIBRARIES: [(&str, &str); 4] = [
    ("libSDL2-2.0.so.0", "libsdl2-2.0-0"),
    ("libslirp.so.0", "libslirp0"),
    ("libpixman-1.so.0", "libpixman-1-0"),
    ("libgcrypt.so.20", "libgcrypt20"),
];

/// Where Debian and Ubuntu write down the files of each installed package.
const PACKAGE_LISTS: &str = "/var/lib/dpkg/info";

/// The folder with STM32CubeProgrammer, if it was installed as a package. ST
/// has one for Linux on Arm, and does not document where it puts the program.
pub(crate) fn programmer_of_system() -> Option<PathBuf> {
    cfg!(target_os = "linux").then(|| programmer_in(Path::new(PACKAGE_LISTS)))?
}

fn programmer_in(lists: &Path) -> Option<PathBuf> {
    let mut lists = crate::children(lists, "stm32cubeprog").into_iter();
    lists.find_map(|list| {
        let is_list = list.extension().is_some_and(|kind| kind == "list");
        let text = fs::read_to_string(list).ok().filter(|_| is_list)?;
        let mut files = text.lines().map(Path::new);
        let program = files.find(|file| file.ends_with("STM32_Programmer_CLI"))?;
        Some(program.parent()?.to_owned())
    })
}

/// The rules of Blinkwright, if they are installed and not of an older version.
pub(crate) fn rules() -> Option<PathBuf> {
    rules_in(&RULES_FOLDERS.map(PathBuf::from))
}

/// The system reads only the first of several files with the same name, so an
/// old one of the user hides that of the package.
fn rules_in(folders: &[PathBuf]) -> Option<PathBuf> {
    let mut places = folders.iter().map(|at| at.join(RULES));
    let path = places.find(|path| path.is_file())?;
    let is_current = fs::read_to_string(&path).is_ok_and(|text| text == RULES_TEXT);
    is_current.then_some(path)
}

/// Whether nothing on this computer gives the user the right to use probes of
/// this USB vendor, such as `0483`. Other programs bring such rules too.
pub fn needs_probe_rules(vendor: &str) -> bool {
    let folders = RULES_FOLDERS.map(PathBuf::from);
    cfg!(target_os = "linux") && !names_vendor(&folders, vendor)
}

fn names_vendor(folders: &[PathBuf], vendor: &str) -> bool {
    let files = folders.iter().filter_map(|at| fs::read_dir(at).ok());
    let mut files = files.flatten().flatten();
    files.any(|file| fs::read_to_string(file.path()).is_ok_and(|text| gives_rights(&text, vendor)))
}

/// The files of a system name many vendors for other reasons.
fn gives_rights(rules: &str, vendor: &str) -> bool {
    let vendor = format!("idVendor}}==\"{vendor}\"");
    let mut lines = rules.lines().map(str::trim_start);
    lines.any(|line| {
        let gives = line.contains("uaccess") || line.contains("MODE");
        !line.starts_with('#') && line.contains(&vendor) && gives
    })
}

/// One of Espressif's emulators, if both of them can start.
pub(crate) fn emulator() -> Option<PathBuf> {
    let [first, second] = EMULATORS.map(|name| esp_idf()?.program(name));
    second.and(first).filter(|_| has_emulator_libraries())
}

pub fn has_emulator_libraries() -> bool {
    !cfg!(target_os = "linux") || missing_packages(&libraries()).is_empty()
}

/// All libraries that this system finds. Empty if it cannot tell.
fn libraries() -> String {
    let list = Command::new("/sbin/ldconfig").arg("-p").output();
    let list = list.map_or_else(|_| Vec::new(), |list| list.stdout);
    String::from_utf8_lossy(&list).into_owned()
}

fn missing_packages(libraries: &str) -> Vec<&'static str> {
    if libraries.is_empty() {
        return Vec::new();
    }
    let is_there = |library: &str| {
        let mut lines = libraries.lines().map(str::trim_start);
        lines.any(|line| line.split(' ').next() == Some(library))
    };
    let missing = LIBRARIES.iter().filter(|(library, _)| !is_there(library));
    missing.map(|(_, package)| *package).collect()
}

pub(crate) fn install_rules() -> io::Result<PathBuf> {
    as_administrator(&["/bin/sh", "-c", WRITE_RULES], RULES_TEXT.as_bytes())?;
    rules().ok_or_else(|| io::Error::other("the rules are not where they should be. Try again"))
}

/// The clangd project has no package for Linux on Arm.
pub(crate) fn install_clangd() -> io::Result<PathBuf> {
    if !is_in_path("apt-get") {
        return Err(io::Error::other(
            "install clangd with the package manager of your Linux, and search again",
        ));
    }
    as_administrator(&["apt-get", "install", "-y", "-q", "clangd"], b"")?;
    crate::find(Tool::Clangd, None)
        .ok_or_else(|| io::Error::other("it is not where it should be. Search again"))
}

/// First the libraries, because Espressif's program deletes an emulator that
/// does not start.
pub(crate) fn install_emulator(
    tools: &Path,
    mut progress: impl FnMut(u64) -> bool,
) -> io::Result<PathBuf> {
    let idf = esp_idf().ok_or_else(|| {
        io::Error::other("it comes from ESP-IDF, which is missing. Install ESP-IDF first")
    })?;
    fs::create_dir_all(tools)?;
    let _installation = install::reserve(tools, "esp-emulator")?;
    let packages = missing_packages(&libraries());
    if !packages.is_empty() {
        install_packages(&packages)?;
    }
    if EMULATORS.iter().any(|name| idf.program(name).is_none()) {
        download_emulators(&idf, tools, || progress(0))?;
    }
    emulator().ok_or_else(|| io::Error::other("the emulator is not complete. Try again"))
}

fn download_emulators(idf: &EspIdf, tools: &Path, go_on: impl FnMut() -> bool) -> io::Result<()> {
    let log = tools.join("esp-emulator.log");
    let mut command = idf.install_tools(&["qemu-riscv32", "qemu-xtensa"])?;
    platforms::run(&mut command, &log, go_on)?;
    if idf.tools.starts_with(tools) {
        // The packages, which are unpacked now.
        fs::remove_dir_all(idf.tools.join("dist")).ok();
    }
    fs::remove_file(log)
}

fn install_packages(packages: &[&str]) -> io::Result<()> {
    if !is_in_path("apt-get") {
        let names: Vec<_> = LIBRARIES.iter().map(|(library, _)| *library).collect();
        return Err(io::Error::other(format!(
            "it needs these libraries: {}. Install SDL2 and libslirp with the package manager of \
             your Linux, and try again",
            names.join(", ")
        )));
    }
    let mut arguments = vec!["apt-get", "install", "-y", "-q"];
    arguments.extend(packages);
    as_administrator(&arguments, b"")
}

/// Takes the package from its input into a folder that only the administrator
/// can change, and compares it there. A file of the user could be exchanged
/// after the password was given.
const INSTALL_PACKAGE: &str = r#"set -eu
export PATH=/usr/sbin:/usr/bin:/sbin:/bin DEBIAN_FRONTEND=noninteractive
folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT
cat > "$folder/package.deb"
echo "$1  $folder/package.deb" | sha256sum --check --status || {
    echo "the package is not complete, so nothing was changed" >&2
    exit 1
}
chmod 755 "$folder"
chmod 644 "$folder/package.deb"
apt-get install -y -q "$folder/package.deb"
"#;

/// Installs a package for Debian and Ubuntu with this checksum.
pub fn install_system_package(content: &[u8], sha256: &str) -> io::Result<()> {
    let arguments = ["/bin/sh", "-c", INSTALL_PACKAGE, "sh", sha256];
    as_administrator(&arguments, content)
}

/// The system shows this command and asks for the password.
fn as_administrator(arguments: &[&str], input: &[u8]) -> io::Result<()> {
    let child = Command::new("pkexec")
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = child.map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => io::Error::other(
            "this Linux has no `pkexec`, which asks for the password. Install the package polkit, \
             and try again",
        ),
        _ => error,
    })?;
    if let Some(mut pipe) = child.stdin.take() {
        // Nobody reads it if the user refuses.
        pipe.write_all(input).ok();
    }
    let output = child.wait_with_output()?;
    let text = String::from_utf8_lossy(&output.stderr);
    match refusal(output.status.code(), &text) {
        None => Ok(()),
        Some(why) => Err(io::Error::other(why)),
    }
}

fn refusal(code: Option<i32>, text: &str) -> Option<String> {
    let lines: Vec<_> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    match code {
        Some(0) => None,
        Some(126) => Some("the password was not given, so nothing was changed".into()),
        Some(127) => Some(
            "Linux did not allow it. It needs the password of an administrator, and a desktop or a \
             terminal to ask for it"
                .into(),
        ),
        _ if lines.is_empty() => Some("the system did not say why it failed. Try again".into()),
        _ => Some(lines[lines.len().saturating_sub(3)..].join("\n")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_only_the_packages_that_are_missing() {
        let all = "\tlibslirp.so.0 (libc6,x86-64) => /lib/libslirp.so.0\n\
                   \tlibpixman-1.so.0 (libc6,x86-64) => /lib/libpixman-1.so.0\n\
                   \tlibgcrypt.so.20 (libc6,x86-64) => /lib/libgcrypt.so.20\n";
        assert_eq!(missing_packages(all), ["libsdl2-2.0-0"]);
        let other = all.replace("libslirp.so.0 ", "libslirp.so.01 ");
        assert_eq!(missing_packages(&other), ["libsdl2-2.0-0", "libslirp0"]);
        // A system that does not tell is not asked for a password.
        assert!(missing_packages("").is_empty());
    }

    /// Windows has no files with a colon in their name.
    #[cfg(unix)]
    #[test]
    fn finds_the_programmer_in_the_package_of_st() {
        let name = format!("blinkwright-dpkg-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(programmer_in(&folder), None);
        let files = "/.\n/opt/st\n/opt/st/bin/STM32_Programmer_CLI\n/opt/st/lib/a.so\n";
        fs::write(folder.join("stm32cubeprogrammer.md5sums"), files).unwrap();
        fs::write(folder.join("other.list"), files).unwrap();
        assert_eq!(programmer_in(&folder), None);
        fs::write(folder.join("stm32cubeprogrammer:arm64.list"), files).unwrap();
        assert_eq!(programmer_in(&folder), Some("/opt/st/bin".into()));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn sees_rules_of_other_programs() {
        let st = "SUBSYSTEMS==\"usb\", ATTRS{idVendor}==\"0483\", MODE=\"0666\"\n";
        assert!(gives_rights(st, "0483"));
        assert!(!gives_rights(st, "303a"));
        assert!(!gives_rights(&format!("# {st}"), "0483"));
        assert!(!gives_rights(
            "ATTRS{idVendor}==\"0483\", ENV{X}=\"1\"",
            "0483"
        ));
        for vendor in ["0483", "303a", "0403"] {
            assert!(gives_rights(RULES_TEXT, vendor), "{vendor}");
        }
    }

    #[test]
    fn tells_why_the_administrator_did_not_help() {
        assert_eq!(refusal(Some(0), "a warning"), None);
        assert!(refusal(Some(126), "").unwrap().contains("password"));
        assert!(refusal(Some(127), "").unwrap().contains("administrator"));
        assert_eq!(refusal(Some(100), "a\nb\n\nc\nd").unwrap(), "b\nc\nd");
        assert!(refusal(None, "").is_some());
    }

    #[test]
    fn old_rules_hide_those_of_the_package() {
        let name = format!("blinkwright-rules-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let folders = ["etc", "lib"].map(|at| folder.join(at));
        for at in &folders {
            fs::create_dir_all(at).unwrap();
        }
        let [own, package] = folders.each_ref().map(|at| at.join(RULES));
        fs::write(&package, RULES_TEXT).unwrap();
        assert_eq!(rules_in(&folders), Some(package));
        fs::write(&own, "# old").unwrap();
        assert_eq!(rules_in(&folders), None);
        fs::write(&own, RULES_TEXT).unwrap();
        assert_eq!(rules_in(&folders), Some(own));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_command_writes_the_file_that_is_looked_for() {
        assert!(WRITE_RULES.contains(&format!("{}/{RULES}", RULES_FOLDERS[0])));
    }
}
