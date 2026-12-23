//! What was built from which sources. Kept outside the project, because the
//! build folder is often deleted.

use std::{
    fs, io,
    ops::Range,
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
    time::SystemTime,
};

use git::{Repository, Sources};
use project::size::Report;
use serde::{Deserialize, Serialize};

use crate::{digest, now};

const MOST_BUILDS: usize = 200;
/// Programs change their RAM, so it proves nothing.
const RAM: Range<u32> = 0x2000_0000..0x4000_0000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub address: u32,
    pub length: u32,
    pub digest: String,
}

impl Part {
    pub fn of(address: u32, bytes: &[u8]) -> Self {
        Self {
            address,
            length: bytes.len() as u32,
            digest: digest(bytes),
        }
    }

    pub fn is(&self, bytes: &[u8]) -> bool {
        bytes.len() == self.length as usize && digest(bytes) == self.digest
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Build {
    /// Seconds since 1970.
    pub time: i64,
    /// Below the folder of the project, with `/`.
    pub program: String,
    /// Of the ELF file.
    pub digest: String,
    pub sources: Sources,
    /// What is in the flash of the chip. Empty if it cannot be compared.
    pub parts: Vec<Part>,
    pub flash: u64,
    pub ram: u64,
    pub regions: Vec<(String, u64)>,
}

/// The builds of one project, newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Journal {
    folder: PathBuf,
    pub builds: Vec<Build>,
}

impl Journal {
    fn file(folder: &Path) -> Option<PathBuf> {
        let name = &digest(folder.as_os_str().as_encoded_bytes())[..16];
        Some(
            settings::folder()?
                .join("builds")
                .join(name)
                .with_extension("json"),
        )
    }

    /// Losing the journal does no harm, so a damaged one counts as empty.
    pub fn load(folder: &Path) -> Self {
        let folder = &complete(folder);
        let text = Self::file(folder).and_then(|file| fs::read(file).ok());
        let journal = text.and_then(|text| serde_json::from_slice::<Self>(&text).ok());
        journal
            .filter(|journal| journal.folder == *folder)
            .unwrap_or_else(|| Self {
                folder: folder.to_owned(),
                builds: Vec::new(),
            })
    }

    pub fn save(&self) -> io::Result<()> {
        let Some(file) = Self::file(&self.folder) else {
            return Ok(());
        };
        fs::create_dir_all(file.parent().expect("has a parent"))?;
        storage::replace(&file, serde_json::to_vec(self)?)
    }

    /// The same program from the same sources is remembered once.
    pub fn add(&mut self, build: Build) {
        self.builds
            .retain(|old| old.digest != build.digest || old.sources != build.sources);
        self.builds.insert(0, build);
        self.builds.truncate(MOST_BUILDS);
    }

    pub fn of_program(&self, program: &Path) -> Option<&Build> {
        let digest = digest(&fs::read(program).ok()?);
        self.builds.iter().find(|build| build.digest == digest)
    }
}

/// Notes the sources while a build runs.
pub struct Recorder {
    folder: PathBuf,
    started: SystemTime,
    before: JoinHandle<Option<Sources>>,
}

fn sources(folder: &Path) -> Option<Sources> {
    let repository: Repository = crate::repository(folder).ok()??;
    let snapshot = repository.snapshot().ok()?;
    repository.sources(&snapshot).ok()
}

impl Recorder {
    /// Call it before the build, which does not wait for it.
    pub fn start(folder: &Path) -> Self {
        let place = folder.to_owned();
        Self {
            folder: folder.to_owned(),
            started: SystemTime::now(),
            before: thread::spawn(move || sources(&place)),
        }
    }

    /// Remembers a successful build. Projects without a repository are left
    /// out.
    pub fn finish(self, program: &Path) -> Result<(), String> {
        let Some(before) = self.before.join().ok().flatten() else {
            return Ok(());
        };
        let Some(mut after) = sources(&self.folder) else {
            return Ok(());
        };
        // Nobody knows which version of a file the compiler has seen.
        let is_same = (&before.commit, &before.changed) == (&after.commit, &after.changed);
        if !is_same || saved_since(&self.folder, &after, self.started) {
            after.complete = false;
        }
        let report = project::size::read(program)?;
        let build = build(&self.folder, program, after, &report)?;
        let mut journal = Journal::load(&self.folder);
        journal.add(build);
        journal.save().map_err(|error| error.to_string())
    }
}

/// Whether a changed file was saved after this moment. Git can need a second on
/// Windows, and the list from before the build then already has such a file.
fn saved_since(folder: &Path, sources: &Sources, begin: SystemTime) -> bool {
    let Ok(Some(repository)) = crate::repository(folder) else {
        return false;
    };
    // A file from the future, of a computer with another time, tells nothing.
    let during = begin..=SystemTime::now();
    sources.changed.keys().any(|name| {
        let file = fs::metadata(repository.root().join(name));
        let time = file.and_then(|file| file.modified());
        time.is_ok_and(|time| time > begin && during.contains(&time))
    })
}

fn build(
    folder: &Path,
    program: &Path,
    sources: Sources,
    report: &Report,
) -> Result<Build, String> {
    let bytes = fs::read(program).map_err(|error| error.to_string())?;
    // The tools of Espressif change the program on the way to the chip.
    let project = project::Project::load(folder).unwrap_or_default();
    let is_esp = project::esp_target(&project.target.chip).is_some();
    let image = if is_esp {
        Err("not the bytes in flash".into())
    } else {
        project::export::Image::read(&[program.to_owned()])
    };
    let parts = image.map_or(Vec::new(), |image| {
        let parts = image.parts().iter();
        let parts = parts.filter(|part| !RAM.contains(&part.address));
        parts
            .map(|part| Part::of(part.address, &part.data))
            .collect()
    });
    Ok(Build {
        time: now(),
        program: name(folder, program),
        digest: digest(&bytes),
        sources,
        parts,
        flash: report.flash,
        ram: report.ram,
        regions: report
            .regions
            .iter()
            .map(|region| (region.name.clone(), region.used))
            .collect(),
    })
}

/// The same path from everywhere, without links.
fn complete(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

pub(crate) fn name(folder: &Path, program: &Path) -> String {
    let (folder, program) = (&complete(folder), &complete(program));
    let program = program.strip_prefix(folder).unwrap_or(program);
    program.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(digest: &str, commit: &str) -> Build {
        Build {
            time: 0,
            program: "build/a.elf".into(),
            digest: digest.into(),
            sources: Sources {
                commit: Some(commit.into()),
                complete: true,
                ..Sources::default()
            },
            parts: Vec::new(),
            flash: 0,
            ram: 0,
            regions: Vec::new(),
        }
    }

    #[test]
    fn remembers_each_build_once_and_not_forever() {
        let mut journal = Journal::default();
        journal.add(build("one", "a"));
        journal.add(build("two", "a"));
        journal.add(build("one", "a"));
        let names: Vec<_> = journal.builds.iter().map(|b| b.digest.as_str()).collect();
        assert_eq!(names, ["one", "two"]);
        // The same program can come from another commit.
        journal.add(build("one", "b"));
        assert_eq!(journal.builds.len(), 3);
        for number in 0..300 {
            journal.add(build(&number.to_string(), "c"));
        }
        assert_eq!(journal.builds.len(), MOST_BUILDS);
        assert_eq!(journal.builds[0].digest, "299");
    }
}
