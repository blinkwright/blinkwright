//! Frees the space of old development builds.
//!
//! Cargo never deletes a build that another one has replaced, so
//! `target/debug` grows by several gigabytes a day. The release build and the
//! checks for other systems stay.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub fn run(root: &Path) -> Result<String, String> {
    let folder = root.join("target/debug");
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok("there is no development build".into());
        }
        Err(error) => return Err(format!("{}: {error}", folder.display())),
    };
    let mut freed = 0;
    let mut kept = Vec::new();
    for path in entries.flatten().map(|entry| entry.path()) {
        let bytes = size(&path);
        // Windows does not delete this program while it runs.
        match remove(&path) {
            Ok(()) => freed += bytes,
            Err(_) => kept.push(path),
        }
    }
    let freed = freed as f64 / 1e9;
    Ok(match kept.as_slice() {
        [] => format!("freed {freed:.1} GB; the next development build starts from zero"),
        kept => format!("freed {freed:.1} GB; still in use: {}", names(kept)),
    })
}

fn remove(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// Files with several names are counted once for each of them.
fn size(path: &Path) -> u64 {
    let Ok(data) = fs::symlink_metadata(path) else {
        return 0;
    };
    if !data.is_dir() {
        return data.len();
    }
    let entries = fs::read_dir(path).into_iter().flatten().flatten();
    entries.map(|entry| size(&entry.path())).sum()
}

fn names(paths: &[PathBuf]) -> String {
    let names = paths.iter().filter_map(|path| path.file_name());
    let names: Vec<_> = names.map(|name| name.to_string_lossy()).collect();
    names.join(", ")
}

#[test]
fn only_development_builds_are_deleted() {
    let root = std::env::temp_dir().join(format!("blinkwright-clean-{}", std::process::id()));
    for file in ["target/debug/build/a", "target/debug/b", "target/release/c"] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "x").unwrap();
    }
    assert!(run(&root).unwrap().starts_with("freed"));
    assert_eq!(fs::read_dir(root.join("target/debug")).unwrap().count(), 0);
    assert!(root.join("target/release/c").exists());
    fs::remove_dir_all(&root).unwrap();
}
