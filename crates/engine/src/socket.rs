//! The address where the clients of a project meet its engine.

use std::{
    io,
    path::{Path, PathBuf},
};

use interprocess::local_socket::{
    GenericFilePath, GenericNamespaced, Listener, ListenerOptions, Name, Stream, prelude::*,
};

/// A short name for a folder. The same folder always has the same name, also
/// when it is reached through a link.
pub fn socket_name(folder: &Path) -> String {
    let folder = dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
    // FNV-1a. Unlike the hashes of the standard library, it never changes.
    let hash = folder
        .to_string_lossy()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3)
        });
    format!("{hash:016x}")
}

/// Systems allow only about 100 letters.
#[cfg(unix)]
const LONGEST: usize = 100;

/// On Unix, a file that only the user can reach. On Windows, a named pipe,
/// which belongs to the user as well.
fn file(folder: &Path) -> io::Result<PathBuf> {
    let settings = settings::folder().ok_or_else(|| io::Error::other("no settings folder"))?;
    let file = format!("{}.sock", socket_name(folder));
    let path = settings.join("engines").join(&file);
    #[cfg(unix)]
    if path.as_os_str().len() > LONGEST
        && let Some(base) = private_folder()
    {
        let name = format!("blinkwright-{}", socket_name(&settings));
        return Ok(base.join(name).join(file));
    }
    Ok(path)
}

/// A short folder that only the user can reach.
#[cfg(unix)]
fn private_folder() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        // Each user has an own one.
        Some(std::env::temp_dir())
    } else {
        std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
    }
}

/// What all named pipes of engines begin with, and where Windows lists them.
#[cfg(windows)]
const PIPE: &str = "blinkwright-";
#[cfg(windows)]
const PIPES: &str = r"\\.\pipe\";

fn name(folder: &Path) -> io::Result<Name<'static>> {
    if cfg!(windows) {
        format!("blinkwright-{}", socket_name(folder)).to_ns_name::<GenericNamespaced>()
    } else {
        file(folder)?.to_fs_name::<GenericFilePath>()
    }
}

pub fn connect(folder: &Path) -> io::Result<Stream> {
    Stream::connect(name(folder)?)
}

/// The addresses of all engines of this user. Some may have ended without
/// taking theirs away.
#[cfg(unix)]
pub fn addresses() -> Vec<PathBuf> {
    // All names have the same length, so all lie in the same folder.
    let folder = file(Path::new("/")).ok();
    let entries = folder.and_then(|file| std::fs::read_dir(file.parent()?).ok());
    let paths = entries.into_iter().flatten().flatten();
    let paths = paths.map(|entry| entry.path());
    paths
        .filter(|path| path.extension().is_some_and(|end| end == "sock"))
        .collect()
}

/// The same on Windows. Those of other users refuse the connection.
#[cfg(windows)]
pub fn addresses() -> Vec<PathBuf> {
    let entries = std::fs::read_dir(PIPES).into_iter().flatten().flatten();
    let names = entries.filter_map(|entry| entry.file_name().into_string().ok());
    names
        .filter(|name| {
            let hash = name.strip_prefix(PIPE);
            hash.is_some_and(|hash| {
                hash.len() == 16 && hash.bytes().all(|digit| digit.is_ascii_hexdigit())
            })
        })
        .map(|name| Path::new(PIPES).join(name))
        .collect()
}

/// The address of one project.
pub fn address(folder: &Path) -> Option<PathBuf> {
    #[cfg(unix)]
    return file(folder).ok();
    #[cfg(windows)]
    Some(Path::new(PIPES).join(format!("{PIPE}{}", socket_name(folder))))
}

pub fn connect_address(address: &Path) -> io::Result<Stream> {
    Stream::connect(address.to_fs_name::<GenericFilePath>()?)
}

/// Takes the address of an engine away that has just ended. It still holds the
/// address until its process ends, so no other engine can have it.
pub(crate) fn forget(folder: &Path) {
    #[cfg(unix)]
    if let Ok(file) = file(folder) {
        std::fs::remove_file(file).ok();
    }
    #[cfg(windows)]
    let _ = folder;
}

/// An address that just appears refuses connections for a moment too.
#[cfg(unix)]
const SURELY_OLD: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// Removes the addresses of engines that crashed. Windows does so by itself.
#[cfg(unix)]
pub(crate) fn sweep() {
    remove_dead(&addresses(), SURELY_OLD);
}

#[cfg(unix)]
fn remove_dead(addresses: &[PathBuf], age: std::time::Duration) {
    for address in addresses {
        let made = std::fs::symlink_metadata(address).and_then(|data| data.modified());
        let is_old = made.is_ok_and(|made| made.elapsed().is_ok_and(|passed| passed >= age));
        let is_dead = || {
            let refused = connect_address(address).err();
            refused.is_some_and(|error| error.kind() == io::ErrorKind::ConnectionRefused)
        };
        if is_old && is_dead() {
            std::fs::remove_file(address).ok();
        }
    }
}

/// Fails with `AddrInUse` if the project already has an engine.
pub(crate) fn listen(folder: &Path) -> io::Result<Listener> {
    if connect(folder).is_ok() {
        return Err(io::ErrorKind::AddrInUse.into());
    }
    #[cfg(unix)]
    {
        use std::{fs, os::unix::fs::DirBuilderExt as _};
        let file = file(folder)?;
        if let Some(parent) = file.parent() {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)?;
        }
        // Nobody answered, so an engine that crashed has left it behind.
        fs::remove_file(&file).ok();
    }
    ListenerOptions::new().name(name(folder)?).create_sync()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_finds_a_running_engine() {
        let folder = std::env::temp_dir().join(format!("blinkwright-found-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let address = address(&folder).unwrap();
        assert!(!addresses().contains(&address));
        let listener = listen(&folder).unwrap();
        assert!(addresses().contains(&address));
        assert!(connect_address(&address).is_ok());
        drop(listener);
        assert!(connect_address(&address).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn only_the_address_of_a_dead_engine_is_removed() {
        use std::{os::unix::net::UnixListener, time::Duration};
        let folder = std::env::temp_dir().join(format!("blinkwright-dead-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let [alive, dead] = ["a.sock", "b.sock"].map(|name| folder.join(name));
        let _listener = UnixListener::bind(&alive).unwrap();
        // The standard library leaves the file behind, as a crash does.
        drop(UnixListener::bind(&dead).unwrap());
        let both = [alive.clone(), dead.clone()];
        remove_dead(&both, Duration::from_secs(60));
        assert!(alive.exists() && dead.exists());
        remove_dead(&both, Duration::ZERO);
        assert!(alive.exists() && !dead.exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
