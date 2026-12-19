//! Offline starters. All clients share the same catalog and validation.
use crate::Project;
use serde::Serialize;
use std::{
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Serialize)]
pub struct Starter {
    pub id: &'static str,
    pub label: &'static str,
    pub chip: &'static str,
    pub framework: &'static str,
    pub tools: &'static str,
    #[serde(skip)]
    recipe: Recipe,
}

#[derive(Clone, Copy)]
enum Recipe {
    Nucleo {
        flash: &'static str,
        ram: &'static str,
        m0: bool,
    },
    Zephyr,
    Esp,
    Demo,
}

const fn nucleo(
    id: &'static str,
    label: &'static str,
    chip: &'static str,
    flash: &'static str,
    ram: &'static str,
    m0: bool,
) -> Starter {
    Starter {
        id,
        label,
        chip,
        framework: "bare-metal",
        tools: "Arm GNU, CMake, Ninja. ST-LINK programming needs STM32CubeProgrammer",
        recipe: Recipe::Nucleo { flash, ram, m0 },
    }
}

pub const STARTERS: &[Starter] = &[
    Starter {
        id: "emulator",
        label: "STM32F407 · Motor demo in QEMU",
        chip: "STM32F407VG",
        framework: "bare-metal",
        tools: "Arm GNU, CMake, Ninja, QEMU for Arm",
        recipe: Recipe::Demo,
    },
    nucleo(
        "nucleo-f031k6",
        "NUCLEO-F031K6 · Blink",
        "STM32F031K6",
        "32K",
        "4K",
        true,
    ),
    nucleo(
        "nucleo-f401re",
        "NUCLEO-F401RE · Blink",
        "STM32F401RE",
        "512K",
        "96K",
        false,
    ),
    nucleo(
        "nucleo-f446re",
        "NUCLEO-F446RE · Blink",
        "STM32F446RE",
        "512K",
        "128K",
        false,
    ),
    Starter {
        id: "nrf52dk/nrf52832",
        label: "nRF52 DK · Zephyr blink",
        chip: "nRF52832_xxAA",
        framework: "zephyr",
        tools: "Zephyr workspace, west, SDK and J-Link for debugging",
        recipe: Recipe::Zephyr,
    },
    Starter {
        id: "esp32c6-feather",
        label: "ESP32-C6 Feather · ESP-IDF hello",
        chip: "ESP32-C6",
        framework: "esp-idf",
        tools: "ESP-IDF with ESP32-C6 support",
        recipe: Recipe::Esp,
    },
    Starter {
        id: "esp32",
        label: "ESP32 · ESP-IDF hello",
        chip: "ESP32",
        framework: "esp-idf",
        tools: "ESP-IDF and a JTAG adapter for debugging",
        recipe: Recipe::Esp,
    },
];

impl Starter {
    pub fn system(self) -> crate::System {
        match self.recipe {
            Recipe::Zephyr => crate::System::Zephyr,
            Recipe::Esp => crate::System::EspIdf,
            Recipe::Nucleo { .. } | Recipe::Demo => crate::System::Other,
        }
    }

    pub fn esp_compiler(self) -> Option<&'static str> {
        match probe::esp::Family::of(self.chip)?.architecture {
            probe::Architecture::Xtensa => Some("xtensa-esp-elf-gcc"),
            probe::Architecture::RiscV => Some("riscv32-esp-elf-gcc"),
            probe::Architecture::Arm => None,
        }
    }

    pub fn emulated(self) -> bool {
        matches!(self.recipe, Recipe::Demo)
    }
}

pub fn starter(id: &str) -> Result<&'static Starter, String> {
    STARTERS
        .iter()
        .find(|s| s.id == id)
        .ok_or_else(|| "Unknown board. Run blinkwright starters to list the choices.".into())
}

pub fn create_project(parent: &Path, name: &str, id: &str) -> Result<PathBuf, String> {
    let starter = starter(id)?;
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
    if let Err(e) = generate(&mut files, starter, name) {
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
        let path = self.folder.join(path);
        if let Some(dir) = path.parent()
            && dir != self.folder
            && !self.created.iter().any(|p| p == dir)
        {
            fs::create_dir(dir)?;
            self.created.push(dir.to_owned());
        }
        let mut file = fs::File::create_new(&path)?;
        self.created.push(path);
        file.write_all(text.as_bytes())
    }
}

fn generate(files: &mut Files<'_>, starter: &Starter, name: &str) -> io::Result<()> {
    let mut project = Project::default();
    project.project.name = name.into();
    project.target.chip = starter.chip.into();
    files.add(".gitignore", "/build/\n/sdkconfig.old\n")?;
    match starter.recipe {
        Recipe::Nucleo { flash, ram, m0 } => {
            arm(files)?;
            project.build.program = "build/firmware.elf".into();
            let (core, clock, enable, port, pin) = if m0 {
                ("cortex-m0", "0x40021014u", "18", "0x48000400u", "3")
            } else {
                ("cortex-m4", "0x40023830u", "0", "0x40020000u", "5")
            };
            files.add(
                "CMakeLists.txt",
                &include_str!("../templates/arm.cmake")
                    .replace("@NAME@", name)
                    .replace("@CORE@", core),
            )?;
            files.add(
                "memory.ld",
                &include_str!("../../../firmware/boards/common/memory.ld.in")
                    .replace("${START}", "0x08000000")
                    .replace("${FLASH}", flash)
                    .replace("${RAM}", ram),
            )?;
            files.add("src/startup.c", include_str!("../templates/startup.c"))?;
            files.add(
                "src/main.c",
                &include_str!("../templates/blink.c")
                    .replace("@CLOCK@", clock)
                    .replace("@ENABLE@", enable)
                    .replace("@PORT@", port)
                    .replace("@PIN@", pin),
            )?;
        }
        Recipe::Zephyr => {
            project.target.board = starter.id.into();
            files.add(
                "CMakeLists.txt",
                &include_str!("../../../firmware/zephyr/CMakeLists.txt")
                    .replace("project(threads)", &format!("project({name})")),
            )?;
            files.add("prj.conf", "CONFIG_GPIO=y\nCONFIG_DEBUG_OPTIMIZATIONS=y\n")?;
            files.add("src/main.c", include_str!("../templates/zephyr.c"))?;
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
        Recipe::Demo => {
            arm(files)?;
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

fn arm(files: &mut Files<'_>) -> io::Result<()> {
    files.add(
        "CMakePresets.json",
        include_str!("../../../firmware/demo/CMakePresets.json"),
    )?;
    files.add(
        "arm-none-eabi.cmake",
        include_str!("../../../firmware/demo/arm-none-eabi.cmake"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_starters_are_standalone() {
        let folder = crate::tests::folder("starters");
        for (i, s) in STARTERS.iter().enumerate() {
            let name = format!("example-{i}");
            let path = create_project(&folder, &name, s.id).unwrap();
            let p = Project::load(&path).unwrap();
            assert_eq!(p.target.chip, s.chip);
            let command = crate::build_command(&path, &p).unwrap();
            let prefix = match s.recipe {
                Recipe::Esp => "idf.py set-target",
                Recipe::Zephyr => "west build -p auto -b nrf52dk/nrf52832",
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
