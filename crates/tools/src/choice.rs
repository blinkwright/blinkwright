//! Which copy of a program is used, if the computer has several.

use std::{
    cmp::Reverse,
    env,
    path::{Path, PathBuf},
};

use settings::Settings;

use crate::{Tool, children, install, program};

/// Tools whose copy the user can choose. For the others, the newest is right.
/// A project itself names its version of Zephyr or of the nRF Connect SDK.
pub fn can_choose(tool: Tool) -> bool {
    matches!(
        tool,
        Tool::Compiler
            | Tool::Cmake
            | Tool::Ninja
            | Tool::Clangd
            | Tool::PicoTools
            | Tool::PicoSdk
            | Tool::EspIdf
    )
}

/// The program that the settings name. Without one, Blinkwright's own package
/// comes first, and then what others installed.
pub fn chosen(tool: Tool, tools: &settings::Tools) -> Option<&Path> {
    match tool {
        Tool::Compiler => tools.compiler.as_deref(),
        Tool::Cmake => tools.cmake.as_deref(),
        Tool::Ninja => tools.ninja.as_deref(),
        Tool::Clangd => tools.clangd.as_deref(),
        Tool::PicoTools => tools.pico_tools.as_deref(),
        Tool::PicoSdk => tools.pico_sdk.as_deref(),
        Tool::EspIdf => tools.esp_idf.as_deref(),
        _ => None,
    }
}

/// Of an SDK, `path` is its folder or the file that `installed` names.
pub fn choose(tool: Tool, path: Option<PathBuf>, tools: &mut settings::Tools) {
    let path = path.map(|path| sdk_folder(tool, &path).unwrap_or(path));
    match tool {
        Tool::Compiler => tools.compiler = path,
        Tool::Cmake => tools.cmake = path,
        Tool::Ninja => tools.ninja = path,
        Tool::Clangd => tools.clangd = path,
        Tool::PicoTools => tools.pico_tools = path,
        Tool::PicoSdk => tools.pico_sdk = path,
        Tool::EspIdf => tools.esp_idf = path,
        _ => {}
    }
}

/// A file by which an SDK is known, inside of its folder.
fn start(tool: Tool) -> Option<&'static str> {
    match tool {
        Tool::PicoSdk => Some(crate::pico::START),
        Tool::EspIdf => Some("tools/idf.py"),
        _ => None,
    }
}

fn sdk_folder(tool: Tool, path: &Path) -> Option<PathBuf> {
    let start = Path::new(start(tool)?);
    let folder = match path.ends_with(start) {
        true => path.ancestors().nth(start.components().count())?,
        false => path,
    };
    folder.join(start).is_file().then(|| folder.to_owned())
}

/// Builds call programs by their names, so another name would never be used.
pub fn is_copy_of(tool: Tool, path: &Path) -> bool {
    if start(tool).is_some() {
        return sdk_folder(tool, path).is_some();
    }
    let is_name = |name: &&str| path.file_name() == program(Path::new(""), name).file_name();
    tool == Tool::Clangd || tool.programs().iter().any(is_name)
}

/// The file that a user looks for, such as `ninja.exe`.
pub fn program_name(tool: Tool) -> String {
    let program = program(Path::new(""), tool.programs()[0]);
    program.display().to_string()
}

/// For the programs that nobody passes on to those who look for them.
pub(crate) fn from_settings(tool: Tool) -> Option<PathBuf> {
    if !matches!(
        tool,
        Tool::Cmake | Tool::Ninja | Tool::PicoTools | Tool::PicoSdk | Tool::EspIdf
    ) {
        return None;
    }
    let settings = Settings::load(&settings::folder()?.join("settings.toml")).ok()?;
    chosen(tool, &settings.tools).map(Path::to_owned)
}

/// Who installs a version wants it, also if another copy was chosen before.
pub(crate) fn forget(tool: Tool) -> std::io::Result<()> {
    match settings::folder() {
        Some(folder) => forget_in(&folder.join("settings.toml"), tool),
        None => Ok(()),
    }
}

fn forget_in(file: &Path, tool: Tool) -> std::io::Result<()> {
    let mut settings = Settings::load(file)?;
    if chosen(tool, &settings.tools).is_none() {
        return Ok(());
    }
    choose(tool, None, &mut settings.tools);
    settings.save(file)
}

/// Whatever was chosen in a folder that is removed is automatic again.
pub fn forget_folder(folder: &Path, tools: &mut settings::Tools) {
    for tool in Tool::ALL {
        if chosen(tool, tools).is_some_and(|path| path.starts_with(folder)) {
            choose(tool, None, tools);
        }
    }
}

/// The same in the settings of the user.
pub(crate) fn forget_removed(folder: &Path) -> std::io::Result<()> {
    let Some(file) = settings::folder().map(|folder| folder.join("settings.toml")) else {
        return Ok(());
    };
    let mut settings = Settings::load(&file)?;
    let before = settings.clone();
    forget_folder(folder, &mut settings.tools);
    match settings == before {
        true => Ok(()),
        false => settings.save(&file),
    }
}

/// The version that `install` brings, and whether it is already there.
pub fn own_version(tool: Tool) -> Option<(&'static str, bool)> {
    let (_, version) = install::download(tool)?.folder.rsplit_once('-')?;
    if start(tool).is_some() {
        let own = own_folders(tool).into_iter().next()?;
        // ESP-IDF has a folder beside its compilers.
        let is_there = is_copy_of(tool, &own) || is_copy_of(tool, &own.join("esp-idf"));
        return Some((version, is_there && is_finished(&own, tool)));
    }
    let folder = install::folder(tool)?;
    let is_there = |name: &&str| program(&folder, name).is_file();
    Some((version, tool.programs().iter().any(is_there)))
}

fn is_finished(folder: &Path, tool: Tool) -> bool {
    tool != Tool::EspIdf || crate::platforms::is_finished(folder, "esp-idf")
}

/// The folders of Blinkwright's own packages: the version that it installs now,
/// then the ones that older versions of it installed, newest first.
pub(crate) fn own_folders(tool: Tool) -> Vec<PathBuf> {
    match (install::download(tool), install::tools_folder()) {
        (Some(download), Some(tools)) => own_in(&tools, download.folder, download.programs),
        _ => Vec::new(),
    }
}

fn own_in(tools: &Path, current: &str, programs: &str) -> Vec<PathBuf> {
    let Some((name, _)) = current.rsplit_once('-') else {
        return Vec::new();
    };
    let prefix = format!("{name}-");
    let version = |folder: &PathBuf| -> Option<Vec<u32>> {
        let version = folder.file_name()?.to_str()?.strip_prefix(&prefix)?;
        version.split('.').map(|part| part.parse().ok()).collect()
    };
    let mut others = children(tools, &prefix);
    others.retain(|folder| version(folder).is_some() && !folder.ends_with(current));
    others.sort_by_cached_key(|folder| Reverse(version(folder)));
    let all = [tools.join(current)].into_iter().chain(others);
    all.map(|folder| match programs {
        "" => folder,
        _ => folder.join(programs),
    })
    .collect()
}

/// Puts the folders of these programs into a search path, each just before
/// another copy of its program. So the order of the user stays for all others,
/// such as Python.
pub(crate) fn put_first(folders: &mut Vec<PathBuf>, mut wanted: Vec<(&str, PathBuf)>) {
    let names: Vec<_> = wanted.iter().map(|(name, _)| *name).collect();
    // A folder with several of them, such as Homebrew's, would hide the others
    // if it came last.
    let count = |folder: &Path| {
        let is_there = |name: &&&str| program(folder, name).is_file();
        names.iter().filter(is_there).count()
    };
    wanted.sort_by_cached_key(|(_, folder)| Reverse(count(folder)));
    for (name, folder) in wanted {
        let first = folders.iter().position(|at| program(at, name).is_file());
        match first {
            Some(at) if folders[at] == folder => {}
            Some(at) => folders.insert(at, folder),
            None => folders.push(folder),
        }
    }
}

/// Who brought a program, in a word or two. Its path tells it.
pub fn origin(path: &Path) -> Option<&'static str> {
    if install::tools_folder().is_some_and(|tools| path.starts_with(tools)) {
        return Some("Blinkwright");
    }
    let text = path.to_string_lossy().replace('\\', "/").to_lowercase();
    const PLACES: [(&str, &str); 17] = [
        ("/.blinkwright/", "Blinkwright"),
        ("stm32cubeide", "STM32CubeIDE"),
        ("stm32cubeclt", "STM32CubeCLT"),
        ("/stm32cube/bundles/", "STM32Cube"),
        ("/.pico-sdk/", "Raspberry Pi extension"),
        ("/opt/homebrew/", "Homebrew"),
        ("/homebrew/cellar/", "Homebrew"),
        ("/linuxbrew/", "Homebrew"),
        ("/xcode.app/", "Xcode"),
        ("/commandlinetools/", "Command Line Tools"),
        ("/microsoft visual studio/", "Visual Studio"),
        ("/msys64/", "MSYS2"),
        ("/chocolatey/", "Chocolatey"),
        ("/scoop/", "Scoop"),
        ("/snap/", "Snap"),
        ("/.espressif/", "Espressif"),
        ("/armgnutoolchain/", "Arm"),
    ];
    let known = PLACES.iter().find(|(part, _)| text.contains(part));
    let is_system = || text.starts_with("/usr/bin/") && !cfg!(windows);
    known
        .map(|(_, name)| *name)
        .or_else(|| is_system().then_some("System"))
        // Homebrew of a Mac with an Intel processor has only links there.
        .or_else(|| {
            let real = dunce::canonicalize(path).ok()?;
            let is_brew = real.starts_with("/usr/local/Cellar");
            is_brew.then_some("Homebrew")
        })
}

/// The first program with this name in a search path.
pub fn first_in(path: &std::ffi::OsStr, name: &str) -> Option<PathBuf> {
    let mut programs = env::split_paths(path).map(|folder| program(&folder, name));
    programs.find(|path| crate::can_start(path))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = env::temp_dir().join(format!("blinkwright-{name}-{}", std::process::id()));
        fs::remove_dir_all(&folder).ok();
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn older_packages_are_still_found() {
        let root = folder("own-packages");
        for name in [
            "arm-gnu-9.3",
            "arm-gnu-14.2",
            "arm-gnu-15.1.part",
            "arm-llvm-23.1.0",
        ] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        let all = ["arm-gnu-16.2", "arm-gnu-14.2", "arm-gnu-9.3"];
        let all = all.map(|name| root.join(name).join("bin"));
        assert_eq!(own_in(&root, "arm-gnu-16.2", "bin"), all);
        fs::remove_dir_all(root).unwrap();
    }

    /// Ninja of the build goes on to the next one too.
    #[cfg(unix)]
    #[test]
    fn a_program_without_the_right_to_run_is_passed_over() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = folder("no-right-to-run");
        let (first, second) = (root.join("first"), root.join("second"));
        for folder in [&first, &second] {
            fs::create_dir_all(folder).unwrap();
            crate::write_program(&program(folder, "ninja"));
        }
        let path = env::join_paths([&first, &second]).unwrap();
        assert_eq!(first_in(&path, "ninja"), Some(first.join("ninja")));
        let closed = first.join("ninja");
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(first_in(&path, "ninja"), Some(second.join("ninja")));
        assert_eq!(crate::find(Tool::Ninja, Some(&closed)), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn each_chosen_program_comes_before_its_other_copies() {
        let root = folder("search-path");
        let with = |name: &str, programs: &[&str]| {
            let folder = root.join(name);
            fs::create_dir_all(&folder).unwrap();
            for name in programs {
                crate::write_program(&program(&folder, name));
            }
            folder
        };
        let python = with("python", &["python3"]);
        let brew = with("brew", &["python3", "cmake", "ninja", "arm-none-eabi-gcc"]);
        let (cmake, ninja) = (with("cmake", &["cmake"]), with("ninja", &["ninja"]));
        let gcc = with("gcc", &["arm-none-eabi-gcc"]);
        let found = |folders: &[PathBuf], name: &str| {
            let path = env::join_paths(folders).unwrap();
            let found = first_in(&path, name).unwrap();
            found.parent().unwrap().to_owned()
        };

        let mut folders = vec![python.clone(), brew.clone()];
        let wanted = vec![
            ("arm-none-eabi-gcc", gcc.clone()),
            ("cmake", cmake.clone()),
            ("ninja", ninja.clone()),
        ];
        put_first(&mut folders, wanted);
        assert_eq!(found(&folders, "cmake"), cmake);
        assert_eq!(found(&folders, "ninja"), ninja);
        assert_eq!(found(&folders, "arm-none-eabi-gcc"), gcc);
        assert_eq!(found(&folders, "python3"), python);

        // The user wants CMake of Homebrew, but not its Ninja.
        let mut folders = vec![python.clone(), cmake, brew.clone()];
        let wanted = vec![("ninja", ninja.clone()), ("cmake", brew.clone())];
        put_first(&mut folders, wanted);
        assert_eq!(found(&folders, "cmake"), brew);
        assert_eq!(found(&folders, "ninja"), ninja);
        assert_eq!(found(&folders, "python3"), python);

        // What is right already stays as it is.
        let mut folders = vec![python, brew.clone()];
        let before = folders.clone();
        put_first(&mut folders, vec![("cmake", brew)]);
        assert_eq!(folders, before);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tells_who_brought_a_program() {
        for (path, name) in [
            ("/opt/homebrew/bin/cmake", Some("Homebrew")),
            (
                "/Applications/STMicroelectronics/STM32CubeIDE.app/Contents/x/arm-none-eabi-gcc",
                Some("STM32CubeIDE"),
            ),
            (
                r"C:\ST\STM32CubeIDE_1.19.0\STM32CubeIDE\plugins\x\arm-none-eabi-gcc.exe",
                Some("STM32CubeIDE"),
            ),
            (
                r"C:\Users\me\.blinkwright\ninja-1.13.2\ninja.exe",
                Some("Blinkwright"),
            ),
            (r"C:\msys64\usr\bin\cmake.exe", Some("MSYS2")),
            ("/home/me/tools/cmake", None),
        ] {
            assert_eq!(origin(Path::new(path)), name, "{path}");
        }
    }

    #[test]
    fn an_installation_ends_an_older_choice() {
        let root = folder("forget");
        let file = root.join("settings.toml");
        let mut settings = Settings::default();
        settings.tools.cmake = Some("/gone/cmake".into());
        settings.tools.ninja = Some("/my/ninja".into());
        settings.save(&file).unwrap();
        forget_in(&file, Tool::Cmake).unwrap();
        settings.tools.cmake = None;
        assert_eq!(Settings::load(&file).unwrap(), settings);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_removed_copy_is_no_longer_chosen() {
        let mut tools = settings::Tools {
            cmake: Some("/own/cmake-4.5.2/bin/cmake".into()),
            pico_sdk: Some("/own/pico-sdk-2.3.1".into()),
            ..settings::Tools::default()
        };
        forget_folder(Path::new("/own/pico-sdk-2.3.1"), &mut tools);
        assert_eq!(tools.pico_sdk, None);
        assert!(tools.cmake.is_some(), "another one stays");
        forget_folder(Path::new("/own/cmake-4.5.2"), &mut tools);
        assert_eq!(tools, settings::Tools::default());
    }

    #[test]
    fn an_sdk_is_kept_as_its_folder() {
        let root = folder("chosen-sdk");
        fs::create_dir_all(root.join("tools")).unwrap();
        fs::write(root.join("tools/idf.py"), "").unwrap();
        let mut tools = settings::Tools::default();
        for path in [root.clone(), root.join("tools/idf.py")] {
            assert!(is_copy_of(Tool::EspIdf, &path));
            choose(Tool::EspIdf, Some(path), &mut tools);
            assert_eq!(chosen(Tool::EspIdf, &tools), Some(root.as_path()));
        }
        assert!(!is_copy_of(Tool::PicoSdk, &root));
        choose(Tool::EspIdf, None, &mut tools);
        assert_eq!(tools, settings::Tools::default());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_program_with_another_name_is_refused() {
        let named = |name| program(Path::new("/tools"), name);
        assert!(is_copy_of(Tool::Cmake, &named("cmake")));
        assert!(!is_copy_of(Tool::Cmake, &named("cmake-gui")));
        assert!(is_copy_of(Tool::Clangd, &named("clangd-20")));
    }
}
