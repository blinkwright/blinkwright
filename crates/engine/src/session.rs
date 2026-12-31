//! A connected chip: halting, running and reading its state.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    mem,
    ops::Range,
    path::PathBuf,
    time::{Duration, Instant},
};

use api::{
    Access, AccessLog, Connection, Frame, GetTimeline, Halt, Printed, Reason, StackUse, State,
    Stop, ThreadState, Threads, Timeline, Timing,
};
use probe::{Architecture, Register, WatchpointLimits, external::is_outside, target};
use project::Project;
use symbols::{Program, register};

use crate::{
    Error, Result, accesses,
    arch::sleep_length,
    breakpoints::Watched,
    core::{Core, from_dwarf},
    error, fault, heap, memory,
    open::Opened,
    rtt::Rtt,
    rules::{Content, Hits, Mark},
    semihosting::Asked,
    stack::{self, Painted},
    steps::Goal,
    threads::{self, List},
    timing::{Counts, Receiver, Wanted},
};

/// Time for a program that sleeps to wake up, see [`Session::leave_breakpoint`].
const WAKE_UP: Duration = Duration::from_millis(500);
/// How much of each part of the program is compared with the chip.
const COMPARED: usize = 2048;

pub(crate) struct Session {
    pub core: Core,
    // Drop after Core closes the driver.
    _lease: Option<crate::open::Lease>,
    pub connection: Connection,
    pub start: Instant,
    pub state: State,
    pub limit: usize,
    pub watch_limits: WatchpointLimits,
    /// Breakpoints of the user that are set on the chip.
    set: BTreeSet<u32>,
    /// Those that the probe did not set, and why.
    pub(crate) refused: BTreeMap<u32, String>,
    /// Breakpoints that were removed since the last look at the core, which can
    /// have halted at one just before.
    removed: BTreeSet<u32>,
    /// Why they are there.
    pub(crate) marks: BTreeMap<u32, Vec<Mark>>,
    /// Variables that the chip observes, and what they contained.
    pub(crate) watched: Vec<Watched>,
    pub(crate) contents: Vec<Option<Content>>,
    pub hits: Hits,
    /// Texts of breakpoints that nobody has seen yet.
    pub messages: Vec<Printed>,
    /// What the program printed through the debugger.
    pub(crate) printed: Vec<u8>,
    /// How far it has read what the debugger can do.
    pub(crate) features_read: usize,
    /// For the next stop.
    pub(crate) explanation: Vec<String>,
    /// The answer of the breakpoints where the core stands.
    pub(crate) judged: Option<(u32, bool)>,
    /// Where the core stands, and how many inlined functions that begin there
    /// the user does not see yet.
    pub(crate) hidden: (u32, usize),
    /// When the program last passed a breakpoint without stopping.
    pub(crate) passed: Option<Instant>,
    /// Breakpoints of a step, removed when the core halts.
    pub(crate) temporary: Vec<u32>,
    /// The core that makes the step.
    stepping_core: usize,
    /// What was known about the cores since they halted, for the way back.
    stops: BTreeMap<usize, Stop>,
    pub(crate) goal: Option<Goal>,
    /// Where the program goes after a fault. The chip stops there.
    traps: BTreeSet<u32>,
    /// The active functions, read once for each halt.
    frames: Option<Vec<symbols::Frame>>,
    /// Read once for each halt too.
    threads: Option<List>,
    /// Tasks can end, so the names are kept.
    task_names: HashMap<u32, String>,
    /// Another thread that the user looks at.
    selected: Option<Selected>,
    rtt: Option<Rtt>,
    /// The SWO pin, while it is used.
    receiver: Option<Receiver>,
    /// What was received until the pin was stopped.
    received: Option<Counts>,
    /// Where the use of the stack is measured.
    painted: Option<Painted>,
    /// Whether the user knows that the radio stops at a breakpoint.
    told_of_radio: bool,
    /// The program was started without the write buffer of the core.
    is_exact: bool,
}

/// A thread that waits, while the core belongs to another one.
struct Selected {
    id: u32,
    frames: Vec<symbols::Frame>,
    /// What the state was before.
    stop: Stop,
}

/// The programs of the chips with two equal cores begin behind their ROM.
const END_OF_ROM: u32 = 0x1000_0000;

impl Drop for Session {
    fn drop(&mut self) {
        if self.core.probe.is_connected() {
            self.stop_timing().ok();
            if self.is_exact {
                // The program goes on, at its usual speed.
                fault::write_at_once(&mut self.core, false).ok();
            }
        }
    }
}

impl Session {
    pub fn new(opened: Opened, project: &Project, program: &Program) -> Result<Self> {
        let is_saved = opened.saved.is_some();
        let chip = &project.target.chip;
        let bus = probe::sleep::bus_clock(chip).filter(|_| !is_saved);
        let control = probe::dbgmcu::debug_control(chip)
            .filter(|_| !is_saved && opened.id != crate::open::EMULATOR);
        let mut access = Core::new(opened.probe, bus, control);
        // Before the first read, also of what the chip is.
        access.keep_bus()?;
        let probe = &mut access.probe;
        probe.set_entry(program.entry());
        let (core, device) = match opened.saved {
            Some(known) => known,
            None => {
                let info = target::identify(probe.as_mut())?;
                (info.core.to_owned(), info.device.map(str::to_owned))
            }
        };
        let has_probe = ["jlink:", "stlink:"]
            .iter()
            .any(|kind| opened.id.starts_with(kind));
        // An ESP32 has only JTAG, and nobody chooses it.
        let interface = if opened.id.starts_with("esp:") {
            probe::Interface::Jtag
        } else {
            project.debug.interface
        };
        let connection = Connection {
            swo: has_probe && probe::swo::supports(&project.target.chip),
            probe: opened.id,
            description: match probe.version() {
                version if version.is_empty() => opened.name,
                version => format!("{}, {version}", opened.name),
            },
            interface,
            speed_khz: project.debug.speed_khz,
            voltage_mv: probe.target_voltage_mv()?,
            core,
            device,
            system: threads::system(program).map(str::to_owned),
            heap: heap::is_known(program),
            saved: is_saved,
            cores: probe.cores() as u32,
        };
        if connection.swo {
            // Only an attempt, because everything else works without it.
            probe::swo::stop_left_over(probe.as_mut()).ok();
        }
        let limit = probe.breakpoint_limit()?;
        let watch_limits = probe.watchpoint_limits()?;
        Ok(Self {
            _lease: opened.lease,
            core: access,
            connection,
            start: Instant::now(),
            state: State::Running,
            limit,
            watch_limits,
            set: BTreeSet::new(),
            refused: BTreeMap::new(),
            removed: BTreeSet::new(),
            marks: BTreeMap::new(),
            watched: Vec::new(),
            contents: Vec::new(),
            hits: Hits::new(),
            messages: Vec::new(),
            printed: Vec::new(),
            features_read: 0,
            explanation: Vec::new(),
            judged: None,
            hidden: (0, 0),
            passed: None,
            temporary: Vec::new(),
            stepping_core: 0,
            stops: BTreeMap::new(),
            goal: None,
            traps: BTreeSet::new(),
            frames: None,
            threads: None,
            task_names: HashMap::new(),
            selected: None,
            // Reading its text would have to change the memory.
            rtt: Rtt::new(program).filter(|_| !is_saved),
            receiver: None,
            received: None,
            painted: None,
            told_of_radio: false,
            is_exact: false,
        })
    }

    /// Writes the program. The core waits before its first instruction. `slots`
    /// are those of MCUboot. Returns whether an update in them was cancelled.
    pub fn program(&mut self, files: &[PathBuf], slots: &[Range<u32>]) -> Result<bool> {
        crate::options::check_protection(&mut *self.core.probe, Some(files))?;
        for file in files {
            self.core.probe.program(file)?;
        }
        // The emulator loads its files again at each reset.
        let cancelled = !slots.is_empty() && self.connection.probe != "emulator" && {
            let mut written = Vec::new();
            for file in files {
                written.extend(probe::image::parts(file)?);
            }
            crate::mcuboot::cancel(&mut *self.core.probe, slots, &written)?
        };
        self.forget_points();
        Ok(cancelled)
    }

    /// Some programs of manufacturers clear all breakpoints.
    pub fn forget_points(&mut self) {
        self.core.was_reset();
        self.set.clear();
        self.marks.clear();
        self.watched.clear();
        self.contents.clear();
        self.painted = None;
        self.traps.clear();
    }

    /// Stops the program when it crashes. Real Arm cores do that by themselves.
    pub fn catch_faults(&mut self, program: &Program) -> Result<()> {
        let handlers: &[&str] = match self.core.architecture {
            Architecture::RiscV => &["_panic_handler"],
            // The second is for faults that come as an interrupt.
            Architecture::Xtensa => &["xt_unhandled_exception", "panicHandler"],
            Architecture::Arm if self.core.probe.catches_faults() => return Ok(()),
            // The usual names, and those of Zephyr.
            Architecture::Arm => &[
                "HardFault_Handler",
                "MemManage_Handler",
                "BusFault_Handler",
                "UsageFault_Handler",
                "z_arm_hard_fault",
                "z_arm_mpu_fault",
                "z_arm_bus_fault",
                "z_arm_usage_fault",
            ],
        };
        if !self.traps.is_empty() {
            return Ok(());
        }
        for address in handlers.iter().filter_map(|name| program.symbol(name)) {
            if self.traps.insert(address) {
                self.core.probe.set_breakpoint(address)?;
            }
        }
        // An emulated Arm core has the limit of a real one, which needs none.
        if self.core.architecture != Architecture::Arm {
            let limit = self.core.probe.breakpoint_limit()?;
            self.limit = limit.saturating_sub(self.traps.len());
        }
        self.core.poll()?;
        Ok(())
    }

    /// Whether the chip has this program in its flash.
    pub fn has_program(&mut self, program: &Program) -> Result<bool> {
        // The chip shows memories outside of it only after the program has
        // switched them on.
        let sections = program.sections().iter();
        let checksum = memory::checksum(program);
        for (address, content) in sections.filter(|(address, _)| !is_outside(*address)) {
            let content = &content[..content.len().min(COMPARED)];
            let changes = memory::compare_section(&mut self.core, *address, content, checksum)?;
            if !changes.is_empty() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Looks at the state of the chip after connecting to it.
    /// A core without a program is locked up, but some probes say that it runs.
    /// Halted, it can tell why nothing happens.
    pub fn halt_without_program(&mut self) -> Result<()> {
        if self.core.poll()?.is_none() && fault::is_empty(&mut self.core).unwrap_or(false) {
            self.core.halt()?;
        }
        Ok(())
    }

    pub fn look(&mut self, program: &Program, reason: Reason) -> Result<()> {
        match self.core.poll()? {
            Some(_) => self.stopped(program, reason),
            None => {
                self.state = State::Running;
                Ok(())
            }
        }
    }

    /// What the probe refuses is in `refused` after that, and the others are set.
    pub fn set_breakpoints(&mut self, marks: BTreeMap<u32, Vec<Mark>>) -> Result<()> {
        let wanted: BTreeSet<u32> = marks.keys().copied().collect();
        self.marks = marks;
        let old: Vec<u32> = self.set.difference(&wanted).copied().collect();
        for address in old {
            if !self.temporary.contains(&address) {
                self.core.probe.clear_breakpoint(address)?;
            }
            self.set.remove(&address);
            self.removed.insert(address);
        }
        let new: Vec<u32> = wanted.difference(&self.set).copied().collect();
        self.refused.clear();
        for address in new {
            match self.core.probe.set_breakpoint(address) {
                Ok(()) => {
                    self.set.insert(address);
                }
                Err(error) => {
                    self.refused.insert(address, error.to_string());
                }
            }
        }
        // With some probes, a running core halts for a moment for this. It also
        // tells if the chip is lost.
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
        self.stepping_core = self.core.probe.shown_core();
        if !self.set.contains(&address) {
            self.core.probe.set_breakpoint_here(address)?;
        }
        self.temporary.push(address);
        Ok(())
    }

    pub(crate) fn clear_temporary(&mut self) -> Result<()> {
        for address in mem::take(&mut self.temporary) {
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
        self.changed();
        self.stops.clear();
        self.selected = None;
        self.judged = None;
        self.remember_contents(program);
        let core = self.core.probe.shown_core();
        let left = self.leave_breakpoint()?;
        if left && (self.data_was_used()? || core != self.core.probe.shown_core()) {
            // The instruction at the breakpoint did it, or another core stopped
            // meanwhile. The next look at the core finds it.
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
        if !self.halts_at(pc) {
            return Ok(false);
        }
        let Some(length) = sleep_length(self.core.architecture, self.core.word_at(pc)?) else {
            self.step_core()?;
            return Ok(true);
        };
        self.core.probe.clear_breakpoint(pc)?;
        let result = self.pass_sleep(pc + length);
        self.put_back(pc)?;
        result.map(|()| true)
    }

    fn halts_at(&self, address: u32) -> bool {
        self.set.contains(&address)
            || self.temporary.contains(&address)
            || self.traps.contains(&address)
    }

    /// Runs one instruction. With a breakpoint at it, the core would halt again
    /// before it. Only some probes take care of that themselves.
    pub(crate) fn step_core(&mut self) -> Result<()> {
        match self.answer_program()? {
            Asked::Nothing => {}
            Asked::Answered => return Ok(()),
            Asked::Exit(_) => return self.pass_request(),
        }
        let pc = self.core.pc()?;
        if !self.halts_at(pc) {
            return self.core.step();
        }
        self.core.probe.clear_breakpoint(pc)?;
        let result = self.core.step();
        self.put_back(pc)?;
        result
    }

    /// The breakpoint of a step belongs only to the core that makes it.
    fn put_back(&mut self, address: u32) -> Result<()> {
        if self.set.contains(&address) || self.traps.contains(&address) {
            self.core.probe.set_breakpoint(address)?;
        } else {
            self.core.probe.set_breakpoint_here(address)?;
        }
        Ok(())
    }

    /// A single step never ends at an instruction that waits for an interrupt,
    /// because steps do not enter interrupts.
    fn pass_sleep(&mut self, next: u32) -> Result<()> {
        let known = self.set.contains(&next) || self.temporary.contains(&next);
        if !known {
            self.core.probe.set_breakpoint_here(next)?;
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

    /// Starts the program again and waits before its first instruction. `exact`
    /// is explained at [`fault::write_at_once`].
    pub fn reset(&mut self, program: &Program, exact: bool) -> Result<()> {
        if exact && !fault::can_write_at_once(&mut self.core)? {
            return error(if fault::is_cortex_m3_or_m4(&mut self.core)? {
                "this chip lacks the setting that finds the exact line of a crash, as the \
                 emulated chip and the first Cortex-M3 do. Start the program again without this"
            } else {
                "this chip cannot look for the exact line of a crash, only one with a Cortex-M3 \
                 or M4 can. Start the program again without this"
            });
        }
        self.goal = None;
        self.hits.clear();
        self.stops.clear();
        self.core.probe.reset_and_halt()?;
        self.core.was_reset();
        self.is_exact = exact;
        if exact {
            fault::write_at_once(&mut self.core, true)?;
        }
        if let Some(receiver) = &mut self.receiver {
            receiver.begin(&mut self.core)?;
        }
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
        let halt = self.core.poll()?;
        let removed = mem::take(&mut self.removed);
        let Some(halt) = halt else {
            return Ok(false);
        };
        if halt == Halt::Breakpoint && self.goal.is_none() {
            let pc = self.core.pc()?;
            if removed.contains(&pc) && !self.marks.contains_key(&pc) {
                self.resume(program)?;
                return Ok(false);
            }
        }
        self.core_halted(program, halt)
    }

    fn core_halted(&mut self, program: &Program, halt: Halt) -> Result<bool> {
        let pc = self.core.pc()?;
        let core = self.core.probe.shown_core();
        let temporary =
            self.goal.is_some() && self.temporary.contains(&pc) && core == self.stepping_core;
        let is_known = self.marks.contains_key(&pc) || temporary;
        if halt == Halt::Breakpoint && !is_known {
            match self.answer_program()? {
                Asked::Nothing => {}
                Asked::Answered => {
                    self.passed = Some(Instant::now());
                    self.resume(program)?;
                    return Ok(false);
                }
                Asked::Exit(text) => self.explanation.push(text),
            }
        }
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

    /// Says once if the radio stopped, although the user wants to keep it.
    fn tell_of_radio(&mut self, explanation: &mut Vec<String>, reason: Reason) {
        // The way to `main` leads through code that has no monitor yet.
        if self.told_of_radio || matches!(reason, Reason::Start | Reason::Fault) {
            return;
        }
        if self.core.probe.stopped_interrupts().unwrap_or(false) {
            self.told_of_radio = true;
            explanation.push(crate::radio::STOPPED.into());
        }
    }

    /// Describes where the core stands.
    pub(crate) fn stopped(&mut self, program: &Program, reason: Reason) -> Result<()> {
        let pc = self.core.pc()?;
        let hidden = self.not_begun(program, pc, reason);
        self.stopped_in(program, reason, hidden)
    }

    /// The same without the innermost `hidden` inlined functions.
    pub(crate) fn stopped_in(
        &mut self,
        program: &Program,
        reason: Reason,
        hidden: usize,
    ) -> Result<()> {
        self.changed();
        self.selected = None;
        let pc = self.core.pc()?;
        self.hidden = (pc, hidden);
        let mut explanation =
            fault::explain(&mut self.core, self.traps.contains(&pc)).unwrap_or_default();
        let faulty = !explanation.is_empty();
        explanation.append(&mut self.explanation);
        if reason == Reason::Fault && explanation.is_empty() {
            explanation.extend(fault::place(self.frames(program)?));
        }
        self.tell_of_radio(&mut explanation, reason);
        let reason = match reason {
            Reason::Breakpoint if faulty => Reason::Fault,
            _ => reason,
        };
        // The other cores show the place of the crash as the first function.
        let has_handler = reason == Reason::Fault && self.core.architecture == Architecture::Arm;
        let frames = self.frames(program)?;
        let chosen = has_handler.then(|| fault::crashed(frames)).flatten();
        let chosen = chosen.unwrap_or(0);
        let frame = frames.get(chosen);
        let (address, function, location) = match frame {
            Some(frame) => {
                let place = (Some(frame.function.clone()), frame.location.clone());
                (frame.address, place.0, place.1)
            }
            None => (pc, None, None),
        };
        self.state = State::Halted(Stop {
            reason,
            address,
            function,
            location,
            core: self.shown_core(),
            explanation,
            frame: chosen,
            inexact: has_handler && fault::is_inexact(&mut self.core).unwrap_or(false),
            by: None,
        });
        Ok(())
    }

    /// `None` if there is only one, which nobody has to choose.
    fn shown_core(&self) -> Option<u32> {
        let probe = &self.core.probe;
        (probe.cores() > 1).then(|| probe.shown_core() as u32)
    }

    fn show_core(&mut self, index: usize) -> Result<()> {
        if index != self.core.probe.shown_core() {
            self.core.probe.show_core(index)?;
            self.core.moved(true);
            self.changed();
        }
        Ok(())
    }

    /// Where each core stands.
    pub fn cores(&mut self, program: &Program) -> Result<api::Cores> {
        self.need_halt()?;
        let shown = self.core.probe.shown_core();
        let mut cores = Vec::new();
        for index in 0..self.core.probe.cores() {
            self.show_core(index)?;
            cores.push(self.describe_core(program, index as u32));
        }
        self.show_core(shown)?;
        Ok(api::Cores {
            cores: cores.into_iter().collect::<Result<_>>()?,
            selected: shown as u32,
        })
    }

    fn describe_core(&mut self, program: &Program, index: u32) -> Result<api::Core> {
        let address = self.core.pc()?;
        let main = program.symbol("main").map(|address| address & !1);
        let main = main.and_then(|address| program.location(address));
        let folder = main.as_ref().and_then(|place| place.file.parent());
        let is_own = |frame: &symbols::Frame| {
            let file = frame.location.as_ref().map(|place| &place.file);
            folder.is_some_and(|folder| file.is_some_and(|file| file.starts_with(folder)))
        };
        let frames = self.frames(program)?;
        let frame = frames.iter().position(is_own).unwrap_or(0);
        let shown = frames.get(frame).cloned();
        Ok(api::Core {
            index,
            // The second core waits in the ROM of the chip.
            is_used: index == 0 || address >= END_OF_ROM,
            address,
            frame,
            function: shown.as_ref().map(|frame| frame.function.clone()),
            location: shown.and_then(|frame| frame.location),
        })
    }

    /// Looks at another core. All of them stay halted.
    pub fn select_core(&mut self, program: &Program, index: u32) -> Result<()> {
        self.need_halt()?;
        let (from, to) = (self.core.probe.shown_core(), index as usize);
        if from == to {
            return Ok(());
        }
        self.select_thread(program, None)?;
        let known = self.state.clone();
        self.show_core(to)?;
        if let State::Halted(stop) = known {
            self.stops.insert(from, stop);
        }
        match self.stops.remove(&to) {
            Some(stop) => self.state = State::Halted(stop),
            None => {
                let halt = self.core.poll()?.unwrap_or(Halt::Request);
                self.stopped(program, halt.into())?;
            }
        }
        Ok(())
    }

    /// The active functions of the core, which must be halted.
    pub fn frames(&mut self, program: &Program) -> Result<&[symbols::Frame]> {
        if self.frames.is_none() {
            let pc = self.core.pc()?;
            let is_arm = self.core.architecture == Architecture::Arm;
            let mut frames = if self.traps.contains(&pc) && !is_arm {
                program.unwind(&mut fault::Crashed::new(&mut self.core))
            } else {
                program.unwind(&mut self.core)
            };
            let hidden = self.hidden_at(pc).min(frames.len().saturating_sub(1));
            frames.drain(..hidden);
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
        let frames = self.seen_frames(program)?;
        match frames.get(index) {
            Some(frame) => Ok(Some(frame.clone())),
            None if index == 0 => Ok(None),
            None => error("this function is not active any more"),
        }
    }

    /// The functions of the thread that the user looks at.
    fn seen_frames(&mut self, program: &Program) -> Result<&[symbols::Frame]> {
        match self.selected {
            Some(ref selected) => Ok(&selected.frames),
            None => self.frames(program),
        }
    }

    /// The registers or the memory were changed by the user.
    pub fn changed(&mut self) {
        self.frames = None;
        self.threads = None;
    }

    pub fn looks_at_thread(&self) -> bool {
        self.selected.is_some()
    }

    pub fn threads(
        &mut self,
        program: &Program,
        needs: Option<&project::stack::Needs>,
    ) -> Result<Threads> {
        self.list_threads(program, true)?;
        if let (Some(list), Some(needs)) = (&mut self.threads, needs) {
            list.add_needs(needs);
        }
        let mut threads = self.list_threads(program, true)?.threads.clone();
        threads.selected = self.selected.as_ref().map(|selected| selected.id);
        Ok(threads)
    }

    pub fn objects(&mut self, program: &Program) -> Result<api::Objects> {
        self.need_halt()?;
        threads::objects(program, &mut self.core)
    }

    pub fn heap(&mut self, program: &Program) -> Result<api::Heaps> {
        self.need_halt()?;
        let mut threads = Vec::new();
        if threads::system(program).is_some()
            // Before the system starts there are none, and the heap is there.
            && let Ok(list) = self.list_threads(program, false)
        {
            threads.clone_from(&list.threads.threads);
        }
        heap::read(program, &threads, &mut self.core)
    }

    /// The highest use of the stacks takes longer to read than all the rest.
    fn list_threads(&mut self, program: &Program, with_highest: bool) -> Result<&List> {
        self.need_halt()?;
        let known = self.threads.as_ref();
        if known.is_none_or(|list| with_highest && !list.with_highest) {
            self.frames(program)?;
            let frames = self.frames.as_deref().unwrap_or_default();
            self.threads = Some(List::read(program, &mut self.core, frames, with_highest)?);
        }
        self.threads
            .as_ref()
            .ok_or_else(|| Error("there are no threads".into()))
    }

    /// Looks at another thread, or at the running one without an `id`.
    pub fn select_thread(&mut self, program: &Program, id: Option<u32>) -> Result<()> {
        self.need_halt()?;
        if let Some(selected) = self.selected.take() {
            self.state = State::Halted(selected.stop);
        }
        let Some(id) = id else {
            return Ok(());
        };
        let Some(thread) = self.list_threads(program, false)?.find(id).cloned() else {
            return error("this thread does not exist any more");
        };
        if thread.state == ThreadState::Running {
            // The core of the probe shows it already, if it is on that one.
            return match thread.core {
                Some(core) if thread.stack.is_some_and(|stack| stack.used.is_none()) => error(
                    format!("{} runs on core {core}, which is not visible", thread.name),
                ),
                _ => Ok(()),
            };
        }
        let frames = match &self.threads {
            Some(list) => list.frames(id, program, &mut self.core),
            None => Vec::new(),
        };
        let Some(first) = frames.first() else {
            return error(format!("the registers of {} cannot be found", thread.name));
        };
        if let State::Halted(stop) = &mut self.state {
            let own = stop.clone();
            stop.address = first.address;
            stop.function = Some(first.function.clone());
            stop.location = first.location.clone();
            stop.frame = 0;
            stop.inexact = false;
            self.selected = Some(Selected {
                id,
                frames,
                stop: own,
            });
        }
        Ok(())
    }

    pub fn stack(&mut self, program: &Program) -> Result<Vec<Frame>> {
        self.need_halt()?;
        let frames = self.seen_frames(program)?;
        let frames = frames.iter().map(|frame| Frame {
            function: frame.function.clone(),
            address: frame.address,
            location: frame.location.clone(),
        });
        Ok(frames.collect())
    }

    pub fn stack_use(&mut self, program: &Program, quick: bool) -> Result<StackUse> {
        let halted = self.state.is_halted();
        // Every thread has its own one. Interrupts use the stack of `main`.
        if halted && threads::system(program).is_some() {
            let seen = self.selected.as_ref().map(|selected| selected.id);
            if let Some(stack) = self.list_threads(program, !quick)?.stack_use(seen) {
                return Ok(stack);
            }
        }
        let painted = self.painted.filter(|_| !quick);
        stack::look(program, &mut self.core, halted, painted)
    }

    pub fn measure_stack(&mut self, program: &Program) -> Result<StackUse> {
        self.need_halt()?;
        // This is the stack of `main` and of the interrupts. Zephyr and FreeRTOS
        // of an ESP32 have filled those of their threads by themselves.
        let painted = if self.core.architecture == Architecture::Arm {
            stack::paint(program, &mut self.core).map(|painted| self.painted = Some(painted))
        } else {
            Ok(())
        };
        let stack = self.stack_use(program, false)?;
        if stack.thread.is_none() || stack.highest.is_none() {
            painted?;
        }
        Ok(stack)
    }

    pub fn registers(&mut self) -> Result<Vec<api::RegisterValue>> {
        self.need_halt()?;
        let core = self.core.architecture;
        let floats =
            core == Architecture::Arm && probe::cortex_m::has_floats(self.core.probe.as_mut());
        let count = if floats { 32 } else { 0 };
        let mut values = Vec::new();
        if let Some(first) = self.selected.as_ref().and_then(|one| one.frames.first()) {
            // Only a part of them is saved.
            let numbers = (0..register::D0).chain([register::OWN_PC]);
            let known = numbers.filter_map(|number| {
                let name = from_dwarf(core, number)?.name();
                let value = first.register(number)?;
                Some(api::RegisterValue { name, value })
            });
            return Ok(known.collect());
        }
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
    pub fn log(&mut self) -> Vec<(u32, String)> {
        let mut texts: Vec<_> = self
            .take_printed()
            .map(|text| (0, text))
            .into_iter()
            .collect();
        if let Some(rtt) = &mut self.rtt {
            // If that fails, the next look at the core does too, or the program
            // is in Stop and will tell the rest later.
            rtt.receive(&mut self.core, &mut texts).ok();
        }
        if let Some(receiver) = &mut self.receiver {
            texts.extend(receiver.receive(&mut self.core).unwrap_or_default());
        }
        texts
    }

    /// Receives the SWO pin, or begins to count anew.
    pub fn start_timing(
        &mut self,
        program: &Program,
        chip: &str,
        clock: u32,
        wanted: Wanted,
    ) -> Result<()> {
        if !self.connection.swo {
            return error(
                "the SWO pin needs a J-Link or ST-LINK, and a chip whose pin is known here: \
                 STM32F1 to F4, F7, G4, H5, L1, L4, L5, U5 and WB, nRF52832, nRF52833 and \
                 nRF52840",
            );
        }
        self.received = None;
        self.task_names.clear();
        if let Some(mut old) = self.receiver.take() {
            old.stop(&mut self.core)?;
        }
        let receiver = Receiver::start(&mut self.core, program, chip, clock, wanted)?;
        self.receiver = Some(receiver);
        Ok(())
    }

    /// Returns the text that was still on the way.
    pub fn stop_timing(&mut self) -> Result<Vec<(u32, String)>> {
        let Some(mut receiver) = self.receiver.take() else {
            return Ok(Vec::new());
        };
        let last = receiver.receive(&mut self.core);
        let result = receiver.stop(&mut self.core);
        self.received = Some(receiver.counts);
        result.and(last)
    }

    pub fn is_timing(&self) -> bool {
        self.receiver.is_some()
    }

    pub fn timing(&mut self, program: &Program) -> Timing {
        let active = self
            .receiver
            .as_ref()
            .is_some_and(Receiver::measures_timing);
        let receiver = self.receiver.as_ref().map(|receiver| &receiver.counts);
        match receiver.or(self.received.as_ref()) {
            Some(counts) => counts.report(program, &mut self.core, active),
            None => Timing::default(),
        }
    }

    pub fn timeline(&mut self, program: &Program, wanted: &GetTimeline) -> Timeline {
        let receiver = self.receiver.as_ref().map(|receiver| &receiver.counts);
        let active = receiver.is_some();
        let counts = receiver.or(self.received.as_ref());
        let view = counts
            .and_then(|counts| counts.view(program, &mut self.core, &mut self.task_names, wanted));
        view.map_or_else(Timeline::default, |view| Timeline { active, ..view })
    }

    /// What the timeline records: some variables of the user, and the task that
    /// runs if the program has an operating system.
    pub fn timeline_wanted(&mut self, program: &Program, variables: &[String]) -> Result<Wanted> {
        let written = |names: &[String]| accesses::variables(program, names, Access::Write);
        // These cores cannot record variables yet, but the rest works.
        let current = threads::current(program).filter(|_| !self.core.is_mainline_v8());
        let task = current
            .map(|name| written(&[name.to_owned()]))
            .transpose()?;
        Ok(Wanted::Timeline {
            variables: if variables.is_empty() {
                Vec::new()
            } else {
                written(variables)?
            },
            task: task.and_then(|mut task| task.pop()),
        })
    }

    /// `None` if none were recorded.
    pub fn accesses(&self, program: &Program, most: usize) -> Option<AccessLog> {
        let receiver = self.receiver.as_ref().map(|receiver| &receiver.counts);
        let active = receiver.is_some();
        let counts = receiver.or(self.received.as_ref())?;
        counts.accesses(program, active, most)
    }

    pub fn send_log(&mut self, text: &str) -> Result<()> {
        let rtt = self.rtt.as_ref();
        let rtt = rtt.ok_or_else(|| Error("the program does not use RTT".into()))?;
        rtt.send(&mut self.core, text)
    }
}
