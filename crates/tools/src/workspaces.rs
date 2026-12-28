//! The installations of Zephyr and of the nRF Connect SDK, and which of them a
//! project wants. Old projects often build only with the version of their time.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use serde::Serialize;

use crate::{children, frameworks::homes, nordic, platforms, zephyr_version};

/// A folder with `zephyr` and the parts that belong to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ZephyrInstallation {
    /// What a project file names, the same on every computer: `ncs-2.9.1`.
    pub id: String,
    /// For people: `nRF Connect SDK 2.9.1`.
    pub name: String,
    /// Of Zephyr itself, which Nordic's SDK brings.
    pub zephyr: Option<String>,
    pub folder: PathBuf,
}

impl ZephyrInstallation {
    fn read(folder: PathBuf) -> Self {
        let zephyr = zephyr_version(&folder);
        let id = match (nordic::version(&folder), &zephyr) {
            (Some(version), _) => format!("ncs-{version}"),
            (None, Some(version)) => format!("zephyr-{version}"),
            (None, None) => "zephyr".into(),
        };
        Self {
            name: zephyr_name(&id),
            id,
            zephyr,
            folder,
        }
    }
}

/// `ncs-2.9.1` as people say it.
pub fn zephyr_name(id: &str) -> String {
    match id.split_once('-') {
        Some(("ncs", version)) => format!("nRF Connect SDK {version}"),
        Some(("zephyr", version)) => format!("Zephyr {version}"),
        _ => id.to_owned(),
    }
}

/// All that can be used for a project. The first one is used if it names none:
/// the one around the project, or else the usual places.
pub fn zephyr_installations(folder: &Path) -> Vec<ZephyrInstallation> {
    let is_workspace = |folder: &PathBuf| {
        folder.join(".west/config").is_file() && folder.join("zephyr/VERSION").is_file()
    };
    let mut places: Vec<_> = folder.ancestors().map(Path::to_owned).collect();
    let chosen = env::var_os("ZEPHYR_BASE").map(PathBuf::from);
    places.extend(chosen.and_then(|base| base.parent().map(Path::to_owned)));
    places.extend(homes(&["zephyrproject", "opt/zephyrproject"]));
    // Where Nordic puts its versions of Zephyr, the newest first.
    let mut nordic: Vec<_> = nordic::places()
        .iter()
        .flat_map(|folder| children(folder, "v"))
        .collect();
    nordic.sort_by_key(|folder| std::cmp::Reverse(numbers(folder)));
    places.extend(nordic);
    places.extend(platforms::installed("zephyr"));
    places.extend(platforms::installed("ncs"));
    let mut found: Vec<ZephyrInstallation> = Vec::new();
    for folder in places.into_iter().filter(is_workspace) {
        if !found.iter().any(|one| one.folder == folder) {
            found.push(ZephyrInstallation::read(folder));
        }
    }
    found
}

/// `v2.10.0` comes after `v2.9.1`.
pub(crate) fn numbers(folder: &Path) -> Vec<u32> {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let parts = name.split(|c: char| !c.is_ascii_digit());
    parts.filter_map(|part| part.parse().ok()).collect()
}

/// The version that the project file asks for. `None` leaves it open.
pub fn wanted_zephyr(folder: &Path) -> Option<String> {
    let text = fs::read_to_string(folder.join("blinkwright.toml")).ok()?;
    let id = settings::text_in(&text, "build", "zephyr")?;
    (!id.is_empty()).then_some(id)
}

/// Where the last build of the chosen profile is, see `profiles.rs` in
/// `crates/project`.
pub fn output_folder(folder: &Path) -> PathBuf {
    let text = fs::read_to_string(folder.join("blinkwright.toml")).unwrap_or_default();
    let value = |name| settings::text_in(&text, "build", name).filter(|text| !text.is_empty());
    let known = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
    let profile = value("profile").filter(|name| name.chars().all(known));
    match (value("command"), profile) {
        (None, Some(profile)) => folder.join(format!("build-{profile}")),
        _ => folder.join("build"),
    }
}

/// The version that other tools wrote into the project: the manifest of west,
/// or the settings of Nordic's extension for VS Code.
pub fn named_zephyr(folder: &Path) -> Option<String> {
    let read = |name: &str| fs::read_to_string(folder.join(name)).ok();
    let manifest = read("west.yml").and_then(|text| in_manifest(&text));
    manifest.or_else(|| {
        let text = read(".vscode/settings.json")?;
        let (_, rest) = text.split_once("nrf-connect.toolchain:")?;
        let version = version_at(rest)?;
        Some(format!("ncs-{version}"))
    })
}

fn in_manifest(text: &str) -> Option<String> {
    for project in crate::west_manifest::projects(text) {
        let kind = match project.name {
            "nrf" | "sdk-nrf" => "ncs",
            "zephyr" => "zephyr",
            _ => continue,
        };
        // A branch or a commit tells no version.
        if let Some(version) = project.revision.strip_prefix('v').and_then(version_at) {
            return Some(format!("{kind}-{version}"));
        }
    }
    None
}

fn version_at(text: &str) -> Option<&str> {
    let end = text.find(|c: char| !c.is_ascii_digit() && c != '.');
    let version = text[..end.unwrap_or(text.len())].trim_end_matches('.');
    (version.split('.').count() == 3).then_some(version)
}

/// An explicit project setting comes first. The build rejects conflicting locks.
pub fn build_zephyr(folder: &Path) -> Option<String> {
    wanted_zephyr(folder).or_else(|| {
        let lock = crate::lock::read(folder).ok()??;
        lock.tools
            .into_iter()
            .find(|entry| entry.tool == crate::Tool::Zephyr)
            .map(|entry| entry.version)
    })
}

/// The workspace with Zephyr for a project. `None` also if it asks for a
/// version that is not installed: another one would fail with strange errors.
pub fn zephyr_workspace(folder: &Path) -> Option<PathBuf> {
    let wanted = build_zephyr(folder);
    let mut all = zephyr_installations(folder).into_iter();
    let fits = |one: &ZephyrInstallation| wanted.as_ref().is_none_or(|id| one.id == *id);
    all.find(fits).map(|one| one.folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdk_selection_and_module_discovery_agree_on_west_manifests() {
        for (text, id) in [
            (
                include_str!("../tests/fixtures/west/zephyr-3.7.yml"),
                "zephyr-3.7.0",
            ),
            (
                include_str!("../tests/fixtures/west/ncs-3.4.yml"),
                "ncs-3.4.3",
            ),
        ] {
            let workspace = tempfile::tempdir().unwrap();
            let root = workspace.path();
            fs::create_dir(root.join("zephyr")).unwrap();
            fs::write(root.join("zephyr/west.yml"), text.replace('\n', "\r\n")).unwrap();
            assert_eq!(in_manifest(text).as_deref(), Some(id));
            assert_eq!(
                crate::module_path(root, "mcuboot").as_deref(),
                Some("bootloader/mcuboot")
            );
            for unrelated in ["nrf", "another"] {
                assert_eq!(crate::module_path(root, unrelated), None);
            }
        }
    }

    #[test]
    fn other_tools_tell_the_version_of_a_project() {
        let manifest = "manifest:\n  remotes:\n    - name: ncs\n      url-base: x\n  projects:\n    \
                        - name: mine\n      revision: v1.2.3\n    - name: sdk-nrf\n      \
                        path: nrf\n      revision: v2.9.1\n";
        assert_eq!(in_manifest(manifest).as_deref(), Some("ncs-2.9.1"));
        let zephyr = "projects:\n  - revision: \"v4.1.0\"\n    name: zephyr\n";
        assert_eq!(in_manifest(zephyr).as_deref(), Some("zephyr-4.1.0"));
        assert_eq!(in_manifest("  - name: zephyr\n    revision: main\n"), None);

        let name = format!("blinkwright-named-{}", std::process::id());
        let folder = env::temp_dir().join(name);
        fs::create_dir_all(folder.join(".vscode")).unwrap();
        assert_eq!(named_zephyr(&folder), None);
        let settings = r#"{"nrf-connect.toolchain.path": "${nrf-connect.toolchain:2.7.0}"}"#;
        fs::write(folder.join(".vscode/settings.json"), settings).unwrap();
        assert_eq!(named_zephyr(&folder).as_deref(), Some("ncs-2.7.0"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_project_gets_the_version_it_asks_for() {
        let name = format!("blinkwright-workspaces-{}", std::process::id());
        let root = env::temp_dir().join(name);
        let write = |name: &str, text: &str| {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(".west/config", "");
        write(
            "zephyr/VERSION",
            "VERSION_MAJOR = 3\nVERSION_MINOR = 7\nPATCHLEVEL = 99\n",
        );
        write(
            "nrf/VERSION",
            "VERSION_MAJOR = 2\nVERSION_MINOR = 9\nPATCHLEVEL = 1\n",
        );
        fs::create_dir_all(root.join("app")).unwrap();
        let app = root.join("app");
        let first = zephyr_installations(&app).remove(0);
        assert_eq!(
            (first.id.as_str(), first.name.as_str()),
            ("ncs-2.9.1", "nRF Connect SDK 2.9.1")
        );
        assert_eq!(first.zephyr.as_deref(), Some("3.7.99"));
        assert_eq!(zephyr_workspace(&app), Some(root.clone()));

        write("app/blinkwright.toml", "[build]\nzephyr = \"ncs-2.9.1\"\n");
        assert_eq!(zephyr_workspace(&app), Some(root.clone()));
        write("app/blinkwright.toml", "[build]\nzephyr = \"ncs-1.0.0\"\n");
        assert_eq!(zephyr_workspace(&app), None);
        let error = crate::zephyr(&app, None).unwrap_err().to_string();
        assert!(error.contains("nRF Connect SDK 1.0.0"), "{error}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn sorts_versions_by_their_numbers() {
        assert!(numbers(Path::new("/x/v2.10.0")) > numbers(Path::new("/x/v2.9.1")));
    }
}
