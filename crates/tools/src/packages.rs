//! What lies on the disk: the packages that Blinkwright has installed, which it
//! can also remove, and the SDKs of other programs, which it only shows.

use std::{
    fs, io,
    path::{Path, PathBuf},
    thread,
};

use serde::Serialize;

use crate::{Tool, cube, find, frameworks, install, pico, platforms, workspaces};

/// Folders that an installation or a removal leaves if it is cut off.
const LEFT_OVER: [&str; 3] = [".part", ".previous", REMOVING];
const REMOVING: &str = ".removing";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Package {
    /// The name of its folder, such as `ncs-3.4.3`.
    pub id: String,
    pub name: String,
    pub version: String,
    pub folder: PathBuf,
    /// Installed by Blinkwright, which can remove only these.
    pub managed: bool,
    /// Blinkwright works with this copy now. Never for ST's drivers, because each
    /// project has its own copy of them.
    pub used: bool,
    /// The version of ST's drivers that new projects get if nobody chooses.
    pub recommended: bool,
    /// This version can be installed again from here.
    pub available: bool,
    /// What an installation left that was cut off.
    pub left_over: bool,
    /// Bytes on the disk. Not known before [`measure`].
    pub size: Option<u64>,
}

impl Package {
    /// Those with several versions, such as the nRF Connect SDK, are no tool.
    pub fn tool(&self) -> Option<Tool> {
        Tool::ALL.into_iter().find(|tool| tool.name() == self.name)
    }

    /// Such as CMake, and not something that projects are made with.
    pub fn is_program(&self) -> bool {
        self.tool().is_some_and(|tool| !tool.is_sdk())
    }

    /// ST's drivers for a family, from Blinkwright or from STM32CubeMX.
    pub fn is_cube(&self) -> bool {
        self.name.starts_with("STM32Cube") && !self.is_program()
    }

    /// Such as `F4`, for ST's drivers.
    pub fn family(&self) -> Option<&str> {
        let family = self.name.strip_prefix("STM32Cube")?;
        self.is_cube().then_some(family)
    }

    pub fn title(&self) -> String {
        match (self.left_over, self.version.is_empty()) {
            (true, _) => format!("Rest of {} {}", self.name, self.version),
            (false, true) => self.name.clone(),
            (false, false) => format!("{} {}", self.name, self.version),
        }
    }
}

/// All packages, without their size.
pub fn packages(settings: &settings::Tools) -> Vec<Package> {
    let found = Tool::ALL.into_iter();
    let found = found.filter_map(|tool| find(tool, crate::chosen(tool, settings)));
    let used: Vec<PathBuf> = found.collect();
    let tools = install::tools_folder();
    let mut list = tools.as_deref().map_or_else(Vec::new, managed);
    list.extend(others(tools.as_deref()));
    for package in &mut list {
        let is_found = used.iter().any(|at| at.starts_with(&package.folder));
        package.used = is_found && !package.left_over && !package.is_cube();
        let cube = package.family().and_then(cube::cube_package);
        package.recommended = cube.is_some_and(|cube| cube.version == package.version);
    }
    list
}

fn managed(tools: &Path) -> Vec<Package> {
    let folders = crate::children(tools, "").into_iter();
    // A link leads out of the folder of Blinkwright.
    let folders = folders.filter(|path| fs::symlink_metadata(path).is_ok_and(|data| data.is_dir()));
    let mut list: Vec<_> = folders.filter_map(one).collect();
    list.sort_by_key(|package| (package.left_over, package.name.clone()));
    list
}

/// Only what Blinkwright itself names so. Anything else is not touched.
fn one(folder: PathBuf) -> Option<Package> {
    let id = folder.file_name()?.to_str()?.to_owned();
    let end = LEFT_OVER.iter().find(|end| id.ends_with(**end));
    let base = id.strip_suffix(end.unwrap_or(&"")).unwrap_or(&id);
    let (kind, version) = base.rsplit_once('-')?;
    let is_version = version.starts_with(|c: char| c.is_ascii_digit());
    let current = |tool: &Tool| install::download(*tool).map(|download| download.id());
    let same = |tool: &Tool| {
        current(tool)
            .and_then(|id| id.rsplit_once('-'))
            .is_some_and(|(own, _)| own == kind)
    };
    let (name, available) = match kind {
        "ncs" => ("nRF Connect SDK", platforms::check_sdk(base).is_ok()),
        "zephyr" => ("Zephyr", platforms::check_sdk(base).is_ok()),
        _ => {
            let tool = Tool::ALL.into_iter().find(same)?;
            let is_known = cube::package(tool).is_some_and(|cube| {
                let all = cube::known_cube_versions(cube.family);
                all.iter().any(|one| one == version)
            });
            (tool.name(), is_known || current(&tool) == Some(base))
        }
    };
    is_version.then(|| Package {
        name: name.into(),
        version: version.into(),
        managed: true,
        used: false,
        recommended: false,
        available,
        left_over: end.is_some() || !platforms::is_finished(&folder, kind),
        size: None,
        id: id.clone(),
        folder: folder.clone(),
    })
}

/// SDKs that came from elsewhere.
fn others(tools: Option<&Path>) -> Vec<Package> {
    let new = |name: &str, version: Option<String>, folder: PathBuf| Package {
        id: folder.display().to_string(),
        name: name.into(),
        version: version.unwrap_or_default(),
        folder,
        managed: false,
        used: false,
        recommended: false,
        available: false,
        left_over: false,
        size: None,
    };
    let anywhere = tools.unwrap_or(Path::new(""));
    let mut list: Vec<_> = workspaces::zephyr_installations(anywhere)
        .into_iter()
        .map(|one| {
            let version = one
                .id
                .split_once('-')
                .map(|(_, version)| version.to_owned());
            let is_nordic = one.id.starts_with("ncs-");
            let name = if is_nordic {
                "nRF Connect SDK"
            } else {
                "Zephyr"
            };
            new(name, version, one.folder)
        })
        .collect();
    list.extend(frameworks::esp_idfs().into_iter().map(|idf| {
        let version = crate::idf_version(&idf.folder);
        new("ESP-IDF", version, idf.folder)
    }));
    let sdks = pico::pico_sdks().into_iter();
    list.extend(sdks.map(|sdk| new("Pico SDK", pico::pico_version(&sdk), sdk)));
    for package in cube::cube_packages() {
        if let Some((family, version)) = package.split_once(' ') {
            let folder = format!("STM32Cube_FW_{family}_V{version}");
            let folder = cube::cube_repository().join(folder);
            list.push(new(
                &format!("STM32Cube{family}"),
                Some(version.into()),
                folder,
            ));
        }
    }
    list.retain(|one| !tools.is_some_and(|tools| one.folder.starts_with(tools)));
    list
}

/// Adds the sizes. Large SDKs take some seconds.
pub fn measure<'a>(list: impl IntoIterator<Item = &'a mut Package>) {
    thread::scope(|scope| {
        for package in list {
            scope.spawn(|| {
                let more = platforms::separate_idf_tools(&package.folder);
                package.size = Some(size(&package.folder) + more.map_or(0, |more| size(&more)));
            });
        }
    });
}

/// Without following links, which can lead anywhere.
pub(crate) fn size(folder: &Path) -> u64 {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let sizes = entries.map(|entry| match entry.metadata() {
        Ok(data) if data.is_dir() => size(&entry.path()),
        Ok(data) => on_disk(&data),
        Err(_) => 0,
    });
    sizes.sum()
}

#[cfg(unix)]
fn on_disk(data: &fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::blocks(data) * 512
}

#[cfg(not(unix))]
fn on_disk(data: &fs::Metadata) -> u64 {
    data.len()
}

/// Deletes a package that Blinkwright has installed.
pub fn remove_package(id: &str) -> io::Result<()> {
    let tools = install::tools_folder();
    let tools = tools.ok_or_else(|| io::Error::other("there is no settings folder"))?;
    remove_from(&tools, id)?;
    crate::choice::forget_removed(&tools.join(id))
}

fn remove_from(tools: &Path, id: &str) -> io::Result<()> {
    let known = managed(tools).into_iter().find(|package| package.id == id);
    let package = known.ok_or_else(|| {
        io::Error::other(format!(
            "Blinkwright has not installed {id}. `blinkwright packages` lists what it can remove"
        ))
    })?;
    let base = LEFT_OVER.iter().find_map(|end| id.strip_suffix(end));
    let base = base.unwrap_or(id);
    let _installation = install::reserve(tools, base)?;
    if id.ends_with(REMOVING) {
        return fs::remove_dir_all(&package.folder);
    }
    if id.ends_with(".previous") && !tools.join(base).exists() {
        // The only copy that is left. The next installation takes it back.
        fs::rename(&package.folder, tools.join(base))?;
        return Err(io::Error::other(format!(
            "{base} was only put aside, and is back now. Remove it with its own name"
        )));
    }
    let compilers = platforms::separate_idf_tools(&package.folder);
    // Half a package would look like a complete one.
    let away = tools.join(format!("{base}{REMOVING}"));
    if away.exists() {
        fs::remove_dir_all(&away)?;
    }
    fs::rename(&package.folder, &away).map_err(|why| {
        io::Error::other(format!(
            "{why}. Close the programs that use {id}, and try again"
        ))
    })?;
    compilers.map_or(Ok(()), fs::remove_dir_all)?;
    fs::remove_dir_all(away)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("blinkwright-packages-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn add(&self, name: &str) {
            fs::create_dir_all(self.0.join(name)).unwrap();
            fs::write(self.0.join(name).join("file"), [1; 5000]).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn removes_only_what_blinkwright_has_installed() {
        let tools = Folder::new("remove");
        for name in ["pico-sdk-2.3.1", "pico-sdk-1.0.0", "my-own-1", "notes"] {
            tools.add(name);
        }
        let mut list = managed(&tools.0);
        measure(&mut list);
        let names: Vec<_> = list.iter().map(Package::title).collect();
        assert_eq!(names, ["Pico SDK 2.3.1", "Pico SDK 1.0.0"]);
        // An old version cannot come back.
        assert_eq!([list[0].available, list[1].available], [true, false]);
        assert!(list.iter().all(|one| one.size.unwrap() >= 5000));

        for id in ["my-own-1", "notes", "", ".", "..", "../x", "pico-sdk-9"] {
            assert!(remove_from(&tools.0, id).is_err(), "{id}");
        }
        remove_from(&tools.0, "pico-sdk-1.0.0").unwrap();
        assert_eq!(managed(&tools.0).len(), 1);
        assert!(tools.0.join("my-own-1/file").is_file());

        // Not while somebody installs it.
        let busy = install::reserve(&tools.0, "pico-sdk-2.3.1").unwrap();
        assert!(remove_from(&tools.0, "pico-sdk-2.3.1").is_err());
        drop(busy);
        remove_from(&tools.0, "pico-sdk-2.3.1").unwrap();
        assert!(managed(&tools.0).is_empty());
    }

    #[test]
    fn finds_and_removes_the_rest_of_an_installation() {
        let tools = Folder::new("rest");
        // An SDK without the file that is written last.
        tools.add("ncs-2.9.2");
        tools.add("ncs-3.4.3");
        fs::write(tools.0.join("ncs-3.4.3/blinkwright-complete"), "").unwrap();
        tools.add("pico-sdk-2.3.1.part");
        let rests = managed(&tools.0).into_iter().filter(|one| one.left_over);
        let rests: Vec<_> = rests.map(|one| one.id).collect();
        assert_eq!(rests, ["pico-sdk-2.3.1.part", "ncs-2.9.2"]);
        for id in rests {
            remove_from(&tools.0, &id).unwrap();
        }

        // The copy from before an update that was cut off is not lost.
        tools.add("pico-sdk-2.3.1.previous");
        assert!(remove_from(&tools.0, "pico-sdk-2.3.1.previous").is_err());
        assert!(tools.0.join("pico-sdk-2.3.1/file").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn follows_no_link() {
        let (tools, other) = (Folder::new("link"), Folder::new("other"));
        other.add("sdk");
        let link = |at: &Path| std::os::unix::fs::symlink(&other.0, at).unwrap();
        link(&tools.0.join("ncs-3.0.2"));
        assert!(managed(&tools.0).is_empty());
        tools.add("pico-sdk-2.3.1");
        link(&tools.0.join("pico-sdk-2.3.1/link"));
        remove_from(&tools.0, "pico-sdk-2.3.1").unwrap();
        assert!(other.0.join("sdk/file").is_file());
    }
}
