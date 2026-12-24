//! The notes of a release, from `CHANGELOG.md`.

use std::{fs, path::Path};

/// Fails if the tag does not belong to the version that would be built.
pub fn run(root: &Path, tag: Option<&str>) -> Result<String, String> {
    let version = env!("CARGO_PKG_VERSION");
    let tag = tag.ok_or("usage: cargo xtask notes v1.2.3")?;
    if tag.strip_prefix('v') != Some(version) {
        return Err(format!(
            "The tag is {tag}, but Cargo.toml has the version {version}. Correct one of them."
        ));
    }
    let changes =
        fs::read_to_string(root.join("CHANGELOG.md")).map_err(|error| error.to_string())?;
    of(&changes, version)
        .ok_or_else(|| format!("Write what is new under \"## {version}\" in CHANGELOG.md first."))
}

fn of(changes: &str, version: &str) -> Option<String> {
    let changes = changes.replace("\r\n", "\n");
    let mut parts = changes.split("\n## ").skip(1);
    let notes = parts.find_map(|part| part.strip_prefix(version)?.strip_prefix('\n'))?;
    let notes = notes.trim();
    (!notes.is_empty()).then(|| notes.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_notes_of_the_version_are_taken() {
        let changes =
            "# Changes\r\n\r\n## 0.2.0\r\n\r\nNew\r\n\r\n## 0.1.0\r\n\r\nOld\r\n\r\n## 0.0.9\n";
        assert_eq!(of(changes, "0.2.0").as_deref(), Some("New"));
        assert_eq!(of(changes, "0.1.0").as_deref(), Some("Old"));
        assert_eq!(of(changes, "0.0.9"), None, "without a text");
        assert_eq!(of(changes, "0.1"), None);
    }

    #[test]
    fn this_version_has_notes_and_other_tags_are_refused() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let tag = concat!("v", env!("CARGO_PKG_VERSION"));
        assert!(run(root, Some(tag)).is_ok());
        assert!(run(root, Some("v99.0.0")).is_err());
        assert!(run(root, None).is_err());
    }
}
