//! The versions of ST's drivers for each family. The program offers them also
//! without a connection.

use std::{fs, path::Path, process::Command, thread};

use regex::Regex;

use crate::{boards::advice, projects::output};

const LIST: &str = "crates/tools/data/cube.txt";
const HEAD: &str = "# What ST has published for each family, newest first";
/// They name the version that Blinkwright recommends.
const SOURCES: [&str; 2] = [
    "crates/tools/src/cube.rs",
    "crates/tools/src/cube/packages.rs",
];

pub fn run(root: &Path, writes: bool) -> Result<Vec<String>, String> {
    let read = |name: &str| {
        fs::read_to_string(root.join(name)).map_err(|error| format!("{name}: {error}"))
    };
    let own = recommended(&(read(SOURCES[0])? + &read(SOURCES[1])?));
    // Each of them only waits for the server.
    let found: Result<Vec<_>, String> = thread::scope(|scope| {
        let all: Vec<_> = own
            .iter()
            .map(|(family, _)| scope.spawn(|| published(family)))
            .collect();
        let all = all.into_iter().map(|one| one.join());
        all.map(|one| one.map_err(|_| "a question crashed".to_owned())?)
            .collect()
    });
    let mut notes = Vec::new();
    let mut lines = vec![HEAD.to_owned()];
    for ((family, own), versions) in own.iter().zip(found?) {
        if !versions.contains(own) {
            return Err(format!("ST has no STM32Cube{family} {own} any more"));
        }
        if versions[0] != *own {
            notes.push(format!(
                "There is STM32Cube{family} {}, and Blinkwright recommends {own}. To change it, \
                 correct crates/tools/src/cube and try the boards of this family",
                versions[0]
            ));
        }
        lines.push(format!("{family} {}", versions.join(" ")));
    }
    let new = lines.join("\n") + "\n";
    let old = fs::read_to_string(root.join(LIST)).unwrap_or_default();
    let changed: Vec<_> = lines
        .iter()
        .filter(|line| !old.lines().any(|own| own == **line))
        .collect();
    notes.push(match (new == old, writes) {
        (true, _) => format!("{LIST} has all versions of {} families", own.len()),
        (false, true) => {
            fs::write(root.join(LIST), new).map_err(|error| format!("{LIST}: {error}"))?;
            format!("{LIST} is up to date now")
        }
        (false, false) => {
            for line in &changed {
                println!("changed  {line}");
            }
            advice(LIST, changed.len().max(1))
        }
    });
    Ok(notes)
}

fn published(family: &str) -> Result<Vec<String>, String> {
    let url = format!("https://github.com/STMicroelectronics/STM32Cube{family}");
    let printed = output(Command::new("git").args(["ls-remote", "--tags", "--refs", &url]))?;
    let versions = versions_in(&String::from_utf8_lossy(&printed.stdout));
    match versions.is_empty() {
        true => Err(format!("{url} names no version")),
        false => Ok(versions),
    }
}

/// Families with their version, as `cube_of!("F4", "f4", "1.28.3"` names them.
fn recommended(source: &str) -> Vec<(String, String)> {
    let line =
        r#""([A-Z][A-Z0-9]+)",[ \r\n]*"[a-z][a-z0-9]+",[ \r\n]*"([0-9]+[.][0-9]+[.][0-9]+)""#;
    let line = Regex::new(line).expect("the pattern is right");
    let all = line.captures_iter(source);
    let mut all: Vec<_> = all
        .map(|one| (one[1].to_owned(), one[2].to_owned()))
        .collect();
    all.sort();
    all
}

fn versions_in(tags: &str) -> Vec<String> {
    let number = |text: &str| -> Option<[u32; 3]> {
        let parts: Option<Vec<u32>> = text.split('.').map(|part| part.parse().ok()).collect();
        parts?.try_into().ok()
    };
    let names = tags
        .lines()
        .filter_map(|line| line.split_once("refs/tags/v"));
    let mut all: Vec<_> = names
        .filter_map(|(_, name)| Some((number(name)?, name.to_owned())))
        .collect();
    all.sort_by(|a, b| b.cmp(a));
    all.dedup();
    all.into_iter().map(|(_, name)| name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tags_and_what_is_recommended() {
        let tags = "a\trefs/tags/v1.9.0\nb\trefs/tags/v1.10.0\nc\trefs/tags/v1.11.0-rc1\n\
                    d\trefs/tags/1.12.0\n";
        assert_eq!(versions_in(tags), ["1.10.0", "1.9.0"]);
        let source = "cube_of!(\n    CubeF4,\n    \"F4\",\n    \"f4\",\n    \"1.28.3\",\n";
        assert_eq!(recommended(source), [("F4".into(), "1.28.3".into())]);
    }
}
