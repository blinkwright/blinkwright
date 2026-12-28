//! Zephyr's build tells much, but often not what to do, and it hides the place.
//! This reads its output again and answers both.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use api::Problem;

/// What the output of a build means.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Explained {
    pub problems: Vec<Problem>,
    /// What has no place in a file.
    pub hints: Vec<String>,
    /// Parts of Zephyr that are not installed.
    pub modules: Vec<String>,
}

/// `workspace` is the folder with `zephyr` and its modules.
pub(crate) fn zephyr(folder: &Path, workspace: Option<&Path>, output: &str) -> Explained {
    let reader = Reader {
        folder,
        modules: workspace.map(tools::ModuleIndex::new),
    };
    let mut explained = Explained::default();
    let mut add = |problem: Problem| {
        if !explained.problems.contains(&problem) {
            explained.problems.push(problem);
        }
    };
    for text in paragraphs(output) {
        reader.option(&text).into_iter().for_each(&mut add);
        reader.board(&text).into_iter().for_each(&mut add);
    }
    for line in output.lines() {
        reader.devicetree(line).into_iter().for_each(&mut add);
    }
    explained.hints.extend(moved(output));
    explained.hints.extend(reader.unknown_board(output));
    explained.modules = reader.missing_modules(output);
    if !explained.modules.is_empty() {
        explained.hints.push(format!(
            "Zephyr is installed without a part that this project needs: {}. Install it in \
             Project settings → What it needs, or with `blinkwright needs --install`.",
            explained.modules.join(", ")
        ));
    }
    let has_riscv = tools::can_have_riscv(folder);
    explained.hints.extend(no_riscv(output, has_riscv));
    explained.hints.extend(memory(output, true));
    explained.hints.extend(reader.devices(output));
    explained.hints.extend(reader.library(output));
    explained
}

/// The compiler for Arm gets the options of a RISC-V core.
fn no_riscv(output: &str, is_installed: bool) -> Option<String> {
    let mut lines = output.lines();
    let is_it = |line: &str| line.contains("arm-") && line.contains("-mabi=ilp32");
    if !lines.any(is_it) {
        return None;
    }
    let what = match is_installed {
        // Only the own command of a project does not begin again by itself.
        true => {
            "The build still uses the compiler of the last time, which only builds for Arm. Add \
             `-p always` after `west build` in the build command, build once, and take it out again."
        }
        false => {
            "One core of this chip is a RISC-V, and the compiler here only builds for Arm. Install \
             Zephyr's compilers in Project settings → What it needs, or with `blinkwright needs \
             --install`."
        }
    };
    Some(what.into())
}

/// What the build of any other project means.
pub(crate) fn other(folder: &Path, output: &str) -> Vec<String> {
    let mut hints: Vec<_> = moved(output).into_iter().collect();
    hints.extend(part_of_another(folder, output));
    if cfg!(windows) {
        let can_allow = can_allow_long_paths(folder, output);
        hints.extend(long_path(folder, output, can_allow));
    }
    hints.extend(missing_compiler(output));
    hints.extend(no_make(output));
    hints.extend(undeclared(output));
    hints.extend(system_calls(output));
    hints.extend(old_types(output));
    hints.extend(old_driver(folder, output));
    if project::system(folder) != project::System::Zephyr {
        hints.extend(memory(output, false));
    }
    hints
}

/// ESP-IDF 6 has removed drivers that version 5 already called old.
fn old_driver(folder: &Path, output: &str) -> Option<String> {
    let name = between(output, "fatal error: driver/", ": No such file")?;
    (project::system(folder) == project::System::EspIdf).then(|| {
        format!(
            "The installed ESP-IDF has no driver/{name}. The project was written for an older \
             version, such as 5. Look for a newer version of the part that uses it, or build the \
             project with that older ESP-IDF."
        )
    })
}

/// A folder of a larger project was opened, and CMake begins in the middle.
fn part_of_another(folder: &Path, output: &str) -> Option<String> {
    if !output.contains("No cmake_minimum_required command is present") {
        return None;
    }
    let is_zephyr = output.contains("Unknown CMake command \"zephyr_");
    let has_program = |path: &PathBuf| path.join("prj.conf").is_file();
    if is_zephyr && has_program(&folder.join("app")) {
        return Some(
            "This folder is a module for Zephyr, and its program lies in `app`. Open the folder \
             `app`."
                .into(),
        );
    }
    let above = folder.parent()?;
    above.join("CMakeLists.txt").is_file().then(|| {
        format!(
            "This folder is only a part of a larger project. Open the folder above it: {}",
            above.display()
        )
    })
}

/// Whether the build fails only because Windows does not allow long paths, and
/// would work if it did. See decision 24.
pub(crate) fn can_allow_long_paths(folder: &Path, output: &str) -> bool {
    // No program can start in a folder with more, whatever Windows allows.
    const LONGEST_FOLDER: usize = 240;
    cfg!(windows)
        // The `ar` of its SDK does not take them.
        && project::system(folder) != project::System::Zephyr
        && folder.as_os_str().len() <= LONGEST_FOLDER
        && long_path(folder, output, true).is_some()
        && !tools::long_paths_allowed()
}

/// GCC for Windows writes no file whose path has 260 letters or more, and says
/// nothing about it. The next program then misses the file.
fn long_path(folder: &Path, output: &str, can_allow: bool) -> Option<String> {
    const LONGEST: usize = 259;
    // Below `build`, where CMake tries the compiler.
    const TRIAL: usize = 90;
    let length = folder.as_os_str().len();
    let mut words = output.split(['"', '\'', ' ', '\n', '\r']);
    let is_path = |word: &str| {
        word.get(1..3)
            .is_some_and(|start| [":/", ":\\"].contains(&start))
    };
    let missing = output
        .lines()
        .filter(|line| line.contains("No such file or directory"));
    // Not a header, which a project can miss in any folder.
    let lacks_object = missing
        .clone()
        .any(|line| line.contains(".obj:") || line.contains(".o:"));
    // GCC could not create it. The folder is there, so only the length is left.
    let mut lacks_list = missing.map(|line| line.contains("opening dependency file"));
    let is_too_long = lacks_list.any(|is_it| is_it)
        || (lacks_object && length + TRIAL > LONGEST)
        || words.any(|word| is_path(word) && word.chars().count() > LONGEST);
    let advice = match can_allow {
        true => {
            "Allow long paths in Windows with the button above this output or with `blinkwright \
             allow-long-paths`, or move the project to a shorter folder, such as C:\\work."
        }
        false => "Move the project to a shorter folder, such as C:\\work.",
    };
    (output.contains("No such file or directory") && is_too_long).then(|| {
        format!(
            "The path of this folder is too long for the compiler on Windows: it has {length} \
             letters, and the names of the built files come after it. {advice}"
        )
    })
}

/// The build command replaces most paths of another computer, but not those in
/// files that the makefile includes.
fn missing_compiler(output: &str) -> Option<String> {
    let path = output.lines().find_map(|line| {
        let line = line.strip_prefix("make: ")?;
        let (path, _) = line.split_once(": No such file or directory")?;
        (path.contains('/') && path.contains("arm-none-eabi")).then_some(path)
    })?;
    let folder = path.rsplit_once('/')?.0;
    Some(format!(
        "The Makefile names a compiler in {folder}, which is not on this computer. Remove that \
         path from the Makefile, and `make` uses the compiler of Blinkwright."
    ))
}

fn no_make(output: &str) -> Option<String> {
    is_make_missing(output).then(|| {
        "This computer has no `make`. Project settings → What it needs tells how to go on.".into()
    })
}

/// Windows says it in the language of the user, always with the name in quotes.
pub(crate) fn is_make_missing(output: &str) -> bool {
    let says = |text| output.contains(text);
    let in_quotes = says("'make'") || says("\"make\"");
    let runs = output.lines().any(|line| line.starts_with("make"));
    says("make: not found") || says("make: command not found") || (in_quotes && !runs)
}

/// GCC 14 made errors of what were warnings for thirty years.
fn undeclared(output: &str) -> Option<String> {
    output
        .contains("[-Wimplicit-function-declaration]")
        .then(|| {
            "Newer compilers refuse a function that is used before it was declared. Include its \
         header, such as `<stdio.h>` for `printf`."
                .into()
        })
}

/// The C library asks for an operating system.
fn system_calls(output: &str) -> Option<String> {
    let is_missing = ["_kill", "_getpid", "_sbrk", "_exit"]
        .iter()
        .any(|name| output.contains(&format!("undefined reference to `{name}'")));
    is_missing.then(|| {
        "The C library looks for functions of an operating system. Add `-specs=nosys.specs` to the \
         options of the linker, which brings empty ones."
            .into()
    })
}

fn old_types(output: &str) -> Option<String> {
    output.contains("unknown type name 'caddr_t'").then(|| {
        "The file was written for an older compiler. Add `#include <sys/types.h>` at its top."
            .into()
    })
}

/// Kconfig breaks its sentences into lines, with an empty one between two.
fn paragraphs(output: &str) -> Vec<String> {
    let mut all = vec![String::new()];
    for line in output.lines().map(str::trim) {
        let begins = line.starts_with("warning: ") || line.contains(": warning: attempt");
        if line.is_empty() || begins {
            all.push(String::new());
        }
        let last = all.last_mut().expect("never empty");
        if !last.is_empty() {
            last.push(' ');
        }
        last.push_str(line);
    }
    all.retain(|text| !text.is_empty());
    all
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(start)?;
    Some(rest.split_once(end)?.0)
}

fn problem(is_error: bool, file: PathBuf, line: u32, message: String) -> Problem {
    Problem {
        error: is_error,
        file,
        line,
        column: 1,
        message,
    }
}

struct Reader<'a> {
    folder: &'a Path,
    modules: Option<tools::ModuleIndex<'a>>,
}

impl Reader<'_> {
    /// What Kconfig says about one option.
    fn option(&self, text: &str) -> Option<Problem> {
        if let Some((place, name)) = text.split_once(": warning: attempt to assign the value ") {
            let name = between(name, "undefined symbol ", " ")
                .or_else(|| name.split("undefined symbol ").nth(1))?;
            let (file, line) = place.rsplit_once(':')?;
            let message = format!(
                "This version of Zephyr has no option CONFIG_{name}. Check how it is written, or \
                 whether it has a new name"
            );
            return Some(problem(
                true,
                self.folder.join(file),
                line.parse().ok()?,
                message,
            ));
        }
        let text = text.strip_prefix("warning: ")?;
        if let Some(name) = between(text, "Deprecated symbol ", " is enabled") {
            let (file, line) = self.assignment(name)?;
            let message = format!("CONFIG_{name} is old, and a later version of Zephyr removes it");
            return Some(problem(false, file, line, message));
        }
        let (name, _) = text.split_once(" (defined at ")?;
        let place = between(text, "(defined at ", ")")?;
        if text.contains("defined without a type") {
            // The path of the project may be relative to Zephyr.
            let (file, line) = place.split(", ").find_map(|place| {
                let (file, line) = place.rsplit_once(':')?;
                let file = PathBuf::from(file);
                file.starts_with(self.folder).then_some((file, line))
            })?;
            let message = format!(
                "This version of Zephyr has no option {name}, or defines it elsewhere. Remove its \
                 entry, or give it a new name"
            );
            return Some(problem(true, file, line.parse().ok()?, message));
        }
        let asked = between(text, "was assigned the value '", "'")?;
        let (file, line) = self.assignment(name)?;
        let message = match self.missing_module(place) {
            Some(part) => format!(
                "CONFIG_{name} needs the part \"{part}\" of Zephyr, which is not installed. The \
                 build output tells how"
            ),
            None => {
                let needs = between(text, "unsatisfied dependencies: ", ". See");
                let needs = needs.unwrap_or_default().split(", ").filter_map(needed);
                let needs: Vec<_> = needs.collect();
                match needs.is_empty() {
                    true => format!("CONFIG_{name} cannot be {asked} here"),
                    false => format!("CONFIG_{name}={asked} needs {}", needs.join(" and ")),
                }
            }
        };
        Some(problem(true, file, line, message))
    }

    /// Where the project sets an option.
    fn assignment(&self, name: &str) -> Option<(PathBuf, u32)> {
        let boards = fs::read_dir(self.folder.join("boards"))
            .into_iter()
            .flatten();
        let boards = boards.flatten().map(|entry| entry.path());
        let boards = boards.filter(|path| path.extension().is_some_and(|e| e == "conf"));
        let files = [self.folder.join("prj.conf")].into_iter().chain(boards);
        let start = format!("CONFIG_{name}=");
        files.into_iter().find_map(|file| {
            let text = fs::read_to_string(&file).ok()?;
            let lines = text.lines().enumerate();
            let (index, _) = lines
                .filter(|(_, line)| line.trim_start().starts_with(&start))
                .last()?;
            Some((file, index as u32 + 1))
        })
    }

    /// Options of a part of Zephyr that was not downloaded are known, but
    /// nothing can turn them on.
    fn missing_module(&self, place: &str) -> Option<String> {
        let name = place.strip_prefix("modules/")?.split('/').next()?;
        if !self.modules.as_ref()?.missing(name) {
            return None;
        }
        Some(name.to_owned())
    }

    /// All parts that the build missed.
    fn missing_modules(&self, output: &str) -> Vec<String> {
        let places = output.split("(defined at ").skip(1);
        let mut names: BTreeSet<_> = places
            .filter_map(|place| self.missing_module(place))
            .collect();
        // CMake only says that it cannot make a folder in an empty path.
        if output.contains("bootloader/mcuboot-prefix") {
            names.extend(self.missing_module("modules/mcuboot"));
        }
        names.into_iter().collect()
    }

    /// `board.yml` has rules that became stricter with time.
    fn board(&self, text: &str) -> Option<Problem> {
        let (_, rest) = text.split_once("Malformed board YAML file: ")?;
        let end = rest.find("board.yml")? + "board.yml".len();
        let file = PathBuf::from(&rest[..end]);
        let content = fs::read_to_string(&file).ok()?;
        let mut lines = content.lines().enumerate();
        let name = lines.find(|(_, line)| line.trim_start_matches([' ', '-']).starts_with("name:"));
        if let Some((index, _)) = name.filter(|_| !content.contains("full_name:")) {
            let message = "This version of Zephyr wants a name for people too. Add a line below, \
                           such as `full_name: My board`";
            return Some(problem(true, file, index as u32 + 1, message.into()));
        }
        let why = rest[end..].split("Call Stack").next().unwrap_or_default();
        let message = format!("Zephyr cannot read this board:{why}");
        Some(problem(true, file, 1, message.trim_end().into()))
    }

    /// `devicetree error: /x/app.overlay:1 (column 18): parse error: malformed value`
    fn devicetree(&self, line: &str) -> Option<Problem> {
        let rest = line.trim().strip_prefix("devicetree error: ")?;
        let (place, rest) = rest.split_once(" (column ")?;
        let (column, message) = rest.split_once("): ")?;
        let (file, number) = place.rsplit_once(':')?;
        let message = message.trim_start_matches("parse error: ");
        let message = match between(message, "undefined node label '", "'") {
            Some(label) => format!(
                "This board has no node with the label {label}. Another board may name it \
                 differently"
            ),
            None => message.to_owned(),
        };
        let place = self.folder.join(file);
        Some(Problem {
            column: column.parse().ok()?,
            ..problem(true, place, number.parse().ok()?, message)
        })
    }

    fn unknown_board(&self, output: &str) -> Option<String> {
        let name = between(output, "No board named '", "' found")?;
        Some(format!(
            "This Zephyr has no board {name}. Choose one in Project settings → Target. If it is a \
             board of your own, its folder belongs into `boards` of the project."
        ))
    }

    /// A device of the devicetree without a driver is only a number to the linker.
    fn devices(&self, output: &str) -> Vec<String> {
        const MARK: &str = "__device_dts_ord_";
        let numbers = output.split(MARK).skip(1).filter_map(|rest| {
            let end = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            rest[..end].parse::<u32>().ok()
        });
        let is_missing = output.contains(&format!("undefined reference to `{MARK}"));
        let numbers: BTreeSet<_> = numbers.filter(|_| is_missing).collect();
        let nodes = match numbers.is_empty() {
            true => String::new(),
            false => self.nodes().unwrap_or_default(),
        };
        let path = |number: u32| {
            nodes.lines().find_map(|line| {
                let mut words = line.trim_start_matches([' ', '*']).split_whitespace();
                let is_it = words.next()?.parse() == Ok(number);
                words.next().filter(|path| is_it && path.starts_with('/'))
            })
        };
        let hints = numbers.into_iter().filter_map(|number| {
            let path = path(number)?;
            let option = match driver(path) {
                Some(option) => format!("`CONFIG_{option}=y`"),
                None => "the option of its driver".into(),
            };
            Some(format!(
                "The program uses {path}, but no driver for it was built. Add {option} to \
                 prj.conf, and look in the devicetree that the node has status = \"okay\"."
            ))
        });
        hints.collect()
    }

    /// The file that lists the numbers. With a bootloader there are several.
    fn nodes(&self) -> Option<String> {
        let build = tools::output_folder(self.folder);
        let images = fs::read_dir(&build).into_iter().flatten().flatten();
        let images = images.map(|entry| entry.path().join("zephyr"));
        let mut outputs = [build.join("zephyr")].into_iter().chain(images);
        outputs.find_map(|output| {
            let generated = output.join("include/generated");
            let file = "devicetree_generated.h";
            let new = fs::read_to_string(generated.join("zephyr").join(file));
            new.or_else(|_| fs::read_to_string(generated.join(file)))
                .ok()
        })
    }

    /// The compiler of Arm comes without the C library that the SDK of Zephyr has.
    fn library(&self, output: &str) -> Option<String> {
        const POSIX: [&str; 5] = ["strdup", "strndup", "strtok_r", "gmtime_r", "localtime_r"];
        const LARGE: [&str; 9] = [
            "atof", "strtod", "strtof", "sscanf", "strpbrk", "strtok", "strcspn", "asctime",
            "ctime",
        ];
        let missing = |names: &[&str]| -> Vec<String> {
            let is_missing = |name: &&&str| {
                output.contains(&format!("implicit declaration of function '{name}'"))
            };
            let names = names.iter().filter(is_missing);
            names.map(|name| format!("`{name}`")).collect()
        };
        let config = fs::read_to_string(tools::output_folder(self.folder).join("zephyr/.config"));
        let is_minimal = config.is_ok_and(|text| text.contains("CONFIG_MINIMAL_LIBC=y"));
        let (large, posix) = (missing(&LARGE), missing(&POSIX));
        if is_minimal && !(large.is_empty() && posix.is_empty()) {
            let names = [large, posix].concat().join(", ");
            return Some(format!(
                "Zephyr's small C library does not have {names}. Add `CONFIG_NEWLIB_LIBC=y` to \
                 prj.conf for the complete one."
            ));
        }
        (!posix.is_empty()).then(|| {
            format!(
                "{} belongs to POSIX. Add `target_compile_definitions(app PRIVATE \
                 _POSIX_C_SOURCE=200809L)` to CMakeLists.txt.",
                posix.join(", ")
            )
        })
    }
}

/// `HAS_SEGGER_RTT (=n)`. Numbers and what is there already help nobody.
fn needed(text: &str) -> Option<String> {
    let (name, value) = text.rsplit_once(" (=")?;
    let is_name = |c: u8| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_';
    let is_option = name.bytes().all(is_name) && name.bytes().any(|c| c.is_ascii_uppercase());
    match is_option {
        true => Some(match value.trim_end_matches(')') {
            "n" => format!("CONFIG_{name}, which is off"),
            value => format!("CONFIG_{name}, which is {value}"),
        }),
        false if name.bytes().all(|c| c.is_ascii_digit()) => None,
        false => Some(name.to_owned()),
    }
}

/// CMake refuses a build folder that came along with a copied project.
fn moved(output: &str) -> Option<String> {
    let is_moved = output.contains("The current CMakeCache.txt directory")
        && output.contains("is different than the directory");
    is_moved.then(|| {
        "This project was copied or moved after its last build. Delete its folder `build`, which \
         only has generated files, and build again."
            .into()
    })
}

fn memory(output: &str, is_zephyr: bool) -> Vec<String> {
    let mut hints = BTreeSet::new();
    for line in output.lines() {
        let place = between(line, "region `", "' overflowed by ");
        let bytes = between(line, "' overflowed by ", " bytes");
        if let (Some(place), Some(Ok(bytes))) = (place, bytes.map(str::parse::<u64>)) {
            let advice = match place {
                "RAM" if !is_zephyr => "Make buffers, the heap and the stacks smaller",
                _ if !is_zephyr => {
                    "Optimize for size with -Os, or turn off what the program does not use. A \
                     newer compiler can also make it larger"
                }
                "RAM" => "Make buffers and the stacks in prj.conf smaller",
                _ => {
                    "Turn off options in prj.conf, or give the program a larger partition in the \
                     devicetree"
                }
            };
            hints.insert(format!(
                "The program needs {bytes} bytes more than fit into {place}. {advice}."
            ));
        }
    }
    hints.into_iter().collect()
}

/// The option that turns on the drivers for this kind of device.
fn driver(path: &str) -> Option<&'static str> {
    let name = path.rsplit('/').next()?.split('@').next()?;
    let kinds = [
        ("gpio", "GPIO"),
        ("i2c", "I2C"),
        ("spi", "SPI"),
        ("uart", "SERIAL"),
        ("adc", "ADC"),
        ("pwm", "PWM"),
        ("watchdog", "WATCHDOG"),
        ("flash-controller", "FLASH"),
        ("usb", "USB_DEVICE_STACK_NEXT"),
    ];
    let mut kinds = kinds.into_iter();
    kinds.find_map(|(start, option)| name.starts_with(start).then_some(option))
}

#[cfg(test)]
mod tests;
