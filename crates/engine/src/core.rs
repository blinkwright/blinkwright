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

use probe::{
    Architecture, Halt, Probe, Register,
    dbgmcu::{self, DebugControl, Rest},
    sleep::BusClock,
};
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
    /// Why a read since `forbid` was refused. Who only asks whether a value can
    /// be read does not learn it otherwise.
    refused: Option<Error>,
    /// Only for interruptible reads, never for a flash or debug sequence.
    pub read_cancelled: Option<Arc<AtomicBool>>,
    /// For chips whose bus sleeps with the core.
    bus: Option<BusClock>,
    /// The program had left the bus to sleep, so it was switched on.
    keeps_bus: bool,
    /// For chips that switch the debugger off in Stop.
    control: Option<DebugControl>,
    /// The bits of `control` that only this session needs. `None` before they
    /// could be set.
    own_bits: Option<u32>,
    /// Since the last run. A reset, or a program of the manufacturer, can have
    /// changed what keeps the connection.
    was_reset: bool,
    /// When the program was seen in Stop or Standby for the first time.
    slept_since: Option<Instant>,
    /// Whether the core is not asked about each read, see [`Core::glance`].
    glances: bool,
    next_look: Instant,
    /// What the user must know, once.
    pub notes: Vec<String>,
}

/// How often to look whether the program has switched the bus off again.
const LOOK: Duration = Duration::from_millis(20);

const KEEPS_BUS: &str = "This chip switches its bus off while the program sleeps. To read the \
     right values, the clock of its first DMA unit stays on while debugging. A program that uses \
     this unit must still switch the clock on itself.\n";
const SLEEPS_DEEPLY: &str = "The program uses Stop or Standby. To keep the connection, the chip \
     leaves some clocks on: it needs more current than without a debugger, and SysTick can wake \
     it. Values can be read while it is awake or halted.\n";

/// SysTick CTRL and the debug status forget their flags when they are read.
const CORE_EFFECTS: [Range<u32>; 2] = [0xE000_E010..0xE000_E014, 0xE000_EDF0..0xE000_EDF4];

impl Core {
    pub fn new(
        probe: Box<dyn Probe>,
        bus: Option<BusClock>,
        control: Option<DebugControl>,
    ) -> Self {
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
            control,
            own_bits: None,
            was_reset: false,
            slept_since: None,
            glances: false,
            next_look: Instant::now(),
            notes: Vec::new(),
        }
    }

    /// Protects these places, or none, until the next call.
    pub fn forbid(&mut self, places: Option<Arc<[Range<u32>]>>) {
        self.forbidden = places;
        self.refused = None;
    }

    /// The reason, instead of the error that came from it.
    pub fn explain(&mut self, error: Error) -> Error {
        self.refused.take().unwrap_or(error)
    }

    /// The same for one of several things that can fail.
    pub fn attempt<T>(&mut self, what: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.refused = None;
        what(self).map_err(|error| self.explain(error))
    }

    /// Reads for a client, so it keeps away from the forbidden places.
    pub fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        self.may_read(address, data.len())?;
        self.fetch(address, data)
    }

    /// Reads for the engine itself, and refuses what a chip in Stop makes up.
    pub fn fetch(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        self.keep_bus()?;
        let doubts = (self.slept_since.is_some() || !self.glances) && !is_core(address);
        if doubts {
            self.must_be_awake()?;
        }
        self.probe.read_memory(address, data)?;
        if doubts {
            self.must_be_awake()?;
        }
        Ok(())
    }

    /// Reads without two questions to the core for each value, which would take
    /// two thirds of the pace. Before anybody believes it, [`Self::first_slept`]
    /// must have been asked.
    pub fn glance<T>(&mut self, what: impl FnOnce(&mut Self) -> T) -> T {
        self.glances = true;
        let result = what(self);
        self.glances = false;
        result
    }

    /// Whether the program was seen in Stop for the first time after this
    /// moment. Nobody knows which values of a glance were right until then. Later
    /// ones are asked for one by one.
    pub fn first_slept(&mut self, after: Instant) -> bool {
        let is_lost = self.slept_since.is_none() && self.rest().is_err();
        is_lost || self.slept_since.is_some_and(|since| since >= after)
    }

    /// Writes to a program that may run. In Stop, that would be lost without an
    /// error.
    pub fn store(&mut self, address: u32, data: &[u8]) -> Result<()> {
        self.keep_bus()?;
        if is_core(address) {
            return Ok(self.probe.write_memory(address, data)?);
        }
        self.must_be_awake()?;
        self.probe.write_memory(address, data)?;
        if self.rest()?.is_some() {
            return error(
                "the program went into Stop while this was written. Halt it to see whether it \
                 arrived",
            );
        }
        Ok(())
    }

    fn must_be_awake(&mut self) -> Result<()> {
        match self.rest()? {
            Some(rest) => Err(self.refuse(asleep(rest))),
            None => Ok(()),
        }
    }

    fn refuse(&mut self, why: Error) -> Error {
        self.refused = Some(Error(why.0.clone()));
        why
    }

    fn rest(&mut self) -> Result<Option<Rest>> {
        if self.halted || self.control.is_none() {
            return Ok(None);
        }
        let rest = dbgmcu::rest(self.probe.as_mut())?;
        if rest.is_some() && self.slept_since.is_none() {
            self.slept_since = Some(Instant::now());
            self.notes.push(SLEEPS_DEEPLY.into());
        }
        Ok(rest)
    }

    /// Reads up to the end of the memory: how many bytes there were, and what
    /// the chip said about the next one.
    pub fn read_available(
        &mut self,
        address: u32,
        data: &mut [u8],
    ) -> Result<(usize, Option<Error>)> {
        self.may_read(address, data.len())?;
        self.must_be_awake()?;
        let why = match self.probe.read_memory(address, data) {
            Ok(()) => {
                self.must_be_awake()?;
                return Ok((data.len(), None));
            }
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
                return Err(self.refuse(Error(changes(place.start.max(address)))));
            }
        }
        self.keep_bus()
    }

    /// Without this, some chips return wrong bytes while the program sleeps, and
    /// others are lost when it sleeps deeply.
    pub fn keep_bus(&mut self) -> Result<()> {
        let is_known = self.bus.is_some() || self.control.is_some();
        if !is_known || self.halted || Instant::now() < self.next_look {
            return Ok(());
        }
        if let (Some(bus), None) = (self.bus, self.own_bits) {
            // Before that, not even the core of some chips answers.
            bus.wake_through(self.probe.as_mut())?;
        }
        // Halting it to switch a clock on would wake it.
        if self.rest()?.is_none() {
            if let Some(bus) = self.bus
                && bus.keep(self.probe.as_mut())?
                && !std::mem::replace(&mut self.keeps_bus, true)
            {
                self.notes.push(KEEPS_BUS.into());
            }
            // Later, because in some chips these bits are behind the bus.
            if self.own_bits.is_none() {
                self.keep_connection(false)?;
            }
        }
        self.next_look = Instant::now() + LOOK;
        Ok(())
    }

    /// Everything else works without it, so a chip that refuses it is no error.
    fn keep_connection(&mut self, is_halted: bool) -> Result<()> {
        let Some(control) = self.control else {
            return Ok(());
        };
        let bits = match control.keep_connection(self.probe.as_mut(), is_halted) {
            Ok(None) => return Ok(()),
            Ok(Some(bits)) => bits,
            Err(why @ probe::Error::Target(_)) => {
                self.notes.push(format!(
                    "The connection will end if the program uses Stop or Standby: {why}\n"
                ));
                self.control = None;
                return Ok(());
            }
            Err(why) => return Err(why.into()),
        };
        let woken = self.bus.map_or(0, BusClock::bits_of_wake);
        let all = bits | woken | self.own_bits.unwrap_or(0);
        self.own_bits = Some(all);
        // Otherwise the chip needs more current until its power is off.
        Ok(self.probe.clear_at_end(control.register, all)?)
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
        if let Err(why) = self.probe.halt() {
            // In Standby, the chip holds its core in reset.
            return Err(match self.rest() {
                Ok(Some(rest)) => asleep(rest),
                _ => why.into(),
            });
        }
        self.moved(true);
        Ok(())
    }

    pub fn run(&mut self) -> Result<()> {
        if let Some(bus) = self.bus.filter(|_| self.keeps_bus) {
            // A reset has switched it off.
            bus.switch_on(self.probe.as_mut())?;
        }
        if std::mem::take(&mut self.was_reset) || self.own_bits.is_none() {
            self.keep_connection(true)?;
        }
        self.moved(false);
        self.next_look = Instant::now();
        Ok(self.probe.run()?)
    }

    pub fn step(&mut self) -> Result<()> {
        self.moved(true);
        Ok(self.probe.step()?)
    }

    /// The chip waits after a reset.
    pub fn was_reset(&mut self) {
        self.was_reset = true;
        self.moved(true);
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

/// The registers of the core answer also in Stop.
pub(crate) fn is_core(address: u32) -> bool {
    address >> 20 == 0xE00
}

// Live Watch has place for the first words only.
pub(crate) const IN_STOP: &str = "asleep in Stop. Halt the program to reach its memory";
pub(crate) const IN_STANDBY: &str =
    "asleep in Standby, or held in reset. Reset the chip, or wait until it wakes up";

fn asleep(rest: Rest) -> Error {
    let why = match rest {
        Rest::Stop => IN_STOP,
        Rest::Standby => IN_STANDBY,
    };
    Error(why.into())
}

fn changes(address: u32) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stand_in::{RAM, Shared};

    const DBGMCU: u32 = 0xE004_2004;
    const CLOCKS: u32 = 0x4002_1018;
    const SMALL_DBGMCU: u32 = 0x4001_5804;

    fn read(core: &mut Core) -> Result<u32> {
        let mut data = [0; 4];
        core.fetch(RAM, &mut data)?;
        Ok(u32::from_le_bytes(data))
    }

    #[test]
    fn values_of_a_program_in_stop_are_refused() {
        let shared = Shared::default();
        shared.chip().words.insert(RAM, 7);
        let mut core = shared.connect("STM32F401RE");
        assert_eq!(read(&mut core).unwrap(), 7);
        assert!(core.notes.is_empty());

        shared.chip().in_stop = true;
        // Also at once, before it is time for the next look.
        for _ in 0..2 {
            assert!(read(&mut core).unwrap_err().0.contains("in Stop"));
            assert!(core.store(RAM, &[1, 0, 0, 0]).is_err());
        }
        assert_eq!(std::mem::take(&mut core.notes), [SLEEPS_DEEPLY]);
        assert_eq!(shared.chip().halts, 0);
        core.poll().unwrap();

        core.halt().unwrap();
        assert_eq!(read(&mut core).unwrap(), 7);
        core.run().unwrap();
        shared.chip().in_stop = false;
        core.store(RAM, &[8, 0, 0, 0]).unwrap();
        assert_eq!(read(&mut core).unwrap(), 8);
        assert!(core.notes.is_empty());
    }

    /// A chip in Stop can repeat its last word, which looks like any value.
    #[test]
    fn a_glance_is_asked_about_before_anybody_believes_it() {
        let shared = Shared::default();
        shared.chip().words.insert(RAM, 7);
        let mut core = shared.connect("STM32F446RE");
        core.next_look = Instant::now() + Duration::from_secs(60);
        let start = Instant::now();
        assert_eq!(core.glance(read).unwrap(), 7);
        assert_eq!(shared.chip().questions, 0);
        assert!(!core.first_slept(start));

        shared.chip().in_stop = true;
        assert_eq!(core.glance(read).unwrap(), 0);
        assert!(core.first_slept(start));
        // Now it is known to do so.
        assert!(core.glance(read).is_err());
        assert!(!core.first_slept(Instant::now()));
    }

    /// Which part of the bytes was read before it, nobody knows.
    #[test]
    fn values_are_refused_if_the_program_goes_into_stop_meanwhile() {
        let shared = Shared::default();
        shared.chip().words.insert(RAM, 7);
        let mut core = shared.connect("STM32F401RE");
        shared.chip().stops_after = Some((RAM, 2));
        assert_eq!(read(&mut core).unwrap(), 7);
        assert!(read(&mut core).is_err());
    }

    #[test]
    fn only_the_bits_of_this_session_are_taken_back() {
        let shared = Shared::default();
        shared.chip().words.insert(DBGMCU, 0x22);
        let mut core = shared.connect("STM32F401RE");
        core.keep_bus().unwrap();
        assert_eq!(shared.chip().words[&DBGMCU], 0x27);
        assert_eq!(shared.chip().at_end, Some((DBGMCU, 0b101)));

        // As a program of the manufacturer could leave it.
        core.halt().unwrap();
        shared.chip().words.insert(DBGMCU, 0);
        core.was_reset();
        core.run().unwrap();
        assert_eq!(shared.chip().words[&DBGMCU], 0b111);
        assert_eq!(shared.chip().at_end, Some((DBGMCU, 0b111)));
    }

    /// The program may change another clock in the same register at that moment.
    #[test]
    fn a_small_chip_waits_for_a_halt() {
        let shared = Shared::default();
        let mut core = shared.connect("STM32F031K6");
        core.keep_bus().unwrap();
        assert!(shared.chip().words.is_empty());
        core.halt().unwrap();
        core.run().unwrap();
        assert_eq!(shared.chip().words[&CLOCKS], 1 << 22);
        assert_eq!(shared.chip().words[&SMALL_DBGMCU], 0b110);
        assert!(core.notes.is_empty());
    }
}
