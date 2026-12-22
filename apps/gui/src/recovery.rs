//! Copies of unsaved text, which come back after a crash.
//!
//! Beside each copy is a note with the file that it belongs to. The program
//! holds a lock on the note, so another window can tell whether the owner of a
//! copy still runs.

use std::{
    fs::{self, File},
    io::{self, Read as _},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::desk::fingerprint;

#[derive(Serialize, Deserialize)]
struct Note {
    file: PathBuf,
    /// Of the text on the disk, to notice changes by others.
    saved: u64,
}

pub struct Copy {
    pub path: PathBuf,
    /// Without it, the copy can still be read by hand.
    note: Option<(PathBuf, File)>,
}

/// A copy whose owner does not run any more.
pub struct Lost {
    pub file: PathBuf,
    pub text: String,
    saved: u64,
    pub copy: Copy,
}

impl Lost {
    /// Whether nobody has changed the file since the copy was made.
    pub fn fits(&self, text: &str) -> bool {
        self.saved == fingerprint(text)
    }
}

impl Copy {
    pub fn new(folder: &Path, file: &Path, saved: &str, text: &str) -> io::Result<Self> {
        fs::create_dir_all(folder)?;
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let path = storage::snapshot(folder, &name, text)?;
        let note = Note {
            file: file.to_owned(),
            saved: fingerprint(saved),
        };
        let note = Self::note(&path, &note).ok();
        Ok(Self { path, note })
    }

    fn note(path: &Path, note: &Note) -> io::Result<(PathBuf, File)> {
        let path = path.with_extension("json");
        storage::create(&path, &serde_json::to_string(note)?)?;
        let file = File::open(&path)?;
        if let Err(error) = file.try_lock() {
            // Others would take it for a lost one.
            fs::remove_file(&path)?;
            return Err(error.into());
        }
        Ok((path, file))
    }

    pub fn write(&self, text: &str) -> io::Result<()> {
        storage::replace(&self.path, text)
    }

    /// The text was saved, or is not wanted.
    pub fn discard(self) {
        fs::remove_file(&self.path).ok();
        if let Some((path, file)) = self.note {
            // Windows removes no open file.
            drop(file);
            fs::remove_file(path).ok();
        }
    }
}

/// The copies that a crash left. They now belong to the caller.
pub fn lost(folder: &Path) -> Vec<Lost> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let notes = entries.map(|entry| entry.path());
    let mut notes: Vec<_> = notes
        .filter(|path| path.extension().is_some_and(|kind| kind == "json"))
        .collect();
    notes.sort();
    notes.into_iter().filter_map(take).collect()
}

fn take(path: PathBuf) -> Option<Lost> {
    let mut file = File::open(&path).ok()?;
    file.try_lock().ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    let note: Note = serde_json::from_str(&text).ok()?;
    let copy = path.with_extension("txt");
    Some(Lost {
        file: note.file,
        text: fs::read_to_string(&copy).ok()?,
        saved: note.saved,
        copy: Copy {
            path: copy,
            note: Some((path, file)),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::{Copy, lost};
    use std::{fs, path::Path};

    #[test]
    fn only_copies_without_an_owner_are_lost() {
        let name = format!("blinkwright-recovery-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let file = Path::new("/project/main.c");
        let copy = Copy::new(&folder, file, "old", "new").unwrap();
        assert!(lost(&folder).is_empty());
        copy.write("newer").unwrap();
        // As if the program had ended.
        drop(copy);
        // A program that another test starts in this moment has the lock too,
        // until it really runs.
        let mut tries = (0..100).map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            lost(&folder)
        });
        let mut found = tries.find(|found| !found.is_empty()).unwrap();
        assert_eq!(found.len(), 1);
        assert!(lost(&folder).is_empty(), "it has an owner again");
        let found = found.remove(0);
        assert_eq!((found.file.as_path(), &*found.text), (file, "newer"));
        assert!(found.fits("old") && !found.fits("other"));
        found.copy.discard();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        fs::remove_dir_all(folder).unwrap();
    }
}
