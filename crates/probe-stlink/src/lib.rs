//! Native driver for ST-LINK/V2, V2-1 and STLINK-V3.
//!
//! Talks to the probe directly over USB. On Windows this goes through the USB
//! driver supplied by ST. Programming flash is left to ST's own
//! STM32CubeProgrammer, which knows the flash of every STM32.

pub mod programmer;
mod shared;
mod usb;

pub use programmer::board_name;
use std::{collections::BTreeSet, path::Path, thread, time::Duration};

use probe::{
    Error, Halt, Interface, Options, Probe, ProbeInfo, ProbeKind, Register, Result, Watchpoint,
    WatchpointLimits,
    cortex_m::{self, Words},
    dbgmcu::{self, Rest},
    nordic, swo,
};
use shared::Server;
use usb::UsbTransport;

const COMMAND_LEN: usize = 16;

mod cmd {
    pub const GET_VERSION: u8 = 0xF1;
    pub const DEBUG: u8 = 0xF2;
    pub const DFU: u8 = 0xF3;
    pub const SWIM: u8 = 0xF4;
    pub const GET_MODE: u8 = 0xF5;
    pub const GET_VOLTAGE: u8 = 0xF7;
    pub const GET_VERSION_V3: u8 = 0xFB;

    pub const DFU_EXIT: u8 = 0x07;
    pub const SWIM_EXIT: u8 = 0x01;

    // These follow `DEBUG`.
    pub const READ_MEM32: u8 = 0x07;
    pub const WRITE_MEM32: u8 = 0x08;
    pub const READ_MEM8: u8 = 0x0C;
    pub const WRITE_MEM8: u8 = 0x0D;
    pub const EXIT: u8 = 0x21;
    pub const ENTER: u8 = 0x30;
    pub const DRIVE_RESET: u8 = 0x3C;
    pub const LAST_STATUS: u8 = 0x3E;
    pub const START_TRACE: u8 = 0x40;
    pub const STOP_TRACE: u8 = 0x41;
    pub const TRACE_LENGTH: u8 = 0x42;
    pub const SET_SWD_DIVIDER: u8 = 0x43;
    pub const SET_JTAG_DIVIDER: u8 = 0x44;
    /// These two stay at one address.
    pub const WRITE_AGAIN: u8 = 0x50;
    pub const READ_AGAIN: u8 = 0x54;
    pub const OPEN_ACCESS_PORT: u8 = 0x4B;
    pub const SET_SPEED_V3: u8 = 0x61;
    pub const GET_SPEEDS_V3: u8 = 0x62;

    pub const ENTER_SWD: u8 = 0xA3;
    pub const ENTER_JTAG: u8 = 0xA4;
    pub const RESET_LOW: u8 = 0;
    pub const RESET_HIGH: u8 = 1;
}

const STATUS_OK: u8 = 0x80;
/// The target was busy. The same request can succeed a moment later.
const STATUS_WAIT: [u8; 2] = [0x10, 0x14];
const LONGEST_PAUSE: Duration = Duration::from_millis(64);
const MODE_DFU: u8 = 0;
const MODE_DEBUG: u8 = 2;
const MODE_SWIM: u8 = 3;

/// Oldest firmware accepted. Older versions need an ST firmware update.
const MIN_FIRMWARE_V2: u8 = 26;
const MIN_FIRMWARE_V3: u8 = 3;
/// From this firmware on, the access port must be opened first.
const ACCESS_PORT_FIRMWARE_V2: u8 = 28;

const PORT_CHOICE_FIRMWARE_V2: u8 = 32;
/// No STM32 works with less, in millivolts.
const LOWEST_VOLTAGE: u32 = 1500;
const CPUID: u32 = 0xE000_ED00;

/// Speed in kHz and the matching divider of V2 and V2-1, fastest first.
const SWD_DIVIDERS: [(u32, u16); 12] = [
    (4000, 0),
    (1800, 1),
    (1200, 2),
    (950, 3),
    (480, 7),
    (240, 15),
    (125, 31),
    (100, 40),
    (50, 79),
    (25, 158),
    (15, 265),
    (5, 798),
];
const JTAG_DIVIDERS: [(u32, u16); 7] = [
    (9000, 4),
    (4500, 8),
    (2250, 16),
    (1125, 32),
    (562, 64),
    (281, 128),
    (140, 256),
];

/// Bytes that the probe keeps until they are read.
const TRACE_BUFFER: u16 = 4096;
/// ST allows 2 MHz on a V2, and more than this on a V3.
const FASTEST_TRACE_V2: u32 = 2_000_000;
const FASTEST_TRACE_V3: u32 = 4_000_000;

/// The address counter of the access port wraps at this size.
const BLOCK: usize = 1024;
/// An ST-LINK/V2-1 keeps ten sessions, and answers so to the next.
const TOO_MANY: u8 = 0x31;

/// Longest transfer of single bytes that all models accept.
const BYTES: usize = 64;

/// Sends one command, then either sends `data` or reads `reply`.
trait Transport: Send {
    fn transfer(
        &mut self,
        command: &[u8; COMMAND_LEN],
        data: &[u8],
        reply: &mut [u8],
    ) -> Result<()>;

    /// Reads what the chip has sent over its SWO pin.
    fn receive_trace(&mut self, data: &mut [u8]) -> Result<()>;

    /// Whether other programs could use the probe at the same time.
    fn is_shared(&self) -> bool {
        false
    }

    /// Whether one of them does so now.
    fn has_others(&mut self) -> bool {
        false
    }
}

impl Transport for Box<dyn Transport> {
    fn transfer(
        &mut self,
        command: &[u8; COMMAND_LEN],
        data: &[u8],
        reply: &mut [u8],
    ) -> Result<()> {
        (**self).transfer(command, data, reply)
    }

    fn receive_trace(&mut self, data: &mut [u8]) -> Result<()> {
        (**self).receive_trace(data)
    }

    fn is_shared(&self) -> bool {
        (**self).is_shared()
    }

    fn has_others(&mut self) -> bool {
        (**self).has_others()
    }
}

/// Without a wish to share, the server is used only if it holds the probe for
/// another program, and nothing has to be set for that.
fn open_transport(info: &ProbeInfo, share: bool) -> Result<Box<dyn Transport>> {
    if share {
        return Ok(Box::new(Server::open(&info.serial, true)?));
    }
    let error = match UsbTransport::open(info) {
        Ok(transport) => return Ok(Box::new(transport)),
        Err(error) => error,
    };
    match Server::open(&info.serial, false) {
        Ok(server) => Ok(Box::new(server)),
        Err(_) => Err(error),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Version {
    hardware: u8,
    firmware: u8,
}

pub struct StLink {
    info: ProbeInfo,
    options: Options,
    version: Version,
    /// Absent only while ST's programmer uses the probe.
    driver: Option<Driver<Box<dyn Transport>>>,
}

impl StLink {
    pub fn open(info: &ProbeInfo, options: &Options) -> Result<Self> {
        match info.kind {
            ProbeKind::StLinkV2 | ProbeKind::StLinkV21 | ProbeKind::StLinkV3 => {}
            other => return Err(Error::Unsupported(other.name().into())),
        }
        let driver = Driver::connect(open_transport(info, options.share)?, options)?;
        Ok(Self {
            info: info.clone(),
            options: options.clone(),
            version: driver.version,
            driver: Some(driver),
        })
    }

    fn driver(&mut self) -> Result<&mut Driver<Box<dyn Transport>>> {
        if self.driver.is_none() {
            let transport = open_transport(&self.info, self.options.share)?;
            self.driver = Some(Driver::connect(transport, &self.options)?);
        }
        Ok(self.driver.as_mut().expect("connected above"))
    }
}

impl Probe for StLink {
    fn version(&self) -> String {
        let name = self.info.kind.name();
        format!("{name}, firmware J{}", self.version.firmware)
    }

    fn relies_on(&self) -> Option<(&'static str, String)> {
        let name = match self.info.kind {
            ProbeKind::StLinkV3 => tools::STLINK_V3,
            _ => tools::STLINK_V2,
        };
        Some((name, format!("J{}", self.version.firmware)))
    }

    fn target_voltage_mv(&mut self) -> Result<Option<u32>> {
        self.driver()?.voltage_mv().map(Some)
    }

    fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        self.driver()?.read_memory(address, data)
    }

    fn write_memory(&mut self, address: u32, data: &[u8]) -> Result<()> {
        self.driver()?.write_memory(address, data)
    }

    fn clear_at_end(&mut self, address: u32, bits: u32) -> Result<()> {
        self.driver()?.at_end = Some((address, bits));
        Ok(())
    }

    fn read_again(&mut self, address: u32, count: usize) -> Result<Vec<u32>> {
        Words::read_again(self.driver()?, address, count)
    }

    fn halted(&mut self) -> Result<Option<Halt>> {
        cortex_m::halted(self.driver()?)
    }

    fn halt(&mut self) -> Result<()> {
        cortex_m::halt(self.driver()?)
    }

    fn run(&mut self) -> Result<()> {
        cortex_m::run(self.driver()?)
    }

    fn step(&mut self) -> Result<()> {
        cortex_m::step(self.driver()?)
    }

    fn reset_and_halt(&mut self) -> Result<()> {
        let is_standby = dbgmcu::rest(self)? == Some(Rest::Standby);
        let driver = self.driver()?;
        if is_standby {
            driver.reset_by_pin()?;
        }
        cortex_m::reset_and_halt(driver)
    }

    fn read_register(&mut self, register: Register) -> Result<u32> {
        cortex_m::read_register(self.driver()?, register)
    }

    fn write_register(&mut self, register: Register, value: u32) -> Result<()> {
        cortex_m::write_register(self.driver()?, register, value)
    }

    fn breakpoint_limit(&mut self) -> Result<usize> {
        cortex_m::breakpoint_limit(self.driver()?)
    }

    fn set_breakpoint(&mut self, address: u32) -> Result<()> {
        let driver = self.driver()?;
        cortex_m::set_breakpoint(driver, address)?;
        driver.breakpoints.insert(address);
        Ok(())
    }

    fn clear_breakpoint(&mut self, address: u32) -> Result<()> {
        let driver = self.driver()?;
        driver.breakpoints.remove(&address);
        cortex_m::clear_breakpoint(driver, address)
    }

    fn watchpoint_limits(&mut self) -> Result<WatchpointLimits> {
        cortex_m::watchpoint_limits(self.driver()?)
    }

    fn set_watchpoint(&mut self, watchpoint: &Watchpoint) -> Result<()> {
        let driver = self.driver()?;
        cortex_m::set_watchpoint(driver, watchpoint)?;
        driver.watchpoints.push(*watchpoint);
        Ok(())
    }

    fn clear_watchpoint(&mut self, watchpoint: &Watchpoint) -> Result<()> {
        let driver = self.driver()?;
        driver.watchpoints.retain(|one| one != watchpoint);
        cortex_m::clear_watchpoint(driver, watchpoint)
    }

    fn watchpoint_hit(&mut self) -> Result<Option<u32>> {
        cortex_m::watchpoint_hit(self.driver()?)
    }

    fn can_set_options(&self) -> bool {
        !nordic::supports(&self.options.chip)
    }

    fn set_options(&mut self, changes: &[(String, u32)]) -> Result<()> {
        let work = programmer::option_arguments(changes)?;
        self.with_programmer(|tool, serial, options| programmer::run(tool, serial, options, &work))
    }

    fn start_trace(&mut self, source_hz: u32) -> Result<u32> {
        self.driver()?.start_trace(source_hz)
    }

    fn stop_trace(&mut self) -> Result<()> {
        self.driver()?.checked(&[cmd::STOP_TRACE])
    }

    fn read_trace(&mut self) -> Result<Vec<u8>> {
        self.driver()?.read_trace()
    }

    fn program(&mut self, elf: &Path) -> Result<()> {
        // ST's programmer knows only ST's chips.
        if nordic::supports(&self.options.chip) {
            return nordic::program(self, elf);
        }
        // ST's programmer would only say that it failed.
        if probe::target::is_read_protected(self) {
            return Err(Error::Locked);
        }
        let elf = elf.to_owned();
        self.with_programmer(|tool, serial, options| {
            programmer::program(tool, serial, options, &elf)
        })
    }

    fn erase(&mut self) -> Result<()> {
        if nordic::supports(&self.options.chip) {
            return Err(Error::Unsupported(
                "erasing a chip of Nordic needs a J-Link".into(),
            ));
        }
        let work = if probe::target::is_read_protected(self) {
            programmer::unlock
        } else {
            programmer::erase
        };
        self.with_programmer(work)
    }
}

impl StLink {
    /// Gives the probe to ST's programmer. The core is halted after a reset when
    /// this returns.
    fn with_programmer(
        &mut self,
        work: impl FnOnce(&Path, &str, &Options) -> Result<()>,
    ) -> Result<()> {
        let program = programmer::find()?;
        if self.driver()?.transport.has_others() {
            return Err(Error::Usb(
                "another program uses this ST-LINK too. Nothing was written. Disconnect it there, \
                 because ST's programmer must have the chip alone, and try again"
                    .into(),
            ));
        }
        let Version { hardware, firmware } = self.driver()?.version;
        // ST's program then uses the same server.
        let mut options = self.options.clone();
        options.share = self.driver()?.transport.is_shared();
        // Only one program at a time can use the probe, or its server.
        self.driver = None;
        let serial = &self.info.serial;
        let result = programmer::check_probe(&program, serial, hardware, firmware, options.share)
            .and_then(|()| work(&program, serial, &options));
        // Preserve the error even when the probe was unplugged.
        result?;
        cortex_m::reset_and_halt(self.driver()?)
    }
}

struct Driver<T: Transport> {
    transport: T,
    version: Version,
    connected: bool,
    /// Access port of the core.
    port: u8,
    /// With the speed that is in use.
    options: Options,
    /// What was set here, and not by another program that shares the probe.
    breakpoints: BTreeSet<u32>,
    watchpoints: Vec<Watchpoint>,
    /// A register and its bits, see [`Probe::clear_at_end`].
    at_end: Option<(u32, u32)>,
}

/// While a program reads a slow memory all the time, the chip lets no access
/// through at 1800 kHz, and all of them at this speed.
const PATIENT_KHZ: u32 = 950;

/// The core of these is behind access port 1.
const SECOND_PORT: [&str; 5] = ["STM32C5", "STM32H5", "STM32H7R", "STM32H7S", "STM32N6"];

impl<T: Transport> Driver<T> {
    fn connect(transport: T, options: &Options) -> Result<Self> {
        let mut driver = Self {
            transport,
            version: Version {
                hardware: 0,
                firmware: 0,
            },
            connected: false,
            port: 0,
            options: options.clone(),
            breakpoints: BTreeSet::new(),
            watchpoints: Vec::new(),
            at_end: None,
        };
        driver.version = driver.read_version()?;
        let Version { hardware, firmware } = driver.version;
        let minimum = if hardware < 3 {
            MIN_FIRMWARE_V2
        } else {
            MIN_FIRMWARE_V3
        };
        if firmware < minimum {
            return Err(Error::Unsupported(format!(
                "ST-LINK firmware J{firmware} is too old; update to J{minimum} or later with ST's tool"
            )));
        }
        if driver.transport.has_others() {
            driver.join()?;
            return Ok(driver);
        }
        driver.leave_other_modes()?;
        driver.set_speed(options)?;
        if options.under_reset {
            driver.checked(&[cmd::DRIVE_RESET, cmd::RESET_LOW])?;
        }
        let connected = driver.enter().and_then(|()| {
            if options.under_reset {
                return Ok(());
            }
            if let Some(bus) = probe::sleep::bus_clock(&options.chip) {
                bus.wake(&mut driver)?;
            }
            driver.has_core()
        });
        let connected = connected.map_err(|error| match driver.without_power() {
            Some(reason) => reason,
            None => may_sleep(error, options),
        });
        if options.under_reset {
            // The core stops as soon as the reset line is released.
            let halted = connected.and_then(|()| driver.catch_reset());
            driver.checked(&[cmd::DRIVE_RESET, cmd::RESET_HIGH])?;
            halted?;
            // A chip that forgets the order in its reset is halted later.
            cortex_m::wait_for_start(&mut driver, true).or_else(|_| cortex_m::halt(&mut driver))?;
        } else {
            connected?;
        }
        cortex_m::enable(&mut driver)?;
        Ok(driver)
    }

    /// Takes away only what was set here, and lets the program go on. The
    /// others keep their connection.
    fn leave(&mut self) -> Result<()> {
        for address in std::mem::take(&mut self.breakpoints) {
            cortex_m::clear_breakpoint(self, address)?;
        }
        for watchpoint in std::mem::take(&mut self.watchpoints) {
            cortex_m::clear_watchpoint(self, &watchpoint)?;
        }
        cortex_m::run(self)
    }

    /// Beside another program. The probe keeps a session for each of them, but
    /// they share the speed and the core, so both stay as they are.
    fn join(&mut self) -> Result<()> {
        self.enter()?;
        // The breakpoints that are set belong to the other program.
        cortex_m::join(self)
    }

    /// In Standby, the core is held in reset. Only the pin ends that.
    fn reset_by_pin(&mut self) -> Result<()> {
        self.checked(&[cmd::DRIVE_RESET, cmd::RESET_LOW])?;
        let caught = self.catch_reset();
        self.checked(&[cmd::DRIVE_RESET, cmd::RESET_HIGH])?;
        caught?;
        cortex_m::wait_for_start(self, true)?;
        cortex_m::catch_faults(self)
    }

    /// The core must be released before.
    fn clear_last_bits(&mut self) -> Result<()> {
        let Some((address, bits)) = self.at_end.take() else {
            return Ok(());
        };
        let old = self.read_word(address)?;
        self.write_word(address, old & !bits)
    }

    fn catch_reset(&mut self) -> Result<()> {
        self.write_word(0xE000_EDF0, 0xA05F_0001)?;
        self.write_word(0xE000_EDFC, 1)
    }

    fn command<const N: usize>(&mut self, bytes: &[u8]) -> Result<[u8; N]> {
        let mut reply = [0; N];
        self.transfer(bytes, &[], &mut reply)?;
        Ok(reply)
    }

    fn transfer(&mut self, bytes: &[u8], data: &[u8], reply: &mut [u8]) -> Result<()> {
        let mut command = [0; COMMAND_LEN];
        command[..bytes.len()].copy_from_slice(bytes);
        self.transport.transfer(&command, data, reply)
    }

    /// A debug command whose reply starts with a status.
    fn checked(&mut self, bytes: &[u8]) -> Result<()> {
        let command = [&[cmd::DEBUG], bytes].concat();
        let [status, _] = self.command(&command)?;
        if status == STATUS_OK {
            return Ok(());
        }
        if status == TOO_MANY {
            return Err(Error::Usb(
                "the ST-LINK has no room for another program. Those that were ended by force \
                 still count. Pull out its cable and connect it again"
                    .into(),
            ));
        }
        Err(Error::Target(format!(
            "the chip does not answer (status {status:#04x}). Check its power and its wires"
        )))
    }

    fn start_trace(&mut self, source_hz: u32) -> Result<u32> {
        let fastest = if self.version.hardware < 3 {
            FASTEST_TRACE_V2
        } else {
            FASTEST_TRACE_V3
        };
        let (divider, speed) = swo::divider(source_hz, fastest, |_| true)
            .ok_or_else(|| Error::Unsupported("the clock of the chip is too slow".into()))?;
        // It can still be on from an earlier program.
        self.checked(&[cmd::STOP_TRACE]).ok();
        let [low, high] = TRACE_BUFFER.to_le_bytes();
        let [a, b, c, d] = speed.to_le_bytes();
        self.checked(&[cmd::START_TRACE, low, high, a, b, c, d])?;
        Ok(divider)
    }

    fn read_trace(&mut self) -> Result<Vec<u8>> {
        let length: [u8; 2] = self.command(&[cmd::DEBUG, cmd::TRACE_LENGTH])?;
        let length = u16::from_le_bytes(length).min(TRACE_BUFFER);
        let mut data = vec![0; length.into()];
        if length > 0 {
            self.transport.receive_trace(&mut data)?;
        }
        Ok(data)
    }

    fn read_version(&mut self) -> Result<Version> {
        let reply: [u8; 6] = self.command(&[cmd::GET_VERSION])?;
        let packed = u16::from_be_bytes([reply[0], reply[1]]);
        if packed >> 12 >= 3 {
            // Newer probes report full version numbers through another command.
            let reply: [u8; 12] = self.command(&[cmd::GET_VERSION_V3])?;
            return Ok(Version {
                hardware: reply[0],
                firmware: reply[2],
            });
        }
        Ok(Version {
            hardware: (packed >> 12) as u8,
            firmware: ((packed >> 6) & 0x3F) as u8,
        })
    }

    /// The probe can be left in another mode by a previous program.
    fn leave_other_modes(&mut self) -> Result<()> {
        let [mode, _] = self.command(&[cmd::GET_MODE])?;
        let exit = match mode {
            MODE_DFU => [cmd::DFU, cmd::DFU_EXIT],
            MODE_DEBUG => [cmd::DEBUG, cmd::EXIT],
            MODE_SWIM => [cmd::SWIM, cmd::SWIM_EXIT],
            _ => return Ok(()),
        };
        self.command::<0>(&exit).map(|_| ())
    }

    fn set_speed(&mut self, options: &Options) -> Result<()> {
        let jtag = options.interface == Interface::Jtag;
        if self.version.hardware < 3 {
            let (command, dividers) = if jtag {
                (cmd::SET_JTAG_DIVIDER, &JTAG_DIVIDERS[..])
            } else {
                (cmd::SET_SWD_DIVIDER, &SWD_DIVIDERS[..])
            };
            let divider = nearest(dividers.iter().copied(), options.speed_khz);
            let [low, high] = divider.unwrap_or(1).to_le_bytes();
            return self.checked(&[command, low, high]);
        }
        let reply: [u8; 52] = self.command(&[cmd::DEBUG, cmd::GET_SPEEDS_V3, jtag.into()])?;
        let count = usize::from(reply[8]).min(10);
        let speeds = reply[12..].as_chunks().0.iter().take(count).map(|bytes| {
            let speed = u32::from_le_bytes(*bytes);
            (speed, speed)
        });
        let Some(speed) = nearest(speeds, options.speed_khz) else {
            return Err(Error::Usb("the probe reports no speeds".into()));
        };
        let s = speed.to_le_bytes();
        let command = [
            cmd::DEBUG,
            cmd::SET_SPEED_V3,
            jtag.into(),
            0,
            s[0],
            s[1],
            s[2],
            s[3],
        ];
        let reply: [u8; 8] = self.command(&command)?;
        if reply[0] != STATUS_OK {
            return Err(Error::Usb(format!("the probe refuses {speed} kHz")));
        }
        Ok(())
    }

    fn enter(&mut self) -> Result<()> {
        let mode = match self.options.interface {
            Interface::Swd => cmd::ENTER_SWD,
            Interface::Jtag => cmd::ENTER_JTAG,
        };
        self.checked(&[cmd::ENTER, mode])?;
        self.connected = true;
        let Version { hardware, firmware } = self.version;
        if hardware >= 3 || firmware >= ACCESS_PORT_FIRMWARE_V2 {
            self.checked(&[cmd::OPEN_ACCESS_PORT, 0])?;
        }
        // Before this firmware, the probe reaches only the first port.
        if hardware < 3 && firmware < PORT_CHOICE_FIRMWARE_V2 {
            return Ok(());
        }
        let chip = self.options.chip.to_uppercase();
        let first = u8::from(SECOND_PORT.iter().any(|name| chip.starts_with(name)));
        let Err(error) = self.use_port(first) else {
            return Ok(());
        };
        // The project may name another chip than the one on the board.
        self.use_port(1 - first).map_err(|_| error)
    }

    /// An STM32F4 that sleeps for long answers with zeros, if a debugger was
    /// there before.
    fn has_core(&mut self) -> Result<()> {
        if self.read_word(CPUID)? != 0 {
            return Ok(());
        }
        Err(Error::Target("the core of the chip does not answer".into()))
    }

    /// Fails if there is no core.
    fn use_port(&mut self, port: u8) -> Result<()> {
        self.port = port;
        if port != 0 {
            self.checked(&[cmd::OPEN_ACCESS_PORT, port])?;
        }
        self.read_word(CPUID).map(|_| ())
    }

    /// Why no chip answers, if the board has no power or a wire is missing. An
    /// ST-LINK with loose wires sends nothing before it sees this voltage.
    fn without_power(&mut self) -> Option<Error> {
        let voltage = self.voltage_mv().ok().filter(|mv| *mv < LOWEST_VOLTAGE)?;
        let volts = f64::from(voltage) / 1000.;
        Some(Error::Target(format!(
            "the ST-LINK sees only {volts:.1} V from the board. Power the board, and connect pin 1 \
             (VDD) of the ST-LINK to its 3.3 V, and GND"
        )))
    }

    fn voltage_mv(&mut self) -> Result<u32> {
        let r: [u8; 8] = self.command(&[cmd::GET_VOLTAGE])?;
        let reference = u32::from_le_bytes([r[0], r[1], r[2], r[3]]);
        let measured = u32::from_le_bytes([r[4], r[5], r[6], r[7]]);
        if reference == 0 {
            return Err(Error::Usb("invalid voltage reading".into()));
        }
        // The probe measures half the target voltage against a 1.2 V reference.
        Ok((u64::from(measured) * 2400 / u64::from(reference)) as u32)
    }

    fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        let mut position = 0;
        for part in parts(address, data.len()) {
            let part_data = &mut data[position..position + part.length];
            let code = if part.words {
                cmd::READ_MEM32
            } else {
                cmd::READ_MEM8
            };
            self.access(code, &part, |driver, command| {
                // A single byte comes with a second, meaningless one.
                let mut reply = vec![0; part.length.max(2)];
                driver.transfer(command, &[], &mut reply)?;
                part_data.copy_from_slice(&reply[..part.length]);
                Ok(())
            })?;
            position += part.length;
        }
        Ok(())
    }

    fn write_memory(&mut self, address: u32, data: &[u8]) -> Result<()> {
        let mut position = 0;
        for part in parts(address, data.len()) {
            let part_data = &data[position..position + part.length];
            let code = if part.words {
                cmd::WRITE_MEM32
            } else {
                cmd::WRITE_MEM8
            };
            self.access(code, &part, |driver, command| {
                driver.transfer(command, part_data, &mut [])
            })?;
            position += part.length;
        }
        Ok(())
    }

    /// Runs a memory command, and again if the target was busy.
    fn access(
        &mut self,
        code: u8,
        part: &Part,
        mut transfer: impl FnMut(&mut Self, &[u8]) -> Result<()>,
    ) -> Result<()> {
        let a = part.address.to_le_bytes();
        let length = (part.length as u16).to_le_bytes();
        let command = [
            cmd::DEBUG,
            code,
            a[0],
            a[1],
            a[2],
            a[3],
            length[0],
            length[1],
            self.port,
        ];
        let mut pause = Duration::from_millis(1);
        loop {
            transfer(self, &command)?;
            // The transfer always succeeds. Errors are reported separately.
            let status: [u8; 12] = self.command(&[cmd::DEBUG, cmd::LAST_STATUS])?;
            if status[0] == STATUS_OK {
                return Ok(());
            }
            let is_busy = STATUS_WAIT.contains(&status[0]);
            if is_busy && pause > LONGEST_PAUSE && self.options.speed_khz > PATIENT_KHZ {
                let options = Options {
                    speed_khz: PATIENT_KHZ,
                    ..self.options.clone()
                };
                self.set_speed(&options)?;
                self.options = options;
                pause = Duration::from_millis(1);
                continue;
            }
            if !is_busy || pause > LONGEST_PAUSE {
                return Err(Error::Target(format!(
                    "cannot access {:#010x} (status {:#04x})",
                    part.address, status[0]
                )));
            }
            thread::sleep(pause);
            pause *= 2;
        }
    }
}

impl<T: Transport> Words for Driver<T> {
    fn read_word(&mut self, address: u32) -> Result<u32> {
        let mut data = [0; 4];
        self.read_memory(address, &mut data)?;
        Ok(u32::from_le_bytes(data))
    }

    fn write_word(&mut self, address: u32, value: u32) -> Result<()> {
        self.write_memory(address, &value.to_le_bytes())
    }

    fn read_again(&mut self, address: u32, count: usize) -> Result<Vec<u32>> {
        let part = Part {
            address,
            length: count * 4,
            words: true,
        };
        let mut reply = vec![0; part.length];
        let result = self.access(cmd::READ_AGAIN, &part, |driver, command| {
            driver.transfer(command, &[], &mut reply)
        });
        if result.is_err() {
            // Firmware before J32 does not know it.
            return self.read_word(address).map(|word| vec![word]);
        }
        let (words, _) = reply.as_chunks();
        Ok(words.iter().map(|word| u32::from_le_bytes(*word)).collect())
    }

    fn write_again(&mut self, address: u32, value: u32, count: usize) -> Result<()> {
        let part = Part {
            address,
            length: count * 4,
            words: true,
        };
        let data = value.to_le_bytes().repeat(count);
        let result = self.access(cmd::WRITE_AGAIN, &part, |driver, command| {
            driver.transfer(command, &data, &mut [])
        });
        result.or_else(|_| self.write_word(address, value))
    }
}

impl<T: Transport> Drop for Driver<T> {
    fn drop(&mut self) {
        if self.connected {
            // Nothing useful can be done if the probe was unplugged.
            let _ = match self.transport.has_others() {
                true => self.leave(),
                false => cortex_m::release(self).and_then(|()| self.clear_last_bits()),
            };
            // The probe has few sessions, and one that is not ended stays.
            let _ = self.command::<0>(&[cmd::DEBUG, cmd::EXIT]);
        }
    }
}

/// The fastest speed that is not above the wanted one, or else the slowest.
fn nearest<V: Copy>(speeds: impl Iterator<Item = (u32, V)> + Clone, wanted: u32) -> Option<V> {
    let allowed = speeds.clone().filter(|(speed, _)| *speed <= wanted);
    allowed
        .max_by_key(|(speed, _)| *speed)
        .or_else(|| speeds.min_by_key(|(speed, _)| *speed))
        .map(|(_, value)| value)
}

#[derive(Debug, PartialEq)]
struct Part {
    address: u32,
    length: usize,
    words: bool,
}

/// Splits a range so that whole words are used wherever possible.
fn parts(address: u32, length: usize) -> Vec<Part> {
    let mut parts = Vec::new();
    let (mut address, mut left) = (address, length);
    while left > 0 {
        let offset = address as usize % 4;
        let words = offset == 0 && left >= 4;
        let length = if words {
            (left & !3).min(BLOCK - address as usize % BLOCK)
        } else if offset != 0 {
            left.min(4 - offset)
        } else {
            left.min(BYTES)
        };
        parts.push(Part {
            address,
            length,
            words,
        });
        address = address.wrapping_add(length as u32);
        left -= length;
    }
    parts
}

/// A chip that sleeps deeply answers as little as one without a wire.
fn may_sleep(error: Error, options: &Options) -> Error {
    match error {
        Error::Target(text) if !options.under_reset => Error::Target(format!(
            "{text}. If its program sleeps deeply or switches the debug pins off, turn on Connect \
             under reset in the project settings"
        )),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::{HashMap, VecDeque},
        sync::{Arc, Mutex},
    };

    use super::*;

    type Log = Arc<Mutex<Vec<[u8; COMMAND_LEN]>>>;

    /// A probe with scripted replies for setup and a memory for the target.
    struct Fake {
        version: Vec<u8>,
        mode: u8,
        enter: u8,
        /// Half the voltage of the board, where 1500 are 1.2 V.
        measured: u32,
        memory: HashMap<u32, u8>,
        /// Status of the next memory accesses. Empty means success.
        statuses: VecDeque<u8>,
        /// Access port of the core.
        port: u8,
        /// Another program uses the probe too.
        others: bool,
        log: Log,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                version: vec![0x29, 0x47, 0x83, 0x04, 0x48, 0x37],
                mode: 1,
                enter: STATUS_OK,
                measured: 2062,
                memory: (CPUID..).zip(0x410F_C241_u32.to_le_bytes()).collect(),
                statuses: VecDeque::new(),
                port: 0,
                others: false,
                log: Log::default(),
            }
        }

        fn connect(self) -> (Result<Driver<Fake>>, Log) {
            let log = self.log.clone();
            (Driver::connect(self, &Options::default()), log)
        }
    }

    impl Transport for Fake {
        fn transfer(
            &mut self,
            command: &[u8; COMMAND_LEN],
            data: &[u8],
            reply: &mut [u8],
        ) -> Result<()> {
            self.log.lock().unwrap().push(*command);
            let address = u32::from_le_bytes(command[2..6].try_into().unwrap());
            let length = usize::from(u16::from_le_bytes([command[6], command[7]]));
            let memory = [
                cmd::READ_MEM32,
                cmd::READ_MEM8,
                cmd::WRITE_MEM32,
                cmd::WRITE_MEM8,
                cmd::READ_AGAIN,
                cmd::WRITE_AGAIN,
            ];
            if command[0] == cmd::DEBUG && memory.contains(&command[1]) && command[8] != self.port {
                self.statuses.push_front(0x18);
            }
            let mut answer = match command[..2] {
                [cmd::GET_VERSION, _] => self.version.clone(),
                [cmd::GET_VERSION_V3, _] => vec![3, 0, 15, 7, 0, 0, 0, 0, 0x83, 0x04, 0x4F, 0x37],
                [cmd::GET_MODE, _] => vec![self.mode, 0],
                [cmd::GET_VOLTAGE, _] => [1500, self.measured].map(u32::to_le_bytes).concat(),
                [cmd::DEBUG, cmd::ENTER] => vec![self.enter, 0],
                [cmd::DEBUG, cmd::GET_SPEEDS_V3] => {
                    let speeds = [24000u32, 8000, 3300, 1000].map(u32::to_le_bytes).concat();
                    [&[STATUS_OK, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0][..], &speeds].concat()
                }
                [cmd::DEBUG, cmd::LAST_STATUS] => {
                    vec![self.statuses.pop_front().unwrap_or(STATUS_OK)]
                }
                [cmd::DEBUG, cmd::READ_MEM32 | cmd::READ_MEM8] => (address..)
                    .take(length)
                    .map(|a| self.memory.get(&a).copied().unwrap_or(0))
                    .collect(),
                [cmd::DEBUG, cmd::WRITE_MEM32 | cmd::WRITE_MEM8] => {
                    assert_eq!(data.len(), length);
                    self.memory.extend((address..).zip(data.iter().copied()));
                    Vec::new()
                }
                [cmd::DEBUG, cmd::READ_AGAIN] => (address..address + 4)
                    .map(|a| self.memory.get(&a).copied().unwrap_or(0))
                    .cycle()
                    .take(length)
                    .collect(),
                [cmd::DEBUG, cmd::WRITE_AGAIN] => {
                    assert_eq!(data.len(), length);
                    let last = data[length - 4..].iter().copied();
                    self.memory.extend((address..).zip(last));
                    Vec::new()
                }
                [cmd::DEBUG, cmd::TRACE_LENGTH] => vec![3, 0],
                _ => vec![STATUS_OK],
            };
            answer.resize(reply.len(), 0);
            reply.copy_from_slice(&answer);
            Ok(())
        }

        fn receive_trace(&mut self, data: &mut [u8]) -> Result<()> {
            data.fill(b'x');
            Ok(())
        }

        fn has_others(&mut self) -> bool {
            self.others
        }
    }

    fn sent(log: &Log, command: &[u8]) -> bool {
        log.lock().unwrap().iter().any(|c| c.starts_with(command))
    }

    #[test]
    fn connects_without_reset_and_disconnects() {
        let (driver, log) = Fake::new().connect();
        let driver = driver.unwrap();
        let v = driver.version;
        assert_eq!((v.hardware, v.firmware), (2, 37));
        drop(driver);
        assert!(sent(&log, &[0xF2, 0x30, 0xA3]));
        assert!(!sent(&log, &[0xF2, cmd::DRIVE_RESET]));
        let log = log.lock().unwrap();
        assert_eq!(log.last().unwrap()[..2], [0xF2, 0x21]);
    }

    #[test]
    fn a_chip_that_answers_with_zeros_sleeps() {
        let mut fake = Fake::new();
        fake.memory.clear();
        let error = fake.connect().0.err().unwrap().to_string();
        assert!(error.contains("under reset"), "{error}");
    }

    /// In Standby, the core tells that it is in reset as long as the chip does
    /// not wake up.
    #[test]
    fn only_the_reset_pin_ends_standby() {
        let (driver, log) = Fake::new().connect();
        driver.unwrap().reset_by_pin().unwrap();
        assert!(sent(&log, &[0xF2, cmd::DRIVE_RESET, cmd::RESET_LOW]));
        assert!(sent(&log, &[0xF2, cmd::DRIVE_RESET, cmd::RESET_HIGH]));
    }

    /// Without these bits a chip in Stop does not answer, and would keep its
    /// breakpoints.
    #[test]
    fn what_keeps_the_connection_goes_last() {
        const CONTROL: u32 = 0xE004_2004;
        let mut fake = Fake::new();
        fake.memory.extend((CONTROL..).zip(0x27_u32.to_le_bytes()));
        let (driver, log) = fake.connect();
        let mut driver = driver.unwrap();
        driver.at_end = Some((CONTROL, 0b110));
        log.lock().unwrap().clear();
        drop(driver);
        let log = log.lock().unwrap();
        let writes = |command: &[u8; COMMAND_LEN]| command[..2] == [0xF2, cmd::WRITE_MEM32];
        let last = log.iter().rfind(|command| writes(command)).unwrap();
        assert_eq!(last[2..6], CONTROL.to_le_bytes());
    }

    #[test]
    fn leaves_the_session_of_another_program_alone() {
        const THEIRS: u32 = 0xE000_2008;
        const OURS: u32 = 0xE000_200C;
        let mut fake = Fake::new();
        fake.others = true;
        fake.mode = MODE_DEBUG;
        // Two places for breakpoints, of which the other program uses the first.
        let mut set = |address: u32, value: u32| {
            fake.memory.extend((address..).zip(value.to_le_bytes()));
        };
        set(0xE000_2000, 0x20);
        set(THEIRS, 0x4800_0101);
        let (driver, log) = fake.connect();
        let mut driver = driver.unwrap();
        // A real unit keeps its number of places.
        driver.write_word(0xE000_2000, 0x23).unwrap();
        cortex_m::set_breakpoint(&mut driver, 0x0800_0200).unwrap();
        driver.breakpoints.insert(0x0800_0200);
        assert_ne!(driver.read_word(OURS).unwrap(), 0);
        driver.leave().unwrap();
        assert_eq!(driver.read_word(OURS).unwrap(), 0);
        assert_eq!(driver.read_word(THEIRS).unwrap(), 0x4800_0101);
        assert!(!sent(&log, &[cmd::DEBUG, cmd::SET_SWD_DIVIDER]));
        // Its own session, from the start to the end.
        assert!(sent(&log, &[cmd::DEBUG, cmd::ENTER]));
        assert!(!sent(&log, &[cmd::DEBUG, cmd::EXIT]));
        drop(driver);
        assert!(sent(&log, &[cmd::DEBUG, cmd::EXIT]));
    }

    #[test]
    fn a_chip_that_may_sleep_gets_the_advice_once() {
        let told = |under_reset| {
            let options = Options {
                under_reset,
                ..Options::default()
            };
            may_sleep(Error::Target("no answer".into()), &options).to_string()
        };
        assert!(told(false).contains("Connect under reset"));
        assert!(!told(true).contains("Connect under reset"));
    }

    #[test]
    fn connects_under_reset_only_when_asked() {
        let fake = Fake::new();
        let log = fake.log.clone();
        let options = Options {
            under_reset: true,
            ..Options::default()
        };
        Driver::connect(fake, &options).unwrap();
        let log = log.lock().unwrap();
        let find = |command: &[u8]| log.iter().position(|c| c.starts_with(command)).unwrap();
        let low = find(&[0xF2, cmd::DRIVE_RESET, 0]);
        let enter = find(&[0xF2, cmd::ENTER]);
        let high = find(&[0xF2, cmd::DRIVE_RESET, 1]);
        assert!(low < enter && enter < high);
    }

    #[test]
    fn reads_the_extended_version_of_v3_probes() {
        let mut fake = Fake::new();
        fake.version = vec![0x30, 0, 0x83, 0x04, 0x4F, 0x37];
        let (driver, log) = fake.connect();
        let version = driver.unwrap().version;
        assert_eq!((version.hardware, version.firmware), (3, 15));
        // The nearest speed below 4000 kHz.
        let [low, high, ..] = 3300u32.to_le_bytes();
        assert!(sent(&log, &[0xF2, cmd::SET_SPEED_V3, 0, 0, low, high]));
        assert!(sent(&log, &[0xF2, cmd::OPEN_ACCESS_PORT, 0]));
    }

    #[test]
    fn finds_the_core_behind_the_other_port() {
        // The chip of the project is unknown, right or wrong.
        for (port, chip) in [(0, ""), (1, ""), (1, "STM32C5A3ZG"), (0, "stm32h563zi")] {
            let mut fake = Fake::new();
            fake.port = port;
            let options = Options {
                chip: chip.into(),
                ..Options::default()
            };
            let mut driver = Driver::connect(fake, &options).unwrap();
            assert_eq!(driver.port, port, "{chip}");
            driver.write_word(0x2000_0000, 7).unwrap();
            assert_eq!(driver.read_word(0x2000_0000).unwrap(), 7);
        }
        let mut fake = Fake::new();
        fake.port = 9;
        let (driver, _) = fake.connect();
        let error = driver.err().unwrap().to_string();
        assert!(error.contains("0xe000ed00"), "{error}");
    }

    #[test]
    fn leaves_dfu_mode_first() {
        let mut fake = Fake::new();
        fake.mode = MODE_DFU;
        let (driver, log) = fake.connect();
        driver.unwrap();
        assert!(sent(&log, &[0xF3, 0x07]));
    }

    #[test]
    fn reads_memory_little_endian() {
        let mut fake = Fake::new();
        let id = 0x410F_C241u32.to_le_bytes();
        fake.memory.extend((0xE000_ED00..).zip(id));
        let (driver, log) = fake.connect();
        assert_eq!(driver.unwrap().read_word(0xE000_ED00), Ok(0x410F_C241));
        assert!(sent(&log, &[0xF2, 0x07, 0x00, 0xED, 0x00, 0xE0, 4, 0]));
    }

    #[test]
    fn writes_back_what_it_reads() {
        let (driver, _) = Fake::new().connect();
        let mut driver = driver.unwrap();
        let data: Vec<u8> = (0..=255).cycle().take(3000).collect();
        driver.write_memory(0x2000_0003, &data).unwrap();
        let mut back = vec![0; data.len()];
        driver.read_memory(0x2000_0003, &mut back).unwrap();
        assert_eq!(back, data);
    }

    #[test]
    fn repeats_an_access_inside_the_probe() {
        let (driver, log) = Fake::new().connect();
        let mut driver = driver.unwrap();
        log.lock().unwrap().clear();
        driver.write_again(0xE004_2004, 0x21, 512).unwrap();
        assert_eq!(driver.read_again(0xE004_2004, 512).unwrap(), [0x21; 512]);
        assert_eq!(driver.read_word(0xE004_2008).unwrap(), 0);
        // Each with a question for the status.
        assert_eq!(log.lock().unwrap().len(), 6);
    }

    #[test]
    fn splits_ranges_at_words_and_blocks() {
        let part = |address, length, words| Part {
            address,
            length,
            words,
        };
        assert_eq!(
            parts(0x2000_03FE, 9),
            [
                part(0x2000_03FE, 2, false),
                part(0x2000_0400, 4, true),
                part(0x2000_0404, 3, false)
            ]
        );
        assert_eq!(
            parts(0x2000_0300, 0x200),
            [
                part(0x2000_0300, 0x100, true),
                part(0x2000_0400, 0x100, true)
            ]
        );
    }

    #[test]
    fn reports_a_failed_read_and_retries_a_busy_target() {
        let (driver, _) = Fake::new().connect();
        let mut driver = driver.unwrap();
        driver.transport.statuses = VecDeque::from([0x16]);
        assert!(matches!(
            driver.read_word(0x1000_0000),
            Err(Error::Target(_))
        ));
        driver.transport.statuses = VecDeque::from([0x10, 0x14]);
        assert_eq!(driver.read_word(0x2000_0000), Ok(0));
    }

    #[test]
    fn slows_down_for_a_chip_that_stays_busy() {
        let (driver, log) = Fake::new().connect();
        let mut driver = driver.unwrap();
        let slower = [cmd::DEBUG, cmd::SET_SWD_DIVIDER, 3];
        let count = || {
            let log = log.lock().unwrap();
            log.iter().filter(|one| one[..3] == slower).count()
        };
        driver.transport.statuses = VecDeque::from([0x10; 9]);
        assert_eq!(driver.read_word(0x2000_0000), Ok(0));
        assert_eq!(count(), 1);
        // It stays slow, and gives up in the end.
        driver.transport.statuses = VecDeque::from([0x10; 40]);
        assert!(driver.read_word(0x2000_0000).is_err());
        assert_eq!(count(), 1);
    }

    #[test]
    fn reports_a_missing_target() {
        for (measured, reason) in [(2062, "Check its power"), (345, "sees only 0.6 V")] {
            let mut fake = Fake::new();
            (fake.enter, fake.measured) = (0x09, measured);
            let Err(Error::Target(why)) = fake.connect().0 else {
                panic!("there is no chip");
            };
            assert!(why.contains(reason), "{why}");
        }
    }

    #[test]
    fn tells_how_to_free_a_full_probe() {
        let mut fake = Fake::new();
        fake.enter = TOO_MANY;
        let error = fake.connect().0.err().unwrap().to_string();
        assert!(error.contains("Pull out its cable"), "{error}");
    }

    #[test]
    fn chooses_the_nearest_speed_below() {
        let choose = |khz| nearest(SWD_DIVIDERS.iter().copied(), khz);
        assert_eq!(choose(4000), Some(0));
        assert_eq!(choose(10_000), Some(0));
        assert_eq!(choose(1000), Some(3));
        assert_eq!(choose(1), Some(798));
    }

    #[test]
    fn receives_the_swo_pin() {
        let (driver, log) = Fake::new().connect();
        let mut driver = driver.unwrap();
        assert_eq!(driver.start_trace(168_000_000), Ok(84));
        // 4096 bytes, and 2 MHz.
        let command = [0xF2, cmd::START_TRACE, 0, 0x10, 0x80, 0x84, 0x1E, 0];
        assert!(sent(&log, &command));
        assert_eq!(driver.read_trace(), Ok(b"xxx".to_vec()));
    }

    #[test]
    fn converts_voltage() {
        let (driver, _) = Fake::new().connect();
        assert_eq!(driver.unwrap().voltage_mv(), Ok(3299));
    }
}
