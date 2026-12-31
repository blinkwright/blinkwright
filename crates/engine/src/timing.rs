//! Text and timing that a Cortex-M chip sends over its SWO pin while it runs.

use std::{
    collections::{BTreeMap, HashMap},
    mem,
    time::{Duration, Instant},
};

use api::{AccessLog, FunctionTime, GetTimeline, InterruptTime, Timing};
use probe::{
    Architecture,
    swo::{self, Tell},
};
use symbols::Program;
use trace::{Action, Decoder, Packet};

use crate::{
    Result,
    accesses::{Log, Variable},
    core::Core,
    error, threads,
    timeline::{Timeline, View},
    vectors,
};

/// The variable of CMSIS with the speed of the core. Most programs change the
/// speed when they start.
const CLOCK: &str = "SystemCoreClock";
/// Everything is unreadable from the change until this finds it.
const CLOCK_CHECK: Duration = Duration::from_millis(20);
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

/// What is received besides text.
pub(crate) enum Wanted {
    Timing,
    Accesses(Vec<Variable>),
    Timeline {
        variables: Vec<Variable>,
        /// Tells the task that runs. The others are of the user.
        task: Option<Variable>,
    },
}

/// A connection to the pin.
pub(crate) struct Receiver {
    chip: String,
    clock: Clock,
    next_check: Instant,
    wanted: Wanted,
    pub counts: Counts,
}

impl Receiver {
    /// `configured` is the speed from the project, or zero.
    pub fn start(
        core: &mut Core,
        program: &Program,
        chip: &str,
        configured: u32,
        wanted: Wanted,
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
            wanted,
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
            let tell = match &self.wanted {
                Wanted::Timing => Tell::Timing,
                Wanted::Accesses(_) => Tell::Text,
                Wanted::Timeline { .. } => Tell::Interrupts,
            };
            let sending = swo::start(core.probe.as_mut(), &self.chip, speed, tell)?;
            self.counts.unit = sending.unit;
            self.counts.bits = sending.bits_per_second;
            let result = self.record(core);
            if result.is_err() {
                swo::stop(core.probe.as_mut()).ok();
            }
            result?;
        }
        Ok(())
    }

    /// Lets the chip tell the accesses to the variables.
    fn record(&mut self, core: &mut Core) -> Result<()> {
        let (variables, task) = match &self.wanted {
            Wanted::Timing => return Ok(()),
            Wanted::Accesses(variables) => (variables.clone(), None),
            Wanted::Timeline { variables, task } => {
                let now = task
                    .as_ref()
                    .and_then(|task| core.word(task.part.address).ok());
                let now = now.filter(|task| *task != 0);
                self.counts.timeline = Some(Timeline::new(now));
                (variables.clone(), task.clone())
            }
        };
        let with_task = task.is_some();
        let variables: Vec<_> = variables.into_iter().chain(task).collect();
        if variables.is_empty() {
            return Ok(());
        }
        let parts: Vec<_> = variables.iter().map(|one| one.part).collect();
        // The timeline needs the room for the interrupts.
        let places = self.counts.timeline.is_none();
        let units = swo::record(core.probe.as_mut(), &parts, places)?;
        let log = Log::new(variables, &units);
        self.counts.log = Some(if with_task { log.with_task() } else { log });
        Ok(())
    }

    /// Text of the program, by the port that it has used.
    pub fn receive(&mut self, core: &mut Core) -> Result<Vec<(u32, String)>> {
        if matches!(self.clock, Clock::Variable(_)) && Instant::now() >= self.next_check {
            self.next_check = Instant::now() + CLOCK_CHECK;
            // Nobody can ask a program in Stop, and it may go on as before.
            if self
                .speed(core)
                .is_ok_and(|clock| clock != self.counts.clock)
            {
                self.begin(core)?;
            }
        }
        let data = core.probe.read_trace()?;
        Ok(self.counts.take(&data))
    }

    pub fn measures_timing(&self) -> bool {
        matches!(self.wanted, Wanted::Timing)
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
    /// Cycles for each unit of the time that the chip tells.
    unit: u32,
    cycles: u64,
    /// Exceptions whose time comes with a later packet.
    waiting: Vec<(u16, Action)>,
    /// Whether the last of them is also the last packet.
    is_last: bool,
    /// Interrupts that have begun, the innermost one last.
    open: Vec<(u16, Option<u64>)>,
    interrupts: BTreeMap<u16, Interrupt>,
    places: HashMap<u32, u32>,
    samples: u32,
    asleep: u32,
    lost: u32,
    log: Option<Log>,
    timeline: Option<Timeline>,
    /// Bytes of letters that have not arrived completely.
    texts: BTreeMap<u32, Vec<u8>>,
}

/// The exceptions of the core have the same names everywhere. The others have
/// the name of the function that handles them.
fn exception_name(number: u16, handler: impl FnOnce(u16) -> Option<String>) -> String {
    match EXCEPTIONS.get(usize::from(number)) {
        Some(name) if !name.is_empty() => (*name).to_owned(),
        _ => handler(number).unwrap_or_else(|| format!("Interrupt {}", number.saturating_sub(16))),
    }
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
            if !matches!(packet, Packet::Time { .. } | Packet::Overflow) {
                // The chip tells the time only after the last packet that it
                // belongs to. Those before it came at the same time as what
                // was told before.
                self.settle();
                self.is_last = matches!(packet, Packet::Exception { .. });
            }
            match packet {
                Packet::Data {
                    port,
                    bytes,
                    length,
                } => {
                    let text = self.texts.entry(port.into()).or_default();
                    text.extend(&bytes[..usize::from(length)]);
                    if let Some(timeline) = &mut self.timeline {
                        timeline.text(port, &bytes[..usize::from(length)]);
                    }
                }
                Packet::Exception { number, action } => {
                    if let Some(timeline) = &mut self.timeline {
                        timeline.exception(number, action);
                    }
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
                    let before = self.cycles;
                    // The pin was busy, and this is the time when it had sent
                    // the packet. The event was near the one before.
                    if !is_exact {
                        self.settle();
                    }
                    self.cycles += u64::from(cycles) * u64::from(self.unit.max(1));
                    self.settle();
                    let waiting = mem::take(&mut self.waiting);
                    let last = waiting.len().wrapping_sub(self.is_last.into());
                    for (index, (number, action)) in waiting.into_iter().enumerate() {
                        let at = if index == last { self.cycles } else { before };
                        self.exception(number, action, is_exact.then_some(at));
                    }
                }
                Packet::Overflow => {
                    self.lost += 1;
                    // The end of these can be among the lost ones.
                    self.waiting.clear();
                    if let Some(log) = &mut self.log {
                        log.gap();
                    }
                    if let Some(timeline) = &mut self.timeline {
                        timeline.gap();
                    }
                    self.open.clear();
                }
            }
        }
        self.complete_texts()
    }

    /// Gives the time of now to all that has none.
    fn settle(&mut self) {
        let log = self.log.as_mut();
        let tasks = log.map(|log| log.time(self.cycles)).unwrap_or_default();
        if let Some(timeline) = &mut self.timeline {
            for task in tasks {
                timeline.task(self.cycles, task);
            }
            timeline.time(self.cycles);
        }
    }

    /// `now` is missing if it is not exact.
    fn exception(&mut self, number: u16, action: Action, now: Option<u64>) {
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
        let vectors = vectors::address(program, core);
        let handler = |number: u16| {
            let address = core.word(vectors + u32::from(number) * 4).ok()?;
            program.function_name(address & !1).map(str::to_owned)
        };
        let mut names = self.names(handler);
        self.summary(program, &mut names, active)
    }

    /// The part of the timeline that a client wants, or `None` without one.
    pub fn view(
        &self,
        program: &Program,
        core: &mut Core,
        tasks: &mut HashMap<u32, String>,
        wanted: &GetTimeline,
    ) -> Option<api::Timeline> {
        let timeline = self.timeline.as_ref()?;
        let clock = f64::from(self.clock.max(1));
        let cycles = |seconds: f64| (seconds.max(0.0) * clock) as u64;
        let end = wanted.end.map_or(self.cycles, cycles).min(self.cycles);
        let length = cycles(wanted.seconds);
        let view = View {
            time: end.saturating_sub(length)..end,
            cycles_per_second: clock,
            smallest: length.checked_div(wanted.parts.into()).unwrap_or(0),
        };
        let numbers = timeline.numbers();
        let vectors = vectors::address(program, core);
        let interrupts = numbers.into_iter().map(|number| {
            let name = exception_name(number, |number| {
                let address = core.word(vectors + u32::from(number) * 4).ok()?;
                program.function_name(address & !1).map(str::to_owned)
            });
            timeline.interrupt(number, name, &view)
        });
        let mut lanes: Vec<_> = interrupts.collect();
        for task in timeline.tasks() {
            let name = tasks
                .entry(task)
                .or_insert_with(|| threads::name(program, core, task));
            lanes.push(timeline.task_lane(task, name.clone(), &view));
        }
        let log = self.log.as_ref();
        lanes.extend(log.map(|log| log.lanes(program, &view)).unwrap_or_default());
        lanes.extend(timeline.messages(&view));
        let oldest = timeline.oldest().max(log.map_or(0, Log::oldest));
        Some(api::Timeline {
            active: false,
            seconds: view.seconds(self.cycles),
            oldest: view.seconds(oldest),
            lost: self.lost,
            start: view.seconds(view.time.start),
            end: view.seconds(view.time.end),
            step: view.seconds(self.unit.into()),
            gaps: timeline.gaps(&view),
            lanes,
        })
    }

    /// `None` if something else was recorded.
    pub fn accesses(&self, program: &Program, active: bool, most: usize) -> Option<AccessLog> {
        if self.timeline.is_some() {
            return None;
        }
        Some(AccessLog {
            active,
            seconds: self.cycles as f64 / f64::from(self.clock.max(1)),
            lost: self.lost,
            ..self.log.as_ref()?.report(program, self.clock, most)
        })
    }

    fn names(&self, mut handler: impl FnMut(u16) -> Option<String>) -> HashMap<u16, String> {
        let numbers = self.interrupts.keys().copied();
        let name = |number| (number, exception_name(number, &mut handler));
        numbers.map(name).collect()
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
            &time(20),
            &exception(15, 3),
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

    /// What an STM32F401 sent when SysTick and a timer came together. In units of
    /// 64 cycles, most of it happens within the same one, and has no time.
    #[test]
    fn a_time_belongs_to_the_last_packet_before_it() {
        let mut counts = Counts {
            clock: 1_000_000,
            unit: 64,
            timeline: Some(Timeline::new(None)),
            ..Counts::default()
        };
        let (enter, leave, resume) = (1, 2, 3);
        let stream = [
            &exception(44, enter)[..],
            &time(261),
            &exception(44, leave),
            &time(1),
            &exception(0, resume),
            &exception(15, enter),
            &time(262),
            &exception(15, leave),
            &exception(44, enter),
            &exception(44, leave),
            &time(1),
            &exception(0, resume),
            // The pin was busy, so this is not the time of the end.
            &exception(44, enter),
            &time(261),
            &exception(44, leave),
            &[0xF0, 21],
            &exception(15, enter),
            &time(100),
        ];
        counts.take(&stream.concat());
        let view = View {
            time: 0..counts.cycles + 1,
            cycles_per_second: 64.0,
            smallest: 0,
        };
        let timeline = counts.timeline.as_ref().unwrap();
        let spans = |number| {
            let lane = timeline.interrupt(number, String::new(), &view);
            let spans = lane.spans.iter();
            let spans: Vec<_> = spans.map(|one| (one.start, one.end)).collect();
            assert_eq!(lane.count as usize, spans.len());
            spans
        };
        assert_eq!(spans(44), [(261.0, 262.0), (524.0, 525.0), (786.0, 786.0)]);
        assert_eq!(spans(15), [(524.0, 524.0), (907.0, 907.0)]);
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
