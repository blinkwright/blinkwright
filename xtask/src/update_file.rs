//! `update.json`, which tells Blinkwright on the computers of the users about
//! this version. `crates/updates` reads it.

use std::{fs, path::Path};

use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};

const RELEASES: &str = "https://github.com/blinkwright/blinkwright/releases";
/// The names of the packages, and of the systems in Rust.
const SYSTEMS: [(&str, &str); 4] = [
    ("macos-arm64.dmg", "macos-aarch64"),
    ("windows-x64.exe", "windows-x86_64"),
    ("linux-x64.deb", "linux-x86_64"),
    ("linux-arm64.deb", "linux-aarch64"),
];

/// Writes it beside the packages.
pub fn run(folder: Option<&str>) -> Result<String, String> {
    let folder = Path::new(folder.ok_or("usage: cargo xtask update-file <folder of packages>")?);
    let file = folder.join("update.json");
    let text = text(folder, env!("CARGO_PKG_VERSION"))?;
    fs::write(&file, text).map_err(|error| error.to_string())?;
    Ok(format!("{} is written", file.display()))
}

fn text(folder: &Path, version: &str) -> Result<String, String> {
    let mut packages = Map::new();
    for (end, system) in SYSTEMS {
        let name = format!("{}-{end}", crate::app::NAME);
        let package = fs::read(folder.join(&name)).map_err(|error| format!("{name}: {error}"))?;
        let sum = Sha256::digest(&package);
        let sum: String = sum.iter().map(|byte| format!("{byte:02x}")).collect();
        let package = json!({
            "url": format!("{RELEASES}/download/v{version}/{name}"),
            "size": package.len(),
            "sha256": sum,
        });
        packages.insert(system.into(), package);
    }
    let release = json!({
        "version": version,
        "notes": format!("{RELEASES}/tag/v{version}"),
        "packages": Value::Object(packages),
    });
    Ok(format!("{release:#}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_can_read_it() {
        let folder = std::env::temp_dir().join(format!("blinkwright-list-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        for (end, _) in SYSTEMS {
            assert!(text(&folder, "9.0.0").is_err(), "without {end}");
            fs::write(folder.join(format!("Blinkwright-{end}")), "hello").unwrap();
        }
        let release: updates::Release =
            serde_json::from_str(&text(&folder, "9.0.0").unwrap()).unwrap();
        assert!(release.is_newer());
        let package = &release.packages["macos-aarch64"];
        assert_eq!(package.size, 5);
        assert!(package.sha256.starts_with("2cf24dba"));
        assert!(package.url.ends_with("/v9.0.0/Blinkwright-macos-arm64.dmg"));
        for (system, end) in [("linux-x86_64", "x64.deb"), ("linux-aarch64", "arm64.deb")] {
            assert!(release.packages[system].url.ends_with(end));
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
