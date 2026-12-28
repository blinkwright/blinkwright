//! File replacement shared by the editor and configuration writers, and what
//! to say when a file cannot be used.

mod problem;

pub use problem::explain;

use std::{
    fs,
    io::{self, Seek as _, Write as _},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use tempfile::{NamedTempFile, PersistError};

/// Long enough for a virus scanner or another writer to let go of a file, short
/// enough for a window that waits for the answer.
const PATIENCE: Duration = Duration::from_millis(300);
const PAUSE: Duration = Duration::from_millis(10);
/// Links that name each other end here.
const MOST_LINKS: usize = 40;

/// A new file beside the one that it becomes. Others may read it as far as the
/// user lets them read each new file, not only the owner as in a folder for all.
pub fn temporary(folder: &Path) -> io::Result<NamedTempFile> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(".blinkwright-");
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
    builder.tempfile_in(folder)
}

/// Publish a new, complete file only if no other writer has claimed its name.
pub fn create(path: &Path, text: &str) -> io::Result<()> {
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::other("Choose a writable folder."))?;
    let mut file = temporary(folder)?;
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    publish(file, |file| file.persist_noclobber(path))
}

/// Each writer owns a unique temporary file on the destination filesystem.
pub fn replace(path: &Path, content: impl AsRef<[u8]>) -> io::Result<()> {
    let mut output = Replacement::begin(path)?;
    output.file().write_all(content.as_ref())?;
    output.commit()
}

/// A streamed replacement. Dropping this without committing removes the temporary file.
pub struct Replacement {
    target: PathBuf,
    temporary: NamedTempFile,
    /// The folder takes no new file, so the content goes into the old one.
    in_place: bool,
}

impl Replacement {
    pub fn begin(path: &Path) -> io::Result<Self> {
        let target = behind_links(path)?;
        let old = match fs::metadata(&target) {
            Ok(meta) if meta.is_file() => Some(meta),
            Ok(_) => {
                return Err(io::Error::other(
                    "Choose a regular file in a writable folder.",
                ));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        // Unix renames over a file that nobody may change. Windows refuses it.
        if cfg!(unix) && old.is_some() {
            fs::OpenOptions::new().write(true).open(&target)?;
        }
        let folder = target
            .parent()
            .ok_or_else(|| io::Error::other("choose a file inside a writable folder"))?;
        let (temporary, in_place) = match temporary(folder) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && old.is_some() => {
                (NamedTempFile::new()?, true)
            }
            other => (other?, false),
        };
        if let Some(old) = old.filter(|_| !in_place) {
            temporary.as_file().set_permissions(old.permissions())?;
        }
        Ok(Self {
            target,
            temporary,
            in_place,
        })
    }

    pub fn file(&mut self) -> &mut fs::File {
        self.temporary.as_file_mut()
    }

    pub fn commit(mut self) -> io::Result<()> {
        if self.in_place {
            return self.copy();
        }
        self.temporary.as_file().sync_all()?;
        publish(self.temporary, |file| file.persist(&self.target))
    }

    fn copy(&mut self) -> io::Result<()> {
        let mut target = fs::OpenOptions::new().write(true).open(&self.target)?;
        let input = self.temporary.as_file_mut();
        input.rewind()?;
        let length = io::copy(input, &mut target)?;
        target.set_len(length)?;
        target.sync_all()
    }
}

/// The file that a link names, also if it does not exist yet.
fn behind_links(path: &Path) -> io::Result<PathBuf> {
    let mut path = path.to_owned();
    for _ in 0..MOST_LINKS {
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_symlink() => {}
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => return Ok(path),
        }
        path = match dunce::canonicalize(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let target = fs::read_link(&path)?;
                path.parent().map_or(target.clone(), |up| up.join(&target))
            }
            whole => return whole,
        };
    }
    Err(io::Error::other(
        "This link leads back to itself. Choose the file that it should name.",
    ))
}

/// Windows refuses to rename a file while another program or thread uses it or
/// the one that it replaces, often only for a moment.
fn publish(
    mut file: NamedTempFile,
    rename: impl Fn(NamedTempFile) -> Result<fs::File, PersistError>,
) -> io::Result<()> {
    let start = Instant::now();
    loop {
        match rename(file) {
            Ok(_) => return Ok(()),
            Err(e) if may_be_busy(&e.error) && start.elapsed() < PATIENCE => file = e.file,
            Err(e) => return Err(e.error),
        }
        thread::sleep(PAUSE);
    }
}

/// "Access is denied" and "used by another process". The first can also stay
/// forever, as for a read-only file, and Windows does not tell which it is.
fn may_be_busy(error: &io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32))
}

/// Reserve a distinct recovery file for every editor. Keep the original name
/// visible, but give the copy a text extension so scripts cannot run by accident.
pub fn snapshot(folder: &Path, name: &str, text: &str) -> io::Result<std::path::PathBuf> {
    let file = Path::new(name)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let prefix: String = file.chars().take(48).collect();
    let mut temporary = tempfile::Builder::new()
        .prefix(&format!("{prefix}-"))
        .suffix(".txt")
        .tempfile_in(folder)?;
    temporary.write_all(text.as_bytes())?;
    temporary.as_file().sync_all()?;
    Ok(temporary.keep().map_err(|e| e.error)?.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_cannot_replace_a_directory() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("keep");
        fs::create_dir(&target).unwrap();
        assert!(Replacement::begin(&target).is_err());
        assert!(target.is_dir());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn concurrent_replacements_leave_complete_files() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.toml");
        let other = file.with_extension("tmp");
        fs::write(&other, "unrelated").unwrap();
        let texts = ["a".repeat(4096), "b".repeat(8192)];
        std::thread::scope(|scope| {
            let file = &file;
            for text in &texts {
                scope.spawn(move || replace(file, text).unwrap());
            }
        });
        assert!(texts.contains(&fs::read_to_string(file).unwrap()));
        assert_eq!(fs::read_to_string(other).unwrap(), "unrelated");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2);
    }

    /// Lets others read and write the file, but not replace, rename or delete it.
    #[cfg(windows)]
    fn block(path: &Path) -> fs::File {
        use std::os::windows::fs::OpenOptionsExt as _;
        const SHARE_READ_AND_WRITE: u32 = 1 | 2;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_AND_WRITE)
            .open(path)
            .unwrap()
    }

    #[cfg(windows)]
    fn release_soon(blocker: fs::File) -> thread::JoinHandle<()> {
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            drop(blocker);
        })
    }

    #[cfg(windows)]
    #[test]
    fn waits_for_a_file_that_is_used_for_a_moment() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.toml");
        fs::write(&file, "old").unwrap();
        let release = release_soon(block(&file));
        replace(&file, "new").unwrap();
        release.join().unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    /// A virus scanner opens the temporary file as soon as it is written.
    #[cfg(windows)]
    #[test]
    fn waits_for_a_new_file_that_is_scanned() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.toml");
        let mut temporary = tempfile::NamedTempFile::new_in(folder.path()).unwrap();
        temporary.write_all(b"new").unwrap();
        let release = release_soon(block(temporary.path()));
        publish(temporary, |t| t.persist_noclobber(&file)).unwrap();
        release.join().unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn gives_up_soon_and_keeps_the_old_file() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.toml");
        fs::write(&file, "old").unwrap();
        let blocker = block(&file);
        let start = Instant::now();
        let error = replace(&file, "new").unwrap_err();
        let waited = start.elapsed();
        drop(blocker);
        assert!(may_be_busy(&error), "{error:?}");
        let words = explain(&error);
        assert!(words.starts_with("Another program is using it"), "{words}");
        assert!(waited < Duration::from_secs(2), "{waited:?}");
        assert_eq!(fs::read_to_string(&file).unwrap(), "old");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn saving_through_a_link_preserves_it_and_the_target_mode() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};
        let folder = tempfile::tempdir().unwrap();
        let script = folder.path().join("script");
        let link = folder.path().join("link");
        fs::write(&script, "old").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o750)).unwrap();
        symlink(&script, &link).unwrap();
        replace(&link, "new").unwrap();
        assert!(link.is_symlink());
        assert_eq!(fs::read_to_string(&script).unwrap(), "new");
        assert_eq!(
            fs::metadata(script).unwrap().permissions().mode() & 0o777,
            0o750
        );
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt as _;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[cfg(unix)]
    #[test]
    fn others_may_read_new_files_as_far_as_the_user_allows() {
        let folder = tempfile::tempdir().unwrap();
        let usual = folder.path().join("usual");
        fs::write(&usual, "").unwrap();
        let [created, replaced] = ["created", "replaced"].map(|name| folder.path().join(name));
        create(&created, "new").unwrap();
        replace(&replaced, "new").unwrap();
        assert_eq!([mode(&created), mode(&replaced)], [mode(&usual); 2]);
        // Unsaved text belongs to its writer alone.
        let copy = snapshot(folder.path(), "main.c", "text").unwrap();
        assert_eq!(mode(&copy), 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_can_name_a_file_that_is_not_there_yet() {
        use std::os::unix::fs::symlink;
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("data")).unwrap();
        let link = folder.path().join("link");
        symlink("data/new", &link).unwrap();
        replace(&link, "text").unwrap();
        assert!(link.is_symlink());
        assert_eq!(
            fs::read_to_string(folder.path().join("data/new")).unwrap(),
            "text"
        );
        let [one, two] = ["one", "two"].map(|name| folder.path().join(name));
        symlink(&two, &one).unwrap();
        symlink(&one, &two).unwrap();
        assert!(replace(&one, "text").is_err());
        assert!(one.is_symlink() && two.is_symlink());
    }

    /// The administrator may do all this, so there is nothing to see.
    #[cfg(unix)]
    fn may_do_all(folder: &Path) -> bool {
        use std::os::unix::fs::PermissionsExt as _;
        let file = folder.join("probe");
        fs::write(&file, "").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o400)).unwrap();
        let may = fs::OpenOptions::new().write(true).open(&file).is_ok();
        fs::remove_file(file).unwrap();
        may
    }

    #[cfg(unix)]
    #[test]
    fn a_file_without_the_right_to_write_stays() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = tempfile::tempdir().unwrap();
        if may_do_all(folder.path()) {
            return;
        }
        let file = folder.path().join("kept");
        fs::write(&file, "old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).unwrap();
        let error = replace(&file, "new").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read_to_string(&file).unwrap(), "old");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_takes_no_new_file_keeps_its_files_open_to_changes() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = tempfile::tempdir().unwrap();
        if may_do_all(folder.path()) {
            return;
        }
        let file = folder.path().join("shared");
        fs::write(&file, "a longer old text").unwrap();
        let allow = |mode| {
            fs::set_permissions(folder.path(), fs::Permissions::from_mode(mode)).unwrap();
        };
        allow(0o555);
        let changed = replace(&file, "new");
        let refused = replace(&folder.path().join("other"), "new");
        allow(0o755);
        changed.unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }
}
