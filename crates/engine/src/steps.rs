//! Steps through the source: over, into and out of functions.
//!
//! A step runs single instructions until the next line starts. Called functions
//! run at full speed, up to a breakpoint at their return. A step can take
//! long, so it goes forward in short parts, and the user can halt it.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use api::{Location, Reason, State, StepKind};
use symbols::Program;

use crate::{
    Result,
    arch::{call_length, sleep_length},
    core::Core,
    error,
    session::Session,
};

/// How long a part of a step may keep others waiting.
const PART: Duration = Duration::from_millis(20);
/// After so many instructions on one line it is a loop, which runs at full
/// speed until it ends.
const LOOP: u32 = 200;

/// What the running core works for.
#[derive(Clone, Debug)]
pub(crate) enum Goal {
    /// To a breakpoint that is used once. The stack pointer must be at least
    /// `stack` there, or it is a deeper call of the same function.
    Place {
        stack: u32,
        reason: Reason,
    },
    Line(LineStep),
}

#[derive(Clone, Debug)]
pub(crate) struct LineStep {
    kind: StepKind,
    line: Option<Location>,
    /// Start of the function.
    function: Option<u32>,
    /// How many inlined functions the user was in.
    depth: usize,
    /// Where the function returns to.
    caller: Option<u32>,
    stack: u32,
    count: u32,
    /// The core runs to a temporary breakpoint.
    waits: Option<Wait>,
    /// The core has come to a new place that was not looked at yet.
    moved: bool,
}

#[derive(Clone, Copy, Debug)]
struct Wait {
    stack: u32,
    /// The step ends there.
    last: bool,
}

impl Goal {
    /// The core runs, so there is nothing to do but to wait.
    pub fn waits(&self) -> bool {
        match self {
            Self::Place { .. } => true,
            Self::Line(step) => step.waits.is_some(),
        }
    }

    /// The way from the reset to `main`.
    pub fn is_start(&self) -> bool {
        matches!(
            self,
            Self::Place {
                reason: Reason::Start,
                ..
            }
        )
    }
}

impl Core {
    /// The instruction at an address, which can be at the end of a memory.
    pub fn word_at(&mut self, address: u32) -> Result<u32> {
        let mut data = [0; 4];
        if self.probe.read_memory(address, &mut data).is_err() {
            self.probe.read_memory(address, &mut data[..2])?;
        }
        Ok(u32::from_le_bytes(data))
    }
}

impl Session {
    /// Starts a step. It can be complete when this returns.
    pub fn step(&mut self, program: &Program, kind: StepKind) -> Result<()> {
        self.need_halt()?;
        match kind {
            StepKind::Instruction => self.step_instruction(program),
            StepKind::Out => self.step_out(program),
            StepKind::Over | StepKind::Into => {
                let pc = self.core.pc()?;
                let hidden = self.hidden_at(pc);
                if program.location(pc).is_none() {
                    return self.step_instruction(program);
                }
                if kind == StepKind::Into && hidden > 0 {
                    // The core is there already.
                    return self.stopped_in(program, Reason::Step, hidden - 1);
                }
                self.step_lines(program, kind)
            }
        }
    }

    fn step_lines(&mut self, program: &Program, kind: StepKind) -> Result<()> {
        let pc = self.core.pc()?;
        let hidden = self.hidden_at(pc);
        let step = LineStep {
            kind,
            line: program.outer_location(pc, hidden),
            function: program.function_range(pc).map(|range| range.start),
            depth: program.inline_depth(pc).saturating_sub(hidden),
            caller: self.caller(program)?,
            stack: self.core.sp()?,
            count: 0,
            waits: None,
            moved: false,
        };
        self.goal = Some(Goal::Line(step));
        self.remember_contents(program);
        self.advance(program)?;
        Ok(())
    }

    fn step_instruction(&mut self, program: &Program) -> Result<()> {
        let pc = self.core.pc()?;
        if let Some(length) = sleep_length(self.core.architecture, self.core.word_at(pc)?) {
            return self.run_to_address(program, pc + length, 0, Reason::Step);
        }
        self.remember_contents(program);
        self.single_step()?;
        let used = self.data_was_used()? && self.stops_for_data(program)?;
        let reason = if used {
            Reason::Watchpoint
        } else {
            Reason::Step
        };
        self.stopped(program, reason)
    }

    fn single_step(&mut self) -> Result<()> {
        self.judged = None;
        self.step_core()
    }

    fn step_out(&mut self, program: &Program) -> Result<()> {
        let pc = self.core.pc()?;
        if program.inline_depth(pc) > self.hidden_at(pc) {
            // No instruction returns from it.
            return self.step_lines(program, StepKind::Out);
        }
        let Some(caller) = self.caller(program)? else {
            return error("no function has called this one");
        };
        let stack = self.core.sp()?;
        self.run_to_address(program, caller, stack, Reason::Step)
    }

    /// The address where the function returns to.
    fn caller(&mut self, program: &Program) -> Result<Option<u32>> {
        let frames = self.frames(program)?;
        Ok(frames.iter().find(|f| !f.is_innermost()).map(|f| f.address))
    }

    pub fn run_to_line(&mut self, program: &Program, file: &Path, line: u32) -> Result<()> {
        self.need_halt()?;
        let Some(found) = program.resolve_line(file, line) else {
            return error("there is no code at this line");
        };
        self.run_to_address(program, found.addresses[0], 0, Reason::Step)
    }

    pub fn run_to_address(
        &mut self,
        program: &Program,
        address: u32,
        stack: u32,
        reason: Reason,
    ) -> Result<()> {
        self.set_temporary(address)?;
        self.goal = Some(Goal::Place { stack, reason });
        self.resume(program)?;
        self.state = State::Running;
        Ok(())
    }

    /// The core has halted at a temporary breakpoint. Returns true if the state
    /// for the user has changed. `stops` tells whether the user has a breakpoint
    /// there too.
    pub(crate) fn arrived(&mut self, program: &Program, stops: bool) -> Result<bool> {
        let stack = self.core.sp()?;
        let (wanted, last, reason) = match &self.goal {
            Some(Goal::Place { stack, reason }) => (*stack, true, *reason),
            Some(Goal::Line(LineStep {
                waits: Some(wait), ..
            })) => (wait.stack, wait.last, Reason::Step),
            _ => (0, true, Reason::Step),
        };
        if stack < wanted && !stops {
            self.resume(program)?;
            return Ok(false);
        }
        self.clear_temporary()?;
        if last {
            self.goal = None;
            self.stopped(program, reason)?;
            return Ok(true);
        }
        if let Some(Goal::Line(step)) = &mut self.goal {
            step.waits = None;
            step.moved = true;
        }
        self.advance(program)
    }

    /// Runs the next part of a step. Returns true if the state has changed.
    pub(crate) fn advance(&mut self, program: &Program) -> Result<bool> {
        let begin = Instant::now();
        let before = self.state.clone();
        let Some(Goal::Line(mut step)) = self.goal.take() else {
            return Ok(false);
        };
        loop {
            match self.next(program, &mut step)? {
                Next::Done(reason) => {
                    self.stopped(program, reason)?;
                    return Ok(true);
                }
                Next::Wait(wait, addresses) => {
                    for address in addresses {
                        self.set_temporary(address)?;
                    }
                    step.waits = Some(wait);
                    self.goal = Some(Goal::Line(step));
                    self.resume(program)?;
                    self.state = State::Running;
                    return Ok(before != self.state);
                }
                Next::Continue => {}
            }
            if begin.elapsed() > PART {
                self.goal = Some(Goal::Line(step));
                self.state = State::Running;
                return Ok(before != self.state);
            }
        }
    }

    /// Looks at a new place, or goes one instruction or one call further.
    fn next(&mut self, program: &Program, step: &mut LineStep) -> Result<Next> {
        if std::mem::take(&mut step.moved) {
            return self.judge(program, step);
        }
        let pc = self.core.pc()?;
        let instruction = self.core.word_at(pc)?;
        let stack = self.core.sp()?;
        let run_to = |addresses| Next::Wait(Wait { stack, last: false }, addresses);
        let core = self.core.architecture;
        if let Some(length) = sleep_length(core, instruction) {
            return Ok(run_to(vec![pc + length]));
        }
        if let Some(length) = call_length(core, instruction)
            && step.kind != StepKind::Into
        {
            return Ok(run_to(vec![pc + length]));
        }
        if step.count >= LOOP {
            step.count = 0;
            if let Some(addresses) = self.ends_of_loop(program, step, pc) {
                return Ok(run_to(addresses));
            }
        }
        self.single_step()?;
        if self.data_was_used()? && self.stops_for_data(program)? {
            return Ok(Next::Done(Reason::Watchpoint));
        }
        step.count += 1;
        step.moved = true;
        Ok(Next::Continue)
    }

    /// Decides whether a step ends here.
    fn judge(&mut self, program: &Program, step: &mut LineStep) -> Result<Next> {
        let pc = self.core.pc()?;
        if Some(pc) == step.caller {
            return Ok(Next::Done(Reason::Step));
        }
        if program.function_range(pc).map(|range| range.start) != step.function {
            return if self.core.sp()? > step.stack {
                Ok(Next::Done(Reason::Step))
            } else {
                self.entered(program, step, pc)
            };
        }
        let new_line = program.location(pc) != step.line;
        if new_line && self.has_breakpoint(pc) && self.stops_at(program, pc) {
            return Ok(Next::Done(Reason::Breakpoint));
        }
        let begins = program.inline_begins(pc);
        let depth = program.inline_depth(pc).saturating_sub(begins);
        if step.kind == StepKind::Out {
            return Ok(if depth < step.depth {
                Next::Done(Reason::Step)
            } else {
                Next::Continue
            });
        }
        // The next inlined function is not the one that it has left.
        step.depth = step.depth.min(depth);
        let deeper = step.kind == StepKind::Over && depth > step.depth;
        let starts = begins > 0 || program.starts_statement(pc);
        let new_line = program.outer_location(pc, begins) != step.line;
        Ok(if new_line && !deeper && starts {
            Next::Done(Reason::Step)
        } else {
            Next::Continue
        })
    }

    /// The core is in a function that was called.
    fn entered(&mut self, program: &Program, step: &LineStep, pc: u32) -> Result<Next> {
        let stack = self.core.sp()?;
        if step.kind == StepKind::Into
            && let Some(function) = program.function_range(pc)
            && program.location(pc).is_some()
        {
            let start = program.after_prologue(&function);
            if pc != function.start || start == pc {
                return Ok(Next::Done(Reason::Step));
            }
            // Its variables are ready after the first instructions.
            let wait = Wait {
                stack: 0,
                last: true,
            };
            return Ok(Next::Wait(wait, vec![start]));
        }
        // Without source there is nothing to see: run until it returns.
        self.changed();
        match self.caller(program)? {
            Some(caller) => Ok(Next::Wait(Wait { stack, last: false }, vec![caller])),
            None => Ok(Next::Done(Reason::Step)),
        }
    }

    /// Where a line that repeats itself ends: at the next line or at the return.
    /// `None` without enough free breakpoints.
    fn ends_of_loop(&self, program: &Program, step: &LineStep, pc: u32) -> Option<Vec<u32>> {
        let mut addresses = vec![program.next_line(pc)?];
        addresses.extend(step.caller);
        (self.free_slots() >= addresses.len()).then_some(addresses)
    }
}

enum Next {
    Done(Reason),
    Continue,
    /// Run to one of these addresses.
    Wait(Wait, Vec<u32>),
}
