//! The command `blinkwright` in every terminal. The packages for Windows and
//! Linux take care of it. On a Mac it lies inside of the app, where no
//! terminal and no assistant looks.

use std::{
    env, io,
    path::{Path, PathBuf},
    process::Command,
};

/// All terminals of macOS look here, see `/etc/paths`.
const FOLDER: &str = "/usr/local/bin";
const NAME: &str = "blinkwright";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// It leads to this Blinkwright.
    Here(PathBuf),
    /// Another program or another copy of Blinkwright has this name.
    Other(PathBuf),
    Missing,
}

/// The command line that belongs to the program that runs now.
pub fn program() -> Option<PathBuf> {
    let own = env::current_exe().and_then(dunce::canonicalize).ok()?;
    beside(&own)
}

/// In an app of macOS, the window and the command have the same name.
fn beside(own: &Path) -> Option<PathBuf> {
    let name = format!("{NAME}{}", env::consts::EXE_SUFFIX);
    let folder = own.parent()?;
    let helper = folder.parent()?.join("Helpers").join(&name);
    let all = [helper, folder.join(name)];
    all.into_iter().find(|program| program.is_file())
}

pub fn state() -> State {
    let own = program();
    if cfg!(target_os = "macos") {
        return at(&Path::new(FOLDER).join(NAME), own.as_deref());
    }
    let name = format!("{NAME}{}", env::consts::EXE_SUFFIX);
    let folders = env::var_os("PATH").unwrap_or_default();
    let found = env::split_paths(&folders).map(|folder| folder.join(&name));
    let found = found.map(|file| at(&file, own.as_deref()));
    let mut found = found.filter(|state| *state != State::Missing);
    found.next().unwrap_or(State::Missing)
}

fn at(file: &Path, own: Option<&Path>) -> State {
    if file.symlink_metadata().is_err() {
        return State::Missing;
    }
    match (dunce::canonicalize(file), own.map(dunce::canonicalize)) {
        (Ok(there), Some(Ok(own))) if there == own => State::Here(file.into()),
        // The app that it led to is gone.
        (Err(_), _) => State::Missing,
        _ => State::Other(file.into()),
    }
}

/// Makes a link to this Blinkwright, so that an update changes both. macOS asks
/// for a password if the folder belongs to the system.
pub fn add() -> Result<PathBuf, String> {
    if !cfg!(target_os = "macos") {
        return Err(match cfg!(windows) {
            true => "run the installer of Blinkwright again and choose to add the command to PATH",
            false => "install the package of Blinkwright, which brings the command",
        }
        .into());
    }
    let own = program().ok_or("the command line is missing beside this program")?;
    stays(&own)?;
    let link = Path::new(FOLDER).join(NAME);
    link_to(&own, &link, as_administrator)?;
    Ok(link)
}

/// An image that is opened only for now, or the copy that macOS runs from it.
fn stays(own: &Path) -> Result<(), String> {
    let passing =
        own.starts_with("/Volumes") || own.to_string_lossy().contains("/AppTranslocation/");
    match passing {
        true => Err("move Blinkwright to the folder Applications first, and open it there".into()),
        false => Ok(()),
    }
}

fn link_to(
    own: &Path,
    link: &Path,
    ask: impl FnOnce(&Path, &Path) -> Result<(), String>,
) -> Result<(), String> {
    match link.symlink_metadata() {
        Ok(data) if !data.is_symlink() => {
            return Err(format!(
                "{} is a program and no link. Move it away first",
                link.display()
            ));
        }
        _ if at(link, Some(own)) == State::Here(link.into()) => return Ok(()),
        _ => {}
    }
    match replace_link(own, link) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => ask(own, link),
        result => result.map_err(|error| format!("{}: {error}", link.display())),
    }
}

#[cfg(unix)]
fn replace_link(own: &Path, link: &Path) -> io::Result<()> {
    use std::fs;
    link.parent().map(fs::create_dir_all).transpose()?;
    // In one step, so that the command is never missing.
    let new = link.with_extension(format!("new-{}", std::process::id()));
    std::os::unix::fs::symlink(own, &new)?;
    fs::rename(&new, link).inspect_err(|_| drop(fs::remove_file(&new)))
}

#[cfg(not(unix))]
fn replace_link(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// The paths are arguments and no part of the script, whatever is in them.
fn as_administrator(own: &Path, link: &Path) -> Result<(), String> {
    const SCRIPT: &str = "on run {own, folder, link}
do shell script \"/bin/mkdir -p \" & quoted form of folder & \
\" && /bin/ln -sfn \" & quoted form of own & \" \" & quoted form of link \
with prompt \"Blinkwright wants to add the command blinkwright to your terminals.\" \
with administrator privileges
end run";
    let folder = link.parent().unwrap_or(Path::new("/"));
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", SCRIPT])
        .args([own, folder, link])
        .output()
        .map_err(|error| format!("cannot ask for the password: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&output.stderr);
    // The number of macOS for a dialog that was closed.
    Err(match why.contains("-128") {
        true => "nothing was changed, because no password was given".into(),
        false => format!("the command was not added: {}", why.trim()),
    })
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;

    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("blinkwright-path-{name}-{}", std::process::id());
            let folder = env::temp_dir().join(name);
            fs::remove_dir_all(&folder).ok();
            fs::create_dir_all(&folder).unwrap();
            Self(dunce::canonicalize(folder).unwrap())
        }

        fn file(&self, name: &str) -> PathBuf {
            let file = self.0.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, "").unwrap();
            file
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    fn nobody(_: &Path, _: &Path) -> Result<(), String> {
        panic!("no password is needed here")
    }

    #[test]
    fn finds_the_command_in_an_app_and_beside_the_window() {
        let folder = Folder::new("beside");
        let window = folder.file("A.app/Contents/MacOS/Blinkwright");
        let helper = folder.file("A.app/Contents/Helpers/blinkwright");
        assert_eq!(beside(&window), Some(helper.clone()));
        assert_eq!(beside(&helper), Some(helper));
        let window = folder.file("target/release/blinkwright-gui");
        assert_eq!(beside(&window), None);
        let program = folder.file("target/release/blinkwright");
        assert_eq!(beside(&window), Some(program));
    }

    #[test]
    fn a_link_leads_to_this_copy_and_never_replaces_a_program() {
        let folder = Folder::new("link");
        let (old, own) = (folder.file("old/blinkwright"), folder.file("blinkwright"));
        let link = folder.0.join("bin/blinkwright");
        assert_eq!(at(&link, Some(&own)), State::Missing);
        link_to(&old, &link, nobody).unwrap();
        assert_eq!(at(&link, Some(&own)), State::Other(link.clone()));
        link_to(&own, &link, nobody).unwrap();
        assert_eq!(at(&link, Some(&own)), State::Here(link.clone()));
        fs::remove_file(&own).unwrap();
        assert_eq!(at(&link, Some(&own)), State::Missing);

        let program = folder.file("bin/other");
        let why = link_to(&old, &program, nobody).unwrap_err();
        assert!(why.contains("no link"), "{why}");
        assert!(!program.is_symlink());
    }

    #[test]
    fn asks_only_if_the_folder_belongs_to_the_system() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = Folder::new("rights");
        let own = folder.file("blinkwright");
        let bin = folder.0.join("bin");
        fs::create_dir(&bin).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o555)).unwrap();
        // An administrator may write everywhere.
        let is_free = fs::write(bin.join("x"), "").is_ok();
        let asked = std::cell::Cell::new(false);
        let ask = |_: &Path, _: &Path| {
            asked.set(true);
            Ok(())
        };
        link_to(&own, &bin.join("blinkwright"), ask).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(asked.get(), !is_free);
    }

    #[test]
    fn an_app_that_was_not_moved_is_refused() {
        assert!(stays(Path::new("/Volumes/Blinkwright/Blinkwright.app/x")).is_err());
        assert!(stays(Path::new("/private/var/folders/a/AppTranslocation/b/x")).is_err());
        assert!(stays(Path::new("/Applications/Blinkwright.app/x")).is_ok());
    }
}
