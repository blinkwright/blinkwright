//! Projects of two big frameworks, which bring their own tools.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::Project;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    /// Built with `west`, for a board.
    Zephyr,
    /// Espressif's framework, built with `idf.py` for an ESP32.
    EspIdf,
    /// The SDK of the Raspberry Pi Pico, built with CMake for a board.
    Pico,
    Other,
}

impl System {
    /// Whether the user chooses a board, which tells the chip.
    pub fn has_boards(self) -> bool {
        matches!(self, Self::Zephyr | Self::Pico)
    }

    /// Whether Kconfig describes the options of the project.
    pub fn has_options(self) -> bool {
        matches!(self, Self::Zephyr | Self::EspIdf)
    }
}

/// What ESP-IDF can build for.
pub const ESP_CHIPS: [&str; 11] = [
    "ESP32",
    "ESP32-C2",
    "ESP32-C3",
    "ESP32-C5",
    "ESP32-C6",
    "ESP32-C61",
    "ESP32-H2",
    "ESP32-P4",
    "ESP32-S2",
    "ESP32-S3",
    "ESP32-S31",
];

/// What the main CMake file of a project asks for.
pub fn system(folder: &Path) -> System {
    let text = fs::read_to_string(folder.join("CMakeLists.txt")).unwrap_or_default();
    for line in text.lines() {
        let line: String = line.split_whitespace().collect();
        let line = line.to_ascii_lowercase();
        if line.starts_with("find_package(zephyr") {
            return System::Zephyr;
        }
        if line.starts_with("include(") && line.contains("/tools/cmake/project.cmake") {
            return System::EspIdf;
        }
        if line.starts_with("include(")
            && ["pico_sdk_import.cmake", "pico_sdk_init.cmake"]
                .iter()
                .any(|file| line.contains(file))
        {
            return System::Pico;
        }
    }
    System::Other
}

pub(crate) fn build_command(folder: &Path, project: &Project, system: System) -> Option<String> {
    let target = &project.target;
    match system {
        System::Zephyr => crate::profiles::west(folder, project),
        System::EspIdf => {
            let wanted = esp_target(&target.chip);
            let now = configured_esp(folder);
            match wanted {
                Some(wanted) if now.as_ref() != Some(&wanted) => {
                    Some(format!("idf.py set-target {wanted} && idf.py build"))
                }
                _ => Some("idf.py build".into()),
            }
        }
        System::Pico => crate::pico::build_command(folder, project),
        System::Other => None,
    }
}

/// Writes an ESP32 through its serial port. `None` for other chips, which need
/// a debug probe.
pub fn flash_command(folder: &Path, project: &Project, port: &str) -> Option<String> {
    let known = |c: char| c.is_alphanumeric() || "-_./:".contains(c);
    esp_target(&project.target.chip)?;
    if port.starts_with('-') || !port.chars().all(known) {
        return None;
    }
    match system(folder) {
        System::Zephyr => Some(format!("west flash --esp-device {port}")),
        _ => Some(format!("idf.py -p {port} flash")),
    }
}

/// Writes a Raspberry Pi Pico over USB, which needs no debug probe. `None` if
/// the project names a probe.
pub fn usb_command(folder: &Path, project: &Project) -> Option<Result<String, String>> {
    if system(folder) != System::Pico || project.debug.probe != "auto" {
        return None;
    }
    let program = match crate::resolve_program(folder, project) {
        Ok(Some(program)) if program.is_file() => program,
        Ok(_) => {
            return Some(Err(
                "No built program found. Build the project first.".into()
            ));
        }
        Err(why) => return Some(Err(why)),
    };
    let command = crate::pico::flash_command(folder, &program);
    Some(command.ok_or_else(|| {
        "The path of the program has characters that a command cannot have. Rename it.".into()
    }))
}

/// Only offer canonical family names in the ESP-IDF picker.
pub fn esp_family_name(name: &str) -> bool {
    name.starts_with("ESP32") && probe::esp::Family::of(name).is_some_and(|f| f.name == name)
}

/// Whether Blinkwright erases the whole flash of this chip.
pub fn can_erase(chip: &str) -> bool {
    begins_with(chip, "STM32") || erases_settings(chip) || is_esp32(chip)
}

/// Whether this is an ESP32. Its flash also has the bootloader and the table of
/// partitions, and it has no option bytes.
pub fn is_esp32(chip: &str) -> bool {
    probe::esp::Family::of(chip).is_some()
}

/// Whether this chip loses its settings too when it is erased, such as the pin
/// for the reset. A Nordic chip can only be erased as a whole.
pub fn erases_settings(chip: &str) -> bool {
    begins_with(chip, "nRF")
}

fn begins_with(chip: &str, start: &str) -> bool {
    let found = chip.get(..start.len());
    found.is_some_and(|found| found.eq_ignore_ascii_case(start))
}

/// Espressif's name for tools: `esp32c3` for `ESP32-C3` and `ESP32-C3-MINI-1`.
pub fn esp_target(chip: &str) -> Option<String> {
    const FAMILIES: [&str; 12] = [
        "esp32c2", "esp32c3", "esp32c5", "esp32c6", "esp32c61", "esp32h2", "esp32h21", "esp32h4",
        "esp32p4", "esp32s2", "esp32s3", "esp32s31",
    ];
    let name: String = chip.chars().filter(|c| c.is_alphanumeric()).collect();
    let name = name.to_ascii_lowercase();
    if !name.starts_with("esp32") {
        return None;
    }
    let found = FAMILIES.iter().filter(|family| name.starts_with(*family));
    // `esp32c61` also starts with `esp32c6`.
    let found = found.max_by_key(|family| family.len());
    Some(found.map_or("esp32", |family| family).to_owned())
}

/// The name as Espressif prints it: `ESP32-C3`.
fn esp_name(target: &str) -> String {
    let upper = target.to_ascii_uppercase();
    match upper.strip_prefix("ESP32") {
        Some(family) if !family.is_empty() => format!("ESP32-{family}"),
        _ => upper,
    }
}

fn configured_esp(folder: &Path) -> Option<String> {
    let value = setting(&folder.join("sdkconfig"), "CONFIG_IDF_TARGET")?;
    (!value.is_empty()).then_some(value)
}

/// A line such as `CONFIG_SOC="nrf51822"`.
pub(crate) fn setting(file: &Path, name: &str) -> Option<String> {
    let text = fs::read_to_string(file).ok()?;
    let value = text
        .lines()
        .find_map(|line| line.trim().strip_prefix(name)?.strip_prefix('='))?;
    Some(value.trim_matches('"').to_owned())
}

/// The chip that the framework has in its configuration.
pub(crate) fn chip(folder: &Path, system: System) -> Option<String> {
    match system {
        System::EspIdf => {
            let defaults = || setting(&folder.join("sdkconfig.defaults"), "CONFIG_IDF_TARGET");
            // ESP-IDF takes the oldest one when nothing is chosen.
            let target = configured_esp(folder).or_else(defaults);
            Some(target.map_or_else(|| "ESP32".into(), |target| esp_name(&target)))
        }
        System::Zephyr => {
            let output = main_output(&tools::output_folder(folder));
            let runners = fs::read_to_string(output.join("runners.yaml")).unwrap_or_default();
            // The board tells the name that J-Link uses.
            let device = runners.lines().find_map(|line| {
                let line = line.trim().trim_start_matches("- ");
                Some(line.strip_prefix("--device=")?.to_owned())
            });
            device.or_else(|| {
                let soc = setting(&output.join(".config"), "CONFIG_SOC")?;
                let esp = esp_target(&soc).map(|target| esp_name(&target));
                Some(esp.unwrap_or_else(|| soc.to_uppercase()))
            })
        }
        System::Pico => crate::pico::chip(folder),
        System::Other => None,
    }
}

/// The folder with the output of the program itself. A build can have several
/// images, such as a bootloader, and then `domains.yaml` lists them.
pub(crate) fn main_output(build: &Path) -> PathBuf {
    let main = domains(build).into_iter().next();
    main.unwrap_or_else(|| build.to_owned()).join("zephyr")
}

/// The build folders of all images, the main one first.
pub(crate) fn domains(build: &Path) -> Vec<PathBuf> {
    let text = fs::read_to_string(build.join("domains.yaml")).unwrap_or_default();
    let value = |line: &str, key: &str| {
        let line = line.trim().trim_start_matches("- ");
        let value = line.strip_prefix(key)?.trim().trim_matches(['"', '\'']);
        Some(value.to_owned())
    };
    let main = text.lines().find_map(|line| value(line, "default:"));
    let names = text.lines().filter_map(|line| value(line, "name:"));
    let mut names: Vec<_> = names.filter(|name| !name.contains(['/', '\\'])).collect();
    names.sort_by_key(|name| Some(name) != main.as_ref());
    let mut known = Vec::new();
    for name in names {
        let folder = build.join(name);
        if !known.contains(&folder) && folder.is_dir() {
            known.push(folder);
        }
    }
    known
}

/// The program with the symbols, for the debugger.
pub(crate) fn program(folder: &Path, project: &Project, system: System) -> Option<PathBuf> {
    let file = match system {
        System::Zephyr => main_output(&project.output_folder(folder)).join("zephyr.elf"),
        System::EspIdf => {
            let build = folder.join("build");
            let text = fs::read_to_string(build.join("project_description.json")).ok()?;
            let description: Value = serde_json::from_str(&text).ok()?;
            build.join(description["app_elf"].as_str()?)
        }
        System::Pico | System::Other => return None,
    };
    file.is_file().then_some(file)
}

/// What to write to the chip, in this order: the program and everything that
/// belongs to it, such as a bootloader.
pub fn images(folder: &Path, project: &Project, program: &Path) -> Vec<PathBuf> {
    let extra = project.build.extra.iter().map(|file| folder.join(file));
    let mut images: Vec<_> = extra.collect();
    let has_program = !project.build.program.is_empty() && project.profile().is_none();
    let domains = domains(&project.output_folder(folder));
    if system(folder) != System::Zephyr || has_program || domains.len() < 2 {
        images.push(program.to_owned());
        return images;
    }
    images.extend(domains.iter().filter_map(|domain| image(domain)));
    images
}

fn image(domain: &Path) -> Option<PathBuf> {
    let output = domain.join("zephyr");
    // A bootloader starts only a program with a signature.
    let names = ["zephyr.signed.hex", "zephyr.hex", "zephyr.elf"];
    let mut files = names.iter().map(|name| output.join(name));
    files.find(|file| file.is_file())
}

/// What to write of a build of Zephyr that is not the one of the project, such
/// as that of a test.
pub fn images_of_build(build: &Path) -> Vec<PathBuf> {
    match domains(build) {
        domains if domains.is_empty() => image(build).into_iter().collect(),
        domains => domains.iter().filter_map(|domain| image(domain)).collect(),
    }
}

/// Its program with the symbols.
pub fn program_of_build(build: &Path) -> Option<PathBuf> {
    Some(main_output(build).join("zephyr.elf")).filter(|file| file.is_file())
}

/// Those of `images` that the debug port of the program cannot write, with the
/// name of their core. They stay in the build and in exported files.
pub fn out_of_reach(folder: &Path, project: &Project) -> Vec<(PathBuf, String)> {
    let all = crate::zephyr::images::images(folder, project).into_iter();
    all.filter(|one| one.needs_own_port)
        .filter_map(|one| Some((one.file?, one.core)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_command, program_file, suggest_chip, tests::folder};

    #[test]
    fn knows_which_chips_it_erases() {
        for chip in ["STM32F407VG", "nRF52832_xxAA", "ESP32-C6", "ESP32-WROOM-32"] {
            assert!(can_erase(chip), "{chip}");
        }
        assert!(is_esp32("esp32c6") && !is_esp32("STM32F407VG"));
        for chip in ["RP2040", "ESP32-X9", ""] {
            assert!(!can_erase(chip), "{chip}");
        }
    }

    #[test]
    fn builds_zephyr_for_a_board() {
        let folder = folder("zephyr");
        let write = |name: &str, text: &str| {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(
            "CMakeLists.txt",
            "# include($ENV{IDF_PATH}/tools/cmake/project.cmake)\n\
             find_package( Zephyr REQUIRED HINTS $ENV{ZEPHYR_BASE})\n",
        );
        let mut project = Project::default();
        let command = |project: &Project| build_command(&folder, project);
        assert_eq!(command(&project).as_deref(), Some("west build"));
        project.target.board = "nrf5340dk@2.0.0/nrf5340/cpuapp".into();
        assert_eq!(
            command(&project).as_deref(),
            Some("west build -p auto -b nrf5340dk@2.0.0/nrf5340/cpuapp")
        );
        project.target.board = "x; rm y".into();
        assert_eq!(command(&project), None);

        // The unfinished programs of the build are not the result.
        write("build/zephyr/zephyr.elf", "");
        write("build/zephyr/zephyr_pre1.elf", "");
        write(
            "build/zephyr/runners.yaml",
            "args:\n  jlink:\n    - --device=nRF51822_xxAC\n",
        );
        let elf = folder.join("build/zephyr/zephyr.elf");
        assert_eq!(program_file(&folder, &project), Some(elf.clone()));
        assert_eq!(suggest_chip(&folder).as_deref(), Some("nRF51822_xxAC"));
        project.build.extra = vec!["boot.hex".into()];
        assert_eq!(
            images(&folder, &project, &elf),
            [folder.join("boot.hex"), elf]
        );

        // With a bootloader.
        write(
            "build/domains.yaml",
            "default: app\nbuild_dir: /x\ndomains:\n  - name: mcuboot\n    build_dir: /x\n  \
             - name: app\n    build_dir: /x\nflash_order:\n  - mcuboot\n  - app\n",
        );
        write("build/app/zephyr/zephyr.elf", "");
        write("build/app/zephyr/zephyr.hex", "");
        write("build/app/zephyr/zephyr.signed.hex", "");
        write("build/mcuboot/zephyr/zephyr.hex", "");
        project.build.extra.clear();
        let elf = folder.join("build/app/zephyr/zephyr.elf");
        assert_eq!(program_file(&folder, &project), Some(elf.clone()));
        assert_eq!(
            images(&folder, &project, &elf),
            [
                folder.join("build/app/zephyr/zephyr.signed.hex"),
                folder.join("build/mcuboot/zephyr/zephyr.hex")
            ]
        );
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn builds_for_an_esp32() {
        let folder = folder("idf");
        fs::write(
            folder.join("CMakeLists.txt"),
            "include($ENV{IDF_PATH}/tools/cmake/project.cmake)\nproject(x)\n",
        )
        .unwrap();
        let mut project = Project::default();
        let command = |project: &Project| build_command(&folder, project).unwrap();
        assert_eq!(command(&project), "idf.py build");
        project.target.chip = "ESP32-C3".into();
        assert_eq!(
            command(&project),
            "idf.py set-target esp32c3 && idf.py build"
        );
        fs::write(folder.join("sdkconfig"), "CONFIG_IDF_TARGET=\"esp32c3\"\n").unwrap();
        assert_eq!(command(&project), "idf.py build");
        assert_eq!(suggest_chip(&folder).as_deref(), Some("ESP32-C3"));
        assert_eq!(esp_target("ESP32-C61").as_deref(), Some("esp32c61"));
        assert_eq!(esp_target("ESP32-WROOM-32").as_deref(), Some("esp32"));
        assert_eq!(esp_target("STM32F407"), None);
        fs::remove_dir_all(folder).unwrap();
    }
}
