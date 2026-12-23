//! Which version of Zephyr or of the nRF Connect SDK builds a project, and
//! which others there are.

use std::path::Path;

use project::{Project, System};
use serde::Serialize;
use tools::ZephyrInstallation;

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
    let known = tools::NORDIC_VERSIONS.map(|version| format!("ncs-{version}"));
    Versions {
        available: known.into_iter().filter(is_new).collect(),
        named: tools::named_zephyr(folder),
        used,
        wanted,
        installed,
    }
}

/// The version of Nordic's SDK that Blinkwright can install for this name.
pub fn installable(id: &str) -> Option<&str> {
    let version = id.strip_prefix("ncs-")?;
    tools::check_nordic(version).is_ok().then_some(version)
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
            Some(version) => format!(
                "{name} is not installed. Install it with `blinkwright sdk install {version}`."
            ),
            None => format!("{name} is not installed. See `blinkwright sdk` for those that are."),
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
        assert!(error.contains("sdk install 2.8.0"), "{error}");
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
