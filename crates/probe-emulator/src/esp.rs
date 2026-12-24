//! The emulated ESP32 chips. They need QEMU from Espressif, and start only
//! from a file with the whole content of their flash.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

use probe::{
    Architecture, Error, Result,
    esp::{self, Family},
};

/// Large enough for all usual programs.
const FLASH: usize = 4 << 20;

/// The families that QEMU knows.
const EMULATED: [&str; 3] = ["esp32", "esp32c3", "esp32s3"];

pub struct Esp {
    /// QEMU uses its short name too.
    pub family: Family,
    program: PathBuf,
    flash: PathBuf,
    fuses: PathBuf,
}

impl Esp {
    /// `None` if the chip is something else.
    pub fn find(chip: &str) -> Option<Result<Self>> {
        if !esp::is_esp(chip) {
            return None;
        }
        let family = Family::of(chip).filter(|family| EMULATED.contains(&family.id));
        let Some(family) = family else {
            return Some(Err(Error::Unsupported(format!(
                "Espressif's QEMU cannot emulate {chip}; it can emulate ESP32, ESP32-C3 and \
                 ESP32-S3"
            ))));
        };
        Some(Self::new(family))
    }

    fn new(family: Family) -> Result<Self> {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let name = match family.architecture {
            Architecture::RiscV => "qemu-system-riscv32",
            _ => "qemu-system-xtensa",
        };
        let program = tools::esp_idf().and_then(|idf| idf.program(name));
        let program = program.filter(|_| tools::has_emulator_libraries());
        let program = program.ok_or_else(|| {
            if cfg!(target_os = "linux") {
                return Error::VendorLibrary(
                    "the ESP32 emulator is missing. Install it in Settings → Tools, or with \
                     `blinkwright install esp-emulator`"
                        .into(),
                );
            }
            let tool = name.replace("system-", "");
            Error::VendorLibrary(format!(
                "the emulator for this chip is missing. Install it with ESP-IDF: \
                 python tools/idf_tools.py install {tool}"
            ))
        })?;
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let file = |what: &str| {
            let name = format!("blinkwright-{}-{number}.{what}", std::process::id());
            std::env::temp_dir().join(name)
        };
        let esp = Self {
            family,
            program,
            flash: file("flash"),
            fuses: file("fuses"),
        };
        write(&esp.fuses, &fuses(family.id))?;
        write(&esp.flash, &vec![0xFF; FLASH])?;
        Ok(esp)
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    pub fn arguments(&self) -> Vec<String> {
        let machine = self.family.id;
        // QEMU reads a comma as the end, unless there are two.
        let path = |path: &Path| path.display().to_string().replace(',', ",,");
        let mut arguments = vec![
            "-drive".into(),
            format!("file={},if=mtd,format=raw", path(&self.flash)),
            "-drive".into(),
            format!("file={},if=none,format=raw,id=efuse", path(&self.fuses)),
            "-global".into(),
            format!("driver=nvram.{machine}.efuse,property=drive,value=efuse"),
            // Nobody feeds the watchdog while the program is halted.
            "-global".into(),
            format!("driver=timer.{machine}.timg,property=wdt_disable,value=true"),
        ];
        // Without this, the emulator hangs at a watchpoint on a Mac.
        if cfg!(target_os = "macos") {
            arguments.extend(["-accel".into(), "tcg,split-wx=on".into()]);
        }
        arguments.extend(match machine {
            "esp32" => ["-m".to_owned(), "4M".into()],
            "esp32s3" => ["-m".into(), "32M".into()],
            _ => ["-nodefaults".into(), "-no-user-config".into()],
        });
        arguments
    }

    /// Makes the content of the flash for the next start.
    pub fn write(&self, elf: &Path) -> Result<()> {
        let mut flash = vec![0xFF; FLASH];
        for (offset, file) in esp::images(elf)? {
            let wrong =
                |what: &dyn std::fmt::Display| Error::Target(format!("{}: {what}", file.display()));
            let content = fs::read(&file).map_err(|error| wrong(&error))?;
            let start = offset as usize;
            let end = start + content.len();
            if end > flash.len() {
                let larger = [8, 16, 32].map(|mega| mega << 20);
                let size = larger.into_iter().find(|size| end <= *size);
                flash.resize(size.ok_or_else(|| wrong(&"it is too large"))?, 0xFF);
            }
            flash[start..end].copy_from_slice(&content);
        }
        write(&self.flash, &flash)
    }
}

impl Drop for Esp {
    fn drop(&mut self) {
        fs::remove_file(&self.flash).ok();
        fs::remove_file(&self.fuses).ok();
    }
}

fn write(file: &Path, content: &[u8]) -> Result<()> {
    fs::write(file, content).map_err(|error| Error::Target(format!("{}: {error}", file.display())))
}

/// QEMU does not describe the registers of Xtensa cores. These are the numbers
/// of Espressif's debugger. `a0` to `a15` are parts of the ring.
pub fn register_numbers(machine: &str) -> Option<HashMap<String, u32>> {
    let (epc1, cause, address) = match machine {
        "esp32" => (116, 143, 149),
        "esp32s3" => (139, 166, 172),
        _ => return None,
    };
    let named = [
        ("pc", 0),
        ("sar", 68),
        ("windowbase", 69),
        ("windowstart", 70),
        ("ps", 73),
        ("epc1", epc1),
        ("exccause", cause),
        ("excvaddr", address),
    ];
    let named = named.map(|(name, number)| (name.to_owned(), number));
    let ring = (0..64).map(|number| (format!("ar{number}"), number + 1));
    Some(named.into_iter().chain(ring).collect())
}

/// The memory with the version of the chip. Programs refuse very old ones.
fn fuses(machine: &str) -> Vec<u8> {
    if machine == "esp32" {
        let mut fuses = vec![0; 120];
        (fuses[13], fuses[22]) = (0x80, 0x10);
        return fuses;
    }
    let mut fuses = vec![0; 1024];
    fuses[38] = 0x0C;
    fuses
}
