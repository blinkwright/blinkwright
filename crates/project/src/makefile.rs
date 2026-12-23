//! Projects with a makefile: which command builds them here, and how it calls
//! the compiler, which makefiles tell nobody.

mod calls;

use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    thread,
};

pub(crate) use calls::split;
pub use calls::{Call, calls, dry_run};

/// Real makefiles stay far below.
const LARGEST: u64 = 2_000_000;
const PREFIX: &str = "arm-none-eabi-";
/// The compiler for the makefiles in Nordic's nRF5 SDK.
const NORDIC: &str = "GNU_INSTALL_ROOT";

/// The makefile that make itself would take, written as it is on the disk.
pub fn file(folder: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(folder).ok()?.flatten();
    let names: Vec<_> = entries.map(|entry| entry.file_name()).collect();
    let known = ["GNUmakefile", "makefile", "Makefile"];
    let mut known = known
        .iter()
        .filter(|name| names.iter().any(|own| own == **name));
    let path = known.next().map(|name| folder.join(name))?;
    path.is_file().then_some(path)
}

pub(crate) fn read(folder: &Path) -> Option<String> {
    let path = file(folder)?;
    let is_small = fs::metadata(&path).is_ok_and(|data| data.len() <= LARGEST);
    let bytes = is_small.then(|| fs::read(path).ok()).flatten()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Whether STM32CubeMX wrote it. These can compile several files at once.
fn is_generated(text: &str) -> bool {
    text.contains("[projectgenerator]")
}

/// Uses the compiler in the search path if the makefile names one that is not
/// on this computer.
pub fn command(folder: &Path) -> Option<String> {
    file(folder)?;
    let text = read(folder).unwrap_or_default();
    let mut command = "make".to_owned();
    if is_generated(&text) {
        let count = thread::available_parallelism().map_or(1, usize::from);
        command += &format!(" -j{count}");
    }
    for (name, value) in replacements(&text, folder) {
        command.push(' ');
        command += &quoted(&format!("{name}={value}"));
    }
    Some(command)
}

/// Variables that name a compiler of another computer, with a value for this one.
fn replacements(text: &str, folder: &Path) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    let mut variables = Variables::read(text, folder, &[]);
    let is_missing = |path: &str| is_absolute(path) && !Path::new(path).exists();
    // As in the makefiles of CubeMX: without this folder, the search path counts.
    for name in optional(text) {
        if is_missing(&variables.value(name)) {
            found.push((name.to_owned(), String::new()));
        }
    }
    let is_nordic = text.contains("toolchain/gcc/Makefile.common") || text.contains(NORDIC);
    if is_nordic && env::var_os(NORDIC).is_none() {
        let own = variables.value(NORDIC);
        if own.is_empty() || is_missing(&own) {
            found.push((NORDIC.into(), String::new()));
        }
    }
    variables = Variables::read(text, folder, &found);
    // The beginning of all names, such as `PREFIX`, replaces many at once.
    let mut all: Vec<_> = variables.0.iter().collect();
    all.sort_by_key(|(_, raw)| !variables.expand(raw).ends_with(PREFIX));
    for (name, raw) in all {
        let based_on = raw.strip_prefix("$(").and_then(|rest| rest.split_once(')'));
        if based_on.is_some_and(|(base, _)| found.iter().any(|(known, _)| known == base)) {
            continue;
        }
        if let Some(value) = by_name(raw, &variables.expand(raw), folder)
            && !value.contains(['\'', '"', '\n'])
        {
            found.push((name.clone(), value));
        }
    }
    found
}

/// `/opt/gcc/bin/arm-none-eabi-gcc -c` without its folder, if it is not there.
fn by_name(raw: &str, expanded: &str, folder: &Path) -> Option<String> {
    let program = expanded.split_whitespace().next()?;
    let (place, name) = program.rsplit_once('/')?;
    let known = name.starts_with(PREFIX) && is_absolute(place);
    let ending = if name == PREFIX { "gcc" } else { "" };
    let exists = |suffix: &str| {
        let path = format!("{program}{ending}{suffix}");
        folder.join(path).is_file()
    };
    if !known || exists("") || exists(env::consts::EXE_SUFFIX) {
        return None;
    }
    // The options behind it can use variables, which make still knows.
    let options = raw.trim_start().split_once(char::is_whitespace);
    Some(match options {
        Some((_, options)) => format!("{name} {}", options.trim()),
        None => name.to_owned(),
    })
}

/// Also paths of Windows on other systems.
fn is_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with('/') || (bytes.len() > 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic())
}

/// Names after `ifdef`.
fn optional(text: &str) -> Vec<&str> {
    let names = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix("ifdef "));
    let mut names: Vec<_> = names.map(str::trim).collect();
    names.sort_unstable();
    names.dedup();
    names
}

fn quoted(argument: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./=".contains(c);
    match argument.chars().all(plain) {
        true => argument.to_owned(),
        false if cfg!(windows) => format!("\"{argument}\""),
        false => format!("'{argument}'"),
    }
}

/// The variables of a makefile as text. Functions such as `$(shell …)` are not
/// run and stay as they are.
pub(crate) struct Variables(BTreeMap<String, String>);

impl Variables {
    /// `given` are those of the command, which win.
    pub fn read(text: &str, folder: &Path, given: &[(String, String)]) -> Self {
        let mut all = Self(given.iter().cloned().collect());
        all.0
            .insert("CURDIR".into(), folder.to_string_lossy().replace('\\', "/"));
        // Whether each condition around a line holds.
        let mut open: Vec<bool> = Vec::new();
        // Lines with a tab are commands only below a rule.
        let mut in_rule = false;
        for line in lines(text) {
            if in_rule && line.starts_with('\t') {
                continue;
            }
            let line = line.trim();
            if all.condition(line, &mut open) || open.contains(&false) {
                continue;
            }
            if let Some((name, kind, value)) = assignment(line)
                && !given.iter().any(|(known, _)| known == name)
            {
                all.assign(name, kind, value);
                in_rule = false;
            } else if line.contains(':') {
                in_rule = true;
            }
        }
        all
    }

    fn assign(&mut self, name: &str, kind: &str, value: &str) {
        let old = self.0.get(name).cloned();
        let value = match (kind, old) {
            ("?", Some(old)) => old,
            ("+", Some(old)) => format!("{old} {value}"),
            (":", _) => self.expand(value),
            _ => value.to_owned(),
        };
        self.0.insert(name.to_owned(), value);
    }

    fn condition(&self, line: &str, open: &mut Vec<bool>) -> bool {
        let (word, rest) = line.split_once([' ', '(']).unwrap_or((line, ""));
        let rest = rest.trim();
        match word {
            "ifdef" => open.push(!self.value(rest).is_empty()),
            "ifndef" => open.push(self.value(rest).is_empty()),
            "ifeq" => open.push(self.is_equal(rest)),
            "ifneq" => open.push(!self.is_equal(rest)),
            "else" => {
                if let Some(last) = open.last_mut() {
                    *last = !*last;
                }
            }
            "endif" => {
                open.pop();
            }
            _ => return false,
        }
        true
    }

    /// `(a, b)`, of which the first bracket can be gone.
    fn is_equal(&self, pair: &str) -> bool {
        let pair = pair.trim_start_matches('(');
        let pair = pair.strip_suffix(')').unwrap_or(pair);
        let clean = |text: &str| self.expand(text).trim().trim_matches('"').to_owned();
        pair.split_once(',')
            .is_some_and(|(a, b)| clean(a) == clean(b))
    }

    pub fn value(&self, name: &str) -> String {
        let raw = self.0.get(name).cloned().unwrap_or_default();
        self.expand(&raw).trim().to_owned()
    }

    pub fn expand(&self, text: &str) -> String {
        self.expand_to(text, 12)
    }

    fn expand_to(&self, text: &str, depth: u32) -> String {
        let mut result = String::new();
        let mut rest = text;
        while let Some(start) = [rest.find("$("), rest.find("${")]
            .into_iter()
            .flatten()
            .min()
        {
            result += &rest[..start];
            let end = if rest[start..].starts_with("$(") {
                ')'
            } else {
                '}'
            };
            let inside = &rest[start + 2..];
            let Some(length) = inside.find(end) else {
                rest = &rest[start..];
                break;
            };
            let name = &inside[..length];
            let is_name = !name.is_empty() && !name.contains([' ', ':', ',', '$', '\t']);
            if is_name && depth > 0 && result.len() < LARGEST as usize {
                let value = self.0.get(name).map_or("", String::as_str);
                result += &self.expand_to(value, depth - 1);
            } else {
                result += &rest[start..start + length + 3];
            }
            rest = &inside[length + 1..];
        }
        result + rest
    }
}

/// Lines without comments, with those joined that end in `\`.
fn lines(text: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let mut continues = false;
    for line in text.lines() {
        let line = line.trim_end();
        let line = match line.find('#') {
            Some(at) if !line[..at].ends_with('\\') => &line[..at],
            _ => line,
        };
        let (part, more) = match line.strip_suffix('\\') {
            Some(part) => (part, true),
            None => (line, false),
        };
        match all.last_mut().filter(|_| continues) {
            Some(last) => {
                last.push(' ');
                last.push_str(part.trim());
            }
            None => all.push(part.to_owned()),
        }
        continues = more;
    }
    all
}

/// The name, the sign before `=`, and the value.
fn assignment(line: &str) -> Option<(&str, &str, &str)> {
    let line = line.strip_prefix("export ").unwrap_or(line);
    let line = line.strip_prefix("override ").unwrap_or(line);
    let (left, value) = line.split_once('=')?;
    let left = left.trim_end();
    let kind = left.trim_start_matches(|c| !"?+:".contains(c));
    let name = left[..left.len() - kind.len()].trim();
    let is_name = !name.is_empty() && !name.contains([' ', '\t', '(', '%', '"']);
    let kind = if kind == "::" { ":" } else { kind };
    (is_name && matches!(kind, "" | "?" | "+" | ":")).then(|| (name, kind, value.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::folder;

    fn command_for(text: &str) -> String {
        let folder = folder("makefile");
        fs::write(folder.join("Makefile"), text).unwrap();
        let command = command(&folder).unwrap();
        fs::remove_dir_all(folder).unwrap();
        command.replace('"', "'")
    }

    #[test]
    fn replaces_a_compiler_of_another_computer() {
        let cube = "GCC_PATH = /nowhere/bin # mine\nPREFIX = arm-none-eabi-\nifdef GCC_PATH\n\
                    CC = $(GCC_PATH)/$(PREFIX)gcc\nelse\nCC = $(PREFIX)gcc\nendif\n";
        assert_eq!(command_for(cube), "make GCC_PATH=");
        let without = cube.replacen("GCC_PATH = /nowhere/bin # mine\n", "", 1);
        assert_eq!(command_for(&without), "make");
        let generated = format!("# tool: [projectgenerator] version\n{without}");
        assert!(command_for(&generated).starts_with("make -j"));

        let own = "TOOLS := /nowhere\nCC = $(TOOLS)/bin/arm-none-eabi-gcc\n\
                   AS=${TOOLS}/bin/arm-none-eabi-as -c $(FLAGS)\nLD = $(CC)\nHOST = /nowhere/gcc\n";
        assert_eq!(
            command_for(own),
            "make 'AS=arm-none-eabi-as -c $(FLAGS)' CC=arm-none-eabi-gcc"
        );
        let prefix = "P = C:/gcc/bin/arm-none-eabi-\nCC = $(P)gcc\nLD = $(P)ld\n";
        assert_eq!(command_for(prefix), "make P=arm-none-eabi-");
        let nordic = "include $(SDK_ROOT)/components/toolchain/gcc/Makefile.common\n";
        assert_eq!(command_for(nordic), "make GNU_INSTALL_ROOT=");
    }

    #[test]
    fn keeps_a_compiler_that_is_there() {
        let folder = folder("makefile-own");
        let name = format!("arm-none-eabi-gcc{}", env::consts::EXE_SUFFIX);
        fs::write(folder.join(name), "").unwrap();
        fs::write(
            folder.join("Makefile"),
            "CC = $(CURDIR)/arm-none-eabi-gcc\n",
        )
        .unwrap();
        assert_eq!(command(&folder).as_deref(), Some("make"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn reads_variables() {
        let text = "A = 1\nB := $(A)\nA = 2\nifeq ($(A), 2)\nC = yes\nelse\nC = no\nendif\n\
                    D = a \\\n  b\nD += c\nE ?= new\nA ?= old\nF = $(wildcard *.c)\nall: x\n\tG = 3\n";
        let all = Variables::read(text, Path::new("/x"), &[]);
        let is = |name: &str, value: &str| assert_eq!(all.value(name), value, "{name}");
        is("A", "2");
        is("B", "1");
        is("C", "yes");
        assert_eq!(all.value("D").split_whitespace().count(), 3);
        is("E", "new");
        is("F", "$(wildcard *.c)");
        is("G", "");
        let indented = "ifeq (1, 1)\n\tOPT = -Og\nendif\n";
        let all = Variables::read(indented, Path::new("/x"), &[]);
        assert_eq!(all.value("OPT"), "-Og");
        // One that names itself has no end.
        let circle = Variables::read("A = $(A)x", Path::new("/x"), &[]);
        assert!(circle.value("A").contains('x'));
    }
}
