//! What users download. Only macOS until now.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use crate::{app, licences};

/// A certificate "Developer ID Application" in the keychain, by its name or
/// SHA-1. Without it, the package is only for this computer.
const IDENTITY: &str = "BLINKWRIGHT_SIGN_IDENTITY";
/// What `xcrun notarytool store-credentials` keeps in the keychain.
const PROFILE: &str = "BLINKWRIGHT_NOTARY_PROFILE";
/// The file of the keychain with this profile, if it is not the usual one.
const KEYCHAIN: &str = "BLINKWRIGHT_NOTARY_KEYCHAIN";
/// The programs are in `target/release` already.
const BUILT: &str = "--built";

pub fn run(root: &Path, option: Option<&str>) -> Result<String, String> {
    if option.is_some_and(|option| option != BUILT) {
        return Err(format!("usage: cargo xtask package [{BUILT}]"));
    }
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return Err("Packages can be made only on a Mac with Apple Silicon until now.".into());
    }
    let (identity, profile) = (env::var(IDENTITY).ok(), env::var(PROFILE).ok());
    if profile.is_some() && identity.is_none() {
        return Err(format!(
            "Apple checks only signed packages. Set {IDENTITY} too."
        ));
    }
    let target = app::target(root);
    if option.is_none() {
        app::build(root, &["--release"])?;
    }

    let folder = target.join("package");
    if folder.exists() {
        fs::remove_dir_all(&folder).map_err(|error| error.to_string())?;
    }
    let content = folder.join("content");
    let app = content.join(format!("{}.app", app::NAME));
    let licences = licences::text(root, "aarch64-apple-darwin")?;
    app::assemble(&app, &target.join("release"), root)
        .and_then(|()| fs::write(app.join("Contents/Resources/Licenses.txt"), licences))
        .map_err(|error| error.to_string())?;
    sign_app(&app, root, identity.as_deref())?;

    let image = make_image(&folder, &content)?;
    if let Some(identity) = &identity {
        let options = ["--force", "--timestamp", "--sign", identity];
        execute("codesign", &options, &[&image])?;
    }
    if let Some(profile) = &profile {
        let mut options = vec!["notarytool", "submit", "--wait"];
        options.extend(["--keychain-profile", profile]);
        let keychain = env::var(KEYCHAIN).ok();
        if let Some(keychain) = &keychain {
            options.extend(["--keychain", keychain]);
        }
        execute("xcrun", &options, &[&image])?;
        // Fails if Apple refused it.
        execute("xcrun", &["stapler", "staple"], &[&image])?;
    }
    let state = match (identity, profile) {
        (None, _) => "not signed, only for this computer",
        (_, None) => "signed, but not checked by Apple",
        _ => "signed and checked by Apple",
    };
    Ok(format!("{} ({state})", image.display()))
}

/// From the inside to the outside, as Apple asks for it.
fn sign_app(app: &Path, root: &Path, identity: Option<&str>) -> Result<(), String> {
    let rights = root.join("assets/macos/blinkwright.entitlements");
    let command_line = app.join(app::HELPERS).join("blinkwright");
    let parts = [
        (command_line.as_path(), "com.blinkwright.cli"),
        (app, "com.blinkwright.app"),
    ];
    for (path, name) in parts {
        let mut options = vec!["--force", "--options", "runtime", "--identifier", name];
        match identity {
            Some(identity) => options.extend(["--timestamp", "--sign", identity]),
            None => options.extend(["--sign", "-"]),
        }
        options.push("--entitlements");
        execute("codesign", &options, &[&rights, path])?;
    }
    execute("codesign", &["--verify", "--strict", "--deep"], &[app])
}

fn make_image(folder: &Path, content: &Path) -> Result<PathBuf, String> {
    #[cfg(unix)]
    std::os::unix::fs::symlink("/Applications", content.join("Applications"))
        .map_err(|error| error.to_string())?;
    // Without the version, so that one address always gets the newest.
    let image = folder.join(format!("{}-macos-arm64.dmg", app::NAME));
    let options = ["create", "-quiet", "-fs", "HFS+", "-format", "ULFO"];
    let options = [&options[..], &["-volname", app::NAME, "-srcfolder"]].concat();
    execute("hdiutil", &options, &[content, &image])?;
    Ok(image)
}

fn execute(program: &str, options: &[&str], paths: &[&Path]) -> Result<(), String> {
    println!("> {program} {}", options.first().unwrap_or(&""));
    match Command::new(program).args(options).args(paths).status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{program} failed ({status})")),
        Err(error) => Err(format!("cannot start {program}: {error}")),
    }
}
