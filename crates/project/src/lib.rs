//! The project file `blinkwright.toml`: which chip, which probe, and how to
//! build. It belongs in version control together with the firmware.

mod build;
pub mod bytes;
mod chip;
mod choices;
pub mod compiler;
mod cube_chips;
pub mod cubemx;
pub mod cubemx2;
pub mod export;
mod generated;
pub mod hal;
pub mod hex;
pub mod import;
pub mod link_map;
pub mod linker;
pub mod lock;
pub mod makefile;
mod pico;
pub mod preview;
pub mod profiles;
pub mod size;
pub mod stack;
mod system;
mod templates;
pub mod zephyr;
pub use templates::{
    Creation, Cube, OPTIMIZATIONS, STARTERS, Starter, StarterMemoryLayout, create_project,
    esp_compiler, find_hal_starters, hal_starters, starter, starters, validate_name,
};

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use probe::Interface;
use serde::{Deserialize, Serialize};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, value};

pub use build::{
    BuildProfile, build_command, build_profiles, program_file, resolve_program,
    select_build_profile,
};
pub use chip::suggest_chip;
pub use choices::Choices;
pub use cube_chips::{CubeChip, CubeTool, cube_chip, cube_chips, find_cube_chips};
pub use generated::Generated;
pub use probe::fits as probe_fits;
use profiles::Profile;
pub use system::{
    ESP_CHIPS, System, can_erase, erases_settings, esp_family_name, esp_target, flash_command,
    images, images_of_build, is_esp32, out_of_reach, program_of_build, system, usb_command,
};

pub const FILE_NAME: &str = "blinkwright.toml";
pub const SPEEDS_KHZ: [u32; 7] = [100, 480, 1000, 1800, 4000, 8000, 24000];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub project: General,
    pub target: Target,
    pub debug: Debug,
    pub build: Build,
    pub analysis: Analysis,
    #[serde(rename = "profile")]
    pub profiles: Vec<profiles::Profile>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Analysis {
    /// Whether the project wants MISRA C at all. Without this line only a
    /// project counts that has chosen something below.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub misra_check: Option<bool>,
    /// The rules that count at first: `essential` or `all`.
    pub misra_profile: String,
    /// Edition of MISRA C whose rules count: `2012`, `2023` or `2025`.
    pub misra: String,
    /// Rules that do not count, such as `8.7`.
    pub misra_off: Vec<String>,
    /// Rules that count although the edition leaves them to the project.
    pub misra_on: Vec<String>,
}

impl Default for Analysis {
    fn default() -> Self {
        Self {
            misra_check: None,
            misra_profile: "all".into(),
            misra: "2025".into(),
            misra_off: Vec::new(),
            misra_on: Vec::new(),
        }
    }
}

impl Analysis {
    pub fn wants_misra(&self) -> bool {
        self.misra_check.unwrap_or(*self != Self::default())
    }

    /// Who switches it on for the first time begins with the essential rules.
    pub fn switch_misra(&mut self, on: bool) {
        if on == self.wants_misra() {
            return;
        }
        if self.misra_check.is_none() && on {
            self.misra_profile = "essential".into();
        }
        self.misra_check = Some(on);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Target {
    /// Name of the chip, for example `STM32F407VG`.
    pub chip: String,
    /// Zephyr's name of the board, for example `nrf52840dk/nrf52840`.
    pub board: String,
    /// An SVD file that describes the registers, seen from the project folder.
    /// Empty: the one of the manufacturer, if it is installed.
    pub registers: String,
    /// ST's loader for a flash memory beside the chip, for example
    /// `MX25L512G_STM32F723E-DISCO`, or a `.stldr` file.
    pub flash_loader: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Debug {
    /// `auto`, `emulator`, `jlink`, `stlink`, or one probe such as
    /// `jlink:260112345`.
    pub probe: String,
    pub interface: Interface,
    pub speed_khz: u32,
    pub under_reset: bool,
    /// Other programs can use the ST-LINK at the same time.
    pub share_probe: bool,
    /// Interrupts go on at a breakpoint, so that the radio stays connected.
    pub keep_radio: bool,
    /// Serial port of the board: `auto`, or its name, such as `COM3`.
    pub port: String,
    /// Speed of the text that the program sends over it.
    pub baud: u32,
    /// Data bits, parity and stop bits, such as `8N1`.
    pub format: String,
    /// Receive the SWO pin in every session, for text of the program.
    pub swo: bool,
    /// Speed of the core, if neither the chip nor the program tells it.
    pub core_clock_hz: u32,
    /// Function where a new session waits. Empty: before the first instruction.
    pub stop_at: String,
    /// Expressions of the Live Watch.
    pub watch: Vec<String>,
    /// Registers of any peripherals that the user wants to see together.
    pub groups: Vec<RegisterGroup>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RegisterGroup {
    pub name: String,
    /// For example `TIM2.CR1`.
    #[serde(default)]
    pub registers: Vec<String>,
}

impl Default for Debug {
    fn default() -> Self {
        Self {
            probe: "auto".into(),
            interface: Interface::Swd,
            speed_khz: 4000,
            under_reset: false,
            share_probe: false,
            keep_radio: false,
            port: "auto".into(),
            baud: 115_200,
            format: "8N1".into(),
            swo: false,
            core_clock_hz: 0,
            stop_at: "main".into(),
            watch: Vec::new(),
            groups: Vec::new(),
        }
    }
}

/// Both are found by themselves in most projects.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Build {
    /// Runs in the project folder.
    pub command: String,
    /// The ELF file that the build makes, seen from the project folder.
    pub program: String,
    /// More ELF or HEX files to write to the chip before the program, for
    /// example a bootloader or a SoftDevice.
    pub extra: Vec<String>,
    /// The version of Zephyr or of Nordic's SDK, such as `ncs-2.9.1`. Empty:
    /// the one around the project, or the first that is installed.
    pub zephyr: String,
    /// The chosen one of `[[profile]]`. Empty: the standard build.
    pub profile: String,
}

impl Project {
    /// Reads the project file. A missing file gives the defaults.
    pub fn load(folder: &Path) -> io::Result<Self> {
        let text = read(folder)?;
        toml::from_str(&text).map_err(|error| invalid(&error.to_string()))
    }

    pub fn exists(folder: &Path) -> bool {
        folder.join(FILE_NAME).is_file()
    }

    /// The chip. A framework knows its own from the board, after a build.
    pub fn chip(&self, folder: &Path) -> String {
        if self.target.chip.is_empty() && system(folder) != System::Other {
            return suggest_chip(folder).unwrap_or_default();
        }
        self.target.chip.clone()
    }

    /// Whether the user has said what the program runs on.
    pub fn has_target(&self) -> bool {
        !self.target.chip.is_empty() || !self.target.board.is_empty()
    }

    /// Writes only what has changed, so that comments and unknown entries stay.
    pub fn save(&self, folder: &Path) -> io::Result<()> {
        let text = read(folder)?;
        let mut document: DocumentMut = text.parse().map_err(|e| invalid(&format!("{e}")))?;
        let old: Self = toml::from_str(&text).map_err(|e| invalid(&e.to_string()))?;
        let mut set = |section: &str, name: &str, changed: bool, item: Item| {
            if !changed {
                return;
            }
            let table = document
                .entry(section)
                .or_insert_with(|| Item::Table(Table::new()));
            match table.as_table_like_mut() {
                Some(table) => match table.get_mut(name) {
                    // Keeps a comment behind the old value.
                    Some(old) => {
                        let decor = old.as_value().map(|v| v.decor().clone());
                        *old = item;
                        if let (Some(value), Some(decor)) = (old.as_value_mut(), decor) {
                            *value.decor_mut() = decor;
                        }
                    }
                    None => {
                        table.insert(name, item);
                    }
                },
                None => *table = item,
            }
        };
        let (new, from) = (&self.debug, &old.debug);
        let text = |text: &String| value(text.as_str());
        set(
            "project",
            "name",
            self.project.name != old.project.name,
            text(&self.project.name),
        );
        set(
            "target",
            "chip",
            self.target.chip != old.target.chip,
            text(&self.target.chip),
        );
        set(
            "target",
            "board",
            self.target.board != old.target.board,
            text(&self.target.board),
        );
        set(
            "target",
            "registers",
            self.target.registers != old.target.registers,
            text(&self.target.registers),
        );
        set(
            "target",
            "flash_loader",
            self.target.flash_loader != old.target.flash_loader,
            text(&self.target.flash_loader),
        );
        set("debug", "probe", new.probe != from.probe, text(&new.probe));
        let interface = match new.interface {
            Interface::Swd => "swd",
            Interface::Jtag => "jtag",
        };
        set(
            "debug",
            "interface",
            new.interface != from.interface,
            value(interface),
        );
        set(
            "debug",
            "speed_khz",
            new.speed_khz != from.speed_khz,
            value(i64::from(new.speed_khz)),
        );
        set(
            "debug",
            "under_reset",
            new.under_reset != from.under_reset,
            value(new.under_reset),
        );
        set(
            "debug",
            "share_probe",
            new.share_probe != from.share_probe,
            value(new.share_probe),
        );
        set(
            "debug",
            "keep_radio",
            new.keep_radio != from.keep_radio,
            value(new.keep_radio),
        );
        set("debug", "port", new.port != from.port, text(&new.port));
        set(
            "debug",
            "baud",
            new.baud != from.baud,
            value(i64::from(new.baud)),
        );
        set(
            "debug",
            "format",
            new.format != from.format,
            text(&new.format),
        );
        set(
            "debug",
            "stop_at",
            new.stop_at != from.stop_at,
            text(&new.stop_at),
        );
        let watch: toml_edit::Array = new.watch.iter().collect();
        set("debug", "watch", new.watch != from.watch, value(watch));
        let mut groups = ArrayOfTables::new();
        for group in &new.groups {
            let mut table = Table::new();
            table.insert("name", text(&group.name));
            let registers: toml_edit::Array = group.registers.iter().collect();
            table.insert("registers", value(registers));
            groups.push(table);
        }
        let groups = Item::ArrayOfTables(groups);
        set("debug", "groups", new.groups != from.groups, groups);
        let (new, from) = (&self.build, &old.build);
        set(
            "build",
            "command",
            new.command != from.command,
            text(&new.command),
        );
        set(
            "build",
            "program",
            new.program != from.program,
            text(&new.program),
        );
        set(
            "build",
            "zephyr",
            new.zephyr != from.zephyr,
            text(&new.zephyr),
        );
        set(
            "build",
            "profile",
            new.profile != from.profile,
            text(&new.profile),
        );
        let extra: toml_edit::Array = new.extra.iter().collect();
        set("build", "extra", new.extra != from.extra, value(extra));
        let (new, from) = (&self.analysis, &old.analysis);
        set(
            "analysis",
            "misra_check",
            new.misra_check != from.misra_check,
            value(new.wants_misra()),
        );
        set(
            "analysis",
            "misra_profile",
            new.misra_profile != from.misra_profile,
            text(&new.misra_profile),
        );
        set(
            "analysis",
            "misra",
            new.misra != from.misra,
            text(&new.misra),
        );
        for (name, new, from) in [
            ("misra_off", &new.misra_off, &from.misra_off),
            ("misra_on", &new.misra_on, &from.misra_on),
        ] {
            let list: toml_edit::Array = new.iter().collect();
            set("analysis", name, new != from, value(list));
        }

        // The standard build needs no line.
        if self.build.profile.is_empty()
            && let Some(build) = document.get_mut("build").and_then(Item::as_table_mut)
        {
            build.remove("profile");
            if build.is_empty() {
                document.remove("build");
            }
        }
        if self.profiles != old.profiles {
            save_profiles(&mut document, &old.profiles, &self.profiles);
        }
        let path = folder.join(FILE_NAME);
        storage::replace(&path, document.to_string())
    }

    /// The name for display.
    pub fn display_name(&self, folder: &Path) -> String {
        if !self.project.name.is_empty() {
            return self.project.name.clone();
        }
        folder
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    }
}

/// Profiles that did not change keep their comments.
fn save_profiles(document: &mut DocumentMut, old: &[Profile], new: &[Profile]) {
    let tables = document.get("profile").and_then(Item::as_array_of_tables);
    let tables: Vec<_> = tables.into_iter().flatten().cloned().collect();
    let table = |profile: &Profile| {
        let same = old.iter().position(|one| one == profile);
        if let Some(table) = same.and_then(|place| tables.get(place)) {
            return table.clone();
        }
        let mut table = Table::new();
        for (name, text) in [
            ("name", &profile.name),
            ("board", &profile.board),
            ("chip", &profile.chip),
            ("probe", &profile.probe),
            ("suffix", &profile.suffix),
        ] {
            if !text.is_empty() {
                table.insert(name, value(text.as_str()));
            }
        }
        for (name, files) in [
            ("options", &profile.options),
            ("overlays", &profile.overlays),
        ] {
            if !files.is_empty() {
                let files: toml_edit::Array = files.iter().collect();
                table.insert(name, value(files));
            }
        }
        table
    };
    let mut all = ArrayOfTables::new();
    for profile in new {
        all.push(table(profile));
    }
    match new.is_empty() {
        true => document.remove("profile"),
        false => document.insert("profile", Item::ArrayOfTables(all)),
    };
}

/// The folder of the project that contains a path, or the path itself.
pub fn find_folder(start: &Path) -> PathBuf {
    start
        .ancestors()
        .find(|folder| Project::exists(folder))
        .unwrap_or(start)
        .to_owned()
}

fn read(folder: &Path) -> io::Result<String> {
    match fs::read_to_string(folder.join(FILE_NAME)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        result => result,
    }
}

fn invalid(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("{FILE_NAME}: {why}"))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeSet;

    use super::*;

    pub fn folder(name: &str) -> PathBuf {
        let name = format!("blinkwright-project-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn saving_keeps_comments_and_unknown_entries() {
        let folder = folder("save");
        let path = folder.join(FILE_NAME);
        fs::write(
            &path,
            "# Our board\n[target]\nchip = \"STM32F405RG\" # rev B\ncolour = 3\n",
        )
        .unwrap();
        let mut project = Project::load(&folder).unwrap();
        assert_eq!(project.debug, Debug::default());
        project.target.chip = "STM32F407VG".into();
        project.debug.speed_khz = 1800;
        project.debug.interface = Interface::Jtag;
        project.debug.watch = vec!["motor.duty".into()];
        project.save(&folder).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "# Our board\n[target]\nchip = \"STM32F407VG\" # rev B\ncolour = 3\n\n\
             [debug]\ninterface = \"jtag\"\nspeed_khz = 1800\nwatch = [\"motor.duty\"]\n"
        );
        assert_eq!(Project::load(&folder).unwrap(), project);

        project.debug.groups = vec![RegisterGroup {
            name: "Motor".into(),
            registers: vec!["TIM1.CR1".into(), "GPIOA.ODR".into()],
        }];
        project.save(&folder).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let expected = "\n[[debug.groups]]\nname = \"Motor\"\n\
                        registers = [\"TIM1.CR1\", \"GPIOA.ODR\"]\n";
        assert!(text.ends_with(expected), "{text}");
        assert_eq!(Project::load(&folder).unwrap(), project);
        project.debug.groups.clear();
        project.build.command = "make".into();
        project.save(&folder).unwrap();
        assert_eq!(Project::load(&folder).unwrap(), project);
        fs::remove_dir_all(folder).unwrap();
    }

    /// All names in a file, such as `debug.probe`.
    fn names(table: &toml::Table, before: &str, found: &mut BTreeSet<String>) {
        for (name, value) in table {
            let name = format!("{before}{name}");
            let inside = match value {
                toml::Value::Table(table) => Some(table),
                toml::Value::Array(list) => list.first().and_then(toml::Value::as_table),
                _ => None,
            };
            match inside {
                Some(table) => names(table, &format!("{name}."), found),
                None => drop(found.insert(name)),
            }
        }
    }

    #[test]
    fn every_entry_stands_in_the_documents() {
        let page = include_str!("../../../docs/commands.md").replace("\r\n", "\n");
        let (_, text) = page.split_once("\n## The project file\n").unwrap();
        let example = text.split("```").nth(1).unwrap();
        let example = example.strip_prefix("toml\n").unwrap();
        let project: Project = toml::from_str(example).unwrap();
        let [mut named, mut real] = [BTreeSet::new(), BTreeSet::new()];
        names(&toml::from_str(example).unwrap(), "", &mut named);
        names(&toml::Table::try_from(&project).unwrap(), "", &mut real);
        assert_eq!(named, real, "the example in docs/commands.md");
    }

    #[test]
    fn wrong_files_are_not_overwritten() {
        let folder = folder("wrong");
        let path = folder.join(FILE_NAME);
        fs::write(&path, "[debug]\nspeed_khz = \"fast\"\n").unwrap();
        assert!(Project::load(&folder).is_err());
        assert!(Project::default().save(&folder).is_err());
        assert!(fs::read_to_string(&path).unwrap().contains("fast"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn finds_the_project_around_a_file() {
        let folder = folder("find");
        let inside = folder.join("src/drivers");
        fs::create_dir_all(&inside).unwrap();
        assert_eq!(find_folder(&inside), inside);
        Project::default().save(&folder).unwrap();
        assert_eq!(find_folder(&inside), folder);
        fs::remove_dir_all(folder).unwrap();
    }
}
