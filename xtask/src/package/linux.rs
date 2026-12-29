//! The package for Debian and Ubuntu.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use super::{Made, execute};
use crate::{app, licences};

/// The window tells its name to the desktop, which finds the icon with it.
/// `apps/gui/src/windows.rs` has the same.
const IDENTITY: &str = "com.blinkwright.app";
const PROGRAMS: [&str; 2] = [app::WINDOW, app::COMMAND_LINE];
/// The window opens these only while it runs, so `dpkg-shlibdeps` does not see
/// them. Without any font, it does not start.
const LOADED: [&str; 6] = [
    "fonts-dejavu-core",
    "libvulkan1",
    "libwayland-client0",
    "libwayland-cursor0",
    "libxkbcommon0",
    "libxkbcommon-x11-0",
];
/// The driver of the graphics card, the dialogs for files, and Git.
const RECOMMENDED: &str = "mesa-vulkan-drivers | vulkan-icd, xdg-desktop-portal, git";
/// The rules for debug probes work at once, not only after the next start.
const AFTER: &str = "\
#!/bin/sh
set -e
if [ -d /run/udev ] && command -v udevadm > /dev/null; then
    udevadm control --reload-rules || true
    udevadm trigger || true
fi
";

/// One processor has a name in our packages, in Debian and in Rust.
struct Processor {
    package: &'static str,
    debian: &'static str,
    target: &'static str,
}

const PROCESSOR: Processor = match env::consts::ARCH.as_bytes() {
    b"aarch64" => Processor {
        package: "arm64",
        debian: "arm64",
        target: "aarch64-unknown-linux-gnu",
    },
    _ => Processor {
        package: "x64",
        debian: "amd64",
        target: "x86_64-unknown-linux-gnu",
    },
};

pub fn make(root: &Path, built: &Path, folder: &Path) -> Result<Made, String> {
    let content = folder.join("content");
    let licences = licences::text(root, PROCESSOR.target)?;
    fill(&content, built, root, &licences).map_err(|error| error.to_string())?;
    for program in PROGRAMS {
        execute(
            "strip",
            &["--strip-unneeded"],
            &[&content.join("usr/bin").join(program)],
        )?;
    }
    let libraries = libraries(folder, &content)?;
    let size = size(&content).map_err(|error| error.to_string())?;
    let size = size.div_ceil(1024);
    describe(&content, &control(&libraries, size)).map_err(|error| error.to_string())?;
    let package = folder.join(format!("{}-linux-{}.deb", app::NAME, PROCESSOR.package));
    let options = ["--root-owner-group", "-Zxz", "--build"];
    execute("dpkg-deb", &options, &[&content, &package])?;
    Ok((package, "Linux packages have no signature"))
}

/// Everything that is installed.
fn fill(content: &Path, built: &Path, root: &Path, licences: &str) -> io::Result<()> {
    let desktop = format!("usr/share/applications/{IDENTITY}.desktop");
    let icons = "usr/share/icons/hicolor";
    let copies = [
        (built.join(PROGRAMS[0]), "usr/bin/blinkwright-gui".into()),
        (built.join(PROGRAMS[1]), "usr/bin/blinkwright".into()),
        (
            root.join("assets/linux/app-icon-512.png"),
            format!("{icons}/512x512/apps/{IDENTITY}.png"),
        ),
        (
            root.join("assets/brand/app-icon-ui.png"),
            format!("{icons}/128x128/apps/{IDENTITY}.png"),
        ),
        (
            root.join("assets/linux/70-blinkwright-probes.rules"),
            // Where `crates/tools/src/linux.rs` looks for them.
            "usr/lib/udev/rules.d/70-blinkwright-probes.rules".into(),
        ),
    ];
    for (from, to) in copies {
        let to = place(content, &to)?;
        fs::copy(from, &to)?;
        allow(&to, to.parent().is_some_and(|at| at.ends_with("bin")))?;
    }
    for (text, to) in [
        (&*entry(), &*desktop),
        (licences, "usr/share/doc/blinkwright/copyright"),
    ] {
        let to = place(content, to)?;
        fs::write(&to, text)?;
        allow(&to, false)?;
    }
    Ok(())
}

/// In bytes, of all files in it.
fn size(folder: &Path) -> io::Result<u64> {
    let mut sum = 0;
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.metadata()?;
        sum += if kind.is_dir() {
            size(&entry.path())?
        } else {
            kind.len()
        };
    }
    Ok(sum)
}

/// What the installation itself needs.
fn describe(content: &Path, control: &str) -> io::Result<()> {
    for (name, text) in [("control", control), ("postinst", AFTER), ("postrm", AFTER)] {
        let to = place(content, &format!("DEBIAN/{name}"))?;
        fs::write(&to, text)?;
        allow(&to, name != "control")?;
    }
    Ok(())
}

fn place(content: &Path, path: &str) -> io::Result<PathBuf> {
    let path = content.join(path);
    fs::create_dir_all(path.parent().unwrap())?;
    Ok(path)
}

/// Not what the computer that makes the package happens to allow.
fn allow(path: &Path, starts: bool) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = if starts { 0o755 } else { 0o644 };
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = (path, starts);
    Ok(())
}

/// The packages with the libraries that the programs are linked to.
fn libraries(folder: &Path, content: &Path) -> Result<String, String> {
    // The program refuses to work without a source package.
    let source = folder.join("source");
    let write = || {
        fs::create_dir_all(source.join("debian"))?;
        fs::write(source.join("debian/control"), "Source: blinkwright\n")
    };
    write().map_err(|error| error.to_string())?;
    let content = std::path::absolute(content).map_err(|error| error.to_string())?;
    let output = Command::new("dpkg-shlibdeps")
        .current_dir(&source)
        .arg("-O")
        .args(PROGRAMS.map(|program| content.join("usr/bin").join(program)))
        .output()
        .map_err(|error| format!("cannot start dpkg-shlibdeps (package dpkg-dev): {error}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let list = text.trim().strip_prefix("shlibs:Depends=");
    match list.filter(|_| output.status.success()) {
        Some(list) => Ok(list.to_owned()),
        None => Err(String::from_utf8_lossy(&output.stderr).into_owned()),
    }
}

fn control(libraries: &str, size: u64) -> String {
    let version = env!("CARGO_PKG_VERSION");
    let architecture = PROCESSOR.debian;
    let mut needs: Vec<&str> = libraries.split(", ").collect();
    for name in LOADED {
        if !needs
            .iter()
            .any(|need| need.split(' ').next() == Some(name))
        {
            needs.push(name);
        }
    }
    let needs = needs.join(", ");
    format!(
        "\
Package: blinkwright
Version: {version}
Architecture: {architecture}
Maintainer: Blinkwright <noreply@blinkwright.com>
Installed-Size: {size}
Depends: {needs}
Recommends: {RECOMMENDED}
Section: devel
Priority: optional
Homepage: https://www.blinkwright.com
Description: IDE for microcontroller firmware
 Edit, build and debug firmware for STM32, Nordic nRF, ESP32 and Raspberry Pi
 Pico, in a window, on the command line and with AI assistants.
"
    )
}

fn entry() -> String {
    format!(
        "\
[Desktop Entry]
Type=Application
Name={}
GenericName=Firmware IDE
Comment=Edit, build and debug firmware for microcontrollers
Exec={} %f
Icon={IDENTITY}
Terminal=false
Categories=Development;IDE;Debugger;Electronics;
Keywords=embedded;firmware;STM32;nRF;ESP32;Pico;
MimeType=inode/directory;
StartupWMClass={IDENTITY}
",
        app::NAME,
        app::WINDOW
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_package_has_all_that_the_desktop_needs() {
        let folder = std::env::temp_dir().join(format!("blinkwright-deb-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        for program in PROGRAMS {
            fs::write(folder.join(program), "program").unwrap();
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let content = folder.join("content");
        fill(&content, &folder, root, "texts").unwrap();
        assert!(size(&content).unwrap() > 20_000, "with the icons");
        describe(&content, &control("libc6 (>= 2.39)", 9)).unwrap();
        let read = |path: &str| fs::read_to_string(content.join(path)).unwrap();
        for program in PROGRAMS {
            assert_eq!(read(&format!("usr/bin/{program}")), "program");
        }
        assert_eq!(read("usr/share/doc/blinkwright/copyright"), "texts");
        let entry = read("usr/share/applications/com.blinkwright.app.desktop");
        assert!(entry.contains("\nExec=blinkwright-gui %f\n"));
        assert!(entry.contains("\nIcon=com.blinkwright.app\n"));
        let icon = "usr/share/icons/hicolor/512x512/apps/com.blinkwright.app.png";
        assert!(content.join(icon).is_file());
        let window = fs::read_to_string(root.join("apps/gui/src/windows.rs")).unwrap();
        assert!(window.contains(&format!("app_id: Some(\"{IDENTITY}\"")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |path| {
                fs::metadata(content.join(path))
                    .unwrap()
                    .permissions()
                    .mode()
            };
            assert_eq!(mode("usr/bin/blinkwright") & 0o777, 0o755);
            assert_eq!(mode("DEBIAN/postinst") & 0o777, 0o755);
            assert_eq!(mode(icon) & 0o777, 0o644);
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn names_each_library_once() {
        let text = control("libc6 (>= 2.39), libxkbcommon0 (>= 0.5.0)", 9);
        let needs = text
            .lines()
            .find(|line| line.starts_with("Depends:"))
            .unwrap();
        assert_eq!(needs.matches("libxkbcommon0").count(), 1);
        assert!(needs.contains("libxkbcommon0 (>= 0.5.0)") && needs.contains(", libvulkan1"));
        assert!(text.ends_with(".\n"), "dpkg wants a last line that ends");
    }
}
