//! Offline starters. All clients share the same catalog and validation.
use crate::{
    Project,
    hal::{self, Board, Chip},
};
use serde::Serialize;
use std::{
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::LazyLock,
};

#[derive(Clone, Copy, Serialize)]
pub struct Starter {
    pub id: &'static str,
    pub label: &'static str,
    pub chip: &'static str,
    pub framework: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cube: Option<Cube>,
    pub tools: &'static str,
    #[serde(skip)]
    recipe: Recipe,
}

#[derive(Clone, Copy, Serialize)]
pub struct Cube {
    pub family: &'static str,
    pub version: &'static str,
    pub device: &'static str,
}

#[derive(Clone, Copy)]
enum Recipe {
    Stm32 {
        layout: Layout,
        blink: bool,
    },
    /// Any chip or board of ST, with all its drivers.
    Hal(&'static Chip, Option<&'static Board>),
    Zephyr {
        blink: bool,
    },
    Esp,
    Pico,
    Demo,
}

#[derive(Clone, Copy)]
struct Layout {
    flash: u32,
    ram: u32,
    m0: bool,
}

const F031_K6: Layout = Layout {
    flash: 32,
    ram: 4,
    m0: true,
};
const F401_E: Layout = Layout {
    flash: 512,
    ram: 96,
    m0: false,
};
const F401_C: Layout = Layout {
    flash: 256,
    ram: 64,
    m0: false,
};
const F446_RE: Layout = Layout {
    flash: 512,
    ram: 128,
    m0: false,
};

const fn stm32(
    id: &'static str,
    label: &'static str,
    chip: &'static str,
    layout: Layout,
    blink: bool,
) -> Starter {
    Starter {
        id,
        label,
        chip,
        framework: "bare-metal",
        cube: None,
        tools: "Arm GNU, CMake, Ninja. ST-LINK programming needs STM32CubeProgrammer",
        recipe: Recipe::Stm32 { layout, blink },
    }
}

const F031: Starter = stm32(
    "nucleo-f031k6",
    "NUCLEO-F031K6 · Blink",
    "STM32F031K6",
    F031_K6,
    true,
);
const F401: Starter = stm32(
    "nucleo-f401re",
    "NUCLEO-F401RE · Blink",
    "STM32F401RE",
    F401_E,
    true,
);
const F446: Starter = stm32(
    "nucleo-f446re",
    "NUCLEO-F446RE · Blink",
    "STM32F446RE",
    F446_RE,
    true,
);

const fn hal(
    base: Starter,
    id: &'static str,
    label: &'static str,
    device: &'static str,
) -> Starter {
    let m0 = matches!(
        base.recipe,
        Recipe::Stm32 {
            layout: Layout { m0: true, .. },
            ..
        }
    );
    let (family, version, tools) = if m0 {
        (
            "F0",
            tools::CUBE_F0.version,
            "Arm GNU, CMake, Ninja, STM32CubeF0. ST-LINK programming needs STM32CubeProgrammer",
        )
    } else {
        (
            "F4",
            tools::CUBE_F4.version,
            "Arm GNU, CMake, Ninja, STM32CubeF4. ST-LINK programming needs STM32CubeProgrammer",
        )
    };
    Starter {
        id,
        label,
        tools,
        framework: "stm32-hal",
        cube: Some(Cube {
            family,
            version,
            device,
        }),
        ..base
    }
}

const fn esp(id: &'static str, label: &'static str, chip: &'static str) -> Starter {
    Starter {
        id,
        label,
        chip,
        framework: "esp-idf",
        cube: None,
        tools: "ESP-IDF with support for the selected target",
        recipe: Recipe::Esp,
    }
}

pub const STARTERS: &[Starter] = &[
    Starter {
        id: "emulator",
        label: "STM32F407 · Motor demo in QEMU",
        chip: "STM32F407VG",
        framework: "bare-metal",
        cube: None,
        tools: "Arm GNU, CMake, Ninja, QEMU for Arm",
        recipe: Recipe::Demo,
    },
    stm32(
        "stm32f031k6",
        "STM32F031K6 · Empty",
        "STM32F031K6",
        F031_K6,
        false,
    ),
    stm32(
        "stm32f401re",
        "STM32F401RE · Empty",
        "STM32F401RE",
        F401_E,
        false,
    ),
    stm32(
        "stm32f401ce",
        "STM32F401CE · Empty",
        "STM32F401CE",
        F401_E,
        false,
    ),
    stm32(
        "stm32f401cc",
        "STM32F401CC · Empty",
        "STM32F401CC",
        F401_C,
        false,
    ),
    stm32(
        "stm32f407vg",
        "STM32F407VG · Empty",
        "STM32F407VG",
        Layout {
            flash: 1024,
            ram: 128,
            m0: false,
        },
        false,
    ),
    stm32(
        "stm32f446re",
        "STM32F446RE · Empty",
        "STM32F446RE",
        F446_RE,
        false,
    ),
    Starter {
        id: "zephyr",
        label: "Zephyr · Custom board",
        chip: "",
        framework: "zephyr",
        cube: None,
        tools: "Zephyr workspace, west and SDK",
        recipe: Recipe::Zephyr { blink: false },
    },
    esp("esp32c2", "ESP32-C2 · ESP-IDF hello", "ESP32-C2"),
    esp("esp32c5", "ESP32-C5 · ESP-IDF hello", "ESP32-C5"),
    esp("esp32c61", "ESP32-C61 · ESP-IDF hello", "ESP32-C61"),
    esp("esp32h2", "ESP32-H2 · ESP-IDF hello", "ESP32-H2"),
    esp("esp32p4", "ESP32-P4 · ESP-IDF hello", "ESP32-P4"),
    esp("esp32s2", "ESP32-S2 · ESP-IDF hello", "ESP32-S2"),
    esp("esp32s31", "ESP32-S31 · ESP-IDF hello", "ESP32-S31"),
    esp("esp32c3", "ESP32-C3 · ESP-IDF hello", "ESP32-C3"),
    esp("esp32c6", "ESP32-C6 · ESP-IDF hello", "ESP32-C6"),
    esp("esp32s3", "ESP32-S3 · ESP-IDF hello", "ESP32-S3"),
    F031,
    F401,
    F446,
    hal(
        F031,
        "nucleo-f031k6-hal",
        "NUCLEO-F031K6 · HAL blink",
        "STM32F031x6",
    ),
    hal(
        F401,
        "nucleo-f401re-hal",
        "NUCLEO-F401RE · HAL blink",
        "STM32F401xE",
    ),
    hal(
        F446,
        "nucleo-f446re-hal",
        "NUCLEO-F446RE · HAL blink",
        "STM32F446xx",
    ),
    Starter {
        id: "nrf52dk/nrf52832",
        label: "nRF52 DK · Zephyr blink",
        chip: "nRF52832_xxAA",
        framework: "zephyr",
        cube: None,
        tools: "Zephyr workspace, west, SDK and J-Link for debugging",
        recipe: Recipe::Zephyr { blink: true },
    },
    Starter {
        id: "esp32c6-feather",
        label: "ESP32-C6 Feather · ESP-IDF hello",
        chip: "ESP32-C6",
        framework: "esp-idf",
        cube: None,
        tools: "ESP-IDF with ESP32-C6 support",
        recipe: Recipe::Esp,
    },
    Starter {
        id: "esp32",
        label: "ESP32 · ESP-IDF hello",
        chip: "ESP32",
        framework: "esp-idf",
        cube: None,
        tools: "ESP-IDF and a JTAG adapter for debugging",
        recipe: Recipe::Esp,
    },
    pico("pico", "Raspberry Pi Pico · Blink", "RP2040_M0_0"),
    pico("pico2", "Raspberry Pi Pico 2 · Blink", "RP2350A_M33_0"),
];

const fn pico(id: &'static str, label: &'static str, chip: &'static str) -> Starter {
    Starter {
        id,
        label,
        chip,
        framework: "pico-sdk",
        cube: None,
        tools: "Pico SDK, Arm GNU, CMake, Ninja. Upload over USB needs picotool",
        recipe: Recipe::Pico,
    }
}

static HAL_STARTERS: LazyLock<Vec<Starter>> = LazyLock::new(|| {
    let starter = |id, label, chip: &'static Chip, board| {
        let package = tools::cube_package(chip.family)?;
        Some(Starter {
            id,
            label,
            chip: chip.part(),
            framework: "stm32-hal",
            cube: Some(Cube {
                family: chip.family,
                version: package.version,
                device: chip.device,
            }),
            tools: "Arm GNU, CMake, Ninja, ST's drivers of the family. ST-LINK programming needs STM32CubeProgrammer",
            recipe: Recipe::Hal(chip, board),
        })
    };
    let chips = hal::chips().iter();
    let chips = chips.map(|chip| starter(chip.id.as_str(), chip.label.as_str(), chip, None));
    let boards = hal::boards().iter();
    let boards = boards.map(|one| starter(&one.id, &one.label, one.chip, Some(one)));
    chips.chain(boards).flatten().collect()
});

/// Those with this in the name of the chip or the board.
pub fn find_hal_starters(search: &str) -> Vec<&'static Starter> {
    let search = search.trim().to_ascii_lowercase();
    let all = hal_starters().iter();
    all.filter(|one| one.id.contains(&search)).collect()
}

/// One for each STM32 and each board of ST, with the HAL. There are too many to
/// list them all.
pub fn hal_starters() -> &'static [Starter] {
    &HAL_STARTERS
}

pub(crate) fn memory_layout(chip: &str) -> Option<StarterMemoryLayout> {
    STARTERS
        .iter()
        .find(|s| s.stm32() && s.chip.eq_ignore_ascii_case(chip))?
        .memory_layout()
}

/// Reviewed starter regions. Other device banks may exist outside these regions.
pub struct StarterMemoryLayout {
    pub core: &'static str,
    pub flash: crate::linker::Bank,
    pub ram: crate::linker::Bank,
    pub ccm: Option<crate::linker::Bank>,
}

impl StarterMemoryLayout {
    pub fn banks(self) -> Vec<crate::linker::Bank> {
        [self.flash, self.ram].into_iter().chain(self.ccm).collect()
    }
}

impl Starter {
    pub fn memory_layout(self) -> Option<StarterMemoryLayout> {
        let Recipe::Stm32 { layout, .. } = self.recipe else {
            return None;
        };
        let bank = |name, origin, kib| crate::linker::Bank {
            name,
            chip: self.chip,
            origin,
            length: u64::from(kib) * 1024,
        };
        Some(StarterMemoryLayout {
            core: if layout.m0 { "Cortex-M0" } else { "Cortex-M4" },
            flash: bank("FLASH", 0x0800_0000, layout.flash),
            ram: bank("RAM", 0x2000_0000, layout.ram),
            ccm: (self.id == "stm32f407vg").then(|| bank("CCMRAM", 0x1000_0000, 64u32)),
        })
    }

    pub fn stm32(self) -> bool {
        matches!(self.recipe, Recipe::Stm32 { .. } | Recipe::Hal(..))
    }

    /// Whether nothing knows the pin of its light, so the user can name it.
    pub fn has_free_light(self) -> bool {
        match self.recipe {
            Recipe::Hal(_, board) => board.is_none_or(|board| board.light.is_none()),
            _ => false,
        }
    }

    /// Board recipes must never be offered for an arbitrary PCB with the same MCU.
    pub fn board(self) -> Option<&'static str> {
        match self.recipe {
            Recipe::Stm32 { blink: true, .. } => {
                Some(self.id.strip_suffix("-hal").unwrap_or(self.id))
            }
            Recipe::Hal(_, board) => Some(board?.name),
            Recipe::Zephyr { blink: true } | Recipe::Pico => Some(self.id),
            Recipe::Esp if self.id.ends_with("-feather") => Some(self.id),
            _ => None,
        }
    }

    pub fn target_name(self) -> String {
        match self.board() {
            Some(board) => board.to_ascii_uppercase(),
            None if self.emulated() => "QEMU · STM32F407".into(),
            None if self.chip.is_empty() => "Custom Zephyr board".into(),
            None if let Recipe::Hal(chip, _) = self.recipe => chip.name.clone(),
            None => self.chip.into(),
        }
    }

    pub fn hardware(self) -> String {
        let board = if self.board().is_some() {
            format!("{} · ", self.chip)
        } else {
            String::new()
        };
        match self.recipe {
            Recipe::Stm32 { .. } if self.id == "stm32f407vg" => {
                "Cortex-M4 · 1024K flash · 128K RAM · 64K CCMRAM".into()
            }
            Recipe::Stm32 { layout, .. } => format!(
                "{board}{} · {}K flash · {}K RAM",
                if layout.m0 { "Cortex-M0" } else { "Cortex-M4" },
                layout.flash,
                layout.ram
            ),
            Recipe::Hal(chip, _) => format!(
                "{board}{} · {}K flash · {}K RAM",
                chip.core(),
                chip.flash_kib,
                chip.ram_kib
            ),
            Recipe::Zephyr { blink: false } => {
                "Select a board during setup or later in project settings".into()
            }
            Recipe::Zephyr { blink: true } => format!("{board}Nordic Semiconductor · Zephyr"),
            Recipe::Esp => format!("{board}Espressif · ESP-IDF"),
            Recipe::Pico => format!("{board}Raspberry Pi · Pico SDK"),
            Recipe::Demo => "Emulated Cortex-M4 · No hardware required".into(),
        }
    }

    pub fn example(self) -> (&'static str, &'static str) {
        match self.recipe {
            Recipe::Stm32 { blink: false, .. } => (
                "Empty · Bare metal",
                "Start with reset clocks and no pin assignments.",
            ),
            Recipe::Stm32 { blink: true, .. } if self.cube.is_some() => (
                "Blink · STM32 HAL",
                "Toggle the board LED using the ST firmware package.",
            ),
            Recipe::Hal(_, Some(board)) if board.light.is_some() => (
                "Blink · STM32 HAL",
                "Toggle the board LED, with all drivers of ST.",
            ),
            Recipe::Hal(..) => (
                "Start · STM32 HAL",
                "With all drivers of ST, and a blinking light if you name its pin.",
            ),
            Recipe::Stm32 { blink: true, .. } => (
                "Blink · Bare metal",
                "Drive the board LED directly through GPIO registers.",
            ),
            Recipe::Zephyr { blink: true } => (
                "Blink · Zephyr",
                "Toggle the LED defined by the board's device tree.",
            ),
            Recipe::Zephyr { blink: false } => (
                "Empty · Zephyr",
                "Minimal application with no board-specific GPIO.",
            ),
            Recipe::Esp => (
                "Hello · ESP-IDF",
                "Print a greeting on the default console.",
            ),
            Recipe::Pico => (
                "Blink · Pico SDK",
                "Toggle the board LED and print over USB.",
            ),
            Recipe::Demo => (
                "Motor control · QEMU",
                "Step through C code and inspect simulated motor variables.",
            ),
        }
    }

    pub fn system(self) -> crate::System {
        match self.recipe {
            Recipe::Zephyr { .. } => crate::System::Zephyr,
            Recipe::Esp => crate::System::EspIdf,
            Recipe::Pico => crate::System::Pico,
            Recipe::Stm32 { .. } | Recipe::Hal(..) | Recipe::Demo => crate::System::Other,
        }
    }

    pub fn esp_compiler(self) -> Option<&'static str> {
        esp_compiler(self.chip)
    }

    pub fn emulated(self) -> bool {
        matches!(self.recipe, Recipe::Demo)
    }
}

/// The compiler of ESP-IDF for a chip.
pub fn esp_compiler(chip: &str) -> Option<&'static str> {
    match probe::esp::Family::of(chip)?.architecture {
        probe::Architecture::Xtensa => Some("xtensa-esp-elf-gcc"),
        probe::Architecture::RiscV => Some("riscv32-esp-elf-gcc"),
        probe::Architecture::Arm => None,
    }
}

pub fn starter(id: &str) -> Result<&'static Starter, String> {
    let mut all = STARTERS.iter().chain(hal_starters());
    all.find(|s| s.id == id).ok_or_else(|| {
        "Unknown board. Run blinkwright starters to list the choices. For an STM32 with ST's HAL, \
         write its name like stm32g071rb-hal."
            .into()
    })
}

pub fn create_project(parent: &Path, name: &str, id: &str) -> Result<PathBuf, String> {
    Creation::default().create(parent, name, id)
}

pub const OPTIMIZATIONS: [&str; 6] = ["Og", "O0", "O1", "O2", "O3", "Os"];

#[derive(Default, Clone, PartialEq, serde::Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Creation {
    pub zephyr_board: String,
    /// Let the light of the Zephyr board blink, in place of an empty program.
    pub blink: bool,
    /// The pin of a light, such as `PA5`, for a chip with ST's HAL.
    pub light: String,
    pub probe: String,
    pub release: bool,
    pub analyze: bool,
    pub optimization: String,
    pub defines: Vec<String>,
}

impl Creation {
    pub fn validate(&self, s: &Starter) -> Result<(), String> {
        if !self.zephyr_board.is_empty() {
            let board = &self.zephyr_board;
            if s.id != "zephyr"
                || board.len() > 128
                || !board.is_ascii()
                || !board
                    .split(['/', '@'])
                    .all(|part| crate::build::plain(part) && !part.starts_with('.'))
            {
                return Err("Choose the generic Zephyr starter and enter a board ID such as nrf52840dk/nrf52840.".into());
            }
        }
        if self.blink && self.zephyr_board.is_empty() {
            return Err(
                "Name a Zephyr board that has a light, or leave out the blink example.".into(),
            );
        }
        if !self.light.is_empty() {
            if !matches!(s.recipe, Recipe::Hal(..)) {
                return Err(
                    "Only a project for a chip with ST's HAL lets you name the pin of a light, \
                     such as stm32g071rb-hal."
                        .into(),
                );
            }
            hal::pin(&self.light)?;
        }
        if !s.stm32()
            && (self.release
                || self.analyze
                || !self.defines.is_empty()
                || !self.optimization.is_empty()
                || !self.probe.is_empty())
        {
            return Err(
                "Select an STM32 chip or NUCLEO board to customize Arm build settings.".into(),
            );
        }
        if !matches!(self.probe.as_str(), "" | "auto" | "jlink" | "stlink") {
            return Err("Choose auto, jlink or stlink.".into());
        }
        if !self.optimization.is_empty() && !OPTIMIZATIONS.contains(&self.optimization.as_str()) {
            return Err("Use an optimization such as Og, O2 or Os.".into());
        }
        validate_defines(&self.defines)
    }

    pub fn create(&self, parent: &Path, name: &str, id: &str) -> Result<PathBuf, String> {
        let starter = starter(id)?;
        validate_name(name)?;
        self.validate(starter)?;
        create_folder(parent, name, starter, self)
    }
}

pub fn validate_name(name: &str) -> Result<(), String> {
    let reserved = name.to_ascii_uppercase();
    if name.is_empty()
        || name.len() > 64
        || !name.as_bytes()[0].is_ascii_alphabetic()
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        || matches!(reserved.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (reserved.len() == 4
            && (reserved.starts_with("COM") || reserved.starts_with("LPT"))
            && reserved.as_bytes()[3].is_ascii_digit())
    {
        return Err("Use a portable name of up to 64 letters, digits, underscores or hyphens, starting with a letter.".into());
    }
    Ok(())
}

fn create_folder(
    parent: &Path,
    name: &str,
    starter: &Starter,
    options: &Creation,
) -> Result<PathBuf, String> {
    let folder = parent.join(name);
    fs::create_dir(&folder).map_err(|e| {
        format!(
            "Cannot create {} ({e}). Choose a new name in a writable folder.",
            folder.display()
        )
    })?;
    let mut files = Files {
        folder: &folder,
        created: Vec::new(),
    };
    if let Err(e) = generate(&mut files, starter, name, options) {
        for path in files.created.iter().rev() {
            if path.is_dir() {
                fs::remove_dir(path).ok();
            } else {
                fs::remove_file(path).ok();
            }
        }
        fs::remove_dir(&folder).ok();
        return Err(format!(
            "Cannot finish {} ({e}). Check free space and permissions.",
            folder.display()
        ));
    }
    Ok(folder)
}

struct Files<'a> {
    folder: &'a Path,
    created: Vec<PathBuf>,
}

impl Files<'_> {
    fn add(&mut self, path: &str, text: &str) -> io::Result<()> {
        self.write(Path::new(path), text.as_bytes())
    }

    fn write(&mut self, relative: &Path, bytes: &[u8]) -> io::Result<()> {
        let path = self.folder.join(relative);
        let mut dir = self.folder.to_owned();
        for part in relative.parent().unwrap().components() {
            dir.push(part);
            if !self.created.contains(&dir) {
                fs::create_dir(&dir)?;
                self.created.push(dir.clone());
            }
        }
        let mut file = fs::File::create_new(&path)?;
        self.created.push(path);
        file.write_all(bytes)
    }

    fn copy_driver(&mut self, root: &Path, relative: &Path) -> io::Result<()> {
        let source = root.join(relative);
        let kind = source.symlink_metadata()?.file_type();
        if kind.is_dir() {
            for entry in fs::read_dir(source)? {
                self.copy_driver(root, &relative.join(entry?.file_name()))?;
            }
        } else if kind.is_file() {
            self.write(relative, &fs::read(source)?)?;
        } else {
            return Err(io::Error::other(format!(
                "Use a regular file at {}",
                source.display()
            )));
        }
        Ok(())
    }
}

impl Cube {
    /// `startup` names the file of ST that starts a chip. Then all drivers come.
    fn drivers(self, files: &mut Files<'_>, startup: Option<&str>) -> io::Result<String> {
        let family = self.family;
        let lower = family.to_ascii_lowercase();
        let hal = format!("Drivers/STM32{family}xx_HAL_Driver");
        let chip = format!("Drivers/CMSIS/Device/ST/STM32{family}xx");
        let sources = match startup {
            Some(startup) => vec![
                format!("{hal}/Src"),
                format!("{chip}/Source/Templates/gcc/{startup}"),
            ],
            None => ["", "_gpio", "_cortex"]
                .map(|part| format!("{hal}/Src/stm32{lower}xx_hal{part}.c"))
                .to_vec(),
        };
        let mut paths = vec![format!("{hal}/Inc")];
        paths.extend(sources);
        paths.extend([
            "Drivers/CMSIS/Include".into(),
            format!("{chip}/Include/stm32{lower}xx.h"),
            format!("{chip}/Include/system_stm32{lower}xx.h"),
            format!("{chip}/Include/{}.h", self.device.to_ascii_lowercase()),
            format!("{chip}/Source/Templates/system_stm32{lower}xx.c"),
        ]);
        if let Some(root) = tools::cube_root(family, self.version, self.device) {
            for path in &paths {
                files.copy_driver(&root, Path::new(path))?;
            }
            for dir in [hal.as_str(), "Drivers/CMSIS", &chip] {
                for entry in fs::read_dir(root.join(dir))? {
                    let name = entry?.file_name();
                    if name
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .starts_with("license")
                    {
                        files.copy_driver(&root, &Path::new(dir).join(name))?;
                    }
                }
            }
            files.write(
                Path::new("Drivers/package.xml"),
                &fs::read(root.join("package.xml"))?,
            )?;
        }
        Ok(paths.join("\n    "))
    }
}

fn generate(
    files: &mut Files<'_>,
    starter: &Starter,
    name: &str,
    options: &Creation,
) -> io::Result<()> {
    let mut project = Project::default();
    project.project.name = name.into();
    project.target.chip = starter.chip.into();
    files.add(".gitignore", "/build/\n/sdkconfig.old\n")?;
    match starter.recipe {
        Recipe::Stm32 { layout, blink } => {
            start_stm32(files, &mut project, options)?;
            generate_stm32(files, name, layout, starter, blink, options)?;
        }
        Recipe::Hal(chip, board) => {
            start_stm32(files, &mut project, options)?;
            generate_hal(files, name, (chip, board), starter, options)?;
        }
        Recipe::Zephyr { blink } => {
            let has_blink = blink || options.blink;
            files.add(
                "CMakeLists.txt",
                &include_str!("../../../firmware/zephyr/CMakeLists.txt")
                    .replace("project(threads)", &format!("project({name})")),
            )?;
            project.target.board = if blink {
                starter.id.into()
            } else {
                options.zephyr_board.clone()
            };
            if has_blink {
                files.add("prj.conf", "CONFIG_GPIO=y\nCONFIG_DEBUG_OPTIMIZATIONS=y\n")?;
                files.add("src/main.c", include_str!("../templates/zephyr.c"))?;
            } else {
                files.add("prj.conf", "CONFIG_DEBUG_OPTIMIZATIONS=y\n")?;
                files.add("src/main.c", "#include <zephyr/kernel.h>\n\nint main(void)\n{\n    k_sleep(K_FOREVER);\n    return 0;\n}\n")?;
            }
        }
        Recipe::Esp => {
            project.debug.stop_at = "app_main".into();
            files.add(
                "CMakeLists.txt",
                &include_str!("../../../firmware/esp-idf/CMakeLists.txt")
                    .replace("project(esp-tasks)", &format!("project({name})")),
            )?;
            files.add(
                "sdkconfig.defaults",
                &format!(
                    "CONFIG_IDF_TARGET=\"{}\"\n",
                    crate::esp_target(starter.chip).unwrap()
                ),
            )?;
            files.add(
                "main/CMakeLists.txt",
                "idf_component_register(SRCS \"main.c\" INCLUDE_DIRS \".\")\n",
            )?;
            files.add("main/main.c","#include <stdio.h>\n\nvoid app_main(void)\n{\n    puts(\"Hello from Blinkwright!\");\n}\n")?;
        }
        Recipe::Pico => {
            project.target.board = starter.id.into();
            files.add(
                "CMakeLists.txt",
                &include_str!("../templates/pico.cmake").replace("@NAME@", name),
            )?;
            files.add("src/main.c", include_str!("../templates/pico.c"))?;
        }
        Recipe::Demo => {
            arm(
                files,
                include_str!("../../../firmware/demo/CMakePresets.json"),
            )?;
            project.debug.probe = "emulator".into();
            project.build.program = "build/motor-control.elf".into();
            macro_rules! copy { ($($path:literal),*) => { $(files.add($path,include_str!(concat!("../../../firmware/demo/",$path)))?;)* }; }
            copy!(
                "CMakeLists.txt",
                "stm32f407.ld",
                "src/startup.c",
                "src/board.c",
                "src/motor.c",
                "src/motor.h",
                "src/rtt.c",
                "src/rtt.h",
                "src/main.c"
            );
        }
    }
    let text = toml::to_string_pretty(&project).map_err(io::Error::other)?;
    files.add(crate::FILE_NAME, &text)
}

fn start_stm32(files: &mut Files<'_>, project: &mut Project, options: &Creation) -> io::Result<()> {
    if !options.probe.is_empty() {
        project.debug.probe = options.probe.clone();
    }
    project.build.program = "build/firmware.elf".into();
    if options.release {
        project.build.program = "build/release/firmware.elf".into();
        project.build.command = "cmake --preset release && cmake --build --preset release".into();
    }
    arm(files, include_str!("../templates/presets.json"))
}

/// The build lines that all projects for an STM32 have.
fn arm_cmake(name: &str, core: &str, options: &Creation) -> String {
    let optimization = if options.optimization.is_empty() {
        crate::compiler::PROFILE.into()
    } else {
        format!("-{}", options.optimization)
    };
    include_str!("../templates/arm.cmake")
        .replace("@NAME@", name)
        .replace("@CORE@", core)
        .replace("@OPTIMIZATION@", &optimization)
        .replace("@ANALYZE@", if options.analyze { "ON" } else { "OFF" })
        .replace("@DEFINES@", &options.defines.join(" "))
}

/// How a build finds ST's drivers and brings them into the project.
fn hal_cmake(cube: Cube, drivers: &str, rest: &str) -> String {
    let text = include_str!("../templates/hal.cmake").to_owned() + rest;
    text.replace("@DRIVERS@", drivers)
        .replace("@VERSION@", cube.version)
        .replace("@FAMILY@", cube.family)
        .replace("@LOWER@", &cube.family.to_ascii_lowercase())
        .replace("@DEVICE@", cube.device)
}

fn generate_hal(
    files: &mut Files<'_>,
    name: &str,
    (chip, board): (&Chip, Option<&Board>),
    starter: &Starter,
    options: &Creation,
) -> io::Result<()> {
    let cube = starter
        .cube
        .ok_or_else(|| io::Error::other("no drivers of ST"))?;
    let lower = cube.family.to_ascii_lowercase();
    let startup = chip.startup();
    let cmake = arm_cmake(name, &chip.compiler_words(), options)
        .replace(
            &format!("project({name} C)"),
            &format!("project({name} C ASM)"),
        )
        .replace("src/startup.c", "src/runtime.c");
    let linker = serde_json::json!({ "c_heap": true, "gc_sections": true, "nano": true });
    let cmake = crate::compiler::patch(Path::new("CMakeLists.txt"), &cmake, linker)
        .map_err(io::Error::other)?;
    let drivers = cube.drivers(files, Some(&startup))?;
    let note = match chip.supply(board) {
        Some(_) => "",
        None => {
            "# Name how your board feeds the core, such as USE_PWR_DIRECT_SMPS_SUPPLY. All\n\
             # names are in system_stm32h7xx.c. A wrong one can lock out the debugger, so\n\
             # look at the schematic. Until then, the supply stays as after a reset.\n"
        }
    };
    let rest = include_str!("../templates/hal_all.cmake")
        .replace("@CORE_NAME@", chip.core_name())
        .replace("@SUPPLY@", chip.supply(board).unwrap_or(""))
        .replace("@SUPPLY_NOTE@", note)
        .replace("@STARTUP@", &startup)
        .replace("@MISSING@", &chip.missing().join(" "));
    let cmake = cmake + &hal_cmake(cube, &drivers, &rest);
    files.add("CMakeLists.txt", &cmake)?;
    let settings = format!("Inc/stm32{lower}xx_hal_conf_template.h");
    let settings = files
        .folder
        .join(format!("Drivers/STM32{}xx_HAL_Driver", cube.family))
        .join(settings);
    if settings.is_file() {
        // Without the drivers, the first build writes it.
        let mut text = fs::read_to_string(settings)?;
        for module in chip.missing() {
            let line = format!("#define HAL_{module}_MODULE_ENABLED");
            text = text.replace(&line, &format!("/* {line} */"));
        }
        files.add(&format!("src/stm32{lower}xx_hal_conf.h"), &text)?;
    }
    files.add("src/runtime.c", include_str!("../templates/hal_runtime.c"))?;
    let own = board.and_then(|board| board.light).unwrap_or_default();
    let light = match options.light.as_str() {
        "" => own,
        wanted => wanted,
    };
    files.add("src/main.c", &hal_main(&lower, light)?)?;
    let (heap, stack) = chip.reserve();
    let script = include_str!("../templates/hal.ld")
        .replace("@CHIP@", &chip.name)
        .replace("@HEAP@", heap)
        .replace("@STACK@", stack)
        .replace("@FLASH@", &chip.flash_kib.to_string())
        .replace("@RAM@", &chip.ram_kib.to_string())
        .replace("@START@", &format!("{:#010x}", chip.ram_start));
    files.add("memory.ld", &script)
}

fn hal_main(lower: &str, light: &str) -> io::Result<String> {
    let (mut start, mut toggle) = (String::new(), String::new());
    if !light.is_empty() {
        let (port, pin) = hal::pin(light).map_err(io::Error::other)?;
        start = format!(
            "    __HAL_RCC_GPIO{port}_CLK_ENABLE();
    GPIO_InitTypeDef light = {{
        .Pin = GPIO_PIN_{pin},
        .Mode = GPIO_MODE_OUTPUT_PP,
        .Pull = GPIO_NOPULL,
        .Speed = GPIO_SPEED_FREQ_LOW,
    }};
    HAL_GPIO_Init(GPIO{port}, &light);
"
        );
        toggle = format!("        HAL_GPIO_TogglePin(GPIO{port}, light.Pin);\n");
    }
    Ok(include_str!("../templates/hal_start.c")
        .replace("@LOWER@", lower)
        .replace("@LIGHT@", &start)
        .replace("@TOGGLE@", &toggle))
}

fn generate_stm32(
    files: &mut Files<'_>,
    name: &str,
    layout: Layout,
    starter: &Starter,
    blink: bool,
    options: &Creation,
) -> io::Result<()> {
    let Layout { flash, ram, m0 } = layout;
    let (core, clock, enable, port, pin) = if m0 {
        ("cortex-m0", "0x40021014u", "18", "0x48000400u", "3")
    } else {
        ("cortex-m4", "0x40023830u", "0", "0x40020000u", "5")
    };
    let mut cmake = arm_cmake(name, core, options);
    // Without a heap, a program with printf or malloc does not link.
    let linker = serde_json::json!({
        "c_heap": true,
        "gc_sections": blink && starter.cube.is_some(),
    });
    cmake = crate::compiler::patch(Path::new("CMakeLists.txt"), &cmake, linker)
        .map_err(io::Error::other)?;
    let main = if !blink {
        include_str!("../templates/empty.c").to_owned()
    } else if let Some(cube) = starter.cube {
        let lower = cube.family.to_ascii_lowercase();
        let rest = include_str!("../templates/hal_blink.cmake");
        cmake.push_str(&hal_cmake(cube, &cube.drivers(files, None)?, rest));
        files.add(
            &format!("src/stm32{lower}xx_hal_conf.h"),
            &include_str!("../templates/hal_conf.h").replace("@LOWER@", &lower),
        )?;
        include_str!("../templates/hal_blink.c")
            .replace("@LOWER@", &lower)
            .replace("@BANK@", if m0 { "B" } else { "A" })
    } else {
        include_str!("../templates/blink.c")
            .replace("@CLOCK@", clock)
            .replace("@ENABLE@", enable)
            .replace("@PORT@", port)
    };
    files.add("CMakeLists.txt", &cmake)?;
    files.add("src/main.c", &main.replace("@PIN@", pin))?;
    let mut script = concat!(
        include_str!("../../../firmware/boards/common/memory.ld.in"),
        include_str!("../templates/bounds.ld")
    )
    .replace("@FLASH@", &format!("{flash}K"))
    .replace("@RAM@", &format!("{ram}K"))
    .replace("${START}", "0x08000000")
    .replace("${FLASH}", &format!("{flash}K"))
    .replace("${RAM}", &format!("{ram}K"));
    if let Some(ccm) = starter.memory_layout().and_then(|l| l.ccm) {
        script = script.replacen(
            "    RAM   ",
            &format!(
                "    CCMRAM (rw) : ORIGIN = {:#010X}, LENGTH = {}K\n    RAM   ",
                ccm.origin,
                ccm.length / 1024
            ),
            1,
        );
        script.push_str("ASSERT(ORIGIN(CCMRAM) >= 0x10000000 && ORIGIN(CCMRAM) + LENGTH(CCMRAM) <= 0x10010000, \"CCMRAM exceeds device limits\")\n");
    }
    files.add("memory.ld", &script)?;
    files.add("src/startup.c", include_str!("../templates/startup.c"))?;
    Ok(())
}

fn arm(files: &mut Files<'_>, presets: &str) -> io::Result<()> {
    files.add("CMakePresets.json", presets)?;
    files.add(
        "arm-none-eabi.cmake",
        include_str!("../../../firmware/demo/arm-none-eabi.cmake"),
    )
}

pub(crate) fn validate_defines(defines: &[String]) -> Result<(), String> {
    let mut keys = std::collections::BTreeSet::new();
    if defines.len() > 128 {
        return Err("Use at most 128 preprocessor definitions.".into());
    }
    for item in defines {
        let (key, value) = item.split_once('=').unwrap_or((item, "1"));
        if item.len() > 256
            || key.is_empty()
            || key.as_bytes()[0].is_ascii_digit()
            || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            || value.is_empty()
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
            || matches!(key, "PUBLIC" | "PRIVATE" | "INTERFACE")
            || !keys.insert(key)
        {
            return Err("Use distinct C identifiers with optional simple values, such as LED=1 or USE_UART.".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_customization_before_creating_a_folder() {
        let root = crate::tests::folder("create-options");
        for bad in ["A;bad", "A=$(cmd)", "A=1)", "1B", "A=", "PUBLIC", "A=\n"] {
            let options = Creation {
                defines: vec![bad.to_owned()],
                ..Default::default()
            };
            assert!(options.create(&root, "test", "stm32f401cc").is_err());
            assert!(!root.join("test").exists());
        }
        let mut options = Creation {
            zephyr_board: "nrf52840dk/nrf52840".into(),
            ..Default::default()
        };
        let dir = options.create(&root, "nordic", "zephyr").unwrap();
        let p = Project::load(&dir).unwrap();
        assert_eq!(
            crate::build_command(&dir, &p).unwrap(),
            "west build -p auto -b nrf52840dk/nrf52840"
        );
        for bad in ["../other", "board;run", "--target", "a//b"] {
            options.zephyr_board = bad.into();
            assert!(options.create(&root, "bad", "zephyr").is_err());
            assert!(!root.join("bad").exists());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn esp_starters_select_the_exact_family() {
        for chip in crate::ESP_CHIPS {
            let target = crate::esp_target(chip).unwrap();
            let entry = starter(&target).unwrap();
            assert_eq!(entry.chip, chip);
            assert!(entry.esp_compiler().is_some());
        }
    }

    #[test]
    fn a_hal_project_can_be_written_for_every_header() {
        let folder = crate::tests::folder("hal");
        let mut devices = std::collections::BTreeSet::new();
        let options = Creation {
            light: "PB3".into(),
            ..Default::default()
        };
        for starter in hal_starters() {
            let Recipe::Hal(chip, _) = starter.recipe else {
                panic!("{} has another recipe", starter.id);
            };
            if !devices.insert(chip.device) {
                continue;
            }
            let path = options.create(&folder, starter.id, starter.id).unwrap();
            assert_eq!(Project::load(&path).unwrap().target.chip, chip.part());
            for file in ["CMakeLists.txt", "memory.ld", "src/main.c"] {
                let text = fs::read_to_string(path.join(file)).unwrap();
                assert!(!text.contains('@'), "{}: {file}", starter.id);
            }
            let cmake = fs::read_to_string(path.join("CMakeLists.txt")).unwrap();
            assert!(cmake.contains(&format!("USE_HAL_DRIVER {}", chip.device)));
            assert!(crate::compiler::read(&path.join("CMakeLists.txt"), &cmake).is_ok());
            fs::remove_dir_all(path).unwrap();
        }
        assert!(devices.len() > 250, "{}", devices.len());
        for (id, light) in [("stm32g071rb-hal", "PA13"), ("stm32f401re", "PA5")] {
            let options = Creation {
                light: light.into(),
                ..Default::default()
            };
            assert!(options.create(&folder, "bad", id).is_err());
            assert!(!folder.join("bad").exists());
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn all_starters_are_standalone() {
        let folder = crate::tests::folder("starters");
        for (i, s) in STARTERS.iter().enumerate() {
            let name = format!("example-{i}");
            let path = create_project(&folder, &name, s.id).unwrap();
            let p = Project::load(&path).unwrap();
            assert_eq!(p.target.chip, s.chip);
            if matches!(s.recipe, Recipe::Stm32 { blink: false, .. }) {
                assert!(p.target.board.is_empty());
                assert_eq!(
                    fs::read_to_string(path.join("src/main.c")).unwrap(),
                    include_str!("../templates/empty.c")
                );
            }
            if let Some(cube) = s.cube {
                let cmake = fs::read_to_string(path.join("CMakeLists.txt")).unwrap();
                assert!(cmake.contains(cube.device) && cmake.contains(cube.version));
                assert!(!cmake.contains('@'));
                let main = fs::read_to_string(path.join("src/main.c")).unwrap();
                assert!(main.contains("HAL_Init()") && !main.contains('@'));
                assert!(
                    path.join(format!(
                        "src/stm32{}xx_hal_conf.h",
                        cube.family.to_ascii_lowercase()
                    ))
                    .is_file()
                );
                assert_eq!(
                    path.join("Drivers/package.xml").is_file(),
                    tools::cube_available(cube.family, cube.version, cube.device)
                );
            }
            let command = crate::build_command(&path, &p).unwrap();
            let prefix = match s.recipe {
                Recipe::Esp => "idf.py set-target",
                Recipe::Zephyr { blink: false } => {
                    assert!(p.target.board.is_empty());
                    assert!(
                        !fs::read_to_string(path.join("src/main.c"))
                            .unwrap()
                            .contains("gpio")
                    );
                    "west build"
                }
                Recipe::Zephyr { blink: true } => "west build -p auto -b nrf52dk/nrf52832",
                Recipe::Pico => "cmake -S . -B build -G Ninja -DPICO_BOARD=pico",
                _ => "cmake --preset debug",
            };
            assert!(command.starts_with(prefix), "{command}");
            assert!(create_project(&folder, &name, s.id).is_err());
            assert_eq!(Project::load(&path).unwrap(), p);
        }
        for name in [
            "",
            "..",
            "../escape",
            "A/B",
            "C:\\bad",
            "aux",
            "COM1",
            "a;echo",
            "a b",
        ] {
            assert!(create_project(&folder, name, "emulator").is_err());
        }
        assert!(create_project(&folder, "unknown", "bad").is_err());
        assert!(!folder.join("unknown").exists());
        fs::remove_dir_all(folder).unwrap();
    }
}
