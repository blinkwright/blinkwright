//! Debugs on an emulated chip, without a board. Uses QEMU.
//!
//! QEMU has two interfaces, and both are needed. The GDB protocol controls the
//! core, but any request stops a running program. The machine protocol reads
//! memory while the program runs.

mod address;
mod esp;
mod gdb;
mod monitor;
mod options;
mod outside;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use address::Address;
use esp::Esp;
use gdb::Gdb;
use monitor::Monitor;
use options::Options;
use outside::Outside;
use probe::{
    Architecture, Error, Halt, Probe, Register, Result, Watchpoint, WatchpointLimits,
    external::Loader,
    image::{self, Part},
    nordic,
    process::Process,
};
use tools::Tool;

/// Boards of QEMU, by the start of the chip name.
const MACHINES: [(&str, &str); 10] = [
    ("STM32F405", "netduinoplus2"),
    ("STM32F407", "netduinoplus2"),
    ("STM32L475", "b-l475e-iot01a"),
    ("STM32F205", "netduino2"),
    ("STM32F100", "stm32vldiscovery"),
    ("NRF51", "microbit"),
    // Boards of Arm for programs without a real chip, as Zephyr names them.
    ("AN385", "mps2-an385"),
    ("AN386", "mps2-an386"),
    ("AN500", "mps2-an500"),
    ("AN521", "mps2-an521"),
];

pub struct Emulator {
    qemu: Qemu,
    machine: &'static str,
    /// What the ESP32 chips need in addition.
    esp: Option<Esp>,
    /// Those of the STM32F405 and F407.
    options: Option<Options>,
    /// Where the program asks the debugger for something. A real core halts
    /// there by itself, the emulated one crashes.
    requests: BTreeSet<u32>,
    /// A flash memory beside the chip.
    outside: Option<Outside>,
}

/// The running program and both connections to it.
struct Qemu {
    gdb: Gdb,
    monitor: Monitor,
    /// Ends with this.
    _process: Process,
}

/// The QEMU board for a chip. The F405 stands in for the very similar F407.
pub fn machine(chip: &str) -> Option<&'static str> {
    let chip = chip.to_ascii_uppercase();
    MACHINES
        .iter()
        .find(|(prefix, _)| chip.starts_with(prefix))
        .map(|(_, machine)| *machine)
}

fn find() -> Result<PathBuf> {
    tools::find(Tool::Emulator, None).ok_or_else(|| {
        Error::VendorLibrary("QEMU is not installed. The emulated chip needs it".into())
    })
}

impl Emulator {
    fn empty_flash(&mut self) -> Result<()> {
        let empty = vec![0xFF; options::FLASH_SIZE as usize];
        self.qemu.gdb.write_memory(options::FLASH, &empty)
    }

    /// Starts the emulator with a halted core and no program.
    pub fn open(chip: &str, loader: Option<Loader>) -> Result<Self> {
        if let Some(esp) = Esp::find(chip) {
            let esp = esp?;
            return Ok(Self {
                qemu: Qemu::start(esp.program(), esp.family.id, &esp.arguments())?,
                machine: esp.family.id,
                esp: Some(esp),
                options: None,
                requests: BTreeSet::new(),
                outside: None,
            });
        }
        let machine = machine(chip).ok_or_else(|| {
            Error::Unsupported(format!(
                "QEMU cannot emulate {chip}; it can emulate STM32F405, F407, L475, F205, F100, \
                 nRF51, ESP32, ESP32-C3, ESP32-S3, and the boards MPS2 of Arm"
            ))
        })?;
        let qemu = Qemu::start(&find()?, machine, &[])?;
        qemu.monitor.check_version()?;
        Ok(Self {
            qemu,
            machine,
            esp: None,
            options: (machine == "netduinoplus2").then(Options::new),
            requests: BTreeSet::new(),
            outside: loader.map(Outside::new),
        })
    }

    /// Halts at each `BKPT 0xAB`. The same bytes in data do no harm.
    fn catch_requests(&mut self, parts: &[Part]) -> Result<()> {
        const REQUEST: [u8; 2] = [0xAB, 0xBE];
        for address in std::mem::take(&mut self.requests) {
            self.qemu.gdb.breakpoint(false, address)?;
        }
        for part in parts {
            let from = part.address % 2;
            let halves = part.data[from as usize..].as_chunks().0.iter();
            let places = (part.address + from..).step_by(2).zip(halves);
            for (address, _) in places.filter(|(_, half)| **half == REQUEST) {
                self.qemu.gdb.breakpoint(true, address)?;
                self.requests.insert(address);
            }
        }
        Ok(())
    }

    fn is_nordic(&self) -> bool {
        self.machine == "microbit"
    }
}

impl Qemu {
    fn start(program: &Path, machine: &str, more: &[String]) -> Result<Self> {
        let (for_gdb, for_monitor) = (Address::new()?, Address::new()?);
        let (gdb_server, monitor_server) = (for_gdb.server(), for_monitor.server());
        let own = [
            "-M",
            machine,
            "-S",
            "-display",
            "none",
            "-serial",
            "none",
            "-monitor",
            "none",
            "-gdb",
            &gdb_server,
            "-qmp",
            &monitor_server,
        ];
        let arguments = own.map(str::to_owned).into_iter().chain(more.to_vec());
        let mut process = Process::start(program, &arguments.collect::<Vec<_>>())
            .map_err(|e| Error::VendorLibrary(format!("cannot start QEMU: {e}")))?;
        drop(process.messages());
        let known = esp::register_numbers(machine);
        Ok(Self {
            gdb: Gdb::connect(&for_gdb, known)?,
            monitor: Monitor::connect(&for_monitor)?,
            _process: process,
        })
    }
}

fn connection(error: impl std::fmt::Display) -> Error {
    Error::Usb(format!("no connection to the emulator: {error}"))
}

impl Probe for Emulator {
    fn version(&self) -> String {
        format!("QEMU, board {}", self.machine)
    }

    fn architecture(&self) -> Architecture {
        self.esp
            .as_ref()
            .map_or(Architecture::Arm, |esp| esp.family.architecture)
    }

    fn chip(&self) -> Option<&'static str> {
        Some(self.esp.as_ref()?.family.name)
    }

    fn target_voltage_mv(&mut self) -> Result<Option<u32>> {
        Ok(None)
    }

    fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        if let Some(outside) = &self.outside
            && outside.read(address, data)
        {
            return Ok(());
        }
        if let Some(options) = &self.options {
            options.allow_read(address, data.len())?;
        }
        if self.qemu.gdb.is_running()? {
            self.qemu.monitor.read_memory(address, data)?;
        } else {
            self.qemu.gdb.read_memory(address, data)?;
        }
        if let Some(options) = &self.options {
            options.show(address, data);
        }
        Ok(())
    }

    /// Stops the program for a moment if it runs.
    fn write_memory(&mut self, address: u32, data: &[u8]) -> Result<()> {
        if self.outside.as_ref().is_some_and(|o| o.has(address)) {
            return Err(Error::Unsupported(
                "external flash changes only when the program is written".into(),
            ));
        }
        let running = self.qemu.gdb.is_running()?;
        if running {
            self.qemu.gdb.halt()?;
        }
        let result = self.qemu.gdb.write_memory(address, data);
        // A breakpoint can win the race against the halt. Then it stays halted.
        if running && self.qemu.gdb.reason() == Halt::Request {
            self.qemu.gdb.run()?;
        }
        result
    }

    fn halted(&mut self) -> Result<Option<Halt>> {
        Ok((!self.qemu.gdb.is_running()?).then(|| self.qemu.gdb.reason()))
    }

    fn halt(&mut self) -> Result<()> {
        self.qemu.gdb.halt()
    }

    fn run(&mut self) -> Result<()> {
        self.qemu.gdb.run()
    }

    fn step(&mut self) -> Result<()> {
        self.qemu.gdb.step()
    }

    fn reset_and_halt(&mut self) -> Result<()> {
        self.qemu.gdb.halt()?;
        self.qemu.monitor.reset()
    }

    fn read_register(&mut self, register: Register) -> Result<u32> {
        self.qemu.gdb.read_register(register)
    }

    fn write_register(&mut self, register: Register, value: u32) -> Result<()> {
        self.qemu.gdb.write_register(register, value)
    }

    fn catches_faults(&self) -> bool {
        false
    }

    /// QEMU has no limit. The numbers are the ones of real chips: the small
    /// core of the nRF51 has fewer.
    fn breakpoint_limit(&mut self) -> Result<usize> {
        Ok(match self.architecture() {
            Architecture::RiscV => 8,
            // Two in the chip, and Espressif's tools put others in the flash.
            Architecture::Xtensa => 16,
            Architecture::Arm if self.is_nordic() => 4,
            Architecture::Arm => 6,
        })
    }

    fn set_breakpoint(&mut self, address: u32) -> Result<()> {
        if self.requests.contains(&address) {
            return Ok(());
        }
        self.qemu.gdb.breakpoint(true, address)
    }

    fn clear_breakpoint(&mut self, address: u32) -> Result<()> {
        if self.requests.contains(&address) {
            return Ok(());
        }
        self.qemu.gdb.breakpoint(false, address)
    }

    fn watchpoint_limits(&mut self) -> Result<WatchpointLimits> {
        Ok(WatchpointLimits {
            count: match self.architecture() {
                Architecture::RiscV => 8,
                Architecture::Xtensa => 2,
                Architecture::Arm if self.is_nordic() => 2,
                Architecture::Arm => 4,
            },
            size: match self.architecture() {
                Architecture::Xtensa => 64,
                _ => 1 << 15,
            },
        })
    }

    fn set_watchpoint(&mut self, watchpoint: &Watchpoint) -> Result<()> {
        self.qemu.gdb.watchpoint(true, watchpoint)
    }

    fn clear_watchpoint(&mut self, watchpoint: &Watchpoint) -> Result<()> {
        self.qemu.gdb.watchpoint(false, watchpoint)
    }

    fn watchpoint_hit(&mut self) -> Result<Option<u32>> {
        Ok(self.qemu.gdb.take_watchpoint_hit())
    }

    fn can_set_options(&self) -> bool {
        self.options.is_some()
    }

    /// The emulated watchdog does not run.
    fn hold(&mut self) -> Result<()> {
        self.halt()
    }

    /// The emulated bus is never off.
    fn read_option_word(&mut self, address: u32) -> Result<u32> {
        self.read_u32(address)
    }

    /// Like the program of ST, which cannot reach an emulated chip.
    fn set_options(&mut self, changes: &[(String, u32)]) -> Result<()> {
        let Some(options) = &mut self.options else {
            return Err(Error::Unsupported(
                "this emulated chip has no option bytes".into(),
            ));
        };
        let erases = options.set_named(changes)?;
        self.qemu.gdb.halt()?;
        if erases {
            self.empty_flash()?;
        }
        self.qemu.monitor.reset()
    }

    fn erase(&mut self) -> Result<()> {
        if self.options.is_none() {
            return Err(Error::Unsupported(
                "of the emulated chips, only the STM32F405 and F407 can be erased".into(),
            ));
        }
        self.qemu.gdb.halt()?;
        self.empty_flash()?;
        self.qemu.monitor.reset()
    }

    fn program(&mut self, elf: &Path) -> Result<()> {
        if let Some(esp) = &self.esp {
            esp.write(elf)?;
            // It reads the flash only at its start.
            self.qemu = Qemu::start(esp.program(), esp.family.id, &esp.arguments())?;
            return Ok(());
        }
        if self.is_nordic() {
            // The same way as on a real chip, so that tests cover it.
            nordic::program(self, elf)?;
            return self.catch_requests(&image::parts(elf)?);
        }
        let (outer, parts): (Vec<_>, Vec<_>) = image::parts(elf)?
            .into_iter()
            .partition(|part| self.outside.as_ref().is_some_and(|o| o.has(part.address)));
        if let Some(options) = &self.options {
            options.allow_program(&parts)?;
        }
        if let Some(outside) = &mut self.outside {
            outside.write(&outer)?;
        }
        self.qemu.gdb.halt()?;
        for part in &parts {
            self.qemu.gdb.write_memory(part.address, &part.data)?;
        }
        self.catch_requests(&parts)?;
        self.qemu.monitor.reset()
    }
}
