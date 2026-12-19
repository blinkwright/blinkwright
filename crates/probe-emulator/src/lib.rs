//! Debugs on an emulated chip, without a board. Uses QEMU.
//!
//! QEMU has two interfaces, and both are needed. The GDB protocol controls the
//! core, but any request stops a running program. The machine protocol reads
//! memory while the program runs.

mod address;
mod gdb;
mod monitor;

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

use address::Address;
use gdb::Gdb;
use monitor::Monitor;
use probe::{Error, Halt, Probe, Register, Result, Watchpoint, WatchpointLimits, image, nordic};
use tools::Tool;

/// Boards of QEMU, by the start of the chip name.
const MACHINES: [(&str, &str); 6] = [
    ("STM32F405", "netduinoplus2"),
    ("STM32F407", "netduinoplus2"),
    ("STM32L475", "b-l475e-iot01a"),
    ("STM32F205", "netduino2"),
    ("STM32F100", "stm32vldiscovery"),
    ("NRF51", "microbit"),
];

pub struct Emulator {
    process: Child,
    gdb: Gdb,
    monitor: Monitor,
    machine: &'static str,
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
    /// Starts the emulator with a halted core and no program.
    pub fn open(chip: &str) -> Result<Self> {
        let machine = machine(chip).ok_or_else(|| {
            Error::Unsupported(format!(
                "QEMU cannot emulate {chip}; it can emulate STM32F405, F407, L475, F205, F100 and nRF51"
            ))
        })?;
        let program = find()?;
        let (for_gdb, for_monitor) = (Address::new()?, Address::new()?);
        let mut process = command(&program)
            .args(["-M", machine, "-S", "-display", "none"])
            .args(["-serial", "none", "-monitor", "none"])
            .args(["-gdb", &for_gdb.server()])
            .args(["-qmp", &for_monitor.server()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| Error::VendorLibrary(format!("cannot start QEMU: {e}")))?;
        let connect = || Ok((Gdb::connect(&for_gdb)?, Monitor::connect(&for_monitor)?));
        match connect() {
            Ok((gdb, monitor)) => Ok(Self {
                process,
                gdb,
                monitor,
                machine,
            }),
            Err(error) => {
                end(&mut process);
                Err(error)
            }
        }
    }
}

impl Emulator {
    fn is_nordic(&self) -> bool {
        self.machine == "microbit"
    }
}

/// A small shell script starts QEMU and waits until its input closes. This
/// happens also when the engine crashes, so QEMU never stays behind.
#[cfg(unix)]
fn command(program: &Path) -> Command {
    let mut command = Command::new("/bin/sh");
    command
        .args([
            "-c",
            r#""$0" "$@" </dev/null & read -r _; kill -9 $!; wait"#,
        ])
        .arg(program)
        .stdin(Stdio::piped());
    command
}

#[cfg(not(unix))]
fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    command
}

fn end(process: &mut Child) {
    if cfg!(not(unix)) {
        process.kill().ok();
    }
    // This also closes its input.
    process.wait().ok();
}

fn connection(error: impl std::fmt::Display) -> Error {
    Error::Usb(format!("no connection to the emulator: {error}"))
}

impl Drop for Emulator {
    fn drop(&mut self) {
        end(&mut self.process);
    }
}

impl Probe for Emulator {
    fn version(&self) -> String {
        format!("QEMU, board {}", self.machine)
    }

    fn target_voltage_mv(&mut self) -> Result<Option<u32>> {
        Ok(None)
    }

    fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        if self.gdb.is_running()? {
            self.monitor.read_memory(address, data)
        } else {
            self.gdb.read_memory(address, data)
        }
    }

    /// Stops the program for a moment if it runs.
    fn write_memory(&mut self, address: u32, data: &[u8]) -> Result<()> {
        let running = self.gdb.is_running()?;
        if running {
            self.gdb.halt()?;
        }
        let result = self.gdb.write_memory(address, data);
        // A breakpoint can win the race against the halt. Then it stays halted.
        if running && self.gdb.reason() == Halt::Request {
            self.gdb.run()?;
        }
        result
    }

    fn halted(&mut self) -> Result<Option<Halt>> {
        Ok((!self.gdb.is_running()?).then(|| self.gdb.reason()))
    }

    fn halt(&mut self) -> Result<()> {
        self.gdb.halt()
    }

    fn run(&mut self) -> Result<()> {
        self.gdb.run()
    }

    fn step(&mut self) -> Result<()> {
        self.gdb.step()
    }

    fn reset_and_halt(&mut self) -> Result<()> {
        self.gdb.halt()?;
        self.monitor.reset()
    }

    fn read_register(&mut self, register: Register) -> Result<u32> {
        self.gdb.read_register(register)
    }

    fn write_register(&mut self, register: Register, value: u32) -> Result<()> {
        self.gdb.write_register(register, value)
    }

    /// QEMU has no limit. The numbers are the ones of real chips: the small
    /// core of the nRF51 has fewer.
    fn breakpoint_limit(&mut self) -> Result<usize> {
        Ok(if self.is_nordic() { 4 } else { 6 })
    }

    fn set_breakpoint(&mut self, address: u32) -> Result<()> {
        self.gdb.breakpoint(true, address)
    }

    fn clear_breakpoint(&mut self, address: u32) -> Result<()> {
        self.gdb.breakpoint(false, address)
    }

    fn watchpoint_limits(&mut self) -> Result<WatchpointLimits> {
        Ok(WatchpointLimits {
            count: if self.is_nordic() { 2 } else { 4 },
            size: 1 << 15,
        })
    }

    fn set_watchpoint(&mut self, watchpoint: &Watchpoint) -> Result<()> {
        self.gdb.watchpoint(true, watchpoint)
    }

    fn clear_watchpoint(&mut self, watchpoint: &Watchpoint) -> Result<()> {
        self.gdb.watchpoint(false, watchpoint)
    }

    fn watchpoint_hit(&mut self) -> Result<Option<u32>> {
        Ok(self.gdb.take_watchpoint_hit())
    }

    fn program(&mut self, elf: &Path) -> Result<()> {
        if self.is_nordic() {
            // The same way as on a real chip, so that tests cover it.
            return nordic::program(self, elf);
        }
        let parts = image::parts(elf)?;
        self.gdb.halt()?;
        for part in parts {
            self.gdb.write_memory(part.address, &part.data)?;
        }
        self.monitor.reset()
    }
}
