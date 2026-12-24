//! The installer for Windows, made with Inno Setup.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use super::{Made, execute};
use crate::{app, licences};

const MAKER: &str = "ISCC.exe";
/// Where Inno Setup installs itself, for all users or for one.
const PLACES: [(&str, &str); 2] = [
    ("ProgramFiles(x86)", "Inno Setup 6"),
    ("LOCALAPPDATA", "Programs/Inno Setup 6"),
];

pub fn make(root: &Path, built: &Path, folder: &Path) -> Result<Made, String> {
    let maker = maker().ok_or(
        "Inno Setup 6 is missing. Install it with `winget install JRSoftware.InnoSetup`, \
         and try again.",
    )?;
    let texts = folder.join("Licenses.txt");
    let licences = licences::text(root, "x86_64-pc-windows-msvc")?;
    // For the editor of older versions of Windows.
    fs::write(&texts, licences.replace('\n', "\r\n")).map_err(|error| error.to_string())?;
    let path = |path: &Path| {
        let path = std::path::absolute(path).map_err(|error| error.to_string())?;
        Ok::<_, String>(path.display().to_string())
    };
    let options = [
        "/Qp".into(),
        format!("/DVersion={}", env!("CARGO_PKG_VERSION")),
        format!("/DRoot={}", path(root)?),
        format!("/DBuilt={}", path(built)?),
        format!("/DLicences={}", path(&texts)?),
        format!("/O{}", path(folder)?),
    ];
    let options: Vec<&str> = options.iter().map(String::as_str).collect();
    let script = root.join("assets/windows/installer.iss");
    execute(&maker.display().to_string(), &options, &[&script])?;
    let package = folder.join(format!("{}-windows-x64.exe", app::NAME));
    Ok((package, "not signed, so Windows warns before it starts"))
}

fn maker() -> Option<PathBuf> {
    let places = PLACES.iter().filter_map(|(variable, folder)| {
        let base = env::var_os(variable)?;
        Some(Path::new(&base).join(folder).join(MAKER))
    });
    places.into_iter().find(|path| path.is_file())
}
