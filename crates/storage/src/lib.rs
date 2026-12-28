//! File replacement shared by the editor and configuration writers, and what
//! to say when a file cannot be used.

mod problem;

pub use problem::explain;

use std::{
    fs,
    io::{self, Write as _},
    path::Path,
    thread,
    time::{Duration, Instant},
};

use tempfile::{NamedTempFile, PersistError};

/// Long enough for a virus scanner or another writer to let go of a file, short
/// enough for a window that waits for the answer.
const PATIENCE: Duration = Duration::from_millis(300);
const PAUSE: Duration = Duration::from_millis(10);

/// Publish a new, complete file only if no other writer has claimed its name.
pub fn create(path: &Path, text: &str) -> io::Result<()> {
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::other("Choose a writable folder."))?;
    let mut file = tempfile::Builder::new()
        .prefix(".blinkwright-")
        .tempfile_in(folder)?;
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
    target: std::path::PathBuf,
    temporary: NamedTempFile,
}

impl Replacement {
    pub fn begin(path: &Path) -> io::Result<Self> {
        let path = match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_symlink() => dunce::canonicalize(path)?,
            Ok(_) => path.to_owned(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => path.to_owned(),
            Err(e) => return Err(e),
        };
        let folder = path
            .parent()
            .ok_or_else(|| io::Error::other("choose a file inside a writable folder"))?;
        let temporary = tempfile::Builder::new()
            .prefix(".blinkwright-")
            .tempfile_in(folder)?;
        match fs::metadata(&path) {
            Ok(meta) if !meta.is_file() => {
                return Err(io::Error::other(
                    "Choose a regular file in a writable folder.",
                ));
            }
            Ok(meta) => temporary.as_file().set_permissions(meta.permissions())?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        Ok(Self {
            target: path,
            temporary,
        })
    }

    pub fn file(&mut self) -> &mut fs::File {
        self.temporary.as_file_mut()
    }

    pub fn commit(self) -> io::Result<()> {
        self.temporary.as_file().sync_all()?;
        publish(self.temporary, |file| file.persist(&self.target))
    }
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
}
