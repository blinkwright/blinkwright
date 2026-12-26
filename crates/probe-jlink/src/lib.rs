//! SEGGER runs only in the helper. The engine holds the reservation and
//! serializes operations through the same Probe interface as other drivers.
mod driver;
mod library;
mod raw;
mod transport;

pub use library::Chip;
use probe::{
    Error, Halt, Options, Probe, ProbeInfo, Register, Result, Watchpoint, WatchpointLimits,
};
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::{Path, PathBuf},
};
use transport::Helper;

pub const ARGUMENT: &str = "--blinkwright-jlink-helper";
const MAX_MEMORY: usize = 1 << 20;

#[derive(Serialize, Deserialize)]
enum Call {
    Info,
    Chips,
    Open(ProbeInfo, Options),
    Read(u32, usize),
    Write(u32, Vec<u8>),
    Voltage,
    Halted,
    StoppedInterrupts,
    Halt,
    Run,
    Step,
    Reset,
    ReadRegister(u16),
    WriteRegister(u16, u32),
    BreakpointLimit,
    SetBreakpoint(u32),
    ClearBreakpoint(u32),
    WatchpointLimits,
    SetWatchpoint(Watchpoint),
    ClearWatchpoint(Watchpoint),
    WatchpointHit,
    StartTrace(u32),
    StopTrace,
    ReadTrace,
    SetOptionWord(u32, u32, u32),
    Program(PathBuf),
    Erase,
}

fn encode<T: Serialize>(answer: Result<T>) -> io::Result<Vec<u8>> {
    serde_json::to_vec(&answer).map_err(io::Error::other)
}

fn dispatch(driver: &mut dyn Probe, call: Call) -> io::Result<Vec<u8>> {
    match call {
        Call::Read(address, len) if len <= MAX_MEMORY => {
            let mut data = vec![0; len];
            encode(driver.read_memory(address, &mut data).map(|()| data))
        }
        Call::Write(address, data) if data.len() <= MAX_MEMORY => {
            encode(driver.write_memory(address, &data))
        }
        Call::Voltage => encode(driver.target_voltage_mv()),
        Call::Halted => encode(driver.halted()),
        Call::StoppedInterrupts => encode(driver.stopped_interrupts()),
        Call::Halt => encode(driver.halt()),
        Call::Run => encode(driver.run()),
        Call::Step => encode(driver.step()),
        Call::Reset => encode(driver.reset_and_halt()),
        Call::ReadRegister(register) => encode(driver.read_register(Register(register))),
        Call::WriteRegister(register, value) => {
            encode(driver.write_register(Register(register), value))
        }
        Call::BreakpointLimit => encode(driver.breakpoint_limit()),
        Call::SetBreakpoint(address) => encode(driver.set_breakpoint(address)),
        Call::ClearBreakpoint(address) => encode(driver.clear_breakpoint(address)),
        Call::WatchpointLimits => encode(driver.watchpoint_limits()),
        Call::SetWatchpoint(point) => encode(driver.set_watchpoint(&point)),
        Call::ClearWatchpoint(point) => encode(driver.clear_watchpoint(&point)),
        Call::WatchpointHit => encode(driver.watchpoint_hit()),
        Call::StartTrace(source_hz) => encode(driver.start_trace(source_hz)),
        Call::StopTrace => encode(driver.stop_trace()),
        Call::ReadTrace => encode(driver.read_trace()),
        Call::SetOptionWord(address, from, to) => encode(driver.set_option_word(address, from, to)),
        Call::Program(elf) => encode(driver.program(&elf)),
        Call::Erase => encode(driver.erase()),
        _ => Err(io::Error::other("invalid J-Link operation")),
    }
}

/// A helper can serve one physical probe or a single library query.
pub fn serve() -> io::Result<()> {
    let (mut input, mut output) = (io::stdin().lock(), io::stdout().lock());
    let mut next = || -> io::Result<Call> {
        serde_json::from_slice(&transport::read(&mut input)?).map_err(io::Error::other)
    };
    let mut driver = match next()? {
        Call::Chips => return transport::write(&mut output, &encode(driver::chips())?),
        Call::Info => return transport::write(&mut output, &encode(driver::library_info())?),
        Call::Open(info, options) => {
            let opened = driver::JLink::open(&info, &options);
            let version = opened.as_ref().map(Probe::version).map_err(Clone::clone);
            transport::write(&mut output, &encode(version)?)?;
            let Ok(driver) = opened else { return Ok(()) };
            driver
        }
        _ => return Err(io::Error::other("open a J-Link first")),
    };
    loop {
        match next() {
            Ok(call) => transport::write(&mut output, &dispatch(&mut driver, call)?)?,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e),
        }
    }
}

pub fn chips() -> Result<(String, Vec<Chip>)> {
    Helper::start()?.call(Call::Chips)
}

/// Interpret core-qualified names returned by the library. STM32 names can be
/// joined to an independently known part; Nordic core IDs stand on their own.
pub fn core_device(device: &str) -> Option<(Option<&str>, &'static str)> {
    match device {
        "nRF5340_xxAA_APP" => return Some((None, "Application (Cortex-M33)")),
        "nRF5340_xxAA_NET" => return Some((None, "Network (Cortex-M33)")),
        _ => {}
    }
    let (parent, suffix) = device.rsplit_once('_')?;
    if !parent.starts_with("STM32") || parent.len() != 11 {
        return None;
    }
    let core = match suffix {
        "M0" => "Cortex-M0",
        "M0P" | "M0+" => "Cortex-M0+",
        "M4" => "Cortex-M4",
        "M7" => "Cortex-M7",
        "M33" => "Cortex-M33",
        _ => return None,
    };
    Some((Some(parent), core))
}

pub fn library_info() -> Result<(PathBuf, String)> {
    Helper::start()?.call(Call::Info)
}

pub struct JLink {
    version: String,
    helper: Helper,
}

impl JLink {
    /// Calls `waiting` once if it takes long, because SEGGER's library may be
    /// asking the user something in a window of its own.
    pub fn open(info: &ProbeInfo, options: &Options, waiting: &mut dyn FnMut()) -> Result<Self> {
        let mut helper = Helper::start()?;
        let version = helper.open(Call::Open(info.clone(), options.clone()), waiting)?;
        Ok(Self { version, helper })
    }

    /// Like `open`, but waits for nobody who may have to answer a question of
    /// SEGGER's library first.
    pub fn look(info: &ProbeInfo, options: &Options) -> Result<Self> {
        let mut helper = Helper::start()?;
        let version = helper.look(Call::Open(info.clone(), options.clone()))?;
        Ok(Self { version, helper })
    }
}

impl Probe for JLink {
    fn version(&self) -> String {
        self.version.clone()
    }
    fn is_connected(&self) -> bool {
        self.helper.active()
    }
    fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        check_length(data.len())?;
        let bytes: Vec<u8> = self.helper.call(Call::Read(address, data.len()))?;
        if bytes.len() != data.len() {
            return Err(Error::Usb(
                "Incomplete J-Link read. Reconnect the probe".into(),
            ));
        }
        data.copy_from_slice(&bytes);
        Ok(())
    }
    fn write_memory(&mut self, address: u32, data: &[u8]) -> Result<()> {
        check_length(data.len())?;
        self.helper.call(Call::Write(address, data.to_owned()))
    }
    fn target_voltage_mv(&mut self) -> Result<Option<u32>> {
        self.helper.call(Call::Voltage)
    }
    fn halted(&mut self) -> Result<Option<Halt>> {
        self.helper.call(Call::Halted)
    }
    fn stopped_interrupts(&mut self) -> Result<bool> {
        self.helper.call(Call::StoppedInterrupts)
    }
    fn halt(&mut self) -> Result<()> {
        self.helper.call(Call::Halt)
    }
    fn run(&mut self) -> Result<()> {
        self.helper.call(Call::Run)
    }
    fn step(&mut self) -> Result<()> {
        self.helper.call(Call::Step)
    }
    fn reset_and_halt(&mut self) -> Result<()> {
        self.helper.call(Call::Reset)
    }
    fn read_register(&mut self, register: Register) -> Result<u32> {
        self.helper.call(Call::ReadRegister(register.0))
    }
    fn write_register(&mut self, register: Register, value: u32) -> Result<()> {
        self.helper.call(Call::WriteRegister(register.0, value))
    }
    fn breakpoint_limit(&mut self) -> Result<usize> {
        self.helper.call(Call::BreakpointLimit)
    }
    fn set_breakpoint(&mut self, address: u32) -> Result<()> {
        self.helper.call(Call::SetBreakpoint(address))
    }
    fn clear_breakpoint(&mut self, address: u32) -> Result<()> {
        self.helper.call(Call::ClearBreakpoint(address))
    }
    fn watchpoint_limits(&mut self) -> Result<WatchpointLimits> {
        self.helper.call(Call::WatchpointLimits)
    }
    fn set_watchpoint(&mut self, point: &Watchpoint) -> Result<()> {
        self.helper.call(Call::SetWatchpoint(*point))
    }
    fn clear_watchpoint(&mut self, point: &Watchpoint) -> Result<()> {
        self.helper.call(Call::ClearWatchpoint(*point))
    }
    fn watchpoint_hit(&mut self) -> Result<Option<u32>> {
        self.helper.call(Call::WatchpointHit)
    }
    fn start_trace(&mut self, source_hz: u32) -> Result<u32> {
        self.helper.call(Call::StartTrace(source_hz))
    }
    fn stop_trace(&mut self) -> Result<()> {
        self.helper.call(Call::StopTrace)
    }
    fn read_trace(&mut self) -> Result<Vec<u8>> {
        self.helper.call(Call::ReadTrace)
    }
    fn can_set_options(&self) -> bool {
        true
    }
    fn set_option_word(&mut self, address: u32, from: u32, to: u32) -> Result<()> {
        self.helper.call(Call::SetOptionWord(address, from, to))
    }
    fn program(&mut self, elf: &Path) -> Result<()> {
        self.helper.call(Call::Program(elf.to_owned()))
    }

    fn erase(&mut self) -> Result<()> {
        self.helper.call(Call::Erase)
    }
}

fn check_length(len: usize) -> Result<()> {
    if len > MAX_MEMORY {
        return Err(Error::Unsupported(
            "Use J-Link memory transfers of at most 1 MiB".into(),
        ));
    }
    Ok(())
}
