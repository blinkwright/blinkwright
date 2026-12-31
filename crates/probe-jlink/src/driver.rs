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
/// Stands before the version.
pub const LIBRARY: &str = "SEGGER library";
const FASTEST_TRACE: u32 = 4_000_000;
const INTERFACE_JTAG: i32 = 0;
const INTERFACE_SWD: i32 = 1;
/// Debug fault status: why the core halted.
const DFSR: u32 = 0xE000_ED30;
/// A breakpoint, a watched variable or a crash.
const STOPPED_BY_ITSELF: u32 = 0b1110;
const VTOR: u32 = 0xE000_ED08;
/// Its lowest bit is set while a debugger can halt the core itself.
const DHCSR: u32 = 0xE000_EDF0;
/// Its lowest bits name the exception that runs.
const ICSR: u32 = 0xE000_ED04;

pub struct JLink {
    library: Library,
    /// Handles of the library, by address.
    breakpoints: HashMap<u32, i32>,
    monitor: Monitor,
    /// The table of interrupts with which the program was started last.
    vectors: u32,
    /// Such as the second one of an RP2040, which waits until the program on
    /// the first one starts it.
    is_second_core: bool,
    second_core_switch: Option<(u32, u32)>,
    flash_cache: Option<FlashCache>,
    /// A register and its bits, see [`Probe::clear_at_end`].
    at_end: Option<(u32, u32)>,
}

/// Behind it is a flash that the chip has to switch on after each reset. What
/// the second core or a debugger reads before that is wrong and stays in the
/// cache, and the program would then run it instead of its own code.
#[derive(Clone, Copy)]
struct FlashCache {
    /// Where the core halts only if the flash is on.
    flash: (u32, u32),
    /// Empties the cache.
    flush: u32,
}

fn flash_cache(device: &str) -> Option<FlashCache> {
    device.starts_with("RP2040").then_some(FlashCache {
        flash: (0x1000_0000, 0x1400_0000),
        flush: 0x1400_0004,
    })
}

/// `FRCE_OFF` of the PSM, and its bit for the second core.
fn second_core_switch(device: &str) -> Option<(u32, u32)> {
    match device {
        _ if device.starts_with("RP2040") => Some((0x4001_0004, 1 << 16)),
        _ if device.starts_with("RP235") => Some((0x4001_8004, 1 << 24)),
        _ => None,
    }
}

/// SEGGER's name for the first core.
const RP2040: &str = "RP2040_M0_0";

/// Each core reads its own number there.
const CPUID: u32 = 0xD000_0000;

/// Where a write sets or clears bits of a register of these chips.
const SET: u32 = 0x2000;
const CLEAR: u32 = 0x3000;

/// By SEGGER's name, such as `RP2040_M0_1`.
fn is_second_core(device: &str) -> bool {
    device.starts_with("RP2") && device.ends_with("_1")
}

/// Whether the program is stopped with an exception instead of the core.
#[derive(Clone, Copy, PartialEq)]
enum Monitor {
    Unwanted,
    On,
    /// After a crash, only the core itself can be stopped.
    Crashed,
}

impl JLink {
    /// Opens the probe and connects. The chip must have SEGGER's name, for
    /// example `STM32F407VG`.
    pub fn open(info: &ProbeInfo, options: &Options) -> Result<Self> {
        Self::prepare(info, options)?.connect(options)
    }

    /// For a chip that nobody knows yet. With any other name than its own, the
    /// library leaves an RP2040 in reset, see [`raw::is_rp2040`].
    pub fn look(info: &ProbeInfo, options: &Options) -> Result<Self> {
        let mut options = options.clone();
        let mut jlink = Self::prepare(info, &options)?;
        if options.interface == Interface::Swd && raw::is_rp2040(&jlink.library) {
            options.chip = RP2040.into();
            jlink.choose(RP2040)?;
        }
        jlink.connect(&options)
    }

    fn choose(&mut self, device: &str) -> Result<()> {
        self.is_second_core = is_second_core(device);
        self.second_core_switch = second_core_switch(device);
        self.flash_cache = flash_cache(device);
        self.library.execute(&format!("device = {device}"))
    }

    /// Opens the probe, but does nothing to the chip.
    fn prepare(info: &ProbeInfo, options: &Options) -> Result<Self> {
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
            monitor: Monitor::Unwanted,
            vectors: 0,
            is_second_core: false,
            second_core_switch: None,
            flash_cache: None,
            at_end: None,
        };
        jlink.choose(device)?;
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
        Ok(jlink)
    }

    fn connect(self, options: &Options) -> Result<Self> {
        let mut jlink = self;
        let bus = probe::sleep::bus_clock(&options.chip)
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
        if options.monitor {
            jlink.start_monitor()?;
        }
        Ok(jlink)
    }

    pub fn firmware(&self) -> String {
        self.library.firmware()
    }

    /// If a program resets the second core, the library reaches the first one
    /// from then on, without a word. `CPUID` of the SIO tells who answers.
    fn reaches_its_core(&mut self) -> Result<bool> {
        Ok(!self.is_second_core || self.read_u32(CPUID)? == 1)
    }

    /// The library fails to write through the second core, and leaves the program
    /// on the first one stopped.
    fn needs_first_core(&self) -> Result<()> {
        if !self.is_second_core {
            return Ok(());
        }
        Err(Error::Unsupported(
            "the program is written and started through the first core of the chip. Choose that \
             one, let the program run, then choose this core and attach"
                .into(),
        ))
    }

    /// Keeps the second core in reset during `write`. Its old program would read
    /// the flash that is being erased. The SDK switches it off in the same way.
    fn without_second_core(&mut self, write: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        let Some((register, bit)) = self.second_core_switch else {
            return write(self);
        };
        self.write_memory(register + SET, &bit.to_le_bytes())?;
        let result = write(self);
        self.write_memory(register + CLEAR, &bit.to_le_bytes())?;
        result
    }

    /// Afterwards a chip in Stop does not answer any more.
    fn clear_last_bits(&mut self) -> Result<()> {
        let Some((address, bits)) = self.at_end.take() else {
            return Ok(());
        };
        // The library may leave its last changes for later, which is too late.
        cortex_m::clear_left_over(self)?;
        let old = self.read_u32(address)?;
        self.write_memory(address, &(old & !bits).to_le_bytes())
    }

    /// The library changes the way only while it halts the core itself. That
    /// takes some milliseconds, which a connection survives.
    fn start_monitor(&mut self) -> Result<()> {
        // Most models need a licence for more than an evaluation, and the
        // library asks the user. Silent, it would answer by itself. The probes
        // on the boards of Nordic do not ask.
        let may_ask = !self.library.firmware().contains("NordicSemi");
        if may_ask {
            self.library.execute("SetBatchMode = 0")?;
        }
        let was_running = !self.library.is_halted()?;
        self.library.halt()?;
        self.switch_monitor(Monitor::On)?;
        if was_running {
            self.go()?;
        }
        if may_ask {
            self.library.execute("SetBatchMode = 1")?;
        }
        Ok(())
    }

    fn go(&mut self) -> Result<()> {
        if self.monitor == Monitor::On {
            self.vectors = self.read_u32(VTOR)?;
        }
        self.empty_flash_cache()?;
        self.library.go();
        Ok(())
    }

    /// See [`FlashCache`]. The halted core must not go on before.
    fn empty_flash_cache(&mut self) -> Result<()> {
        let Some(FlashCache { flash, flush }) = self.flash_cache else {
            return Ok(());
        };
        if (flash.0..flash.1).contains(&self.library.read_register(Register::PC)) {
            return Ok(());
        }
        self.library.write_memory(flush, &1u32.to_le_bytes())
    }

    /// The library looks for the monitor only when it starts the core. After a
    /// reset, that is a bootloader without one. Once the program has brought
    /// its own table of interrupts, the library has to look again.
    fn find_monitor(&mut self) -> Result<()> {
        if !self.stopped_interrupts()? || self.read_u32(VTOR)? == self.vectors {
            return Ok(());
        }
        self.library.halt()?;
        // It may have reached a breakpoint just now. The next look finds that.
        if self.read_u32(DFSR)? & STOPPED_BY_ITSELF == 0 {
            self.go()?;
        }
        Ok(())
    }

    fn switch_monitor(&mut self, to: Monitor) -> Result<()> {
        let on = i32::from(to == Monitor::On);
        self.library.execute(&format!("SetMonModeDebug = {on}"))?;
        self.monitor = to;
        Ok(())
    }

    /// With the monitor, a core does not stop at a crash by itself. Zephyr and
    /// most other programs then wait in the handler.
    fn has_crashed(&mut self) -> Result<bool> {
        let exception = self.read_u32(ICSR)? & 0x1FF;
        Ok(self.monitor == Monitor::On && (3..=6).contains(&exception))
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
        format!("{LIBRARY} {}", self.library.version())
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

    fn clear_at_end(&mut self, address: u32, bits: u32) -> Result<()> {
        self.at_end = Some((address, bits));
        Ok(())
    }

    fn halted(&mut self) -> Result<Option<Halt>> {
        if !self.reaches_its_core()? {
            return Err(Error::OtherCore);
        }
        if !self.library.is_halted()? {
            if self.monitor != Monitor::On {
                return Ok(None);
            }
            if !self.has_crashed()? {
                return self.find_monitor().map(|()| None);
            }
            self.switch_monitor(Monitor::Crashed)?;
            self.library.halt()?;
            return Ok(Some(Halt::Fault));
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

    /// The library says nothing when it cannot use the monitor, and halts the
    /// core as usual. Then this bit stays set.
    fn stopped_interrupts(&mut self) -> Result<bool> {
        Ok(self.monitor == Monitor::On && self.read_u32(DHCSR)? & 1 != 0)
    }

    fn halt(&mut self) -> Result<()> {
        self.library.halt()
    }

    fn run(&mut self) -> Result<()> {
        // The reasons of the last halt stay until they are cleared.
        self.library.write_memory(DFSR, &0x1Fu32.to_le_bytes())?;
        self.go()
    }

    fn step(&mut self) -> Result<()> {
        self.empty_flash_cache()?;
        self.library.step()
    }

    fn reset_and_halt(&mut self) -> Result<()> {
        self.library.reset()?;
        if self.monitor == Monitor::Crashed {
            self.switch_monitor(Monitor::On)?;
        }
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
        // The library would only say that it failed.
        if probe::target::is_read_protected(self) {
            return Err(Error::Locked);
        }
        self.needs_first_core()?;
        self.library.reset()?;
        self.without_second_core(|this| {
            this.library.download(elf)?;
            this.reset_and_halt()
        })
    }

    fn erase(&mut self) -> Result<()> {
        self.needs_first_core()?;
        self.library.reset()?;
        self.without_second_core(|this| {
            this.library.erase()?;
            this.reset_and_halt()
        })
    }
}

impl Drop for JLink {
    fn drop(&mut self) {
        if matches!(self.reaches_its_core(), Ok(false)) {
            // The other core belongs to another connection.
            return self.library.close();
        }
        // Nothing useful can be done if the probe was unplugged.
        for handle in self.breakpoints.values() {
            let _ = self.library.clear_breakpoint(*handle);
        }
        let _ = cortex_m::release_faults(self);
        if let Ok(true) = self.library.is_halted() {
            let _ = self.empty_flash_cache();
            self.library.go();
        }
        let _ = self.clear_last_bits();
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
    use super::is_second_core;

    #[test]
    fn knows_the_core_that_another_one_starts() {
        for device in ["RP2040_M0_1", "RP2350_M33_1"] {
            assert!(is_second_core(device), "{device}");
        }
        for device in ["RP2040_M0_0", "nRF52832_xxAA", "STM32H745ZI_M4"] {
            assert!(!is_second_core(device), "{device}");
        }
    }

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
