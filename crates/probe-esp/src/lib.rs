//! Debugs ESP32 chips with Espressif's version of OpenOCD, which comes with
//! ESP-IDF. Most of these chips need only a USB cable.

mod gdb;
mod openocd;
mod usb;

use std::{
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use gdb::Gdb;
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
/// Lets OpenOCD write breakpoints into the flash at once.
const NO_WAITING: &str = "esp disable_lazy_breakpoints";
/// Keeps interrupts away from single steps.
const MASK: &str = "riscv set_maskisr";
/// Where each core of an ESP32 switches its cache of the flash on and off:
/// `DPORT_PRO_CACHE_CTRL_REG` and `DPORT_APP_CACHE_CTRL_REG`.
const CACHES: [u32; 2] = [0x3FF0_0040, 0x3FF0_0058];
const CACHE_ON: u32 = 1 << 3;
/// Where an ESP32-C6 shuts the way of the core to its cache, and of the
/// debugger: `EXTMEM_L1_CACHE_CTRL_REG`. `Cache_Suspend_ICache` and
/// `Cache_Disable_ICache` in its ROM set both bits, and `Cache_Enable_ICache`
/// clears them.
const C6_CACHE: u32 = 0x600C_8004;
const C6_CACHE_SHUT: u32 = 0b11;
/// Erasing a sector takes up to 0.4 seconds, and the cache is off for so long.
/// A bootloader needs more time for a larger program.
const CACHE_WAIT: Duration = Duration::from_secs(3);
/// `VECBASE` of an Xtensa core after a reset. The bootloader leaves it so, and
/// the program sets its own as soon as it runs.
const ROM_VECTORS: u32 = 0x4000_0000;
/// How often to look whether the program is loaded, if its entry is not known.
const LOOK: Duration = Duration::from_millis(50);

pub struct Esp {
    openocd: OpenOcd,
    gdb: Gdb,
    family: Family,
    /// Several in chips with two cores, which halt and run together.
    cores: Vec<String>,
    /// The one that is shown.
    core: usize,
    running: bool,
    reason: Halt,
    breakpoints: Vec<Breakpoint>,
    watchpoints: Vec<Watchpoint>,
    /// Whether the bootloader has written the program to the memory since the
    /// last reset.
    is_loaded: bool,
    looked: Instant,
    /// Where the program begins, if it is known.
    entry: Option<Entry>,
    /// Whether the core stands at the entry only for this driver, and must go on.
    is_passing: bool,
    /// Whether the program stands still only for looks at its memory.
    is_looking: bool,
}

/// The first instruction of the program. The core stops there after a reset, so
/// that breakpoints in the RAM are set as soon as the program is in it, however
/// slow the computer is.
struct Entry {
    address: u32,
    /// The bootloader can have code of its own at the same address.
    code: Vec<u8>,
    is_set: bool,
    /// Address and length of a breakpoint in the flash whose unit is used
    /// meanwhile. No code of the program runs there before the entry.
    lender: Option<(u32, u8)>,
}

struct Breakpoint {
    address: u32,
    /// Of the instruction, if it is known already.
    length: u8,
    place: Place,
    /// The instruction itself, if OpenOCD has put another one in its place.
    code: Vec<u8>,
}

impl Breakpoint {
    fn later(address: u32) -> Self {
        Self {
            address,
            length: 0,
            place: Place::Later,
            code: Vec::new(),
        }
    }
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
            "Espressif's OpenOCD is missing. It comes with ESP-IDF. Install that in Settings → \
             Packages, or with `blinkwright install esp-idf`"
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
        let mut openocd = OpenOcd::start(&program, &arguments)?;
        let more = commands_for(&family);
        openocd.check_commands(&more.iter().map(String::as_str).collect::<Vec<_>>())?;
        Self::with(openocd, family)
    }

    /// With any configuration of OpenOCD.
    pub fn connect(program: &Path, arguments: &[String], family: Family) -> Result<Self> {
        Self::with(OpenOcd::start(program, arguments)?, family)
    }

    fn with(mut openocd: OpenOcd, family: Family) -> Result<Self> {
        let cores = openocd.run("target names")?;
        let is_riscv = family.architecture == Architecture::RiscV;
        // After another debugger has left the chip halted and its watchdog has
        // reset it, the core does not answer at first. OpenOCD then halts it and
        // gives up after 5 seconds, but the second time it answers.
        let was_lost = is_riscv && is_running(&mut openocd).is_err();
        if was_lost {
            openocd.run("[target current] arp_examine")?;
        }
        let gdb = Gdb::connect(openocd.gdb_port)?;
        let mut esp = Self {
            openocd,
            gdb,
            family,
            cores: cores.split_whitespace().map(str::to_owned).collect(),
            core: 0,
            running: true,
            reason: Halt::Request,
            breakpoints: Vec::new(),
            watchpoints: Vec::new(),
            is_loaded: false,
            looked: Instant::now(),
            entry: None,
            is_passing: false,
            is_looking: false,
        };
        if was_lost && !esp.is_running()? {
            esp.resume()?;
        }
        if is_riscv {
            esp.openocd.run(&format!("{MASK} steponly"))?;
        }
        // GDB removes and sets all breakpoints at each stop, so OpenOCD waits
        // with those in the flash until the program goes on. Here they stay, and
        // the answer must tell whether one was really written. Versions up to
        // March 2024, as with ESP-IDF 5.3.1, never wait and lack this command.
        // Only that of July 2024 waits and cannot be told otherwise.
        if esp.openocd.knows(NO_WAITING)? {
            esp.openocd.run(NO_WAITING)?;
        }
        esp.running = esp.is_running()?;
        Ok(esp)
    }

    fn is_running(&mut self) -> Result<bool> {
        is_running(&mut self.openocd)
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
        let mut found = (Halt::Request, 0);
        for core in 0..self.cores.len() {
            self.select(core)?;
            let reason = self.reason_of_core()?;
            // OpenOCD puts a breakpoint before a watched variable too.
            if reason == Halt::Breakpoint || found.0 == Halt::Request && reason != Halt::Request {
                found = (reason, core);
            }
            if reason == Halt::Breakpoint {
                break;
            }
        }
        let (reason, core) = found;
        self.select(core)?;
        if reason == Halt::Watchpoint {
            // The core has stopped before the access.
            self.gdb.step(self.core)?;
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

    fn poll(&mut self) -> Result<Option<Halt>> {
        let has_stopped = self.running && !self.is_running()?;
        // The program or a button has done it.
        let was_reset = self.openocd.was_reset();
        if was_reset {
            self.wait_again();
        }
        if has_stopped {
            self.running = false;
            self.stopped()?;
            self.look_at_entry()?;
            self.insert_waiting()?;
        }
        // Those that wait need a unit at the entry.
        let has_points = !self.watchpoints.is_empty()
            || self.breakpoints.iter().any(|b| b.place != Place::Software);
        if was_reset && has_points {
            self.paused(|esp| esp.insert_again())?;
        }
        Ok((!self.running).then_some(self.reason))
    }

    /// Stops the program for a moment if it runs, unless it stops by itself. At
    /// the entry it stands only for this driver, so it goes on from there too.
    fn paused<T>(&mut self, action: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.poll()?.is_some() && !self.is_passing {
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
        self.is_passing = false;
        self.wait_at_entry()?;
        self.gdb.go_on(self.core, &mut self.openocd)?;
        self.running = true;
        Ok(())
    }

    /// While the program has its cache off, a look at the flash gives wrong
    /// bytes, and counts as an error of the program, which then crashes. So this
    /// waits until it is on again. The core stands still meanwhile, or it could
    /// switch the cache off between the question and the look.
    fn with_flash<T>(
        &mut self,
        address: u32,
        mut action: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let start = Instant::now();
        loop {
            let look = Instant::now();
            // While it is off, there is no need to stop the program.
            if !self.is_shut()? {
                let result = self.paused(|esp| {
                    if esp.lacks_cache(address)? {
                        return Ok(None);
                    }
                    action(esp).map(Some)
                })?;
                if let Some(result) = result {
                    return Ok(result);
                }
            }
            if !self.running || start.elapsed() > CACHE_WAIT {
                return Err(Error::Target(format!(
                    "the flash cannot be read at {address:#010x} yet. The program is still \
                     starting, or writes there, and a look could crash it. Let it run on, and try \
                     again"
                )));
            }
            // Each look stops the program for up to 0.03 seconds. It must run in
            // between, or it never gets to where it can be read.
            thread::sleep(look.elapsed().max(Duration::from_millis(5)));
        }
    }

    /// Only tried with an ESP32 and an ESP32-C6. Others have other registers.
    fn needs_cache(&self, address: u32) -> bool {
        let is_data = (0x3F40_0000..0x3FC0_0000).contains(&address);
        match self.family.id {
            "esp32" => is_data || self.is_in_flash(address),
            "esp32c6" => self.is_in_flash(address),
            _ => false,
        }
    }

    fn lacks_cache(&mut self, address: u32) -> Result<bool> {
        if !self.needs_cache(address) {
            return Ok(false);
        }
        let is_off = match self.family.id {
            "esp32" => self.control(CACHES[self.core.min(1)])? & CACHE_ON == 0,
            _ => self.is_shut()?,
        };
        // Until the program starts, its pages are not there, although the
        // bootloader has the cache on for its own.
        Ok(is_off || !self.has_started()?)
    }

    /// An ESP32-C6 tells it also while it runs.
    fn is_shut(&mut self) -> Result<bool> {
        Ok(self.family.id == "esp32c6" && self.control(C6_CACHE)? & C6_CACHE_SHUT != 0)
    }

    fn control(&mut self, register: u32) -> Result<u32> {
        let mut value = [0; 4];
        self.read(register, &mut value)?;
        Ok(u32::from_le_bytes(value))
    }

    /// Lets OpenOCD read the flash with code of its own in the RAM of the chip,
    /// in whole words. That takes 0.7 seconds, but needs neither the cache nor a
    /// program that has started.
    fn read_past_cache(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        let begin = address & !3;
        let skipped = (address - begin) as usize;
        let length = (skipped + data.len()).next_multiple_of(4);
        let answer = self
            .openocd
            .run(&format!("flash mdb {begin:#x} {length}"))?;
        let bytes = flash_bytes(&answer);
        let found = bytes.get(skipped..skipped + data.len());
        let found = found
            .ok_or_else(|| Error::Target(format!("cannot read the flash at {address:#010x}")))?;
        data.copy_from_slice(found);
        Ok(())
    }

    /// Only RISC-V cores have a way to the memory that does not need them.
    fn reads_while_running(&self, address: u32) -> bool {
        self.family.architecture == Architecture::RiscV && !self.needs_cache(address)
    }

    fn read(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        // Words where possible, as registers of the hardware need.
        let width = [4, 2].into_iter().find(|width| {
            address.is_multiple_of(*width) && (data.len() as u32).is_multiple_of(*width)
        });
        let width = width.unwrap_or(1) as usize;
        let begin = address;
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
        self.hide_breakpoints(begin, data);
        Ok(())
    }

    /// Shows the program as it is, without the instructions that stop it.
    fn hide_breakpoints(&self, address: u32, data: &mut [u8]) {
        let used = self.breakpoints.iter();
        for one in used.filter(|one| one.place == Place::Software) {
            for (at, byte) in (one.address..).zip(&one.code) {
                let offset = at.wrapping_sub(address) as usize;
                if let Some(found) = data.get_mut(offset) {
                    *found = *byte;
                }
            }
        }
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

    /// The units of the core are for the flash, which must be written for each
    /// breakpoint without one. OpenOCD does that with code of its own in the RAM,
    /// and a unit there would stop it. In the RAM, a breakpoint can stand in the
    /// program itself, but the bootloader writes the program there, over it.
    fn place(&self, address: u32) -> Place {
        let xtensa = self.family.architecture == Architecture::Xtensa;
        let used = self.breakpoints.iter();
        let used = used.filter(|one| one.place == Place::Hardware).count();
        let is_full = used >= self.family.units.0;
        if self.is_in_flash(address) {
            if is_full {
                Place::Software
            } else {
                Place::Hardware
            }
        } else if xtensa || is_full || self.is_written() {
            Place::Later
        } else {
            Place::Hardware
        }
    }

    /// Whether a breakpoint stands in the flash.
    fn is_written(&self) -> bool {
        let mut all = self.breakpoints.iter();
        all.any(|one| one.place == Place::Software && self.is_in_flash(one.address))
    }

    /// For a breakpoint in the flash when all units are in use. One in the RAM
    /// gives its unit away.
    fn insert_in_flash(&mut self, address: u32) -> Result<Breakpoint> {
        // A program that began without a debugger lets no other code run in its
        // RAM. It would crash.
        if self.openocd.run(&is_protected(&self.family))? != "0" {
            return Err(Error::Target(
                "this program began without the debugger, and protects its memory. Restart it here \
                 to set more breakpoints"
                    .into(),
            ));
        }
        let in_ram = self
            .breakpoints
            .iter()
            .position(|one| one.place == Place::Hardware && !self.is_in_flash(one.address));
        let Some(index) = in_ram else {
            return self.insert(address, Place::Software);
        };
        let moved = self.breakpoints[index].address;
        self.openocd.run(&format!("rbp {moved:#x}"))?;
        self.breakpoints[index] = Breakpoint::later(moved);
        self.insert_waiting()?;
        self.insert(address, Place::Hardware)
    }

    /// OpenOCD writes a breakpoint into the flash only if it is asked for one of
    /// the core and none is free. It takes others for the RAM, and a write to the
    /// place of the flash fails, or the program crashes.
    fn insert(&mut self, address: u32, place: Place) -> Result<Breakpoint> {
        self.leave_entry()?;
        let asks_for_unit = place == Place::Hardware || self.is_in_flash(address);
        let hardware = if asks_for_unit { " hw" } else { "" };
        let is_xtensa = self.family.architecture == Architecture::Xtensa;
        let is_written = place == Place::Software;
        let mut code = vec![0xFF; if is_xtensa { 3 } else { 4 }];
        if is_written || !is_xtensa {
            if !self.lacks_cache(address)? {
                self.read(address, &mut code)?;
            } else if is_written {
                self.read_past_cache(address, &mut code)?;
            }
        }
        let length = length(&code, self.family.architecture);
        code.truncate(if is_written { length.into() } else { 0 });
        self.openocd
            .run(&format!("bp {address:#x} {length}{hardware}"))?;
        Ok(Breakpoint {
            address,
            length,
            place,
            code,
        })
    }

    /// Sets the breakpoints that waited, when the program is in the memory.
    fn insert_waiting(&mut self) -> Result<()> {
        let waits = |one: &Breakpoint| one.place == Place::Later;
        if !self.breakpoints.iter().any(waits) {
            return Ok(());
        }
        if !self.is_loaded {
            self.looked = Instant::now();
            self.is_loaded = self.has_started()?;
        }
        if !self.is_loaded {
            return Ok(());
        }
        for index in 0..self.breakpoints.len() {
            if waits(&self.breakpoints[index]) {
                let address = self.breakpoints[index].address;
                if !self.breakpoints[index].code.is_empty() {
                    // OpenOCD believes that it is still there.
                    self.openocd.run(&format!("rbp {address:#x}"))?;
                }
                self.breakpoints[index] = self.insert(address, Place::Software)?;
            }
        }
        Ok(())
    }

    /// A reset clears the units of the core, but OpenOCD believes that they are
    /// still set.
    fn insert_again(&mut self) -> Result<()> {
        self.leave_entry()?;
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

    /// Before the core goes on. Does nothing if no breakpoint waits.
    fn wait_at_entry(&mut self) -> Result<()> {
        let waits = self.breakpoints.iter().any(|one| one.place == Place::Later);
        let Some(entry) = &mut self.entry else {
            return Ok(());
        };
        if !waits || self.is_loaded || entry.is_set {
            return Ok(());
        }
        let in_units = self.breakpoints.iter();
        let mut in_units = in_units.filter(|one| one.place == Place::Hardware);
        if in_units.clone().any(|one| one.address == entry.address) {
            // It stops the core there too.
            return Ok(());
        }
        if in_units.clone().count() >= self.family.units.0
            && let Some(Breakpoint {
                address, length, ..
            }) = in_units.next()
        {
            self.openocd.run(&format!("rbp {address:#x}"))?;
            entry.lender = Some((*address, *length));
        }
        let length = length(&entry.code, self.family.architecture);
        self.openocd
            .run(&format!("bp {:#x} {length} hw", entry.address))?;
        entry.is_set = true;
        Ok(())
    }

    /// Gives the unit back. The core must be halted.
    fn leave_entry(&mut self) -> Result<()> {
        let Some(entry) = &mut self.entry else {
            return Ok(());
        };
        if !entry.is_set {
            return Ok(());
        }
        self.openocd.run(&format!("rbp {:#x}", entry.address))?;
        entry.is_set = false;
        if let Some((address, length)) = entry.lender.take() {
            self.openocd.run(&format!("bp {address:#x} {length} hw"))?;
        }
        Ok(())
    }

    /// After a stop. At the entry, the bootloader has just finished its work, and
    /// the program has not done anything yet.
    fn look_at_entry(&mut self) -> Result<()> {
        let Some(entry) = self.entry.as_ref().filter(|_| !self.is_loaded) else {
            return Ok(());
        };
        let (address, wanted, is_set) = (entry.address, entry.code.clone(), entry.is_set);
        if self.word("pc")? != address {
            return Ok(());
        }
        let is_wanted = self.breakpoints.iter().any(|one| one.address == address);
        let mut code = vec![0; wanted.len()];
        self.read(address, &mut code)?;
        self.leave_entry()?;
        if code == wanted {
            self.is_loaded = true;
            self.is_passing = is_set && !is_wanted;
        } else if is_set {
            // The core does not leave an address with a breakpoint by itself.
            self.gdb.step(self.core)?;
            self.is_passing = true;
        }
        if self.is_passing {
            self.reason = Halt::Request;
        }
        Ok(())
    }

    /// Whether the program runs, and not the ROM or the bootloader any more: it
    /// takes its own table of interrupts first. The place of the core does not
    /// tell, because an idle program waits in the RAM.
    fn has_started(&mut self) -> Result<bool> {
        if self.family.architecture == Architecture::Xtensa {
            return Ok(self.word("vecbase")? != ROM_VECTORS);
        }
        // From `soc.h` of ESP-IDF.
        let rom = match self.family.id {
            "esp32p4" => 0x4FC0_0000..0x4FC2_0000,
            "esp32s31" => 0x2F80_0000..0x2F85_0000,
            _ => 0x4000_0000..0x4009_0000,
        };
        // The lowest bits are its mode, and after a reset only they are set.
        let table = self.word("mtvec")? & !0xFF;
        Ok(table != 0 && !rom.contains(&table))
    }

    /// After the program has reset the chip. OpenOCD must not touch the memory
    /// yet, because the bootloader may run there.
    fn wait_again(&mut self) {
        self.is_loaded = false;
        for index in 0..self.breakpoints.len() {
            let one = &self.breakpoints[index];
            if one.place == Place::Software && !self.is_in_flash(one.address) {
                self.breakpoints[index].place = Place::Later;
            }
        }
    }

    /// Before the memory gets lost in a reset.
    fn remove_from_memory(&mut self) -> Result<()> {
        for index in 0..self.breakpoints.len() {
            let one = &self.breakpoints[index];
            let address = one.address;
            if !one.code.is_empty() && !self.is_in_flash(address) {
                self.openocd.run(&format!("rbp {address:#x}"))?;
                self.breakpoints[index] = Breakpoint::later(address);
            }
        }
        Ok(())
    }
}

impl Drop for Esp {
    /// Without a debugger, a breakpoint that stays would crash the program.
    /// OpenOCD would also leave a halted chip halted.
    fn drop(&mut self) {
        let is_set = self.breakpoints.iter().any(|one| one.place != Place::Later);
        let is_at_entry = self.entry.as_ref().is_some_and(|entry| entry.is_set);
        let has_points = is_set || is_at_entry || !self.watchpoints.is_empty();
        match self.is_running() {
            Ok(true) if has_points && self.openocd.run("halt").is_ok() => {}
            Ok(false) => {}
            _ => return,
        }
        let _ = self.leave_entry();
        // Or it would be set again when the program goes on.
        self.entry = None;
        for one in &self.breakpoints {
            if one.place != Place::Later {
                let _ = self.openocd.run(&format!("rbp {:#x}", one.address));
            }
        }
        for one in &self.watchpoints {
            let _ = self.openocd.run(&format!("rwp {:#x}", one.address));
        }
        let _ = self.resume();
    }
}

/// Tells whether the program protects its memory.
fn is_protected(family: &Family) -> String {
    format!("{}_memprot_is_enabled", family.id)
}

/// What not every chip has.
fn commands_for(family: &Family) -> Vec<String> {
    let is_riscv = family.architecture == Architecture::RiscV;
    let mask = is_riscv.then(|| MASK.to_owned());
    mask.into_iter().chain([is_protected(family)]).collect()
}

fn is_running(openocd: &mut OpenOcd) -> Result<bool> {
    let state = openocd.run("[target current] arp_poll; [target current] curstate")?;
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

/// What OpenOCD must know about the probe and the chip.
fn arguments(info: &ProbeInfo, family: Family, options: &Options) -> Result<Vec<String>> {
    let id = family.id;
    let target = format!("target/{id}.cfg");
    // Each core is a thread for GDB, which can so name the one that makes a step.
    // OpenOCD would look for those of FreeRTOS, which takes time at each halt.
    let mut arguments = vec!["-c".to_owned(), "set ESP_RTOS hwthread".to_owned()];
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

/// Of an instruction. Those of an Xtensa core with two bytes have the same unit.
fn length(code: &[u8], architecture: Architecture) -> u8 {
    match code.first().map_or(0, |first| first & 3) {
        _ if architecture == Architecture::Xtensa => 3,
        3 => 4,
        _ => 2,
    }
}

/// Reads lines such as `0x42009fe8: a0 0f 13 84`.
fn flash_bytes(answer: &str) -> Vec<u8> {
    let lines = answer.lines().filter_map(|line| line.split_once(':'));
    let digits = lines.flat_map(|(_, bytes)| bytes.split_whitespace());
    digits
        .map_while(|two| u8::from_str_radix(two, 16).ok())
        .collect()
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
        format!("OpenOCD {}", self.openocd.version())
            .trim()
            .to_owned()
    }

    fn relies_on(&self) -> Option<(&'static str, String)> {
        Some((tools::OPENOCD, self.openocd.version().to_owned()))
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

    /// Stops Xtensa cores for a moment, and an ESP32-C6 for its flash.
    fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        if self.reads_while_running(address) {
            return self.read(address, data);
        }
        self.with_flash(address, |esp| esp.read(address, data))
    }

    fn write_memory(&mut self, address: u32, data: &[u8]) -> Result<()> {
        if self.reads_while_running(address) {
            return self.write(address, data);
        }
        self.with_flash(address, |esp| esp.write(address, data))
    }

    fn stops_to_read(&self) -> bool {
        self.family.architecture == Architecture::Xtensa
    }

    fn begin_looks(&mut self) -> Result<()> {
        if self.stops_to_read() && self.poll()?.is_none() {
            self.halt()?;
            self.is_looking = self.reason == Halt::Request;
        }
        Ok(())
    }

    fn end_looks(&mut self) -> Result<()> {
        if std::mem::take(&mut self.is_looking) {
            self.resume()?;
        }
        Ok(())
    }

    fn halted(&mut self) -> Result<Option<Halt>> {
        let mut state = self.poll()?;
        if self.is_passing {
            self.resume()?;
            state = None;
        }
        let waits = |one: &Breakpoint| one.place == Place::Later;
        let is_at_entry = self.entry.as_ref().is_some_and(|entry| entry.is_set);
        // The chip tells by itself when it comes to the entry.
        let is_waiting = state.is_none() && !is_at_entry && self.breakpoints.iter().any(waits);
        if is_waiting && self.looked.elapsed() > LOOK {
            // Each halt sets those that wait, if the program is loaded.
            self.paused(|_| Ok(()))?;
            return Ok((!self.running).then_some(self.reason));
        }
        Ok(state)
    }

    fn halt(&mut self) -> Result<()> {
        if self.poll()?.is_none() {
            self.openocd.run("halt")?;
            self.poll()?;
        }
        self.is_passing = false;
        Ok(())
    }

    fn set_entry(&mut self, entry: Option<(u32, Vec<u8>)>) {
        self.entry = entry.map(|(address, code)| Entry {
            address,
            code,
            is_set: false,
            lender: None,
        });
    }

    fn run(&mut self) -> Result<()> {
        self.resume()
    }

    fn step(&mut self) -> Result<()> {
        self.gdb.step(self.core)?;
        self.reason = Halt::Request;
        self.insert_waiting()
    }

    fn reset_and_halt(&mut self) -> Result<()> {
        if self.breakpoints.iter().any(|b| !b.code.is_empty()) {
            self.halt()?;
            self.remove_from_memory()?;
        }
        self.is_passing = false;
        self.openocd.run("reset halt")?;
        self.select(0)?;
        self.running = false;
        self.is_loaded = false;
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
        let breakpoint = match place {
            Place::Hardware => self.paused(|esp| esp.insert(address, place))?,
            Place::Software => self.paused(|esp| esp.insert_in_flash(address))?,
            Place::Later => Breakpoint::later(address),
        };
        self.breakpoints.push(breakpoint);
        if place == Place::Later {
            self.paused(|esp| esp.insert_waiting())?;
        }
        Ok(())
    }

    fn clear_breakpoint(&mut self, address: u32) -> Result<()> {
        let known = self.breakpoints.iter().position(|b| b.address == address);
        let Some(index) = known else {
            return Ok(());
        };
        let one = &self.breakpoints[index];
        if one.place != Place::Later || !one.code.is_empty() {
            self.paused(|esp| {
                esp.leave_entry()?;
                esp.openocd.run(&format!("rbp {address:#x}"))
            })?;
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
        self.leave_entry()?;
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
        self.leave_entry()?;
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
