//! File replacement shared by the editor and configuration writers, and what
//! to say when a file cannot be used.

mod problem;

pub use problem::explain;

use std::{
    fs,
    io::{self, Write as _},
    path::Path,
};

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
    file.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}

/// Each writer owns a unique temporary file on the destination filesystem.
pub fn replace(path: &Path, content: impl AsRef<[u8]>) -> io::Result<()> {
    let path = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_symlink() => dunce::canonicalize(path)?,
        Ok(_) => path.to_owned(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => path.to_owned(),
        Err(e) => return Err(e),
    };
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::other("choose a file inside a writable folder"))?;
    let mut temporary = tempfile::Builder::new()
        .prefix(".blinkwright-")
        .tempfile_in(folder)?;
    match fs::metadata(&path) {
        Ok(meta) => temporary.as_file().set_permissions(meta.permissions())?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    temporary.write_all(content.as_ref())?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|e| e.error)?;
    Ok(())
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
