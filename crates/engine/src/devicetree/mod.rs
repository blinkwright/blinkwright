//! The devicetree of a Zephyr project: the devices of the chip and the board,
//! their pins and settings. Zephyr's own library reads it and tries changes, so
//! what it accepts here is accepted by the build. Changes go into an overlay.

mod overlay;
mod partitions;

use std::{
    fs,
    path::{Path, PathBuf},
};

use api::{Device, DeviceChange, DeviceTree, NewDevice, Part, PartitionChange, Partitions};
use project::{Project, System};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    Error, Result,
    config::{broken, build_folder, command, is_inside, real, script, shown},
    error,
};
use overlay::Edit;

const SCRIPT: &str = include_str!("read.py");
const USUAL: &str = "app.overlay";
const BOOTLOADER_OVERLAY: &str = "sysbuild/mcuboot.overlay";
/// Stands in the overlay of MCUboot itself, which a file of the project replaces.
const OF_BOOTLOADER: &str =
    "/ {\n\tchosen {\n\t\tzephyr,code-partition = &boot_partition;\n\t};\n};\n";

#[derive(Serialize)]
struct Ask<'a> {
    library: PathBuf,
    build: PathBuf,
    /// Relative paths of the last build begin here.
    source: &'a Path,
    folder: &'a Path,
    additions: &'a [NewDevice],
    changes: &'a [DeviceChange],
    /// Only looks for parts with these words.
    parts: Option<&'a str>,
    /// `known` or `check`, in place of an [`Answer`].
    wants: &'a str,
    compatible: &'a [String],
    /// The files changed after the build, so its result cannot be used.
    outdated: bool,
    overlay: &'a Path,
    compiler: String,
    /// Around the part of an overlay with the partitions.
    marks: [&'a str; 2],
    /// What to try in place of this part. `None` tries what is saved.
    block: Option<&'a str>,
}

/// What the script tells of the partitions.
#[derive(Deserialize)]
struct Divided {
    /// Without the part of Blinkwright.
    base: Vec<partitions::Memory>,
    now: Vec<partitions::Memory>,
    problems: Vec<String>,
    has_program_partition: bool,
    uses_slot: bool,
    by_nordic: bool,
    program: u64,
}

#[derive(Deserialize)]
struct Answer {
    board: String,
    devices: Vec<Device>,
    warnings: Vec<String>,
    problems: Vec<String>,
    /// New devices, as text of the overlay.
    blocks: Vec<String>,
    edits: Vec<Edit>,
    options: Vec<String>,
}

/// What to do, on a thread of its own.
pub(crate) struct Job {
    pub folder: PathBuf,
    pub project: Project,
    pub additions: Vec<NewDevice>,
    pub changes: Vec<DeviceChange>,
    pub saves: bool,
}

impl Job {
    /// Reads the devices as they are with the changes, and saves these if asked.
    pub fn run(&self) -> Result<DeviceTree> {
        let (answer, place, outdated): (Answer, _, _) = self.ask(None)?;
        if self.saves {
            if let Some(problem) = answer.problems.first() {
                return error(problem.clone());
            }
            self.save(&answer, &place)?;
        }
        Ok(DeviceTree {
            board: answer.board,
            file: shown(&self.folder, &place),
            outdated,
            devices: answer.devices,
            warnings: answer.warnings,
            problems: answer.problems,
            options: answer.options,
        })
    }

    pub fn find_parts(&self, words: &str) -> Result<Vec<Part>> {
        self.ask(Some(words)).map(|(parts, ..)| parts)
    }

    pub fn known(&self, compatible: &[String]) -> Result<api::KnownDevices> {
        self.ask_for(None, "known", compatible)
            .map(|(known, ..)| known)
    }

    /// What is wrong in the overlays, as they are saved now.
    pub fn check(&self) -> Result<Vec<api::Problem>> {
        self.ask_for(None, "check", &[])
            .map(|(problems, ..)| problems)
    }

    /// Also gives the overlay, and whether the last build lacks something.
    fn ask<T: DeserializeOwned>(&self, parts: Option<&str>) -> Result<(T, PathBuf, bool)> {
        self.ask_for(parts, "", &[])
    }

    fn ask_for<T: DeserializeOwned>(
        &self,
        parts: Option<&str>,
        wants: &str,
        compatible: &[String],
    ) -> Result<(T, PathBuf, bool)> {
        self.ask_with(parts, wants, compatible, None)
    }

    fn ask_with<T: DeserializeOwned>(
        &self,
        parts: Option<&str>,
        wants: &str,
        compatible: &[String],
        block: Option<&str>,
    ) -> Result<(T, PathBuf, bool)> {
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
        let place = place(&self.folder, &used, &self.project);
        // An overlay that is new was not part of the build.
        let is_new = used.is_empty() && place.is_file();
        let outdated = is_new || is_outdated(&build, &self.folder);
        let ask = Ask {
            library,
            source: &self.folder,
            folder: &self.folder,
            additions: &self.additions,
            changes: &self.changes,
            parts,
            wants,
            compatible,
            compiler: compiler(&build),
            build: build.clone(),
            outdated,
            overlay: &place,
            marks: partitions::MARKS,
            block,
        };
        let answer = script::run(&menu.python, SCRIPT, &ask, &build)
            .map_err(|why| Error(format!("the devicetree cannot be read: {why}")))?;
        Ok((answer, place, outdated))
    }

    /// The partitions as they are with the changes. Saves these if asked.
    pub fn partitions(&self, changes: &[PartitionChange], saves: bool) -> Result<Partitions> {
        let ask = |block: Option<&str>| -> Result<(Divided, PathBuf, bool)> {
            self.ask_with(None, "partitions", &[], block)
        };
        let (old, place, _) = ask(None)?;
        let mut problems = old.problems.clone();
        let mut new = old.now.clone();
        if problems.is_empty() {
            let mut all = changes.iter();
            let failed = all.find_map(|one| partitions::change(&mut new, &old.base, one).err());
            problems.extend(failed);
        }
        if !problems.is_empty() {
            new.clone_from(&old.now);
        }
        // An empty flash also has to tell where the program is.
        let has_program = new
            .iter()
            .any(|one| one.partitions.iter().any(|p| p.name == "slot0_partition"));
        let names_program = has_program && !old.has_program_partition;
        let text = partitions::text(&old.base, &new, names_program);
        if problems.is_empty() && !changes.is_empty() {
            let (tried, ..) = ask(Some(text.as_deref().unwrap_or_default()))?;
            problems.extend(tried.problems);
        }
        let mut warnings = partitions::warnings(&old.now, &new, old.program);
        if old.by_nordic {
            warnings.push(
                "This build takes its partitions from Nordic's Partition Manager and ignores                  these. The option PARTITION_MANAGER in sysbuild.conf switches it off."
                    .into(),
            );
        }
        let bootloader = self.bootloader_overlay();
        if saves {
            if let Some(problem) = problems.first() {
                return error(problem.clone());
            }
            let part = text.as_deref();
            // The one of the program last. If the first fails, nothing is changed.
            if let Some(file) = &bootloader {
                let part = partitions::text(&old.base, &new, false);
                if let Some(folder) = file.parent().filter(|_| part.is_some()) {
                    fs::create_dir_all(folder).map_err(|e| broken(folder, &e))?;
                }
                // Some boards need more, and this file replaces all of it.
                let used = overlay_of_bootloader(&self.folder);
                let used = used.and_then(|file| fs::read_to_string(file).ok());
                let usual = used.as_deref().unwrap_or(OF_BOOTLOADER);
                self.save_partitions(file, part.as_deref(), usual)?;
            }
            self.save_partitions(&place, part, "")?;
        }
        let bootloader_file = bootloader.map(|file| shown(&self.folder, &file));
        Ok(Partitions {
            file: shown(&self.folder, &place),
            bootloader_file: bootloader_file.unwrap_or_default(),
            memories: partitions::shown(&new, &old.base),
            uses_partition: old.uses_slot,
            warnings,
            problems,
        })
    }

    /// MCUboot has a devicetree of its own, which sysbuild changes with this
    /// file. Both have to agree on the partitions.
    fn bootloader_overlay(&self) -> Option<PathBuf> {
        let settings = fs::read_to_string(self.folder.join("sysbuild.conf")).unwrap_or_default();
        let is_wanted = |line: &str| line.trim() == "SB_CONFIG_BOOTLOADER_MCUBOOT=y";
        let is_built = || {
            let build = build_folder(&self.folder, &self.project).ok()?;
            let images = build.parent()?;
            let is_there = images.join("domains.yaml").is_file() && images.join("mcuboot").is_dir();
            is_there.then_some(())
        };
        let is_there = settings.lines().any(is_wanted) || is_built().is_some();
        is_there.then(|| self.folder.join(BOOTLOADER_OVERLAY))
    }

    fn save_partitions(&self, file: &Path, part: Option<&str>, usual: &str) -> Result<()> {
        let old = self.read_overlay(file)?;
        let text = match (&old, part) {
            (None, None) => return Ok(()),
            (old, part) => partitions::replace(old.as_deref().unwrap_or(usual), part),
        };
        if old.as_ref() == Some(&text) {
            return Ok(());
        }
        storage::replace(file, text).map_err(|e| broken(file, &e))
    }

    /// `None` if there is none yet.
    fn read_overlay(&self, place: &Path) -> Result<Option<String>> {
        if !is_inside(&self.folder, place) {
            return error(format!(
                "the overlay {} is outside of the project. Change it there",
                place.display()
            ));
        }
        match fs::read_to_string(place) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(broken(place, &error)),
        }
    }

    fn save(&self, answer: &Answer, place: &Path) -> Result<()> {
        let mut text = self.read_overlay(place)?.unwrap_or_default();
        for block in &answer.blocks {
            text = overlay::append(&text, block);
        }
        for edit in &answer.edits {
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

/// The overlay that keeps changes: the last one of the build wins.
fn place(folder: &Path, used: &[PathBuf], project: &Project) -> PathBuf {
    let new = || {
        let mut usual = usual_overlays(folder, project).into_iter();
        let found = usual.find(|file| file.is_file());
        found.unwrap_or_else(|| folder.join(USUAL))
    };
    used.last().cloned().unwrap_or_else(new)
}

/// Zephyr takes the first of these that is there. Those with the suffix of the
/// profile come first, and `app.overlay` only if there is none for the board.
fn usual_overlays(folder: &Path, project: &Project) -> Vec<PathBuf> {
    let of_board = project::profiles::board_overlay(&project.target.board);
    let suffix = project.profile().map_or("", |profile| &profile.suffix);
    let mut files = Vec::new();
    for file in [folder.join("boards").join(of_board), folder.join(USUAL)] {
        if !suffix.is_empty() {
            let name = file.file_stem().unwrap_or_default().to_string_lossy();
            files.push(file.with_file_name(format!("{name}_{suffix}.overlay")));
        }
        files.push(file);
    }
    files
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

/// Zephyr looks for overlays only in a new build folder. It ignores one that is
/// added later without a word, and fails if one is removed. If its memory does
/// not fit the project, it looks again.
pub(crate) fn notice_overlay(folder: &Path, project: &Project) {
    let Ok(build) = build_folder(folder, project) else {
        return;
    };
    let usual = usual_overlays(folder, project);
    let cache = build.join("CMakeCache.txt");
    let Ok(text) = fs::read_to_string(&cache) else {
        return;
    };
    let Some(known) = text.lines().find_map(|line| line.strip_prefix(ENTRY)) else {
        return;
    };
    let known = known.trim();
    let is_wrong = match known {
        "" => usual.iter().any(|file| file.is_file()),
        // Other files were named by the user, who should hear of a mistake.
        _ => !Path::new(known).exists() && usual.iter().any(|f| real(f) == real(Path::new(known))),
    };
    if is_wrong {
        // If this fails, the build is as it would be without us.
        storage::replace(&cache, without_entry(&text)).ok();
    }
}

/// What MCUboot was built with last.
fn overlay_of_bootloader(folder: &Path) -> Option<PathBuf> {
    let cache =
        fs::read_to_string(tools::output_folder(folder).join("mcuboot/CMakeCache.txt")).ok()?;
    let file = cache.lines().find_map(|line| line.strip_prefix(ENTRY))?;
    Some(file.trim().into())
}

/// All profiles share the overlay of MCUboot, but another board or profile can
/// have other partitions. With those of the wrong one, the chip would not start.
pub(crate) fn match_bootloader(folder: &Path, project: &Project) -> Result<()> {
    let file = folder.join(BOOTLOADER_OVERLAY);
    let Ok(old) = fs::read_to_string(&file) else {
        return Ok(());
    };
    let mut overlays = vec![place(folder, &[], project)];
    let profile = project.profile().into_iter();
    overlays.extend(profile.flat_map(|one| one.overlays.iter().map(|file| folder.join(file))));
    let texts = overlays
        .iter()
        .filter_map(|file| fs::read_to_string(file).ok());
    let mut parts = texts.filter_map(|text| partitions::for_bootloader(&text));
    let part = parts.next_back();
    if part.is_none() && !old.contains(partitions::MARKS[0]) {
        return Ok(());
    }
    let new = partitions::replace(&old, part.as_deref());
    // Line ends of an overlay from another system are no change.
    if new.replace('\r', "") == old.replace('\r', "") {
        return Ok(());
    }
    storage::replace(&file, new).map_err(|e| broken(&file, &e))
}

/// Whether MCUboot was built before the project had an overlay for it. Its
/// build would go on without it. What the user named instead is not touched.
pub(crate) fn bootloader_lacks_overlay(folder: &Path) -> bool {
    let own = folder.join(BOOTLOADER_OVERLAY);
    let used = overlay_of_bootloader(folder);
    let is_usual = |file: PathBuf| {
        let text = file.to_string_lossy().replace('\\', "/");
        text.is_empty() || text.contains("/boot/zephyr/")
    };
    own.is_file() && used.is_some_and(is_usual)
}

const ENTRY: &str = "DTC_OVERLAY_FILE:STRING=";

/// The comment above goes too. CMake refuses one without an entry.
fn without_entry(cache: &str) -> String {
    let lines: Vec<_> = cache.split_inclusive('\n').collect();
    let Some(place) = lines.iter().position(|line| line.starts_with(ENTRY)) else {
        return cache.to_owned();
    };
    let comments = lines[..place].iter().rev();
    let comments = comments.take_while(|line| line.starts_with("//")).count();
    let (before, after) = (&lines[..place - comments], &lines[place + 1..]);
    [before, after].concat().concat()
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
            additions: Vec::new(),
            changes: changes.iter().map(change).collect(),
            saves: false,
        };
        Some(job.run().unwrap())
    }

    fn find<'a>(tree: &'a DeviceTree, name: &str) -> &'a Device {
        tree.devices.iter().find(|one| one.name == name).unwrap()
    }

    #[test]
    fn knows_the_names_and_finds_no_mistake() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/zephyr");
        let folder = dunce::canonicalize(folder).unwrap();
        if !folder.join("build/zephyr/edt.pickle").is_file() {
            eprintln!("skipped: zephyr was not built");
            return;
        }
        let job = Job {
            project: Project::load(&folder).unwrap(),
            folder,
            additions: Vec::new(),
            changes: Vec::new(),
            saves: false,
        };
        let known = job.known(&["gpio-leds".into()]).unwrap();
        assert!(
            known
                .nodes
                .iter()
                .any(|node| node.on && node.labels.contains(&"uart0".into()))
        );
        assert!(
            known
                .names
                .iter()
                .any(|one| one.compatible == "bosch,bme280")
        );
        let lights = known
            .kinds
            .iter()
            .find(|kind| kind.compatible == "gpio-leds");
        let gpios = lights.unwrap().inner.iter().find(|one| one.name == "gpios");
        assert!(gpios.unwrap().required);
        assert!(job.check().unwrap().is_empty());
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

    #[test]
    fn connects_a_new_device() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/zephyr");
        let folder = dunce::canonicalize(folder).unwrap();
        if !folder.join("build/zephyr/edt.pickle").is_file() {
            eprintln!("skipped: zephyr was not built");
            return;
        }
        let job = |address, bus: &str| Job {
            project: Project::load(&folder).unwrap(),
            folder: folder.clone(),
            additions: vec![NewDevice {
                compatible: "bosch,bme280".into(),
                bus: bus.into(),
                address,
                select: String::new(),
                name: String::new(),
                properties: Vec::new(),
            }],
            changes: Vec::new(),
            saves: false,
        };
        let parts = job(0, "").find_parts("bme280").unwrap();
        let spi = parts.iter().find(|part| part.bus == "spi").unwrap();
        assert_eq!(spi.compatible, "bosch,bme280");
        assert_eq!(spi.needs[0].name, "spi-max-frequency");

        let tree = job(0x76, "i2c_shield0").run().unwrap();
        assert_eq!(tree.problems, [""; 0]);
        let sensor = find(&tree, "bme280");
        assert!(sensor.on && find(&tree, "i2c_shield0").on);
        assert_eq!(
            (sensor.address, sensor.group.as_str()),
            (Some(0x76), "Board")
        );
        assert!(tree.options.contains(&"SENSOR".to_owned()));

        for (address, bus) in [(0x176, "i2c_shield0"), (0x76, "uart0"), (0x76, "none")] {
            let tree = job(address, bus).run().unwrap();
            assert_eq!(tree.problems.len(), 1, "{address:#x} on {bus}");
        }
        let mut twice = job(0x76, "i2c_shield0");
        twice.additions.push(twice.additions[0].clone());
        let problems = twice.run().unwrap().problems;
        assert!(problems[0].contains("already"), "{problems:?}");
    }

    /// The overlay after a change of a small devicetree, as if it had been built.
    fn moved(text: &str, change: (&str, &str, &str)) -> Option<String> {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/zephyr");
        let source = dunce::canonicalize(source).unwrap();
        if !source.join("build/zephyr/edt.pickle").is_file() {
            eprintln!("skipped: zephyr was not built");
            return None;
        }
        let name = format!("blinkwright-pins-{}-{}", change.0, std::process::id());
        let folder = std::env::temp_dir().join(name);
        let build = folder.join("build");
        fs::create_dir_all(build.join("zephyr")).unwrap();
        for file in ["CMakeLists.txt", "blinkwright.toml", "build/build.ninja"] {
            fs::copy(source.join(file), folder.join(file)).unwrap();
        }
        fs::write(build.join("zephyr/zephyr.dts.pre"), text).unwrap();
        let menu = command::read(&build).unwrap();
        let scripts = menu.library.as_deref().and_then(Path::parent).unwrap();
        let make = r#"
import json, pickle, sys
scripts = json.load(sys.stdin)
sys.path.insert(0, scripts + "/dts/python-devicetree/src")
from devicetree import edtlib
edt = edtlib.EDT("zephyr/zephyr.dts.pre", [scripts + "/../dts/bindings"])
pickle.dump(edt, open("zephyr/edt.pickle", "wb"), protocol=4)
print("true")
"#;
        let _: bool = script::run(&menu.python, make, &scripts, &build).unwrap();
        let job = Job {
            project: Project::load(&folder).unwrap(),
            folder: folder.clone(),
            additions: Vec::new(),
            changes: vec![DeviceChange {
                device: change.0.into(),
                property: change.1.into(),
                value: change.2.into(),
            }],
            saves: true,
        };
        let tree = job.run();
        let saved = fs::read_to_string(folder.join(USUAL)).unwrap_or_default();
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(tree.unwrap().problems, [""; 0]);
        Some(saved)
    }

    #[test]
    fn moves_a_signal_of_an_stm32() {
        let text = include_str!("stm32.dts");
        let change = ("usart1", "pin:USART1_TX", "PA9");
        let Some(saved) = moved(text, change) else {
            return;
        };
        assert_eq!(
            saved,
            "&usart1 {\n\tpinctrl-0 = <&usart1_tx_pa9 &usart1_rx_pb7>;\n};\n"
        );
    }

    #[test]
    fn moves_a_signal_of_an_nrf() {
        let text = include_str!("nrf.dts");
        let Some(saved) = moved(text, ("uart0", "pin:UART_TX", "P0.11")) else {
            return;
        };
        // The other signal of the group stays, and sleep follows.
        let both = "psels = <NRF_PSEL(UART_TX, 0, 11)>, <NRF_PSEL(UART_RX, 0, 8)>;";
        assert!(saved.contains(both), "{saved}");
        assert_eq!(saved.matches("NRF_PSEL(UART_TX, 0, 11)").count(), 2);
    }

    #[test]
    fn saves_partitions_and_goes_back() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/zephyr");
        let source = dunce::canonicalize(source).unwrap();
        if !source.join("build/zephyr/edt.pickle").is_file() {
            eprintln!("skipped: zephyr was not built");
            return;
        }
        let name = format!("blinkwright-partitions-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(folder.join("build/zephyr")).unwrap();
        for file in [
            "CMakeLists.txt",
            "blinkwright.toml",
            "build/build.ninja",
            "build/build_info.yml",
            "build/CMakeCache.txt",
            "build/zephyr/edt.pickle",
            "build/zephyr/.config",
            "build/zephyr/zephyr.dts.d",
            "build/zephyr/zephyr.dts.pre",
        ] {
            fs::copy(source.join(file), folder.join(file)).unwrap();
        }
        let own = "&uart1 {\n\tstatus = \"disabled\";\n};\n";
        fs::write(folder.join(USUAL), own).unwrap();
        // It builds MCUboot, which needs the same partitions.
        fs::write(
            folder.join("sysbuild.conf"),
            "SB_CONFIG_BOOTLOADER_MCUBOOT=y\n",
        )
        .unwrap();
        let job = || Job {
            project: Project::load(&folder).unwrap(),
            folder: folder.clone(),
            additions: Vec::new(),
            changes: Vec::new(),
            saves: false,
        };
        let main = |all: &Partitions| all.memories[0].clone();
        let run = |changes: &[PartitionChange], saves| job().partitions(changes, saves).unwrap();
        let old = run(&[], false);
        assert!(
            main(&old).is_main && main(&old).partitions.is_empty(),
            "{old:?}"
        );
        let add = |name: &str| PartitionChange::Add {
            memory: String::new(),
            name: name.into(),
            size: 0x10000,
        };
        let tried = run(&[add("slot0")], false);
        assert_eq!(tried.problems, [""; 0]);
        assert_eq!(fs::read_to_string(folder.join(USUAL)).unwrap(), own);
        run(&[add("files")], true);
        // The second one replaces the part of the first.
        run(&[add("logs"), add("slot0")], true);
        let now = run(&[], false);
        let names = main(&now).partitions;
        let names: Vec<_> = names.iter().map(|one| (&*one.name, one.own)).collect();
        let wanted = ["slot0_partition", "logs_partition", "files_partition"];
        assert_eq!(names, wanted.map(|name| (name, true)));
        let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
        let saved = read(USUAL);
        assert_eq!(saved.matches(partitions::MARKS[0]).count(), 1);
        assert!(saved.starts_with(own) && saved.contains("code-partition = &slot0_partition"));
        let bootloader = read(BOOTLOADER_OVERLAY);
        assert!(bootloader.starts_with(OF_BOOTLOADER) && bootloader.contains("logs_partition"));
        assert!(!bootloader.contains("code-partition = &slot0_partition"));
        let back = run(&[PartitionChange::Reset {}], true);
        assert!(main(&back).partitions.is_empty());
        assert_eq!(read(USUAL), own);
        assert_eq!(read(BOOTLOADER_OVERLAY), OF_BOOTLOADER);
        fs::remove_dir_all(&folder).unwrap();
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
                additions: Vec::new(),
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
            project::profiles::board_overlay("nrf5340dk@2.0.0/nrf5340/cpuapp"),
            "nrf5340dk_nrf5340_cpuapp.overlay"
        );
        assert_eq!(
            project::profiles::board_overlay("nucleo_f401re"),
            "nucleo_f401re.overlay"
        );
    }

    #[test]
    fn makes_zephyr_look_for_a_new_overlay() {
        let cache = "//One\nA:STRING=1\n\n//Files\n// of the user\nDTC_OVERLAY_FILE:STRING=\n\nB:STRING=2\n";
        // CMake cannot read a comment without its entry.
        let wanted = "//One\nA:STRING=1\n\n\nB:STRING=2\n";
        assert_eq!(without_entry(cache), wanted);

        let folder = std::env::temp_dir().join(format!("blinkwright-cache-{}", std::process::id()));
        let build = folder.join("build");
        fs::create_dir_all(&build).unwrap();
        let menu = "  COMMAND = cmake -E env A=1 python menuconfig.py Kconfig\n";
        fs::write(build.join("build.ninja"), menu).unwrap();
        let overlay = folder.join(USUAL);
        let after = |entry: &str| {
            let cache = build.join("CMakeCache.txt");
            fs::write(&cache, format!("{ENTRY}{entry}\n")).unwrap();
            notice_overlay(&folder, &Project::default());
            fs::read_to_string(&cache).unwrap()
        };
        let path = overlay.display().to_string();
        assert_eq!(after(""), format!("{ENTRY}\n"));
        assert_eq!(after(&path), "", "a removed overlay");
        assert_eq!(after("/other"), format!("{ENTRY}/other\n"));
        fs::write(&overlay, "").unwrap();
        assert_eq!(after(""), "", "a new overlay");
        assert_eq!(after(&path), format!("{ENTRY}{path}\n"));
        fs::remove_dir_all(&folder).unwrap();
    }
}
