//! Files that hardly anybody wants to publish.

use std::{
    fmt,
    fs::{File, Metadata},
    io::Read as _,
    path::{Path, PathBuf},
};

use git::{Content, Repository, Side};
use serde::Serialize;

const LARGE: u64 = 20 * 1024 * 1024;
/// A key is at the beginning of its file.
const LOOKED_AT: u64 = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    /// Such as the one that signs the firmware.
    PrivateKey(PathBuf),
    /// Stays in the repository forever, also after deleting it.
    Large(PathBuf, u64),
}

impl fmt::Display for Risk {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::PrivateKey(path) => write!(f, "{} contains a private key", path.display()),
            Self::Large(path, length) => {
                write!(
                    f,
                    "{} has {}",
                    path.display(),
                    project::size::bytes(*length)
                )
            }
        }
    }
}

/// Looks at files that go into a commit: as they are on the disk, or as they
/// are staged.
pub fn risks(repository: &Repository, paths: &[PathBuf], staged: bool) -> Vec<Risk> {
    let risk = |path: &PathBuf| {
        let file = repository.root().join(path);
        let data = file.symlink_metadata().ok().filter(|data| data.is_file());
        let text = if staged {
            match repository.content(&Side::Index, path).ok()? {
                Content::Text(text) => text,
                _ => String::new(),
            }
        } else {
            beginning(&file, data.as_ref()?)?
        };
        if is_private_key(&text) {
            return Some(Risk::PrivateKey(path.clone()));
        }
        let length = data?.len();
        (length >= LARGE).then(|| Risk::Large(path.clone(), length))
    };
    paths.iter().filter_map(risk).collect()
}

fn beginning(file: &Path, data: &Metadata) -> Option<String> {
    let mut bytes = Vec::with_capacity(data.len().min(LOOKED_AT) as usize);
    let file = File::open(file).ok()?;
    file.take(LOOKED_AT).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn is_private_key(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim();
        line.starts_with("-----BEGIN ") && line.ends_with("PRIVATE KEY-----")
    })
}

#[cfg(test)]
mod tests {
    use super::is_private_key;

    #[test]
    fn finds_private_keys_only() {
        let pem = |name: &str| format!("text\n-----BEGIN {name}-----\r\nAAAA\n");
        for name in ["PRIVATE KEY", "EC PRIVATE KEY", "OPENSSH PRIVATE KEY"] {
            assert!(is_private_key(&pem(name)), "{name}");
        }
        assert!(!is_private_key(&pem("PUBLIC KEY")));
        assert!(!is_private_key(
            "match \"-----BEGIN PRIVATE KEY-----\" here"
        ));
    }
}
