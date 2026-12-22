//! Changes single options in a file such as `prj.conf`.

use std::path::PathBuf;

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct Edit {
    pub name: String,
    /// For example `CONFIG_LOG=y`.
    pub line: String,
    /// Where it was set before. The last file counts.
    pub file: Option<PathBuf>,
    /// Of these and this one, only one can be chosen.
    pub rivals: Vec<String>,
}

/// `LOG` of `CONFIG_LOG=y` and of `# CONFIG_LOG is not set`.
fn name_of(line: &str) -> Option<&str> {
    let line = line.trim();
    if let Some(rest) = line.strip_prefix("# CONFIG_") {
        return rest.strip_suffix(" is not set");
    }
    let (name, _) = line.strip_prefix("CONFIG_")?.split_once('=')?;
    Some(name.trim_end())
}

/// Puts the line in the place of the old one, or at the end.
pub fn apply(text: &str, edit: &Edit) -> String {
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let is_old = |line: &str| {
        name_of(line).is_some_and(|name| name == edit.name || edit.rivals.iter().any(|r| r == name))
    };
    let last = text.lines().filter(|line| is_old(line)).count();
    let mut seen = 0;
    let mut new = String::new();
    for line in text.lines() {
        if is_old(line) {
            seen += 1;
            // Only the last one counted. The others would be misleading.
            if seen < last {
                continue;
            }
            new.push_str(&edit.line);
        } else {
            new.push_str(line);
        }
        new.push_str(end);
    }
    if last == 0 {
        new.push_str(&edit.line);
        new.push_str(end);
    }
    new
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(text: &str, line: &str, rivals: &[&str]) -> String {
        let edit = Edit {
            name: name_of(line).unwrap().into(),
            line: line.into(),
            file: None,
            rivals: rivals.iter().map(|&r| r.into()).collect(),
        };
        apply(text, &edit)
    }

    #[test]
    fn changes_only_the_line_of_the_option() {
        let text = "# Log\nCONFIG_LOG=y\n\nCONFIG_LOG_MODE=n";
        let new = set(text, "CONFIG_LOG=n", &[]);
        assert_eq!(new, "# Log\nCONFIG_LOG=n\n\nCONFIG_LOG_MODE=n\n");
        assert_eq!(set("", "CONFIG_A=1", &[]), "CONFIG_A=1\n");
        assert_eq!(
            set("CONFIG_A=1\r\n", "CONFIG_B=2", &[]),
            "CONFIG_A=1\r\nCONFIG_B=2\r\n"
        );
    }

    #[test]
    fn leaves_one_line_for_an_option_and_its_rivals() {
        let text = "CONFIG_A=y\n# CONFIG_A is not set\nCONFIG_C=y\n";
        assert_eq!(set(text, "CONFIG_A=y", &[]), "CONFIG_A=y\nCONFIG_C=y\n");
        assert_eq!(
            set("CONFIG_FAST=y\nCONFIG_C=y\n", "CONFIG_SMALL=y", &["FAST"]),
            "CONFIG_SMALL=y\nCONFIG_C=y\n"
        );
    }
}
