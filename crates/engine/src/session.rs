//! A connected chip: halting, running and reading its state.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    time::{Duration, Instant},
};

use api::{Connection, Frame, Halt, Printed, Reason, StackUse, State, Stop};
use probe::{Architecture, Register, WatchpointLimits, target};
use project::Project;
use symbols::Program;

use crate::{
    Error, Result,
    arch::sleep_length,
    breakpoints::Watched,
    core::Core,
    error, fault,
    open::Opened,
    rtt::Rtt,
    rules::{Content, Hits, Mark},
    stack::{self, Painted},
    steps::Goal,
};

/// Time for a program that sleeps to wake up, see [`Session::leave_breakpoint`].
const WAKE_UP: Duration = Duration::from_millis(500);
/// How much of each part of the program is compared with the chip.
const COMPARED: usize = 2048;

pub(crate) struct Session {
    pub core: Core,
    pub connection: Connection,
    pub start: Instant,
    pub state: State,
    pub limit: usize,
    pub watch_limits: WatchpointLimits,
    /// Breakpoints of the user that are set on the chip.
    set: BTreeSet<u32>,
    /// Why they are there.
    pub(crate) marks: BTreeMap<u32, Vec<Mark>>,
    /// Variables that the chip observes, and what they contained.
    pub(crate) watched: Vec<Watched>,
    pub(crate) contents: Vec<Option<Content>>,
    pub hits: Hits,
    /// Texts of breakpoints that nobody has seen yet.
    pub messages: Vec<Printed>,
    /// For the next stop.
    pub(crate) explanation: Vec<String>,
    /// The answer of the breakpoints where the core stands.
    pub(crate) judged: Option<(u32, bool)>,
    /// When the program last passed a breakpoint without stopping.
    pub(crate) passed: Option<Instant>,
    /// Breakpoints of a step, removed when the core halts.
    pub(crate) temporary: Vec<u32>,
    pub(crate) goal: Option<Goal>,
    /// Where the program goes after a fault. The chip stops there.
    traps: BTreeSet<u32>,
    /// The active functions, read once for each halt.
    frames: Option<Vec<symbols::Frame>>,
    rtt: Option<Rtt>,
    /// Where the use of the stack is measured.
    painted: Option<Painted>,
}

impl Session {
    pub fn new(opened: Opened, project: &Project, program: &Program) -> Result<Self> {
        let mut probe = opened.probe;
        let info = target::identify(probe.as_mut())?;
        let connection = Connection {
            probe: opened.id,
            description: format!("{}, {}", opened.name, probe.version()),
            interface: project.debug.interface,
            speed_khz: project.debug.speed_khz,
            voltage_mv: probe.target_voltage_mv()?,
            core: info.core.to_owned(),
            device: info.device.map(str::to_owned),
        };
        let limit = probe.breakpoint_limit()?;
        let watch_limits = probe.watchpoint_limits()?;
        Ok(Self {
            core: Core::new(probe),
            connection,
            start: Instant::now(),
            state: State::Running,
            limit,
            watch_limits,
            set: BTreeSet::new(),
            marks: BTreeMap::new(),
            watched: Vec::new(),
            contents: Vec::new(),
            hits: Hits::new(),
            messages: Vec::new(),
            explanation: Vec::new(),
            judged: None,
            passed: None,
            temporary: Vec::new(),
            goal: None,
            traps: BTreeSet::new(),
            frames: None,
            rtt: Rtt::new(program),
            painted: None,
        })
    }

    /// Writes the program. The core waits before its first instruction.
    pub fn program(&mut self, files: &[PathBuf]) -> Result<()> {
        for file in files {
            self.core.probe.program(file)?;
        }
        self.core.moved(true);
        // Some programmers clear all breakpoints.
        self.set.clear();
        self.marks.clear();
        self.watched.clear();
        self.contents.clear();
        self.painted = None;
        self.traps.clear();
        Ok(())
    }

    /// Stops the program when it crashes. Arm cores do that by themselves.
    pub fn catch_faults(&mut self, program: &Program) -> Result<()> {
        let handlers: &[&str] = match self.core.architecture {
            Architecture::RiscV => &["_panic_handler"],
            // The second is for faults that come as an interrupt.
            Architecture::Xtensa => &["xt_unhandled_exception", "panicHandler"],
            Architecture::Arm => return Ok(()),
        };
        if !self.traps.is_empty() {
            return Ok(());
        }
        for address in handlers.iter().filter_map(|name| program.symbol(name)) {
            self.core.probe.set_breakpoint(address)?;
            self.traps.insert(address);
        }
        let limit = self.core.probe.breakpoint_limit()?;
        self.limit = limit.saturating_sub(self.traps.len());
        self.core.poll()?;
        Ok(())
    }

    /// Whether the chip has this program in its flash.
    pub fn has_program(&mut self, program: &Program) -> Result<bool> {
        for (address, content) in program.sections() {
            let content = &content[..content.len().min(COMPARED)];
            let mut found = vec![0; content.len()];
            self.core.probe.read_memory(*address, &mut found)?;
            if found != content {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Looks at the state of the chip after connecting to it.
    pub fn look(&mut self, program: &Program, reason: Reason) -> Result<()> {
        match self.core.poll()? {
            Some(_) => self.stopped(program, reason),
            None => {
                self.state = State::Running;
                Ok(())
            }
        }
    }

    pub fn set_breakpoints(&mut self, marks: BTreeMap<u32, Vec<Mark>>) -> Result<()> {
        let wanted: BTreeSet<u32> = marks.keys().copied().collect();
        self.marks = marks;
        let old: Vec<u32> = self.set.difference(&wanted).copied().collect();
        for address in old {
            if !self.temporary.contains(&address) {
                self.core.probe.clear_breakpoint(address)?;
            }
            self.set.remove(&address);
        }
        let new: Vec<u32> = wanted.difference(&self.set).copied().collect();
        for address in new {
            self.core.probe.set_breakpoint(address)?;
            self.set.insert(address);
        }
        // With some probes, a running core halts for a moment for this.
        self.core.poll()?;
        Ok(())
    }

    pub fn set_watchpoints(&mut self, program: &Program, wanted: Vec<Watched>) -> Result<()> {
        let parts = |all: &[Watched]| -> Vec<probe::Watchpoint> {
            all.iter().flat_map(|w| w.parts.iter().copied()).collect()
        };
        let (old, new) = (parts(&self.watched), parts(&wanted));
        self.contents = vec![None; wanted.len()];
        self.watched = wanted;
        if old != new {
            for part in &old {
                self.core.probe.clear_watchpoint(part)?;
            }
            for part in &new {
                self.core.probe.set_watchpoint(part)?;
            }
            self.core.poll()?;
        }
        self.remember_contents(program);
        Ok(())
    }

    pub fn has_breakpoint(&self, address: u32) -> bool {
        self.set.contains(&address)
    }

    pub(crate) fn free_slots(&self) -> usize {
        self.limit
            .saturating_sub(self.set.len() + self.temporary.len())
    }

    pub(crate) fn set_temporary(&mut self, address: u32) -> Result<()> {
        if !self.set.contains(&address) {
            self.core.probe.set_breakpoint(address)?;
        }
        self.temporary.push(address);
        Ok(())
    }

    pub(crate) fn clear_temporary(&mut self) -> Result<()> {
        for address in std::mem::take(&mut self.temporary) {
            if !self.set.contains(&address) {
                self.core.probe.clear_breakpoint(address)?;
            }
        }
        Ok(())
    }

    pub fn need_halt(&self) -> Result<()> {
        match self.state {
            State::Halted(_) => Ok(()),
            _ => error("the program runs; halt it first"),
        }
    }

    pub fn run(&mut self, program: &Program) -> Result<()> {
        if self.state == State::Running {
            return Ok(());
        }
        self.goal = None;
        self.resume(program)?;
        self.state = State::Running;
        Ok(())
    }

    /// Lets the core run, also from a place with a breakpoint.
    pub(crate) fn resume(&mut self, program: &Program) -> Result<()> {
        self.frames = None;
        self.judged = None;
        self.remember_contents(program);
        if self.leave_breakpoint()? && self.data_was_used()? {
            // The instruction at the breakpoint did it. The next look at the
            // core finds it.
            return Ok(());
        }
        self.core.run()
    }

    /// Whether the last single instruction used a watched variable.
    pub(crate) fn data_was_used(&mut self) -> Result<bool> {
        Ok(!self.watched.is_empty() && self.core.poll()? == Some(Halt::Watchpoint))
    }

    /// The core would stop again at once at the breakpoint where it stands.
    /// Returns whether there was one.
    fn leave_breakpoint(&mut self) -> Result<bool> {
        let pc = self.core.pc()?;
        if !self.set.contains(&pc) && !self.temporary.contains(&pc) && !self.traps.contains(&pc) {
            return Ok(false);
        }
        self.core.probe.clear_breakpoint(pc)?;
        let sleep = sleep_length(self.core.architecture, self.core.word_at(pc)?);
        let result = if let Some(length) = sleep {
            self.pass_sleep(pc + length)
        } else {
            self.core.step()
        };
        self.core.probe.set_breakpoint(pc)?;
        result.map(|()| true)
    }

    /// A single step never ends at an instruction that waits for an interrupt,
    /// because steps do not enter interrupts.
    fn pass_sleep(&mut self, next: u32) -> Result<()> {
        let known = self.set.contains(&next) || self.temporary.contains(&next);
        if !known {
            self.core.probe.set_breakpoint(next)?;
        }
        self.core.run()?;
        let begin = Instant::now();
        while self.core.poll()?.is_none() && begin.elapsed() < WAKE_UP {
            std::thread::sleep(Duration::from_millis(1));
        }
        if !known {
            self.core.probe.clear_breakpoint(next)?;
        }
        Ok(())
    }

    pub fn halt(&mut self, program: &Program) -> Result<()> {
        if self.state.is_halted() {
            return Ok(());
        }
        self.core.halt()?;
        self.goal = None;
        self.clear_temporary()?;
        self.stopped(program, Reason::Request)
    }

    /// Finds out the real state after something went wrong.
    pub fn recover(&mut self, program: &Program) {
        self.goal = None;
        self.core.halt().ok();
        self.clear_temporary().ok();
        self.look(program, Reason::Request).ok();
    }

    /// Starts the program again and waits before its first instruction.
    pub fn reset(&mut self, program: &Program) -> Result<()> {
        self.goal = None;
        self.hits.clear();
        self.core.probe.reset_and_halt()?;
        self.core.moved(true);
        self.clear_temporary()?;
        self.stopped(program, Reason::Start)
    }

    /// Looks whether the core has halted by itself. Returns true if the state
    /// has changed.
    pub fn poll(&mut self, program: &Program) -> Result<bool> {
        if self.goal.as_ref().is_some_and(|goal| !goal.waits()) {
            return self.advance(program);
        }
        if self.state != State::Running {
            return Ok(false);
        }
        let Some(halt) = self.core.poll()? else {
            return Ok(false);
        };
        self.core_halted(program, halt)
    }

    fn core_halted(&mut self, program: &Program, halt: Halt) -> Result<bool> {
        let pc = self.core.pc()?;
        let temporary = self.goal.is_some() && self.temporary.contains(&pc);
        let stops = match halt {
            // The start of the program fills all variables. That is no news.
            Halt::Watchpoint if matches!(&self.goal, Some(goal) if goal.is_start()) => false,
            Halt::Watchpoint => self.stops_for_data(program)?,
            Halt::Breakpoint if self.marks.contains_key(&pc) => self.stops_at(program, pc),
            Halt::Breakpoint => !temporary,
            Halt::Request | Halt::Fault => true,
        };
        if temporary && halt == Halt::Breakpoint {
            return self.arrived(program, stops);
        }
        if !stops {
            self.passed = Some(Instant::now());
            self.resume(program)?;
            return Ok(false);
        }
        if self.goal.is_some() {
            // Something else was faster, for example a breakpoint in an
            // interrupt. The user wants to see that.
            self.goal = None;
            self.clear_temporary()?;
        }
        self.stopped(program, halt.into())?;
        Ok(true)
    }

    /// Describes where the core stands.
    pub(crate) fn stopped(&mut self, program: &Program, reason: Reason) -> Result<()> {
        self.frames = None;
        let pc = self.core.pc()?;
        let mut explanation =
            fault::explain(&mut self.core, self.traps.contains(&pc)).unwrap_or_default();
        let faulty = !explanation.is_empty();
        explanation.append(&mut self.explanation);
        let frame = self.frames(program)?.first();
        let (address, function, location) = match frame {
            Some(frame) => {
                let place = (Some(frame.function.clone()), frame.location.clone());
                (frame.address, place.0, place.1)
            }
            None => (pc, None, None),
        };
        self.state = State::Halted(Stop {
            reason: if !faulty || reason != Reason::Breakpoint {
                reason
            } else {
                Reason::Fault
            },
            address,
            function,
            location,
            explanation,
        });
        Ok(())
    }

    /// The active functions. The core must be halted.
    pub fn frames(&mut self, program: &Program) -> Result<&[symbols::Frame]> {
        if self.frames.is_none() {
            let pc = self.core.pc()?;
            let frames = if self.traps.contains(&pc) {
                program.unwind(&mut fault::Crashed::new(&mut self.core))
            } else {
                program.unwind(&mut self.core)
            };
            self.frames = Some(frames);
        }
        Ok(self.frames.as_deref().unwrap_or_default())
    }

    /// The function that the user looks at. `None` while the program runs,
    /// when only variables with a fixed place can be seen.
    pub fn frame(&mut self, program: &Program, index: usize) -> Result<Option<symbols::Frame>> {
        if !self.state.is_halted() {
            return Ok(None);
        }
        let frames = self.frames(program)?;
        match frames.get(index) {
            Some(frame) => Ok(Some(frame.clone())),
            None if index == 0 => Ok(None),
            None => error("this function is not active any more"),
        }
    }

    /// The registers or the memory were changed by the user.
    pub fn changed(&mut self) {
        self.frames = None;
    }

    pub fn stack(&mut self, program: &Program) -> Result<Vec<Frame>> {
        self.need_halt()?;
        let frames = self.frames(program)?;
        let frames = frames.iter().map(|frame| Frame {
            function: frame.function.clone(),
            address: frame.address,
            location: frame.location.clone(),
        });
        Ok(frames.collect())
    }

    pub fn stack_use(&mut self, program: &Program, quick: bool) -> Result<StackUse> {
        let halted = self.state.is_halted();
        let painted = self.painted.filter(|_| !quick);
        stack::look(program, &mut self.core, halted, painted)
    }

    pub fn measure_stack(&mut self, program: &Program) -> Result<StackUse> {
        self.need_halt()?;
        self.painted = Some(stack::paint(program, &mut self.core)?);
        self.stack_use(program, false)
    }

    pub fn registers(&mut self) -> Result<Vec<api::RegisterValue>> {
        self.need_halt()?;
        /// Describes the floating point unit. Zero if there is none.
        const MVFR0: u32 = 0xE000_EF40;
        let core = self.core.architecture;
        let floats =
            core == Architecture::Arm && self.core.word(MVFR0).is_ok_and(|value| value != 0);
        let count = if floats { 32 } else { 0 };
        let mut values = Vec::new();
        for register in core
            .registers()
            .into_iter()
            .chain((0..count).map(Register::float))
        {
            values.push(api::RegisterValue {
                name: register.name(),
                value: self.core.read(register)?,
            });
        }
        Ok(values)
    }

    /// New text from the program.
    pub fn log(&mut self) -> Result<Vec<(u32, String)>> {
        match &self.rtt {
            Some(rtt) => rtt.receive(&mut self.core),
            None => Ok(Vec::new()),
        }
    }

    pub fn send_log(&mut self, text: &str) -> Result<()> {
        let rtt = self.rtt.as_ref();
        let rtt = rtt.ok_or_else(|| Error("the program does not use RTT".into()))?;
        rtt.send(&mut self.core, text)
    }
}
