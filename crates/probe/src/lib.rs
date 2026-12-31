//! Types shared by all debug probe drivers.

pub mod cortex_m;
pub mod dbgmcu;
mod discovery;
mod error;
pub mod esp;
pub mod external;
pub mod gdb;
pub mod image;
pub mod nordic;
pub mod option_bytes;
pub mod pair;
pub mod process;
mod register;
pub mod sleep;
pub mod swo;
pub mod target;

use std::path::Path;

use serde::{Deserialize, Serialize};

pub use discovery::{ProbeInfo, ProbeKind, fits, list};
pub use error::{Error, LINUX_RIGHTS, LOCKED, Result};
pub use register::{Architecture, Register};

/// How the probe talks to the chip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Interface {
    #[default]
    Swd,
    Jtag,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Options {
    /// Name of the chip, for example `STM32F407VG`. J-Link needs it, and
    /// ST-LINK to write the flash of other manufacturers.
    pub chip: String,
    pub interface: Interface,
    /// The probe uses the nearest speed that is not higher.
    pub speed_khz: u32,
    /// Holds the reset line while connecting. Needed when the running program
    /// switches the debug pins off.
    pub under_reset: bool,
    /// Allows to erase a chip that is locked, because nothing else opens it.
    /// Only after the user agreed.
    pub unlock: bool,
    /// Stops the program with the exception for debugging instead of the core,
    /// so that interrupts go on. Only a J-Link, and only a program with the
    /// monitor of SEGGER.
    #[serde(default)]
    pub monitor: bool,
    /// Other programs use the probe at the same time. Only an ST-LINK.
    #[serde(default)]
    pub share: bool,
    /// Writes the parts of the program that lie outside of the chip.
    pub loader: Option<external::Loader>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            chip: String::new(),
            interface: Interface::Swd,
            speed_khz: 4000,
            under_reset: false,
            unlock: false,
            monitor: false,
            share: false,
            loader: None,
        }
    }
}

/// Why the core does not run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Halt {
    /// The debugger asked for it.
    Request,
    Breakpoint,
    Watchpoint,
    /// The core stopped at a fault that the debugger watches for.
    Fault,
}

/// Which accesses to a variable a watchpoint sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Access {
    Read,
    Write,
    Any,
}

/// A part of the memory that the chip itself observes. `size` is a power of
/// two, and `address` is a multiple of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Watchpoint {
    pub address: u32,
    pub size: u32,
    pub access: Access,
}

/// What the chip can observe at the same time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchpointLimits {
    pub count: usize,
    /// Largest size of one of them.
    pub size: u32,
}

/// An open connection to a target through a debug probe.
///
/// Opening a connection must not reset or halt the target, unless
/// [`Options::under_reset`] is set.
pub trait Probe: Send {
    /// Firmware or driver version, for display.
    fn version(&self) -> String;

    /// The program or the firmware of others that this connection depends on,
    /// by its name in `tools::tried`, and its version.
    fn relies_on(&self) -> Option<(&'static str, String)> {
        None
    }

    /// False after a terminal transport failure. This does no I/O.
    fn is_connected(&self) -> bool {
        true
    }

    fn architecture(&self) -> Architecture {
        Architecture::Arm
    }

    /// The name of the chip, if the probe knows it without asking the chip.
    fn chip(&self) -> Option<&'static str> {
        None
    }

    /// How many cores of the chip can be debugged together. All others of these
    /// functions mean the one that is shown, if they do not say more.
    fn cores(&self) -> usize {
        1
    }

    /// Which core is shown, from 0. Changes by itself if another one stops.
    fn shown_core(&self) -> usize {
        0
    }

    fn show_core(&mut self, index: usize) -> Result<()> {
        let _ = index;
        Err(Error::Unsupported(
            "only one core of this chip can be debugged".into(),
        ))
    }

    /// Target supply voltage in millivolts, if the probe can measure it.
    fn target_voltage_mv(&mut self) -> Result<Option<u32>>;

    /// Works while the core runs. Aligned words are read in one access, as
    /// peripheral registers need.
    fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()>;

    fn write_memory(&mut self, address: u32, data: &[u8]) -> Result<()>;

    /// Clears these bits as the last thing of this connection, when the core
    /// needs no debugger any more. Without them, a chip in Stop stops to answer,
    /// and would keep its breakpoints.
    fn clear_at_end(&mut self, address: u32, bits: u32) -> Result<()> {
        let _ = (address, bits);
        Ok(())
    }

    /// The same word up to `count` times, as fast as the probe can.
    fn read_again(&mut self, address: u32, _count: usize) -> Result<Vec<u32>> {
        self.read_u32(address).map(|word| vec![word])
    }

    /// Whether a running program stops for a moment at each look at its memory.
    /// Then it must get time between two of them, and several go into one stop.
    fn stops_to_read(&self) -> bool {
        false
    }

    /// Stops the program for all looks until [`Probe::end_looks`], if
    /// [`Probe::stops_to_read`].
    fn begin_looks(&mut self) -> Result<()> {
        Ok(())
    }

    /// Lets the program go on, unless it has stopped by itself meanwhile.
    fn end_looks(&mut self) -> Result<()> {
        Ok(())
    }

    /// `None` while the core runs.
    fn halted(&mut self) -> Result<Option<Halt>>;

    /// Whether interrupts stopped too, although [`Options::monitor`] is set. The
    /// core must be halted.
    fn stopped_interrupts(&mut self) -> Result<bool> {
        Ok(false)
    }

    fn halt(&mut self) -> Result<()>;

    fn run(&mut self) -> Result<()>;

    /// Runs one instruction, without entering interrupts where possible.
    fn step(&mut self) -> Result<()>;

    /// Resets the chip and halts before its first instruction.
    fn reset_and_halt(&mut self) -> Result<()>;

    /// The core must be halted.
    fn read_register(&mut self, register: Register) -> Result<u32>;

    /// The core must be halted.
    fn write_register(&mut self, register: Register, value: u32) -> Result<()>;

    /// Whether an Arm core stops by itself when the program crashes.
    fn catches_faults(&self) -> bool {
        true
    }

    /// How many breakpoints can be set at the same time.
    fn breakpoint_limit(&mut self) -> Result<usize>;

    fn set_breakpoint(&mut self, address: u32) -> Result<()>;

    /// Only for the core that is shown, such as for the end of its step.
    fn set_breakpoint_here(&mut self, address: u32) -> Result<()> {
        self.set_breakpoint(address)
    }

    /// Does nothing when there is no breakpoint at this address.
    fn clear_breakpoint(&mut self, address: u32) -> Result<()>;

    fn watchpoint_limits(&mut self) -> Result<WatchpointLimits>;

    fn set_watchpoint(&mut self, watchpoint: &Watchpoint) -> Result<()>;

    /// Does nothing when it is not set.
    fn clear_watchpoint(&mut self, watchpoint: &Watchpoint) -> Result<()>;

    /// An address in the watchpoint that halted the core with
    /// [`Halt::Watchpoint`]. Can be asked only once for each halt.
    fn watchpoint_hit(&mut self) -> Result<Option<u32>>;

    /// Tells where the program begins, and its first bytes there. A probe needs
    /// it if a bootloader copies the program to the RAM: before that, no
    /// breakpoint can be set in it.
    fn set_entry(&mut self, entry: Option<(u32, Vec<u8>)>) {
        let _ = entry;
    }

    /// Writes an ELF file to the chip and verifies it. The core is halted after
    /// a reset when this returns.
    fn program(&mut self, elf: &Path) -> Result<()>;

    /// Erases the whole flash in the chip. The core is halted after a reset when
    /// this returns.
    fn erase(&mut self) -> Result<()> {
        Err(Error::Unsupported(
            "this probe cannot erase a whole chip".into(),
        ))
    }

    /// Whether [`Probe::set_options`] works.
    fn can_set_options(&self) -> bool {
        false
    }

    /// Refuses what [`Probe::set_options`] must not do with this chip now, and
    /// returns what it could do to the probe itself, for the user to decide.
    fn check_options(&mut self, changes: &[(String, u32)]) -> Result<Option<String>> {
        let _ = changes;
        Ok(None)
    }

    /// Lets the program of the manufacturer change option bytes by their names.
    /// It knows all its chips. This one is halted after a reset when this returns,
    /// and its breakpoints are gone.
    fn set_options(&mut self, changes: &[(String, u32)]) -> Result<()> {
        let _ = changes;
        Err(Error::Unsupported(
            "this probe can only read option bytes. Use an ST-LINK or a J-Link to change them"
                .into(),
        ))
    }

    /// Halts an STM32F4 before [`Probe::set_options`], also if its watchdog
    /// resets it again and again.
    fn hold(&mut self) -> Result<()> {
        option_bytes::hold(self)
    }

    /// Reads a word with option bytes of an STM32F4, and refuses what a sleeping
    /// chip makes up.
    fn read_option_word(&mut self, address: u32) -> Result<u32> {
        option_bytes::read_word(|address| self.read_u32(address), address)
    }

    /// Receives what the chip sends over its SWO pin. The signal comes from a
    /// clock of `source_hz`. Returns the divider that the chip must use.
    fn start_trace(&mut self, source_hz: u32) -> Result<u32> {
        let _ = source_hz;
        Err(Error::Unsupported(
            "only J-Link and ST-LINK can receive the SWO pin".into(),
        ))
    }

    fn stop_trace(&mut self) -> Result<()> {
        Ok(())
    }

    /// What has arrived since the last time.
    fn read_trace(&mut self) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }

    /// Reads one aligned 32-bit word.
    fn read_u32(&mut self, address: u32) -> Result<u32> {
        let mut data = [0; 4];
        self.read_memory(address, &mut data)?;
        Ok(u32::from_le_bytes(data))
    }
}
