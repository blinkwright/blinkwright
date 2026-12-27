//! The packages on this computer, with the projects that need them.

use std::path::PathBuf;

use serde::Serialize;
use settings::{History, Settings};

#[derive(Clone, Debug, Serialize)]
pub struct Installed {
    #[serde(flatten)]
    pub package: tools::Package,
    /// Projects opened lately that ask for exactly this version.
    pub projects: Vec<PathBuf>,
}

/// All packages. Their sizes take some seconds, so only if they are wanted.
pub fn list(with_sizes: bool) -> Vec<Installed> {
    let folder = settings::folder();
    let settings = folder.as_ref().map(|folder| folder.join("settings.toml"));
    let settings = settings.and_then(|path| Settings::load(&path).ok());
    let chosen = settings.unwrap_or_default().tools;
    let mut packages = tools::packages(&chosen);
    if with_sizes {
        tools::measure(&mut packages);
    }
    let history = folder.map(|folder| History::load(&folder.join("history.toml")));
    let folders = history.unwrap_or_default().folders;
    let wanted: Vec<_> = folders
        .into_iter()
        .filter_map(|folder| Some((tools::wanted_zephyr(&folder)?, folder)))
        .collect();
    let with_projects = |package: tools::Package| {
        let same = wanted.iter().filter(|(id, _)| *id == package.id);
        let projects = same.map(|(_, folder)| folder.clone()).collect();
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
