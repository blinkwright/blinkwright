//! A local macOS development bundle, with the project's icon and identity.
use std::{env, fs, path::Path, process::Command};

/// What Cargo builds.
const BUILT: &str = "blinkwright-gui";
/// Of the app and of the program in it.
const NAME: &str = "Blinkwright";

pub fn run(root: &Path) -> Result<String, String> {
    if !cfg!(target_os = "macos") {
        return Err("The local .app bundle is for macOS.".into());
    }
    let target =
        env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), |path| root.join(path));
    let build = Command::new("cargo")
        .current_dir(root)
        .args(["build", "--locked", "-p", "gui"])
        .status()
        .map_err(|error| error.to_string())?;
    if !build.success() {
        return Err("Build the GUI successfully before creating its app bundle.".into());
    }
    let app = target.join(format!("{NAME}.app"));
    assemble(
        &app,
        &target.join("debug").join(BUILT),
        &root.join("assets/brand/app-icon.icns"),
    )
    .map_err(|error| error.to_string())?;
    Ok(format!("Local development app: {}", app.display()))
}

fn assemble(app: &Path, executable: &Path, icon: &Path) -> std::io::Result<()> {
    let contents = app.join("Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    fs::create_dir_all(&macos)?;
    fs::create_dir_all(&resources)?;
    // macOS kills all that starts from a program that was overwritten while it
    // ran. A new file beside it, which then takes its name, is safe.
    let new = macos.join(format!("{NAME}.new"));
    fs::copy(executable, &new)?;
    fs::rename(&new, macos.join(NAME))?;
    fs::copy(icon, resources.join("app-icon.icns"))?;
    fs::write(contents.join("Info.plist"), plist())?;
    Ok(())
}

fn plist() -> String {
    let version = env!("CARGO_PKG_VERSION");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>{NAME}</string>
    <key>CFBundleDisplayName</key><string>{NAME}</string>
    <key>CFBundleIdentifier</key><string>org.blinkwright.ide</string>
    <key>CFBundleExecutable</key><string>{NAME}</string>
    <key>CFBundleIconFile</key><string>app-icon.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>{version}</string>
    <key>CFBundleVersion</key><string>{version}</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key><string>Folder</string>
            <key>CFBundleTypeRole</key><string>Editor</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key><array><string>public.folder</string></array>
        </dict>
    </array>
</dict>
</plist>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn development_bundle_contains_the_executable_and_icon() {
        let root = env::temp_dir().join(format!("blinkwright-bundle-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let executable = root.join("exe");
        let icon = root.join("icon");
        fs::write(&executable, "executable").unwrap();
        fs::write(&icon, "icon").unwrap();
        let app = root.join("Blinkwright.app");
        assemble(&app, &executable, &icon).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let program = app.join("Contents/MacOS").join(NAME);
            let running = fs::File::open(&program).unwrap();
            assemble(&app, &executable, &icon).unwrap();
            let new = fs::metadata(&program).unwrap().ino();
            assert_ne!(
                running.metadata().unwrap().ino(),
                new,
                "a running app stays whole"
            );
        }
        assert_eq!(
            fs::read(app.join("Contents/MacOS").join(NAME)).unwrap(),
            b"executable"
        );
        assert_eq!(
            fs::read(app.join("Contents/Resources/app-icon.icns")).unwrap(),
            b"icon"
        );
        let info = fs::read_to_string(app.join("Contents/Info.plist")).unwrap();
        assert!(info.contains("<key>CFBundleIconFile</key><string>app-icon.icns</string>"));
        assert!(info.contains("<string>Blinkwright</string>"));
        fs::remove_dir_all(root).unwrap();
    }
}
