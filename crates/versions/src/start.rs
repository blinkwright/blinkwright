//! A repository for a new project, with a first commit.

use std::{fs, path::Path};

use git::{Error, Repository};

/// What the build and other programs make again.
const IGNORED: &str = "build/\nbuild-*/\n.cache/\ncompile_commands.json\n.DS_Store\n";
/// The same line endings for everybody, except in files that are no text.
const ATTRIBUTES: &str = "* text=auto\n*.bat text eol=crlf\n*.a binary\n*.bin binary\n\
                          *.elf binary\n*.lib binary\n*.pdf binary\n*.png binary\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Started {
    /// With a first commit.
    Complete,
    /// Git does not know a name and an e-mail address yet.
    NoAuthor,
    /// The template of the user for new repositories has hooks, which need an
    /// approval like any other.
    NeedsApproval,
}

impl Started {
    /// What is left to do.
    pub fn hint(self) -> Option<&'static str> {
        match self {
            Self::Complete => None,
            Self::NoAuthor => {
                Some("The repository has no commit yet, because Git does not know your name.")
            }
            Self::NeedsApproval => Some(
                "The repository has no commit yet, because Git would start other programs for it.",
            ),
        }
    }
}

/// Whether Git is there and `parent` is in no other repository. A project
/// inside one belongs to that.
pub fn can_start(parent: &Path) -> bool {
    !parent
        .ancestors()
        .any(|folder| folder.join(".git").exists())
        && git::program().is_some()
}

/// Creates the repository, and commits what is there if `commit` is set.
pub fn start(folder: &Path, commit: bool) -> git::Result<Started> {
    git::init(folder)?;
    add_missing(&folder.join(".gitignore"), IGNORED)?;
    let attributes = folder.join(".gitattributes");
    if !attributes.exists() {
        fs::write(attributes, ATTRIBUTES)?;
    }
    if !commit {
        return Ok(Started::Complete);
    }
    let repository = crate::repository(folder)?;
    let repository: Repository =
        repository.ok_or(Error::Failed("Git made no repository.".into()))?;
    let snapshot = repository.snapshot()?;
    if snapshot.author.is_none() {
        return Ok(Started::NoAuthor);
    }
    let files: Vec<_> = snapshot
        .changes
        .iter()
        .map(|change| change.path.clone())
        .collect();
    let done = repository
        .stage(&files)
        .and_then(|()| repository.commit("Start the project", false));
    match done {
        Ok(()) => Ok(Started::Complete),
        Err(Error::Untrusted(_)) => Ok(Started::NeedsApproval),
        Err(error) => Err(error),
    }
}

/// The same for a project that was just created. Returns what the user should
/// know if it did not work completely.
pub fn start_project(folder: &Path) -> Option<String> {
    if !can_start(folder) {
        return Some(if git::program().is_none() {
            git::install_hint().into()
        } else {
            "The project belongs to the Git repository that its folder is in.".into()
        });
    }
    match start(folder, true) {
        Ok(started) => started.hint().map(str::to_owned),
        Err(error) => Some(format!(
            "The Git repository is not complete: {}",
            crate::explain(&error)
        )),
    }
}

/// Keeps the lines that are there.
fn add_missing(file: &Path, lines: &str) -> std::io::Result<()> {
    let mut text = fs::read_to_string(file).unwrap_or_default();
    let known: Vec<String> = text
        .lines()
        .map(|line| line.trim().trim_start_matches('/').to_owned())
        .collect();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    for line in lines
        .lines()
        .filter(|line| !known.iter().any(|k| k == line))
    {
        text.push_str(line);
        text.push('\n');
    }
    fs::write(file, text)
}
