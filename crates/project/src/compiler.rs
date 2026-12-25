//! Review only the exact Arm starter settings: compiler, linker and output files.
//! Leave project sources and SDK rules alone. For all other projects, `own`
//! adds marked blocks.
mod own;

pub use own::{Already, already};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};

pub(crate) const PROFILE: &str = "$<$<CONFIG:Debug>:-Og> $<$<CONFIG:Release>:-O2>";
const UNSUPPORTED: &str = "The build lines of this starter were changed by hand, so this window would overwrite them. Edit CMakeLists.txt directly.";
const NOT_CMAKE: &str = "Open the CMakeLists.txt in the folder of the project.";
const OWN_OUTPUTS: &str = "This CMakeLists.txt has its own map or export rules. Edit them in the source to avoid writing the same files twice.";
const START: &str = "target_compile_options(firmware PRIVATE -mcpu=";
const DEFINES: &str = "target_compile_definitions(firmware PRIVATE ";
const INCLUDE: &str = "target_include_directories(firmware PRIVATE \"${CMAKE_CURRENT_SOURCE_DIR}/";
const LINK: &str = "target_link_options(firmware PRIVATE -Wl,";
const LIBRARIES: &str = "target_link_libraries(firmware PRIVATE -l";
const REPORTS: &str = "target_link_options(firmware PRIVATE \"-Wl,";
const EXPORT: &str = "add_custom_command(TARGET ";
const EXPORTS: &str = " POST_BUILD\n";
const EXPORTS_END: &str = "\n  VERBATIM)\n";
const GC: &str = "-Wl,--gc-sections";
const FLOAT: &str = "-Wl,-u,_printf_float";
const HEAP: &str = "-Wl,--defsym=end=_bss_end";
const SECTIONS: &str = " -ffunction-sections -fdata-sections";
/// HAL projects before these options removed unused code at the end of the file.
const HAL_GC: &str = "target_compile_options(firmware PRIVATE -ffunction-sections -fdata-sections)\ntarget_link_options(firmware PRIVATE -Wl,--gc-sections)";
/// Linker switches with a setting of their own, or that move the output.
const MANAGED: [&str; 18] = [
    "gc-sections",
    "no-gc-sections",
    "Map",
    "print-map",
    "M",
    "cref",
    "print-memory-usage",
    "script",
    "default-script",
    "dT",
    "output",
    "o",
    "u",
    "undefined",
    "l",
    "library",
    "plugin",
    "format",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Made by Blinkwright, which knows all of its build lines.
    Starter,
    /// Everything else, such as projects of STM32CubeMX. A setting that is not
    /// chosen stays as the files of the project have it.
    Own,
}

pub fn kind(text: &str) -> Kind {
    if text.contains(START) {
        Kind::Starter
    } else {
        Kind::Own
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Options {
    pub optimization: String,
    pub debug: String,
    pub warnings: String,
    pub lto: bool,
    pub defines: Vec<String>,
    pub includes: Vec<String>,
    /// Leave functions and variables out that nothing uses.
    pub gc_sections: bool,
    /// The smaller C library of the Arm toolchain.
    pub nano: bool,
    pub float_printf: bool,
    /// Tell the C library where free memory starts. printf and malloc need it.
    pub c_heap: bool,
    /// Names without `-l`, such as `m`.
    pub libraries: Vec<String>,
    /// Each one starts with `-Wl,`.
    pub linker_flags: Vec<String>,
    /// `off`, `on` or `cross` with a cross-reference table.
    pub map: String,
    pub memory_usage: bool,
    pub hex: bool,
    pub bin: bool,
    /// Byte between the sections of a BIN file: `00` or `FF`.
    pub bin_fill: String,
    /// Name of the HEX and BIN files, without extension.
    pub export_name: String,
}

fn shown(list: &[String]) -> String {
    if list.is_empty() {
        "None".into()
    } else {
        list.join(", ")
    }
}

impl Options {
    pub fn flags(&self) -> Result<String, String> {
        let opt = match self.optimization.as_str() {
            "default" => PROFILE.to_owned(),
            o if crate::OPTIMIZATIONS.contains(&o) => format!("-{o}"),
            _ => return Err("Choose default, Og, O0, O1, O2, O3 or Os.".into()),
        };
        if !matches!(self.debug.as_str(), "g0" | "g1" | "g3") {
            return Err("Choose g0, g1 or g3 for debug information.".into());
        }
        let warning = match self.warnings.as_str() {
            "basic" => "-Wall",
            "extra" => "-Wall -Wextra",
            "strict" => "-Wall -Wextra -Werror",
            _ => return Err("Choose basic, extra or strict warnings.".into()),
        };
        let lto = if self.lto { " -flto" } else { "" };
        let sections = if self.gc_sections { SECTIONS } else { "" };
        let nano = if self.nano { " --specs=nano.specs" } else { "" };
        Ok(format!(
            "{opt} -{} {warning}{lto} -ffreestanding{sections}{nano}",
            self.debug
        ))
    }

    /// What differs from `before`, as setting, old and new value for a person.
    pub fn changes(&self, before: &Self) -> Vec<(&'static str, String, String)> {
        let on = |v: bool| if v { "On" } else { "Off" }.to_owned();
        const UNSET: &str = "As the project sets it";
        // Only a starter has no such value for the debug information.
        let is_own = |o: &Self| o.debug == "default" || before.debug == "default";
        let level = |o: &Self| match o.optimization.as_str() {
            "default" if is_own(o) => UNSET.into(),
            "default" => "Auto".into(),
            o => o.to_owned(),
        };
        let debug = |o: &Self| match o.debug.as_str() {
            "default" => UNSET.into(),
            "g0" => "Off".into(),
            "g1" => "Minimal".into(),
            _ => "Full".to_owned(),
        };
        let warnings = |o: &Self| match o.warnings.as_str() {
            "default" => UNSET.into(),
            "strict" => "As errors".into(),
            "extra" => "Extra".into(),
            _ => "Basic".to_owned(),
        };
        let map = |o: &Self| match o.map.as_str() {
            "off" => "Off".into(),
            "cross" => "With cross-references".into(),
            _ => "On".to_owned(),
        };
        let all = |o: &Self| {
            [
                ("Optimization", level(o)),
                ("Debug information", debug(o)),
                ("Compiler warnings", warnings(o)),
                ("Link-time optimization", on(o.lto)),
                ("Preprocessor definitions", shown(&o.defines)),
                ("Include folders", shown(&o.includes)),
                ("Remove unused code", on(o.gc_sections)),
                ("Small C library", on(o.nano)),
                ("Decimals in printf", on(o.float_printf)),
                ("C library heap", on(o.c_heap)),
                ("Libraries", shown(&o.libraries)),
                ("More linker options", shown(&o.linker_flags)),
                ("Linker map", map(o)),
                ("Memory use in the build output", on(o.memory_usage)),
                ("Intel HEX", on(o.hex)),
                ("Binary (BIN)", on(o.bin)),
                ("Fill gaps in BIN with", format!("0x{}", o.bin_fill)),
                ("File name", o.export_name.clone()),
            ]
        };
        all(before)
            .into_iter()
            .zip(all(self))
            .filter(|(old, new)| old != new)
            .map(|((name, old), (_, new))| (name, old, new))
            .collect()
    }

    fn outputs(&self) -> Vec<String> {
        let name = &self.export_name;
        [
            (self.map != "off", "firmware.map".into()),
            (self.hex, format!("{name}.hex")),
            (self.bin, format!("{name}.bin")),
        ]
        .into_iter()
        .filter_map(|(on, file)| on.then_some(file))
        .collect()
    }

    /// Files that the build no longer writes. Ninja leaves the old ones in the
    /// build folder, where they look current.
    pub fn left_behind(&self, before: &Self) -> Vec<String> {
        let now = self.outputs();
        let mut old = before.outputs();
        old.retain(|file| !now.contains(file));
        old
    }

    /// These settings with the output files of `other`.
    #[must_use]
    pub fn with_outputs_of(&self, other: &Self) -> Self {
        Self {
            map: other.map.clone(),
            memory_usage: other.memory_usage,
            hex: other.hex,
            bin: other.bin,
            bin_fill: other.bin_fill.clone(),
            export_name: other.export_name.clone(),
            ..self.clone()
        }
    }

    /// These settings with the linker settings of `other`.
    #[must_use]
    pub fn with_linker_of(&self, other: &Self) -> Self {
        Self {
            gc_sections: other.gc_sections,
            nano: other.nano,
            float_printf: other.float_printf,
            c_heap: other.c_heap,
            libraries: other.libraries.clone(),
            linker_flags: other.linker_flags.clone(),
            ..self.clone()
        }
    }

    fn include_lines(&self) -> Result<String, String> {
        check_folders(&self.includes)?;
        let lines = self
            .includes
            .iter()
            .map(|dir| format!("{INCLUDE}{dir}\")\n"));
        Ok(lines.collect())
    }

    fn linker_lines(&self) -> Result<String, String> {
        if self.float_printf && !self.nano {
            return Err(
                "Turn on the small C library first. The standard one always prints decimals."
                    .into(),
            );
        }
        check_linker_flags(&self.linker_flags)?;
        check_libraries(&self.libraries)?;
        let mut flags: Vec<&str> = [
            (self.gc_sections, GC),
            (self.float_printf, FLOAT),
            (self.c_heap, HEAP),
        ]
        .into_iter()
        .filter_map(|(on, flag)| on.then_some(flag))
        .collect();
        flags.extend(self.linker_flags.iter().map(String::as_str));
        let mut lines = String::new();
        if !flags.is_empty() {
            lines = format!(
                "target_link_options(firmware PRIVATE {})\n",
                flags.join(" ")
            );
        }
        if !self.libraries.is_empty() {
            let names = self.libraries.join(" -l");
            lines.push_str(&format!("{LIBRARIES}{names})\n"));
        }
        Ok(lines)
    }

    fn output_lines(&self) -> Result<String, String> {
        let map = match self.map.as_str() {
            "off" => "",
            "on" => "-Map=firmware.map",
            "cross" => "-Map=firmware.map,--cref",
            _ => return Err("Choose off, on or cross for the linker map.".into()),
        };
        let usage = if self.memory_usage {
            "--print-memory-usage"
        } else {
            ""
        };
        let reports: Vec<_> = [map, usage].into_iter().filter(|s| !s.is_empty()).collect();
        let mut lines = String::new();
        if !reports.is_empty() {
            lines = format!("{REPORTS}{}\")\n", reports.join(","));
        }
        Ok(lines + &self.export_lines("firmware")?)
    }

    /// The rule that writes HEX and BIN after `program` was linked.
    fn export_lines(&self, program: &str) -> Result<String, String> {
        let fill = match self.bin_fill.as_str() {
            "00" => "",
            "FF" => " --gap-fill 0xFF",
            _ => return Err("Fill gaps in the BIN file with 00 or FF.".into()),
        };
        let name = &self.export_name;
        if name.len() > 64
            || !name.starts_with(|c: char| c.is_ascii_alphanumeric())
            || name.ends_with('.')
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
        {
            return Err("Use letters, digits, dots, hyphens and underscores for the file name, without an extension.".into());
        }
        if [".hex", ".bin", ".elf"]
            .iter()
            .any(|end| name.to_ascii_lowercase().ends_with(end))
        {
            return Err(
                "Leave the extension out of the file name. Blinkwright adds .hex and .bin.".into(),
            );
        }
        let files: Vec<_> = [
            (self.hex, "ihex", "", "hex"),
            (self.bin, "binary", fill, "bin"),
        ]
        .into_iter()
        .filter(|(on, ..)| *on)
        .collect();
        if files.is_empty() {
            return Ok(String::new());
        }
        let mut lines = format!("{EXPORT}{program}{EXPORTS}");
        for (_, format, fill, extension) in &files {
            lines.push_str(&format!("  COMMAND \"${{CMAKE_OBJCOPY}}\" -O {format}{fill} \"$<TARGET_FILE:{program}>\" {name}.{extension}\n"));
        }
        let names: Vec<_> = files.iter().map(|f| format!("{name}.{}", f.3)).collect();
        lines.push_str(&format!("  BYPRODUCTS {}{EXPORTS_END}", names.join(" ")));
        Ok(lines)
    }

    fn render(&self, core: &str, analyze: &str) -> Result<String, String> {
        crate::templates::validate_defines(&self.defines)?;
        let template = include_str!("../templates/arm.cmake").replace("\r\n", "\n");
        let original = &template[template.find(START).unwrap()..template.find(REPORTS).unwrap()];
        let lto = if self.lto {
            "-mthumb -flto -nostartfiles"
        } else {
            "-mthumb -nostartfiles"
        };
        let nano = if self.nano {
            "--specs=nosys.specs --specs=nano.specs"
        } else {
            "--specs=nosys.specs"
        };
        Ok(original
            .replace("@CORE@", core)
            .replace("--specs=nosys.specs", nano)
            .replace(
                "@OPTIMIZATION@ -g3 -Wall -Wextra -ffreestanding",
                &self.flags()?,
            )
            .replace("-mthumb -nostartfiles", lto)
            .replace("@ANALYZE@", analyze)
            .replace("@DEFINES@", &self.defines.join(" "))
            + &self.include_lines()?
            + &self.linker_lines()?
            + &self.output_lines()?)
    }
}

fn check_folders(folders: &[String]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    let all_differ = folders.iter().all(|dir| seen.insert(dir));
    let is_wrong = |dir: &String| {
        dir.len() > 256
            || !dir
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_./- ".contains(&c))
            || dir
                .split('/')
                .any(|p| p.trim() != p || matches!(p, "" | "." | ".."))
    };
    if folders.len() > 64 || !all_differ || folders.iter().any(is_wrong) {
        return Err("Use distinct project folders such as include or lib/sensors, separated by commas. Use forward slashes and omit ../.".into());
    }
    Ok(())
}

fn check_linker_flags(flags: &[String]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for flag in flags {
        let valid = flags.len() <= 32
            && flag.len() <= 256
            && seen.insert(flag)
            && flag
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.,=+-".contains(&c))
            && flag.strip_prefix("-Wl,-").is_some_and(|f| {
                !f.trim_matches('-').is_empty() && !flag.contains(",,") && !flag.ends_with(',')
            });
        if !valid {
            return Err(format!(
                "Check the linker option {flag}. Start each one with -Wl, and separate them with spaces, for example -Wl,--no-warn-rwx-segments."
            ));
        }
        let managed = flag.split(',').skip(1).any(|part| {
            let Some(name) = part.strip_prefix('-') else {
                return false;
            };
            let short = !name.starts_with('-');
            let name = name.trim_start_matches('-').split('=').next().unwrap();
            MANAGED.contains(&name) || short && name.starts_with(['T', 'l', 'L'])
        });
        if managed || [FLOAT, HEAP].contains(&flag.as_str()) {
            return Err(format!(
                "{flag} has its own setting here or changes the memory layout. Use that setting, or edit memory.ld."
            ));
        }
    }
    Ok(())
}

fn check_libraries(names: &[String]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    if names.len() > 32
        || names.iter().any(|name| {
            name.len() > 64
                || !seen.insert(name)
                || !name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                || !name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_.+-".contains(&c))
        })
    {
        return Err("Use distinct library names without -l, separated by commas. For example, m adds the math functions.".into());
    }
    Ok(())
}

struct Block<'a> {
    options: Options,
    core: &'a str,
    analyze: &'static str,
    span: std::ops::Range<usize>,
}

/// Takes a line with this prefix and suffix off the start of `text`.
fn take<'a>(text: &mut &'a str, prefix: &str, suffix: &str) -> Option<&'a str> {
    let (line, rest) = text.split_once('\n')?;
    let content = line.strip_prefix(prefix)?.strip_suffix(suffix)?;
    *text = rest;
    Some(content)
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(String::from).collect()
}

/// A core, with the unit for floating point if a starter uses it.
fn is_core(words: &str) -> bool {
    let (core, unit) = words.split_once(" -mfpu=").unwrap_or((words, ""));
    let is_unit = |unit: &str| ["fpv4-sp-d16", "fpv5-sp-d16", "fpv5-d16"].contains(&unit);
    let cores = ["0", "0plus", "3", "4", "7", "33"];
    core.strip_prefix("cortex-m")
        .is_some_and(|name| cores.contains(&name))
        && (unit.is_empty() || unit.strip_suffix(" -mfloat-abi=hard").is_some_and(is_unit))
}

fn parse(text: &str) -> Result<Block<'_>, String> {
    let mut starts = text.match_indices(START);
    let (Some((start, _)), None) = (starts.next(), starts.next()) else {
        return Err(UNSUPPORTED.into());
    };
    if !text[..start].ends_with('\n') {
        return Err(UNSUPPORTED.into());
    }
    let block = &text[start..];
    let (core, flags) = block
        .lines()
        .next()
        .and_then(|l| l.strip_prefix(START))
        .and_then(|l| l.split_once(" -mthumb "))
        .ok_or(UNSUPPORTED)?;
    if !is_core(core) {
        return Err(UNSUPPORTED.into());
    }
    let (opt, rest) = flags.split_once(" -g").ok_or(UNSUPPORTED)?;
    let optimization = if opt == PROFILE {
        "default"
    } else {
        opt.strip_prefix('-').ok_or(UNSUPPORTED)?
    };
    let debug = rest.split_once(' ').ok_or(UNSUPPORTED)?.0;
    let warnings = if flags.contains("-Werror") {
        "strict"
    } else if flags.contains("-Wextra") {
        "extra"
    } else {
        "basic"
    };
    let at = block.find(DEFINES).ok_or(UNSUPPORTED)?;
    let analyze = if block[..at].contains("application code\" ON)") {
        "ON"
    } else {
        "OFF"
    };
    let mut options = Options {
        optimization: optimization.into(),
        debug: format!("g{debug}"),
        warnings: warnings.into(),
        lto: flags.contains("-flto"),
        defines: Vec::new(),
        includes: Vec::new(),
        gc_sections: false,
        nano: flags.contains("--specs=nano.specs"),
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
    };
    let mut rest = &block[at..];
    options.defines = words(take(&mut rest, DEFINES, ")").ok_or(UNSUPPORTED)?);
    options.read_lines(rest);
    let matching = |options: &Options| {
        let text = options.render(core, analyze).ok();
        text.filter(|text| block.starts_with(text))
    };
    let mut rendered = matching(&options);
    // Changed export or map rules belong to the user. The rest can be edited.
    if rendered.is_none() {
        options.set_exports_off();
        rendered = matching(&options);
    }
    if rendered.is_none() {
        options.map = "off".into();
        options.memory_usage = false;
        rendered = matching(&options);
    }
    let rendered = rendered.ok_or(UNSUPPORTED)?;
    Ok(Block {
        options,
        core,
        analyze,
        span: start..start + rendered.len(),
    })
}

impl Options {
    /// The optional lines, in the order in which `render` writes them. The
    /// caller compares the result with the text, so guesses are safe here.
    fn read_lines(&mut self, mut rest: &str) {
        while let Some(dir) = take(&mut rest, INCLUDE, "\")") {
            self.includes.push(dir.into());
        }
        if let Some(flags) = take(&mut rest, LINK, ")") {
            for flag in words(&format!("-Wl,{flags}")) {
                match flag.as_str() {
                    GC => self.gc_sections = true,
                    FLOAT => self.float_printf = true,
                    HEAP => self.c_heap = true,
                    _ => self.linker_flags.push(flag),
                }
            }
        }
        if let Some(names) = take(&mut rest, LIBRARIES, ")") {
            self.libraries = names.split(" -l").map(String::from).collect();
        }
        if let Some(reports) = take(&mut rest, REPORTS, "\")") {
            self.memory_usage = reports.contains("--print-memory-usage");
            self.map = match (reports.contains("-Map="), reports.contains("--cref")) {
                (true, true) => "cross",
                (true, false) => "on",
                _ => "off",
            }
            .into();
        }
        let exports = rest
            .strip_prefix(EXPORT)
            .and_then(|text| text.split_once(EXPORTS_END));
        if let Some((exports, _)) = exports {
            self.read_exports(exports);
        }
    }

    fn read_exports(&mut self, exports: &str) {
        self.hex = exports.contains(" -O ihex ");
        self.bin = exports.contains(" -O binary ");
        if exports.contains("--gap-fill 0xFF") {
            self.bin_fill = "FF".into();
        }
        if let Some((name, _)) = exports
            .split_once("BYPRODUCTS ")
            .and_then(|(_, names)| names.split(' ').next()?.rsplit_once('.'))
        {
            self.export_name = name.into();
        }
    }

    fn set_exports_off(&mut self) {
        (self.hex, self.bin) = (false, false);
        self.bin_fill = "00".into();
        self.export_name = "firmware".into();
    }

    fn exports_differ(&self, other: &Self) -> bool {
        self.export_lines("") != other.export_lines("")
    }

    fn same_outputs(&self, other: &Self) -> bool {
        self.output_lines() == other.output_lines()
    }
}

/// Whether other rules after the managed block write a map or export files.
fn own_outputs(tail: &str) -> bool {
    tail.lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with('#'))
        .any(|line| line.contains("-Map=") || line.to_ascii_lowercase().contains("objcopy"))
}

fn check_name(path: &Path) -> Result<(), String> {
    let is_cmake = path
        .file_name()
        .is_some_and(|name| name == "CMakeLists.txt");
    is_cmake.then_some(()).ok_or_else(|| NOT_CMAKE.into())
}

pub fn read(path: &Path, text: &str) -> Result<Options, String> {
    check_name(path)?;
    let text = text.replace("\r\n", "\n");
    if kind(&text) == Kind::Own {
        return own::read(&text);
    }
    let block = parse(&text)?;
    let mut options = block.options;
    options.gc_sections |= text[block.span.end..].contains(HAL_GC);
    Ok(options)
}

/// Whether the map and the exports follow the settings here, and no own rules.
pub fn outputs_editable(path: &Path, text: &str) -> bool {
    let text = text.replace("\r\n", "\n");
    if kind(&text) == Kind::Own {
        return check_name(path).is_ok() && own::outputs_editable(&text);
    }
    parse(&text).is_ok_and(|block| !own_outputs(&text[block.span.end..]))
}

pub fn draft(path: &Path, text: &str, options: &Options) -> Result<String, String> {
    check_name(path)?;
    let normalized = text.replace("\r\n", "\n");
    let mut result = match kind(&normalized) {
        Kind::Own => own::draft(path, &normalized, options)?,
        Kind::Starter => draft_starter(&normalized, options)?,
    };
    if text.contains("\r\n") {
        if normalized.contains('\r') || normalized.replace('\n', "\r\n") != text {
            return Err("Normalize line endings before changing build options.".into());
        }
        result = result.replace('\n', "\r\n");
    }
    Ok(result)
}

fn draft_starter(text: &str, options: &Options) -> Result<String, String> {
    let block = parse(text)?;
    let tail = &text[block.span.end..];
    if own_outputs(tail) && !options.same_outputs(&block.options) {
        return Err(OWN_OUTPUTS.into());
    }
    let mut options = options.clone();
    let mut tail = tail.to_owned();
    if tail.contains(HAL_GC) {
        if options.gc_sections {
            // The lines at the end of the file still do it.
            options.gc_sections = block.options.gc_sections;
        } else {
            tail = tail.replace(&format!("{HAL_GC}\n"), "").replace(HAL_GC, "");
        }
    }
    let start = &text[..block.span.start];
    Ok(start.to_owned() + &options.render(block.core, block.analyze)? + &tail)
}

pub fn patch(path: &Path, text: &str, patch: serde_json::Value) -> Result<String, String> {
    let mut value = serde_json::json!(read(path, text)?);
    value.as_object_mut().unwrap().extend(
        patch
            .as_object()
            .ok_or("Pass build options as a JSON object.")?
            .clone(),
    );
    let options =
        serde_json::from_value(value).map_err(|e| format!("Check the build options. {e}"))?;
    draft(path, text, &options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn round_trip_and_protect_user_rules() {
        let path = Path::new("CMakeLists.txt");
        let text = include_str!("../templates/arm.cmake")
            .replace("@CORE@", "cortex-m0")
            .replace("@ANALYZE@", "ON")
            .replace("@OPTIMIZATION@", PROFILE)
            .replace("@DEFINES@", "LED=1")
            .replace("\r\n", "\n")
            .replace('\n', "\r\n")
            + "# local rules\r\n";
        let original = read(path, &text).unwrap();
        let edited=patch(path,&text,json!({"includes":["My headers","lib/inc"],"warnings":"strict","lto":true,"debug":"g1","optimization":"Os"})).unwrap();
        assert_eq!(edited.matches("-flto").count(), 2);
        assert_eq!(read(path, &edited).unwrap().defines, ["LED=1"]);
        assert_eq!(draft(path, &edited, &original).unwrap(), text);
        assert!(read(path, &edited.replace("-Wall", "-Wshadow")).is_err());
        for bad in [
            json!({"includes":["../bad"]}),
            json!({"includes":["$ENV{HOME}"]}),
            json!({"defines":["A","A=2"]}),
            json!({"lto":"ON"}),
            json!({"debug":"g2)"}),
            json!({"flags":"-fno-inline"}),
        ] {
            assert!(patch(path, &text, bad).is_err());
        }
    }

    fn starter(name: &str) -> String {
        let template = include_str!("../templates/arm.cmake").replace("\r\n", "\n");
        template
            .replace("@NAME@", name)
            .replace("@CORE@", "cortex-m4")
            .replace("@ANALYZE@", "OFF")
            .replace("@OPTIMIZATION@", PROFILE)
            .replace("@DEFINES@", "")
    }

    #[test]
    fn linker_and_output_settings_return_to_the_original() {
        let path = Path::new("CMakeLists.txt");
        let text = starter("demo") + "# mine\ntarget_sources(firmware PRIVATE src/a.c)\n";
        let original = read(path, &text).unwrap();
        assert!(original.hex && original.bin && original.memory_usage);
        assert_eq!((original.map.as_str(), original.gc_sections), ("on", false));
        let edit = json!({"gc_sections":true,"nano":true,"float_printf":true,"c_heap":true,
            "libraries":["m","c_nano"],"linker_flags":["-Wl,--no-warn-rwx-segments","-Wl,--wrap=malloc"],
            "map":"cross","memory_usage":false,"hex":false,"bin_fill":"FF","export_name":"app-1.2"});
        let edited = patch(path, &text, edit.clone()).unwrap();
        for part in [
            "-ffunction-sections -fdata-sections --specs=nano.specs)",
            "--specs=nosys.specs --specs=nano.specs",
            "-Wl,--gc-sections -Wl,-u,_printf_float -Wl,--defsym=end=_bss_end -Wl,--no-warn",
            "target_link_libraries(firmware PRIVATE -lm -lc_nano)",
            "\"-Wl,-Map=firmware.map,--cref\"",
            "-O binary --gap-fill 0xFF \"$<TARGET_FILE:firmware>\" app-1.2.bin",
            "BYPRODUCTS app-1.2.bin\n",
            "# mine\n",
        ] {
            assert!(edited.contains(part), "{part}\n{edited}");
        }
        assert!(!edited.contains("ihex") && !edited.contains("print-memory-usage"));
        let changed = read(path, &edited).unwrap();
        let mut expected = json!(original);
        expected
            .as_object_mut()
            .unwrap()
            .extend(edit.as_object().unwrap().clone());
        assert_eq!(json!(changed), expected);
        assert_eq!(draft(path, &edited, &original).unwrap(), text);
        assert!(original.changes(&original).is_empty());
        let names: Vec<_> = changed.changes(&original).iter().map(|c| c.0).collect();
        assert_eq!(names.len(), 11, "{names:?}");
        assert_eq!(
            changed.left_behind(&original),
            ["firmware.hex", "firmware.bin"]
        );
        assert!(original.left_behind(&original).is_empty());
        let none = json!({"map":"off","memory_usage":false,"hex":false,"bin":false});
        let bare = patch(path, &text, none).unwrap();
        assert!(!bare.contains("OBJCOPY") && !bare.contains("-Map"));
        assert_eq!(draft(path, &bare, &original).unwrap(), text);
    }

    #[test]
    fn rejects_unsafe_or_managed_linker_settings() {
        let path = Path::new("CMakeLists.txt");
        let text = starter("demo");
        for bad in [
            json!({"float_printf":true}),
            json!({"linker_flags":["--gc-sections"]}),
            json!({"linker_flags":["-Wl,"]}),
            json!({"linker_flags":["-Wl,--a)\nx"]}),
            json!({"linker_flags":["-Wl,@file"]}),
            json!({"linker_flags":["-Wl,-Map=other.map"]}),
            json!({"linker_flags":["-Wl,--no-warnings,--gc-sections"]}),
            json!({"linker_flags":["-Wl,-Tother.ld"]}),
            json!({"linker_flags":["-Wl,--wrap=a","-Wl,--wrap=a"]}),
            json!({"libraries":["-lm"]}),
            json!({"libraries":["m)"]}),
            json!({"map":"yes"}),
            json!({"bin_fill":"0"}),
            json!({"export_name":"../a"}),
            json!({"export_name":"a.HEX"}),
            json!({"export_name":""}),
        ] {
            assert!(patch(path, &text, bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn keeps_own_export_rules_and_replaces_old_hal_flags() {
        let path = Path::new("CMakeLists.txt");
        let own = starter("demo").replace("firmware.hex", "release/app.hex");
        let options = read(path, &own).unwrap();
        assert!(!options.hex && options.map == "on");
        assert!(!outputs_editable(path, &own) && outputs_editable(path, &starter("demo")));
        assert!(patch(path, &own, json!({"hex":true})).is_err());
        let optimized = patch(path, &own, json!({"optimization":"Os"})).unwrap();
        assert!(optimized.contains("release/app.hex"));

        let hal = starter("demo") + HAL_GC;
        assert!(read(path, &hal).unwrap().gc_sections);
        let same = patch(path, &hal, json!({"lto":true})).unwrap();
        assert_eq!(same.matches("--gc-sections").count(), 1);
        let off = patch(path, &hal, json!({"gc_sections":false})).unwrap();
        assert_eq!(off, starter("demo"));
    }
}
