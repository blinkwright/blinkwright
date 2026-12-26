//! The macOS app, with the project's icon and identity.
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

/// What Cargo builds.
pub const WINDOW: &str = "blinkwright-gui";
pub const COMMAND_LINE: &str = "blinkwright";
/// Of the app and of the program in it.
pub const NAME: &str = "Blinkwright";
/// `crates/terminal` looks for the command line here. It cannot stand beside
/// the window: for macOS, both have the same name.
pub const HELPERS: &str = "Contents/Helpers";

pub fn run(root: &Path) -> Result<String, String> {
    if !cfg!(target_os = "macos") {
        return Err("The local .app bundle is for macOS.".into());
    }
    let target = target(root);
    build(root, &[])?;
    let app = target.join(format!("{NAME}.app"));
    assemble(&app, &target.join("debug"), root).map_err(|error| error.to_string())?;
    Ok(format!("Local development app: {}", app.display()))
}

pub fn target(root: &Path) -> PathBuf {
    env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), |path| root.join(path))
}

pub fn build(root: &Path, options: &[&str]) -> Result<(), String> {
    let build = Command::new("cargo")
        .current_dir(root)
        .args(["build", "--locked", "-p", "gui", "-p", "cli"])
        .args(options)
        .status()
        .map_err(|error| error.to_string())?;
    if !build.success() {
        return Err("Build the programs successfully before creating the app.".into());
    }
    Ok(())
}

/// Puts the programs in the folder `built` into an app.
pub fn assemble(app: &Path, built: &Path, root: &Path) -> std::io::Result<()> {
    let contents = app.join("Contents");
    let resources = contents.join("Resources");
    fs::create_dir_all(&resources)?;
    place(&built.join(WINDOW), &contents.join("MacOS"), NAME)?;
    place(&built.join(COMMAND_LINE), &app.join(HELPERS), COMMAND_LINE)?;
    let icon = root.join("assets/brand/app-icon.icns");
    fs::copy(icon, resources.join("app-icon.icns"))?;
    fs::write(contents.join("Info.plist"), plist())?;
    Ok(())
}

/// macOS kills all that starts from a program that was overwritten while it
/// ran. A new file beside it, which then takes its name, is safe.
fn place(program: &Path, folder: &Path, name: &str) -> std::io::Result<()> {
    fs::create_dir_all(folder)?;
    let new = folder.join(format!("{name}.new"));
    fs::copy(program, &new)?;
    fs::rename(&new, folder.join(name))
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
    <key>CFBundleIdentifier</key><string>com.blinkwright.app</string>
    <key>CFBundleExecutable</key><string>{NAME}</string>
    <key>CFBundleIconFile</key><string>app-icon.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>{version}</string>
    <key>CFBundleVersion</key><string>{version}</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSBluetoothAlwaysUsageDescription</key><string>Blinkwright sends new programs to your devices over Bluetooth.</string>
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
    fn the_app_contains_both_programs_and_the_icon() {
        let root = env::temp_dir().join(format!("blinkwright-bundle-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(WINDOW), "window").unwrap();
        fs::write(root.join(COMMAND_LINE), "command line").unwrap();
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let app = root.join("Blinkwright.app");
        assemble(&app, &root, repository).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let program = app.join("Contents/MacOS").join(NAME);
            let running = fs::File::open(&program).unwrap();
            assemble(&app, &root, repository).unwrap();
            let new = fs::metadata(&program).unwrap().ino();
            assert_ne!(
                running.metadata().unwrap().ino(),
                new,
                "a running app stays whole"
            );
        }
        let read = |path: &str| fs::read_to_string(app.join(path)).unwrap();
        assert_eq!(read("Contents/MacOS/Blinkwright"), "window");
        assert_eq!(read("Contents/Helpers/blinkwright"), "command line");
        assert!(app.join("Contents/Resources/app-icon.icns").is_file());
        let info = fs::read_to_string(app.join("Contents/Info.plist")).unwrap();
        assert!(info.contains("<key>CFBundleIconFile</key><string>app-icon.icns</string>"));
        assert!(info.contains("<string>Blinkwright</string>"));
        fs::remove_dir_all(root).unwrap();
    }
}
