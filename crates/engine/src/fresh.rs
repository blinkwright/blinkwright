//! CMake keeps the first compiler and the first Pico SDK of a build folder for
//! ever, also if the user chose others since then, and says nothing about it.
//! ESP-IDF ends the build with an error.

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

use project::Project;
use tools::Environment;

/// What began a build folder anew. `--fresh` leaves this file.
const NOTE: &str = ".blinkwright-tools";
const COMPILER: &str = "arm-none-eabi-gcc";

pub(crate) struct Fresh {
    pub command: String,
    /// What the user reads about it.
    pub reason: String,
}

/// The build command that lets CMake look for its programs again, if the build
/// folder has others than those in the search path `path`, or another SDK.
pub(crate) fn command(
    folder: &Path,
    command: &str,
    path: &OsStr,
    environment: &Environment,
) -> Option<Fresh> {
    if command.starts_with("idf.py ") {
        return with_other_idf(folder, command, environment);
    }
    if command.starts_with("west build") {
        return without_zephyr(folder, command);
    }
    let (configure, rest) = match command.split_once("&&") {
        Some((configure, rest)) => (configure.trim_end(), format!(" &&{rest}")),
        None => (command.trim_end(), String::new()),
    };
    let build = build_folder(folder, configure)?;
    let cache = fs::read_to_string(build.join("CMakeCache.txt")).ok()?;
    let entry = |name: &str| entry(&cache, name);
    let mut changes = Vec::new();
    if let Some((before, now)) = other_compiler(&build, entry, path) {
        changes.push(("compiler", before, now));
    }
    if let Some((before, now)) = other_sdk(entry("PICO_SDK_PATH"), environment, "PICO_SDK_PATH") {
        changes.push(("Pico SDK", before, now));
    }
    // CMake keeps the previous Ninja even when it still exists but the lock
    // selects a different copy.
    if folder.join(tools::lock::FILE).is_file()
        && entry("CMAKE_GENERATOR").is_some_and(|name| name.starts_with("Ninja"))
        && let Some(old) = entry("CMAKE_MAKE_PROGRAM").map(Path::new)
        && let Some(now) = tools::first_in(path, "ninja")
        && real(old) != real(&now)
    {
        changes.push(("Ninja", old.to_owned(), now));
    }
    let reason = if changes.is_empty() {
        let ninja = entry("CMAKE_MAKE_PROGRAM").map(Path::new)?;
        if !ninja.is_absolute() || ninja.is_file() || is_too_old(path) {
            return None;
        }
        format!(
            "{} is no longer there. CMake begins anew.\n",
            ninja.display()
        )
    } else {
        let tell = |(what, before, now): &(&str, PathBuf, PathBuf)| {
            format!(
                "The last build used the {what} {}. Now it is {}.\n",
                before.display(),
                now.display()
            )
        };
        let told: String = changes.iter().map(tell).collect();
        if is_too_old(path) {
            return Some(Fresh {
                command: command.to_owned(),
                reason: format!(
                    "{told}For this change, delete the folder {}, which only has generated \
                     files.\n",
                    build.display()
                ),
            });
        }
        let note = build.join(NOTE);
        let now = changes.iter().map(|(_, _, now)| now.display().to_string());
        let text = now.collect::<Vec<_>>().join("\n");
        // A project can name one with its whole path. It would get the same
        // again, with each build.
        if fs::read_to_string(&note).is_ok_and(|before| before == text) {
            return None;
        }
        storage::replace(&note, &text).ok()?;
        format!("{told}CMake begins anew.\n")
    };
    let mut fresh = format!("{configure} --fresh");
    // It also forgets which generator it used. A preset names it.
    let names_one = configure.contains(" -G") || configure.contains(" --preset");
    if let Some(generator) = entry("CMAKE_GENERATOR").filter(|_| !names_one)
        && !generator.contains(['"', '$', '`', '%'])
    {
        fresh += &format!(" -G \"{generator}\"");
    }
    Some(Fresh {
        command: fresh + &rest,
        reason,
    })
}

fn entry<'a>(cache: &'a str, name: &str) -> Option<&'a str> {
    let mut entries = cache.lines().filter_map(|line| line.split_once('='));
    entries.find_map(|(key, value)| (key.split(':').next() == Some(name)).then_some(value))
}

fn real(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

/// The SDK of the last build and the one of the next, if they differ.
fn other_sdk(
    before: Option<&str>,
    environment: &Environment,
    variable: &str,
) -> Option<(PathBuf, PathBuf)> {
    let before = PathBuf::from(before.filter(|before| !before.is_empty())?);
    let mut variables = environment.variables.iter();
    let (_, now) = variables.find(|(name, _)| name == variable)?;
    let now = PathBuf::from(now);
    (real(&before) != real(&now)).then_some((before, now))
}

/// `idf.py` refuses a build folder of another ESP-IDF, and asks for this
/// command. The settings of the project stay, because they are not in there.
fn with_other_idf(folder: &Path, command: &str, environment: &Environment) -> Option<Fresh> {
    let words = || command.split_whitespace();
    if words().any(|word| ["fullclean", "-B", "--build-dir"].contains(&word)) {
        return None;
    }
    let cache = fs::read_to_string(folder.join("build/CMakeCache.txt")).ok()?;
    let used = entry(&cache, "esp-idf_SOURCE_DIR");
    let (before, now) = other_sdk(used, environment, "IDF_PATH")?;
    Some(Fresh {
        command: format!("idf.py fullclean && {command}"),
        reason: format!(
            "The last build used ESP-IDF in {}. Now it is {}. The build begins anew.\n",
            before.display(),
            now.display()
        ),
    })
}

/// west cleans a build folder with a script of the Zephyr that made it, and
/// fails if that one was removed. Then only a new folder helps.
fn without_zephyr(folder: &Path, command: &str) -> Option<Fresh> {
    if command.contains(['|', ';', '&', '<', '>', '`', '$', '"', '\'']) {
        return None;
    }
    let words: Vec<_> = command.split_whitespace().collect();
    let at = words
        .iter()
        .position(|word| ["-d", "--build-dir"].contains(word));
    let build = at.and_then(|at| words.get(at + 1)).unwrap_or(&"build");
    let build = folder.join(build);
    let cache = fs::read_to_string(build.join("CMakeCache.txt")).ok()?;
    let used = Path::new(entry(&cache, "ZEPHYR_BASE")?);
    if !used.is_absolute() || used.exists() {
        return None;
    }
    fs::remove_dir_all(&build).ok()?;
    Some(Fresh {
        command: command.to_owned(),
        reason: format!(
            "The last build used Zephyr in {}, which is no longer there. The build begins anew.\n",
            used.display()
        ),
    })
}

/// CMake knows `--fresh` since 3.24, and Ubuntu 22.04 has 3.22.
fn is_too_old(path: &OsStr) -> bool {
    let cmake = tools::first_in(path, "cmake");
    let version = cmake.and_then(|cmake| tools::version(tools::Tool::Cmake, &cmake));
    version.is_some_and(|version| lacks_fresh(&version))
}

fn lacks_fresh(version: &str) -> bool {
    let mut numbers = version
        .split('.')
        .map_while(|part| part.parse::<u32>().ok());
    (numbers.next(), numbers.next()) < (Some(3), Some(24))
}

/// Where this command makes the build, if it is one of CMake that prepares it.
fn build_folder(folder: &Path, configure: &str) -> Option<PathBuf> {
    // Anything else of a shell could mean something else here.
    if configure.contains(['|', ';', '&', '<', '>', '`', '$', '"', '\'']) {
        return None;
    }
    let mut words = configure.split_whitespace();
    if words.next()? != "cmake" {
        return None;
    }
    let words: Vec<_> = words.collect();
    let others = ["--build", "--fresh", "--install", "--workflow", "-E", "-P"];
    if words.iter().any(|word| others.contains(word)) {
        return None;
    }
    let after = |name: &str| {
        let at = words.iter().position(|word| *word == name)?;
        words.get(at + 1).copied()
    };
    if let Some(build) = after("-B") {
        return Some(folder.join(build));
    }
    let preset = match after("--preset") {
        Some(preset) => preset,
        None => words
            .iter()
            .find_map(|word| word.strip_prefix("--preset="))?,
    };
    let project = Project::load(folder).unwrap_or_default();
    let profiles = project::build_profiles(folder, &project).ok()?;
    let profile = profiles.into_iter().find(|one| one.configure == preset);
    Some(folder.join(profile?.binary_dir?))
}

/// The compiler of the last build and the one of the next, if they differ.
fn other_compiler<'a>(
    build: &Path,
    entry: impl Fn(&str) -> Option<&'a str>,
    path: &OsStr,
) -> Option<(PathBuf, PathBuf)> {
    let part = |name| entry(&format!("CMAKE_CACHE_{name}_VERSION"));
    let version = format!("{}.{}.{}", part("MAJOR")?, part("MINOR")?, part("PATCH")?);
    // Each version of CMake looks for the compiler itself, and has a folder.
    let files = build.join("CMakeFiles");
    let folders = fs::read_dir(files).ok()?.flatten().map(|one| one.path());
    let mut folders = folders.filter(|folder| {
        // Release candidates have a longer name, such as `4.5.0-rc1`.
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        name == version || name.starts_with(&format!("{version}-"))
    });
    let text = fs::read_to_string(folders.next()?.join("CMakeCCompiler.cmake")).ok()?;
    let (_, rest) = text.split_once("set(CMAKE_C_COMPILER \"")?;
    let before = PathBuf::from(rest.split('"').next()?);
    if before.file_stem()? != COMPILER {
        return None;
    }
    let now = tools::first_in(path, COMPILER)?;
    (real(&before) != real(&now)).then_some((before, now))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Build(PathBuf);

    /// A tool without the right to run is passed over.
    fn write_program(path: &Path) {
        fs::write(path, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    impl Build {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir();
            let root = root.join(format!("blinkwright-fresh-{name}-{}", std::process::id()));
            fs::remove_dir_all(&root).ok();
            for folder in ["old", "new", "build/CMakeFiles/4.5.1"] {
                fs::create_dir_all(root.join(folder)).unwrap();
            }
            let build = Self(root);
            for folder in ["old", "new"] {
                write_program(&build.compiler(folder));
            }
            build.made_with("old", &build.compiler("old"));
            build
        }

        fn compiler(&self, folder: &str) -> PathBuf {
            let name = format!("{COMPILER}{}", std::env::consts::EXE_SUFFIX);
            self.0.join(folder).join(name)
        }

        fn made_with(&self, compiler: &str, ninja: &Path) {
            // CMake writes `/` on Windows too.
            let text = |path: &Path| path.display().to_string().replace('\\', "/");
            let cache = format!(
                "CMAKE_CACHE_MAJOR_VERSION:INTERNAL=4\nCMAKE_CACHE_MINOR_VERSION:INTERNAL=5\n\
                 CMAKE_CACHE_PATCH_VERSION:INTERNAL=1\nCMAKE_GENERATOR:INTERNAL=Unix Makefiles\n\
                 CMAKE_MAKE_PROGRAM:FILEPATH={}\n",
                text(ninja)
            );
            fs::write(self.0.join("build/CMakeCache.txt"), cache).unwrap();
            let compiler = text(&self.compiler(compiler));
            let file = self.0.join("build/CMakeFiles/4.5.1/CMakeCCompiler.cmake");
            fs::write(file, format!("set(CMAKE_C_COMPILER \"{compiler}\")\n")).unwrap();
        }

        fn next(&self, text: &str, compiler: &str) -> Option<String> {
            let path = self.0.join(compiler).into_os_string();
            let environment = Environment {
                variables: vec![
                    ("PICO_SDK_PATH".into(), self.0.join("sdk").into()),
                    ("IDF_PATH".into(), self.0.join("sdk").into()),
                ],
                ..Environment::default()
            };
            command(&self.0, text, &path, &environment).map(|fresh| fresh.command)
        }
    }

    impl Drop for Build {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn a_removed_zephyr_does_not_stop_a_build() {
        let build = Build::new("zephyr");
        let cache = build.0.join("build/CMakeCache.txt");
        let made_with = |folder: &str| {
            let base = build.0.join(folder).display().to_string();
            fs::write(&cache, format!("ZEPHYR_BASE:PATH={base}\n")).unwrap();
        };
        let west = "west build -p auto -b mps2/an386";
        made_with("old");
        assert_eq!(build.next(west, "new"), None);
        made_with("gone");
        assert_eq!(build.next(&format!("{west} -d other"), "new"), None);
        assert!(cache.is_file());
        assert_eq!(build.next(west, "new").as_deref(), Some(west));
        assert!(!build.0.join("build").exists());
    }

    #[test]
    fn another_compiler_begins_the_build_folder_anew() {
        let build = Build::new("compiler");
        let usual = "cmake -S . -B build && cmake --build build";
        assert_eq!(build.next(usual, "old"), None);
        assert_eq!(
            build.next(usual, "new").as_deref(),
            Some("cmake -S . -B build --fresh -G \"Unix Makefiles\" && cmake --build build")
        );
        // The project names the old one itself, so this changed nothing.
        assert_eq!(build.next(usual, "new"), None);
    }

    #[test]
    fn knows_which_cmake_can_begin_anew() {
        for (version, lacks) in [
            ("3.22.1", true),
            ("3.24.0", false),
            ("4.5.1", false),
            ("2.8", true),
        ] {
            assert_eq!(lacks_fresh(version), lacks, "{version}");
        }
    }

    #[test]
    fn another_sdk_begins_the_build_folder_anew() {
        let build = Build::new("sdk");
        let cache = build.0.join("build/CMakeCache.txt");
        let add = |line: String| {
            let text = fs::read_to_string(&cache).unwrap();
            fs::write(&cache, format!("{text}{line}\n")).unwrap();
        };
        let sdk = |name: &str| build.0.join(name).display().to_string().replace('\\', "/");
        let usual = "cmake -S . -B build -G Ninja && cmake --build build";
        add(format!("PICO_SDK_PATH:PATH={}", sdk("sdk")));
        assert_eq!(build.next(usual, "old"), None);
        build.made_with("old", &build.compiler("old"));
        add(format!("PICO_SDK_PATH:PATH={}", sdk("gone")));
        assert_eq!(
            build.next(usual, "old").as_deref(),
            Some("cmake -S . -B build -G Ninja --fresh && cmake --build build")
        );

        add(format!("esp-idf_SOURCE_DIR:STATIC={}", sdk("gone")));
        assert_eq!(
            build.next("idf.py build", "old").as_deref(),
            Some("idf.py fullclean && idf.py build")
        );
        assert_eq!(build.next("idf.py -B other build", "old"), None);
    }

    #[test]
    fn a_preset_names_its_folder_and_its_generator() {
        let build = Build::new("preset");
        let presets = r#"{"configurePresets": [{"name": "debug", "binaryDir": "${sourceDir}/build"}],
            "buildPresets": [{"name": "debug", "configurePreset": "debug"}]}"#;
        fs::write(build.0.join("CMakePresets.json"), presets).unwrap();
        assert_eq!(
            build
                .next(
                    "cmake --preset debug && cmake --build --preset debug",
                    "new"
                )
                .as_deref(),
            Some("cmake --preset debug --fresh && cmake --build --preset debug")
        );
    }

    #[test]
    fn commands_that_do_not_prepare_the_build_stay() {
        let build = Build::new("others");
        for text in [
            "cmake --build build",
            "make all",
            "echo a; cmake -S . -B build",
            "cmake -S . -B other",
        ] {
            assert_eq!(build.next(text, "new"), None, "{text}");
        }
    }

    #[test]
    fn only_a_locked_build_replaces_a_working_ninja() {
        let build = Build::new("pinned-ninja");
        let ninja = tools::program_name(tools::Tool::Ninja);
        let old = build.0.join("old").join(&ninja);
        write_program(&old);
        write_program(&build.0.join("new").join(ninja));
        build.made_with("new", &old);
        let file = build.0.join("build/CMakeCache.txt");
        let cache = fs::read_to_string(&file)
            .unwrap()
            .replace("Unix Makefiles", "Ninja");
        fs::write(file, cache).unwrap();
        let command = "cmake -S . -B build && cmake --build build";
        assert!(build.next(command, "new").is_none());
        fs::write(build.0.join(tools::lock::FILE), "").unwrap();
        assert!(build.next(command, "new").unwrap().contains("--fresh"));
    }

    #[test]
    fn a_ninja_that_was_removed_is_looked_for_again() {
        let build = Build::new("ninja");
        build.made_with("old", &build.0.join("gone/ninja"));
        let fresh = build.next("cmake -S . -B build -G Ninja && cmake --build build", "old");
        assert_eq!(
            fresh.as_deref(),
            Some("cmake -S . -B build -G Ninja --fresh && cmake --build build")
        );
    }
}
