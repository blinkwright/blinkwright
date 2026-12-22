//! The devicetree of a Zephyr project: the devices of the chip and the board,
//! their pins and settings. Zephyr's own library reads it and tries changes, so
//! what it accepts here is accepted by the build. Changes go into an overlay.

mod overlay;

use std::{
    fs,
    path::{Path, PathBuf},
};

use api::{Device, DeviceChange, DeviceTree};
use project::{Project, System};
use serde::{Deserialize, Serialize};

use crate::{
    Error, Result,
    config::{broken, build_folder, command, is_inside, script, shown},
    error,
};
use overlay::Edit;

const SCRIPT: &str = include_str!("read.py");
const USUAL: &str = "app.overlay";

#[derive(Serialize)]
struct Ask<'a> {
    library: PathBuf,
    build: PathBuf,
    /// Relative paths of the last build begin here.
    source: &'a Path,
    folder: &'a Path,
    changes: &'a [DeviceChange],
    /// The files changed after the build, so its result cannot be used.
    outdated: bool,
    overlay: &'a Path,
    compiler: String,
}

#[derive(Deserialize)]
struct Answer {
    board: String,
    devices: Vec<Device>,
    warnings: Vec<String>,
    problems: Vec<String>,
    edits: Vec<Edit>,
}

/// What to do, on a thread of its own.
pub(crate) struct Job {
    pub folder: PathBuf,
    pub project: Project,
    pub changes: Vec<DeviceChange>,
    pub saves: bool,
}

impl Job {
    /// Reads the devices as they are with the changes, and saves these if asked.
    pub fn run(&self) -> Result<DeviceTree> {
        if project::system(&self.folder) != System::Zephyr {
            return error("only projects of Zephyr have a devicetree");
        }
        let build = build_folder(&self.folder, &self.project)?;
        let menu = command::read(&build)?;
        let scripts = menu.library.as_deref().and_then(Path::parent);
        let library = scripts.map(|scripts| scripts.join("dts/python-devicetree/src"));
        let Some(library) = library.filter(|folder| folder.is_dir()) else {
            return error("Zephyr's library for the devicetree was not found. Build the project");
        };
        let build = build.join("zephyr");
        let used = overlays(&build, &self.folder);
        let place = place(&self.folder, &used, &self.project.target.board);
        // An overlay that is new was not part of the build.
        let is_new = used.is_empty() && place.is_file();
        let outdated = is_new || is_outdated(&build, &self.folder);
        let ask = Ask {
            library,
            source: &self.folder,
            folder: &self.folder,
            changes: &self.changes,
            compiler: compiler(&build),
            build: build.clone(),
            outdated,
            overlay: &place,
        };
        let answer: Answer = script::run(&menu.python, SCRIPT, &ask, &build)
            .map_err(|why| Error(format!("the devicetree cannot be read: {why}")))?;
        if self.saves {
            if let Some(problem) = answer.problems.first() {
                return error(problem.clone());
            }
            self.save(&answer.edits, &place)?;
        }
        Ok(DeviceTree {
            board: answer.board,
            file: shown(&self.folder, &place),
            outdated,
            devices: answer.devices,
            warnings: answer.warnings,
            problems: answer.problems,
        })
    }

    fn save(&self, edits: &[Edit], place: &Path) -> Result<()> {
        if !is_inside(&self.folder, place) {
            return error(format!(
                "the overlay {} is outside of the project. Change it there",
                place.display()
            ));
        }
        let mut text = match fs::read_to_string(place) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(broken(place, &error)),
        };
        for edit in edits {
            text = overlay::apply(&text, edit, place);
        }
        storage::replace(place, text).map_err(|e| broken(place, &e))
    }
}

/// Its preprocessor also reads the devicetree.
fn compiler(build: &Path) -> String {
    let cache = build.parent().map(|build| build.join("CMakeCache.txt"));
    let cache = cache.and_then(|file| fs::read_to_string(file).ok());
    let cache = cache.unwrap_or_default();
    let mut lines = cache.lines();
    let line = lines.find(|line| line.starts_with("CMAKE_C_COMPILER:"));
    let value = line.and_then(|line| line.split_once('='));
    value.map_or("", |(_, path)| path.trim()).to_owned()
}

/// All files that the last build read for its devicetree.
fn sources(build: &Path) -> Vec<PathBuf> {
    let text = fs::read_to_string(build.join("zephyr.dts.d")).unwrap_or_default();
    // A rule for `make`: a target, then files, with `\` before line ends and
    // before spaces in names.
    let text = text.replace("\\\r\n", " ").replace("\\\n", " ");
    let text = text.replace("\\ ", "\0");
    let files = text.split_once(": ").map_or("", |(_, files)| files);
    let files = files.split_whitespace();
    files.map(|file| file.replace('\0', " ").into()).collect()
}

/// The overlays of the last build. The last one counts most.
fn overlays(build: &Path, source: &Path) -> Vec<PathBuf> {
    let files = sources(build).into_iter();
    let files = files.filter(|file| file.extension().is_some_and(|end| end == "overlay"));
    files.map(|file| source.join(file)).collect()
}

/// Zephyr takes `app.overlay` only if there is none for the board.
fn place(folder: &Path, used: &[PathBuf], board: &str) -> PathBuf {
    let of_board = folder.join("boards").join(board_overlay(board));
    let new = if of_board.is_file() {
        of_board
    } else {
        folder.join(USUAL)
    };
    used.last().cloned().unwrap_or(new)
}

/// `nrf5340dk@2.0.0/nrf5340/cpuapp` is `nrf5340dk_nrf5340_cpuapp.overlay`.
fn board_overlay(board: &str) -> String {
    let (name, rest) = board.split_once('/').unwrap_or((board, ""));
    let name = name.split('@').next().unwrap_or(name);
    let mut parts = vec![name];
    parts.extend(rest.split('/').filter(|part| !part.is_empty()));
    format!("{}.overlay", parts.join("_"))
}

/// Whether a file was changed or removed after the last build.
fn is_outdated(build: &Path, source: &Path) -> bool {
    let time = |file: &Path| file.metadata().and_then(|data| data.modified()).ok();
    let Some(built) = time(&build.join("zephyr.dts.pre")) else {
        return true;
    };
    let mut files = sources(build).into_iter();
    files.any(|file| time(&source.join(file)).is_none_or(|time| time > built))
}

/// Zephyr looks for overlays only in a new build folder, and ignores one that
/// is added later without a word. If its memory has none, it looks again.
pub(crate) fn notice_overlay(folder: &Path, project: &Project) {
    let Ok(build) = build_folder(folder, project) else {
        return;
    };
    let of_board = folder
        .join("boards")
        .join(board_overlay(&project.target.board));
    if !folder.join(USUAL).is_file() && !of_board.is_file() {
        return;
    }
    let cache = build.join("CMakeCache.txt");
    let Ok(text) = fs::read_to_string(&cache) else {
        return;
    };
    if let Some(text) = without_empty(&text) {
        // If this fails, the build is as it would be without us.
        storage::replace(&cache, text).ok();
    }
}

/// The comment above goes too. CMake refuses one without an entry.
fn without_empty(cache: &str) -> Option<String> {
    let lines: Vec<_> = cache.split_inclusive('\n').collect();
    let is_empty = |line: &&str| line.trim_end() == "DTC_OVERLAY_FILE:STRING=";
    let place = lines.iter().position(is_empty)?;
    let comments = lines[..place].iter().rev();
    let comments = comments.take_while(|line| line.starts_with("//")).count();
    let (before, after) = (&lines[..place - comments], &lines[place + 1..]);
    Some([before, after].concat().concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(changes: &[(&str, &str, &str)]) -> Option<DeviceTree> {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/zephyr");
        let folder = dunce::canonicalize(folder).unwrap();
        if !folder.join("build/zephyr/edt.pickle").is_file() {
            eprintln!("skipped: zephyr was not built");
            return None;
        }
        let change = |(device, property, value): &(&str, &str, &str)| DeviceChange {
            device: (*device).into(),
            property: (*property).into(),
            value: (*value).into(),
        };
        let job = Job {
            project: Project::load(&folder).unwrap(),
            folder,
            changes: changes.iter().map(change).collect(),
            saves: false,
        };
        Some(job.run().unwrap())
    }

    fn find<'a>(tree: &'a DeviceTree, name: &str) -> &'a Device {
        tree.devices.iter().find(|one| one.name == name).unwrap()
    }

    #[test]
    fn tries_changes_of_a_devicetree() {
        let Some(old) = read(&[]) else { return };
        let uart = find(&old, "uart0");
        assert!(uart.on && uart.uses.contains(&"console".to_owned()));
        assert_eq!(uart.group, "Communication");
        assert_eq!(uart.address, Some(0x4000_4000));
        let speed = |tree: &DeviceTree| {
            let mut all = find(tree, "uart0").properties.iter();
            all.find(|p| p.name == "current-speed").unwrap().clone()
        };
        assert_eq!(speed(&old).value, "115200");

        let new = read(&[("uart0", "current-speed", "9600")]).unwrap();
        assert_eq!(
            (speed(&new).value.as_str(), new.problems.len()),
            ("9600", 0)
        );
        let off = read(&[("uart1", "status", "disabled")]).unwrap();
        assert!(!find(&off, "uart1").on);

        let wrong = [
            ("uart9", "status", "okay"),
            ("uart0", "parity", "seven"),
            ("uart0", "current-speed", "1; }; / {"),
            ("uart0", "nothing", "1"),
        ];
        for change in wrong {
            assert_eq!(read(&[change]).unwrap().problems.len(), 1, "{change:?}");
        }
    }

    /// Without a build between them, which would not know the overlay.
    #[cfg(unix)]
    #[test]
    fn saves_changes_one_after_the_other() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/zephyr");
        let source = dunce::canonicalize(source).unwrap();
        if !source.join("build/zephyr/edt.pickle").is_file() {
            eprintln!("skipped: zephyr was not built");
            return;
        }
        let name = format!("blinkwright-overlay-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        for file in ["CMakeLists.txt", "blinkwright.toml"] {
            fs::copy(source.join(file), folder.join(file)).unwrap();
        }
        std::os::unix::fs::symlink(source.join("build"), folder.join("build")).ok();
        let run = |property: &str, value: &str| {
            let change = DeviceChange {
                device: "uart0".into(),
                property: property.into(),
                value: value.into(),
            };
            let job = Job {
                project: Project::load(&folder).unwrap(),
                folder: folder.clone(),
                changes: vec![change],
                saves: true,
            };
            job.run()
        };
        assert!(!run("current-speed", "9600").unwrap().devices.is_empty());
        let second = run("parity", "odd").unwrap();
        run("current-speed", "4800").unwrap();
        let text = fs::read_to_string(folder.join(USUAL)).unwrap();
        fs::write(folder.join(USUAL), "&uart7 { };\n").unwrap();
        let broken = run("parity", "odd");
        fs::remove_dir_all(&folder).unwrap();

        assert!(second.outdated);
        let speed = find(&second, "uart0").properties.iter();
        let speed = speed.clone().find(|p| p.name == "current-speed").unwrap();
        assert!(speed.own && speed.value == "9600");
        assert_eq!(
            text,
            "&uart0 {\n\tcurrent-speed = <4800>;\n\tparity = \"odd\";\n};\n"
        );
        assert!(broken.unwrap_err().to_string().contains("uart7"));
    }

    #[test]
    fn names_the_overlay_of_a_board() {
        assert_eq!(
            board_overlay("nrf5340dk@2.0.0/nrf5340/cpuapp"),
            "nrf5340dk_nrf5340_cpuapp.overlay"
        );
        assert_eq!(board_overlay("nucleo_f401re"), "nucleo_f401re.overlay");
    }

    #[test]
    fn makes_zephyr_look_for_a_new_overlay() {
        let cache = "//One\nA:STRING=1\n\n//Files\n// of the user\nDTC_OVERLAY_FILE:STRING=\n\nB:STRING=2\n";
        // CMake cannot read a comment without its entry.
        let wanted = "//One\nA:STRING=1\n\n\nB:STRING=2\n";
        assert_eq!(without_empty(cache).as_deref(), Some(wanted));
        assert_eq!(without_empty("DTC_OVERLAY_FILE:STRING=/a.overlay\n"), None);
    }
}
