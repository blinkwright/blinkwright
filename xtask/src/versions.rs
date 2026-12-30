//! Compares the versions that Blinkwright was tried with to the newest ones of
//! their makers, so that somebody tries these before the users do.

use std::{fs, path::Path, process::Command, thread};

use regex::Regex;

use crate::projects::output;

const LIST: &str = "crates/tools/data/tried.txt";

/// Where a maker names its versions, and how.
enum Source {
    /// The tags of a repository. The pattern has the version in brackets.
    Tags(&'static str, &'static str),
    Page(&'static str, &'static str),
}

/// ST names its versions only behind a login, and its firmware for probes comes
/// with STM32CubeProgrammer.
const SOURCES: [(&str, Source); 4] = [
    (
        "OpenOCD",
        Source::Tags(
            "https://github.com/espressif/openocd-esp32",
            r"refs/tags/(v[0-9.]+-esp32-[0-9]{8})$",
        ),
    ),
    (
        "QEMU",
        Source::Tags(
            "https://gitlab.com/qemu-project/qemu.git",
            r"refs/tags/v([0-9]+\.[0-9]+\.[0-9]+)$",
        ),
    ),
    (
        "Cppcheck",
        Source::Tags(
            "https://github.com/danmar/cppcheck",
            r"refs/tags/([0-9]+\.[0-9]+\.[0-9]+)$",
        ),
    ),
    (
        "J-Link Software",
        Source::Page(
            "https://www.segger.com/downloads/jlink/ReleaseNotes_JLink.html",
            r"Version V([0-9]+\.[0-9]+[a-z]?)[^0-9a-z]",
        ),
    ),
];

pub fn run(root: &Path) -> Result<String, String> {
    let list = fs::read_to_string(root.join(LIST)).map_err(|error| format!("{LIST}: {error}"))?;
    // Each of them only waits for its server.
    let found: Vec<_> = thread::scope(|scope| {
        let ask = |(name, source)| scope.spawn(move || (name, newest(source)));
        let all: Vec<_> = SOURCES
            .iter()
            .map(|(name, source)| ask((*name, source)))
            .collect();
        all.into_iter().map(|one| one.join()).collect()
    });
    let mut lines = Vec::new();
    for one in found {
        let (name, newest) = one.map_err(|_| "a question crashed".to_owned())?;
        let newest = newest?;
        let tried = last_tried(&list, name).ok_or_else(|| format!("{LIST} lacks {name}"))?;
        lines.push(match numbers(&newest) > numbers(tried) {
            true => format!("{name}: try {newest}. The newest one that was tried is {tried}"),
            false => format!("{name}: {tried} is the newest"),
        });
    }
    let known = |line: &&str| SOURCES.iter().any(|(name, _)| line.starts_with(name));
    let others = list.lines().filter(|line| !line.starts_with('#'));
    for line in others.filter(|line| !known(line)) {
        lines.push(format!(
            "{line}. Look yourself whether there is a newer one"
        ));
    }
    lines.push(format!(
        "After `test-board` has passed with a newer version, add it to {LIST}"
    ));
    Ok(lines.join("\n"))
}

fn last_tried<'a>(list: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = list.lines().filter_map(|line| line.split_once(':'));
    let (_, versions) = lines.find(|(own, _)| *own == name)?;
    versions.split_whitespace().next_back()
}

fn newest(source: &Source) -> Result<String, String> {
    let (url, pattern, printed) = match source {
        Source::Tags(url, pattern) => {
            let mut git = Command::new("git");
            (
                url,
                pattern,
                output(git.args(["ls-remote", "--tags", "--refs", url]))?,
            )
        }
        Source::Page(url, pattern) => {
            let mut curl = Command::new("curl");
            (
                url,
                pattern,
                output(curl.args(["-fsSL", "--max-time", "60", url]))?,
            )
        }
    };
    let text = String::from_utf8_lossy(&printed.stdout);
    newest_in(&text, pattern).ok_or_else(|| format!("{url} names no version any more"))
}

fn newest_in(text: &str, pattern: &str) -> Option<String> {
    let pattern = Regex::new(&format!("(?m){pattern}")).expect("the pattern is right");
    let all = pattern.captures_iter(text).map(|one| one[1].to_owned());
    all.max_by_key(|version| numbers(version))
}

/// `10.16a` comes after `10.16`.
fn numbers(version: &str) -> Vec<u32> {
    let parts = version.split(|c: char| !c.is_ascii_digit());
    let letter = version.chars().last().filter(char::is_ascii_lowercase);
    let numbers = parts.filter_map(|part| part.parse().ok());
    numbers.chain(letter.map(u32::from)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_newest_version() {
        let of = |name: &str, text: &str| {
            let (_, source) = SOURCES.iter().find(|(own, _)| *own == name).unwrap();
            let (Source::Tags(_, pattern) | Source::Page(_, pattern)) = source;
            newest_in(text, pattern)
        };
        let tags = "a\trefs/tags/v9.2.4\nb\trefs/tags/v11.2.0\nc\trefs/tags/v11.3.0-rc1\n";
        assert_eq!(of("QEMU", tags).unwrap(), "11.2.0");
        let page = "<h2>Version V10.16a (2026-12-28)</h2> <h2>Version V10.16 (2026-12-22)</h2>";
        assert_eq!(of("J-Link Software", page).unwrap(), "10.16a");
        assert_eq!(of("OpenOCD", "nothing"), None);
        assert_eq!(last_tried("# x\nQEMU: 1.0 2.0\n", "QEMU"), Some("2.0"));
    }
}
