//! The connection to the engine, and everything the engine has told.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use api::{
    Actor, Assign, BuildReport, CloseSerial, Connect, Connection, Core, Cores, Disconnect,
    Evaluate, Event, Failure, Format, Frame, GetCores, GetLocals, GetRegisters, GetStack,
    GetStackUse, GetStatus, Introduce, ListBreakpoints, ListWatchpoints, MeasureStack, OpenSerial,
    OpenState, Pause, Reason, RegisterValue, Request, Reset, ResetSerial, Run, RunBuild, RunTo,
    Samples, SaveState, SelectCore, SelectThread, SendLog, SendSerial, SerialState, SetBreakpoints,
    SetWatch, SetWatchpoints, StackUse, State, Step, StepKind, Stop, Watched, WriteProgram,
};
use client::Client;
use futures_channel::{mpsc, oneshot};
use gpui_kit::*;

use super::{text::Text, traces::Traces, tree::Tree};
use crate::{breakpoints::Breakpoints, problems::Built, project_file::ProjectFile};

/// Wanted samples per second. The probe decides what is possible.
const WATCH_RATE: u32 = 1000;
/// A step that takes longer looks like a running program.
const LONG_STEP: Duration = Duration::from_millis(150);
/// The window closes after this time even if the engine does not answer.
const GOODBYE: Duration = Duration::from_secs(2);

pub enum SessionEvent {
    Failed(String),
    /// The chip lets no debugger in before it is erased.
    Locked,
    /// The program stands still at a new place, or the user chose another
    /// active function.
    Place,
    Built(BuildReport),
    /// The program was written without debugging.
    Written,
}

type Action = Box<dyn FnOnce(&mut Session, &Client, &mut Context<Session>)>;

#[derive(Default)]
enum Engine {
    #[default]
    Off,
    /// With everything that waits for it.
    Starting(Vec<Action>),
    On(Client),
}

pub struct Session {
    project: Entity<ProjectFile>,
    breakpoints: Entity<Breakpoints>,
    folder: Option<PathBuf>,
    engine: Engine,
    events: Task<()>,
    state: State,
    connection: Option<Connection>,
    connected_at: Option<Instant>,
    building: bool,
    /// Somebody else builds, or this window did before it was closed.
    other_build: bool,
    /// Writes the program without debugging.
    writing: bool,
    serial: SerialState,
    /// Why the port did not open, if the user knows it already.
    told_serial: Option<String>,
    /// How many answers about opening the port are still on their way.
    opening_serial: usize,
    /// How far the update of a device is, or was at the end.
    updating: Option<api::UpdateProgress>,
    last_build: Option<BuildReport>,
    /// Its problems, which follow their lines.
    problems: Built,
    /// A step or a similar action is on its way, and the old values stay
    /// visible to avoid flicker.
    moving: bool,
    /// Counts changes of the state, to recognize late timers.
    changes: usize,
    /// The number of this window among the clients of the engine.
    own_number: Option<u64>,

    /// Active functions, innermost first.
    pub frames: Vec<Frame>,
    /// Where each core stands, if several are debugged together.
    cores: Option<Cores>,
    /// The one that was shown at the last stop.
    last_core: Option<u32>,
    frame: usize,
    /// The function to show at the next stop, if not the innermost one.
    next_frame: Option<usize>,
    pub registers: Vec<RegisterValue>,
    /// Values at the last stop.
    pub old_registers: HashMap<String, u32>,
    /// Unknown if the program does not say where its stack is.
    pub stack_use: Option<StackUse>,
    /// What the chip has for breakpoints, while it is connected.
    pub slots: Option<api::Slots>,
    pub watch: Tree,
    pub locals: Tree,
    format: Format,
    /// What the engine follows now.
    sent_watch: Vec<String>,
    pub rate: f32,
    pub traces: Traces,
    pub log: Text,
    pub output: Text,
    pub serial_text: Text,
    /// Breakpoints that the engine knows, as a number of their changes.
    sent_breakpoints: usize,
}

impl EventEmitter<SessionEvent> for Session {}

impl Session {
    pub fn new(
        project: Entity<ProjectFile>,
        breakpoints: Entity<Breakpoints>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&project, |this, _, cx| this.project_changed(cx))
            .detach();
        cx.observe(&breakpoints, |this, _, cx| this.send_breakpoints(cx))
            .detach();
        Self {
            project,
            breakpoints,
            folder: None,
            engine: Engine::Off,
            events: Task::ready(()),
            state: State::Disconnected,
            connection: None,
            connected_at: None,
            building: false,
            other_build: false,
            writing: false,
            serial: SerialState::default(),
            told_serial: None,
            opening_serial: 0,
            updating: None,
            last_build: None,
            problems: Built::default(),
            moving: false,
            changes: 0,
            own_number: None,
            frames: Vec::new(),
            cores: None,
            last_core: None,
            frame: 0,
            next_frame: None,
            registers: Vec::new(),
            old_registers: HashMap::new(),
            stack_use: None,
            slots: None,
            watch: Tree::default(),
            locals: Tree::default(),
            format: Format::Automatic,
            sent_watch: Vec::new(),
            rate: 0.0,
            traces: Traces::default(),
            log: Text::new(),
            output: Text::new(),
            serial_text: Text::new(),
            sent_breakpoints: 0,
        }
    }

    pub fn project(&self) -> &Entity<ProjectFile> {
        &self.project
    }

    pub fn breakpoints(&self) -> &Entity<Breakpoints> {
        &self.breakpoints
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// The program runs, or stands still under the eyes of the debugger.
    pub fn is_connected(&self) -> bool {
        matches!(self.state, State::Running | State::Halted(_))
    }

    pub fn stop(&self) -> Option<&Stop> {
        match &self.state {
            State::Halted(stop) => Some(stop),
            _ => None,
        }
    }

    /// Somebody else who halted, stepped or started the program.
    pub fn stopped_by(&self) -> Option<&str> {
        let by = self.stop()?.by.as_ref()?;
        self.is_other(by).then_some(by.name.as_str())
    }

    /// False as long as this window does not know its own number.
    fn is_other(&self, actor: &Actor) -> bool {
        self.own_number.is_some_and(|own| own != actor.client)
    }

    pub fn connection(&self) -> Option<&Connection> {
        self.connection.as_ref()
    }

    /// Building or connecting, so nothing else can start.
    pub fn is_busy(&self) -> bool {
        self.is_building() || self.writing || matches!(self.state, State::Busy { .. })
    }

    pub fn is_building(&self) -> bool {
        self.building || self.other_build
    }

    #[cfg(test)]
    pub fn show_build(&mut self, report: BuildReport, cx: &mut Context<Self>) {
        self.remember_build(&report);
        cx.emit(SessionEvent::Built(report));
    }

    /// As if the program stood there.
    #[cfg(test)]
    pub fn show_stop(&mut self, place: api::Location, cx: &mut Context<Self>) {
        self.state = State::Halted(api::Stop {
            reason: api::Reason::Breakpoint,
            address: 0,
            function: None,
            location: Some(place),
            core: None,
            explanation: Vec::new(),
            frame: 0,
            inexact: false,
            by: None,
        });
        cx.notify();
    }

    pub fn last_build(&self) -> Option<&BuildReport> {
        self.last_build.as_ref()
    }

    fn remember_build(&mut self, report: &BuildReport) {
        self.problems = Built::new(&report.problems);
        self.last_build = Some(report.clone());
    }

    /// Of the last build, in the text as it is now.
    pub fn problems(&self) -> &Built {
        &self.problems
    }

    pub fn text_changed(&mut self, path: &Path, text: &str, cx: &mut Context<Self>) {
        self.problems.follow(path, text);
        cx.notify();
    }

    pub fn frame(&self) -> usize {
        self.frame
    }

    /// Where the chosen function is now.
    pub fn place(&self) -> Option<&api::Location> {
        let stop = self.stop()?;
        if self.frame == stop.frame {
            // Known before the list of active functions arrives.
            return stop.location.as_ref();
        }
        self.frames.get(self.frame)?.location.as_ref()
    }

    // The engine

    /// The project file or the folder has changed.
    fn project_changed(&mut self, cx: &mut Context<Self>) {
        let project = self.project.read(cx);
        let (folder, exists) = (project.folder().map(Path::to_owned), project.exists());
        self.watch.roots = project.get().debug.watch.clone();
        if folder != self.folder {
            self.close();
            self.folder = folder;
            self.lost();
            self.last_build = None;
            self.problems = Built::default();
            self.building = false;
            self.other_build = false;
            self.writing = false;
            self.serial = SerialState::default();
            self.opening_serial = 0;
            self.serial_text.clear();
            self.log.clear();
            self.output.clear();
        }
        // Other folders get an engine only when the user asks for something.
        if exists {
            self.ask(
                ListBreakpoints {},
                |this, result, cx| {
                    if let Ok(breakpoints) = result {
                        this.show_breakpoints(breakpoints, cx);
                    }
                },
                cx,
            );
        }
        self.send_watch(cx);
        cx.notify();
    }

    fn start_engine(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let (sender, mut receiver) = mpsc::unbounded();
        let connecting = cx.background_executor().spawn(async move {
            connect(&folder, move |event| drop(sender.unbounded_send(event)))
        });
        // Replacing this task also ends the listening to an older engine.
        self.events = cx.spawn(async move |this, cx| {
            let client = connecting.await;
            let connected = this.update(cx, |this, cx| this.engine_started(client, cx));
            if !connected.unwrap_or(false) {
                return;
            }
            while let Ok(pending) = receiver.recv().await {
                let event = pending.take();
                let closed = event == Event::Closed;
                let result = this.update(cx, |this, cx| this.receive(event, cx));
                if result.is_err() || closed {
                    break;
                }
                crate::turns::others_first().await;
            }
        });
    }

    fn engine_started(&mut self, client: std::io::Result<Client>, cx: &mut Context<Self>) -> bool {
        let Engine::Starting(waiting) = std::mem::take(&mut self.engine) else {
            return false;
        };
        match client {
            Ok(client) => {
                self.engine = Engine::On(client.clone());
                self.sent_watch.clear();
                self.sent_breakpoints = 0;
                self.changes = 0;
                self.own_number = None;
                self.other_build = false;
                self.ask(
                    Introduce {
                        name: "the window".into(),
                        takes_breakpoints: false,
                    },
                    |this, result, cx| {
                        this.own_number = result.ok();
                        cx.notify();
                    },
                    cx,
                );
                // Another window or the command line can be debugging already.
                self.ask(
                    GetStatus {},
                    |this, result, cx| {
                        if let Ok(status) = result {
                            if status.building {
                                this.other_build = true;
                                let text = "A build that began earlier is still running.\n";
                                this.output.push_line(text, None);
                                cx.notify();
                            }
                            this.connected(status.connection, cx);
                            if this.changes == 0 && status.state != State::Disconnected {
                                this.state_changed(status.state, cx);
                            }
                        }
                    },
                    cx,
                );
                // Somebody can have set breakpoints from the command line.
                self.ask(
                    ListBreakpoints {},
                    |this, result, cx| {
                        let found = result.unwrap_or_default();
                        this.breakpoints.update(cx, |breakpoints, cx| {
                            if breakpoints.adopt(&found) {
                                cx.notify();
                            }
                        });
                    },
                    cx,
                );
                self.ask(
                    api::GetSlots {},
                    |this, result, cx| {
                        this.slots = result.unwrap_or_default();
                        cx.notify();
                    },
                    cx,
                );
                self.ask(
                    ListWatchpoints {},
                    |this, result, cx| {
                        let found = result.unwrap_or_default();
                        this.breakpoints.update(cx, |breakpoints, cx| {
                            let asked = breakpoints.is_remembered();
                            if breakpoints.adopt_variables(&found) || asked {
                                cx.notify();
                            }
                            breakpoints.settle();
                        });
                    },
                    cx,
                );
                self.send_breakpoints(cx);
                self.send_watch(cx);
                for action in waiting {
                    action(self, &client, cx);
                }
                true
            }
            Err(error) => {
                self.opening_serial = 0;
                self.building = false;
                let message = format!("Cannot reach the debug engine: {error}");
                cx.emit(SessionEvent::Failed(message));
                cx.notify();
                false
            }
        }
    }

    fn with_engine(&mut self, action: Action, cx: &mut Context<Self>) {
        match &mut self.engine {
            Engine::On(client) => {
                let client = client.clone();
                action(self, &client, cx);
            }
            Engine::Starting(waiting) => waiting.push(action),
            Engine::Off => {
                self.engine = Engine::Starting(vec![action]);
                self.start_engine(cx);
            }
        }
    }

    /// Sends a request, and starts the engine for it if necessary.
    pub fn ask<R: Request + 'static>(
        &mut self,
        request: R,
        then: impl FnOnce(&mut Self, Result<R::Reply, Failure>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) where
        R::Reply: Send + 'static,
    {
        let action: Action = Box::new(move |_, client, cx| {
            let (sender, receiver) = oneshot::channel();
            client.request(&request, move |result| drop(sender.send(result)));
            cx.spawn(async move |this, cx| {
                if let Ok(result) = receiver.await {
                    this.update(cx, |this, cx| then(this, result, cx)).ok();
                }
            })
            .detach();
        });
        self.with_engine(action, cx);
    }

    /// For requests whose result arrives as an event.
    fn tell<R: Request + 'static>(&mut self, request: R, cx: &mut Context<Self>)
    where
        R::Reply: Send + 'static,
    {
        self.ask(
            request,
            |this, result, cx| {
                if let Err(failure) = result {
                    this.failed(failure, cx);
                }
            },
            cx,
        );
    }

    fn failed(&mut self, failure: Failure, cx: &mut Context<Self>) {
        cx.emit(match failure.code {
            Failure::LOCKED => SessionEvent::Locked,
            _ => SessionEvent::Failed(sentence(&failure.message)),
        });
        cx.notify();
    }

    pub(crate) fn receive(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::State(state) => self.state_changed(state, cx),
            Event::Lost(why) => cx.emit(SessionEvent::Failed(sentence(&why))),
            Event::Breakpoints(breakpoints) => self.show_breakpoints(breakpoints, cx),
            Event::Watchpoints(watchpoints) => self.show_watchpoints(watchpoints, cx),
            Event::Slots(slots) => {
                self.slots = slots;
                cx.notify();
            }
            Event::Messages(messages) => {
                for message in messages {
                    let text = format!("{}\n", message.text);
                    self.log.push_line(&text, Some(message.time as f32));
                }
            }
            Event::Samples(samples) => self.sampled(samples, cx),
            Event::Log(log) => {
                let time = self.connected_at.map(|start| start.elapsed().as_secs_f32());
                self.log.push(&log.text, time);
            }
            Event::Serial(state) => {
                if state.problem.is_empty() {
                    self.told_serial = None;
                } else if self.opening_serial == 0
                    && self.told_serial.as_ref() != Some(&state.problem)
                {
                    self.serial_failed(&state.problem, cx);
                }
                self.serial = state;
            }
            Event::Updating(progress) => self.updating = Some(progress),
            Event::Received(output) => self.serial_text.push(&output.text, None),
            Event::Output(output) => self.output.push(&output.text, None),
            Event::Building => self.other_build = true,
            Event::Built(report) => {
                self.other_build = false;
                self.remember_build(&report);
                // A failure of somebody else must not move the user to another file.
                if report.success {
                    cx.emit(SessionEvent::Built(report));
                }
            }
            Event::Action(action) if self.is_other(&action.by) => {
                let line = format!("{} {}", action.by.name, action.what);
                self.output
                    .push_line(&format!("{}\n", sentence(&line)), None);
            }
            Event::Action(_) => {}
            Event::Dropped(count) => {
                let warning = format!("Skipped {count} events. Reduce the data rate.\n");
                self.output.push_line(&warning, None);
                if !self.log.is_empty() {
                    self.log.push_line(&warning, None);
                }
                if self.serial.port.is_some() {
                    self.serial_text.push_line(&warning, None);
                }
                self.traces.clear();
            }
            Event::Closed => {
                self.engine = Engine::Off;
                self.building = false;
                self.other_build = false;
                self.writing = false;
                self.serial = SerialState::default();
                self.opening_serial = 0;
                self.lost();
            }
        }
        cx.notify();
    }

    // State of the program

    /// Somebody else can have connected the chip, and the events do not tell
    /// which one it is.
    fn ask_for_connection(&mut self, cx: &mut Context<Self>) {
        self.ask(
            GetStatus {},
            |this, result, cx| {
                // It can have ended since then.
                if let Ok(status) = result
                    && this.is_connected()
                {
                    this.connected(status.connection, cx);
                }
            },
            cx,
        );
    }

    /// Only the events tell the state, because answers can arrive after newer
    /// events.
    fn connected(&mut self, connection: Option<Connection>, cx: &mut Context<Self>) {
        self.connection = connection;
        if self.connection.is_some() && self.connected_at.is_none() {
            self.connected_at = Some(Instant::now());
        }
        cx.notify();
    }

    fn state_changed(&mut self, state: State, cx: &mut Context<Self>) {
        self.changes += 1;
        if state.is_connected() && self.connection.is_none() {
            self.ask_for_connection(cx);
        }
        match state {
            State::Running if self.moving => {
                let change = self.changes;
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(LONG_STEP).await;
                    this.update(cx, |this, cx| {
                        if this.changes == change {
                            this.runs(cx);
                        }
                    })
                    .ok();
                })
                .detach();
                return;
            }
            State::Running => self.runs(cx),
            State::Halted(_) => {
                self.moving = false;
                self.state = state;
                self.halted(cx);
            }
            State::Busy { .. } => {
                self.lost();
                self.log.clear();
                self.state = state;
                cx.emit(SessionEvent::Place);
            }
            State::Disconnected => {
                self.lost();
                cx.emit(SessionEvent::Place);
            }
        }
        cx.notify();
    }

    fn runs(&mut self, cx: &mut Context<Self>) {
        self.moving = false;
        self.state = State::Running;
        self.watch.remember();
        self.locals.remember();
        self.locals.forget_values();
        self.locals.roots.clear();
        self.cores = None;
        self.frames.clear();
        self.frame = 0;
        cx.emit(SessionEvent::Place);
        cx.notify();
    }

    /// Reads what the user can see only while the program stands still.
    fn halted(&mut self, cx: &mut Context<Self>) {
        let chosen = self.next_frame.take();
        let first = self.stop().map_or(0, |stop| stop.frame);
        self.frame = chosen.unwrap_or(first);
        // Only the stack tells where another function stands.
        let is_outer = self.frame != first;
        self.ask(
            GetStack {},
            move |this, result, cx| {
                this.frames = result.unwrap_or_default();
                if is_outer {
                    cx.emit(SessionEvent::Place);
                }
                cx.notify();
            },
            cx,
        );
        let old = std::mem::take(&mut self.registers);
        if !old.is_empty() {
            let old = old
                .into_iter()
                .map(|register| (register.name, register.value));
            self.old_registers = old.collect();
        }
        let core = self.stop().and_then(|stop| stop.core);
        let is_other = std::mem::replace(&mut self.last_core, core) != core;
        if chosen.is_some() || is_other {
            // Those of another thread or core have not changed, they are others.
            self.old_registers.clear();
        }
        self.read_registers(cx);
        self.read_locals(cx);
        self.read_stack_use(cx);
        if core.is_some() {
            self.read_cores(cx);
        }
        if !is_outer {
            cx.emit(SessionEvent::Place);
        }
    }

    fn read_cores(&mut self, cx: &mut Context<Self>) {
        self.ask(
            GetCores {},
            |this, result, cx| {
                this.cores = result.ok();
                cx.notify();
            },
            cx,
        );
    }

    /// The cores, if the program uses more than one and stands still.
    pub fn cores(&self) -> Option<&Cores> {
        let shown = self.stop()?.core?;
        let cores = self.cores.as_ref()?;
        (cores.are_used() || shown > 0).then_some(cores)
    }

    fn read_registers(&mut self, cx: &mut Context<Self>) {
        self.ask(
            GetRegisters {},
            |this, result, cx| {
                this.registers = result.unwrap_or_default();
                cx.notify();
            },
            cx,
        );
    }

    fn read_stack_use(&mut self, cx: &mut Context<Self>) {
        // Steps must stay fast, and change the highest use rarely.
        let stepped = self.stop().is_some_and(|stop| stop.reason == Reason::Step);
        self.ask(
            GetStackUse { quick: stepped },
            move |this, result, cx| {
                let old = this.stack_use.take().and_then(|old| old.highest);
                this.stack_use = result.ok();
                if stepped && let Some(stack) = &mut this.stack_use {
                    stack.highest = old.max(stack.used).filter(|_| old.is_some());
                }
                cx.notify();
            },
            cx,
        );
    }

    /// Begins to watch the highest use of the stack.
    pub fn measure_stack(&mut self, cx: &mut Context<Self>) {
        self.ask(
            MeasureStack {},
            |this, result, cx| {
                match result {
                    Ok(stack) => this.stack_use = Some(stack),
                    Err(failure) => {
                        cx.emit(SessionEvent::Failed(sentence(&failure.message)));
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    fn read_locals(&mut self, cx: &mut Context<Self>) {
        let request = GetLocals {
            frame: self.frame,
            format: self.format,
        };
        self.ask(
            request,
            |this, result, cx| {
                // The program can run again already.
                if !this.state.is_halted() {
                    return;
                }
                this.locals.forget_values();
                let locals = result.unwrap_or_default();
                this.locals.roots = locals.iter().map(|local| local.name.clone()).collect();
                for local in locals {
                    this.locals.set(local.name, Watched::Value(local.value));
                }
                this.read_members(cx);
                cx.notify();
            },
            cx,
        );
    }

    /// Members of local variables that are open.
    fn read_members(&mut self, cx: &mut Context<Self>) {
        for expression in self.locals.missing() {
            let request = Evaluate {
                expression: expression.clone(),
                frame: self.frame,
                format: self.format,
            };
            self.ask(
                request,
                move |this, result, cx| {
                    let value = match result {
                        Ok(value) => Watched::Value(value),
                        Err(failure) => Watched::Error(failure.message),
                    };
                    let more =
                        matches!(&value, Watched::Value(value) if !value.children.is_empty());
                    this.locals.set(expression, value);
                    if more {
                        this.read_members(cx);
                    }
                    cx.notify();
                },
                cx,
            );
        }
    }

    /// Forgets everything about the chip.
    fn lost(&mut self) {
        self.moving = false;
        self.state = State::Disconnected;
        self.connection = None;
        self.connected_at = None;
        self.frames.clear();
        self.frame = 0;
        self.registers.clear();
        self.old_registers.clear();
        self.stack_use = None;
        self.locals.clear();
        self.watch.forget_values();
        self.traces.clear();
        self.rate = 0.0;
    }

    /// Looks at another thread, which changes the state too. `frame` is the
    /// function to show.
    pub fn choose_thread(&mut self, request: SelectThread, frame: usize, cx: &mut Context<Self>) {
        self.next_frame = Some(frame);
        self.ask(
            request,
            |this, result, cx| {
                // The state comes separately, before or after this answer.
                if let Err(failure) = result {
                    this.next_frame = None;
                    this.choose_frame(0, cx);
                    cx.emit(SessionEvent::Failed(sentence(&failure.message)));
                }
            },
            cx,
        );
    }

    /// Shows another core, or the function of the project in this one.
    pub fn choose_core(&mut self, core: &Core, cx: &mut Context<Self>) {
        if self.stop().and_then(|stop| stop.core) == Some(core.index) {
            return self.choose_frame(core.frame, cx);
        }
        self.next_frame = Some(core.frame);
        self.ask(
            SelectCore { index: core.index },
            |this, result, cx| {
                if let Err(failure) = result {
                    this.next_frame = None;
                    cx.emit(SessionEvent::Failed(sentence(&failure.message)));
                }
            },
            cx,
        );
    }

    pub fn choose_frame(&mut self, frame: usize, cx: &mut Context<Self>) {
        self.frame = frame;
        self.read_locals(cx);
        cx.emit(SessionEvent::Place);
        cx.notify();
    }

    // What the user can do

    pub fn cancel_build(&mut self, cx: &mut Context<Self>) {
        self.tell(api::CancelBuild { own_only: false }, cx);
    }

    /// Builds the project. `then` runs only after a success.
    pub fn build(
        &mut self,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.is_busy() || self.folder.is_none() {
            return;
        }
        self.building = true;
        self.output.clear();
        self.ask(
            RunBuild {},
            |this, result, cx| {
                this.building = false;
                match result {
                    Ok(report) => {
                        let success = report.success;
                        this.remember_build(&report);
                        cx.emit(SessionEvent::Built(report));
                        if success {
                            // Edits moved them without telling the engine.
                            this.sent_breakpoints = 0;
                            this.send_breakpoints(cx);
                            then(this, cx);
                        }
                    }
                    Err(failure) => this.failed(failure, cx),
                }
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    /// Builds if possible, writes the program to the chip and starts it.
    pub fn debug(&mut self, cx: &mut Context<Self>) {
        let builds = self.folder.as_ref().is_some_and(|folder| {
            project::build_command(folder, self.project.read(cx).get()).is_some()
        });
        let start = |this: &mut Self, cx: &mut Context<Self>| this.connect(true, cx);
        if builds {
            self.build(start, cx);
        } else {
            start(self, cx);
        }
    }

    pub fn is_esp(&self, cx: &App) -> bool {
        let folder = self.folder.as_deref();
        let chip = folder.map(|folder| self.project.read(cx).get().chip(folder));
        chip.is_some_and(|chip| project::esp_target(&chip).is_some())
    }

    pub fn is_writing(&self) -> bool {
        self.writing
    }

    pub fn updating(&self) -> Option<api::UpdateProgress> {
        self.updating
    }

    pub fn serial(&self) -> &SerialState {
        &self.serial
    }

    /// Writes the program to the chip and starts it, without debugging.
    pub fn write_program(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.writing = true;
        self.ask(
            WriteProgram {},
            |this, result, cx| {
                this.writing = false;
                match result {
                    Ok(()) => {
                        // A port that was open is open again already.
                        if this.serial.port.is_none() && this.is_esp(cx) {
                            this.serial_text.clear();
                            this.open_serial(cx);
                        }
                        cx.emit(SessionEvent::Written);
                    }
                    Err(failure) => this.failed(failure, cx),
                }
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    pub fn open_serial(&mut self, cx: &mut Context<Self>) {
        // The first lines of the program are the most interesting ones.
        self.ask_for_serial(self.is_esp(cx), cx);
    }

    fn ask_for_serial(&mut self, reset: bool, cx: &mut Context<Self>) {
        self.opening_serial += 1;
        let request = OpenSerial {
            port: String::new(),
            baud: None,
            format: None,
            reset,
        };
        self.ask(
            request,
            |this, result, cx| {
                this.opening_serial = this.opening_serial.saturating_sub(1);
                if let Err(failure) = result {
                    this.serial_failed(&failure.message, cx);
                }
            },
            cx,
        );
    }

    /// If a port does not open, the event and the answer tell it, in any order.
    /// If none could be chosen, only the answer does. So the event counts only
    /// if no answer is on its way, and if it does not repeat the last one.
    fn serial_failed(&mut self, why: &str, cx: &mut Context<Self>) {
        self.told_serial = Some(why.to_owned());
        cx.emit(SessionEvent::Failed(sentence(why)));
    }

    /// An open port takes other settings of the project only when it opens
    /// again. The program on the board just goes on.
    pub fn reopen_serial(&mut self, cx: &mut Context<Self>) {
        if self.serial.port.is_none() || self.writing {
            return;
        }
        self.ask_for_serial(false, cx);
    }

    pub fn close_serial(&mut self, cx: &mut Context<Self>) {
        self.tell(CloseSerial {}, cx);
    }

    pub fn reset_serial(&mut self, cx: &mut Context<Self>) {
        self.tell(ResetSerial {}, cx);
    }

    pub fn send_serial(&mut self, text: String, cx: &mut Context<Self>) {
        self.tell(SendSerial { text }, cx);
    }

    /// Without `write`, the program that is already on the chip continues.
    pub fn connect(&mut self, write: bool, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.state = State::Busy {
            action: "Connecting".into(),
            debugs: true,
        };
        self.ask(
            Connect { program: write },
            |this, result, cx| match result {
                Ok(status) => this.connected(status.connection, cx),
                Err(failure) => {
                    this.lost();
                    this.failed(failure, cx);
                }
            },
            cx,
        );
        cx.notify();
    }

    pub fn save_state(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        self.tell(SaveState { file }, cx);
    }

    /// Shows a saved state in place of the chip.
    pub fn open_state(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        self.ask(
            OpenState { file },
            |this, result, cx| match result {
                Ok(status) => this.connected(status.connection, cx),
                Err(failure) => this.failed(failure, cx),
            },
            cx,
        );
    }

    pub fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.tell(Disconnect {}, cx);
    }

    pub fn run(&mut self, cx: &mut Context<Self>) {
        self.tell(Run {}, cx);
    }

    pub fn halt(&mut self, cx: &mut Context<Self>) {
        self.tell(Pause {}, cx);
    }

    pub fn step(&mut self, kind: StepKind, cx: &mut Context<Self>) {
        // A key held down must not collect steps.
        if self.state.is_halted() && !self.moving {
            self.moves();
            self.tell(Step { kind }, cx);
        }
    }

    pub fn run_to(&mut self, file: PathBuf, line: u32, cx: &mut Context<Self>) {
        if self.state.is_halted() && !self.moving {
            self.moves();
            self.ask(
                RunTo { file, line },
                |this, result, cx| {
                    if let Err(failure) = result {
                        this.moving = false;
                        this.failed(failure, cx);
                    }
                },
                cx,
            );
        }
    }

    fn moves(&mut self) {
        self.moving = true;
        self.watch.remember();
        self.locals.remember();
    }

    /// Starts the program again and waits at its first instruction.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        let (halt, exact) = (true, false);
        self.tell(Reset { halt, exact }, cx);
    }

    /// Runs the program from its start, so that its next crash at a wrong write
    /// names its own line.
    pub fn find_exact_line(&mut self, cx: &mut Context<Self>) {
        let (halt, exact) = (false, true);
        self.tell(Reset { halt, exact }, cx);
    }

    /// Changes a variable, or a register such as `$r0`.
    pub fn assign(&mut self, expression: String, value: String, cx: &mut Context<Self>) {
        let request = Assign {
            expression,
            value,
            frame: self.frame,
        };
        self.ask(
            request,
            |this, result, cx| {
                if let Err(failure) = result {
                    this.failed(failure, cx);
                }
                if this.state.is_halted() {
                    this.read_registers(cx);
                    this.read_locals(cx);
                }
            },
            cx,
        );
    }

    /// Tells why the program did not get the text, if so.
    pub fn send_text(
        &mut self,
        text: String,
        then: impl FnOnce(Option<String>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let then = |_: &mut Self, result: Result<_, Failure>, cx: &mut Context<Self>| {
            then(result.err().map(|why| sentence(&why.message)), cx);
        };
        self.ask(SendLog { text }, then, cx);
    }

    /// Gives the chip back before the window closes.
    pub fn close(&mut self) {
        let Engine::On(client) = std::mem::take(&mut self.engine) else {
            return;
        };
        if self.connection.is_some() {
            let (sender, receiver) = std::sync::mpsc::channel();
            client.request(&Disconnect {}, move |_| {
                sender.send(()).ok();
            });
            receiver.recv_timeout(GOODBYE).ok();
        }
        self.events = Task::ready(());
    }

    // Variables

    fn sampled(&mut self, samples: Samples, cx: &mut Context<Self>) {
        self.traces.push(&self.sent_watch, &samples.points);
        if samples.rate > 0.0 {
            self.rate = samples.rate;
        }
        if samples.values.len() == self.sent_watch.len() {
            for (expression, value) in self.sent_watch.iter().zip(samples.values) {
                self.watch.set(expression.clone(), value);
            }
            // Members of an open structure can be known only now.
            self.send_watch(cx);
        }
    }

    fn send_watch(&mut self, cx: &mut Context<Self>) {
        let expressions = self.watch.expressions();
        if expressions == self.sent_watch || !matches!(self.engine, Engine::On(_)) {
            return;
        }
        self.traces.keep(&expressions);
        self.sent_watch.clone_from(&expressions);
        let request = SetWatch {
            expressions,
            rate: WATCH_RATE,
            format: self.format,
        };
        self.tell(request, cx);
    }

    pub fn add_watch(&mut self, expression: &str, cx: &mut Context<Self>) {
        let expression = expression.trim().to_owned();
        if expression.is_empty() {
            return;
        }
        self.project.update(cx, |project, cx| {
            project.change(
                |project| {
                    if !project.debug.watch.contains(&expression) {
                        project.debug.watch.push(expression);
                    }
                },
                cx,
            );
        });
    }

    pub fn remove_watch(&mut self, expression: &str, cx: &mut Context<Self>) {
        self.project.update(cx, |project, cx| {
            let remove = |project: &mut project::Project| {
                project.debug.watch.retain(|watched| watched != expression);
            };
            project.change(remove, cx);
        });
    }

    pub fn toggle_watch(&mut self, expression: &str, cx: &mut Context<Self>) {
        self.watch.toggle(expression);
        self.send_watch(cx);
        cx.notify();
    }

    pub fn toggle_local(&mut self, expression: &str, cx: &mut Context<Self>) {
        self.locals.toggle(expression);
        self.read_members(cx);
        cx.notify();
    }

    pub fn format(&self) -> Format {
        self.format
    }

    pub fn set_format(&mut self, format: Format, cx: &mut Context<Self>) {
        self.format = format;
        self.sent_watch.clear();
        self.send_watch(cx);
        if self.state.is_halted() {
            self.read_locals(cx);
        }
        cx.notify();
    }

    // Breakpoints

    fn show_breakpoints(&mut self, all: Vec<api::Breakpoint>, cx: &mut Context<Self>) {
        self.breakpoints.update(cx, |breakpoints, cx| {
            if breakpoints.set_states(all) {
                cx.notify();
            }
        });
    }

    fn show_watchpoints(&mut self, all: Vec<api::WatchpointStatus>, cx: &mut Context<Self>) {
        self.breakpoints.update(cx, |breakpoints, cx| {
            if breakpoints.set_variable_states(all) {
                cx.notify();
            }
        });
    }

    /// Tells the engine about changes by the user.
    fn send_breakpoints(&mut self, cx: &mut Context<Self>) {
        let breakpoints = self.breakpoints.read(cx);
        if breakpoints.changes() == self.sent_breakpoints || breakpoints.is_remembered() {
            return;
        }
        if !matches!(self.engine, Engine::On(_)) {
            return;
        }
        self.sent_breakpoints = breakpoints.changes();
        let watchpoints = breakpoints.enabled_variables();
        let lines = breakpoints.enabled_lines();
        self.tell(SetWatchpoints { watchpoints }, cx);
        for (file, lines) in lines {
            self.tell(SetBreakpoints { file, lines }, cx);
        }
    }
}

/// Messages of the engine are parts of a sentence, like those of compilers.
pub fn sentence(message: &str) -> String {
    let mut letters = message.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    let end = if message.ends_with(['.', '!', '?']) {
        ""
    } else {
        "."
    };
    format!("{}{}{end}", first.unwrap_or_default(), letters.as_str())
}

#[cfg(not(test))]
fn connect(
    folder: &Path,
    on_event: impl Fn(client::events::Pending) + Send + 'static,
) -> std::io::Result<Client> {
    Client::connect_buffered(folder, on_event)
}

/// A test cannot start itself as the engine, so the engine runs inside it.
#[cfg(test)]
fn connect(
    folder: &Path,
    on_event: impl Fn(client::events::Pending) + Send + 'static,
) -> std::io::Result<Client> {
    let served = dunce::canonicalize(folder)?;
    std::thread::spawn(move || engine::serve(&served));
    let begin = Instant::now();
    while engine::connect_socket(folder).is_err() && begin.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    Client::connect_existing_buffered(folder, on_event)
}

/// Asks the engine on behalf of a view. The answer arrives when the session is
/// free again, so that the view can use it.
pub fn ask<V: 'static, R: Request + 'static>(
    session: &Entity<Session>,
    request: R,
    on_answer: impl FnOnce(&mut V, Result<R::Reply, Failure>, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) where
    R::Reply: Send + 'static,
{
    let (view, session) = (cx.weak_entity(), session.clone());
    // The caller can be the session itself.
    cx.defer(move |cx| {
        session.update(cx, |session, cx| {
            session.ask(
                request,
                move |_, result, cx| {
                    cx.defer(move |cx| {
                        view.update(cx, |view, cx| on_answer(view, result, cx)).ok();
                    });
                },
                cx,
            );
        });
    });
}

#[cfg(test)]
mod tests {
    use super::sentence;

    #[test]
    fn errors_are_sentences() {
        assert_eq!(
            sentence("no J-Link is connected"),
            "No J-Link is connected."
        );
        assert_eq!(sentence("Build it first."), "Build it first.");
    }
}
