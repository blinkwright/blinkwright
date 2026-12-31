//! The thread that owns the target. It answers the clients in order, and looks
//! at the chip in between.

mod answer;
mod breakpoints;
mod building;
mod connection;
mod option_bytes;
mod running;
mod serial;
mod setup;
mod values;

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError},
    },
    time::{Duration, Instant, SystemTime},
};

use api::{
    Call, Event, Failure, Log, Message, Output, Reason, Request, SerialState, State, Status,
};
use serde_json::Value;
use settings::Settings;
use symbols::Program;

use crate::{
    Error, Result,
    actions::{self, Actions},
    breakpoints::Breakpoints,
    build::{self, Kind},
    core::changes,
    device, error,
    open::EMULATOR,
    outbox::Outbox,
    peripheral::{self, Peripherals},
    saved,
    server::{ClientId, Incoming},
    session::Session,
    terminal::Terminal,
    watch::Watch,
};

/// How often the engine asks whether the core still runs.
const POLL: Duration = Duration::from_millis(10);
/// How often it looks for text from the program.
const LOG: Duration = Duration::from_millis(25);
/// The same while the SWO pin is used, because probes have little memory.
const TRACE: Duration = Duration::from_millis(4);
/// How much longer a program runs than it stands still, if it must stop for each
/// look. An ESP32 so keeps three quarters of its pace.
const RUNS_LONGER: u32 = 3;
/// Time without clients before the engine ends, and closes the serial port.
const IDLE: Duration = Duration::from_secs(10);
/// The same with breakpoints, which would be lost.
const IDLE_BREAKPOINTS: Duration = Duration::from_secs(10 * 60);
/// The same while a chip is connected, because a user of the command line
/// comes back.
const IDLE_CONNECTED: Duration = Duration::from_secs(60 * 60);
/// Failed requests in a row before the connection counts as lost.
const LOST: u32 = 5;
const WRITING: &str = "Writing the program";

pub(crate) struct Worker {
    folder: PathBuf,
    sender: SyncSender<Incoming>,
    receiver: Receiver<Incoming>,
    clients: HashMap<ClientId, Outbox>,
    watches: HashMap<ClientId, Watch>,
    /// Clients that must not disturb the program by reading, and the places
    /// where that would happen.
    careful: HashMap<ClientId, Arc<[Range<u32>]>>,
    /// What the clients did to the chip.
    actions: Actions,
    /// Who moved the program last.
    moved_by: Option<api::Actor>,
    breakpoints: Breakpoints,
    /// Assistants, whose breakpoints go with them.
    temporary: HashSet<ClientId>,
    program: Program,
    /// The file of `program` and when it was made.
    loaded: Option<(PathBuf, SystemTime)>,
    /// What this file contained, because a build can replace it.
    image: Vec<u8>,
    /// What its functions need on the stack, once somebody has asked. `None`
    /// inside if the code cannot be read, as that of Xtensa.
    needs: Option<Option<project::stack::Needs>>,
    peripherals: Peripherals,
    session: Option<Session>,
    terminal: Option<Terminal>,
    /// Number of the last one.
    terminals: u64,
    /// The port to open again when the program is written.
    reopen: Option<SerialState>,
    building: Option<build::Running>,
    chip_queries: Vec<(ClientId, u64)>,
    listing_boards: bool,
    /// Asked while a search ran. Another version of Zephyr can be chosen by
    /// now, so they get an answer of their own.
    waiting_for_boards: Vec<(ClientId, u64)>,
    /// Requests for the options of the project that still run.
    configuring: usize,
    last_build_failed: bool,
    profile_changed: bool,
    /// Other tools write the program.
    writing: bool,
    /// Whether the newest connection is for debugging.
    debugs: bool,
    /// Failed requests in a row.
    failures: u32,
    next_poll: Instant,
    next_log: Instant,
    idle_since: Instant,
    /// Whether the user knows that the bus is kept on.
    told_bus: bool,
    ends: bool,
}

/// `None` means that the reply comes later.
type Reply = Option<Value>;

fn reply<R: Request>(_: &R, value: &R::Reply) -> Reply {
    Some(serde_json::to_value(value).expect("replies are valid JSON"))
}

/// Waits for a message. Windows wakes a waiting channel only about every 15 ms,
/// which is too late for samples and for the SWO pin. It is exact when it sleeps,
/// so it looks for messages between short sleeps.
fn receive_within<T>(
    receiver: &Receiver<T>,
    wait: Duration,
) -> std::result::Result<T, RecvTimeoutError> {
    const COARSE: Duration = Duration::from_millis(20);
    const NAP: Duration = Duration::from_micros(500);
    if !cfg!(windows) || wait > COARSE {
        return receiver.recv_timeout(wait);
    }
    let end = Instant::now() + wait;
    loop {
        match receiver.try_recv() {
            Ok(message) => return Ok(message),
            Err(TryRecvError::Disconnected) => return Err(RecvTimeoutError::Disconnected),
            Err(TryRecvError::Empty) => {}
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(RecvTimeoutError::Timeout);
        }
        std::thread::sleep(left.min(NAP));
    }
}

impl Worker {
    pub fn new(folder: &Path, sender: SyncSender<Incoming>, receiver: Receiver<Incoming>) -> Self {
        let now = Instant::now();
        Self {
            folder: folder.to_owned(),
            sender,
            receiver,
            clients: HashMap::new(),
            watches: HashMap::new(),
            careful: HashMap::new(),
            actions: Actions::default(),
            moved_by: None,
            breakpoints: Breakpoints::default(),
            temporary: HashSet::new(),
            program: Program::empty(),
            loaded: None,
            image: Vec::new(),
            needs: None,
            peripherals: Peripherals::default(),
            session: None,
            terminal: None,
            terminals: 0,
            reopen: None,
            building: None,
            chip_queries: Vec::new(),
            listing_boards: false,
            waiting_for_boards: Vec::new(),
            configuring: 0,
            last_build_failed: false,
            profile_changed: false,
            writing: false,
            debugs: false,
            failures: 0,
            next_poll: now,
            next_log: now,
            idle_since: now,
            told_bus: false,
            ends: false,
        }
    }

    pub fn run(mut self) {
        while !self.ends {
            let wait = self.next_time().saturating_duration_since(Instant::now());
            match receive_within(&self.receiver, wait) {
                Ok(incoming) => self.receive(incoming),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            self.look_at_chip();
            if self
                .session
                .as_ref()
                .is_some_and(|s| !s.core.probe.is_connected())
            {
                self.lose();
            }
            if self.is_left_alone() {
                break;
            }
        }
        // Gives the chip back before the program ends.
        self.session = None;
    }

    /// Whether nobody has needed the engine for long enough.
    fn is_left_alone(&mut self) -> bool {
        if !self.clients.is_empty()
            || !self.chip_queries.is_empty()
            || self.listing_boards
            || self.configuring > 0
            || self.building.is_some()
            || self.writing
        {
            return false;
        }
        let idle = self.idle_since.elapsed();
        if idle > IDLE {
            // Nobody reads it, and other programs cannot open it.
            self.close_serial();
        }
        let limit = if self.session.is_some() {
            IDLE_CONNECTED
        } else if !self.breakpoints.is_empty() {
            IDLE_BREAKPOINTS
        } else {
            IDLE
        };
        idle > limit
    }

    /// What would be cut off if the engine ended now, for somebody who asks.
    fn work(&self, asking: ClientId) -> Option<&'static str> {
        let mut others = self.clients.keys().filter(|id| **id != asking);
        match () {
            () if let Some(job) = &self.building => Some(match job.kind {
                Kind::Tests => "Tests are running",
                Kind::Device => "A device is being asked or updated",
                Kind::Build => "A program is being built",
            }),
            () if self.writing => Some("A program is being written to the chip"),
            () if self.session.is_some() => Some("A program is being debugged"),
            () if self.listing_boards || self.configuring > 0 || !self.chip_queries.is_empty() => {
                Some("A project is being read")
            }
            () if others.any(|id| !self.temporary.contains(id)) => {
                Some("Another window or command uses a project")
            }
            () => None,
        }
    }

    fn next_time(&self) -> Instant {
        let Some(session) = &self.session else {
            return Instant::now() + Duration::from_secs(1);
        };
        if session.state != State::Running {
            return Instant::now() + Duration::from_millis(100);
        }
        if session.is_passing() || session.goal.as_ref().is_some_and(|goal| !goal.waits()) {
            return Instant::now();
        }
        let watches = self.watches.values().map(Watch::next);
        watches.fold(self.next_poll.min(self.next_log), Instant::min)
    }

    fn receive(&mut self, incoming: Incoming) {
        match incoming {
            Incoming::Joined(client, lines) => {
                self.clients.insert(client, lines);
            }
            Incoming::Left(client) => self.leave(client),
            Incoming::Output(text) => self.output(text),
            Incoming::Received(id, data) => self.received(id, data),
            Incoming::Written(client, id, success) => {
                self.writing = false;
                self.tell_state();
                // The reset shows the start of an ESP32. A Pico would take it
                // for the end of the listener, and send nothing.
                let is_esp = self
                    .project()
                    .is_ok_and(|project| project::esp_target(&project.target.chip).is_some());
                if let Some(open) = self.reopen.take()
                    && let Err(error) = self.open_again(open, success && is_esp)
                {
                    self.output(format!("{error}\n"));
                }
                let result = if success {
                    Ok(Value::Null)
                } else {
                    Err(Failure::new("the program was not written"))
                };
                self.send(client, &Message::response(id, result));
            }
            Incoming::Wrong(client, id, failure) => {
                self.send(client, &Message::response(id, Err(failure)));
            }
            Incoming::Chips(chips) => {
                for (client, id) in std::mem::take(&mut self.chip_queries) {
                    self.deliver(client, chips.line(id).into(), false);
                }
            }
            Incoming::Configured(client, id, result) => {
                self.configuring -= 1;
                let result = result.map_err(|error| Failure::new(error.to_string()));
                self.send(client, &Message::response(id, result));
            }
            Incoming::Boards(client, id, result) => {
                self.listing_boards = false;
                let result = result
                    .map(|boards| serde_json::to_value(boards).expect("valid JSON"))
                    .map_err(|error| Failure::new(error.to_string()));
                self.send(client, &Message::response(id, result));
                self.list_next_boards();
            }
            Incoming::Built(client, id, mut report) => {
                // A cancellation accepted before this reply must also stop the
                // automatic flash that a successful build would trigger.
                if self.building.take().is_some_and(|job| job.cancelled()) {
                    report.cancelled = true;
                    report.success = false;
                    self.output("Build cancelled. Check for detached tools and rebuild before programming.\n".into());
                }
                self.last_build_failed = !report.success;
                if report.success {
                    self.profile_changed = false;
                }
                if report.success && self.session.is_none() {
                    self.load_program();
                    self.tell_breakpoints();
                }
                let value = serde_json::to_value(&report).expect("valid JSON");
                self.send(client, &Message::response(id, Ok(value)));
                self.tell_others(client, &Event::Built(report));
            }
            Incoming::Updating(progress) => {
                self.tell(&Event::Updating(progress));
                if let Some(line) = device::line(progress) {
                    self.output(line);
                }
            }
            Incoming::Asked(client, id, result) => {
                self.building = None;
                self.give_port_back();
                let result = result.map_err(|error| Failure::new(error.to_string()));
                self.send(client, &Message::response(id, result));
            }
            Incoming::Tested(client, id, result) => {
                let is_cancelled = self.building.take().is_some_and(|job| job.cancelled());
                let result = result.map(|mut report| {
                    if is_cancelled {
                        report.cancelled = true;
                        report.success = false;
                        report.problem = "The tests were cancelled".into();
                    }
                    serde_json::to_value(report).expect("valid JSON")
                });
                self.give_port_back();
                let result = result.map_err(|error| Failure::new(error.to_string()));
                self.send(client, &Message::response(id, result));
            }
            // The reader can still have queued calls after an overloaded
            // client lost its permissions, watches and reply channel.
            Incoming::Call(client, ..) if !self.clients.contains_key(&client) => {}
            Incoming::Call(client, id, call) => {
                self.protect(client);
                if matches!(
                    &call,
                    Call::FindMemory(_)
                        | Call::SaveMemory(_)
                        | Call::CompareMemory(_)
                        | Call::ReadMemory(_)
                        | Call::DescribeMemory(_)
                ) && let Some(session) = &mut self.session
                {
                    session.core.read_cancelled =
                        self.clients.get(&client).map(Outbox::disconnected);
                }
                let result = self.act(client, id, call);
                let refused = self.session.as_ref().and_then(|s| s.core.refused());
                let result = result.map_err(|error| match refused {
                    Some(address) => Failure::new(changes(address)),
                    None => error.failure(),
                });
                if let Some(session) = &mut self.session {
                    session.core.read_cancelled = None;
                    session.core.forbid(None);
                }
                if let Some(result) = result.transpose() {
                    self.send(client, &Message::response(id, result));
                }
            }
        }
    }

    /// Answers a request, and tells the others what it did to the chip.
    fn act(&mut self, client: ClientId, id: u64, call: Call) -> Result<Reply> {
        let before = self.state();
        let is_vain = match &call {
            Call::Pause(_) => before.is_halted(),
            Call::Run(_) => before == State::Running,
            Call::Disconnect(_) => before == State::Disconnected,
            _ => false,
        };
        let what = actions::describe(&call).filter(|_| !is_vain);
        let session = self.session.as_ref();
        if session.is_some_and(|session| session.connection.saved)
            && what.is_some()
            && !actions::connects(&call)
        {
            return error(saved::NOTHING_RUNS);
        }
        let moved_by = self.moved_by.clone();
        if what.is_some() && actions::moves(&call) {
            // First, because the new state is told during the answer.
            self.moved_by = Some(self.actions.actor(client));
        }
        let result = self.answer(client, id, call);
        match what {
            Some(what) if result.is_ok() => self.tell_action(client, what),
            _ if result.is_err() => self.moved_by = moved_by,
            _ => {}
        }
        result
    }

    fn tell_action(&mut self, client: ClientId, what: String) {
        let action = self.actions.add(client, what);
        self.tell(&Event::Action(action));
    }

    /// Keeps the next reads of a careful client away from registers that change.
    fn protect(&mut self, client: ClientId) {
        let places = self.careful.contains_key(&client).then(|| self.effects());
        if let Some(places) = &places {
            self.careful.insert(client, places.clone());
        }
        if let Some(session) = &mut self.session {
            session.core.forbid(places);
        }
    }

    /// Where reading changes something. All peripherals, if the chip has no
    /// description.
    fn effects(&mut self) -> Arc<[Range<u32>]> {
        let project = self.project();
        let device = project.and_then(|project| self.peripherals.device(&self.folder, &project));
        let everything = 0x4000_0000..0x6000_0000;
        device.map_or_else(
            |_| [everything].into(),
            |device| peripheral::effects(device).into(),
        )
    }

    fn leave(&mut self, client: ClientId) {
        if self.clients.remove(&client).is_none() {
            return;
        }
        if let Some(job) = &self.building
            && job.kind == Kind::Tests
            && job.owner == client
        {
            job.cancel();
        }
        self.waiting_for_boards
            .retain(|(owner, _)| *owner != client);
        self.watches.remove(&client);
        self.careful.remove(&client);
        if self.temporary.remove(&client) && self.breakpoints.leave(client) {
            // Nobody waits for an answer. A lost chip is noticed by itself.
            self.apply_breakpoints().ok();
            self.apply_watchpoints().ok();
        }
        self.actions.forget(client);
        self.idle_since = Instant::now();
    }

    fn send(&mut self, client: ClientId, message: &Message) {
        self.deliver(client, message.to_line().into(), false);
    }

    fn deliver(&mut self, client: ClientId, line: Arc<str>, streaming: bool) {
        if let Some(lines) = self.clients.get(&client)
            && !lines.push(line, streaming)
        {
            self.leave(client);
        }
    }

    fn tell(&mut self, event: &Event) {
        let streaming = matches!(
            event,
            Event::Output(_)
                | Event::Log(_)
                | Event::Received(_)
                | Event::Messages(_)
                | Event::Action(_)
        );
        let line: Arc<str> = Message::event(event).to_line().into();
        let clients: Vec<_> = self.clients.keys().copied().collect();
        for client in clients {
            self.deliver(client, line.clone(), streaming);
        }
    }

    /// For what one client learns from the reply to its request.
    fn tell_others(&mut self, but: ClientId, event: &Event) {
        let line: Arc<str> = Message::event(event).to_line().into();
        let others: Vec<_> = self.clients.keys().copied().collect();
        for client in others.into_iter().filter(|client| *client != but) {
            self.deliver(client, line.clone(), false);
        }
    }

    fn output(&mut self, text: String) {
        self.tell(&Event::Output(Output { text }));
    }

    fn state(&self) -> State {
        if self.writing {
            return State::Busy {
                action: WRITING.into(),
                debugs: false,
            };
        }
        let session = self.session.as_ref();
        let mut state = session.map_or(State::Disconnected, |session| session.state.clone());
        if let State::Halted(stop) = &mut state
            && matches!(stop.reason, Reason::Request | Reason::Step | Reason::Start)
        {
            stop.by = self.moved_by.clone();
        }
        state
    }

    /// Tells the state and the watched values that belong to it.
    fn tell_state(&mut self) {
        self.tell(&Event::State(self.state()));
        self.tell_values();
    }

    /// While the program stands still, values are sent only when they can have
    /// changed.
    fn tell_values(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        if !session.state.is_halted() {
            return;
        }
        let frame = session.frame(&self.program, 0).ok().flatten();
        let mut all = Vec::new();
        for (client, watch) in &mut self.watches {
            session.core.forbid(self.careful.get(client).cloned());
            let samples = watch.halted(&self.program, &mut session.core, frame.as_ref());
            all.push((*client, Message::event(&Event::Samples(samples))));
        }
        session.core.forbid(None);
        for (client, message) in all {
            self.send(client, &message);
        }
    }

    fn probe_id(&self) -> Option<&str> {
        let session = self.session.as_ref()?;
        Some(&session.connection.probe)
    }

    /// Everything that happens without a request.
    fn look_at_chip(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        let now = Instant::now();
        let steps = session.is_passing() || session.goal.as_ref().is_some_and(|goal| !goal.waits());
        if now >= self.next_poll || steps {
            self.next_poll = now + POLL;
            match session.poll(&self.program) {
                Ok(true) => {
                    self.failures = 0;
                    self.receive_log();
                    self.tell_state();
                    if self.breakpoints.has_rules() {
                        self.tell_breakpoints();
                    }
                }
                Ok(false) => self.failures = 0,
                Err(error) => self.failed(&error),
            }
            self.tell_bus();
        }
        if self.state() != State::Running {
            return;
        }
        let is_due = |watch: &Watch| now >= watch.next();
        if now >= self.next_log || self.watches.values().any(is_due) {
            self.look_at_values(now);
        }
    }

    /// Text and live values of the program while it runs. They come together,
    /// because some programs must stop for them.
    fn look_at_values(&mut self, now: Instant) {
        let Some(session) = &mut self.session else {
            return;
        };
        let stops = session.core.probe.stops_to_read();
        // If that fails, the looks do too, and the next poll tells the user.
        session.core.probe.begin_looks().ok();
        if now >= self.next_log {
            let is_timing = session.is_timing();
            self.next_log = now + if is_timing { TRACE } else { LOG };
            self.receive_log();
        }
        let Some(session) = &mut self.session else {
            return;
        };
        let mut all = Vec::new();
        for (client, watch) in &mut self.watches {
            session.core.forbid(self.careful.get(client).cloned());
            if let Some(samples) = watch.tick(&self.program, &mut session.core, session.start) {
                all.push((*client, Message::event(&Event::Samples(samples))));
            }
        }
        session.core.forbid(None);
        session.core.probe.end_looks().ok();
        if stops {
            let end = Instant::now();
            let next = end + (end - now) * RUNS_LONGER;
            self.next_log = self.next_log.max(next);
            for watch in self.watches.values_mut() {
                watch.wait_until(next);
            }
        }
        for (client, message) in all {
            self.deliver(client, message.to_line().into(), true);
        }
    }

    fn failed(&mut self, error: &Error) {
        self.failures += 1;
        if self.failures < LOST {
            return;
        }
        self.output(format!("The connection to the chip is lost: {error}\n"));
        self.lose();
    }

    /// Ends a connection that does not work any more. Nobody asked for it, so
    /// all must learn why.
    fn lose(&mut self) {
        let Some(mut session) = self.session.take() else {
            return;
        };
        let is_emulated = self
            .project()
            .is_ok_and(|project| project.debug.probe == EMULATOR);
        let probe = &mut session.core.probe;
        // A probe that still tells the voltage has no loose cable.
        let is_there = probe.is_connected();
        let voltage = is_there.then(|| probe.target_voltage_mv().ok()).flatten();
        drop(session);
        let why = match is_emulated {
            true => "the emulated chip has ended. Start debugging again",
            false => why_lost(voltage),
        };
        self.tell(&Event::Lost(why.into()));
        self.tell_breakpoints();
        self.tell_state();
    }

    /// The user must know that a register is not as the program has left it.
    fn tell_bus(&mut self) {
        let keeps = self.session.as_ref().is_some_and(|one| one.core.keeps_bus);
        if keeps && !self.told_bus {
            self.output(
                "This chip switches its bus off while the program sleeps. To read the right \
                 values, the clock of its first DMA unit stays on while debugging. A program \
                 that uses this unit must still switch the clock on itself.\n"
                    .into(),
            );
        }
        self.told_bus = keeps;
    }

    fn receive_log(&mut self) {
        let texts = self.session.as_mut().and_then(|s| s.log().ok());
        for (channel, text) in texts.unwrap_or_default() {
            self.tell(&Event::Log(Log { channel, text }));
        }
        let messages = self
            .session
            .as_mut()
            .map(|s| std::mem::take(&mut s.messages));
        if let Some(messages) = messages.filter(|messages| !messages.is_empty()) {
            self.tell(&Event::Messages(messages));
        }
    }

    fn busy(&mut self, action: &str) {
        let (action, debugs) = (action.to_owned(), self.debugs);
        self.tell(&Event::State(State::Busy { action, debugs }));
    }

    fn session(&mut self) -> Result<(&mut Session, &Program)> {
        match &mut self.session {
            Some(session) => Ok((session, &self.program)),
            None => {
                error("no chip is connected. Start debugging, or attach to the running program")
            }
        }
    }

    fn status(&self) -> Result<Status> {
        let project = self.project()?;
        Ok(Status {
            version: api::VERSION.into(),
            commit: option_env!("BLINKWRIGHT_COMMIT").map(str::to_owned),
            project: project.display_name(&self.folder),
            folder: self.folder.clone(),
            chip: project.target.chip,
            program: self.loaded.as_ref().map(|(path, _)| path.clone()),
            connection: self.session.as_ref().map(|s| s.connection.clone()),
            state: self.state(),
            building: matches!(&self.building, Some(job) if job.kind == Kind::Build),
        })
    }
}

/// The compiler that the user chose in the settings.
fn compiler() -> Option<PathBuf> {
    let path = settings::folder()?.join("settings.toml");
    Settings::load(&path).ok()?.tools.compiler
}

/// The probe would refuse with a number, or write what cannot run.
pub(crate) fn check_chip(found: Option<&str>, wanted: &str) -> Result<()> {
    match found {
        Some(found) if probe::target::is_other(found, wanted) => Err(Error(format!(
            "the connected chip is an {found}, but this project is for {wanted}. Connect the \
             right board, or change the target in the project settings. Nothing was written"
        ))),
        _ => Ok(()),
    }
}

/// What to look at first. A probe that answers tells the voltage of the chip in
/// millivolts, if it measures it.
fn why_lost(voltage: Option<Option<u32>>) -> &'static str {
    /// No chip that we know works with less.
    const LOWEST: u32 = 1500;
    match voltage {
        None => "the probe no longer answers. Check its USB cable, then start debugging again",
        Some(Some(..LOWEST)) => "the board has no power. Switch it on, then start debugging again",
        Some(_) => {
            "the chip no longer answers. Its power is off, a cable is loose, or its program sleeps \
             deeply. Start debugging again, and connect under reset if it sleeps"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outbox;

    #[test]
    fn a_lost_connection_tells_what_to_check() {
        assert!(why_lost(None).contains("USB cable"));
        assert!(why_lost(Some(Some(40))).contains("no power"));
        for measured in [None, Some(3300)] {
            let why = why_lost(Some(measured));
            assert!(why.starts_with("the chip no longer answers") && why.contains("under reset"));
        }
    }

    /// The window asks to unlock the chip only if it knows this reason.
    #[test]
    fn a_locked_chip_is_told_apart() {
        let locked = Error::from(probe::Error::Locked).failure();
        assert_eq!(locked.code, Failure::LOCKED);
        assert!(locked.message.contains("nothing was changed"));
        let other = Error::from(probe::Error::Target("no power".into())).failure();
        assert_eq!(other.code, Failure::FAILED);
    }

    #[test]
    fn short_waits_are_short() {
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let wait = Duration::from_millis(1);
        let middle = |mut times: Vec<Duration>| {
            times.sort();
            times[times.len() / 2]
        };
        let (waits, sleeps) = (0..51)
            .map(|_| {
                let begin = Instant::now();
                assert!(receive_within::<u8>(&receiver, wait).is_err());
                let waited = begin.elapsed();
                assert!(waited >= wait);
                std::thread::sleep(wait);
                (waited, begin.elapsed() - waited)
            })
            .unzip();
        // Windows needed 15 ms, but slept exactly. A busy computer is late with
        // both.
        let (waits, sleeps) = (middle(waits), middle(sleeps));
        let most = 3 * sleeps + Duration::from_millis(4);
        assert!(waits < most, "{waits:?}, and {sleeps:?} asleep");

        sender.send(7).unwrap();
        assert_eq!(receive_within(&receiver, wait), Ok(7));
        drop(sender);
        let gone = receive_within(&receiver, wait);
        assert_eq!(gone, Err(RecvTimeoutError::Disconnected));
    }

    #[test]
    fn ends_for_an_update_only_if_nobody_needs_it() {
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let mut worker = Worker::new(Path::new("."), sender, receiver);
        let (lines, reader) = outbox::channel();
        worker.receive(Incoming::Joined(1, lines));
        let ask = |worker: &mut Worker, only_ask| {
            let call = Call::EndIfIdle(api::EndIfIdle { only_ask });
            worker.receive(Incoming::Call(1, 1, call));
            let reply: Message = serde_json::from_str(&reader.next().unwrap()).unwrap();
            serde_json::from_value::<Option<String>>(reply.result.unwrap_or_default()).unwrap()
        };
        assert_eq!(ask(&mut worker, true), None);
        assert!(!worker.ends, "it was only asked");
        worker.writing = true;
        assert!(ask(&mut worker, false).unwrap().contains("written"));
        worker.writing = false;
        let (window, _reader) = outbox::channel();
        worker.receive(Incoming::Joined(2, window));
        assert!(ask(&mut worker, false).unwrap().contains("window"));
        assert!(!worker.ends);
        // An assistant stays connected all day.
        worker.temporary.insert(2);
        assert_eq!(ask(&mut worker, false), None);
        assert!(worker.ends);
    }

    #[test]
    fn a_port_that_nobody_reads_is_free_for_others() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = format!("socket://{}", listener.local_addr().unwrap());
        let (sender, receiver) = std::sync::mpsc::sync_channel(8);
        let mut worker = Worker::new(Path::new("."), sender, receiver);
        let (window, _reader) = outbox::channel();
        worker.receive(Incoming::Joined(1, window));
        worker
            .open_serial(port, 115_200, "8N1".into(), false)
            .unwrap();
        let long_ago = Instant::now().checked_sub(IDLE * 2).unwrap();
        worker.idle_since = long_ago;
        assert!(!worker.is_left_alone() && worker.terminal.is_some());

        // The window can come back at once, and finds the port open.
        worker.receive(Incoming::Left(1));
        assert!(!worker.is_left_alone() && worker.terminal.is_some());
        worker.idle_since = long_ago;
        // A tool that writes the chip is not cut off.
        worker.writing = true;
        assert!(!worker.is_left_alone());
        worker.writing = false;
        assert!(worker.is_left_alone());
        assert!(worker.terminal.is_none());
    }

    #[test]
    fn retired_client_cannot_execute_pending_calls() {
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let mut worker = Worker::new(Path::new("."), sender, receiver);
        let (slow, _blocked) = outbox::channel();
        worker.receive(Incoming::Joined(1, slow));
        worker.careful.insert(1, Arc::default());
        worker.waiting_for_boards.extend([(1, 15), (2, 16)]);
        let (fast, reader) = outbox::channel();
        worker.receive(Incoming::Joined(2, fast));
        for _ in 0..5000 {
            worker.output("hello".into());
            let line = reader.next().unwrap();
            let message: Message = serde_json::from_str(&line).unwrap();
            assert!(matches!(message.into_event(), Some(Event::Output(_))));
        }
        assert!(worker.clients.contains_key(&1));
        for id in 0..5000 {
            worker.receive(Incoming::Call(
                1,
                id,
                Call::GetProtocol(api::GetProtocol {}),
            ));
        }
        assert!(!worker.clients.contains_key(&1));
        assert!(!worker.careful.contains_key(&1));
        assert_eq!(worker.waiting_for_boards, [(2, 16)]);
        worker.receive(Incoming::Call(1, 5000, Call::Shutdown(api::Shutdown {})));
        assert!(!worker.ends);
        worker.receive(Incoming::Call(2, 1, Call::GetProtocol(api::GetProtocol {})));
        let reply: Message = serde_json::from_str(&reader.next().unwrap()).unwrap();
        assert_eq!(reply.id, Some(1));
        assert!(reply.error.is_none());
    }
}
