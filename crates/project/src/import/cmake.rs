//! Writes the CMake files for a project of another tool, with the same options.

use super::Candidate;

/// What the compiler and the linker of the project are told.
#[derive(Clone, Debug, PartialEq)]
pub struct Flags {
    /// If the project tells it. Otherwise the family of the chip does.
    pub core: Option<String>,
    pub fpu: Option<String>,
    pub float_abi: String,
    pub optimization: String,
    pub debug: String,
    pub c_standard: String,
    pub cpp_standard: String,
    pub c_flags: Vec<String>,
    pub cpp_flags: Vec<String>,
    pub linker_flags: Vec<String>,
    pub libraries: Vec<String>,
    pub library_folders: Vec<String>,
    pub print_floats: bool,
    pub scan_floats: bool,
    pub nano: bool,
}

pub fn files(
    candidate: &Candidate,
    flags: &Flags,
    chip: &str,
) -> Result<Vec<(String, String)>, String> {
    let script = candidate.linker_script.as_ref().ok_or_else(|| {
        format!(
            "{} names no linker script inside the project. Set one in {}.",
            candidate.file,
            candidate.tool.name()
        )
    })?;
    if candidate.sources.is_empty() {
        return Err(format!(
            "{} has no source files in this folder.",
            candidate.file
        ));
    }
    let known = || core(chip, flags.fpu.as_deref()).map(str::to_owned);
    let core = flags.core.clone().or_else(known).ok_or_else(|| {
        format!("The core of {chip} is not known here. Make a CMake project with CubeMX instead.")
    })?;
    let cpp = candidate.sources.iter().any(|path| is_cpp(path));
    let mut toolchain =
        include_str!("../../../../firmware/demo/arm-none-eabi.cmake").replace("\r\n", "\n");
    if cpp {
        toolchain.push_str("set(CMAKE_CXX_COMPILER arm-none-eabi-g++)\n");
    }
    Ok(vec![
        (
            "CMakeLists.txt".into(),
            lists(candidate, flags, &core, script, cpp),
        ),
        ("CMakePresets.json".into(), PRESETS.into()),
        ("arm-none-eabi.cmake".into(), toolchain),
    ])
}

/// No build type: it would add options that STM32CubeIDE did not use.
const PRESETS: &str = r#"{
  "version": 3,
  "configurePresets": [
    {
      "name": "debug",
      "generator": "Ninja",
      "binaryDir": "${sourceDir}/build",
      "toolchainFile": "${sourceDir}/arm-none-eabi.cmake"
    }
  ],
  "buildPresets": [{ "name": "debug", "configurePreset": "debug" }]
}
"#;

fn lists(candidate: &Candidate, flags: &Flags, core: &str, script: &str, cpp: bool) -> String {
    let mut machine = vec![format!("-mcpu={core}"), "-mthumb".into()];
    machine.extend(flags.fpu.iter().map(|fpu| format!("-mfpu={fpu}")));
    machine.push(format!("-mfloat-abi={}", flags.float_abi));
    if flags.nano {
        machine.push("--specs=nano.specs".into());
    }
    let mut text = format!(
        "# Made by Blinkwright from {}, configuration {}.\n\
         cmake_minimum_required(VERSION 3.22)\n\
         project(firmware C {}ASM)\n\
         set(CMAKE_EXPORT_COMPILE_COMMANDS ON)\n\n",
        candidate.file,
        candidate.configuration.replace('\n', " "),
        if cpp { "CXX " } else { "" },
    );
    text += &list(
        "add_executable(firmware",
        candidate.sources.iter().map(|path| here(path)),
    );
    text += "set_target_properties(firmware PROPERTIES SUFFIX .elf)\n\n";
    text += &list(
        "target_include_directories(firmware PRIVATE",
        candidate.includes.iter().map(|path| here(path)),
    );
    // Files in assembly get no definitions, as in STM32CubeIDE.
    let defines = candidate.defines.iter();
    let defines =
        defines.map(|define| quoted(&format!("$<$<NOT:$<COMPILE_LANGUAGE:ASM>>:{define}>")));
    text += &list("target_compile_definitions(firmware PRIVATE", defines);

    let mut compile: Vec<_> = machine.iter().map(|flag| quoted(flag)).collect();
    compile.push(quoted(&format!("-{}", flags.debug)));
    compile.push("\"$<$<COMPILE_LANGUAGE:ASM>:SHELL:-x assembler-with-cpp>\"".into());
    let mut for_language = |language: &str, all: &[String]| {
        let all = all.iter();
        compile
            .extend(all.map(|flag| quoted(&format!("$<$<COMPILE_LANGUAGE:{language}>:{flag}>"))));
    };
    let common = [
        format!("-{}", flags.optimization),
        "-ffunction-sections".into(),
        "-fdata-sections".into(),
        "-Wall".into(),
    ];
    let mut c = vec![format!("-std={}", flags.c_standard)];
    c.extend(common.iter().chain(&flags.c_flags).cloned());
    for_language("C", &c);
    if cpp {
        let mut cpp = vec![format!("-std={}", flags.cpp_standard)];
        cpp.extend(["-fno-exceptions", "-fno-rtti", "-fno-use-cxa-atexit"].map(String::from));
        cpp.extend(common.iter().chain(&flags.cpp_flags).cloned());
        for_language("CXX", &cpp);
    }
    text += &list("target_compile_options(firmware PRIVATE", compile);

    let mut link: Vec<_> = machine.iter().map(|flag| quoted(flag)).collect();
    link.push(format!("\"-T{}\"", here(script).trim_matches('"')));
    link.extend(["--specs=nosys.specs", "-Wl,--gc-sections", "-static"].map(quoted));
    link.push(quoted("-Wl,-Map=firmware.map"));
    if flags.print_floats {
        link.push(quoted("SHELL:-u _printf_float"));
    }
    if flags.scan_floats {
        link.push(quoted("SHELL:-u _scanf_float"));
    }
    link.extend(flags.linker_flags.iter().map(|flag| quoted(flag)));
    text += &list("target_link_options(firmware PRIVATE", link);
    let script = format!(
        "set_target_properties(firmware PROPERTIES LINK_DEPENDS {})\n",
        here(script)
    );
    text += &script;
    text += &list(
        "target_link_directories(firmware PRIVATE",
        flags.library_folders.iter().map(|path| here(path)),
    );
    let libraries = flags
        .libraries
        .iter()
        .map(|name| quoted(&format!("-l{name}")));
    text += &list(
        "target_link_libraries(firmware PRIVATE",
        libraries.chain([quoted("-lm")]),
    );
    text
}

/// Includes `sys/types.h` in files that use its types without naming it.
pub fn with_types(files: &[String]) -> String {
    let files = files.iter().map(|path| here(path));
    let end = "PROPERTIES COMPILE_OPTIONS \"-include;sys/types.h\"";
    list(
        "\nset_source_files_properties(",
        files.chain([end.to_owned()]),
    )
}

/// A command with one entry per line, or nothing without entries.
fn list(command: &str, entries: impl IntoIterator<Item = String>) -> String {
    let entries: Vec<_> = entries.into_iter().collect();
    if entries.is_empty() {
        return String::new();
    }
    format!("{command}\n  {})\n", entries.join("\n  "))
}

fn here(path: &str) -> String {
    format!("\"${{CMAKE_CURRENT_SOURCE_DIR}}/{}\"", escaped(path))
}

/// A text for CMake. `$<` stays, because only this file writes it.
fn quoted(text: &str) -> String {
    format!("\"{}\"", escaped(text).replace("\\$<", "$<"))
}

fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '"' | '$' | ';') {
            escaped.push('\\');
        }
        escaped.push(if c == '\n' { ' ' } else { c });
    }
    escaped
}

fn is_cpp(path: &str) -> bool {
    [".cpp", ".cc", ".cxx", ".C"]
        .iter()
        .any(|end| path.ends_with(end))
}

/// The core of an STM32 from its family.
pub fn core(chip: &str, fpu: Option<&str>) -> Option<&'static str> {
    let family = chip.strip_prefix("STM32")?;
    let core = match family.get(..2)? {
        "F0" => "cortex-m0",
        "C0" | "G0" | "L0" | "U0" => "cortex-m0plus",
        "F1" | "F2" | "L1" => "cortex-m3",
        "F3" | "F4" | "G4" | "L4" => "cortex-m4",
        // The second core of the large ones has another floating-point unit.
        "H7" if fpu.is_some_and(|fpu| fpu.starts_with("fpv4")) => "cortex-m4",
        "F7" | "H7" => "cortex-m7",
        "H5" | "L5" | "U3" | "U5" => "cortex-m33",
        "WB" if family.starts_with("WBA") => "cortex-m33",
        "WB" if !family.starts_with("WB0") => "cortex-m4",
        _ => return None,
    };
    Some(core)
}
