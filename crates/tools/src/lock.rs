//! An opt-in build environment. A project can select an installed copy by
//! identity, never supply a path to a program or an installation command.
pub(crate) mod offline;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use crate::{Environment, Tool, choice, find, installed, program, tools_folder, version};

pub const FILE: &str = "blinkwright.lock";
const FORMAT: u32 = 1;
const LIMIT: u64 = 512 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    format: u32,
    host: String,
    pub tools: Vec<Entry>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub tool: Tool,
    pub version: String,
    sha256: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    python: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    package: Option<String>,
}

#[derive(Default)]
pub struct Resolved(Vec<(Tool, PathBuf)>);

fn host() -> String {
    format!("{}-{}", env::consts::OS, env::consts::ARCH)
}

fn invalid(reason: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!(
        "{FILE}: {reason}. Check the file or restore the original from version control."
    ))
}

pub fn read(folder: &Path) -> io::Result<Option<Lock>> {
    let path = folder.join(FILE);
    match fs::symlink_metadata(&path) {
        Err(why) if why.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(why) => return Err(why),
        Ok(metadata) if !metadata.is_file() || metadata.len() > LIMIT => {
            return Err(invalid("expected a regular file of at most 512 KiB"));
        }
        Ok(_) => {}
    }
    let mut text = String::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_string(&mut text)
        .map_err(invalid)?;
    if text.len() as u64 > LIMIT {
        return Err(invalid("too large"));
    }
    let lock: Lock = toml::from_str(&text).map_err(invalid)?;
    lock.validate()?;
    Ok(Some(lock))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn digest(file: &Path) -> io::Result<String> {
    let mut hash = Sha256::new();
    let mut input = fs::File::open(file)?;
    let mut buffer = vec![0; 65536];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(hex(&hash.finalize()))
}

fn supported(tool: Tool) -> bool {
    matches!(
        tool,
        Tool::Compiler
            | Tool::Llvm
            | Tool::Cmake
            | Tool::Ninja
            | Tool::Zephyr
            | Tool::ZephyrCompilers
            | Tool::EspIdf
            | Tool::PicoSdk
            | Tool::PicoTools
    )
}

fn candidates(folder: &Path, tool: Tool, compiler: Option<&Path>) -> Vec<PathBuf> {
    if tool == Tool::Zephyr {
        return crate::zephyr_workspace(folder)
            .map(|root| root.join("zephyr/VERSION"))
            .into_iter()
            .collect();
    }
    if tool == Tool::Llvm
        && let Some(root) = env::var_os(crate::LLVM_VARIABLE)
    {
        return vec![program(Path::new(&root), "clang")];
    }
    let configured = if tool == Tool::Compiler {
        compiler
    } else {
        None
    };
    let configured = configured.map(Path::to_owned);
    let first = configured.or_else(|| find(tool, None));
    let mut paths: Vec<_> = first.into_iter().collect();
    for file in installed(tool) {
        if !paths.contains(&file) {
            paths.push(file);
        }
    }
    paths
}

/// Whether a build runs the file that stands for this tool. For the others, it
/// only shows the version.
fn starts(tool: Tool) -> bool {
    matches!(
        tool,
        Tool::Compiler | Tool::Llvm | Tool::Cmake | Tool::Ninja | Tool::PicoTools
    )
}

fn valid_pin(pin: &str) -> bool {
    let Some((name, version)) = pin.split_once("==") else {
        return false;
    };
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && !version.is_empty()
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-+_!".contains(&b))
}

/// Pip receives only literal constraints for dependencies the SDK already requests.
pub(crate) fn constraints(folder: &Path, id: &str) -> io::Result<Option<tempfile::NamedTempFile>> {
    let Some(lock) = read(folder)? else {
        return Ok(None);
    };
    let Some(sdk) = lock
        .tools
        .into_iter()
        .find(|e| e.tool == Tool::Zephyr && e.version == id)
    else {
        return Ok(None);
    };
    let mut pins = sdk.python;
    pins.retain(|p| !p.starts_with("python=="));
    if pins.is_empty() {
        return Ok(None);
    }
    let file = tempfile::NamedTempFile::new()?;
    fs::write(file.path(), pins.join("\n"))?;
    Ok(Some(file))
}

fn environment_packages(root: &Path) -> io::Result<Vec<String>> {
    let mut packages = Vec::new();
    let config = fs::read_to_string(root.join("pyvenv.cfg"))?;
    if let Some(value) = config
        .lines()
        .find_map(|line| line.strip_prefix("version = "))
    {
        packages.push(format!("python=={value}"));
    }
    let lib = root.join(if cfg!(windows) { "Lib" } else { "lib" });
    let places = if cfg!(windows) {
        vec![lib]
    } else {
        crate::children(&lib, "python")
    };
    for place in places {
        for entry in fs::read_dir(place.join("site-packages"))? {
            let name = entry?.file_name();
            if let Some((package, version)) = name
                .to_string_lossy()
                .strip_suffix(".dist-info")
                .and_then(|s| s.rsplit_once('-'))
            {
                packages.push(format!("{package}=={version}"));
            }
        }
    }
    packages.sort();
    Ok(packages)
}

fn compiler_files(sdk: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for target in ["arm-zephyr-eabi", "riscv64-zephyr-elf"] {
        for root in [sdk.to_owned(), sdk.join("gnu")] {
            let gcc = program(&root.join(target).join("bin"), &format!("{target}-gcc"));
            if gcc.is_file() {
                files.push(gcc);
            }
        }
    }
    files
}

fn sdk_files(tool: Tool, file: &Path) -> io::Result<(Vec<PathBuf>, Vec<String>)> {
    let mut files = vec![file.to_owned()];
    let mut python = Vec::new();
    let folder = file
        .parent()
        .ok_or_else(|| invalid("missing tool folder"))?;
    match tool {
        Tool::Zephyr => {
            let root = folder
                .parent()
                .ok_or_else(|| invalid("missing workspace"))?;
            for name in [
                "zephyr/west.yml",
                "zephyr/SDK_VERSION",
                "nrf/west.yml",
                "nrf/VERSION",
                ".west/config",
            ] {
                let path = root.join(name);
                if path.try_exists()? {
                    files.push(path);
                }
            }
            for sdk in crate::children(root, "zephyr-sdk-") {
                files.extend(compiler_files(&sdk));
            }
            if let Some(venv) = [root.join(".venv"), folder.join(".venv")]
                .into_iter()
                .find(|p| p.join("pyvenv.cfg").is_file())
            {
                files.push(program(&crate::frameworks::scripts(&venv), "python"));
                python = environment_packages(&venv)?;
            }
        }
        Tool::EspIdf => {
            let root = folder.parent().ok_or_else(|| invalid("missing ESP-IDF"))?;
            files.push(root.join("components/esp_common/include/esp_idf_version.h"));
            files.push(folder.join("tools.json"));
            files.push(folder.join("idf_tools.py"));
            let idf = crate::esp_idfs()
                .into_iter()
                .chain(crate::esp_idf())
                .find(|idf| idf.folder == root)
                .ok_or_else(|| invalid("missing ESP-IDF environment"))?;
            let interpreter = idf
                .python()
                .ok_or_else(|| invalid("missing ESP-IDF Python"))?;
            if let Some(venv) = interpreter.parent().and_then(Path::parent) {
                python = environment_packages(venv)?;
            }
            files.push(interpreter);
            for bin in idf.compilers() {
                for name in ["riscv32-esp-elf-gcc", "xtensa-esp-elf-gcc"] {
                    let gcc = program(&bin, name);
                    if gcc.is_file() {
                        files.push(gcc);
                    }
                }
            }
        }
        Tool::ZephyrCompilers => files.extend(compiler_files(folder)),
        Tool::PicoSdk => files.push(folder.join("pico_sdk_version.cmake")),
        _ => {}
    }
    Ok((files, python))
}

fn identity(tool: Tool, file: &Path) -> io::Result<(String, Vec<String>)> {
    let (files, python) = sdk_files(tool, file)?;
    if files.len() == 1 {
        return Ok((digest(file)?, python));
    }
    let mut hash = Sha256::new();
    for path in files {
        hash.update(digest(&path)?);
    }
    Ok((hex(&hash.finalize()), python))
}

fn python_difference(expected: &[String], actual: &[String]) -> Option<String> {
    let present: HashSet<_> = actual.iter().collect();
    if let Some(pin) = expected.iter().find(|p| !present.contains(p)) {
        return Some(format!("Missing {pin}."));
    }
    let wanted: HashSet<_> = expected.iter().collect();
    actual
        .iter()
        .find(|p| !wanted.contains(p))
        .map(|pin| format!("Unexpected {pin}."))
}

impl Lock {
    fn validate(&self) -> io::Result<()> {
        if self.format != FORMAT || self.tools.is_empty() {
            return Err(invalid("unknown format or empty list"));
        }
        if self.host != host() {
            return Err(invalid(format!("this set of tools needs {}", self.host)));
        }
        let mut seen = HashSet::new();
        for entry in &self.tools {
            if !supported(entry.tool)
                || !seen.insert(entry.tool)
                || entry.version.is_empty()
                || !entry
                    .version
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b".-+".contains(&c))
                || entry.python.iter().any(|pin| !valid_pin(pin))
                || entry.sha256.len() != 64
                || !entry.sha256.bytes().all(|c| c.is_ascii_hexdigit())
                || entry
                    .package
                    .as_ref()
                    .is_some_and(|id| !offline::valid_id(entry.tool, id))
            {
                return Err(invalid(format!(
                    "invalid or repeated entry for {}",
                    entry.tool.name()
                )));
            }
        }
        Ok(())
    }

    pub fn create(folder: &Path, tools: &[Tool], compiler: Option<&Path>) -> io::Result<Self> {
        if read(folder)?.is_some() {
            return Err(io::Error::other(
                "blinkwright.lock already exists. Check it or move it aside first.",
            ));
        }
        let mut lock = Self {
            format: FORMAT,
            host: host(),
            tools: Vec::new(),
        };
        for &tool in tools {
            let file = match tool {
                Tool::Zephyr => crate::zephyr_workspace(folder).map(|p| p.join("zephyr/VERSION")),
                Tool::Compiler => find(tool, compiler),
                Tool::Llvm => env::var_os(crate::LLVM_VARIABLE)
                    .map(|p| program(Path::new(&p), "clang"))
                    .or_else(|| find(tool, None)),
                _ => find(tool, None),
            }
            .ok_or_else(|| {
                io::Error::other(format!(
                    "Install {} before saving the build tools.",
                    tool.name()
                ))
            })?;
            let version = match tool {
                Tool::Zephyr => crate::zephyr_installations(folder)
                    .into_iter()
                    .find(|one| one.folder.join("zephyr/VERSION") == file)
                    .map(|one| one.id),
                _ => version(tool, &file),
            }
            .ok_or_else(|| {
                io::Error::other(format!(
                    "Cannot read the version of {}. Check {}.",
                    tool.name(),
                    file.display()
                ))
            })?;
            let (sha256, python) = identity(tool, &file)?;
            let package = offline::managed(tool, &file);
            lock.tools.push(Entry {
                tool,
                version,
                sha256,
                python,
                package,
            });
        }
        lock.validate()?;
        let text = toml::to_string_pretty(&lock).map_err(invalid)?;
        if text.len() as u64 > LIMIT {
            return Err(invalid("too large"));
        }
        storage::create(&folder.join(FILE), &text)?;
        Ok(lock)
    }

    /// Managed packages that would be missed after removal, even when a
    /// different copy comes first in the global settings.
    pub fn requires(&self, id: &str) -> bool {
        self.tools
            .iter()
            .any(|entry| entry.package.as_deref() == Some(id))
    }

    pub fn resolve(&self, folder: &Path, compiler: Option<&Path>) -> io::Result<Resolved> {
        let mut paths = Vec::new();
        for entry in &self.tools {
            if entry.tool == Tool::Zephyr
                && crate::wanted_zephyr(folder).is_some_and(|id| id != entry.version)
            {
                return Err(invalid("the chosen Zephyr version differs from the lock"));
            }
            let mut candidates = candidates(folder, entry.tool, compiler);
            if let Some(id) = &entry.package
                && let Some(root) = tools_folder()
            {
                candidates.retain(|path| path.starts_with(root.join(id)));
            }
            let mut mismatch = None;
            let found = candidates.into_iter().find(|file| {
                let Ok((hash, python)) = identity(entry.tool, file) else {
                    return false;
                };
                if hash != entry.sha256 {
                    return false;
                }
                if entry.python != python {
                    mismatch = python_difference(&entry.python, &python);
                    return false;
                }
                true
            });
            let file = found.ok_or_else(|| {
                if let Some(detail) = mismatch {
                    return io::Error::other(format!("{} {} has different Python packages. {detail} Restore the saved environment or pause the lock.", entry.tool.name(), entry.version));
                }
                io::Error::other(format!(
                    "{} {} from blinkwright.lock is missing or changed. Restore the saved tools or install the matching version in Settings.",
                    entry.tool.name(), entry.version
                ))
            })?;
            if starts(entry.tool) && !crate::can_start(&file) {
                return Err(io::Error::other(format!(
                    "{} {} from blinkwright.lock is there, but the system may not start it. Allow it with `chmod +x {}`, or install this version again in Settings.",
                    entry.tool.name(),
                    entry.version,
                    file.display()
                )));
            }
            paths.push((entry.tool, file));
        }
        Ok(Resolved(paths))
    }
}

impl Resolved {
    pub fn get(&self, tool: Tool) -> Option<&Path> {
        self.0
            .iter()
            .find(|(kind, _)| *kind == tool)
            .map(|(_, path)| path.as_path())
    }

    pub fn apply(&self, environment: &mut Environment) -> io::Result<()> {
        let mut wanted = Vec::new();
        for (tool, file) in &self.0 {
            let folder = file
                .parent()
                .ok_or_else(|| invalid("missing tool folder"))?;
            match tool {
                Tool::Compiler | Tool::Cmake | Tool::Ninja | Tool::PicoTools => {
                    wanted.push((tool.programs()[0], folder.to_owned()))
                }
                Tool::ZephyrCompilers => {
                    environment
                        .variables
                        .push(("ZEPHYR_SDK_INSTALL_DIR".into(), folder.into()));
                    environment
                        .variables
                        .push(("ZEPHYR_TOOLCHAIN_VARIANT".into(), "zephyr".into()));
                }
                Tool::Llvm => environment
                    .variables
                    .push((crate::LLVM_VARIABLE.into(), folder.into())),
                _ => {}
            }
        }
        let mut paths = std::mem::take(&mut environment.folders);
        choice::put_first(&mut paths, wanted.clone());
        let path = env::join_paths(&paths).map_err(invalid)?;
        for (name, folder) in wanted {
            if crate::first_in(&path, name) != Some(program(&folder, name)) {
                return Err(invalid(format!("conflicting tool folders for {name}")));
            }
        }
        environment.folders = paths;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Lock {
        Lock {
            format: FORMAT,
            host: host(),
            tools: vec![Entry {
                tool: Tool::Zephyr,
                version: "ncs-3.4.3".into(),
                sha256: "a".repeat(64),
                package: Some("ncs-3.4.3".into()),
                python: vec![
                    "west==1.5.0".into(),
                    "python==3.14.5".into(),
                    "pyelftools==0.32".into(),
                ],
            }],
        }
    }

    #[test]
    fn missing_is_optional_but_invalid_locks_fail_closed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        assert!(read(dir.path()).unwrap().is_none());
        let lock = example();
        assert!(lock.requires("ncs-3.4.3"));
        assert!(!lock.requires("ncs-3.4.2"));
        let text = toml::to_string(&lock).unwrap();
        fs::write(&file, &text).unwrap();
        assert_eq!(read(dir.path()).unwrap(), Some(lock.clone()));
        for invalid in [
            text.replace("format = 1", "format = 7"),
            text.replace(&host(), "other-host"),
            text.replace("ncs-3.4.3", "../ncs-3.4.3"),
            text.replace("west==1.5.0", "--extra-index-url x"),
            format!("extra = true\n{text}"),
            "x".repeat(LIMIT as usize + 1),
        ] {
            fs::write(&file, invalid).unwrap();
            assert!(read(dir.path()).is_err());
        }
        let mut duplicate = lock;
        duplicate.tools.push(duplicate.tools[0].clone());
        assert!(duplicate.validate().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_tool_that_may_not_start_says_so() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let compiler = dir.path().join("arm-none-eabi-gcc");
        crate::write_program(&compiler);
        let mut lock = example();
        lock.tools = vec![Entry {
            tool: Tool::Compiler,
            version: "16.2".into(),
            sha256: identity(Tool::Compiler, &compiler).unwrap().0,
            package: None,
            python: Vec::new(),
        }];
        assert!(lock.resolve(dir.path(), Some(&compiler)).is_ok());
        fs::set_permissions(&compiler, fs::Permissions::from_mode(0o644)).unwrap();
        let why = lock.resolve(dir.path(), Some(&compiler)).err().unwrap();
        assert!(why.to_string().contains("chmod +x"), "{why}");
    }

    #[test]
    fn only_literal_python_versions_reach_pip_for_the_matching_sdk() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FILE), toml::to_string(&example()).unwrap()).unwrap();
        assert!(constraints(dir.path(), "ncs-3.4.2").unwrap().is_none());
        let file = constraints(dir.path(), "ncs-3.4.3").unwrap().unwrap();
        assert_eq!(
            fs::read_to_string(file.path()).unwrap(),
            "west==1.5.0\npyelftools==0.32"
        );
        for bad in [
            "west",
            "-r==foo",
            "a==1\n--help",
            "x==https://elsewhere",
            "a==1 *",
        ] {
            assert!(!valid_pin(bad));
        }
    }

    #[test]
    fn changing_python_packages_or_manifests_changes_the_sdk_identity() {
        let root = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &str| {
            let path = root.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("zephyr/VERSION", "4");
        write("zephyr/west.yml", "revision: a");
        write(".venv/pyvenv.cfg", "version = 3.14.5");
        let python = if cfg!(windows) {
            ".venv/Scripts/python.exe"
        } else {
            ".venv/bin/python"
        };
        write(python, "interpreter");
        let site = if cfg!(windows) {
            ".venv/Lib/site-packages"
        } else {
            ".venv/lib/python3.14/site-packages"
        };
        write(&format!("{site}/west-1.5.0.dist-info/METADATA"), "");
        let read = || identity(Tool::Zephyr, &root.path().join("zephyr/VERSION")).unwrap();
        let original = read();
        assert_eq!(original.1, ["python==3.14.5", "west==1.5.0"]);
        write(&format!("{site}/new-1.0.dist-info/METADATA"), "");
        assert_eq!(
            python_difference(&original.1, &read().1).as_deref(),
            Some("Unexpected new==1.0.")
        );
        assert_eq!(
            python_difference(&read().1, &original.1).as_deref(),
            Some("Missing new==1.0.")
        );
        write("zephyr/west.yml", "revision: b");
        assert_ne!(original.0, read().0);
    }
}
