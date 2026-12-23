//! Build options of projects that Blinkwright did not create, such as those of
//! STM32CubeMX. Two marked blocks in CMakeLists.txt add to what the project
//! sets itself. Nothing outside of them is changed.

use std::{fs, ops::Range, path::Path};

use super::{
    EXPORTS_END, FLOAT, GC, Options, check_folders, check_libraries, check_linker_flags, take,
    words,
};

const START: &str =
    "# Build options of Blinkwright. Change them in the window under Build options.\n";
const END: &str = "# End of the build options of Blinkwright.\n";
const FILES_START: &str =
    "# Files after the build, from Blinkwright. Change them in the window under Build options.\n";
const FILES_END: &str = "# End of the files after the build.\n";
const COMPILE: &str = "add_compile_options(";
const DEFINE: &str = "add_compile_definitions(";
const INCLUDE: &str = "include_directories(\"${CMAKE_CURRENT_SOURCE_DIR}/";
const LINK: &str = "add_link_options(";
const LIBRARIES: &str = "link_libraries(";
const SECTIONS: &str = "-ffunction-sections -fdata-sections";
const NANO: &str = "--specs=nano.specs";
const USAGE: &str = "-Wl,--print-memory-usage";
const MAP: &str = "-Wl,-Map=firmware.map";
const CROSS: &str = "-Wl,-Map=firmware.map,--cref";
/// Options of the directory count only for what is created after them.
const TARGETS: [&str; 3] = ["add_executable(", "add_library(", "add_subdirectory("];
const LARGEST_FILE: u64 = 256 * 1024;

const NO_PLACE: &str = "This CMakeLists.txt does not create a program after its project() line, so there is no place for build options. Open the CMakeLists.txt in the folder of the project, or edit this one directly.";
const CHANGED: &str = "The lines between the marks of Blinkwright were changed by hand. Edit them in the source, or delete them with their marks to use this window again.";
const KCONFIG: &str =
    "This project keeps its options in Kconfig. Choose Project → Build Options… to change them.";
const NO_PROGRAM: &str = "Blinkwright writes a map, HEX and BIN only if CMakeLists.txt creates exactly one program with add_executable.";

/// What the files of the project set already, so it needs no switch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Already {
    pub gc_sections: bool,
    pub nano: bool,
    pub map: bool,
    pub memory_usage: bool,
}

/// Looks also into the toolchain files, where CubeMX has its options.
pub fn already(path: &Path, text: &str) -> Already {
    let mut all = outside(text);
    let files = path.parent().map(|folder| folder.join("cmake"));
    let files = files.and_then(|folder| fs::read_dir(folder).ok());
    for entry in files.into_iter().flatten().flatten().take(32) {
        let file = entry.path();
        // CubeMX writes one for each compiler. GCC is the one that is used here.
        let fits = file.extension().is_some_and(|kind| kind == "cmake")
            && !entry.file_name().to_string_lossy().contains("clang");
        if fits && entry.metadata().is_ok_and(|m| m.len() <= LARGEST_FILE) {
            all.push_str(&fs::read_to_string(file).unwrap_or_default());
        }
    }
    let mut lines = all
        .lines()
        .map(str::trim_start)
        .filter(|l| !l.starts_with('#'));
    let mut found = Already::default();
    lines.by_ref().for_each(|line| {
        found.gc_sections |= line.contains("--gc-sections");
        found.nano |= line.contains("nano.specs");
        found.map |= line.contains("-Map=") || line.contains("pico_add_extra_outputs");
        found.memory_usage |= line.contains("--print-memory-usage");
    });
    found
}

/// The text without the blocks of Blinkwright.
fn outside(text: &str) -> String {
    let mut rest = text.replace("\r\n", "\n");
    for (start, end) in [(START, END), (FILES_START, FILES_END)] {
        if let Ok(Some(span)) = block(&rest, start, end) {
            rest.replace_range(span, "");
        }
    }
    rest
}

fn block(text: &str, start: &str, end: &str) -> Result<Option<Range<usize>>, String> {
    let mut starts = text.match_indices(start);
    let Some((from, _)) = starts.next() else {
        return if text.contains(end) {
            Err(CHANGED.into())
        } else {
            Ok(None)
        };
    };
    let length = text[from..].find(end).ok_or(CHANGED)? + end.len();
    if starts.next().is_some() {
        return Err(CHANGED.into());
    }
    Ok(Some(from..from + length))
}

/// The place before the first target, above the comment that belongs to it.
fn place(text: &str) -> Result<usize, String> {
    if text.contains("find_package(Zephyr") || text.contains("/tools/cmake/project.cmake") {
        return Err(KCONFIG.into());
    }
    let mut at = 0;
    let mut has_project = false;
    let mut comment = None;
    for line in text.split_inclusive('\n') {
        if line.starts_with('#') {
            comment.get_or_insert(at);
        } else if has_project && TARGETS.iter().any(|start| line.starts_with(start)) {
            return Ok(comment.unwrap_or(at));
        } else {
            comment = None;
            has_project |= line.starts_with("project(");
        }
        at += line.len();
    }
    Err(NO_PLACE.into())
}

/// The only program that the file creates.
fn program(text: &str) -> Option<&str> {
    let mut found = text
        .lines()
        .filter_map(|line| line.strip_prefix("add_executable("));
    let name = found.next()?.split([' ', ')', '\t']).next()?;
    let plain = |c: u8| c.is_ascii_alphanumeric() || b"_-.${}".contains(&c);
    (found.next().is_none() && !name.is_empty() && name.bytes().all(plain)).then_some(name)
}

/// Whether an own rule of the project makes HEX or BIN files.
fn exports_itself(text: &str) -> bool {
    text.lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with('#'))
        .any(|line| {
            line.to_ascii_lowercase().contains("objcopy") || line.contains("pico_add_extra_outputs")
        })
}

fn unset() -> Options {
    Options {
        optimization: "default".into(),
        debug: "default".into(),
        warnings: "default".into(),
        lto: false,
        defines: Vec::new(),
        includes: Vec::new(),
        gc_sections: false,
        nano: false,
        float_printf: false,
        c_heap: false,
        libraries: Vec::new(),
        linker_flags: Vec::new(),
        map: "off".into(),
        memory_usage: false,
        hex: false,
        bin: false,
        bin_fill: "00".into(),
        export_name: "firmware".into(),
    }
}

fn compiler_flags(options: &Options) -> Result<Vec<String>, String> {
    let mut flags = Vec::new();
    match options.optimization.as_str() {
        "default" => {}
        level if crate::OPTIMIZATIONS.contains(&level) => flags.push(format!("-{level}")),
        _ => return Err("Choose default, Og, O0, O1, O2, O3 or Os.".into()),
    }
    match options.debug.as_str() {
        "default" => {}
        "g0" | "g1" | "g3" => flags.push(format!("-{}", options.debug)),
        _ => return Err("Choose default, g0, g1 or g3 for debug information.".into()),
    }
    let warnings = match options.warnings.as_str() {
        "default" => "",
        "basic" => "-Wall",
        "extra" => "-Wall -Wextra",
        "strict" => "-Wall -Wextra -Werror",
        _ => return Err("Choose default, basic, extra or strict warnings.".into()),
    };
    flags.extend(words(warnings));
    if options.lto {
        flags.push("-flto".into());
    }
    if options.gc_sections {
        flags.extend(words(SECTIONS));
    }
    if options.nano {
        flags.push(NANO.into());
    }
    Ok(flags)
}

fn linker_flags(options: &Options) -> Result<Vec<String>, String> {
    check_linker_flags(&options.linker_flags)?;
    let map = match options.map.as_str() {
        "off" => None,
        "on" => Some(MAP),
        "cross" => Some(CROSS),
        _ => return Err("Choose off, on or cross for the linker map.".into()),
    };
    let own = [
        options.lto.then_some("-flto"),
        options.nano.then_some(NANO),
        options.gc_sections.then_some(GC),
        options.float_printf.then_some(FLOAT),
        map,
        options.memory_usage.then_some(USAGE),
    ];
    let own = own.into_iter().flatten().map(String::from);
    Ok(own.chain(options.linker_flags.iter().cloned()).collect())
}

fn render(options: &Options) -> Result<String, String> {
    crate::templates::validate_defines(&options.defines)?;
    check_folders(&options.includes)?;
    check_libraries(&options.libraries)?;
    if options.c_heap {
        return Err(
            "The C library heap is a setting of Blinkwright's own starters. In this project, sysmem.c or the linker script decides it."
                .into(),
        );
    }
    let mut lines = String::new();
    let mut line = |start: &str, words: &[String]| {
        if !words.is_empty() {
            lines.push_str(&format!("{start}{})\n", words.join(" ")));
        }
    };
    line(COMPILE, &compiler_flags(options)?);
    line(DEFINE, &options.defines);
    for folder in &options.includes {
        line(INCLUDE, &[format!("{folder}\"")]);
    }
    line(LINK, &linker_flags(options)?);
    line(LIBRARIES, &options.libraries);
    Ok(if lines.is_empty() {
        lines
    } else {
        format!("{START}{lines}{END}")
    })
}

fn render_files(options: &Options, program: Option<&str>) -> Result<String, String> {
    // The name is checked even if nothing uses it yet.
    let program_name = program.unwrap_or("firmware");
    let lines = options.export_lines(program_name)?;
    if lines.is_empty() {
        return Ok(lines);
    }
    program.ok_or(NO_PROGRAM)?;
    Ok(format!("{FILES_START}{lines}{FILES_END}"))
}

/// Guesses are safe, because the caller renders them and compares.
fn guess(first: &str, files: &str) -> Options {
    let mut options = unset();
    let mut rest = first.strip_prefix(START).unwrap_or_default();
    for flag in words(take(&mut rest, COMPILE, ")").unwrap_or_default()) {
        match flag.as_str() {
            "-g0" | "-g1" | "-g3" => options.debug = flag[1..].into(),
            "-Wall" => options.warnings = "basic".into(),
            "-Wextra" => options.warnings = "extra".into(),
            "-Werror" => options.warnings = "strict".into(),
            "-flto" => options.lto = true,
            "-ffunction-sections" => options.gc_sections = true,
            NANO => options.nano = true,
            _ if flag.starts_with("-O") => options.optimization = flag[1..].into(),
            _ => {}
        }
    }
    options.defines = words(take(&mut rest, DEFINE, ")").unwrap_or_default());
    while let Some(folder) = take(&mut rest, INCLUDE, "\")") {
        options.includes.push(folder.into());
    }
    for flag in words(take(&mut rest, LINK, ")").unwrap_or_default()) {
        match flag.as_str() {
            "-flto" | NANO | GC => {}
            FLOAT => options.float_printf = true,
            MAP => options.map = "on".into(),
            CROSS => options.map = "cross".into(),
            USAGE => options.memory_usage = true,
            _ => options.linker_flags.push(flag),
        }
    }
    options.libraries = words(take(&mut rest, LIBRARIES, ")").unwrap_or_default());
    let exports = files
        .strip_prefix(FILES_START)
        .and_then(|text| text.split_once(EXPORTS_END));
    if let Some((exports, _)) = exports {
        options.read_exports(exports);
    }
    options
}

struct Parsed {
    options: Options,
    first: Option<Range<usize>>,
    files: Option<Range<usize>>,
}

fn parse(text: &str) -> Result<Parsed, String> {
    let first = block(text, START, END)?;
    let files = block(text, FILES_START, FILES_END)?;
    let part = |span: &Option<Range<usize>>| span.clone().map_or("", |span| &text[span]);
    let options = guess(part(&first), part(&files));
    let same = render(&options).is_ok_and(|new| new == part(&first))
        && render_files(&options, program(text)).is_ok_and(|new| new == part(&files));
    if !same {
        return Err(CHANGED.into());
    }
    if first.is_none() {
        place(text)?;
    }
    Ok(Parsed {
        options,
        first,
        files,
    })
}

pub(super) fn read(text: &str) -> Result<Options, String> {
    parse(text).map(|parsed| parsed.options)
}

pub(super) fn outputs_editable(text: &str) -> bool {
    parse(text).is_ok() && program(text).is_some() && !exports_itself(&outside(text))
}

/// `text` has only `\n` at the ends of its lines.
pub(super) fn draft(path: &Path, text: &str, options: &Options) -> Result<String, String> {
    if options.nano && already(path, text).nano {
        // GCC stops with "attempt to rename spec" if it is named twice.
        return Err("The project uses the small C library already, so leave this off.".into());
    }
    let parsed = parse(text)?;
    let files_changed = options.exports_differ(&parsed.options);
    if files_changed && exports_itself(&outside(text)) {
        return Err(super::OWN_OUTPUTS.into());
    }
    if options.map != "off" && program(text).is_none() {
        return Err(NO_PROGRAM.into());
    }
    let first = render(options)?;
    let files = render_files(options, program(text))?;
    let mut result = text.to_owned();
    // From the end, so that the first place stays where it is.
    match parsed.files {
        Some(span) => {
            // The empty line before it was added together with it.
            let gap = files.is_empty() && result[..span.start].ends_with("\n\n");
            result.replace_range(span.start - usize::from(gap)..span.end, &files);
        }
        None if files.is_empty() => {}
        None => {
            if !result.ends_with('\n') {
                result.push('\n');
            }
            result.push('\n');
            result.push_str(&files);
        }
    }
    match parsed.first {
        Some(span) => {
            let gap = first.is_empty() && result[span.end..].starts_with('\n');
            result.replace_range(span.start..span.end + usize::from(gap), &first);
        }
        None if first.is_empty() => {}
        None => result.insert_str(place(text)?, &format!("{first}\n")),
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::super::{Kind, draft, kind, outputs_editable, patch, read};
    use super::already;
    use serde_json::json;
    use std::path::Path;

    /// As STM32CubeMX 6.19 writes it, without some comments.
    const CUBEMX: &str = r#"cmake_minimum_required(VERSION 3.22)

# Set the project name
set(CMAKE_PROJECT_NAME sensor)

# Core project settings
project(${CMAKE_PROJECT_NAME})

# Create an executable object type
add_executable(${CMAKE_PROJECT_NAME})

# Add STM32CubeMX generated sources
add_subdirectory(cmake/stm32cubemx)

# Add linked libraries
target_link_libraries(${CMAKE_PROJECT_NAME}
    stm32cubemx

    # Add user defined libraries
)
"#;

    #[test]
    fn changes_the_options_of_a_cubemx_project_and_takes_them_back() {
        let path = Path::new("CMakeLists.txt");
        assert_eq!(kind(CUBEMX), Kind::Own);
        let original = read(path, CUBEMX).unwrap();
        assert_eq!(original.optimization, "default");
        assert_eq!(draft(path, CUBEMX, &original).unwrap(), CUBEMX);
        let edit = json!({"optimization":"Os","debug":"g3","warnings":"extra","lto":true,
            "defines":["LED=1","FAST"],"includes":["My headers","lib/inc"],"nano":true,
            "float_printf":true,"libraries":["m"],"linker_flags":["-Wl,--no-warn-rwx-segments"],
            "gc_sections":true,"map":"cross","memory_usage":true,
            "hex":true,"bin":true,"bin_fill":"FF","export_name":"app-1.2"});
        for source in [CUBEMX.to_owned(), CUBEMX.replace('\n', "\r\n")] {
            let edited = patch(path, &source, edit.clone()).unwrap();
            let options = edited.find("add_compile_options(-Os -g3").unwrap();
            assert!(options < edited.find("# Create an executable").unwrap());
            assert!(edited.contains("TARGET ${CMAKE_PROJECT_NAME} POST_BUILD"));
            assert!(edited.contains("\"$<TARGET_FILE:${CMAKE_PROJECT_NAME}>\" app-1.2.hex"));
            let changed = read(path, &edited).unwrap();
            let mut expected = json!(original);
            let all = expected.as_object_mut().unwrap();
            all.extend(edit.as_object().unwrap().clone());
            assert_eq!(json!(changed), expected);
            assert_eq!(draft(path, &edited, &original).unwrap(), source);
        }
    }

    #[test]
    fn leaves_own_lines_alone_and_says_what_to_do() {
        let path = Path::new("CMakeLists.txt");
        let edited = patch(path, CUBEMX, json!({"optimization":"Os"})).unwrap();
        let by_hand = edited.replace("(-Os)", "(-Os -fno-inline)");
        assert!(read(path, &by_hand).unwrap_err().contains("by hand"));
        let zephyr = "find_package(Zephyr)\nproject(a)\nadd_library(x)\n";
        assert!(read(path, zephyr).unwrap_err().contains("Kconfig"));
        assert!(read(path, "add_library(x)\n").is_err());

        let several = CUBEMX.replace(
            "add_subdirectory",
            "add_executable(other)\nadd_subdirectory",
        );
        assert!(!outputs_editable(path, &several));
        assert!(patch(path, &several, json!({"hex":true})).is_err());
        assert!(patch(path, &several, json!({"map":"on"})).is_err());
        assert!(patch(path, &several, json!({"lto":true})).is_ok());

        let own = format!("{CUBEMX}add_custom_command(TARGET a COMMAND ${{CMAKE_OBJCOPY}})\n");
        assert!(!outputs_editable(path, &own) && outputs_editable(path, CUBEMX));
        assert!(patch(path, &own, json!({"bin":true})).is_err());
        assert!(patch(path, CUBEMX, json!({"c_heap":true})).is_err());
        assert!(patch(path, CUBEMX, json!({"defines":["A)"]})).is_err());
    }

    #[test]
    fn finds_what_the_toolchain_file_sets_already() {
        let folder = crate::tests::folder("own-build-options");
        std::fs::create_dir_all(folder.join("cmake")).unwrap();
        let path = folder.join("CMakeLists.txt");
        assert_eq!(already(&path, CUBEMX), Default::default());
        let flags = "set(F \"--specs=nano.specs\")\nset(F \"-Wl,-Map=a.map -Wl,--gc-sections\")\n# --print-memory-usage\n";
        std::fs::write(folder.join("cmake/gcc-arm-none-eabi.cmake"), flags).unwrap();
        let found = already(&path, CUBEMX);
        assert!(found.nano && found.map && found.gc_sections && !found.memory_usage);
        let twice = patch(&path, CUBEMX, json!({"nano":true}));
        assert!(twice.unwrap_err().contains("already"));
        assert!(patch(&path, CUBEMX, json!({"float_printf":true})).is_ok());
        // Its own block is no setting of the project.
        let edited = patch(&path, CUBEMX, json!({"memory_usage":true})).unwrap();
        assert!(!already(&path, &edited).memory_usage);
    }
}
