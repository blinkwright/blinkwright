//! The packages on this computer, with the projects that need them.

use std::path::PathBuf;

use serde::Serialize;
use settings::Settings;

use crate::{
    drivers::{self, Drivers},
    lately,
};

#[derive(Clone, Debug, Serialize)]
pub struct Installed {
    #[serde(flatten)]
    pub package: tools::Package,
    /// Projects opened lately that ask for exactly this version, or that have
    /// these drivers of ST.
    pub projects: Vec<PathBuf>,
}

/// All packages, with those of these projects that need them. Their sizes take
/// some seconds, so only if they are wanted.
pub fn list(with_sizes: bool, projects: &[PathBuf]) -> Vec<Installed> {
    let settings = settings::folder().map(|folder| folder.join("settings.toml"));
    let settings = settings.and_then(|path| Settings::load(&path).ok());
    let chosen = settings.unwrap_or_default().tools;
    let mut packages = tools::packages(&chosen);
    if with_sizes {
        tools::measure(&mut packages);
    }
    let needs = lately::ask(projects, |folder| {
        Some((
            drivers::inspect(folder),
            tools::wanted_zephyr(folder),
            tools::lock::read(folder).ok().flatten(),
        ))
    });
    let with_projects = |package: tools::Package| {
        let has = |drivers: &Drivers| {
            let is_it = drivers.name() == package.name && drivers.version == package.version;
            is_it && package.managed
        };
        let needs_it = |drivers: &Option<Drivers>, zephyr: &Option<String>| match package.is_cube()
        {
            true => drivers.as_ref().is_some_and(has),
            false => zephyr.as_ref() == Some(&package.id),
        };
        let projects = needs.iter();
        let projects = projects
            .filter(|(_, (drivers, zephyr, lock))| {
                needs_it(drivers, zephyr)
                    || (package.managed
                        && lock.as_ref().is_some_and(|lock| lock.requires(&package.id)))
            })
            .map(|(folder, _)| folder.clone())
            .collect();
        Installed { package, projects }
    };
    packages.into_iter().map(with_projects).collect()
}

/// Adds the sizes of some packages. Those of SDKs take some seconds.
pub fn measure(list: &mut [Installed], is_wanted: impl Fn(&tools::Package) -> bool) {
    let packages = list.iter_mut().map(|one| &mut one.package);
    tools::measure(packages.filter(|package| is_wanted(package)));
}

/// `2.5 GB` or `18 MB`.
pub fn size_name(bytes: u64) -> String {
    match bytes {
        1_000_000_000.. => format!("{:.1} GB", bytes as f64 / 1e9),
        _ => format!("{} MB", bytes.div_ceil(1_000_000)),
    }
}

pub use tools::archives::catalog as archive_catalog;
