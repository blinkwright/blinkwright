//! Which version of Zephyr or of the nRF Connect SDK builds a project, and
//! which others there are.

use std::path::{Path, PathBuf};

use project::{Project, System};
use serde::Serialize;
use tools::{ZephyrBoard, ZephyrInstallation};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Versions {
    /// The project asks for this one. `None` takes the first that is found.
    pub wanted: Option<String>,
    /// Files of another tool name this one, such as `west.yml`.
    pub named: Option<String>,
    /// Builds the project now. `None` if the wanted one is not installed.
    pub used: Option<ZephyrInstallation>,
    pub installed: Vec<ZephyrInstallation>,
    /// Blinkwright can install these too.
    pub available: Vec<String>,
}

pub fn versions(folder: &Path) -> Versions {
    let installed = tools::zephyr_installations(folder);
    let wanted = tools::wanted_zephyr(folder);
    let fits = |one: &&ZephyrInstallation| wanted.as_ref().is_none_or(|id| one.id == *id);
    let used = installed.iter().find(fits).cloned();
    let is_new = |id: &String| installed.iter().all(|one| one.id != *id);
    Versions {
        available: tools::sdks().into_iter().filter(is_new).collect(),
        named: tools::named_zephyr(folder),
        used,
        wanted,
        installed,
    }
}

/// A version that can build a new project for a board.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Choice {
    /// What the project file names, such as `ncs-3.4.3`.
    pub id: String,
    pub name: String,
    /// Where it is. `None` if Blinkwright has to install it first.
    pub folder: Option<PathBuf>,
}

impl Choice {
    pub fn is_nordic(&self) -> bool {
        self.id.starts_with("ncs-")
    }

    fn to_install(id: String) -> Self {
        Self {
            name: tools::zephyr_name(&id),
            id,
            folder: None,
        }
    }
}

/// The versions that know this board, the best one first: the one around the
/// project, then what is installed. For the chips of Nordic its own SDK comes
/// first, because it has more for them. For all others it has no drivers. Without
/// a board, any version may do.
pub fn choices(folder: &Path, board: Option<&ZephyrBoard>) -> Vec<Choice> {
    let is_nordic = board.is_some_and(|one| one.manufacturer == tools::FIRST_MAKERS[0]);
    let mut installed = tools::zephyr_installations(folder);
    installed
        .retain(|one| board.is_none_or(|board| tools::zephyr_has_board(&one.folder, &board.id)));
    let is_ncs = |id: &str| id.starts_with("ncs-");
    let is_around = |one: &ZephyrInstallation| folder.starts_with(&one.folder);
    installed.sort_by_key(|one| (!is_around(one), is_ncs(&one.id) != is_nordic));
    let has = |nordic: bool| installed.iter().any(|one| is_ncs(&one.id) == nordic);
    let (has_ncs, has_zephyr) = (has(true), has(false));
    let mut all: Vec<_> = installed
        .into_iter()
        .map(|one| Choice {
            id: one.id,
            name: one.name,
            folder: Some(one.folder),
        })
        .collect();
    // The newest of what is not there at all.
    let others = others(&all, board);
    let mut new = Vec::new();
    for nordic in [is_nordic, !is_nordic] {
        let has_one = if nordic { has_ncs } else { has_zephyr };
        if !has_one {
            new.extend(others.iter().find(|one| one.is_nordic() == nordic).cloned());
        }
    }
    all.extend(new);
    all
}

/// All other versions that Blinkwright can install and that know this board. A
/// list that comes with it tells since when they do.
pub fn others(choices: &[Choice], board: Option<&ZephyrBoard>) -> Vec<Choice> {
    let is_nordic = board.is_none_or(|one| one.manufacturer == tools::FIRST_MAKERS[0]);
    let known = board.map(|board| tools::known_board(&board.id));
    let ids = tools::sdks().into_iter().filter(|id| {
        let fits = known.is_none_or(|one| one.is_some_and(|one| one.is_in(id)));
        fits && choices.iter().all(|one| one.id != *id)
    });
    let all = ids.map(Choice::to_install);
    all.filter(|one| is_nordic || !one.is_nordic()).collect()
}

/// What a new project has to remember of `wanted`, or of the best version if
/// nobody chose. Empty if any computer would take the same one by itself.
pub fn chosen(folder: &Path, board: &ZephyrBoard, wanted: &str) -> Result<String, String> {
    let mut all = choices(folder, Some(board));
    if !wanted.is_empty() {
        all.extend(others(&all, Some(board)));
        let is_it = |one: &&Choice| one.id == wanted || one.id.ends_with(&format!("-{wanted}"));
        return match all.iter().find(is_it) {
            Some(one) => Ok(one.id.clone()),
            None => Err(format!(
                "{} cannot build for {}. Choose one of these: {}.",
                tools::zephyr_name(wanted),
                board.id,
                all.iter()
                    .map(|one| one.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        };
    }
    Ok(remembered(folder, &all, all.first()))
}

/// The name for the project file, or nothing if there is no choice.
pub fn remembered(folder: &Path, all: &[Choice], chosen: Option<&Choice>) -> String {
    let Some(chosen) = chosen else {
        return String::new();
    };
    let first = tools::zephyr_workspace(folder);
    let is_first = first.is_none() || first == chosen.folder;
    match all.len() == 1 && is_first {
        true => String::new(),
        false => chosen.id.clone(),
    }
}

/// Whether Blinkwright can install it.
pub fn installable(id: &str) -> bool {
    tools::check_sdk(id).is_ok()
}

/// Builds the project with this version from now on, or with any one if the
/// name is empty.
pub fn choose(folder: &Path, id: &str) -> Result<Versions, String> {
    if project::system(folder) != System::Zephyr {
        return Err("Only projects of Zephyr have a version of Zephyr to choose.".into());
    }
    let is_there = |one: &ZephyrInstallation| one.id == id;
    if !id.is_empty() && !tools::zephyr_installations(folder).iter().any(is_there) {
        let name = tools::zephyr_name(id);
        return Err(match installable(id) {
            true => {
                format!("{name} is not installed. Install it with `blinkwright sdk install {id}`.")
            }
            false => format!("{name} is not installed. See `blinkwright sdk` for those that are."),
        });
    }
    let mut project = Project::load(folder).map_err(|why| why.to_string())?;
    project.build.zephyr = id.into();
    project.save(folder).map_err(|why| why.to_string())?;
    Ok(versions(folder))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn known(id: &str) -> ZephyrBoard {
        tools::known_board(id).unwrap().board.clone()
    }

    #[test]
    fn a_board_names_the_versions_that_can_build_for_it() {
        let name = format!("blinkwright-choices-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let write = |name: &str, text: &str| {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(".west/config", "");
        let version = "VERSION_MAJOR = 4\nVERSION_MINOR = 1\nPATCHLEVEL = 0\n";
        write("zephyr/VERSION", version);
        let id = "nrf54l15dk/nrf54l15/cpuapp";
        let file = "zephyr/boards/nordic/nrf54l15dk/a.yaml";
        write(file, &format!("identifier: {id}\narch: arm\n"));

        let all = choices(&root, Some(&known(id)));
        // The workspace around the project is always the first.
        assert_eq!(all[0].id, "zephyr-4.1.0");
        assert!(all.iter().any(Choice::is_nordic), "{all:?}");
        assert_eq!(chosen(&root, &known(id), "").unwrap(), "zephyr-4.1.0");
        let ncs = all.iter().find(|one| one.is_nordic()).unwrap().id.clone();
        assert_eq!(chosen(&root, &known(id), &ncs).unwrap(), ncs);
        // An older one too, if it has the board already.
        assert_eq!(chosen(&root, &known(id), "2.9.2").unwrap(), "ncs-2.9.2");
        let new = known("nrf54lm20dk/nrf54lm20a/cpuapp");
        let error = chosen(&root, &new, "ncs-2.8.0").unwrap_err();
        assert!(error.contains("cannot build for"), "{error}");
        let error = chosen(&root, &known(id), "ncs-1.0.0").unwrap_err();
        assert!(error.contains("zephyr-4.1.0"), "{error}");

        // This Zephyr is too old for the board, so another one has to come.
        let pico = known("rpi_pico");
        let all = choices(&root, Some(&pico));
        assert!(all.iter().all(|one| one.folder.as_ref() != Some(&root)));
        assert!(
            !all.iter()
                .any(|one| one.is_nordic() && one.folder.is_none())
        );
        let any = choices(&root, None);
        assert_eq!(any[0].id, "zephyr-4.1.0");
        assert!(any.iter().any(Choice::is_nordic));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_project_keeps_the_version_that_was_chosen() {
        let name = format!("blinkwright-sdk-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let write = |name: &str, text: &str| {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let version = "VERSION_MAJOR = 2\nVERSION_MINOR = 9\nPATCHLEVEL = 2\n";
        write(".west/config", "");
        write("zephyr/VERSION", version);
        write("nrf/VERSION", version);
        write("app/CMakeLists.txt", "find_package(Zephyr)\n");
        write("app/prj.conf", "");
        let app = root.join("app");

        let error = choose(&app, "ncs-2.8.0").unwrap_err();
        assert!(error.contains("sdk install ncs-2.8.0"), "{error}");
        assert!(!Project::exists(&app));
        let error = choose(&app, "ncs-2.5.0").unwrap_err();
        assert!(!error.contains("sdk install"), "{error}");

        let after = choose(&app, "ncs-2.9.2").unwrap();
        assert_eq!(after.wanted.as_deref(), Some("ncs-2.9.2"));
        assert_eq!(after.used.unwrap().folder, root);
        assert!(!after.available.contains(&"ncs-2.9.2".into()));
        assert!(after.available.contains(&"ncs-2.8.0".into()));
        assert_eq!(choose(&app, "").unwrap().wanted, None);
        fs::remove_dir_all(root).unwrap();
    }
}
