//! The disk image with the app for macOS, signed and checked by Apple.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use super::{Made, execute};
use crate::{app, licences};

/// A certificate "Developer ID Application" in the keychain, by its name or
/// SHA-1. Without it, the package is only for this computer.
const IDENTITY: &str = "BLINKWRIGHT_SIGN_IDENTITY";
/// What `xcrun notarytool store-credentials` keeps in the keychain.
const PROFILE: &str = "BLINKWRIGHT_NOTARY_PROFILE";
/// The file of the keychain with this profile, if it is not the usual one.
const KEYCHAIN: &str = "BLINKWRIGHT_NOTARY_KEYCHAIN";

/// Before the long build.
pub fn check() -> Result<(), String> {
    if env::var(PROFILE).is_ok() && env::var(IDENTITY).is_err() {
        return Err(format!(
            "Apple checks only signed packages. Set {IDENTITY} too."
        ));
    }
    Ok(())
}

pub fn make(root: &Path, built: &Path, folder: &Path) -> Result<Made, String> {
    let (identity, profile) = (env::var(IDENTITY).ok(), env::var(PROFILE).ok());
    let content = folder.join("content");
    let app = content.join(format!("{}.app", app::NAME));
    let licences = licences::text(root, "aarch64-apple-darwin")?;
    app::assemble(&app, built, root)
        .and_then(|()| fs::write(app.join("Contents/Resources/Licenses.txt"), licences))
        .map_err(|error| error.to_string())?;
    sign_app(&app, root, identity.as_deref())?;

    let image = make_image(folder, &content)?;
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
        (None, _) => super::UNSIGNED,
        (_, None) => "signed, but not checked by Apple",
        _ => "signed and checked by Apple",
    };
    Ok((image, state))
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
