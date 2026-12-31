//! Lets the program run, stops it, and tells where it stands: its functions,
//! threads, cores, stack and timing.

use api::{RunTo, StartAccesses, State, StepKind};
use project::stack::Needs;
use symbols::Program;

use super::Worker;
use crate::{Result, accesses, session::Session, timing::Wanted};

impl Worker {
    /// Does something that changes whether the core runs.
    pub(super) fn control(
        &mut self,
        action: impl FnOnce(&mut Session, &Program) -> Result<()>,
    ) -> Result<State> {
        let (session, program) = self.session()?;
        let result = action(session, program);
        if result.is_err() {
            // Whatever went wrong, show the real state.
            session.recover(program);
        }
        self.receive_log();
        self.tell_state();
        result.map(|()| self.state())
    }

    pub(super) fn step(&mut self, kind: StepKind) -> Result<State> {
        // Refused here, a running program goes on undisturbed.
        self.session()?.0.need_halt()?;
        self.control(|session, program| session.step(program, kind))
    }

    pub(super) fn run_to(&mut self, place: &RunTo) -> Result<State> {
        self.session()?.0.need_halt()?;
        self.control(|session, program| session.run_to_line(program, &place.file, place.line))
    }

    pub(super) fn reset(&mut self, halt: bool, exact: bool) -> Result<State> {
        self.control(|session, program| {
            session.reset(program, exact)?;
            if halt { Ok(()) } else { session.run(program) }
        })
    }

    /// What the program shows changes with the thread and the core.
    pub(super) fn show(
        &mut self,
        action: impl FnOnce(&mut Session, &Program) -> Result<()>,
    ) -> Result<State> {
        let (session, program) = self.session()?;
        let result = action(session, program);
        self.tell_state();
        result?;
        Ok(self.state())
    }

    pub(super) fn threads(&mut self) -> Result<api::Threads> {
        let image = &self.image;
        let read = || Needs::read(image).ok();
        let needs = self.needs.get_or_insert_with(read).take();
        let threads = self
            .session()
            .and_then(|(session, program)| session.threads(program, needs.as_ref()));
        self.needs = Some(needs);
        threads
    }

    pub(super) fn start_timing(&mut self, wanted: Wanted) -> Result<()> {
        let project = self.project()?;
        let (chip, clock) = (&project.target.chip, project.debug.core_clock_hz);
        let (session, program) = self.session()?;
        session.start_timing(program, chip, clock, wanted)
    }

    pub(super) fn start_accesses(&mut self, wanted: &StartAccesses) -> Result<()> {
        let (_, program) = self.session()?;
        let variables = accesses::variables(program, &wanted.expressions, wanted.access)?;
        self.start_timing(Wanted::Accesses(variables))
    }

    pub(super) fn start_timeline(&mut self, expressions: &[String]) -> Result<()> {
        let (session, program) = self.session()?;
        let wanted = session.timeline_wanted(program, expressions)?;
        self.start_timing(wanted)
    }

    pub(super) fn stop_timing(&mut self) -> Result<()> {
        for (channel, text) in self.session()?.0.stop_timing()? {
            self.tell(&api::Event::Log(api::Log { channel, text }));
        }
        Ok(())
    }

    /// The session with all that has arrived until now.
    pub(super) fn up_to_date(&mut self) -> Result<(&mut Session, &Program)> {
        self.receive_log();
        self.session()
    }
}
