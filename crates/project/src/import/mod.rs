//! Projects of STM32CubeIDE, Keil µVision, IAR Embedded Workbench, and with a
//! makefile of STM32CubeMX. They are
//! only read: a plan says what would be written, and nothing is replaced.

mod cmake;
mod cubeide;
mod gcc;
mod iar;
mod keil;
mod makefile;

use std::{
    fs,
    path::{Path, PathBuf},
};

use roxmltree::{Document, Node, ParsingOptions};
use serde::Serialize;

use crate::{FILE_NAME, Project};

/// Real project files stay far below.
const LARGEST: u64 = 20_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Tool {
    #[serde(rename = "STM32CubeIDE")]
    CubeIde,
    #[serde(rename = "Keil µVision")]
    Keil,
    #[serde(rename = "IAR Embedded Workbench")]
    Iar,
    #[serde(rename = "Makefile")]
    Make,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Self::CubeIde => "STM32CubeIDE",
            Self::Keil => "Keil µVision",
            Self::Iar => "IAR Embedded Workbench",
            Self::Make => "STM32CubeMX (makefile)",
        }
    }
}

/// One way to build a project, such as Debug. All paths are seen from the
/// opened folder and use `/`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Candidate {
    pub tool: Tool,
    pub file: String,
    pub configuration: String,
    /// The device in the words of the other tool.
    pub device: String,
    /// The exact name for a debug probe, if the project tells it.
    pub chip: Option<String>,
    pub sources: Vec<String>,
    pub includes: Vec<String>,
    pub defines: Vec<String>,
    pub linker_script: Option<String>,
    /// What the other tool builds.
    pub program: Option<String>,
    /// What does not come along, and what to do about it.
    pub notes: Vec<String>,
    #[serde(skip)]
    flags: Option<cmake::Flags>,
    /// New files that let GCC build a project of Keil or IAR.
    #[serde(skip)]
    files: Option<gcc::Files>,
}

impl Candidate {
    /// Whether an import adds files that build it here.
    pub fn builds(&self) -> bool {
        self.flags.is_some()
    }

    /// Whether the import changes the compiler.
    pub fn changes_compiler(&self) -> bool {
        self.files.is_some()
    }

    /// Leaves the build to the other tool. Only its program is debugged here.
    pub fn debug_only(mut self) -> Self {
        if self.changes_compiler() {
            self.flags = None;
            self.files = None;
            self.notes = vec![keeps_its_build(self.tool, self.program.as_deref())];
        }
        self
    }

    /// Changes a project of Keil or IAR for GCC, or says why it cannot be.
    fn for_gcc(
        mut self,
        folder: &Path,
        memory: Result<gcc::Memory, String>,
        machine: gcc::Machine,
    ) -> Self {
        if let Err(why) = gcc::convert(folder, &mut self, memory, machine) {
            let keeps = keeps_its_build(self.tool, self.program.as_deref());
            let why = format!("It cannot be built here with GCC. {why}");
            self.notes.splice(0..0, [why, keeps]);
        }
        self
    }
}

/// Everything that an import writes.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Plan {
    pub chip: String,
    /// New files with their text.
    pub files: Vec<(String, String)>,
    pub settings: Vec<String>,
    pub notes: Vec<String>,
    #[serde(skip)]
    project: Project,
}

/// The projects of other tools in this folder and the folders in it.
pub fn inspect(folder: &Path) -> Result<Vec<Candidate>, String> {
    let mut found = Vec::new();
    for path in project_files(folder)? {
        let shown = relative(folder, &path);
        let text = read(&path).map_err(|error| format!("{shown}: {error}"))?;
        let options = ParsingOptions {
            allow_dtd: false,
            ..ParsingOptions::default()
        };
        let document = Document::parse_with_options(text.trim_start_matches('\u{feff}'), options)
            .map_err(|error| format!("{shown} is damaged: {error}"))?;
        let place = Place {
            root: folder,
            base: parent(&shown),
            file: shown.clone(),
        };
        let root = document.root_element();
        found.extend(match extension(&path).as_str() {
            "cproject" => cubeide::read(&place, root),
            "uvprojx" | "uvproj" => keil::read(&place, root),
            _ => iar::read(&place, root),
        });
    }
    found.extend(makefile::read(folder));
    // One that can be built here helps the most, and a backup the least.
    let is_backup = |one: &Candidate| one.file.to_lowercase().contains("backup");
    found.sort_by_key(|one| (is_backup(one), !one.builds(), one.changes_compiler()));
    Ok(found)
}

/// What to do about a folder that nothing here can build yet.
pub fn advice(folder: &Path) -> Option<String> {
    let found = inspect(folder).ok()?.into_iter().next()?;
    let tool = found.tool.name();
    Some(match found.flags {
        Some(_) => format!(
            "this is a project of {tool}. Import it first, which adds files for CMake: Project \
             settings → Target, or `blinkwright import --write`"
        ),
        None => format!(
            "this is a project of {tool}. {} An import sets what debugging needs: Project \
             settings → Target, or `blinkwright import --write`",
            found.notes.join(" ")
        ),
    })
}

/// The one with this name, or the first. `file` tells projects apart.
pub fn choose(
    candidates: Vec<Candidate>,
    file: Option<&str>,
    configuration: Option<&str>,
) -> Result<Candidate, String> {
    let names: Vec<_> = candidates
        .iter()
        .map(|one| format!("{} ({})", one.configuration, one.file))
        .collect();
    let mut fitting = candidates.into_iter().filter(|one| {
        file.is_none_or(|file| one.file == file)
            && configuration.is_none_or(|name| one.configuration == name)
    });
    fitting.next().ok_or_else(|| match names.is_empty() {
        true => "This folder has no project of STM32CubeIDE, Keil or IAR, and no makefile of STM32CubeMX.".into(),
        false => format!(
            "There is no such configuration. Choose one of: {}",
            names.join(", ")
        ),
    })
}

/// Says what an import writes, without writing it. `chip` replaces the one of
/// the project.
pub fn plan(folder: &Path, candidate: &Candidate, chip: Option<&str>) -> Result<Plan, String> {
    let chip = chip.map(str::trim).filter(|chip| !chip.is_empty());
    let chip = chip.or(candidate.chip.as_deref()).ok_or_else(|| {
        format!(
            "{} names {} only as `{}`. Choose the exact chip for the debug probe.",
            candidate.file,
            if candidate.device.is_empty() {
                "no device"
            } else {
                "the device"
            },
            candidate.device
        )
    })?;
    let mut project = Project::load(folder).map_err(|error| storage::explain(&error))?;
    let mut settings = Vec::new();
    if !project.target.chip.is_empty() && !project.target.chip.eq_ignore_ascii_case(chip) {
        return Err(format!(
            "{FILE_NAME} already names {}. Change the chip in the project settings first.",
            project.target.chip
        ));
    }
    if project.target.chip.is_empty() {
        chip.clone_into(&mut project.target.chip);
        settings.push(format!("Chip: {chip}"));
    }
    let mut files = Vec::new();
    let mut notes = candidate.notes.clone();
    if let Some(flags) = &candidate.flags {
        if folder.join("CMakeLists.txt").exists() {
            notes.insert(
                0,
                "The CMakeLists.txt that is already here stays as it is.".into(),
            );
        } else {
            files = cmake::files(candidate, flags, chip)?;
            if let Some(new) = &candidate.files {
                files.push((gcc::STARTUP.into(), new.startup.clone()));
                files.push((gcc::SCRIPT.into(), new.script.clone()));
                let headers = new.headers.iter();
                files.extend(headers.map(|(name, text)| ((*name).into(), (*text).into())));
            }
            let old = needing_types(folder, &candidate.sources);
            if !old.is_empty() {
                files[0].1 += &cmake::with_types(&old);
                notes.push(format!(
                    "Newer compilers need one more header for {}. CMakeLists.txt adds it, and the \
                     file stays as it is.",
                    old.join(", ")
                ));
            }
            if project.build.program.is_empty() {
                // The one of STM32CubeIDE is often here too.
                project.build.program = "build/firmware.elf".into();
                settings.push("Program: build/firmware.elf".into());
            }
            let taken = files.iter().find(|(name, _)| folder.join(name).exists());
            if let Some((name, _)) = taken {
                return Err(format!(
                    "{name} is already here and is not replaced. Move it away to import the project."
                ));
            }
        }
    } else if let Some(program) = &candidate.program
        && project.build.program.is_empty()
    {
        project.build.program.clone_from(program);
        settings.push(format!("Program: {program}"));
    }
    if files.is_empty() && settings.is_empty() {
        return Err("Everything of this project is already set.".into());
    }
    Ok(Plan {
        chip: chip.to_owned(),
        files,
        settings,
        notes,
        project,
    })
}

/// Files that use `caddr_t` without its header, such as `sysmem.c` of older
/// versions of STM32CubeIDE. Older compilers brought it along with `stdio.h`.
fn needing_types(folder: &Path, sources: &[String]) -> Vec<String> {
    let needs = |path: &&String| {
        let is_small = |size: u64| size < 100_000;
        let path = folder.join(path);
        let text = fs::metadata(&path)
            .is_ok_and(|data| is_small(data.len()))
            .then(|| fs::read(&path).ok())
            .flatten();
        text.is_some_and(|text| {
            let text = String::from_utf8_lossy(&text);
            text.contains("caddr_t") && !text.contains("sys/types.h")
        })
    };
    let c = sources.iter().filter(|path| path.ends_with(".c"));
    c.filter(needs).cloned().collect()
}

/// Writes a plan. Files that appeared in the meantime stay.
pub fn apply(folder: &Path, plan: &Plan) -> Result<(), String> {
    let mut written: Vec<PathBuf> = Vec::new();
    let result = plan.files.iter().try_for_each(|(name, text)| {
        let path = folder.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("Cannot create {name}. {}", storage::explain(&error)))?;
        }
        storage::create(&path, text)
            .map_err(|error| format!("Cannot create {name}. {}", storage::explain(&error)))?;
        written.push(path);
        Ok(())
    });
    let result = result.and_then(|()| {
        let saved = plan.project.save(folder);
        saved.map_err(|error| format!("Cannot write {FILE_NAME}. {}", storage::explain(&error)))
    });
    if result.is_err() {
        // Half an import would be in the way of the next attempt.
        for path in written {
            fs::remove_file(&path).ok();
            // Only a folder that is empty now goes away.
            if let Some(parent) = path.parent().filter(|parent| *parent != folder) {
                fs::remove_dir(parent).ok();
            }
        }
    }
    result
}

/// Where a project file is, to translate its paths.
struct Place<'a> {
    root: &'a Path,
    /// The folder of the project file, seen from the root.
    base: String,
    file: String,
}

impl Place<'_> {
    fn stem(&self) -> String {
        let stem = Path::new(&self.file).file_stem().unwrap_or_default();
        stem.to_string_lossy().into_owned()
    }

    /// A path of the project, seen from the root. `None` for one that only the
    /// other computer has.
    fn path(&self, path: &str) -> Option<String> {
        let path = path.trim().trim_matches('"').replace('\\', "/");
        let foreign = path.contains(['$', '\n']) || path.starts_with('/') || path.contains(':');
        (!foreign && !path.is_empty()).then(|| join(&self.base, &path))
    }

    /// Paths that can be used, and a note about the others.
    fn paths<'t>(
        &self,
        what: &str,
        paths: impl IntoIterator<Item = &'t str>,
        notes: &mut Vec<String>,
    ) -> Vec<String> {
        let mut found = Vec::new();
        for path in paths
            .into_iter()
            .map(str::trim)
            .filter(|path| !path.is_empty())
        {
            match self.path(path) {
                Some(path) if !found.contains(&path) => found.push(path),
                Some(_) => {}
                None => notes.push(format!("{what} outside of the project is left out: {path}")),
            }
        }
        found
    }
}

/// Joins two paths with `/` and removes `.` and `..` where possible.
fn join(base: &str, path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in base.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    }
}

fn parent(path: &str) -> String {
    path.rsplit_once('/')
        .map_or_else(String::new, |(folder, _)| folder.into())
}

fn relative(root: &Path, path: &Path) -> String {
    let path = path.strip_prefix(root).unwrap_or(path);
    path.to_string_lossy().replace('\\', "/")
}

/// Also of `.cproject`, which is nothing but an extension.
fn extension(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn project_files(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = |folder: &Path| -> std::io::Result<Vec<PathBuf>> {
        let mut paths: Vec<_> = fs::read_dir(folder)?.flatten().map(|e| e.path()).collect();
        paths.sort();
        Ok(paths)
    };
    let here = entries(folder).map_err(|error| storage::explain(&error))?;
    // CubeMX puts the projects for Keil and IAR into folders of their own.
    let inside = here.iter().filter(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        !name.starts_with('.') && fs::symlink_metadata(path).is_ok_and(|data| data.is_dir())
    });
    let inside: Vec<_> = inside
        .flat_map(|path| entries(path).unwrap_or_default())
        .collect();
    let all = here.into_iter().chain(inside);
    let known = |path: &PathBuf| {
        matches!(
            extension(path).as_str(),
            "cproject" | "uvprojx" | "uvproj" | "ewp"
        ) && path.is_file()
    };
    Ok(all.filter(known).collect())
}

fn read(path: &Path) -> Result<String, String> {
    let size = fs::metadata(path)
        .map_err(|error| storage::explain(&error))?
        .len();
    if size > LARGEST {
        return Err("The file is too large for a project.".into());
    }
    // Old tools write comments in the code page of the computer.
    let bytes = fs::read(path).map_err(|error| storage::explain(&error))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The name for a debug probe. `None` for a kind of chips.
fn exact_chip(device: &str) -> Option<String> {
    let device = device.split([':', '\t', ' ']).next()?.trim();
    if device.starts_with("STM32") {
        // STM32F401RETx: the letters behind the size of the flash say nothing.
        let chip = device.get(..11)?;
        let exact = chip
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase());
        return exact.then(|| chip.to_owned());
    }
    let kind = matches!(device, "" | "Default" | "None")
        || device.starts_with("ARMCM")
        || device.starts_with("Cortex");
    let open = !device.starts_with("nRF") && device.contains('x');
    (!kind && !open).then(|| device.to_owned())
}

fn is_source(path: &str) -> bool {
    let name = Path::new(path)
        .extension()
        .unwrap_or_default()
        .to_string_lossy();
    matches!(
        name.as_ref(),
        "c" | "s" | "S" | "asm" | "cpp" | "cc" | "cxx" | "C"
    )
}

/// The text of the first element with this name, at any depth.
fn text<'a>(node: Node<'a, '_>, name: &str) -> &'a str {
    let found = node.descendants().find(|node| node.has_tag_name(name));
    found
        .and_then(|node| node.text())
        .unwrap_or_default()
        .trim()
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|node| node.has_tag_name(name))
}

/// Without files for GCC, only settings come along.
fn keeps_its_build(tool: Tool, program: Option<&str>) -> String {
    let program = program.unwrap_or("its program");
    format!("Build in {}, then debug {program} here.", tool.name())
}

fn is_library(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    [".lib", ".a", ".o", ".obj"]
        .iter()
        .any(|end| path.ends_with(end))
}

/// Libraries of another compiler may not fit. Often those for GCC are beside them.
fn left_out(place: &Place, libraries: &[&str], notes: &mut Vec<String>) {
    let Some(first) = libraries.first() else {
        return;
    };
    let folders = libraries.iter().filter_map(|path| place.path(path));
    let for_gcc = folders.map(|path| parent(&path)).find(|folder| {
        let entries = fs::read_dir(place.root.join(folder));
        let mut names = entries.into_iter().flatten().flatten();
        names.any(|entry| entry.file_name().to_string_lossy().contains("GCC"))
    });
    let advice = match for_gcc {
        Some(folder) => format!("Versions for GCC are in {folder}: add the one for your chip"),
        None => "Ask their maker for a version for GCC, and add it".to_owned(),
    };
    let more = match libraries.len() {
        1 => String::new(),
        count => format!(" and {} more", count - 1),
    };
    notes.push(format!(
        "Compiled libraries are left out: {first}{more}. {advice} to CMakeLists.txt."
    ));
}

#[cfg(test)]
mod tests;
