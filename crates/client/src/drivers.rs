//! ST's drivers in a project that Blinkwright has made: which version it has, and
//! the change to another one.

use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

use serde::Serialize;

const FOLDER: &str = "Drivers";
const FILE: &str = "CMakeLists.txt";
const OTHERS: &str = "Blinkwright changes the drivers only in projects that it has made with ST's \
    HAL. In a project of STM32CubeMX, choose the version in its Project Manager and generate the \
    code again.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Drivers {
    /// Such as `F4`.
    pub family: String,
    /// Such as `1.28.3`.
    pub version: String,
    /// The header of the chip, such as `STM32F401xE`.
    pub device: String,
    /// Projects of version 0.2.0 and before for three boards have only those
    /// for pins and interrupts.
    pub has_all: bool,
}

/// What to do if `has_all` is false: a headline and one sentence.
pub const ONLY_PINS: (&str, &str) = (
    "This project has only the drivers for pins",
    "A new project for the same board has all drivers of ST. Create one, and copy your code \
     from src/main.c into it.",
);

impl Drivers {
    /// As ST calls the package.
    pub fn name(&self) -> String {
        format!("STM32Cube{}", self.family)
    }

    /// What ST has changed in each version.
    pub fn notes(&self, version: &str) -> String {
        format!(
            "https://github.com/STMicroelectronics/{}/releases/tag/v{version}",
            self.name()
        )
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Versions {
    #[serde(flatten)]
    pub drivers: Drivers,
    /// All that ST has published, newest first.
    pub versions: Vec<String>,
    /// Why GitHub did not answer. The list is then the one of this release of
    /// Blinkwright, and newer versions can be missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

impl Versions {
    /// A version that is newer than the one of the project.
    pub fn newer(&self) -> Option<&str> {
        let newest = self.versions.first()?;
        // The project can be newer than a list that is old.
        let is_in_list = self.versions.contains(&self.drivers.version);
        (is_in_list && *newest != self.drivers.version).then_some(newest)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Changed {
    pub from: String,
    pub to: String,
    /// The folder with the old drivers, if they had changes of the user.
    pub kept: Option<String>,
    /// Modules that were on in the settings of the HAL, and that this version
    /// does not have.
    pub switched_off: Vec<String>,
}

/// Whether the drivers in the project are still those of ST.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Own {
    None,
    /// These files.
    Files(Vec<String>),
    /// The package of this version is not on this computer.
    Unknown,
}

impl Own {
    fn must_be_kept(&self) -> bool {
        *self != Self::None
    }
}

/// `None` if the project does not have the build lines of Blinkwright.
pub fn inspect(folder: &Path) -> Option<Drivers> {
    read(&fs::read_to_string(folder.join(FILE)).ok()?)
}

pub(crate) fn read(text: &str) -> Option<Drivers> {
    let after = |start: &str| text.split_once(start).map(|(_, rest)| rest);
    let version = after("set(cube_version \"")?.split('"').next()?;
    let family = after("$ENV{STM32CUBE_")?.split("_ROOT").next()?;
    let device = after("PRIVATE USE_HAL_DRIVER ")?;
    let device = device.split([' ', ')']).next()?;
    let is_name = |name: &str| name.bytes().all(|c| c.is_ascii_alphanumeric());
    let is_whole = tools::is_cube_version(version)
        && tools::cube_package(family).is_some()
        && device.starts_with("STM32")
        && is_name(device);
    is_whole.then(|| Drivers {
        family: family.into(),
        version: version.into(),
        device: device.into(),
        has_all: text.contains("file(GLOB drivers"),
    })
}

/// Asks GitHub for the versions of ST. Without an answer, it gives those that are
/// known.
pub fn versions(folder: &Path) -> Result<Versions, String> {
    let drivers = inspect(folder).ok_or(OTHERS)?;
    let (versions, problem) = match tools::cube_versions(&drivers.family) {
        Ok(versions) => (versions, None),
        Err(why) => (
            tools::known_cube_versions(&drivers.family),
            Some(why.to_string()),
        ),
    };
    Ok(Versions {
        drivers,
        versions,
        problem,
    })
}

/// Whether a new project can have this version. ST may have published it after
/// this release of Blinkwright.
pub fn check_version(family: &str, version: &str) -> Result<(), String> {
    let has = |all: &[String]| all.iter().any(|one| one == version);
    let known = tools::known_cube_versions(family);
    if has(&known) || tools::cube_versions(family).is_ok_and(|all| has(&all)) {
        return Ok(());
    }
    Err(format!(
        "ST has no STM32Cube{family} {version}. Choose one of these: {}.",
        known.join(", ")
    ))
}

/// Which files of the drivers the user has changed or added.
pub fn own_changes(folder: &Path, drivers: &Drivers) -> Own {
    let project = folder.join(FOLDER);
    if !project.exists() {
        return Own::None;
    }
    let package = tools::cube_root(&drivers.family, &drivers.version, &drivers.device);
    let Some(package) = package else {
        return Own::Unknown;
    };
    let mut files = Vec::new();
    if list(&project, Path::new(""), &mut files).is_err() {
        return Own::Unknown;
    }
    files.retain(|file| {
        let own = fs::read(project.join(file)).ok();
        let original = fs::read(package.join(FOLDER).join(file)).ok();
        // It lies above the folder in the package.
        let is_manifest = file == Path::new("package.xml");
        !is_manifest && (own.is_none() || own.map(without_returns) != original.map(without_returns))
    });
    let name = |file: PathBuf| format!("{FOLDER}/{}", file.to_string_lossy().replace('\\', "/"));
    match files.is_empty() {
        true => Own::None,
        false => Own::Files(files.into_iter().map(name).collect()),
    }
}

/// Git writes other ends of lines on Windows.
fn without_returns(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.retain(|byte| *byte != b'\r');
    bytes
}

fn list(root: &Path, inner: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(root.join(inner))? {
        let entry = entry?;
        let path = inner.join(entry.file_name());
        match entry.file_type()?.is_dir() {
            true => list(root, &path, files)?,
            false => files.push(path),
        }
    }
    Ok(())
}

/// Downloads the version if it is not on this computer, and puts it into the
/// project. Nothing is changed before the new drivers are complete.
pub fn change(
    folder: &Path,
    version: &str,
    progress: impl Fn(u64, u64) -> bool + Sync,
) -> Result<Changed, String> {
    let old = inspect(folder).ok_or(OTHERS)?;
    if old.version == version {
        return Err(format!("The project already has {} {version}", old.name()));
    }
    let package = tools::install_cube(&old.family, version, &old.device, progress);
    let package = package.map_err(|error| error.to_string())?;
    let own = own_changes(folder, &old);
    replace(folder, &old, version, &package, own.must_be_kept())
        .map_err(|error| format!("Cannot change the drivers: {error}"))
}

fn replace(
    folder: &Path,
    old: &Drivers,
    version: &str,
    package: &Path,
    must_be_kept: bool,
) -> io::Result<Changed> {
    let file = folder.join(FILE);
    let text = fs::read_to_string(&file)?;
    let line = |version: &str| format!("set(cube_version \"{version}\")");
    let new_text = text.replacen(&line(&old.version), &line(version), 1);
    if new_text == text {
        return Err(io::Error::other(format!("{FILE} names no version")));
    }
    let stage = folder.join(format!(".drivers-{}", std::process::id()));
    if stage.exists() {
        fs::remove_dir_all(&stage)?;
    }
    let settings = settings(folder, &text, old, package);
    let result = copy(&text, old, package, &stage).and_then(|()| {
        exchange(folder, &old.version, &stage, || {
            let Some(new) = &settings else {
                return fs::write(&file, &new_text);
            };
            fs::write(&new.path, &new.text)?;
            fs::write(&file, &new_text).inspect_err(|_| {
                fs::write(&new.path, &new.before).ok();
            })
        })
    });
    fs::remove_dir_all(&stage).ok();
    let before = result?;
    let kept = match before {
        Some(before) if must_be_kept => Some(before),
        Some(before) => {
            // If a program still reads a file, the old folder stays, which harms nobody.
            let is_gone = fs::remove_dir_all(folder.join(&before)).is_ok();
            (!is_gone).then_some(before)
        }
        None => None,
    };
    Ok(Changed {
        from: old.version.clone(),
        to: version.into(),
        kept,
        switched_off: settings.map_or_else(Vec::new, |new| new.switched_off),
    })
}

/// The file that switches the modules of the HAL on and off.
struct Settings {
    path: PathBuf,
    before: String,
    text: String,
    switched_off: Vec<String>,
}

/// What the settings must be for the other version. `None` if they can stay.
fn settings(folder: &Path, build: &str, drivers: &Drivers, package: &Path) -> Option<Settings> {
    let lower = drivers.family.to_ascii_lowercase();
    let headers = format!("{FOLDER}/STM32{}xx_HAL_Driver/Inc", drivers.family);
    let template = format!("{headers}/stm32{lower}xx_hal_conf_template.h");
    let path = folder.join(format!("src/stm32{lower}xx_hal_conf.h"));
    let before = fs::read_to_string(&path).ok()?;
    let read = |root: &Path| {
        Some(from_template(
            &fs::read_to_string(root.join(&template)).ok()?,
            build,
        ))
    };
    let plain = |text: &str| text.replace('\r', "");
    // Nobody has changed them, so those of the new version take their place.
    let is_original = read(folder).is_some_and(|old| plain(&old) == plain(&before));
    let (text, switched_off) = match read(package).filter(|_| is_original) {
        Some(new) => (new, Vec::new()),
        None => without_missing(&before, |header| {
            package.join(&headers).join(header).is_file()
        }),
    };
    (text != before).then_some(Settings {
        path,
        before,
        text,
        switched_off,
    })
}

/// As the first build does it: without the modules that the build lines name.
fn from_template(template: &str, build: &str) -> String {
    let missing = build.split_once("foreach(module ").map(|(_, rest)| rest);
    let missing = missing.and_then(|rest| Some(rest.split_once(')')?.0));
    let mut text = template.to_owned();
    for module in missing.unwrap_or_default().split_whitespace() {
        let line = format!("#define HAL_{module}_MODULE_ENABLED");
        text = text.replace(&line, &format!("/* {line} */"));
    }
    text
}

/// Switches off the modules whose header is not there.
fn without_missing(text: &str, has: impl Fn(&str) -> bool) -> (String, Vec<String>) {
    let mut switched_off = Vec::new();
    let mut result = text.to_owned();
    let lines: Vec<_> = text.lines().map(str::trim).collect();
    for pair in lines.windows(2) {
        let module = pair[0].strip_prefix("#ifdef HAL_");
        let module = module.and_then(|rest| rest.trim_end().strip_suffix("_MODULE_ENABLED"));
        let header = pair[1].strip_prefix("#include").map(|name| name.trim());
        let header = header.and_then(|name| name.strip_prefix('"')?.split('"').next());
        let (Some(module), Some(header)) = (module, header) else {
            continue;
        };
        if has(header) {
            continue;
        }
        let line = format!("#define HAL_{module}_MODULE_ENABLED");
        let is_on = |own: &&str| own.split("/*").next().unwrap_or_default().trim() == line;
        if lines.iter().any(is_on) {
            result = result.replacen(&line, &format!("/* {line} */"), 1);
            switched_off.push(module.to_owned());
        }
    }
    (result, switched_off)
}

/// Puts the new folder in the place of the old one, which gets a name of its own.
fn exchange(
    folder: &Path,
    old_version: &str,
    stage: &Path,
    write: impl FnOnce() -> io::Result<()>,
) -> io::Result<Option<String>> {
    let drivers = folder.join(FOLDER);
    let names = (1..).map(|count| match count {
        1 => format!("{FOLDER}-{old_version}"),
        _ => format!("{FOLDER}-{old_version}-{count}"),
    });
    let mut names = names.filter(|name| !folder.join(name).exists());
    let before = names.next().filter(|_| drivers.exists());
    if let Some(before) = &before {
        fs::rename(&drivers, folder.join(before))?;
    }
    let done = fs::rename(stage.join(FOLDER), &drivers).and_then(|()| write());
    if let Err(error) = done {
        if let Some(before) = &before {
            fs::remove_dir_all(&drivers).ok();
            fs::rename(folder.join(before), &drivers)?;
        }
        return Err(error);
    }
    Ok(before)
}

/// The same parts as in the build lines of the project.
fn copy(text: &str, drivers: &Drivers, package: &Path, stage: &Path) -> io::Result<()> {
    let list = text.split_once("set(parts").map(|(_, rest)| rest);
    let list = list.and_then(|rest| Some(rest.split_once(')')?.0));
    let parts: Vec<_> = list.unwrap_or_default().split_whitespace().collect();
    let is_safe = |part: &&str| {
        let mut all = Path::new(part).components();
        all.next() == Some(Component::Normal(FOLDER.as_ref()))
            && all.all(|part| matches!(part, Component::Normal(_)))
    };
    if parts.is_empty() || !parts.iter().all(is_safe) {
        return Err(io::Error::other(format!(
            "{FILE} does not name the parts of the drivers"
        )));
    }
    for part in &parts {
        if !package.join(part).exists() {
            return Err(io::Error::other(format!(
                "this version has no {part}. Choose a newer one"
            )));
        }
        copy_all(package, Path::new(part), stage)?;
    }
    let family = &drivers.family;
    let folders = [
        format!("STM32{family}xx_HAL_Driver"),
        "CMSIS".into(),
        format!("CMSIS/Device/ST/STM32{family}xx"),
    ];
    for inner in folders {
        let inner = Path::new(FOLDER).join(inner);
        for entry in fs::read_dir(package.join(&inner))? {
            let name = entry?.file_name();
            if name
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with("license")
            {
                copy_all(package, &inner.join(name), stage)?;
            }
        }
    }
    write(
        &stage.join(FOLDER).join("package.xml"),
        &fs::read(package.join("package.xml"))?,
    )
}

fn copy_all(from: &Path, path: &Path, to: &Path) -> io::Result<()> {
    let source = from.join(path);
    if source.is_dir() {
        for entry in fs::read_dir(&source)? {
            copy_all(from, &path.join(entry?.file_name()), to)?;
        }
        return Ok(());
    }
    // Not a copy of the system, which keeps the time of an old version. The build
    // would then believe that nothing has changed.
    write(&to.join(path), &fs::read(source)?)
}

fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap_or(path))?;
    fs::write(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILD: &str = "project(a)\r\nset(cube_version \"1.28.3\")\r\n\
        set(sdk \"$ENV{STM32CUBE_F4_ROOT}\")\r\n  set(parts\r\n    \
        Drivers/STM32F4xx_HAL_Driver/Src\r\n    Drivers/CMSIS/Include)\r\n\
        target_compile_definitions(firmware PRIVATE USE_HAL_DRIVER STM32F401xE)\r\n";

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("blinkwright-drivers-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            fs::remove_dir_all(&folder).ok();
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn write(&self, name: &str, text: &str) {
            write(&self.0.join(name), text.as_bytes()).unwrap();
        }

        fn read(&self, name: &str) -> Option<String> {
            fs::read_to_string(self.0.join(name)).ok()
        }

        fn package(&self, version: &str) -> PathBuf {
            for path in [
                "STM32F4xx_HAL_Driver/Src/a.c",
                "STM32F4xx_HAL_Driver/LICENSE.txt",
                "STM32F4xx_HAL_Driver/Unused/b.c",
                "CMSIS/Include/core_cm4.h",
                "CMSIS/Device/ST/STM32F4xx/LICENSE.txt",
            ] {
                self.write(&format!("{version}/Drivers/{path}"), version);
            }
            self.write(&format!("{version}/package.xml"), version);
            self.0.join(version)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn reads_the_version_of_a_project() {
        let drivers = read(BUILD).unwrap();
        assert_eq!(drivers.name(), "STM32CubeF4");
        assert_eq!(
            (drivers.version.as_str(), drivers.device.as_str()),
            ("1.28.3", "STM32F401xE")
        );
        assert_eq!(read("project(a)"), None);
        assert_eq!(read(&BUILD.replace("1.28.3", "../1.2.3")), None);
        assert_eq!(read(&BUILD.replace("CUBE_F4_", "CUBE_X9_")), None);
    }

    #[test]
    fn new_drivers_take_the_place_of_the_old_ones() {
        let root = Folder::new("replace");
        root.write("project/CMakeLists.txt", BUILD);
        root.write("project/Drivers/STM32F4xx_HAL_Driver/Src/old.c", "old");
        let project = root.0.join("project");
        let old = read(BUILD).unwrap();
        let new = root.package("1.29.0");
        let done = replace(&project, &old, "1.29.0", &new, true).unwrap();
        assert_eq!(done.kept.as_deref(), Some("Drivers-1.28.3"));
        let hal = "STM32F4xx_HAL_Driver";
        let has = |name: &str| root.read(&format!("project/{name}"));
        assert_eq!(has(&format!("Drivers/{hal}/Src/a.c")).unwrap(), "1.29.0");
        assert!(has(&format!("Drivers/{hal}/LICENSE.txt")).is_some());
        assert!(has("Drivers/package.xml").is_some());
        assert_eq!(has(&format!("Drivers/{hal}/Src/old.c")), None);
        assert_eq!(has(&format!("Drivers/{hal}/Unused/b.c")), None);
        assert!(has(&format!("Drivers-1.28.3/{hal}/Src/old.c")).is_some());
        // Only the version is another one, also at the ends of the lines.
        assert_eq!(has(FILE).unwrap(), BUILD.replace("1.28.3", "1.29.0"));

        let old = inspect(&project).unwrap();
        let again = root.package("1.28.3");
        let done = replace(&project, &old, "1.28.3", &again, false).unwrap();
        assert_eq!(done.kept, None);
        assert!(!project.join("Drivers-1.29.0").exists());
        assert_eq!(has(FILE).unwrap(), BUILD);
    }

    #[test]
    fn a_failure_leaves_the_project_as_it_was() {
        let root = Folder::new("failure");
        root.write("project/CMakeLists.txt", BUILD);
        root.write("project/Drivers/mine.c", "mine");
        let project = root.0.join("project");
        let old = read(BUILD).unwrap();
        let new = root.package("1.29.0");
        fs::remove_dir_all(new.join("Drivers/CMSIS/Include")).unwrap();
        let why = replace(&project, &old, "1.29.0", &new, true).unwrap_err();
        assert!(why.to_string().contains("newer"), "{why}");

        let stage = root.0.join("stage");
        root.write("stage/Drivers/new.c", "new");
        let failed = exchange(&project, "1.28.3", &stage, || Err(io::Error::other("full")));
        assert!(failed.is_err());
        assert_eq!(root.read("project/Drivers/mine.c").as_deref(), Some("mine"));
        assert_eq!(root.read("project/CMakeLists.txt").as_deref(), Some(BUILD));
        assert_eq!(fs::read_dir(&project).unwrap().count(), 2);
    }

    #[test]
    fn switches_off_what_an_older_version_lacks() {
        let conf = "#define HAL_FDCAN_MODULE_ENABLED\n/* #define HAL_CEC_MODULE_ENABLED */\n\
            #define HAL_GPIO_MODULE_ENABLED   /* mine */\n\
            #ifdef HAL_FDCAN_MODULE_ENABLED\n  #include \"hal_fdcan.h\"\n#endif\n\
            #ifdef HAL_CEC_MODULE_ENABLED\n#include \"hal_cec.h\"\n#endif\n\
            #ifdef HAL_GPIO_MODULE_ENABLED\n#include \"hal_gpio.h\"\n#endif\n";
        let (text, off) = without_missing(conf, |header| header == "hal_gpio.h");
        assert_eq!(off, ["FDCAN"]);
        let expected = conf.replacen(
            "#define HAL_FDCAN_MODULE_ENABLED",
            "/* #define HAL_FDCAN_MODULE_ENABLED */",
            1,
        );
        assert_eq!(text, expected);
        assert_eq!(without_missing(conf, |_| true), (conf.to_owned(), vec![]));
    }

    #[test]
    fn unchanged_settings_become_those_of_the_new_version() {
        let root = Folder::new("settings");
        let hal = "Drivers/STM32F4xx_HAL_Driver/Inc/stm32f4xx_hal_conf_template.h";
        let build = format!("{BUILD}foreach(module CEC)\n");
        let line = |name: &str| format!("#define HAL_{name}_MODULE_ENABLED\n");
        root.write(&format!("project/{hal}"), &(line("CEC") + &line("OLD")));
        root.write(&format!("new/{hal}"), &(line("CEC") + &line("NEW")));
        let conf = "project/src/stm32f4xx_hal_conf.h";
        let own = "/* #define HAL_CEC_MODULE_ENABLED */\r\n#define HAL_OLD_MODULE_ENABLED\r\n";
        root.write(conf, own);
        let (project, new) = (root.0.join("project"), root.0.join("new"));
        let drivers = read(BUILD).unwrap();
        let made = settings(&project, &build, &drivers, &new).unwrap();
        assert_eq!(
            made.text,
            format!("/* {} */\n{}", line("CEC").trim(), line("NEW"))
        );
        // Those of the user stay.
        root.write(conf, "#define HAL_OLD_MODULE_ENABLED\n#define TICK 5\n");
        assert!(settings(&project, &build, &drivers, &new).is_none());
    }

    #[test]
    fn copies_only_into_the_folder_of_the_drivers() {
        let root = Folder::new("safe");
        let new = root.package("1.29.0");
        let drivers = read(BUILD).unwrap();
        for wrong in ["src", "Drivers/../src", "/Drivers"] {
            let text = BUILD.replace("Drivers/CMSIS/Include", wrong);
            assert!(
                copy(&text, &drivers, &new, &root.0.join("stage")).is_err(),
                "{wrong}"
            );
        }
        assert!(!root.0.join("stage").exists());
    }
}
