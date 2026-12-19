//! Offline tool discovery shared by the three project pickers. No SDK scripts
//! run during discovery, including those in an unfamiliar workspace.
use project::{Starter, System};
use serde::Serialize;
use std::path::Path;
use tools::Tool;

#[derive(Debug, Serialize)]
pub struct Check {
    pub name: &'static str,
    pub purpose: &'static str,
    pub found: bool,
    pub website: &'static str,
    pub download_bytes: Option<u64>,
    pub install: Option<&'static str>,
}

impl Check {
    fn host(tool: Tool, purpose: &'static str, compiler: Option<&Path>) -> Self {
        let custom = if tool == Tool::Compiler {
            compiler
        } else {
            None
        };
        let found = tools::find(tool, custom).is_some();
        let package = if found || custom.is_some() {
            None
        } else {
            tools::download(tool)
        };
        let install = match (package, tool) {
            (Some(_), Tool::Compiler) => Some("blinkwright install compiler"),
            (Some(_), Tool::Cmake) => Some("blinkwright install cmake"),
            (Some(_), Tool::Ninja) => Some("blinkwright install ninja"),
            _ => None,
        };
        Self {
            name: tool.name(),
            purpose,
            found,
            website: tool.website(),
            download_bytes: package.map(|p| p.size),
            install,
        }
    }

    fn sdk(name: &'static str, purpose: &'static str, found: bool, website: &'static str) -> Self {
        Self {
            name,
            purpose,
            found,
            website,
            download_bytes: None,
            install: None,
        }
    }

    pub fn summary(&self) -> String {
        let state = if self.found { "Found" } else { "Missing" };
        let mut line = format!("{state} · {} ({})", self.name, self.purpose);
        if let Some(size) = self.download_bytes {
            line.push_str(&format!(" · {:.1} MB", size as f64 / 1e6));
        }
        line
    }
}

pub fn check(folder: &Path, starter: &Starter) -> Vec<Check> {
    let compiler = settings::folder()
        .and_then(|f| settings::Settings::load(&f.join("settings.toml")).ok())
        .and_then(|s| s.tools.compiler);
    inspect(folder, starter, compiler.as_deref())
}

pub fn inspect(folder: &Path, starter: &Starter, compiler: Option<&Path>) -> Vec<Check> {
    let host = |tool, role| Check::host(tool, role, compiler);
    let mut list = Vec::new();
    match starter.system() {
        System::Other => {
            list.push(host(Tool::Compiler, "build"));
            list.push(host(Tool::Cmake, "build"));
            list.push(host(Tool::Ninja, "build"));
            if starter.emulated() {
                list.push(host(Tool::Emulator, "debug"));
            } else {
                list.push(host(Tool::StProgrammer, "ST-LINK flash"));
                list.push(host(Tool::JLink, "J-Link alternative"));
            }
        }
        System::Zephyr => {
            const GUIDE: &str = "https://docs.zephyrproject.org/latest/develop/getting_started/";
            list.push(Check::sdk(
                "Zephyr workspace",
                "build",
                tools::zephyr_workspace(folder).is_some(),
                GUIDE,
            ));
            list.push(Check::sdk(
                "west and toolchain",
                "build",
                tools::zephyr(folder, compiler).is_ok(),
                GUIDE,
            ));
            list.push(host(Tool::Cmake, "build"));
            list.push(host(Tool::Ninja, "build"));
            list.push(host(Tool::JLink, "J-Link debug"));
        }
        System::EspIdf => {
            const GUIDE: &str = "https://docs.espressif.com/projects/esp-idf/";
            let idf = tools::esp_idf();
            list.push(Check::sdk("ESP-IDF", "build", idf.is_some(), GUIDE));
            list.push(Check::sdk(
                "ESP-IDF Python",
                "build",
                idf.as_ref().and_then(|idf| idf.python()).is_some(),
                GUIDE,
            ));
            let compiler = starter
                .esp_compiler()
                .expect("ESP-IDF starters have a known architecture");
            let executable = format!("{compiler}{}", std::env::consts::EXE_SUFFIX);
            let found = idf.as_ref().is_some_and(|idf| {
                idf.compilers()
                    .iter()
                    .any(|folder| folder.join(&executable).is_file())
            });
            list.push(Check::sdk(compiler, "build", found, GUIDE));
            list.push(Check::sdk(
                "OpenOCD",
                "debug",
                idf.as_ref()
                    .and_then(|idf| idf.program("openocd"))
                    .is_some(),
                GUIDE,
            ));
        }
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_compilers_and_respects_an_explicit_path() {
        let folder = std::env::temp_dir();
        let checks = |id| {
            inspect(
                &folder,
                project::starter(id).unwrap(),
                Some(&folder.join("missing-gcc-for-blinkwright")),
            )
        };
        let demo = checks("emulator");
        assert!(!demo[0].found && demo[0].install.is_none());
        assert!(demo.iter().any(|c| c.name == "QEMU"));
        let board = checks("nucleo-f401re");
        assert!(board.iter().any(|c| c.name == "STM32CubeProgrammer"));
        assert!(!board.iter().any(|c| c.name == "QEMU"));
        for (id, compiler) in [
            ("esp32", "xtensa-esp-elf-gcc"),
            ("esp32c6-feather", "riscv32-esp-elf-gcc"),
        ] {
            let esp = checks(id);
            assert!(esp.iter().any(|c| c.name == compiler));
            assert!(!esp.iter().any(|c| c.name == Tool::Compiler.name()));
        }
    }
}
