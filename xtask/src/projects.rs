//! Opens and builds real projects of others with the command line, as a user
//! would. They need the network and SDKs of several gigabytes, so `check` leaves
//! them out.

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde::Deserialize;

#[derive(Deserialize)]
struct List {
    project: Vec<Project>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    name: String,
    repository: String,
    commit: String,
    #[serde(default)]
    folder: String,
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    submodules: Vec<String>,
    made_with: Vec<String>,
    #[serde(default)]
    import: Vec<String>,
    settings: Option<String>,
}

enum Outcome {
    Built,
    /// Something for the build is not installed here.
    Skipped(String),
}

pub fn run(root: &Path, only: Option<&str>) -> Result<String, String> {
    let mut projects = read(root)?;
    if let Some(only) = only {
        projects.retain(|project| project.name.contains(only));
    }
    if projects.is_empty() {
        return Err("no project in projects.toml has this name".into());
    }
    let program = build_blinkwright(root)?;
    let (mut built, mut skipped, mut failed) = (0, 0, Vec::new());
    for project in &projects {
        println!("{} …", project.name);
        match test(root, &program, project) {
            Ok(Outcome::Built) => {
                built += 1;
                println!("  built");
            }
            Ok(Outcome::Skipped(why)) => {
                skipped += 1;
                println!("  skipped: {why}");
            }
            Err(error) => {
                println!("  failed: {error}");
                failed.push(project.name.as_str());
            }
        }
    }
    let summary = format!("{built} built, {skipped} skipped, {} failed", failed.len());
    if failed.is_empty() {
        return Ok(summary);
    }
    Err(format!("{summary}: {}", failed.join(", ")))
}

fn read(root: &Path) -> Result<Vec<Project>, String> {
    let file = root.join("projects.toml");
    let text = fs::read_to_string(&file).map_err(|error| format!("projects.toml: {error}"))?;
    let list: List = toml::from_str(&text).map_err(|error| format!("projects.toml: {error}"))?;
    Ok(list.project)
}

pub(crate) fn build_blinkwright(root: &Path) -> Result<PathBuf, String> {
    let mut cargo = Command::new(env!("CARGO"));
    cargo.current_dir(root);
    cargo.args(["build", "--quiet", "--locked", "--release", "-p", "cli"]);
    output(&mut cargo)?;
    let name = format!("release/blinkwright{}", std::env::consts::EXE_SUFFIX);
    Ok(target(root).join(name))
}

/// Compilers for Windows write no path of 260 letters, and the names in these
/// projects are long.
fn downloads(root: &Path) -> PathBuf {
    match cfg!(windows) {
        true => PathBuf::from(r"C:\bw-projects"),
        false => target(root).join("projects"),
    }
}

pub(crate) fn target(root: &Path) -> PathBuf {
    let own = std::env::var_os("CARGO_TARGET_DIR");
    own.map_or_else(|| root.join("target"), PathBuf::from)
}

fn test(root: &Path, program: &Path, project: &Project) -> Result<Outcome, String> {
    let copy = downloads(root).join(&project.name);
    download(&copy, project)?;
    let folder = copy.join(&project.folder);
    if let Some(settings) = &project.settings {
        fs::write(folder.join("blinkwright.toml"), settings.trim_start())
            .map_err(|error| error.to_string())?;
    }
    let blinkwright = |arguments: &[&str]| {
        let mut command = Command::new(program);
        command.arg("-C").arg(&folder).args(arguments);
        command
    };

    // It ends with 1 if something is missing, so only its text counts.
    let needs = blinkwright(&["needs", "--json"]).output();
    let needs = needs.map_err(|error| error.to_string())?;
    let needs: Needs = serde_json::from_slice(&needs.stdout)
        .map_err(|_| format!("needs: {}", last_lines(&needs)))?;
    if !project.made_with.contains(&needs.made_with) {
        return Err(format!("made with {}, says Blinkwright", needs.made_with));
    }
    let missing = needs.checks.iter();
    let missing = missing.filter(|check| check.purpose == "build" && !check.found);
    let missing: Vec<_> = missing.map(|check| check.name.as_str()).collect();
    if !missing.is_empty() {
        return Ok(Outcome::Skipped(format!("needs {}", missing.join(", "))));
    }
    let first = needs.first_command.unwrap_or_default();
    if first.contains(" import ") {
        let mut import = blinkwright(&["import", "--write"]);
        output(import.args(&project.import))?;
    }
    output(&mut blinkwright(&["build"]))?;
    // Reads the program that was built, so it must be the right file.
    output(&mut blinkwright(&["size"]))?;
    Ok(Outcome::Built)
}

#[derive(Deserialize)]
struct Needs {
    made_with: String,
    /// What the user has to do before the build.
    first_command: Option<String>,
    checks: Vec<Check>,
}

#[derive(Deserialize)]
struct Check {
    name: String,
    purpose: String,
    found: bool,
}

/// Always the untouched files, because an import and a build leave their own.
fn download(folder: &Path, project: &Project) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let git = |arguments: &[&str]| {
        let mut git = Command::new("git");
        git.current_dir(folder)
            .args(["-c", "core.longpaths=true", "-c", "core.autocrlf=false"])
            .args(arguments);
        output(&mut git)
    };
    if !folder.join(".git").exists() {
        git(&["init", "--quiet"])?;
        git(&["remote", "add", "origin", &project.repository])?;
    }
    git(&["remote", "set-url", "origin", &project.repository])?;
    if !project.files.is_empty() {
        let mut arguments = vec!["sparse-checkout", "set"];
        arguments.extend(project.files.iter().map(String::as_str));
        git(&arguments)?;
    }
    let commit = project.commit.as_str();
    if git(&["cat-file", "-e", &format!("{commit}^{{commit}}")]).is_err() {
        git(&[
            "fetch",
            "--quiet",
            "--depth",
            "1",
            "--filter=blob:none",
            "origin",
            commit,
        ])?;
    }
    git(&["checkout", "--quiet", "--force", "--detach", commit])?;
    git(&["clean", "--quiet", "-ffdx"])?;
    if !project.submodules.is_empty() {
        let mut arguments = vec![
            "submodule",
            "--quiet",
            "update",
            "--init",
            "--depth",
            "1",
            "--",
        ];
        arguments.extend(project.submodules.iter().map(String::as_str));
        git(&arguments)?;
    }
    Ok(())
}

pub(crate) fn output(command: &mut Command) -> Result<Output, String> {
    let name = Path::new(command.get_program()).file_stem();
    let name = name.unwrap_or_default().to_string_lossy().into_owned();
    let output = command.output().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => format!("{name} is not installed"),
        _ => format!("{name}: {error}"),
    })?;
    match output.status.success() {
        true => Ok(output),
        false => Err(format!("{name}: {}", last_lines(&output))),
    }
}

/// Of a build that failed, the reason stands at the end.
fn last_lines(output: &Output) -> String {
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    let lines: Vec<_> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    lines[lines.len().saturating_sub(15)..].join("\n    ")
}

#[cfg(test)]
mod tests {
    use super::read;
    use std::{collections::HashSet, path::Path};

    /// A name of a branch would build something else tomorrow.
    #[test]
    fn each_real_project_has_a_fixed_commit() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let projects = read(root).unwrap();
        let names: HashSet<_> = projects.iter().map(|project| &project.name).collect();
        assert_eq!(names.len(), projects.len());
        for project in &projects {
            let is_hash =
                project.commit.len() == 40 && project.commit.bytes().all(|c| c.is_ascii_hexdigit());
            assert!(is_hash, "{}", project.name);
            assert!(project.repository.starts_with("https://github.com/"));
            assert!(!project.folder.starts_with('/') && !project.folder.contains(".."));
        }
    }
}
