//! The connected chip, as the rest of the engine sees it.

use std::{
    collections::HashMap,
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use probe::{Architecture, Halt, Probe, Register, sleep::BusClock};
use symbols::{Context, register};

use crate::{Error, Result, error};

pub(crate) struct Core {
    pub probe: Box<dyn Probe>,
    pub architecture: Architecture,
    /// Registers read since the core halted.
    registers: HashMap<Register, u32>,
    halted: bool,
    /// Where reading changes something, for a client that must not do that.
    forbidden: Option<Arc<[Range<u32>]>>,
    refused: Option<u32>,
    /// Only for interruptible reads, never for a flash or debug sequence.
    pub read_cancelled: Option<Arc<AtomicBool>>,
    /// For chips whose bus sleeps with the core.
    bus: Option<BusClock>,
    /// The program had left the bus to sleep, so it was switched on.
    pub keeps_bus: bool,
    /// Whether the clocks run in sleep only for this session. `None` before
    /// the first look.
    debug_sleep: Option<bool>,
    next_look: Instant,
}

/// Otherwise a program that sleeps needs more current until the power is off.
impl Drop for Core {
    fn drop(&mut self) {
        if let (Some(bus), Some(true)) = (self.bus, self.debug_sleep) {
            // Nothing useful can be done if the probe was unplugged.
            bus.debug_sleep(self.probe.as_mut(), false).ok();
        }
    }
}

/// How often to look whether the program has switched the bus off again.
const LOOK: Duration = Duration::from_millis(20);

/// SysTick CTRL and the debug status forget their flags when they are read.
const CORE_EFFECTS: [Range<u32>; 2] = [0xE000_E010..0xE000_E014, 0xE000_EDF0..0xE000_EDF4];

impl Core {
    pub fn new(probe: Box<dyn Probe>, bus: Option<BusClock>) -> Self {
        Self {
            architecture: probe.architecture(),
            probe,
            registers: HashMap::new(),
            halted: false,
            forbidden: None,
            refused: None,
            read_cancelled: None,
            bus,
            keeps_bus: false,
            debug_sleep: None,
            next_look: Instant::now(),
        }
    }

    /// Protects these places, or none, until the next call.
    pub fn forbid(&mut self, places: Option<Arc<[Range<u32>]>>) {
        self.forbidden = places;
        self.refused = None;
    }

    /// The place that a read since `forbid` would have changed.
    pub fn refused(&self) -> Option<u32> {
        self.refused
    }

    /// Reads for a client, so it keeps away from the forbidden places.
    pub fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        self.may_read(address, data.len())?;
        Ok(self.probe.read_memory(address, data)?)
    }

    /// Reads up to the end of the memory: how many bytes there were, and what
    /// the chip said about the next one.
    pub fn read_available(
        &mut self,
        address: u32,
        data: &mut [u8],
    ) -> Result<(usize, Option<Error>)> {
        self.may_read(address, data.len())?;
        let why = match self.probe.read_memory(address, data) {
            Ok(()) => return Ok((data.len(), None)),
            Err(why @ probe::Error::Target(_)) => why,
            Err(why) => return Err(why.into()),
        };
        let (mut read, mut step) = (0, data.len().next_power_of_two());
        while step > 1 {
            step /= 2;
            let Some(part) = data.get_mut(read..read + step) else {
                continue;
            };
            match self.probe.read_memory(address + read as u32, part) {
                Ok(()) => read += step,
                Err(probe::Error::Target(_)) => {}
                Err(why) => return Err(why.into()),
            }
        }
        Ok((read, Some(why.into())))
    }

    fn may_read(&mut self, address: u32, length: usize) -> Result<()> {
        if self
            .read_cancelled
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire))
        {
            return error("Memory read cancelled because the client disconnected.");
        }
        if let Some(places) = &self.forbidden {
            let end = u64::from(address) + length as u64;
            let touched = places
                .iter()
                .chain(&CORE_EFFECTS)
                .find(|place| u64::from(place.start) < end && address < place.end);
            if let Some(place) = touched {
                self.refused = Some(place.start.max(address));
                return error(changes(place.start.max(address)));
            }
        }
        self.keep_bus()
    }

    /// Without this, some chips return wrong bytes while the program sleeps.
    pub fn keep_bus(&mut self) -> Result<()> {
        let Some(bus) = self.bus.filter(|_| !self.halted) else {
            return Ok(());
        };
        if Instant::now() < self.next_look {
            return Ok(());
        }
        // First, because in some chips the bit for debugging is behind the bus.
        self.keeps_bus |= bus.keep(self.probe.as_mut())?;
        if self.debug_sleep.is_none() {
            self.debug_sleep = Some(bus.debug_sleep(self.probe.as_mut(), true)?);
        }
        self.next_look = Instant::now() + LOOK;
        Ok(())
    }

    /// Asks the chip whether it runs.
    pub fn poll(&mut self) -> Result<Option<Halt>> {
        // First, because the core can come to a breakpoint meanwhile.
        self.keep_bus()?;
        let halt = self.probe.halted()?;
        if halt.is_some() != self.halted {
            self.registers.clear();
            self.halted = halt.is_some();
        }
        Ok(halt)
    }

    pub fn halt(&mut self) -> Result<()> {
        self.probe.halt()?;
        self.moved(true);
        Ok(())
    }

    pub fn run(&mut self) -> Result<()> {
        if let Some(bus) = self.bus.filter(|_| self.keeps_bus) {
            // A reset has switched it off.
            bus.switch_on(self.probe.as_mut())?;
        }
        self.moved(false);
        self.next_look = Instant::now();
        Ok(self.probe.run()?)
    }

    pub fn step(&mut self) -> Result<()> {
        self.moved(true);
        Ok(self.probe.step()?)
    }

    /// The registers are not the same any more.
    pub fn moved(&mut self, halted: bool) {
        self.registers.clear();
        self.halted = halted;
    }

    pub fn read(&mut self, register: Register) -> Result<u32> {
        if !self.halted {
            return error("the program runs; halt it to see the registers");
        }
        if let Some(value) = self.registers.get(&register) {
            return Ok(*value);
        }
        let value = self.probe.read_register(register)?;
        self.registers.insert(register, value);
        Ok(value)
    }

    pub fn write(&mut self, register: Register, value: u32) -> Result<()> {
        if !self.halted {
            return error("the program runs; halt it to change registers");
        }
        // Other registers can change with it, such as `sp` with `msp`.
        self.registers.clear();
        Ok(self.probe.write_register(register, value)?)
    }

    /// Whether it is an Arm core with the instructions of Cortex-M33 and newer.
    pub fn is_mainline_v8(&mut self) -> bool {
        self.part()
            .is_some_and(|part| matches!(part, 0xD21..=0xD24))
    }

    /// Whether it is a Cortex-M0, M0+, M1 or M23.
    pub fn is_baseline(&mut self) -> bool {
        self.part()
            .is_some_and(|part| matches!(part, 0xC20 | 0xC21 | 0xC60 | 0xD20))
    }

    /// The number of an Arm core.
    fn part(&mut self) -> Option<u32> {
        const CPUID: u32 = 0xE000_ED00;
        self.word(CPUID).ok().map(|id| id >> 4 & 0xFFF)
    }

    pub fn pc(&mut self) -> Result<u32> {
        let pc = self.read(self.architecture.pc())?;
        Ok(match self.architecture {
            Architecture::Arm => pc & !1,
            _ => pc,
        })
    }

    pub fn sp(&mut self) -> Result<u32> {
        self.read(self.architecture.sp())
    }

    pub fn word(&mut self, address: u32) -> Result<u32> {
        Ok(self.probe.read_u32(address)?)
    }
}

pub(crate) fn changes(address: u32) -> String {
    format!("reading {address:#010x} can disturb the program, so it is not read")
}

/// The register of the probe for a number that DWARF uses.
pub(crate) fn from_dwarf(core: Architecture, number: u16) -> Option<Register> {
    Some(match number {
        0..=15 => core.general(number),
        16..=31 if core == Architecture::RiscV => core.general(number),
        register::OWN_PC => core.pc(),
        register::WINDOW_BASE => core.register("windowbase")?,
        register::WINDOW_START => core.register("windowstart")?,
        register::WINDOWS..1164 => Register::ring(number - register::WINDOWS),
        register::MSP => Register::MSP,
        register::PSP => Register::PSP,
        register::S0..96 => Register::float(number - register::S0),
        _ => return None,
    })
}

impl Context for Core {
    fn memory(&mut self, address: u32, data: &mut [u8]) -> bool {
        self.read_memory(address, data).is_ok()
    }

    fn register(&mut self, number: u16) -> Option<u32> {
        if !self.halted {
            return None;
        }
        let register = from_dwarf(self.architecture, number)?;
        self.read(register).ok()
    }
}
