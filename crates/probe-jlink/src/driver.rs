//! J-Link driver based on SEGGER's official library.
//!
//! The library is not part of this project. It is loaded at run time from the
//! user's own J-Link Software installation.

use std::{collections::HashMap, ffi::CString, path::Path};

use crate::{
    library::{Chip, HwStatus, Library},
    raw::{self, Raw},
};
use probe::{
    Error, Halt, Interface, Options, Probe, ProbeInfo, ProbeKind, Register, Result, Watchpoint,
    WatchpointLimits,
    cortex_m::{self, Words},
    swo,
};

/// More is possible with some models, but also needs better wires.
const FASTEST_TRACE: u32 = 4_000_000;
const INTERFACE_JTAG: i32 = 0;
const INTERFACE_SWD: i32 = 1;
/// Debug fault status: why the core halted.
const DFSR: u32 = 0xE000_ED30;

pub struct JLink {
    library: Library,
    /// Handles of the library, by address.
    breakpoints: HashMap<u32, i32>,
}

impl JLink {
    /// Opens the probe and connects. The chip must have SEGGER's name, for
    /// example `STM32F407VG`.
    pub fn open(info: &ProbeInfo, options: &Options) -> Result<Self> {
        let device = options.chip.as_str();
        if info.kind != ProbeKind::JLink {
            return Err(Error::Unsupported(format!(
                "{} is not a J-Link",
                info.kind.name()
            )));
        }
        let serial: u32 = info
            .serial
            .parse()
            .map_err(|_| Error::ProbeNotFound(info.id.clone()))?;
        if device.is_empty() {
            return Err(Error::Target("J-Link needs the name of the chip".into()));
        }
        let allowed = |c: char| c.is_ascii_alphanumeric() || "-_ ()".contains(c);
        if !device.chars().all(allowed) {
            return Err(Error::Target(format!("invalid chip name `{device}`")));
        }

        let library = Library::load()?;
        // Keep the library silent and never change the probe's firmware.
        for command in [
            "DisableAutoUpdateFW",
            "SuppressInfoUpdateFW",
            "SetBatchMode = 1",
            "HideDeviceSelection = 1",
            "SuppressControlPanel",
        ] {
            library.execute(command)?;
        }
        library.select_usb(serial)?;
        library.open()?;
        library.answer_unlocking(options.unlock);
        // From here on, dropping `jlink` closes the connection.
        let mut jlink = Self {
            library,
            breakpoints: HashMap::new(),
        };
        jlink.library.execute(&format!("device = {device}"))?;
        let interface = match options.interface {
            Interface::Swd => INTERFACE_SWD,
            Interface::Jtag => INTERFACE_JTAG,
        };
        // SEGGER's library uses the reset line by itself when the chip does not
        // answer. The option then also halts at the first instruction.
        if options.under_reset {
            jlink.library.use_reset_line();
        }
        jlink.library.select_wires(interface, options.speed_khz);
        let bus = probe::sleep::bus_clock(device)
            .filter(|_| options.interface == Interface::Swd && !options.under_reset);
        if let Some(bus) = bus
            // Without power or wires, `connect` says what to check.
            && let Ok(mut raw) = Raw::open(&jlink.library)
        {
            bus.wake(&mut raw)?;
            // The library switches the debugger on, and then it is too late.
            cortex_m::clear_left_over(&mut raw)?;
        }
        if let Err(error) = jlink.library.connect() {
            // With the name of another chip the library does not ask.
            let is_locked = Raw::open(&jlink.library).is_ok() && raw::is_nordic(&jlink.library);
            return Err(if is_locked { Error::Locked } else { error });
        }
        cortex_m::clear_left_over(&mut jlink)?;
        if options.under_reset {
            jlink.library.reset()?;
        }
        // The library leaves crashes to the program.
        cortex_m::catch_faults(&mut jlink)?;
        Ok(jlink)
    }
}

/// The library has no simple function for watchpoints, so the registers of the
/// core are used directly.
impl Words for JLink {
    fn read_word(&mut self, address: u32) -> Result<u32> {
        self.read_u32(address)
    }

    fn write_word(&mut self, address: u32, value: u32) -> Result<()> {
        self.library.write_memory(address, &value.to_le_bytes())
    }
}

impl Probe for JLink {
    fn version(&self) -> String {
        format!("SEGGER library {}", self.library.version())
    }

    fn target_voltage_mv(&mut self) -> Result<Option<u32>> {
        let HwStatus { voltage_mv, .. } = self.library.hardware_status()?;
        Ok(Some(voltage_mv.into()))
    }

    fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        self.library.read_memory(address, data)
    }

    fn write_memory(&mut self, address: u32, data: &[u8]) -> Result<()> {
        self.library.write_memory(address, data)
    }

    fn halted(&mut self) -> Result<Option<Halt>> {
        if !self.library.is_halted()? {
            return Ok(None);
        }
        let reason = self.read_u32(DFSR)?;
        let pc = self.library.read_register(Register::PC) & !1;
        Ok(Some(if reason & (1 << 3) != 0 {
            Halt::Fault
        } else if reason & (1 << 2) != 0 {
            Halt::Watchpoint
        } else if reason & (1 << 1) != 0 || self.breakpoints.contains_key(&pc) {
            Halt::Breakpoint
        } else {
            Halt::Request
        }))
    }

    fn halt(&mut self) -> Result<()> {
        self.library.halt()
    }

    fn run(&mut self) -> Result<()> {
        // The reasons of the last halt stay until they are cleared.
        self.library.write_memory(DFSR, &0x1Fu32.to_le_bytes())?;
        self.library.go();
        Ok(())
    }

    fn step(&mut self) -> Result<()> {
        self.library.step()
    }

    fn reset_and_halt(&mut self) -> Result<()> {
        self.library.reset()?;
        // The library has switched it off.
        cortex_m::catch_faults(self)
    }

    fn read_register(&mut self, register: Register) -> Result<u32> {
        Ok(self.library.read_register(register))
    }

    fn write_register(&mut self, register: Register, value: u32) -> Result<()> {
        self.library.write_register(register, value)
    }

    fn breakpoint_limit(&mut self) -> Result<usize> {
        cortex_m::breakpoint_limit(self)
    }

    fn set_breakpoint(&mut self, address: u32) -> Result<()> {
        if !self.breakpoints.contains_key(&address) {
            let handle = self.library.set_breakpoint(address)?;
            self.breakpoints.insert(address, handle);
        }
        Ok(())
    }

    fn clear_breakpoint(&mut self, address: u32) -> Result<()> {
        match self.breakpoints.remove(&address) {
            Some(handle) => self.library.clear_breakpoint(handle),
            None => Ok(()),
        }
    }

    fn watchpoint_limits(&mut self) -> Result<WatchpointLimits> {
        cortex_m::watchpoint_limits(self)
    }

    fn set_watchpoint(&mut self, watchpoint: &Watchpoint) -> Result<()> {
        cortex_m::set_watchpoint(self, watchpoint)
    }

    fn clear_watchpoint(&mut self, watchpoint: &Watchpoint) -> Result<()> {
        cortex_m::clear_watchpoint(self, watchpoint)
    }

    fn watchpoint_hit(&mut self) -> Result<Option<u32>> {
        cortex_m::watchpoint_hit(self)
    }

    fn start_trace(&mut self, source_hz: u32) -> Result<u32> {
        self.library.stop_swo();
        let speeds = self.library.swo_speeds()?;
        let fastest = speeds.fastest().min(FASTEST_TRACE);
        let (divider, speed) = swo::divider(source_hz, fastest, |speed| speeds.can(speed))
            .ok_or_else(|| Error::Unsupported("no speed fits the clock of the chip".into()))?;
        self.library.start_swo(speed)?;
        Ok(divider)
    }

    fn stop_trace(&mut self) -> Result<()> {
        self.library.stop_swo();
        Ok(())
    }

    fn read_trace(&mut self) -> Result<Vec<u8>> {
        Ok(self.library.read_swo())
    }

    fn program(&mut self, elf: &Path) -> Result<()> {
        self.library.reset()?;
        self.library.download(elf)?;
        self.reset_and_halt()
    }

    fn erase(&mut self) -> Result<()> {
        self.library.reset()?;
        self.library.erase()?;
        self.reset_and_halt()
    }
}

impl Drop for JLink {
    fn drop(&mut self) {
        // Nothing useful can be done if the probe was unplugged.
        for handle in self.breakpoints.values() {
            let _ = self.library.clear_breakpoint(*handle);
        }
        let _ = cortex_m::release_faults(self);
        if let Ok(true) = self.library.is_halted() {
            self.library.go();
        }
        self.library.close();
    }
}

/// Loads the library and returns its path and version. Needs no probe.
pub fn library_info() -> Result<(std::path::PathBuf, String)> {
    let library = Library::load()?;
    Ok((library.path().to_owned(), library.version()))
}

/// Catalog names and version from the same loaded library. Needs no probe.
pub fn chips() -> Result<(String, Vec<Chip>)> {
    let library = Library::load()?;
    Ok((library.version(), library.chips()))
}

pub(crate) fn c_string(text: &str) -> Result<CString> {
    CString::new(text).map_err(|_| Error::VendorLibrary("text contains a zero byte".into()))
}

#[cfg(test)]
mod tests {
    /// Runs on computers with SEGGER's software, without a probe.
    #[test]
    fn the_library_lists_its_chips() {
        match super::chips() {
            Ok((version, chips)) => {
                assert!(!version.is_empty());
                let find = |name: &str| chips.iter().find(|chip| chip.name == name);
                // The struct of the library has the layout that is expected.
                assert_eq!(find("STM32F407VG").unwrap().maker, "ST");
                assert_eq!(find("nRF52840_xxAA").unwrap().maker, "Nordic Semi");
                assert!(find("nRF52840_xxAA").unwrap().is_supported);
                assert!(!find("Cortex-A9").unwrap().is_supported);
            }
            Err(error) => eprintln!("skipped: {error}"),
        }
    }
}
