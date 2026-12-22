//! Text and timing that a Cortex-M chip sends over its SWO pin while it runs.

use std::{
    collections::{BTreeMap, HashMap},
    mem,
    time::{Duration, Instant},
};

use api::{AccessLog, FunctionTime, InterruptTime, Timing};
use probe::{Architecture, swo};
use symbols::Program;
use trace::{Action, Decoder, Packet};

use crate::{
    Result,
    accesses::{Log, Variable},
    core::Core,
    error,
};

/// The variable of CMSIS with the speed of the core. Most programs change the
/// speed when they start.
const CLOCK: &str = "SystemCoreClock";
const CLOCK_CHECK: Duration = Duration::from_millis(250);
const VTOR: u32 = 0xE000_ED08;
/// More are not shown.
const MOST_FUNCTIONS: usize = 40;
/// Packets that wait for their time. The core sends it after a few.
const MOST_WAITING: usize = 4096;

/// Names of the exceptions that all these cores have.
const EXCEPTIONS: [&str; 16] = [
    "",
    "Reset",
    "NMI",
    "HardFault",
    "MemManage",
    "BusFault",
    "UsageFault",
    "SecureFault",
    "",
    "",
    "",
    "SVCall",
    "DebugMonitor",
    "",
    "PendSV",
    "SysTick",
];

/// Where the speed of the core is known from.
#[derive(Clone, Copy)]
enum Clock {
    Fixed(u32),
    Variable(u32),
}

/// A connection to the pin.
pub(crate) struct Receiver {
    chip: String,
    clock: Clock,
    next_check: Instant,
    /// Records the accesses to these. Without them it measures the timing.
    recorded: Vec<Variable>,
    pub counts: Counts,
}

impl Receiver {
    /// `configured` is the speed from the project, or zero.
    pub fn start(
        core: &mut Core,
        program: &Program,
        chip: &str,
        configured: u32,
        recorded: Vec<Variable>,
    ) -> Result<Self> {
        if core.architecture != Architecture::Arm {
            return error("only chips with an Arm core have an SWO pin");
        }
        let variable = || program.symbol(CLOCK).map(Clock::Variable);
        let clock = match configured {
            0 => swo::fixed_clock(chip).map(Clock::Fixed).or_else(variable),
            speed => Some(Clock::Fixed(speed)),
        };
        let Some(clock) = clock else {
            return error(
                "the speed of the core is not known. Write it into the project as \
                 `core_clock_hz` under `[debug]`",
            );
        };
        let mut receiver = Self {
            chip: chip.into(),
            clock,
            next_check: Instant::now(),
            recorded,
            counts: Counts::default(),
        };
        receiver.begin(core)?;
        Ok(receiver)
    }

    fn speed(&self, core: &mut Core) -> Result<u32> {
        Ok(match self.clock {
            Clock::Fixed(speed) => speed,
            Clock::Variable(address) => core.word(address)?,
        })
    }

    /// Sets up the chip and the probe. Also needed after a reset.
    pub fn begin(&mut self, core: &mut Core) -> Result<()> {
        let speed = self.speed(core)?;
        self.next_check = Instant::now() + CLOCK_CHECK;
        self.counts = Counts::default();
        self.counts.clock = speed;
        // Before the start of the program, the variable is empty.
        if (100_000..=1_000_000_000).contains(&speed) {
            let timing = self.recorded.is_empty();
            let probe = core.probe.as_mut();
            self.counts.bits = swo::start(probe, &self.chip, speed, timing)?;
            if !timing {
                let parts: Vec<_> = self.recorded.iter().map(|one| one.part).collect();
                let units = swo::record(probe, &parts);
                if units.is_err() {
                    swo::stop(probe).ok();
                }
                self.counts.log = Some(Log::new(self.recorded.clone(), &units?));
            }
        }
        Ok(())
    }

    /// Text of the program, by the port that it has used.
    pub fn receive(&mut self, core: &mut Core) -> Result<Vec<(u32, String)>> {
        if matches!(self.clock, Clock::Variable(_)) && Instant::now() >= self.next_check {
            self.next_check = Instant::now() + CLOCK_CHECK;
            if self.speed(core)? != self.counts.clock {
                self.begin(core)?;
            }
        }
        let data = core.probe.read_trace()?;
        Ok(self.counts.take(&data))
    }

    pub fn stop(&mut self, core: &mut Core) -> Result<()> {
        Ok(swo::stop(core.probe.as_mut())?)
    }
}

/// What was received.
#[derive(Default)]
pub(crate) struct Counts {
    decoder: Decoder,
    clock: u32,
    bits: u32,
    cycles: u64,
    /// Whether `cycles` is right for what is counted now.
    is_exact: bool,
    /// Exceptions whose time comes with a later packet.
    waiting: Vec<(u16, Action)>,
    /// Interrupts that have begun, the innermost one last.
    open: Vec<(u16, Option<u64>)>,
    interrupts: BTreeMap<u16, Interrupt>,
    places: HashMap<u32, u32>,
    samples: u32,
    asleep: u32,
    lost: u32,
    log: Option<Log>,
    /// Bytes of letters that have not arrived completely.
    texts: BTreeMap<u32, Vec<u8>>,
}

#[derive(Clone, Copy)]
struct Interrupt {
    count: u32,
    /// How many of them have an exact time.
    timed: u32,
    total: u64,
    shortest: u64,
    longest: u64,
}

impl Counts {
    fn take(&mut self, data: &[u8]) -> Vec<(u32, String)> {
        let mut packets = Vec::new();
        self.decoder.push(data, &mut packets);
        for packet in packets {
            match packet {
                Packet::Data {
                    port,
                    bytes,
                    length,
                } => {
                    let text = self.texts.entry(port.into()).or_default();
                    text.extend(&bytes[..usize::from(length)]);
                }
                Packet::Exception { number, action } => {
                    if self.waiting.len() < MOST_WAITING {
                        self.waiting.push((number, action));
                    }
                }
                Packet::Sample(place) => {
                    self.samples += 1;
                    match place {
                        Some(place) => *self.places.entry(place).or_default() += 1,
                        None => self.asleep += 1,
                    }
                }
                Packet::AccessPlace { unit, place } => {
                    if let Some(log) = &mut self.log {
                        log.place(unit, place);
                    }
                }
                Packet::Access {
                    unit,
                    written,
                    bytes,
                    length,
                } => {
                    if let Some(log) = &mut self.log {
                        log.access(unit, written, bytes, length);
                    }
                }
                Packet::Time { cycles, is_exact } => {
                    self.cycles += u64::from(cycles);
                    if let Some(log) = &mut self.log {
                        log.time(self.cycles);
                    }
                    self.is_exact = is_exact;
                    for (number, action) in mem::take(&mut self.waiting) {
                        self.exception(number, action);
                    }
                }
                Packet::Overflow => {
                    self.lost += 1;
                    // The end of these can be among the lost ones.
                    self.waiting.clear();
                    if let Some(log) = &mut self.log {
                        log.gap();
                    }
                    self.open.clear();
                }
            }
        }
        self.complete_texts()
    }

    fn exception(&mut self, number: u16, action: Action) {
        let now = self.is_exact.then_some(self.cycles);
        match action {
            Action::Enter => self.open.push((number, now)),
            Action::Leave => {
                let Some(index) = self.open.iter().rposition(|(open, _)| *open == number) else {
                    return;
                };
                let begin = self.open[index].1;
                self.open.truncate(index);
                let interrupt = self.interrupts.entry(number).or_insert(Interrupt {
                    count: 0,
                    timed: 0,
                    total: 0,
                    shortest: u64::MAX,
                    longest: 0,
                });
                interrupt.count += 1;
                let Some((begin, now)) = begin.zip(now) else {
                    return;
                };
                let time = now - begin;
                interrupt.timed += 1;
                interrupt.total += time;
                interrupt.shortest = interrupt.shortest.min(time);
                interrupt.longest = interrupt.longest.max(time);
            }
            Action::Resume => {}
        }
    }

    fn complete_texts(&mut self) -> Vec<(u32, String)> {
        let mut texts = Vec::new();
        for (port, bytes) in &mut self.texts {
            let rest = match std::str::from_utf8(bytes) {
                Err(error) if error.error_len().is_none() => bytes.split_off(error.valid_up_to()),
                _ => Vec::new(),
            };
            let complete = mem::replace(bytes, rest);
            if !complete.is_empty() {
                texts.push((*port, String::from_utf8_lossy(&complete).into_owned()));
            }
        }
        texts
    }

    /// `core` is only used to find the names of interrupts.
    pub fn report(&self, program: &Program, core: &mut Core, active: bool) -> Timing {
        let vectors = core.word(VTOR).unwrap_or(0);
        let handler = |number: u16| {
            let address = core.word(vectors + u32::from(number) * 4).ok()?;
            program.function_name(address & !1).map(str::to_owned)
        };
        let mut names = self.names(handler);
        self.summary(program, &mut names, active)
    }

    /// `None` if the timing was measured instead.
    pub fn accesses(&self, program: &Program, active: bool, most: usize) -> Option<AccessLog> {
        Some(AccessLog {
            active,
            seconds: self.cycles as f64 / f64::from(self.clock.max(1)),
            lost: self.lost,
            ..self.log.as_ref()?.report(program, self.clock, most)
        })
    }

    /// The exceptions of the core have the same names everywhere.
    fn names(&self, mut handler: impl FnMut(u16) -> Option<String>) -> HashMap<u16, String> {
        let name = |number: u16| match EXCEPTIONS.get(usize::from(number)) {
            Some(name) if !name.is_empty() => (*name).to_owned(),
            _ => handler(number).unwrap_or_else(|| format!("Interrupt {}", number - 16)),
        };
        let numbers = self.interrupts.keys().copied();
        let mut name = name;
        numbers.map(|number| (number, name(number))).collect()
    }

    fn summary(&self, program: &Program, names: &mut HashMap<u16, String>, active: bool) -> Timing {
        let clock = f64::from(self.clock.max(1));
        let seconds = self.cycles as f64 / clock;
        let samples = self.samples.max(1) as f32;
        let mut functions: HashMap<String, (u32, u32)> = HashMap::new();
        for (place, count) in &self.places {
            let name = program.function_name(*place);
            let name = name.or_else(|| program.symbol_at(*place).map(|(name, _)| name));
            let function = functions
                .entry(name.unwrap_or("unknown").into())
                .or_insert((0, *place));
            function.0 += count;
        }
        let functions = functions.into_iter().map(|(name, (count, place))| {
            let start = program.function_range(place).map(|range| range.start);
            FunctionTime {
                name,
                location: start.and_then(|start| program.location(start)),
                share: count as f32 / samples,
            }
        });
        let mut functions: Vec<_> = functions.collect();
        functions.sort_by(|a, b| b.share.total_cmp(&a.share).then(a.name.cmp(&b.name)));
        functions.truncate(MOST_FUNCTIONS);
        let us = |cycles: f64| (cycles / clock * 1e6) as f32;
        let interrupts = self.interrupts.iter().map(|(number, interrupt)| {
            let count = f64::from(interrupt.count);
            let average = interrupt.total as f64 / f64::from(interrupt.timed.max(1));
            let shortest = interrupt.shortest.min(interrupt.longest);
            InterruptTime {
                number: *number,
                name: names.remove(number).unwrap_or_default(),
                count: interrupt.count,
                per_second: (count / seconds.max(1e-9)) as f32,
                shortest_us: us(shortest as f64),
                average_us: us(average),
                longest_us: us(interrupt.longest as f64),
                share: (average * count / self.cycles.max(1) as f64) as f32,
            }
        });
        let mut interrupts: Vec<_> = interrupts.collect();
        interrupts.sort_by(|a, b| b.share.total_cmp(&a.share));
        Timing {
            active,
            core_clock_hz: self.clock,
            bits_per_second: self.bits,
            seconds,
            samples: self.samples,
            lost: self.lost,
            sleep: self.asleep as f32 / samples,
            functions,
            interrupts,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(cycles: u32) -> Vec<u8> {
        let mut bytes = vec![0xC0];
        let mut rest = cycles;
        while rest > 0x7F {
            bytes.push(rest as u8 | 0x80);
            rest >>= 7;
        }
        bytes.push(rest as u8);
        bytes
    }

    fn exception(number: u8, action: u8) -> [u8; 3] {
        [0x0E, number, action << 4]
    }

    #[test]
    fn measures_interrupts_inside_each_other() {
        let mut counts = Counts {
            clock: 1_000_000,
            ..Counts::default()
        };
        let stream = [
            &exception(15, 1)[..],
            &time(100),
            &exception(40, 1),
            &time(10),
            &exception(40, 2),
            &exception(15, 3),
            &time(20),
            &exception(15, 2),
            &time(30),
            // Ends without a begin, and is ignored.
            &exception(50, 2),
            &time(840),
        ];
        counts.take(&stream.concat());
        let mut names = counts.names(|number| (number == 40).then(|| "TIM2_IRQHandler".into()));
        let timing = counts.summary(&Program::empty(), &mut names, true);
        assert_eq!(timing.seconds, 0.001);
        let [outer, inner] = &timing.interrupts[..] else {
            panic!("{:?}", timing.interrupts);
        };
        assert_eq!((outer.name.as_str(), outer.longest_us), ("SysTick", 60.0));
        let name = inner.name.as_str();
        assert_eq!((name, inner.average_us), ("TIM2_IRQHandler", 20.0));
        assert_eq!((inner.count, inner.per_second), (1, 1000.0));
    }

    #[test]
    fn counts_places_and_sleep() {
        let mut counts = Counts::default();
        counts.take(&[
            0x17, 0, 1, 0, 8, 0x15, 0, 0x17, 0, 1, 0, 8, 0x17, 0, 1, 0, 8,
        ]);
        let timing = counts.summary(&Program::empty(), &mut HashMap::new(), false);
        assert_eq!((timing.samples, timing.sleep), (4, 0.25));
        assert_eq!(timing.functions[0].share, 0.75);
    }

    #[test]
    fn keeps_letters_together() {
        let mut counts = Counts::default();
        // The euro sign has three bytes.
        let first = counts.take(&[0x01, b'a', 0x02, 0xE2, 0x82]);
        assert_eq!(first, [(0, "a".to_owned())]);
        assert_eq!(counts.take(&[0x01, 0xAC]), [(0, "€".to_owned())]);
    }
}
