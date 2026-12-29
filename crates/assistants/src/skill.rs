//! The skill in the folders where assistants look for it.
//!
//! Most programs read `~/.agents/skills`, and Claude Code only its own folder.
//! A copy that Blinkwright has written is renewed by itself. One that somebody
//! has changed, or that came from elsewhere, is left alone.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

pub const TEXT: &str = include_str!("../../../skills/blinkwright/SKILL.md");
const NAME: &str = "blinkwright";
/// The checksums of all that Blinkwright has written, in the settings folder.
const RECORD: &str = "skill.toml";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Missing,
    Current,
    /// Written by another version of Blinkwright.
    Old,
    /// Somebody has changed it, or another program has written it.
    Changed,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Place {
    pub file: PathBuf,
    /// Who looks there.
    pub readers: &'static str,
    pub state: State,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Record {
    written: Vec<String>,
}

/// The folders of one user. Tests have their own.
#[derive(Clone, Debug)]
pub struct Skill {
    home: PathBuf,
    record: PathBuf,
}

impl Skill {
    /// `None` without a home folder.
    pub fn of_the_user() -> Option<Self> {
        Some(Self {
            home: std::env::home_dir().filter(|home| home.is_dir())?,
            record: settings::folder()?.join(RECORD),
        })
    }

    pub fn places(&self) -> Vec<Place> {
        let written = self.written();
        let all = [
            (
                ".agents",
                "Codex, Cursor, GitHub Copilot, OpenCode and others",
                true,
            ),
            // Nobody needs an empty folder of a program that is not there.
            (".claude", "Claude Code", self.home.join(".claude").is_dir()),
        ];
        let mut places: Vec<Place> = Vec::new();
        for (folder, readers, _) in all.into_iter().filter(|(.., wanted)| *wanted) {
            let folder = self.home.join(folder).join("skills").join(NAME);
            // Other installers make one a link to the other.
            let same = |place: &Place| {
                let known = place.file.parent().map(dunce::canonicalize);
                matches!((known, dunce::canonicalize(&folder)), (Some(Ok(a)), Ok(b)) if a == b)
            };
            if places.iter().any(same) {
                continue;
            }
            let file = folder.join("SKILL.md");
            places.push(Place {
                state: state(&file, &written),
                file,
                readers,
            });
        }
        places
    }

    /// Writes it where it is missing or old. What somebody has changed is
    /// replaced only on request, and stays as it is otherwise.
    pub fn install(&self, replace: bool) -> io::Result<Vec<Place>> {
        for place in self.places() {
            match place.state {
                State::Missing | State::Old => self.write(&place.file)?,
                State::Changed if replace => self.write(&place.file)?,
                State::Changed | State::Current => {}
            }
        }
        Ok(self.places())
    }

    /// Only copies that Blinkwright has written.
    pub fn remove(&self) -> io::Result<Vec<Place>> {
        for place in self.places() {
            if !matches!(place.state, State::Current | State::Old) {
                continue;
            }
            fs::remove_file(&place.file)?;
            // Fails if somebody has put more into it, which then stays.
            place.file.parent().map(fs::remove_dir).transpose().ok();
        }
        Ok(self.places())
    }

    fn renew(&self) -> io::Result<()> {
        for place in self.places() {
            if place.state == State::Old {
                self.write(&place.file)?;
            }
        }
        Ok(())
    }

    fn write(&self, file: &Path) -> io::Result<()> {
        // First, so that a copy is never taken for one of somebody else.
        let mut written = self.written();
        let sum = sum(TEXT);
        if !written.contains(&sum) {
            written.push(sum);
            let text = toml::to_string(&Record { written }).map_err(io::Error::other)?;
            self.record.parent().map(fs::create_dir_all).transpose()?;
            storage::replace(&self.record, text)?;
        }
        file.parent().map(fs::create_dir_all).transpose()?;
        storage::replace(file, TEXT)
    }

    fn written(&self) -> Vec<String> {
        let text = fs::read_to_string(&self.record).unwrap_or_default();
        toml::from_str::<Record>(&text).unwrap_or_default().written
    }
}

/// Brings copies of an older version up to date. An error is not worth a word:
/// the old copy still works.
pub fn renew() {
    if let Some(skill) = Skill::of_the_user() {
        skill.renew().ok();
    }
}

fn state(file: &Path, written: &[String]) -> State {
    match fs::read_to_string(file) {
        Ok(text) if text == TEXT => State::Current,
        Ok(text) if written.contains(&sum(&text)) => State::Old,
        Ok(_) => State::Changed,
        Err(error) if error.kind() == io::ErrorKind::NotFound => State::Missing,
        Err(_) => State::Changed,
    }
}

fn sum(text: &str) -> String {
    let sum = Sha256::digest(text.as_bytes());
    sum.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Home(Skill);

    impl Home {
        fn new(name: &str) -> Self {
            let name = format!("blinkwright-skill-{name}-{}", std::process::id());
            let home = std::env::temp_dir().join(name);
            fs::remove_dir_all(&home).ok();
            fs::create_dir_all(&home).unwrap();
            let record = home.join("settings/skill.toml");
            Self(Skill { home, record })
        }

        fn states(&self) -> Vec<State> {
            self.0.places().iter().map(|place| place.state).collect()
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0.home).ok();
        }
    }

    #[test]
    fn is_installed_for_all_assistants_and_removed_again() {
        let home = Home::new("install");
        assert_eq!(home.states(), [State::Missing]);
        fs::create_dir_all(home.0.home.join(".claude")).unwrap();
        assert_eq!(home.states(), [State::Missing; 2]);
        home.0.install(false).unwrap();
        assert_eq!(home.states(), [State::Current; 2]);
        home.0.remove().unwrap();
        assert_eq!(home.states(), [State::Missing; 2]);
        assert!(!home.0.home.join(".claude/skills/blinkwright").exists());
    }

    #[test]
    fn renews_only_what_nobody_has_changed() {
        let home = Home::new("renew");
        home.0.install(false).unwrap();
        let file = home.0.places()[0].file.clone();
        // As if a version before had written it.
        let old = "an older skill";
        let record = Record {
            written: vec![sum(old)],
        };
        fs::write(&home.0.record, toml::to_string(&record).unwrap()).unwrap();
        fs::write(&file, old).unwrap();
        assert_eq!(home.states(), [State::Old]);
        home.0.renew().unwrap();
        assert_eq!(home.states(), [State::Current]);

        fs::write(&file, "my own words").unwrap();
        home.0.renew().unwrap();
        home.0.install(false).unwrap();
        home.0.remove().unwrap();
        assert_eq!(home.states(), [State::Changed]);
        home.0.install(true).unwrap();
        assert_eq!(home.states(), [State::Current]);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_of_another_installer_counts_once() {
        let home = Home::new("link");
        home.0.install(false).unwrap();
        let folder = home.0.home.join(".claude/skills");
        fs::create_dir_all(&folder).unwrap();
        let own = home.0.home.join(".agents/skills/blinkwright");
        std::os::unix::fs::symlink(own, folder.join("blinkwright")).unwrap();
        assert_eq!(home.states(), [State::Current]);
    }

    /// The rules of agentskills.io, so that every program takes it.
    #[test]
    fn has_the_form_that_all_assistants_read() {
        let (head, body) = TEXT
            .strip_prefix("---\n")
            .and_then(|text| text.split_once("\n---\n"))
            .unwrap();
        let field = |name: &str| {
            let mut lines = head.lines();
            lines.find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
        };
        assert_eq!(field("name"), Some(NAME));
        let description = field("description").unwrap().trim_matches('"');
        assert!((100..=1024).contains(&description.chars().count()));
        for line in head.lines() {
            let known = ["name: ", "description: ", "license: ", "compatibility: "];
            assert!(known.iter().any(|name| line.starts_with(name)), "{line}");
        }
        assert!(body.lines().count() < 120 && body.len() < 8000);
    }
}
