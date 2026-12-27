//! The boards of Zephyr, of the nRF Connect SDK and of the Pico SDK, in the
//! versions that Blinkwright installs. The program shows them before any of them
//! is on the computer.

use std::{collections::BTreeMap, fs, path::Path, process::Command, thread};

use regex::Regex;

use crate::{
    boards::advice,
    projects::{output, target},
};

const ZEPHYR: &str = "https://github.com/zephyrproject-rtos/zephyr";
const NORDIC: &str = "https://github.com/nrfconnect/sdk-nrf";
/// Zephyr as Nordic changed it.
const NORDIC_ZEPHYR: &str = "https://github.com/nrfconnect/sdk-zephyr";
const PICO: &str = "https://github.com/raspberrypi/pico-sdk";

/// What tells about boards, without pictures and programs.
const FILES: [&str; 14] = [
    "/west.yml",
    "/VERSION",
    "/boards/**/*.yml",
    "/boards/**/*.yaml",
    "/boards/**/*.dts",
    "/boards/**/*.dtsi",
    "/soc/**/soc.yml",
    "/dts/bindings/vendor-prefixes.txt",
    "/samples/**/sample.yaml",
    "/samples/**/tests.yaml",
    "/samples/**/testcase.yaml",
    "/samples/**/boards/*",
    "/src/boards/include/boards/*.h",
    "/pico_sdk_version.cmake",
];

struct Versions {
    /// The last of each series, the newest first.
    zephyr: Vec<String>,
    nordic: Vec<String>,
    pico: String,
}

pub fn run(root: &Path, writes: bool) -> Result<Vec<String>, String> {
    let versions = Versions::installed(root)?;
    let folder = target(root).join("sdk-boards");
    let pico = folder.join(format!("pico-sdk-{}", versions.pico));
    let place = |kind: &str, version: &String| folder.join(format!("{kind}-{version}"));
    let of_nordic = |version: &String| {
        let nordic = place("ncs", version);
        download(&nordic.join("nrf"), NORDIC, &format!("v{version}"))?;
        let manifest = fs::read_to_string(nordic.join("nrf/west.yml")).unwrap_or_default();
        let revision = revision_of_zephyr(&manifest)
            .ok_or("west.yml of the nRF Connect SDK names no version of Zephyr")?;
        download(&nordic.join("zephyr"), NORDIC_ZEPHYR, revision)
    };
    let of_zephyr = |version: &String| {
        let folder = place("zephyr", version).join("zephyr");
        download(&folder, ZEPHYR, &format!("v{version}"))
    };
    thread::scope(|all| {
        // Each of them mostly waits for the server.
        let mut others = vec![all.spawn(|| download(&pico, PICO, &versions.pico))];
        others.extend(
            versions
                .nordic
                .iter()
                .map(|one| all.spawn(|| of_nordic(one))),
        );
        others.extend(
            versions
                .zephyr
                .iter()
                .map(|one| all.spawn(|| of_zephyr(one))),
        );
        let mut others = others.into_iter().map(|one| one.join());
        others.try_for_each(|one| one.map_err(|_| "a download crashed".to_owned())?)
    })?;

    let mut print = Command::new(env!("CARGO"));
    print.current_dir(root);
    print.args(["run", "--quiet", "--locked", "-p", "client"]);
    print.args(["--example", "boards", "--"]).arg(&pico);
    print.args(versions.zephyr.iter().map(|one| place("zephyr", one)));
    print.args(versions.nordic.iter().map(|one| place("ncs", one)));
    let printed = text(&mut print)?;

    let (zephyr, nordic) = (&versions.zephyr[0], &versions.nordic[0]);
    let sdks = format!("# zephyr-{zephyr}, ncs-{nordic}");
    let lists = [
        ("zephyr", sdks, "crates/tools/data/zephyr.txt"),
        (
            "pico",
            format!("# pico-sdk-{}", versions.pico),
            "crates/tools/data/pico.txt",
        ),
    ];
    let mut summary = newer(&versions)?;
    for (kind, head, file) in lists {
        let new = lines_of(&printed, kind);
        if new.is_empty() {
            return Err(format!("no board of {kind} was found. Look at its files"));
        }
        summary.push(compare(root, file, &head, &new, writes)?);
    }
    Ok(summary)
}

fn compare(
    root: &Path,
    file: &str,
    head: &str,
    new: &[&str],
    writes: bool,
) -> Result<String, String> {
    let path = root.join(file);
    let old = fs::read_to_string(&path).map_err(|error| format!("{file}: {error}"))?;
    let text = format!("{head}\n{}\n", new.join("\n"));
    if old == text {
        return Ok(format!("{file} has all {} boards", new.len()));
    }
    let own: Vec<_> = old.lines().filter(|line| !line.starts_with('#')).collect();
    let changes = differences(&own, new);
    for line in &changes {
        println!("{line}");
    }
    if !writes {
        return Ok(advice(file, changes.len().max(1)));
    }
    fs::write(&path, text).map_err(|error| format!("{file}: {error}"))?;
    Ok(format!("{file} has {} boards now", new.len()))
}

fn differences(old: &[&str], new: &[&str]) -> Vec<String> {
    let id = |line: &str| line.split(['\t', ' ']).next().unwrap_or("").to_owned();
    let map = |lines: &[&str]| -> BTreeMap<String, String> {
        lines
            .iter()
            .map(|line| (id(line), (*line).to_owned()))
            .collect()
    };
    let (old, new) = (map(old), map(new));
    let mut all: Vec<_> = new
        .iter()
        .filter_map(|(id, line)| match old.get(id) {
            None => Some(format!("new      {id}")),
            Some(own) if own != line => Some(format!("changed  {id}")),
            Some(_) => None,
        })
        .collect();
    let gone = old.keys().filter(|id| !new.contains_key(*id));
    all.extend(gone.map(|id| format!("gone     {id}")));
    all
}

fn text(command: &mut Command) -> Result<String, String> {
    let printed = output(command)?.stdout;
    Ok(String::from_utf8_lossy(&printed).into_owned())
}

fn lines_of<'a>(printed: &'a str, kind: &str) -> Vec<&'a str> {
    let lines = printed.lines();
    let own = lines.filter_map(|line| line.strip_prefix(kind)?.strip_prefix(' '));
    own.collect()
}

impl Versions {
    /// Those that the program installs. The list must not promise others.
    fn installed(root: &Path) -> Result<Self, String> {
        let find = |file: &str, pattern: &str| {
            let text = fs::read_to_string(root.join(file)).map_err(|e| format!("{file}: {e}"))?;
            let found = Regex::new(pattern).expect("a pattern of this file");
            let found = found
                .captures(&text)
                .map(|numbers| numbers[1].replace('_', "."));
            found.ok_or_else(|| format!("{file} names no version for {pattern}"))
        };
        let platforms = "crates/tools/src/platforms.rs";
        let list = |name: &str| {
            let all = find(platforms, &format!(r#"{name}: [^=]+= \[([^\]]+)\]"#))?;
            Ok::<_, String>(last_of_each_series(&all))
        };
        Ok(Self {
            zephyr: list("ZEPHYR_VERSIONS")?,
            nordic: list("NORDIC_VERSIONS")?,
            pico: find("crates/tools/src/pico.rs", r#""pico-sdk-([0-9.]+)""#)?,
        })
    }
}

/// Of `"4.5.1", "4.5.0", "4.4.3"` the first and the last.
fn last_of_each_series(list: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for version in list.split('"').filter(|text| numbers(text).len() == 3) {
        let is_known = all
            .last()
            .is_some_and(|last| numbers(last)[..2] == numbers(version)[..2]);
        if !is_known {
            all.push(version.to_owned());
        }
    }
    all
}

/// The user should not get an old SDK for ever, and its number is changed by hand.
fn newer(versions: &Versions) -> Result<Vec<String>, String> {
    let all = [
        ("Zephyr", ZEPHYR, &versions.zephyr[0]),
        ("the nRF Connect SDK", NORDIC, &versions.nordic[0]),
        ("the Pico SDK", PICO, &versions.pico),
    ];
    let mut notes = Vec::new();
    for (name, url, own) in all {
        let tags = text(Command::new("git").args(["ls-remote", "--tags", "--refs", url]))?;
        if let Some(last) = newest(&tags).filter(|last| numbers(last) > numbers(own)) {
            notes.push(format!(
                "There is {name} {last}, and Blinkwright installs {own}. Change the version in \
                 crates/tools, then run this again"
            ));
        }
    }
    Ok(notes)
}

/// Without those before a release, such as `v4.5.1-rc1`.
fn newest(tags: &str) -> Option<String> {
    let names = tags.lines().filter_map(|line| line.rsplit('/').next());
    let names = names.map(|name| name.strip_prefix('v').unwrap_or(name));
    let is_release = |name: &&str| {
        let mut parts = name.split('.');
        parts.clone().count() == 3
            && parts.all(|part| part.len() < 4 && part.parse::<u32>().is_ok())
    };
    let last = names.filter(is_release).max_by_key(|name| numbers(name));
    last.map(str::to_owned)
}

fn numbers(version: &str) -> Vec<u32> {
    let parts = version.split('.');
    parts.filter_map(|part| part.parse().ok()).collect()
}

fn revision_of_zephyr(manifest: &str) -> Option<&str> {
    let (_, rest) = manifest.split_once("- name: zephyr\n")?;
    let own = rest.split("- name:").next()?;
    let mut lines = own.lines().map(str::trim);
    lines.find_map(|line| line.strip_prefix("revision:").map(str::trim))
}

/// Only the files that are read, of one version.
fn download(folder: &Path, url: &str, version: &str) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let git = |arguments: &[&str]| {
        let mut git = Command::new("git");
        git.current_dir(folder)
            .args(["-c", "core.longpaths=true", "-c", "core.autocrlf=false"])
            .args(arguments);
        output(&mut git)
    };
    let done = folder.join(".git/blinkwright-done");
    if fs::read_to_string(&done).is_ok_and(|own| own == version) {
        return Ok(());
    }
    println!("reading {url} {version}");
    if !folder.join(".git").exists() {
        git(&["init", "--quiet"])?;
        git(&["remote", "add", "origin", url])?;
    }
    git(&[&["sparse-checkout", "set", "--no-cone"], &FILES[..]].concat())?;
    let from = ["fetch", "--quiet", "--depth", "1", "--filter=blob:none"];
    git(&[&from[..], &["origin", version]].concat())?;
    git(&["checkout", "--quiet", "--force", "--detach", "FETCH_HEAD"])?;
    fs::write(done, version).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_newest_release_and_what_nordic_builds_on() {
        let tags = "1\trefs/tags/v4.10.0\n2\trefs/tags/v4.9.2\n3\trefs/tags/v5.0.0-rc1\n\
                    4\trefs/tags/zephyr-v9.0.0\n";
        assert_eq!(newest(tags).as_deref(), Some("4.10.0"));
        assert_eq!(newest("1\trefs/tags/2.3.1\n").as_deref(), Some("2.3.1"));
        let manifest = "  projects:\n    - name: zephyr\n      repo-path: sdk-zephyr\n      \
                        revision: v4.4.2-ncs3\n    - name: other\n      revision: x\n";
        assert_eq!(revision_of_zephyr(manifest), Some("v4.4.2-ncs3"));
        assert_eq!(revision_of_zephyr("- name: other\nrevision: x\n"), None);
    }

    #[test]
    fn tells_which_boards_are_new_changed_and_gone() {
        let old = ["a\tA\t1", "b\tB\t1", "pico RP2040"];
        let new = ["a\tA\t2", "c\tC\t1", "pico RP2040"];
        let lines = differences(&old, &new);
        assert_eq!(lines, ["changed  a", "new      c", "gone     b"]);
    }

    #[test]
    fn the_versions_stand_in_the_program() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let versions = Versions::installed(root).unwrap();
        assert_eq!(numbers(&versions.pico).len(), 3);
        assert!(versions.zephyr.len() > 3 && versions.nordic.len() > 3);
        let list = "\n \"4.5.1\", \"4.5.0\",\n \"4.4.3\",\n";
        assert_eq!(last_of_each_series(list), ["4.5.1", "4.4.3"]);
    }
}
