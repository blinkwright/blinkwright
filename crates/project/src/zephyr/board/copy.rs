//! Copies a board of Zephyr under a new name. Its files name each other and the
//! board in several ways, and some lie beside those of other boards.

use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
};

use super::{Draft, check_name, check_title, describe};

const LARGEST: u64 = 4 * 1024 * 1024;
const MOST_FILES: usize = 400;
const DEEPEST: usize = 6;

type Files = BTreeMap<PathBuf, Vec<u8>>;

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether the name of a file begins with a whole name and not with a longer one.
fn begins_with(file: &str, name: &str) -> bool {
    let rest = file.strip_prefix(name);
    rest.is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric()))
}

fn read(folder: &Path, below: &Path, depth: usize, files: &mut Files) -> Result<(), String> {
    let place = folder.join(below);
    let failed = |why: std::io::Error| format!("{}: {}", place.display(), storage::explain(&why));
    for entry in fs::read_dir(&place).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let path = below.join(entry.file_name());
        let kind = entry.file_type().map_err(failed)?;
        let is_book = path.starts_with("doc") || path.extension().is_some_and(|e| e == "rst");
        if is_book || entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if kind.is_dir() && depth < DEEPEST {
            read(folder, &path, depth + 1, files)?;
        } else if kind.is_file() {
            let size = entry.metadata().map_err(failed)?.len();
            if size > LARGEST || files.len() >= MOST_FILES {
                return Err(format!(
                    "{} is too large to be copied as a board.",
                    folder.display()
                ));
            }
            let bytes = fs::read(entry.path()).map_err(failed)?;
            files.insert(path, bytes);
        }
    }
    Ok(())
}

/// The file between the quotation marks of `#include "…"`.
fn included(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix('#')?.trim_start();
    let rest = rest.strip_prefix("include")?.trim_start();
    rest.strip_prefix('"')?
        .split_once('"')
        .map(|(name, _)| name)
}

/// Without `..`, as far as the names tell.
fn simple(path: &Path) -> PathBuf {
    let mut simple = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                simple.pop();
            }
            Component::CurDir => {}
            part => simple.push(part),
        }
    }
    simple
}

/// What the files need from beside the board or from its other variants. Those
/// from other folders then lie in the folder of the board, under the same name.
fn add_included(folder: &Path, all: &Files, files: &mut Files) -> Result<(), String> {
    let mut waiting: Vec<(PathBuf, PathBuf)> = files
        .keys()
        .map(|name| (name.clone(), folder.join(name)))
        .collect();
    while let Some((name, original)) = waiting.pop() {
        let Some(text) = files
            .get(&name)
            .and_then(|b| String::from_utf8(b.clone()).ok())
        else {
            continue;
        };
        let mut changed = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            let wanted = included(line);
            let source = wanted.map(|one| simple(&original.with_file_name("").join(one)));
            let Some((wanted, source)) = wanted.zip(source).filter(|(_, path)| path.is_file())
            else {
                changed += line;
                continue;
            };
            if let Ok(inside) = source.strip_prefix(folder) {
                changed += line;
                if let Some(bytes) = all.get(inside).filter(|_| !files.contains_key(inside)) {
                    files.insert(inside.to_owned(), bytes.clone());
                    waiting.push((inside.to_owned(), source));
                }
                continue;
            }
            let own = PathBuf::from(source.file_name().unwrap_or_default());
            let bytes = fs::read(&source).map_err(|why| format!("{}: {why}", source.display()))?;
            if all.contains_key(&own) {
                return Err(format!(
                    "This board shares {} with other boards, and has a file of the same name. \
                     Choose another board.",
                    own.display()
                ));
            }
            if files.insert(own.clone(), bytes).is_none() {
                waiting.push((own.clone(), source));
            }
            // From the place of the file up to the folder of the board.
            let up = "../".repeat(name.components().count() - 1);
            changed += &line.replacen(wanted, &format!("{up}{}", own.display()), 1);
        }
        files.insert(name, changed.into_bytes());
    }
    Ok(())
}

/// Replaces a name that is not part of a longer one. Kconfig adds to it with an
/// underscore: `BOARD_DK_NRF52832`.
fn replace_name(text: &str, old: &str, new: &str, may_go_on: bool) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(old) {
        let (before, after) = (&rest[..at], &rest[at + old.len()..]);
        let last = before.chars().last().or_else(|| result.chars().last());
        let is_start = !last.is_some_and(is_word) || before.ends_with("CONFIG_");
        let next = after.chars().next();
        let is_end = match may_go_on {
            true => !next.is_some_and(|c| c.is_ascii_alphanumeric()),
            false => !next.is_some_and(is_word),
        };
        result += before;
        result += if is_start && is_end { new } else { old };
        rest = after;
    }
    result + rest
}

/// The first `model` is that of the board. Others belong to its devices.
fn with_model(text: &str, title: &str) -> String {
    let mut is_done = false;
    let lines = text.split_inclusive('\n').map(|line| {
        let content = line.trim_start();
        let rest = content.strip_prefix("model").map(str::trim_start);
        if is_done || !rest.is_some_and(|rest| rest.starts_with('=')) || !line.contains(';') {
            return line.to_owned();
        }
        is_done = true;
        let start = &line[..line.len() - content.len()];
        format!("{start}model = \"{title}\";\n")
    });
    lines.collect()
}

fn with_value(text: &str, key: &str, new: &str) -> String {
    let is_key = |line: &str| line.strip_prefix(key).is_some_and(|r| r.starts_with(':'));
    let lines = text.split_inclusive('\n').map(|line| match is_key(line) {
        true => format!("{key}: {new}\n"),
        false => line.to_owned(),
    });
    lines.collect()
}

struct Renaming<'a> {
    old: &'a str,
    new: &'a str,
    title: &'a str,
}

impl Renaming<'_> {
    fn file(&self, name: &Path) -> PathBuf {
        let is_top = name.components().count() == 1;
        let Some(text) = name.to_str().filter(|_| is_top) else {
            return name.to_owned();
        };
        if text == format!("Kconfig.{}", self.old) {
            return format!("Kconfig.{}", self.new).into();
        }
        match begins_with(text, self.old) {
            true => format!("{}{}", self.new, &text[self.old.len()..]).into(),
            false => name.to_owned(),
        }
    }

    fn text(&self, name: &Path, text: &str, others: &[(String, String)]) -> String {
        let option = |name: &str| format!("BOARD_{}", name.to_uppercase());
        let mut text = replace_name(text, &option(self.old), &option(self.new), true);
        for (old, new) in others {
            text = replace_name(&text, old, new, false);
        }
        match name.extension().and_then(|kind| kind.to_str()) {
            Some("dts") => with_model(&text, self.title),
            Some("yaml" | "yml") => {
                let id = text.lines().find_map(|l| l.strip_prefix("identifier:"));
                let id = id.unwrap_or_default().trim().to_owned();
                let rest = id.strip_prefix(self.old).unwrap_or_default();
                let text = with_value(&text, "identifier", &format!("{}{rest}", self.new));
                with_value(&text, "name", &format!("\"{}\"", self.title))
            }
            Some("cmake") => replace_name(&text, self.old, self.new, false),
            _ => text,
        }
    }
}

/// CMake would look for them beside the copy.
fn builds_with_others(path: &Path, bytes: &[u8]) -> bool {
    let is_cmake =
        path.ends_with("CMakeLists.txt") || path.extension().is_some_and(|e| e == "cmake");
    is_cmake && String::from_utf8_lossy(bytes).contains("(../")
}

/// `folder` is that of the board in Zephyr, and `id` what `west` calls it. All
/// cores of its chip are taken over, but no other chip of the same board.
pub fn from_board(folder: &Path, id: &str, name: &str, title: &str) -> Result<Draft, String> {
    check_name(name)?;
    check_title(title)?;
    let old = id.split(['/', '@']).next().unwrap_or_default();
    let mut all = Files::new();
    read(folder, Path::new(""), 0, &mut all)?;
    let described = all.get(Path::new("board.yml"));
    let described = described.map(|bytes| String::from_utf8_lossy(bytes));
    let boards = describe::read(&described.unwrap_or_default());
    let Some(board) = boards.iter().find(|board| board.name == old) else {
        return Err(format!("{} does not describe {old}.", folder.display()));
    };
    let soc = id.split('/').nth(1).unwrap_or_default();
    if !soc.is_empty() && !board.socs().any(|own| own == soc) {
        return Err(format!("{old} has no chip with the name {soc}."));
    }
    let mut foreign: Vec<_> = boards.iter().filter(|b| b.name != old).collect();
    foreign.retain(|board| !begins_with(old, &board.name));
    let mut foreign: Vec<String> = foreign.iter().map(|board| board.name.clone()).collect();
    if !soc.is_empty() {
        let others = board.socs().filter(|own| *own != soc);
        foreign.extend(others.map(|own| format!("{old}_{own}")));
    }
    let is_own = |path: &Path| {
        let file = path.to_string_lossy();
        let file = file.strip_prefix("Kconfig.").unwrap_or(&file);
        !foreign.iter().any(|other| begins_with(file, other))
    };
    let mut files = all.clone();
    files.retain(|path, _| is_own(path) && path != Path::new("board.yml"));
    add_included(folder, &all, &mut files)?;
    if files
        .iter()
        .any(|(path, bytes)| builds_with_others(path, bytes))
    {
        return Err(format!(
            "{old} uses files of another board while it is built, so it cannot be copied. Choose \
             another board."
        ));
    }
    let renaming = Renaming {
        old,
        new: name,
        title,
    };
    let others = files.keys().filter_map(|path| {
        let new = renaming.file(path);
        (new != *path).then(|| (path.display().to_string(), new.display().to_string()))
    });
    let others: Vec<_> = others.collect();
    let mut result = vec![(
        PathBuf::from("board.yml"),
        board.renamed(name, title, soc).into_bytes(),
    )];
    for (path, bytes) in files {
        let bytes = match String::from_utf8(bytes) {
            Ok(text) => renaming.text(&path, &text, &others).into_bytes(),
            Err(binary) => binary.into_bytes(),
        };
        result.push((renaming.file(&path), bytes));
    }
    Ok(Draft {
        name: name.into(),
        id: format!("{name}{}", &id[old.len()..]),
        files: result,
    })
}
