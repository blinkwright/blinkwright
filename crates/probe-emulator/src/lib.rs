//! Debugs on an emulated chip, without a board. Uses QEMU.
//!
//! QEMU has two interfaces, and both are needed. The GDB protocol controls the
//! core, but any request stops a running program. The machine protocol reads
//! memory while the program runs.

mod gdb;
mod monitor;

use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

use gdb::Gdb;
use monitor::Monitor;
use object::read::elf::ProgramHeader;
use probe::{Error, Halt, Probe, Register, Result, Watchpoint, WatchpointLimits};
use tools::Tool;

const FOREIGN: &str = "not a program for this chip";

/// Boards of QEMU with a chip from ST, by the start of the chip name.
const MACHINES: [(&str, &str); 5] = [
    ("STM32F405", "netduinoplus2"),
    ("STM32F407", "netduinoplus2"),
    ("STM32L475", "b-l475e-iot01a"),
    ("STM32F205", "netduino2"),
    ("STM32F100", "stm32vldiscovery"),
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
                "QEMU cannot emulate {chip}; it can emulate STM32F405, F407, L475, F205 and F100"
            ))
        })?;
        let program = find()?;
        let (gdb_port, monitor_port) = (free_port()?, free_port()?);
        let mut process = command(&program)
            .args(["-M", machine, "-S", "-display", "none"])
            .args(["-serial", "none", "-monitor", "none"])
            .args(["-gdb", &format!("tcp:127.0.0.1:{gdb_port}")])
            .args([
                "-qmp",
                &format!("tcp:127.0.0.1:{monitor_port},server=on,wait=off"),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| Error::VendorLibrary(format!("cannot start QEMU: {e}")))?;
        let connect = || Ok((Gdb::connect(gdb_port)?, Monitor::connect(monitor_port)?));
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

/// The parts of the program that belong in flash, with their addresses there.
fn load_parts<'a>(object: &object::File<'a>) -> std::result::Result<Vec<(u32, &'a [u8])>, String> {
    let object::File::Elf32(elf) = object else {
        return Err(FOREIGN.to_owned());
    };
    let mut parts = Vec::new();
    for header in elf.elf_program_headers() {
        let endian = elf.endian();
        if header.p_type(endian) == object::elf::PT_LOAD {
            let data = header
                .data(endian, elf.data())
                .map_err(|()| FOREIGN.to_owned())?;
            if !data.is_empty() {
                // Initial values of variables lie in flash until the start.
                parts.push((header.p_paddr(endian), data));
            }
        }
    }
    Ok(parts)
}

/// QEMU cannot choose a port itself and report it.
fn free_port() -> Result<u16> {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(connection)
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

    /// QEMU has no limit. The number is the one of a real Cortex-M4.
    fn breakpoint_limit(&mut self) -> Result<usize> {
        Ok(6)
    }

    fn set_breakpoint(&mut self, address: u32) -> Result<()> {
        self.gdb.breakpoint(true, address)
    }

    fn clear_breakpoint(&mut self, address: u32) -> Result<()> {
        self.gdb.breakpoint(false, address)
    }

    /// The numbers of a real Cortex-M4, as for the breakpoints.
    fn watchpoint_limits(&mut self) -> Result<WatchpointLimits> {
        Ok(WatchpointLimits {
            count: 4,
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
        let bad = |why: String| Error::Target(format!("{}: {why}", elf.display()));
        let file = fs::read(elf).map_err(|e| bad(e.to_string()))?;
        let object = object::File::parse(&*file).map_err(|e| bad(e.to_string()))?;
        self.gdb.halt()?;
        for section in load_parts(&object).map_err(bad)? {
            self.gdb.write_memory(section.0, section.1)?;
        }
        self.monitor.reset()
    }
}
