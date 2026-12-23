//! The makefile of STM32CubeMX, for computers without make.

use std::{fs, path::Path};

use super::{Candidate, Place, Tool, cmake::Flags, exact_chip};
use crate::makefile::{self, Variables};

/// Only one that lists its files by name, as CubeMX writes them.
pub fn read(folder: &Path) -> Option<Candidate> {
    let text = makefile::read(folder)?;
    let file = makefile::file(folder)?;
    let name = file.file_name()?.to_string_lossy().into_owned();
    let all = Variables::read(&text, folder, &[]);
    let place = Place {
        root: folder,
        base: String::new(),
        file: name.clone(),
    };
    let list = [
        "C_SOURCES",
        "CXX_SOURCES",
        "CPP_SOURCES",
        "ASM_SOURCES",
        "ASMM_SOURCES",
    ];
    let list = list
        .map(|name| with_wildcards(folder, &all.value(name)))
        .join(" ");
    let script = all.value("LDSCRIPT");
    let is_plain = !all.value("C_SOURCES").is_empty() && !list.contains('$');
    if !is_plain || script.is_empty() || script.contains('$') {
        return None;
    }
    let mut notes = Vec::new();
    let sources = place.paths("A file", list.split_whitespace(), &mut notes);
    // Not what builds only for the assembler, which gets no definitions.
    let options = ["C_DEFS", "C_INCLUDES", "CFLAGS", "CXXFLAGS"];
    let mut options = makefile::split(&options.map(|name| all.value(name)).join(" "));
    // Written with a space, as in `-I Core/Inc`.
    for at in (1..options.len()).rev() {
        if ["-I", "-D"].contains(&options[at - 1].as_str()) {
            let value = options.remove(at);
            options[at - 1] += &value;
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    options.retain(|word| !word.contains("$(") && seen.insert(word.clone()));
    let starting = |start: &str| -> Vec<String> {
        let found = options.iter().filter_map(|word| word.strip_prefix(start));
        found.map(str::to_owned).collect()
    };
    let includes = starting("-I");
    let includes = includes.iter().map(String::as_str);
    let includes = place.paths("An include folder", includes, &mut notes);
    let device = starting("-DSTM32").pop().map(|name| format!("STM32{name}"));
    let chip = crate::suggest_chip(folder).and_then(|chip| exact_chip(&chip));
    let program = format!("{}/{}.elf", all.value("BUILD_DIR"), all.value("TARGET"));
    Some(Candidate {
        tool: Tool::Make,
        file: name,
        configuration: match all.value("DEBUG").as_str() {
            "1" => "Debug".into(),
            _ => "Release".into(),
        },
        device: device.unwrap_or_default(),
        chip,
        sources,
        includes,
        defines: starting("-D"),
        linker_script: place.path(&script),
        program: place.path(&program),
        notes,
        flags: Some(flags(&all)),
        files: None,
    })
}

/// `$(wildcard Src/*.c)` as the names of the files that are there now.
fn with_wildcards(folder: &Path, text: &str) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("$(wildcard ") {
        let Some((patterns, end)) = after.split_once(')') else {
            break;
        };
        result += before;
        for pattern in patterns.split_whitespace() {
            for name in matching(folder, pattern) {
                result += &format!("{name} ");
            }
        }
        rest = end;
    }
    result + rest
}

/// Only with one star, in the name of the file.
fn matching(folder: &Path, pattern: &str) -> Vec<String> {
    let (inside, name) = pattern.rsplit_once('/').unwrap_or((".", pattern));
    let Some((start, end)) = name.split_once('*').filter(|_| !inside.contains('*')) else {
        return vec![pattern.to_owned()];
    };
    let entries = fs::read_dir(folder.join(inside)).into_iter().flatten();
    let names = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok());
    let fits = |name: &String| {
        name.len() >= start.len() + end.len() && name.starts_with(start) && name.ends_with(end)
    };
    let mut names: Vec<_> = names
        .filter(fits)
        .map(|name| format!("{inside}/{name}"))
        .collect();
    names.sort();
    names
}

fn flags(all: &Variables) -> Flags {
    let c = makefile::split(&all.value("CFLAGS"));
    let mut linker = makefile::split(&all.value("LDFLAGS"));
    let machine = |start: &str| {
        let found = c.iter().find_map(|word| word.strip_prefix(start));
        found.map(str::to_owned)
    };
    let mut take = |name: &str| {
        let joined = format!("-u{name}");
        let pair = linker
            .windows(2)
            .position(|two| two[0] == "-u" && two[1] == name);
        let one = linker.iter().position(|word| *word == joined);
        match (pair, one) {
            (Some(at), _) => drop(linker.drain(at..at + 2)),
            (None, Some(at)) => drop(linker.remove(at)),
            _ => return false,
        }
        true
    };
    let print_floats = take("_printf_float");
    let scan_floats = take("_scanf_float");
    let starting = |start: &str| {
        let found = linker.iter().filter_map(|word| word.strip_prefix(start));
        found.map(str::to_owned).collect::<Vec<_>>()
    };
    let libraries = starting("-l");
    let level = c.iter().rev().find(|word| word.starts_with("-O"));
    let debug = c
        .iter()
        .rev()
        .find(|word| word.starts_with("-g") && !word.contains("dwarf"));
    let standard = machine("-std=").filter(|name| !name.contains("++"));
    let names = ["CXXFLAGS", "CPPFLAGS", "CXX_FLAGS", "CPP_FLAGS"];
    let cpp = makefile::split(&names.map(|name| all.value(name)).join(" "));
    let cpp = cpp.iter().find_map(|word| word.strip_prefix("-std="));
    let cpp = cpp.filter(|name| name.contains("++")).map(str::to_owned);
    Flags {
        core: machine("-mcpu="),
        fpu: machine("-mfpu="),
        float_abi: machine("-mfloat-abi=").unwrap_or_else(|| "soft".into()),
        optimization: level.map_or("O0", |word| &word[1..]).into(),
        debug: debug.map_or("g", |word| &word[1..]).into(),
        c_standard: standard.unwrap_or_else(|| "gnu11".into()),
        cpp_standard: cpp.unwrap_or_else(|| "gnu++14".into()),
        c_flags: c.iter().filter(|word| is_own(word)).cloned().collect(),
        cpp_flags: Vec::new(),
        library_folders: starting("-L"),
        // The import always links these.
        libraries: libraries
            .into_iter()
            .filter(|name| !["c", "m", "nosys"].contains(&name.as_str()))
            .collect(),
        nano: linker.iter().any(|word| word.ends_with("specs=nano.specs")),
        linker_flags: linker.iter().filter(|word| is_own(word)).cloned().collect(),
        print_floats,
        scan_floats,
    }
}

/// Options that the import does not set itself.
fn is_own(word: &str) -> bool {
    let known = [
        "-mcpu=",
        "-mthumb",
        "-mfpu=",
        "-mfloat-abi=",
        "-D",
        "-I",
        "-O",
        "-g",
        "-M",
        "-Wall",
        "-std=",
        "-T",
        "-L",
        "-l",
        "-Wl,-Map",
        "-Wl,--gc-sections",
        "-specs=",
        "--specs=",
        "-fdata-sections",
        "-ffunction-sections",
        "-Wa,",
    ];
    word.starts_with('-')
        && !word.contains('$')
        && !known.iter().any(|start| word.starts_with(start))
}
