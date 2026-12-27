//! CMake keeps the first compiler of a build folder for ever, also if the user
//! chose another one since then, and says nothing about it.

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

use project::Project;

/// Which compiler began a build folder anew. `--fresh` leaves this file.
const NOTE: &str = ".blinkwright-compiler";
const COMPILER: &str = "arm-none-eabi-gcc";

pub(crate) struct Fresh {
    pub command: String,
    /// What the user reads about it.
    pub reason: String,
}

/// The build command that lets CMake look for its programs again, if the build
/// folder has others than those in the search path `path`.
pub(crate) fn command(folder: &Path, command: &str, path: &OsStr) -> Option<Fresh> {
    let (configure, rest) = match command.split_once("&&") {
        Some((configure, rest)) => (configure.trim_end(), format!(" &&{rest}")),
        None => (command.trim_end(), String::new()),
    };
    let build = build_folder(folder, configure)?;
    let cache = fs::read_to_string(build.join("CMakeCache.txt")).ok()?;
    let entry = |name: &str| {
        let mut entries = cache.lines().filter_map(|line| line.split_once('='));
        entries.find_map(|(key, value)| (key.split(':').next() == Some(name)).then_some(value))
    };
    let reason = match other_compiler(&build, entry, path) {
        Some((before, now)) => {
            if is_too_old(path) {
                return Some(Fresh {
                    command: command.to_owned(),
                    reason: format!(
                        "This build still uses the compiler {}. To build with {}, delete the \
                         folder {}, which only has generated files.\n",
                        before.display(),
                        now.display(),
                        build.display()
                    ),
                });
            }
            let note = build.join(NOTE);
            let text = now.to_string_lossy().into_owned();
            // A project can name a compiler with its whole path. It would get
            // the same again, with each build.
            if fs::read_to_string(&note).is_ok_and(|before| before == text) {
                return None;
            }
            storage::replace(&note, &text).ok()?;
            format!(
                "The last build used the compiler {}. CMake begins anew with {}.\n",
                before.display(),
                now.display()
            )
        }
        None => {
            let ninja = entry("CMAKE_MAKE_PROGRAM").map(Path::new)?;
            if !ninja.is_absolute() || ninja.is_file() || is_too_old(path) {
                return None;
            }
            format!(
                "{} is no longer there. CMake begins anew.\n",
                ninja.display()
            )
        }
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
    let real = |path: &Path| dunce::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    (real(&before) != real(&now)).then_some((before, now))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Build(PathBuf);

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
                fs::write(build.compiler(folder), "").unwrap();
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
            command(&self.0, text, &path).map(|fresh| fresh.command)
        }
    }

    impl Drop for Build {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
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
