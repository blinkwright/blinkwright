//! Debugs ESP32 chips with Espressif's version of OpenOCD, which comes with
//! ESP-IDF. Most of these chips need only a USB cable.

mod openocd;
mod usb;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use openocd::OpenOcd;
use probe::{
    Access, Architecture, Error, Halt, Options, Probe, ProbeInfo, ProbeKind, Register, Result,
    Watchpoint, WatchpointLimits, esp, esp::Family,
};

/// Writing a large program takes a while.
const PROGRAM: Duration = Duration::from_secs(180);
/// Erasing takes about 4 seconds for each megabyte, and the largest have 32.
const ERASE: Duration = Duration::from_secs(300);
/// Bytes in one answer.
const CHUNK: usize = 4096;
/// OpenOCD puts more breakpoints in the flash than the hardware has.
const BREAKPOINTS: usize = 16;

pub struct Esp {
    openocd: OpenOcd,
    family: Family,
    /// Several in chips with two cores, which halt and run together.
    cores: Vec<String>,
    /// The one that is shown.
    core: usize,
    running: bool,
    reason: Halt,
    breakpoints: Vec<Breakpoint>,
    watchpoints: Vec<Watchpoint>,
}

struct Breakpoint {
    address: u32,
    /// Of the instruction, if it is known already.
    length: u8,
    place: Place,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// One of the few of the core.
    Hardware,
    /// An instruction in the memory.
    Software,
    /// The memory has no program yet, so it waits.
    Later,
}

/// The chip at its own USB port. Asks only for the number that every chip gives
/// over JTAG, so its program goes on.
pub fn identify(info: &ProbeInfo) -> Result<&'static str> {
    const COMMANDS: &str = "gdb port disabled; tcl port disabled; telnet port disabled; \
                            adapter speed 5000; init; shutdown";
    let program = openocd()?;
    usb::drain(info);
    let mut arguments = vec!["-f".into(), "interface/esp_usb_jtag.cfg".into()];
    arguments.extend(serial(info));
    arguments.extend(["-c".into(), COMMANDS.into()]);
    let start = |why: std::io::Error| Error::VendorLibrary(format!("{}: {why}", program.display()));
    let mut openocd = probe::process::Process::start(&program, &arguments).map_err(start)?;
    let mut output = Vec::new();
    if let Some(mut messages) = openocd.messages() {
        std::io::Read::read_to_end(&mut messages, &mut output).ok();
    }
    let chip = chip_in(&String::from_utf8_lossy(&output));
    chip.ok_or_else(|| {
        Error::Target(
            "The ESP32 did not tell its name. Unplug its USB cable, connect it again, and look \
             once more"
                .into(),
        )
    })
}

/// From a line such as `JTAG tap: auto0.tap tap/device found: 0x0000dc25`.
fn chip_in(output: &str) -> Option<&'static str> {
    let (_, rest) = output.split_once("tap/device found: 0x")?;
    let number = u32::from_str_radix(rest.get(..8)?, 16).ok()?;
    // The first four bits are the version.
    Some(match number & 0x0FFF_FFFF {
        0x0000_5C25 => "ESP32-C3",
        0x0000_DC25 => "ESP32-C6",
        0x0001_0C25 => "ESP32-H2",
        0x0001_2C25 => "ESP32-P4",
        0x0001_4C25 => "ESP32-C61",
        0x0001_7C25 => "ESP32-C5",
        0x0001_9C25 => "ESP32-H21",
        0x0001_CC25 => "ESP32-H4",
        0x0002_0C25 => "ESP32-S31",
        // Others with this core have no debug probe of their own.
        0x0200_34E5 => "ESP32-S3",
        _ => return None,
    })
}

fn openocd() -> Result<PathBuf> {
    let program = tools::esp_idf().and_then(|idf| idf.program("openocd"));
    program.ok_or_else(|| {
        Error::VendorLibrary(
            "Espressif's OpenOCD is missing. It comes with ESP-IDF: \
             python tools/idf_tools.py install openocd-esp32"
                .into(),
        )
    })
}

/// Tells OpenOCD which of several probes is meant.
fn serial(info: &ProbeInfo) -> Vec<String> {
    let has_serial = !info.serial.is_empty() && info.serial != "unknown";
    if has_serial && !info.serial.contains(['{', '}', '\\']) {
        return vec!["-c".into(), format!("adapter serial {{{}}}", info.serial)];
    }
    Vec::new()
}

impl Esp {
    pub fn open(info: &ProbeInfo, options: &Options) -> Result<Self> {
        let family = Family::of(&options.chip).ok_or_else(|| {
            Error::Unsupported(format!("{} is not a known ESP32 chip", options.chip))
        })?;
        let program = openocd()?;
        let arguments = arguments(info, family, options)?;
        if info.kind == ProbeKind::EspUsb {
            usb::drain(info);
        }
        Self::connect(&program, &arguments, family)
    }

    /// With any configuration of OpenOCD.
    pub fn connect(program: &Path, arguments: &[String], family: Family) -> Result<Self> {
        let mut openocd = OpenOcd::start(program, arguments)?;
        let cores = openocd.run("target names")?;
        let mut esp = Self {
            openocd,
            family,
            cores: cores.split_whitespace().map(str::to_owned).collect(),
            core: 0,
            running: true,
            reason: Halt::Request,
            breakpoints: Vec::new(),
            watchpoints: Vec::new(),
        };
        if family.architecture == Architecture::RiscV {
            esp.wake_up()?;
            esp.openocd.run("riscv set_maskisr steponly")?;
        }
        esp.running = esp.is_running()?;
        Ok(esp)
    }

    /// After another debugger has left the chip halted and its watchdog has
    /// reset it, the core does not answer at first. OpenOCD then halts it and
    /// gives up after 5 seconds, but the second time it answers.
    fn wake_up(&mut self) -> Result<()> {
        if self.is_running().is_err() {
            self.openocd.run("[target current] arp_examine")?;
            if !self.is_running()? {
                self.openocd.run("resume")?;
            }
        }
        Ok(())
    }

    fn is_running(&mut self) -> Result<bool> {
        let state = self
            .openocd
            .run("[target current] arp_poll; [target current] curstate")?;
        match state.as_str() {
            "halted" => Ok(false),
            "running" => Ok(true),
            // A reset by the program. It runs again in a moment.
            "reset" | "debug-running" => Ok(true),
            _ => Err(Error::Target(
                "the chip does not answer. Check the cable and the power".into(),
            )),
        }
    }

    fn word(&mut self, register: &str) -> Result<u32> {
        let answer = self
            .openocd
            .run(&format!("get_reg -force {{{register}}}"))?;
        let value = answer.split_whitespace().next_back();
        let value = value.and_then(number);
        value.ok_or_else(|| Error::Target(format!("cannot read the register {register}")))
    }

    /// Finds out why the chip has stopped, and which core did it.
    fn stopped(&mut self) -> Result<()> {
        let mut reason = Halt::Request;
        for core in 0..self.cores.len() {
            self.select(core)?;
            match self.reason_of_core()? {
                Halt::Request => {}
                found => {
                    reason = found;
                    break;
                }
            }
        }
        if reason == Halt::Request {
            self.select(0)?;
        }
        if reason == Halt::Watchpoint {
            // The core has stopped before the access.
            self.openocd.run("step")?;
        }
        self.reason = reason;
        Ok(())
    }

    fn select(&mut self, core: usize) -> Result<()> {
        if self.core != core {
            self.openocd.run(&format!("targets {}", self.cores[core]))?;
            self.core = core;
        }
        Ok(())
    }

    fn reason_of_core(&mut self) -> Result<Halt> {
        let pc = self.word("pc")?;
        if self.breakpoints.iter().any(|known| known.address == pc) {
            return Ok(Halt::Breakpoint);
        }
        let (breakpoint, watchpoint) = match self.family.architecture {
            Architecture::Xtensa => {
                let cause = self.word("debugcause")?;
                (cause & 0b1_1010 != 0, cause & 0b100 != 0)
            }
            _ => {
                let cause = self.word("dcsr")? >> 6 & 7;
                (cause == 1, cause == 2)
            }
        };
        Ok(match (breakpoint, watchpoint) {
            (_, true) => Halt::Watchpoint,
            (true, _) => Halt::Breakpoint,
            _ => Halt::Request,
        })
    }

    /// Stops the program for a moment if it runs, unless it stops by itself.
    fn paused<T>(&mut self, action: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.halted()?.is_some() {
            return action(self);
        }
        self.halt()?;
        let result = action(self);
        if self.reason == Halt::Request {
            self.resume()?;
        }
        result
    }

    fn resume(&mut self) -> Result<()> {
        self.openocd.run("resume")?;
        self.running = true;
        Ok(())
    }

    /// Only RISC-V cores have a way to the memory that does not need them.
    fn reads_while_running(&self) -> bool {
        self.family.architecture == Architecture::RiscV
    }

    fn read(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        // Words where possible, as registers of the hardware need.
        let width = [4, 2].into_iter().find(|width| {
            address.is_multiple_of(*width) && (data.len() as u32).is_multiple_of(*width)
        });
        let width = width.unwrap_or(1) as usize;
        let mut address = address;
        for part in data.chunks_mut(CHUNK) {
            let (bits, count) = (width * 8, part.len() / width);
            let command = format!("read_memory {address:#x} {bits} {count}");
            let answer = self.openocd.run(&command)?;
            let values: Option<Vec<u32>> = answer.split_whitespace().map(number).collect();
            let values = values.filter(|values| values.len() == count);
            let values = values.ok_or_else(|| {
                Error::Target(format!("cannot read the memory at {address:#010x}"))
            })?;
            for (bytes, value) in part.chunks_mut(width).zip(values) {
                bytes.copy_from_slice(&value.to_le_bytes()[..width]);
            }
            address += part.len() as u32;
        }
        Ok(())
    }

    fn write(&mut self, address: u32, data: &[u8]) -> Result<()> {
        let width = [4, 2].into_iter().find(|width| {
            address.is_multiple_of(*width) && (data.len() as u32).is_multiple_of(*width)
        });
        let width = width.unwrap_or(1) as usize;
        let mut address = address;
        for part in data.chunks(CHUNK) {
            let values: Vec<_> = part
                .chunks(width)
                .map(|bytes| {
                    let mut value = [0; 4];
                    value[..width].copy_from_slice(bytes);
                    format!("{:#x}", u32::from_le_bytes(value))
                })
                .collect();
            let (bits, values) = (width * 8, values.join(" "));
            self.openocd
                .run(&format!("write_memory {address:#x} {bits} {{{values}}}"))?;
            address += part.len() as u32;
        }
        Ok(())
    }

    /// Where Xtensa chips run code from the flash.
    fn is_in_flash(&self, address: u32) -> bool {
        match self.family.id {
            "esp32" => (0x400C_2000..0x40C0_0000).contains(&address),
            "esp32s2" => (0x4008_0000..0x4080_0000).contains(&address),
            _ => (0x4200_0000..0x4400_0000).contains(&address),
        }
    }

    /// Xtensa cores have only two breakpoints, so those in the memory must be
    /// software. But the bootloader writes the program there, over them.
    fn place(&self, address: u32) -> Place {
        let xtensa = self.family.architecture == Architecture::Xtensa;
        let used = self.breakpoints.iter();
        let used = used.filter(|one| one.place == Place::Hardware).count();
        if xtensa && !self.is_in_flash(address) {
            Place::Later
        } else if used < self.family.units.0 {
            Place::Hardware
        } else {
            Place::Software
        }
    }

    /// Returns the length of the instruction.
    fn insert(&mut self, address: u32, place: Place) -> Result<u8> {
        let hardware = if place == Place::Hardware { " hw" } else { "" };
        let length = if self.family.architecture == Architecture::Xtensa {
            3
        } else {
            let mut code = [0; 2];
            self.read(address, &mut code)?;
            if code[0] & 3 == 3 { 4 } else { 2 }
        };
        self.openocd
            .run(&format!("bp {address:#x} {length}{hardware}"))?;
        Ok(length)
    }

    /// Sets the breakpoints that waited, when the program is in the memory.
    fn insert_waiting(&mut self) -> Result<()> {
        let waits = |one: &Breakpoint| one.place == Place::Later;
        if !self.breakpoints.iter().any(waits) {
            return Ok(());
        }
        let pc = self.word("pc")?;
        if !self.is_in_flash(pc) {
            return Ok(());
        }
        for index in 0..self.breakpoints.len() {
            if waits(&self.breakpoints[index]) {
                let address = self.breakpoints[index].address;
                self.breakpoints[index].length = self.insert(address, Place::Software)?;
                self.breakpoints[index].place = Place::Software;
            }
        }
        Ok(())
    }

    /// A reset clears the units of the core, but OpenOCD believes that they are
    /// still set.
    fn insert_again(&mut self) -> Result<()> {
        for one in &self.breakpoints {
            if one.place == Place::Hardware {
                let (address, length) = (one.address, one.length);
                self.openocd.run(&format!("rbp {address:#x}"))?;
                self.openocd.run(&format!("bp {address:#x} {length} hw"))?;
            }
        }
        for one in &self.watchpoints {
            self.openocd.run(&format!("rwp {:#x}", one.address))?;
            self.openocd.run(&watch_command(one))?;
        }
        Ok(())
    }

    /// Before the memory gets lost in a reset.
    fn remove_from_memory(&mut self) -> Result<()> {
        for index in 0..self.breakpoints.len() {
            let one = &self.breakpoints[index];
            let address = one.address;
            if one.place == Place::Software && !self.is_in_flash(address) {
                self.openocd.run(&format!("rbp {address:#x}"))?;
                self.breakpoints[index].place = Place::Later;
            }
        }
        Ok(())
    }
}

impl Drop for Esp {
    /// OpenOCD would leave a halted chip halted.
    fn drop(&mut self) {
        if !matches!(self.is_running(), Ok(false)) {
            return;
        }
        for one in &self.breakpoints {
            if one.place != Place::Later {
                let _ = self.openocd.run(&format!("rbp {:#x}", one.address));
            }
        }
        for one in &self.watchpoints {
            let _ = self.openocd.run(&format!("rwp {:#x}", one.address));
        }
        let _ = self.openocd.run("resume");
    }
}

/// What OpenOCD must know about the probe and the chip.
fn arguments(info: &ProbeInfo, family: Family, options: &Options) -> Result<Vec<String>> {
    let id = family.id;
    let target = format!("target/{id}.cfg");
    // OpenOCD would look for the threads by itself, which takes time at each
    // halt.
    let mut arguments = vec!["-c".to_owned(), "set ESP_RTOS none".to_owned()];
    let mut add = |option: &str, value: String| arguments.extend([option.to_owned(), value]);
    match info.kind {
        ProbeKind::EspUsb if !family.has_usb_probe => {
            return Err(Error::Unsupported(format!(
                "{} has no debug probe of its own. Connect an ESP-Prog or a J-Link to its JTAG \
                 pins",
                family.name
            )));
        }
        ProbeKind::EspUsb => {
            add("-f", "interface/esp_usb_jtag.cfg".into());
            add("-f", target);
        }
        ProbeKind::EspProg2 => add("-f", format!("board/{id}-bridge.cfg")),
        ProbeKind::EspProg => {
            add("-f", "interface/ftdi/esp_ftdi.cfg".into());
            add("-f", target);
        }
        ProbeKind::JLink => {
            add("-f", "interface/jlink.cfg".into());
            add("-c", "transport select jtag".into());
            add("-f", target);
        }
        _ => {
            return Err(Error::Unsupported(format!(
                "{} cannot debug ESP32 chips, which need JTAG",
                info.kind.name()
            )));
        }
    }
    arguments.extend(serial(info));
    let mut add = |option: &str, value: String| arguments.extend([option.to_owned(), value]);
    if matches!(info.kind, ProbeKind::EspProg | ProbeKind::JLink) {
        add("-c", format!("adapter speed {}", options.speed_khz));
    }
    Ok(arguments)
}

fn number(text: &str) -> Option<u32> {
    match text.strip_prefix("0x") {
        // Some registers have more than 32 bits, which are not used.
        Some(digits) => u64::from_str_radix(digits, 16).ok().map(|v| v as u32),
        None => text.parse().ok(),
    }
}

fn watch_command(watchpoint: &Watchpoint) -> String {
    let Watchpoint { address, size, .. } = watchpoint;
    let access = match watchpoint.access {
        Access::Read => "r",
        Access::Write => "w",
        Access::Any => "a",
    };
    format!("wp {address:#x} {size} {access}")
}

/// OpenOCD's name for a register.
fn name(register: Register) -> String {
    match register.name().as_str() {
        "s0" => "fp".into(),
        name => name.to_owned(),
    }
}

impl Probe for Esp {
    fn version(&self) -> String {
        let text = self.openocd.version.as_str();
        let text = text.strip_prefix("Open On-Chip Debugger").unwrap_or(text);
        let version = text.split_whitespace().next().unwrap_or("");
        format!("OpenOCD {version}").trim().to_owned()
    }

    fn architecture(&self) -> Architecture {
        self.family.architecture
    }

    fn chip(&self) -> Option<&'static str> {
        Some(self.family.name)
    }

    fn target_voltage_mv(&mut self) -> Result<Option<u32>> {
        Ok(None)
    }

    /// Stops Xtensa cores for a moment.
    fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        if !self.running || self.reads_while_running() {
            return self.read(address, data);
        }
        self.paused(|esp| esp.read(address, data))
    }

    fn write_memory(&mut self, address: u32, data: &[u8]) -> Result<()> {
        if !self.running || self.reads_while_running() {
            return self.write(address, data);
        }
        self.paused(|esp| esp.write(address, data))
    }

    fn halted(&mut self) -> Result<Option<Halt>> {
        if self.running && !self.is_running()? {
            self.running = false;
            self.stopped()?;
            self.insert_waiting()?;
        }
        // The program or a button has done it.
        let has_units = !self.watchpoints.is_empty()
            || self.breakpoints.iter().any(|b| b.place == Place::Hardware);
        if self.openocd.was_reset() && has_units {
            self.paused(|esp| esp.insert_again())?;
        }
        Ok((!self.running).then_some(self.reason))
    }

    fn halt(&mut self) -> Result<()> {
        if self.halted()?.is_some() {
            return Ok(());
        }
        self.openocd.run("halt")?;
        self.halted()?;
        Ok(())
    }

    fn run(&mut self) -> Result<()> {
        self.resume()
    }

    fn step(&mut self) -> Result<()> {
        self.openocd.run("step")?;
        self.reason = Halt::Request;
        self.insert_waiting()
    }

    fn reset_and_halt(&mut self) -> Result<()> {
        if self.breakpoints.iter().any(|b| b.place == Place::Software) {
            self.halt()?;
            self.remove_from_memory()?;
        }
        self.openocd.run("reset halt")?;
        self.select(0)?;
        self.running = false;
        self.reason = Halt::Request;
        self.openocd.was_reset();
        self.insert_again()
    }

    fn read_register(&mut self, register: Register) -> Result<u32> {
        let answer = self
            .openocd
            .run(&format!("get_reg {{{}}}", name(register)))?;
        let value = answer.split_whitespace().next_back().and_then(number);
        value.ok_or_else(|| Error::Target(format!("cannot read {}", register.name())))
    }

    fn write_register(&mut self, register: Register, value: u32) -> Result<()> {
        let command = format!("set_reg {{{} {value:#x}}}", name(register));
        self.openocd.run(&command).map(|_| ())
    }

    fn breakpoint_limit(&mut self) -> Result<usize> {
        Ok(BREAKPOINTS)
    }

    fn set_breakpoint(&mut self, address: u32) -> Result<()> {
        if self.breakpoints.iter().any(|one| one.address == address) {
            return Ok(());
        }
        let place = self.place(address);
        let length = if place == Place::Later {
            0
        } else {
            self.paused(|esp| esp.insert(address, place))?
        };
        self.breakpoints.push(Breakpoint {
            address,
            length,
            place,
        });
        if place == Place::Later && !self.running {
            self.insert_waiting()?;
        }
        Ok(())
    }

    fn clear_breakpoint(&mut self, address: u32) -> Result<()> {
        let known = self.breakpoints.iter().position(|b| b.address == address);
        let Some(index) = known else {
            return Ok(());
        };
        if self.breakpoints[index].place != Place::Later {
            self.paused(|esp| esp.openocd.run(&format!("rbp {address:#x}")))?;
        }
        self.breakpoints.remove(index);
        Ok(())
    }

    fn watchpoint_limits(&mut self) -> Result<WatchpointLimits> {
        Ok(WatchpointLimits {
            count: self.family.units.1,
            size: 64,
        })
    }

    fn set_watchpoint(&mut self, watchpoint: &Watchpoint) -> Result<()> {
        self.paused(|esp| esp.openocd.run(&watch_command(watchpoint)))?;
        self.watchpoints.push(*watchpoint);
        Ok(())
    }

    fn clear_watchpoint(&mut self, watchpoint: &Watchpoint) -> Result<()> {
        let known = self.watchpoints.iter().position(|one| one == watchpoint);
        let Some(index) = known else {
            return Ok(());
        };
        let address = watchpoint.address;
        self.paused(|esp| esp.openocd.run(&format!("rwp {address:#x}")))?;
        self.watchpoints.remove(index);
        Ok(())
    }

    /// OpenOCD does not tell which one it was.
    fn watchpoint_hit(&mut self) -> Result<Option<u32>> {
        Ok(match self.watchpoints.as_slice() {
            [only] => Some(only.address),
            _ => None,
        })
    }

    /// The first bank of OpenOCD is the whole flash, with the size that the chip
    /// tells. The chip itself then looks at each sector.
    fn erase(&mut self) -> Result<()> {
        self.reset_and_halt()?;
        self.remove_from_memory()?;
        self.openocd.run_for("flash erase_sector 0 0 last", ERASE)?;
        let answer = self.openocd.run_for("flash erase_check 0", ERASE)?;
        if !is_empty(&answer) {
            return Err(Error::Target(
                "the flash is not empty after erasing it. Try again, and look at the power of \
                 the board"
                    .into(),
            ));
        }
        self.reset_and_halt()
    }

    fn program(&mut self, elf: &Path) -> Result<()> {
        let images = esp::images(elf)?;
        self.halt()?;
        self.remove_from_memory()?;
        for (offset, file) in images {
            let file = file.display().to_string().replace('\\', "/");
            if file.contains(['{', '}']) {
                return Err(Error::Target(format!("OpenOCD cannot read {file}")));
            }
            let command = format!("program_esp {{{file}}} {offset:#x} verify compress");
            self.openocd.run_for(&command, PROGRAM)?;
        }
        self.reset_and_halt()
    }
}

/// Whether OpenOCD found no sector with data. It lists all others.
fn is_empty(answer: &str) -> bool {
    answer.contains("Bank is erased") && !answer.contains("not erased")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What OpenOCD said of an ESP32-C6, before and after.
    #[test]
    fn knows_an_empty_flash() {
        let before =
            "successfully checked erase state\n\t#  0: 0x00000000 (0x1000 4kB) not erased\n";
        assert!(!is_empty(before));
        assert!(is_empty(
            "successfully checked erase state\n\tBank is erased"
        ));
        assert!(!is_empty(""), "no answer is no proof");
    }

    /// The first line is what an ESP32-C6 said.
    #[test]
    fn a_chip_tells_its_name_over_jtag() {
        let c6 = "Info : JTAG tap: auto0.tap tap/device found: 0x0000dc25 (mfg: 0x612 (Espressif \
                  Systems), part: 0x000d, ver: 0x0)\n";
        assert_eq!(chip_in(c6), Some("ESP32-C6"));
        assert_eq!(chip_in("tap/device found: 0x120034e5"), Some("ESP32-S3"));
        assert_eq!(chip_in("tap/device found: 0x4ba00477"), None);
        assert_eq!(
            chip_in("Error: esp_usb_jtag: could not find or open device!"),
            None
        );
    }

    fn info(kind: ProbeKind, serial: &str) -> ProbeInfo {
        ProbeInfo {
            id: String::new(),
            kind,
            serial: serial.into(),
            vendor_id: 0,
            product_id: 0,
        }
    }

    #[test]
    fn describes_the_probe() {
        let options = Options::default();
        let all = |kind, chip| {
            let family = Family::of(chip).unwrap();
            arguments(&info(kind, "7C:DF:A1"), family, &options).map(|all| all.join(" "))
        };
        let own = all(ProbeKind::EspUsb, "ESP32-C3").unwrap();
        assert!(own.contains("interface/esp_usb_jtag.cfg -f target/esp32c3.cfg"));
        assert!(own.contains("adapter serial {7C:DF:A1}"));
        assert!(!own.contains("speed"));
        let jlink = all(ProbeKind::JLink, "ESP32-WROOM-32").unwrap();
        assert!(jlink.contains("jtag -f target/esp32.cfg"));
        assert!(jlink.contains("adapter speed 4000"));
        let none = all(ProbeKind::EspUsb, "ESP32").unwrap_err().to_string();
        assert!(none.contains("ESP-Prog"));
        assert!(all(ProbeKind::StLinkV2, "ESP32-C3").is_err());
    }

    #[test]
    fn reads_numbers() {
        assert_eq!(number("0x2a"), Some(42));
        assert_eq!(number("42"), Some(42));
        assert_eq!(number("x"), None);
    }
}
