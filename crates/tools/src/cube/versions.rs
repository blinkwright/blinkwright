//! Other versions of ST's drivers than the one that Blinkwright brings. ST keeps
//! all of them on GitHub. Only what a build reads is taken from a package that
//! has up to 2 GB.
//!
//! The version that Blinkwright brings has checksums. Of the others, only
//! GitHub's encryption and the commit that ST's release names vouch for the files.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Component, Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use serde::Deserialize;

use super::{MANIFEST, all_cubes, cube_package, cube_root, matches_package, own_cube};
use crate::install::{agent, fetch_text, install, publish, recover, reserve, tools_folder};

/// Written by `cargo xtask boards`: a family, and its versions, newest first.
const LIST: &str = include_str!("../../data/cube.txt");
/// What GitHub has told since this program began.
static NEWS: Mutex<BTreeMap<String, Vec<String>>> = Mutex::new(BTreeMap::new());

const OWNER: &str = "STMicroelectronics";
const MOST_LIST: u64 = 16 * 1024 * 1024;
const MOST_FILE: u64 = 8 * 1024 * 1024;
/// The files are small, so waiting for each answer would take most of the time.
const DOWNLOADS: usize = 8;

#[derive(Deserialize)]
struct Entry {
    name: String,
    sha: String,
    git_url: String,
}

#[derive(Deserialize)]
struct Tree {
    tree: Vec<Leaf>,
    #[serde(default)]
    truncated: bool,
}

#[derive(Deserialize)]
struct Leaf {
    path: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    size: u64,
}

/// A file on GitHub, and its place in the package.
struct Source {
    url: String,
    size: u64,
    to: PathBuf,
}

fn problem(text: impl Into<String>) -> io::Error {
    io::Error::other(text.into())
}

/// As numbers, so that 1.10.0 is newer than 1.9.0.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|part| part.parse().ok());
    let all = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(all)
}

/// Whether the text is a version, before it becomes a part of an address or path.
pub fn is_cube_version(text: &str) -> bool {
    let plain = |c: u8| c.is_ascii_digit() || c == b'.';
    text.bytes().all(plain) && numbers(text).is_some()
}

fn known(family: &str) -> io::Result<()> {
    let is_known = cube_package(family).is_some();
    let why = || problem(format!("Blinkwright does not know the family {family}"));
    is_known.then_some(()).ok_or_else(why)
}

/// The versions of a family, newest first, without a question to anybody. Those
/// that ST has published after this release of Blinkwright are missing until
/// [`cube_versions`] has asked.
pub fn known_cube_versions(family: &str) -> Vec<String> {
    if let Some(news) = NEWS.lock().unwrap().get(family) {
        return news.clone();
    }
    let lines = LIST.lines().map(|line| line.split(' '));
    let mut own = lines.filter_map(|mut words| (words.next() == Some(family)).then_some(words));
    own.next()
        .into_iter()
        .flatten()
        .map(str::to_owned)
        .collect()
}

/// Asks for the versions of all families at once.
pub fn renew_cube_versions() -> io::Result<()> {
    thread::scope(|scope| {
        let all: Vec<_> = all_cubes()
            .map(|package| scope.spawn(|| cube_versions(package.family).map(drop)))
            .collect();
        let mut all = all.into_iter().map(|one| one.join());
        all.try_for_each(|one| one.unwrap_or_else(|_| Err(problem("a question crashed"))))
    })
}

/// All versions that ST has published for a family, newest first. The list for
/// Git has no limit of requests, unlike GitHub's own interface.
pub fn cube_versions(family: &str) -> io::Result<Vec<String>> {
    known(family)?;
    let url =
        format!("https://github.com/{OWNER}/STM32Cube{family}/info/refs?service=git-upload-pack");
    let list = fetch_text(&url, MOST_LIST)
        .map_err(|error| problem(format!("Cannot ask GitHub for ST's versions: {error}")))?
        .ok_or_else(|| problem(format!("ST has no STM32Cube{family} on GitHub any more")))?;
    let versions = versions_in(&list);
    match versions.is_empty() {
        true => Err(problem("GitHub gave no list of versions. Try again later.")),
        false => {
            let mut news = NEWS.lock().unwrap();
            news.insert(family.to_owned(), versions.clone());
            Ok(versions)
        }
    }
}

fn versions_in(list: &str) -> Vec<String> {
    let tags = list.lines().filter_map(|line| {
        let version = line.split_once(" refs/tags/v")?.1.trim_end();
        is_cube_version(version).then(|| version.to_owned())
    });
    let mut versions: Vec<_> = tags.collect();
    versions.sort_by_key(|version| std::cmp::Reverse(numbers(version)));
    versions.dedup();
    versions
}

/// Downloads a version beside those of STM32CubeMX, unless Blinkwright has it.
pub fn install_own_cube(
    family: &str,
    version: &str,
    progress: impl Fn(u64, u64) -> bool + Sync,
) -> io::Result<PathBuf> {
    known(family)?;
    let device = cube_package(family).map_or("", |package| package.device);
    match own_cube(family, version, device) {
        Some(folder) => Ok(folder),
        None => download(family, version, device, progress),
    }
}

/// Downloads a version, unless it is on this computer. `progress` gets the bytes
/// so far and all of them, and stops the download by returning false. Returns
/// the folder of the package.
pub fn install_cube(
    family: &str,
    version: &str,
    device: &str,
    progress: impl Fn(u64, u64) -> bool + Sync,
) -> io::Result<PathBuf> {
    known(family)?;
    match cube_root(family, version, device) {
        Some(root) => Ok(root),
        None => download(family, version, device, progress),
    }
}

fn download(
    family: &str,
    version: &str,
    device: &str,
    progress: impl Fn(u64, u64) -> bool + Sync,
) -> io::Result<PathBuf> {
    if !is_cube_version(version) {
        return Err(problem(format!("{version} is no version, such as 1.28.3")));
    }
    // Blinkwright knows the checksums of this one.
    if let Some(package) = cube_package(family).filter(|package| package.version == version) {
        let size = crate::download(package.tool).map_or(0, |download| download.size);
        install(package.tool, false, |bytes| progress(bytes, size))?;
        let missing = || problem("the drivers are not complete. Try again");
        return own_cube(family, version, device).ok_or_else(missing);
    }
    let tools = tools_folder().ok_or_else(|| problem("there is no settings folder"))?;
    fs::create_dir_all(&tools)?;
    let id = format!("stm32cube-{}-{version}", family.to_ascii_lowercase());
    let _installation = reserve(&tools, &id)?;
    let folder = tools.join(&id);
    let backup = tools.join(format!("{id}.previous"));
    recover(&folder, &backup)?;
    let new = tools.join(format!("{id}.part"));
    if new.try_exists()? {
        fs::remove_dir_all(&new)?;
    }
    let result = sources(family, version)
        .and_then(|sources| fetch_all(&sources, &new, &progress))
        .and_then(|()| correct_manifest(&new, family, version))
        .and_then(|()| {
            if !matches_package(&new, family, version, device) {
                return Err(problem(format!(
                    "STM32Cube{family} {version} has no drivers for the {device}. Choose a newer version"
                )));
            }
            publish(&new, &folder, &backup)
        });
    fs::remove_dir_all(&new).ok();
    result.map(|()| folder)
}

/// Two releases of ST name the version before them, such as F4 1.25.1.
fn correct_manifest(package: &Path, family: &str, version: &str) -> io::Result<()> {
    let path = package.join(MANIFEST);
    let text = fs::read_to_string(&path).unwrap_or_default();
    if text.contains(&format!("\"FW.{family}.{version}\"")) {
        return Ok(());
    }
    let text = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Package DBVersion=\"2.0\">\n \
         <PackDescription Release=\"FW.{family}.{version}\"/>\n</Package>\n"
    );
    fs::write(path, text)
}

fn ask<T: for<'a> Deserialize<'a>>(path: &str) -> io::Result<T> {
    let url = format!("https://api.github.com/repos/{OWNER}/{path}");
    let text = fetch_text(&url, MOST_LIST).map_err(|error| {
        let why = error.to_string();
        match why.contains("403") || why.contains("429") {
            true => problem(
                "GitHub allows only 60 questions in an hour from one address. Try again in an hour",
            ),
            false => problem(format!("Cannot ask GitHub for ST's drivers: {why}")),
        }
    })?;
    let text = text.ok_or_else(|| problem("ST has not published this version on GitHub"))?;
    serde_json::from_str(&text).map_err(io::Error::other)
}

/// All files that a build with GCC or Clang can read.
fn sources(family: &str, version: &str) -> io::Result<Vec<Source>> {
    let main = format!("STM32Cube{family}");
    let list = |folder: &str| -> io::Result<Vec<Entry>> {
        ask(&format!("{main}/contents/{folder}?ref=v{version}"))
    };
    let folder = |parent: &'static str, name: String| -> io::Result<Vec<Source>> {
        let entry = list(parent)?.into_iter().find(|entry| entry.name == name);
        let missing = || {
            problem(format!(
                "STM32Cube{family} {version} has no {parent}/{name}"
            ))
        };
        files_of(
            &main,
            version,
            &format!("{parent}/{name}"),
            &entry.ok_or_else(missing)?,
        )
    };
    let mut all = folder("Drivers", format!("STM32{family}xx_HAL_Driver"))?;
    all.extend(folder(
        "Drivers/CMSIS/Device/ST",
        format!("STM32{family}xx"),
    )?);
    all.extend(folder("Drivers/CMSIS", "Include".into())?);
    all.push(Source {
        url: raw(&main, &format!("v{version}"), MANIFEST),
        size: 0,
        to: MANIFEST.into(),
    });
    Ok(all)
}

fn raw(repository: &str, commit: &str, path: &str) -> String {
    format!("https://raw.githubusercontent.com/{OWNER}/{repository}/{commit}/{path}")
}

/// Newer releases name a commit of another repository of ST, older ones have the
/// files themselves.
fn files_of(main: &str, version: &str, folder: &str, entry: &Entry) -> io::Result<Vec<Source>> {
    let mut address = entry.git_url.split('/').skip_while(|part| *part != OWNER);
    let repository = address.nth(1).unwrap_or_default();
    let is_plain = |c: u8| c.is_ascii_alphanumeric() || b"-_".contains(&c);
    let is_commit = entry.sha.bytes().all(|c| c.is_ascii_hexdigit());
    if repository.is_empty() || !repository.bytes().all(is_plain) || !is_commit {
        return Err(problem("GitHub describes ST's drivers in an unknown way"));
    }
    let tree: Tree = ask(&format!("{repository}/git/trees/{}?recursive=1", entry.sha))?;
    if tree.truncated {
        return Err(problem("GitHub's list of ST's drivers is not complete"));
    }
    let wanted = tree
        .tree
        .iter()
        .filter(|leaf| leaf.kind == "blob" && is_wanted(folder, &leaf.path));
    let sources = wanted.map(|leaf| Source {
        url: match repository == main {
            true => raw(
                main,
                &format!("v{version}"),
                &format!("{folder}/{}", leaf.path),
            ),
            false => raw(repository, &entry.sha, &leaf.path),
        },
        size: leaf.size,
        to: Path::new(folder).join(&leaf.path),
    });
    Ok(sources.collect())
}

fn is_wanted(folder: &str, path: &str) -> bool {
    let is_safe = Path::new(path)
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
        && !path.contains([':', '\\', '%', '?', '#']);
    let is_code = path.ends_with(".c") || path.ends_with(".h");
    let is_licence = !path.contains('/') && path.to_ascii_lowercase().starts_with("license");
    let wanted = match folder.rsplit('/').next() {
        // Those of other compilers, and for processors without a microcontroller.
        Some("Include") => {
            let others = [
                "cmsis_armcc",
                "cmsis_iccarm",
                "cmsis_ticcs",
                "a-profile",
                "r-profile",
            ];
            is_code && !others.iter().any(|other| path.starts_with(other))
        }
        Some(name) if name.ends_with("_HAL_Driver") => {
            is_code && (path.starts_with("Inc/") || path.starts_with("Src/"))
        }
        _ => {
            let templates = "Source/Templates/";
            is_code && (path.starts_with("Include/") || path.starts_with(templates))
                || path.starts_with("Source/Templates/gcc/") && path.ends_with(".s")
        }
    };
    is_safe && (wanted || is_licence)
}

fn fetch_all(
    sources: &[Source],
    folder: &Path,
    progress: &(impl Fn(u64, u64) -> bool + Sync),
) -> io::Result<()> {
    let all = sources.iter().map(|source| source.size).sum();
    let (next, done) = (AtomicUsize::new(0), AtomicU64::new(0));
    let (stop, failure) = (AtomicBool::new(false), Mutex::new(None));
    // One for all, because it keeps the connections open.
    let agent = agent("https://raw.githubusercontent.com");
    let work = || {
        while !stop.load(Ordering::Relaxed) {
            let Some(source) = sources.get(next.fetch_add(1, Ordering::Relaxed)) else {
                return;
            };
            let result = fetch_one(&agent, source, folder).and_then(|()| {
                let bytes = done.fetch_add(source.size, Ordering::Relaxed) + source.size;
                let goes_on = progress(bytes, all);
                goes_on.then_some(()).ok_or_else(|| problem("stopped"))
            });
            if let Err(error) = result {
                stop.store(true, Ordering::Relaxed);
                failure.lock().unwrap().get_or_insert(error);
            }
        }
    };
    thread::scope(|scope| {
        for _ in 0..DOWNLOADS {
            scope.spawn(work);
        }
    });
    failure.into_inner().unwrap().map_or(Ok(()), Err)
}

/// GitHub sometimes drops one of several hundred.
fn fetch_one(agent: &ureq::Agent, source: &Source, folder: &Path) -> io::Result<()> {
    let get = || -> io::Result<Vec<u8>> {
        let response = agent.get(&source.url).call().map_err(io::Error::other)?;
        let body = response.into_body().into_with_config().limit(MOST_FILE);
        body.read_to_vec().map_err(io::Error::other)
    };
    let bytes = get().or_else(|_| {
        thread::sleep(Duration::from_secs(1));
        get()
    });
    let name = source.to.display();
    let bytes = bytes.map_err(|error| problem(format!("Cannot download {name}: {error}")))?;
    if source.size != 0 && bytes.len() as u64 != source.size {
        return Err(problem(format!("{name} did not arrive completely")));
    }
    let path = folder.join(&source.to);
    fs::create_dir_all(path.parent().unwrap_or(folder))?;
    fs::write(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_versions_of_st() {
        let list = "001e# service=git-upload-pack\n\
                    003f42a1 refs/tags/v1.9.0\n0042b5ab refs/tags/v1.9.0^{}\n\
                    003f42a1 refs/tags/v1.10.0\n003f42a1 refs/heads/v1.11.0\n\
                    003f42a1 refs/tags/v1.12.0-rc1\n003f42a1 refs/tags/v1.10.1\n";
        assert_eq!(versions_in(list), ["1.10.1", "1.10.0", "1.9.0"]);
        for wrong in ["", "1.2", "1.2.3.4", "../1.2.3", "1.2.x", "+1.2.3"] {
            assert!(!is_cube_version(wrong), "{wrong}");
        }
    }

    #[test]
    fn brings_the_versions_of_all_families() {
        for package in all_cubes() {
            let all = known_cube_versions(package.family);
            assert!(
                all.iter().any(|one| one == package.version),
                "{}: run `cargo xtask boards --write`",
                package.name
            );
            let mut sorted = all.clone();
            sorted.sort_by_key(|version| std::cmp::Reverse(numbers(version)));
            assert_eq!(all, sorted);
        }
        assert_eq!(LIST.lines().count(), all_cubes().count() + 1);
    }

    #[test]
    fn takes_only_what_a_build_reads() {
        let hal = "Drivers/STM32G0xx_HAL_Driver";
        let chip = "Drivers/CMSIS/Device/ST/STM32G0xx";
        let core = "Drivers/CMSIS/Include";
        for (folder, path) in [
            (hal, "Inc/Legacy/stm32_hal_legacy.h"),
            (hal, "Src/stm32g0xx_hal.c"),
            (hal, "LICENSE.md"),
            (chip, "Include/stm32g071xx.h"),
            (chip, "Source/Templates/system_stm32g0xx.c"),
            (chip, "Source/Templates/gcc/startup_stm32g071xx.s"),
            (core, "core_cm0plus.h"),
            (core, "m-profile/cmsis_gcc_m.h"),
        ] {
            assert!(is_wanted(folder, path), "{path}");
        }
        for (folder, path) in [
            (hal, "Release_Notes.html"),
            (hal, "Inc/../../../../main.c"),
            (hal, "Src/C:x.c"),
            (chip, "Source/Templates/iar/startup_stm32g071xx.s"),
            (core, "cmsis_armcc.h"),
        ] {
            assert!(!is_wanted(folder, path), "{path}");
        }
    }

    #[test]
    fn names_the_version_that_st_forgot() {
        let folder =
            std::env::temp_dir().join(format!("blinkwright-manifest-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let read = || fs::read_to_string(folder.join(MANIFEST)).unwrap();
        let old = "<PackDescription Release=\"FW.F4.1.25.0\"/>";
        fs::write(folder.join(MANIFEST), old).unwrap();
        correct_manifest(&folder, "F4", "1.25.0").unwrap();
        assert_eq!(read(), old);
        correct_manifest(&folder, "F4", "1.25.1").unwrap();
        assert!(read().contains("Release=\"FW.F4.1.25.1\""));
        fs::remove_dir_all(folder).unwrap();
    }
}
