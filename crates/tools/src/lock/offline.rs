//! Local snapshots of already installed packages. A checkout cannot provide
//! an archive, destination, or command. Never overwrite an installed tool.
use super::{Entry, Lock, digest, invalid};
use crate::{Tool, download, install, tools_folder};
use sha2::{Digest, Sha256};
use std::{fs, io, path::Path};

pub(super) fn valid_id(tool: Tool, id: &str) -> bool {
    if tool == Tool::Zephyr {
        return crate::check_sdk(id).is_ok();
    }
    let Some((prefix, version)) = id.rsplit_once('-') else {
        return false;
    };
    download(tool)
        .and_then(|d| d.id().rsplit_once('-'))
        .is_some_and(|(own, _)| own == prefix)
        && version
            .split('.')
            .all(|number| !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit()))
}

pub(crate) fn managed(tool: Tool, file: &Path) -> Option<String> {
    let root = tools_folder()?;
    let id = file
        .strip_prefix(root)
        .ok()?
        .components()
        .next()?
        .as_os_str()
        .to_str()?;
    valid_id(tool, id).then(|| id.to_owned())
}

fn key(entry: &Entry) -> io::Result<String> {
    let bytes = serde_json::to_vec(entry).map_err(invalid)?;
    Ok(super::hex(&Sha256::digest(bytes)))
}

fn copy_tree(source: &Path, target: Option<&Path>, hash: &mut Sha256) -> io::Result<()> {
    if let Some(target) = target {
        fs::create_dir(target)?;
    }
    let mut entries = fs::read_dir(source)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|item| item.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name();
        let out = target.map(|dir| dir.join(&name));
        let kind = entry.file_type()?;
        let bytes = name.as_encoded_bytes();
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
        if kind.is_dir() {
            hash.update(b"d");
            copy_tree(&path, out.as_deref(), hash)?;
        } else if kind.is_file() {
            hash.update(b"f");
            if let Some(out) = &out {
                fs::copy(&path, out)?;
            }
            hash.update(digest(out.as_ref().unwrap_or(&path))?);
        } else if kind.is_symlink() {
            let link = fs::read_link(&path)?;
            hash.update(b"l");
            hash.update(Sha256::digest(link.as_os_str().as_encoded_bytes()));
            let Some(out) = out else { continue };
            #[cfg(unix)]
            std::os::unix::fs::symlink(link, out)?;
            #[cfg(windows)]
            if path.is_dir() {
                std::os::windows::fs::symlink_dir(link, out)?;
            } else {
                std::os::windows::fs::symlink_file(link, out)?;
            }
        } else {
            return Err(io::Error::other(format!(
                "Cannot save {}. Close programs using the SDK and try again.",
                path.display()
            )));
        }
    }
    hash.update(0u64.to_le_bytes());
    Ok(())
}

fn tree_hash(source: &Path, target: Option<&Path>) -> io::Result<String> {
    if !source.symlink_metadata()?.is_dir() {
        return Err(invalid("expected a package folder"));
    }
    let mut hash = Sha256::new();
    copy_tree(source, target, &mut hash)?;
    Ok(super::hex(&hash.finalize()))
}

/// An empty folder for a copy that is not complete. Only the owner of the lock
/// of this package uses it, so what is there was left when Blinkwright ended.
fn part(folder: &Path, id: &str) -> io::Result<std::path::PathBuf> {
    let part = folder.join(format!(".{id}.part"));
    if part.try_exists()? {
        fs::remove_dir_all(&part)?;
    }
    fs::create_dir(&part)?;
    Ok(part)
}

fn transfer(root: &Path, entry: &Entry, restore: bool) -> io::Result<()> {
    let Some(id) = &entry.package else {
        return Ok(());
    };
    let _guard = install::reserve(root, id)?;
    let active = root.join(id);
    let cache = root.join(".offline");
    let stored = cache.join(key(entry)?);
    if restore {
        if active.try_exists()? {
            return Ok(());
        }
        if !stored.is_dir() {
            return Err(io::Error::other(format!(
                "No offline copy of {id}. Install the matching version first."
            )));
        }
        let expected = fs::read_to_string(stored.join("sha256"))?;
        let part = part(root, id)?;
        let staged = part.join("package");
        let result = tree_hash(&stored.join("package"), Some(&staged)).and_then(|found| {
            if found != expected {
                return Err(io::Error::other(format!(
                    "The saved copy of {id} changed. Restore it from a trusted backup."
                )));
            }
            fs::rename(staged, active)
        });
        fs::remove_dir_all(part).ok();
        result
    } else {
        fs::create_dir_all(&cache)?;
        if stored.try_exists()? {
            if tree_hash(&stored.join("package"), None)?
                != fs::read_to_string(stored.join("sha256"))?
            {
                return Err(io::Error::other(format!(
                    "The copy of {id} changed. Move {} aside and save it again.",
                    stored.display()
                )));
            }
            return Ok(());
        }
        let part = part(&cache, id)?;
        let result = tree_hash(&active, Some(&part.join("package")))
            .and_then(|hash| fs::write(part.join("sha256"), hash))
            .and_then(|()| fs::rename(&part, stored));
        if result.is_err() {
            fs::remove_dir_all(part).ok();
        }
        result
    }
}

impl Lock {
    /// Only packages managed by Blinkwright can be put back automatically.
    pub fn offline(
        &self,
        folder: &Path,
        compiler: Option<&Path>,
        restore: bool,
    ) -> io::Result<Vec<String>> {
        self.validate()?;
        let root = tools_folder().ok_or_else(|| invalid("no tools folder"))?;
        let ids = self
            .tools
            .iter()
            .filter_map(|entry| entry.package.clone())
            .collect::<Vec<_>>();
        if ids.is_empty() {
            return Err(io::Error::other(
                "These tools are installed outside Blinkwright. Keep the original installers.",
            ));
        }
        if !restore {
            self.resolve(folder, compiler)?;
        }
        for entry in &self.tools {
            transfer(&root, entry, restore)?;
        }
        if restore {
            // What is there already was not replaced.
            self.resolve(folder, compiler).map_err(|why| {
                io::Error::other(format!(
                    "{why} To restore a changed package, move its folder in {} aside first.",
                    root.display()
                ))
            })?;
        }
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_local_sdk_copy_includes_the_python_environment() {
        let root = tempfile::tempdir().unwrap();
        let id = "zephyr-4.5.1";
        let sdk = root.path().join(id);
        let relative = ".venv/lib/west-1.5.0.dist-info/METADATA";
        let metadata = sdk.join(relative);
        fs::create_dir_all(metadata.parent().unwrap()).unwrap();
        let package = "Name: west\nVersion: 1.5.0\n";
        fs::write(&metadata, package).unwrap();
        let entry = Entry {
            tool: Tool::Zephyr,
            version: id.into(),
            sha256: digest(&metadata).unwrap(),
            package: Some(id.into()),
            python: vec!["west==1.5.0".into()],
        };
        // What an earlier copy left when it was ended by force.
        let cache = root.path().join(".offline");
        for folder in [&cache, root.path()] {
            fs::create_dir_all(folder.join(".zephyr-4.5.1.part/package/half")).unwrap();
        }
        transfer(root.path(), &entry, false).unwrap();
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 1);
        fs::remove_dir_all(&sdk).unwrap();
        transfer(root.path(), &entry, true).unwrap();
        assert_eq!(fs::read_to_string(metadata).unwrap(), package);
        assert!(!root.path().join(".zephyr-4.5.1.part").exists());
        assert!(!sdk.join("half").exists());
        fs::remove_dir_all(&sdk).unwrap();
        let saved = root
            .path()
            .join(".offline")
            .join(key(&entry).unwrap())
            .join("package");
        fs::write(saved.join(relative), "changed").unwrap();
        assert!(transfer(root.path(), &entry, true).is_err());
        assert!(!sdk.exists());
    }

    #[test]
    fn restores_only_missing_verified_packages_without_a_download() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path();
        let id = "ninja-1.13.2";
        let active = folder.join(id);
        let file = active.join("bin/ninja");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "original").unwrap();
        let entry = Entry {
            tool: Tool::Ninja,
            version: "1.13.2".into(),
            sha256: digest(&file).unwrap(),
            package: Some(id.into()),
            python: vec![],
        };
        assert!(transfer(folder, &entry, false).is_ok());
        fs::write(&file, "keep this").unwrap();
        transfer(folder, &entry, true).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "keep this");
        fs::remove_dir_all(&active).unwrap();
        let guard = install::reserve(folder, id).unwrap();
        assert!(transfer(folder, &entry, true).is_err());
        drop(guard);
        transfer(folder, &entry, true).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "original");
        fs::remove_dir_all(&active).unwrap();
        let saved = folder
            .join(".offline")
            .join(key(&entry).unwrap())
            .join("package/bin/ninja");
        fs::write(saved, "changed").unwrap();
        assert!(transfer(folder, &entry, true).is_err());
        assert!(transfer(folder, &entry, false).is_err());
        assert!(!active.exists());
    }
}
