//! The thread that owns the target. It answers the clients in order, and looks
//! at the chip in between.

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
    Call, Event, Failure, Log, Message, Named, Output, Reason, Request, SerialState, State, Status,
};
use project::{Project, System};
use serde_json::Value;
use settings::Settings;
use symbols::{Program, Write};

use crate::{
    Error, Result, accesses,
    actions::{self, Actions},
    arch, assembly,
    breakpoints::{Breakpoints, DataPlan, Plan, usable},
    build::{self, Job, Kind, Running},
    config,
    core::{changes, from_dwarf},
    device::{self, Device},
    devicetree, error, identify, loaders, memory, open, option_plan, options,
    outbox::Outbox,
    peripheral,
    peripheral::Peripherals,
    rules::Hits,
    saved,
    server::{ClientId, Incoming},
    session::Session,
    terminal::{self, Terminal},
    timing::Wanted,
    watch::Watch,
};

/// How often the engine asks whether the core still runs.
const POLL: Duration = Duration::from_millis(10);
/// How often it looks for text from the program.
const LOG: Duration = Duration::from_millis(25);
/// How much longer a program runs than it stands still, if it must stop for each
/// look for text.
const RUNS_LONGER: u32 = 4;
/// The same while the SWO pin is used, because probes have little memory.
const TRACE: Duration = Duration::from_millis(4);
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
const LARGEST_READ: u32 = 1 << 20;
/// Each needs a Python and some hundred megabytes for a second.
const MOST_CONFIGURING: usize = 4;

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
                self.session = None;
                self.output("Probe connection lost. Reconnect to continue.\n".into());
                self.tell_breakpoints();
                self.tell_state();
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

    fn list_boards(&mut self, client: ClientId, id: u64) -> std::io::Result<()> {
        let Some(outbox) = self.clients.get(&client) else {
            return Ok(());
        };
        let stop = outbox.disconnected();
        let folder = self.folder.clone();
        let sender = self.sender.clone();
        std::thread::Builder::new().spawn(move || {
            let result = build::boards(&folder, compiler().as_deref(), &stop);
            sender.send(Incoming::Boards(client, id, result)).ok();
        })?;
        self.listing_boards = true;
        Ok(())
    }

    fn list_next_boards(&mut self) {
        while !self.listing_boards && !self.waiting_for_boards.is_empty() {
            let (client, id) = self.waiting_for_boards.remove(0);
            if let Err(why) = self.list_boards(client, id) {
                let failure = Failure::new(why.to_string());
                self.send(client, &Message::response(id, Err(failure)));
            }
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

    fn wanted_plan(&self) -> Plan {
        let program = self.loaded.is_some().then_some(&self.program);
        let limit = self.session.as_ref().map(|session| session.limit);
        self.breakpoints.plan(program, limit, &self.hits())
    }

    /// Without what the probe has refused.
    fn plan(&self) -> Plan {
        let mut plan = self.wanted_plan();
        if let Some(session) = &self.session {
            plan.refuse(&session.refused);
        }
        plan
    }

    fn plan_data(&self) -> DataPlan {
        let limits = self.session.as_ref().map(|session| session.watch_limits);
        self.breakpoints
            .plan_data(&self.program, limits, &self.hits())
    }

    fn hits(&self) -> Hits {
        let session = self.session.as_ref();
        session.map_or_else(Hits::new, |session| session.hits.clone())
    }

    fn tell_breakpoints(&mut self) {
        self.tell(&Event::Breakpoints(self.plan().breakpoints));
        self.tell(&Event::Watchpoints(self.plan_data().watchpoints));
        self.tell(&Event::Slots(self.slots()));
    }

    fn slots(&self) -> Option<api::Slots> {
        let session = self.session.as_ref()?;
        let watched = self.plan_data().watched;
        Some(api::Slots {
            lines_used: self.plan().addresses.len(),
            lines: usable(session.limit),
            variables_used: watched.iter().map(|one| one.parts.len()).sum(),
            variables: session.watch_limits.count,
        })
    }

    /// Everything that changes option bytes comes through here.
    fn session_with_options(&mut self, to_change: bool) -> Result<&mut Session> {
        let Some(session) = &mut self.session else {
            return error("no chip is connected");
        };
        if session.connection.saved {
            return error("a saved state does not contain the option bytes");
        }
        if to_change && !session.core.probe.can_set_options() {
            return error(
                "option bytes can be changed only on a real STM32, with an ST-LINK or a J-Link",
            );
        }
        Ok(session)
    }

    fn probe_id(&self) -> Option<&str> {
        let session = self.session.as_ref()?;
        Some(&session.connection.probe)
    }

    fn project(&self) -> Result<Project> {
        crate::test_writer::project(&self.folder)
    }

    fn open_again(&mut self, open: SerialState, reset: bool) -> Result<SerialState> {
        match open.port {
            Some(port) => self.open_serial(port, open.baud, open.format, reset),
            None => Ok(open),
        }
    }

    fn open_serial(
        &mut self,
        port: String,
        baud: u32,
        format: String,
        reset: bool,
    ) -> Result<SerialState> {
        self.terminal = None;
        self.terminals += 1;
        let sender = self.sender.clone();
        let opened = Terminal::open(self.terminals, port, baud, format, reset, sender);
        let state = opened.as_ref().map_or_else(
            |error| SerialState {
                problem: error.to_string(),
                ..SerialState::default()
            },
            |terminal| terminal.state.clone(),
        );
        self.terminal = opened.ok();
        self.tell(&Event::Serial(state.clone()));
        if self.terminal.is_none() {
            return error(state.problem);
        }
        Ok(state)
    }

    /// Names what is going on, because an update goes on after its command ended.
    fn wait_before(&self, wish: &str) -> String {
        let what = match self.building.as_ref().map(|job| job.kind) {
            Some(Kind::Device) => "update of the device",
            Some(Kind::Tests) => "tests",
            Some(Kind::Build) => "build",
            None => "chip to be written",
        };
        format!("wait for the {what} before {wish}")
    }

    /// Takes the serial port away from all clients, because only one program can
    /// use it. [`Self::give_port_back`] opens it again.
    fn device(&mut self, port: String, baud: Option<u32>) -> Result<Device> {
        if self.building.is_some() || self.writing {
            return error(self.wait_before("asking the device"));
        }
        // It leaves the serial port alone.
        if port.starts_with(bluetooth::PREFIX) {
            return Ok(Device { port, baud: 0 });
        }
        let project = self.project()?;
        let open = self.terminal.as_ref().map(|t| t.state.clone());
        let port = match (port.as_str(), &open) {
            ("", Some(open)) if open.port.is_some() => open.port.clone().unwrap_or_default(),
            ("", _) => terminal::choose(&project, self.probe_id())?,
            _ => port,
        };
        let same = open.filter(|open| open.port.as_ref() == Some(&port));
        let usual = same.as_ref().map(|open| open.baud);
        if same.is_some() {
            self.reopen = same;
            self.close_serial();
        }
        Ok(Device {
            baud: baud.or(usual).unwrap_or(project.debug.baud),
            port,
        })
    }

    fn give_port_back(&mut self) {
        if let Some(open) = self.reopen.take()
            && let Err(error) = self.open_again(open, false)
        {
            self.output(format!("{error}\n"));
        }
    }

    fn port_to_reopen(&self) -> Option<String> {
        self.reopen.as_ref().and_then(|open| open.port.clone())
    }

    fn close_serial(&mut self) {
        if self.terminal.take().is_some() {
            self.tell(&Event::Serial(SerialState::default()));
        }
    }

    fn received(&mut self, id: u64, data: std::result::Result<Vec<u8>, String>) {
        let Some(terminal) = self.terminal.as_mut().filter(|t| t.id == id) else {
            return;
        };
        match data {
            Ok(data) => {
                let text = terminal.receive(&data, &self.program, &self.folder);
                self.tell(&Event::Received(Output { text }));
            }
            Err(problem) => {
                self.terminal = None;
                self.tell(&Event::Serial(SerialState {
                    problem: format!("The serial port is lost: {problem}"),
                    ..SerialState::default()
                }));
            }
        }
    }

    fn terminal(&mut self) -> Result<&mut Terminal> {
        match &mut self.terminal {
            Some(terminal) => Ok(terminal),
            None => error("no serial port is open"),
        }
    }

    fn ready_to_write(&self) -> Result<()> {
        if self.profile_changed {
            return error("build the selected profile successfully before writing the program");
        }
        if self.last_build_failed {
            return error("the last build failed. Build successfully before writing the program");
        }
        Ok(())
    }

    /// Returns true if the framework writes in the background.
    fn write_program(&mut self, client: ClientId, id: u64) -> Result<bool> {
        self.ready_to_write()?;
        if self.building.is_some() || self.writing {
            return error(self.wait_before("building"));
        }
        self.end_session();
        let project = self.project()?;
        if let Some(command) = project::usb_command(&self.folder, &project) {
            let command = command.map_err(Error)?;
            // The program itself can own the port, and then it goes away.
            self.reopen = self
                .terminal
                .as_ref()
                .map(|terminal| terminal.state.clone());
            self.close_serial();
            self.output("Writes over USB. If no board is found, hold its button BOOTSEL while you connect it.\n".into());
            self.writing = true;
            self.tell_state();
            self.job(command, client, id)
                .flash(self.sender.clone(), self.port_to_reopen());
            return Ok(true);
        }
        if project::esp_target(&project.target.chip).is_none() {
            let result = self.connect(true, false).and_then(|()| {
                let (session, program) = self.session()?;
                session.run(program)
            });
            self.session = None;
            self.tell_breakpoints();
            self.tell_state();
            return result.map(|()| false);
        }
        let open = self.terminal.as_ref().map(|t| t.state.clone());
        let port = match open.as_ref().and_then(|state| state.port.clone()) {
            Some(port) => port,
            None => terminal::choose(&project, self.probe_id())?,
        };
        let Some(command) = project::flash_command(&self.folder, &project, &port) else {
            return error(format!("`{port}` is not the name of a serial port"));
        };
        // Only one program can use the port.
        self.reopen = open;
        self.close_serial();
        self.writing = true;
        self.tell_state();
        self.job(command, client, id)
            .flash(self.sender.clone(), self.port_to_reopen());
        Ok(true)
    }

    fn erase_chip(&mut self, confirm: &str) -> Result<()> {
        if self.building.is_some() || self.writing {
            return error(self.wait_before("erasing the chip"));
        }
        let project = self.project()?;
        let chip = &project.target.chip;
        if !project::can_erase(chip) {
            return error(
                "erasing a whole chip works only with an STM32, a Nordic chip or an ESP32 so far",
            );
        }
        if !confirm.eq_ignore_ascii_case(chip) {
            return error(format!(
                "nothing was erased. To erase the whole flash, confirm it with the name of the \
                 chip, {chip}"
            ));
        }
        self.end_session();
        self.debugs = false;
        self.busy("Erasing the flash");
        let result = self
            .open_to_erase(&project)
            .and_then(|mut opened| erase(&mut *opened.probe, chip));
        self.tell_breakpoints();
        self.tell_state();
        result
    }

    /// Allowed to unlock a chip, SEGGER's library also takes its write
    /// protection away as soon as it connects. So only a locked one gets that.
    fn open_to_erase(&mut self, project: &Project) -> Result<open::Opened> {
        match self.open(project, &[], false) {
            Ok(mut opened) => {
                if !probe::target::is_read_protected(&mut *opened.probe) {
                    return Ok(opened);
                }
            }
            Err(problem) if problem.0 != probe::LOCKED => return Err(problem),
            Err(_) => {}
        }
        // The first connection has ended here.
        self.open(project, &[], true)
    }

    fn job(&self, command: String, client: ClientId, id: u64) -> Job {
        Job {
            folder: self.folder.clone(),
            command,
            compiler: compiler(),
            client,
            id,
        }
    }

    /// Reads the compiled program again if it has changed. Not during a
    /// session: the chip still has the old one.
    fn load_program(&mut self) {
        if self.session.is_some() {
            return;
        }
        let file = self.project().ok();
        let file = file.and_then(|project| project::program_file(&self.folder, &project));
        let changed = |file: PathBuf| {
            let time = file.metadata().and_then(|data| data.modified()).ok()?;
            Some((file, time))
        };
        let file = file.and_then(changed);
        if file == self.loaded {
            return;
        }
        self.needs = None;
        (self.program, self.image, self.loaded) = match file {
            None => (Program::empty(), Vec::new(), None),
            Some((path, time)) => match Program::load(&path) {
                Ok((mut program, image)) => {
                    self.take_signature(&mut program, &path);
                    (program, image, Some((path, time)))
                }
                Err(error) => {
                    self.output(format!("{error}\n"));
                    (Program::empty(), Vec::new(), None)
                }
            },
        };
        for watch in self.watches.values_mut() {
            watch.forget_places();
        }
    }

    /// With a bootloader, the file for the chip is not quite the ELF file.
    fn take_signature(&self, program: &mut Program, file: &Path) {
        let Ok(project) = self.project() else {
            return;
        };
        let files = project::images(&self.folder, &project, file);
        if files.len() < 2 {
            return;
        }
        // Starting to debug tells what is wrong with them.
        let image = project::export::Image::read(&files);
        for part in image.iter().flat_map(project::export::Image::parts) {
            program.write_over(part.address, &part.data);
        }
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
        if now >= self.next_log {
            let is_timing = self.session.as_ref().is_some_and(Session::is_timing);
            self.next_log = now + if is_timing { TRACE } else { LOG };
            self.receive_log();
            let stops = |one: &Session| one.core.probe.stops_to_read();
            if self.session.as_ref().is_some_and(stops) {
                let end = Instant::now();
                self.next_log = self.next_log.max(end + (end - now) * RUNS_LONGER);
            }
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
        for (client, message) in all {
            self.deliver(client, message.to_line().into(), true);
        }
    }

    fn failed(&mut self, error: &Error) {
        self.failures += 1;
        if self.failures < LOST {
            return;
        }
        self.session = None;
        self.output(format!("The connection to the chip is lost: {error}\n"));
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

    fn answer(&mut self, client: ClientId, id: u64, call: Call) -> Result<Reply> {
        Ok(match call {
            Call::GetProtocol(request) => reply(&request, &api::VERSION.to_owned()),
            Call::GetStatus(request) => {
                self.load_program();
                reply(&request, &self.status()?)
            }
            Call::Introduce(request) => {
                self.actions.introduce(client, &request.name);
                if request.takes_breakpoints {
                    self.temporary.insert(client);
                }
                reply(&request, &client)
            }
            Call::ListActions(request) => reply(&request, &self.actions.list()),
            Call::EndIfIdle(request) => {
                let work = self.work(client).map(str::to_owned);
                self.ends = work.is_none() && !request.only_ask;
                reply(&request, &work)
            }
            Call::Shutdown(_) if self.listing_boards => {
                return error(
                    "Wait for Zephyr board discovery to finish before closing the engine.",
                );
            }
            Call::Shutdown(_) if self.writing || self.building.is_some() => {
                return error(
                    "wait for the build or flash operation to finish before closing the engine",
                );
            }
            Call::Shutdown(request) => {
                self.ends = true;
                reply(&request, &())
            }
            Call::ReadConfig(request) => {
                self.configure(client, id, request.changes, request.search, false)?
            }
            Call::SaveConfig(request) => {
                self.configure(client, id, request.changes, String::new(), true)?
            }
            Call::ListOptions(_) => {
                let job = self.config_job()?;
                self.ask_framework(client, id, false, move || job.known())?
            }
            Call::ListKnownDevices(request) => {
                let job = self.devices_job()?;
                self.ask_framework(client, id, false, move || job.known(&request.compatible))?
            }
            Call::CheckZephyr(_) => {
                let (options, devices) = (self.config_job()?, self.devices_job()?);
                let check = move || {
                    let mut problems = options.check()?;
                    problems.extend(devices.check()?);
                    Ok(problems)
                };
                self.ask_framework(client, id, false, check)?
            }
            Call::ReadDevices(request) => {
                self.devices(client, id, request.additions, request.changes, false)?
            }
            Call::SaveDevices(request) => {
                self.devices(client, id, request.additions, request.changes, true)?
            }
            Call::ReadPartitions(request) => {
                let job = self.devices_job()?;
                let read = move || job.partitions(&request.changes, false);
                self.ask_framework(client, id, false, read)?
            }
            Call::SavePartitions(request) => {
                let job = self.devices_job()?;
                let save = move || job.partitions(&request.changes, true);
                self.ask_framework(client, id, true, save)?
            }
            Call::FindParts(request) => {
                let job = self.devices_job()?;
                let find = move || job.find_parts(&request.search);
                self.ask_framework(client, id, false, find)?
            }
            Call::ListFlashLoaders(request) => reply(&request, &loaders::list(&self.project()?)),
            Call::ListProbes(request) => reply(&request, &open::list()?),
            Call::ListChips(_) => {
                if self.chip_queries.len() >= 16 {
                    return error("Too many chip queries. Retry after discovery finishes.");
                }
                if self.chip_queries.is_empty() {
                    let folder = self.folder.clone();
                    let sender = self.sender.clone();
                    std::thread::Builder::new().spawn(move || {
                        sender
                            .send(Incoming::Chips(api::PreparedResult::new(
                                &crate::catalog::chips(&folder),
                            )))
                            .ok();
                    })?;
                }
                self.chip_queries.push((client, id));
                None
            }
            Call::ListBuildProfiles(request) => {
                // As it stands in the file, or all would have the chosen board.
                let project =
                    Project::load(&self.folder).map_err(|error| Error(error.to_string()))?;
                let profiles = project::build_profiles(&self.folder, &project).map_err(Error)?;
                let profiles = profiles
                    .into_iter()
                    .map(|p| api::BuildProfile {
                        name: p.name,
                        configure: p.configure,
                        command: p.command,
                        binary_dir: p.binary_dir,
                        suggested_program: p.suggested_program,
                        is_chosen: p.is_chosen,
                        board: p.board,
                        files: p.files,
                    })
                    .collect();
                reply(&request, &profiles)
            }
            Call::SelectBuildProfile(request) => {
                if self.building.is_some() || self.writing || self.session.is_some() {
                    return error(
                        "finish the build or flash and disconnect the target before selecting a build profile",
                    );
                }
                if project::select_build_profile(&self.folder, &request.name, &request.program)
                    .map_err(Error)?
                {
                    self.profile_changed = !self.has_own_build();
                    self.load_program();
                    self.tell_breakpoints();
                    self.tell_state();
                }
                reply(&request, &())
            }
            Call::ListImages(request) => reply(
                &request,
                &crate::images::list(&self.folder, &self.project()?),
            ),
            Call::CreateSigningKey(_) => {
                let (folder, project) = (self.folder.clone(), self.project()?);
                let create = move || crate::images::create_key(&folder, &project);
                self.ask_framework(client, id, true, create)?
            }
            Call::AddBuildProfile(request) => {
                let kind = match request.kind {
                    api::ProfileKind::Same => project::profiles::Kind::Same,
                    api::ProfileKind::Release => project::profiles::Kind::Release,
                    api::ProfileKind::Debug => project::profiles::Kind::Debug,
                };
                project::profiles::add(&self.folder, &request.name, &request.board, kind)
                    .map_err(Error)?;
                reply(&request, &())
            }
            Call::RemoveBuildProfile(request) => {
                let project = self.project()?;
                let is_chosen = project.build.profile == request.name;
                if self.building.is_some() || self.writing || (is_chosen && self.session.is_some())
                {
                    return error(
                        "finish the build or flash and disconnect the target before removing this build profile",
                    );
                }
                let left = project::profiles::remove(&self.folder, &request.name).map_err(Error)?;
                if is_chosen {
                    self.profile_changed = !self.has_own_build();
                    self.load_program();
                    self.tell_breakpoints();
                    self.tell_state();
                }
                reply(&request, &left)
            }
            Call::CancelBuild(request) => {
                let Some(job) = &self.building else {
                    return error("there is no build to cancel");
                };
                if request.own_only && job.owner != client {
                    return error("another client started this build");
                }
                job.cancel();
                reply(&request, &())
            }
            Call::RunBuild(_) => {
                self.build(client, id)?;
                None
            }
            Call::ListTests(_) => {
                let (folder, project) = (self.folder.clone(), self.project()?);
                let list = move || crate::twister::list(&folder, &project);
                self.ask_framework(client, id, false, list)?
            }
            Call::CreateTest(request) => reply(&request, &crate::twister::create(&self.folder)?),
            Call::RunTests(request) => {
                if self.building.is_some() || self.writing {
                    return error(self.wait_before("building"));
                }
                let project = self.project()?;
                let device = match request.device {
                    true => {
                        crate::twister::check_device(&self.folder, &project, &request.board)?;
                        let device = self.device(request.port, None)?;
                        // Another process writes the tests, and needs the probe.
                        self.end_session();
                        self.tell_breakpoints();
                        self.tell_state();
                        Some(device)
                    }
                    false => None,
                };
                let wanted = crate::twister::Wanted {
                    device,
                    folder: self.folder.clone(),
                    project,
                    compiler: compiler(),
                    names: request.tests,
                    board: request.board,
                };
                self.building = Some(wanted.start(client, id, self.sender.clone()));
                None
            }
            Call::ListDeviceImages(request) => {
                let device = self.device(request.port, request.baud)?;
                let ask = move |_: &_, _: &_| device.images(request.keep);
                self.building = Some(device::start(ask, client, id, self.sender.clone()));
                None
            }
            Call::ListBluetooth(_) => {
                if self.building.is_some() || self.writing {
                    return error(self.wait_before("looking for devices"));
                }
                let ask = |_: &_, _: &_| device::nearby();
                self.building = Some(device::start(ask, client, id, self.sender.clone()));
                None
            }
            Call::GetUpdateWays(request) => {
                let (uses_bluetooth, over_bluetooth) = project::zephyr::images::ways(&self.folder);
                let ways = api::UpdateWays {
                    uses_bluetooth,
                    over_bluetooth,
                };
                reply(&request, &ways)
            }
            Call::TakeUpdates(request) => {
                let changed = project::zephyr::images::take_updates(
                    &self.folder,
                    &self.project()?,
                    request.bluetooth,
                );
                reply(&request, &changed.map_err(Error)?)
            }
            Call::KeepRadio(request) => {
                let changed = project::zephyr::radio::keep(&self.folder, request.on);
                reply(&request, &changed.map_err(Error)?)
            }
            Call::UpdateDevice(request) => {
                let file = device::file(&self.folder, &self.project()?, &request.file)?;
                let update = device::Update {
                    device: self.device(request.port, request.baud)?,
                    file,
                    keep: !request.on_trial,
                };
                // The device restarts, which a debugger takes for a loss.
                self.end_session();
                let run = move |worker: &_, stop: &_| update.run(worker, stop);
                self.building = Some(device::start(run, client, id, self.sender.clone()));
                None
            }
            Call::ListBoards(_) => {
                if self.listing_boards {
                    self.waiting_for_boards.push((client, id));
                } else {
                    self.list_boards(client, id)?;
                }
                None
            }
            Call::WriteProgram(request) => {
                if self.write_program(client, id)? {
                    return Ok(None);
                }
                reply(&request, &())
            }
            Call::EraseChip(request) => {
                self.erase_chip(&request.confirm)?;
                reply(&request, &())
            }
            Call::ListPorts(request) => reply(&request, &terminal::list()?),
            Call::GetSerial(request) => {
                let state = self.terminal.as_ref().map(|t| t.state.clone());
                reply(&request, &state.unwrap_or_default())
            }
            Call::OpenSerial(request) => {
                let is_asked = |job: &Running| job.kind == Kind::Device;
                if self.building.as_ref().is_some_and(is_asked) {
                    return error("the port is in use while the device is asked or updated");
                }
                if self.writing {
                    return error("the port is in use while the program is written");
                }
                let project = self.project()?;
                let port = match request.port.as_str() {
                    "" => terminal::choose(&project, self.probe_id())?,
                    port => port.to_owned(),
                };
                let baud = request.baud.unwrap_or(project.debug.baud);
                let format = request.format.clone().unwrap_or(project.debug.format);
                self.load_program();
                reply(
                    &request,
                    &self.open_serial(port, baud, format, request.reset)?,
                )
            }
            Call::CloseSerial(request) => {
                self.close_serial();
                reply(&request, &())
            }
            Call::SendSerial(request) => reply(&request, &self.terminal()?.send(&request.text)?),
            Call::ResetSerial(request) => reply(&request, &self.terminal()?.reset()?),
            Call::Connect(_) if self.building.is_some() => {
                return error(self.wait_before("connecting"));
            }
            Call::Connect(request) => {
                if request.program {
                    self.ready_to_write()?;
                }
                let result = self.connect(request.program, true);
                if result.is_err() {
                    self.session = None;
                }
                self.tell_breakpoints();
                self.tell_state();
                result?;
                reply(&request, &self.status()?)
            }
            Call::Disconnect(request) => {
                if self.session.is_some() {
                    self.end_session();
                    self.load_program();
                    self.tell_breakpoints();
                    self.tell_state();
                }
                reply(&request, &())
            }
            Call::SaveState(request) => {
                let project = self.project()?;
                let device = self.peripherals.device(&self.folder, &project).ok();
                let Some(session) = &mut self.session else {
                    return error("no chip is connected");
                };
                if session.connection.saved {
                    return error("this state is in a file already");
                }
                let chip = &project.target.chip;
                saved::save(
                    session,
                    &self.program,
                    device,
                    chip,
                    &self.image,
                    &request.file,
                )?;
                reply(&request, &())
            }
            Call::OpenState(request) => {
                self.open_state(&request.file)?;
                self.tell_breakpoints();
                self.tell_state();
                reply(&request, &self.status()?)
            }
            Call::Run(request) => {
                let state = self.control(Session::run)?;
                reply(&request, &state)
            }
            Call::Pause(request) => {
                let state = self.control(Session::halt)?;
                reply(&request, &state)
            }
            Call::Step(request) => {
                // Refused here, a running program goes on undisturbed.
                self.session()?.0.need_halt()?;
                let state = self.control(|s, program| s.step(program, request.kind))?;
                reply(&request, &state)
            }
            Call::RunTo(request) => {
                self.session()?.0.need_halt()?;
                let state =
                    self.control(|s, program| s.run_to_line(program, &request.file, request.line))?;
                reply(&request, &state)
            }
            Call::Reset(request) => {
                let state = self.control(|session, program| {
                    session.reset(program)?;
                    if request.halt {
                        Ok(())
                    } else {
                        session.run(program)
                    }
                })?;
                reply(&request, &state)
            }
            Call::SetBreakpoints(request) => {
                self.load_program();
                let takes = self.temporary.contains(&client);
                let changed = self.breakpoints.change_for(client, takes, |all| {
                    all.set_lines(request.file.clone(), request.lines.clone())
                });
                if changed {
                    let file = request.file.file_name().unwrap_or_default();
                    let what = format!("changed the breakpoints in {}", file.to_string_lossy());
                    self.tell_action(client, what);
                }
                let breakpoints = self.apply_breakpoints()?;
                reply(&request, &breakpoints)
            }
            Call::ListBreakpoints(request) => {
                self.load_program();
                reply(&request, &self.plan().breakpoints)
            }
            Call::GetSlots(request) => {
                self.load_program();
                reply(&request, &self.slots())
            }
            Call::SetWatchpoints(request) => {
                self.load_program();
                let takes = self.temporary.contains(&client);
                let changed = self.breakpoints.change_for(client, takes, |all| {
                    all.set_data(request.watchpoints.clone())
                });
                if changed {
                    self.tell_action(client, "changed the watched variables".into());
                }
                let watchpoints = self.apply_watchpoints()?;
                reply(&request, &watchpoints)
            }
            Call::ListWatchpoints(request) => {
                self.load_program();
                reply(&request, &self.plan_data().watchpoints)
            }
            Call::GetAssembly(request) => {
                self.load_program();
                reply(&request, &self.assembly(request.place.trim())?)
            }
            Call::GetStackUse(request) => {
                let (session, program) = self.session()?;
                reply(&request, &session.stack_use(program, request.quick)?)
            }
            Call::MeasureStack(request) => {
                let (session, program) = self.session()?;
                reply(&request, &session.measure_stack(program)?)
            }
            Call::FindMemory(request) => {
                let address = self.address(&request.address)?;
                let core = &mut self.session()?.0.core;
                let found = memory::find(
                    core,
                    address,
                    request.length,
                    &request.data,
                    request.first_only,
                )?;
                reply(&request, &found)
            }
            Call::FillMemory(request) => {
                let address = self.address(&request.address)?;
                let (session, _) = self.session()?;
                let result =
                    memory::fill(&mut session.core, address, request.length, &request.data);
                // Even a failed write may have changed an earlier block.
                session.changed();
                self.tell_values();
                result?;
                reply(&request, &())
            }
            Call::SaveMemory(request) => {
                let address = self.address(&request.address)?;
                let core = &mut self.session()?.0.core;
                memory::save(core, address, request.length, &request.file)?;
                reply(&request, &())
            }
            Call::CompareMemory(request) => {
                let result = match &request.file {
                    Some(file) => {
                        let address = self.address(&request.address)?;
                        let core = &mut self.session()?.0.core;
                        memory::compare_file(core, address, file)?
                    }
                    None => {
                        let (session, program) = self.session()?;
                        memory::compare_program(&mut session.core, program)?
                    }
                };
                reply(&request, &result)
            }
            Call::IdentifyProgram(request) => {
                let origin = self.identify()?;
                reply(&request, &origin)
            }
            Call::BeCareful(request) => {
                let places = self.effects();
                self.careful.insert(client, places);
                reply(&request, &())
            }
            Call::GetStack(request) => {
                let (session, program) = self.session()?;
                reply(&request, &session.stack(program)?)
            }
            Call::StartTiming(request) => {
                let project = self.project()?;
                let (chip, clock) = (&project.target.chip, project.debug.core_clock_hz);
                let (session, program) = self.session()?;
                session.start_timing(program, chip, clock, Wanted::Timing)?;
                reply(&request, &())
            }
            Call::StartAccesses(request) => {
                let project = self.project()?;
                let (chip, clock) = (&project.target.chip, project.debug.core_clock_hz);
                let (session, program) = self.session()?;
                let variables = accesses::variables(program, &request.expressions, request.access)?;
                session.start_timing(program, chip, clock, Wanted::Accesses(variables))?;
                reply(&request, &())
            }
            Call::StartTimeline(request) => {
                let project = self.project()?;
                let (chip, clock) = (&project.target.chip, project.debug.core_clock_hz);
                let (session, program) = self.session()?;
                let wanted = session.timeline_wanted(program, &request.expressions)?;
                session.start_timing(program, chip, clock, wanted)?;
                reply(&request, &())
            }
            Call::GetTimeline(request) => {
                self.receive_log();
                let (session, program) = self.session()?;
                reply(&request, &session.timeline(program, &request))
            }
            Call::GetAccesses(request) => {
                self.receive_log();
                let (session, program) = self.session()?;
                let log = session.accesses(program, request.most as usize);
                reply(&request, &log.unwrap_or_default())
            }
            Call::StopTiming(request) => {
                for (channel, text) in self.session()?.0.stop_timing()? {
                    self.tell(&Event::Log(Log { channel, text }));
                }
                reply(&request, &())
            }
            Call::GetTiming(request) => {
                self.receive_log();
                let (session, program) = self.session()?;
                reply(&request, &session.timing(program))
            }
            Call::GetThreads(request) => {
                let image = &self.image;
                let read = || project::stack::Needs::read(image).ok();
                let needs = self.needs.get_or_insert_with(read).take();
                let threads = self
                    .session()
                    .and_then(|(session, program)| session.threads(program, needs.as_ref()));
                self.needs = Some(needs);
                reply(&request, &threads?)
            }
            Call::GetObjects(request) => {
                let (session, program) = self.session()?;
                reply(&request, &session.objects(program)?)
            }
            Call::GetHeap(request) => {
                let (session, program) = self.session()?;
                reply(&request, &session.heap(program)?)
            }
            Call::GetOptionBytes(request) => {
                let session = self.session_with_options(false)?;
                reply(&request, &options::read(&mut *session.core.probe)?)
            }
            Call::PlanOptionBytes(request) => {
                let session = self.session_with_options(true)?;
                let (_, plan) = options::plan(&mut *session.core.probe, &request.changes)?;
                reply(&request, &plan)
            }
            Call::SetOptionBytes(request) => {
                let session = self.session_with_options(true)?;
                let (now, plan) = options::plan(&mut *session.core.probe, &request.changes)?;
                option_plan::check_yes(&plan, &request.confirm, request.erase)?;
                self.debugs = true;
                self.busy(if plan.erases {
                    "Erasing the flash and changing the option bytes"
                } else {
                    "Changing the option bytes"
                });
                let session = self.session_with_options(true)?;
                let after = options::write(&mut *session.core.probe, &now, &plan);
                session.forget_points();
                // The chip was reset, even if something went wrong.
                let state = self.control(|session, program| {
                    session.catch_faults(program)?;
                    session.reset(program)
                });
                let breakpoints = self.apply_breakpoints();
                let watchpoints = self.apply_watchpoints();
                let after = after?;
                state?;
                breakpoints?;
                watchpoints?;
                reply(&request, &after)
            }
            Call::SelectThread(request) => {
                let (session, program) = self.session()?;
                let result = session.select_thread(program, request.id);
                self.tell_state();
                result?;
                reply(&request, &self.state())
            }
            Call::GetCores(request) => {
                let (session, program) = self.session()?;
                reply(&request, &session.cores(program)?)
            }
            Call::SelectCore(request) => {
                let (session, program) = self.session()?;
                let result = session.select_core(program, request.index);
                self.tell_state();
                result?;
                reply(&request, &self.state())
            }
            Call::GetLocals(request) => {
                let (session, program) = self.session()?;
                let frame = session.frame(program, request.frame)?;
                let Some(frame) = frame else {
                    return error("the program runs; halt it to see local variables");
                };
                let mut locals = Vec::new();
                for name in program.locals(&frame) {
                    let core = &mut session.core;
                    let place = program.place(&name, Some(&frame), core)?;
                    let value = program.value(&name, &place, request.format, Some(&frame), core)?;
                    locals.push(Named { name, value });
                }
                reply(&request, &locals)
            }
            Call::Evaluate(request) => {
                let value = self.evaluate(&request.expression, request.frame, request.format)?;
                reply(&request, &value)
            }
            Call::Assign(request) => {
                self.assign(&request.expression, &request.value, request.frame)?;
                let format = api::Format::Automatic;
                let value = self.evaluate(&request.expression, request.frame, format)?;
                self.tell_values();
                reply(&request, &value)
            }
            Call::ListStatics(request) => {
                self.load_program();
                reply(&request, &self.program.statics())
            }
            Call::GetRegisters(request) => reply(&request, &self.session()?.0.registers()?),
            Call::WriteRegister(request) => {
                let (session, _) = self.session()?;
                let Some(register) = session.core.architecture.register(&request.name) else {
                    return error(format!("there is no register `{}`", request.name));
                };
                if session.looks_at_thread() {
                    return error("the registers of a thread that waits cannot be changed");
                }
                session.core.write(register, request.value)?;
                session.changed();
                self.tell_values();
                reply(&request, &())
            }
            Call::ReadMemory(request) => {
                if request.length > LARGEST_READ {
                    return error("too much memory at once");
                }
                let address = self.address(&request.address)?;
                let (session, _) = self.session()?;
                let data = memory::read(&mut session.core, address, request.length)?;
                reply(&request, &api::Memory { address, data })
            }
            Call::DescribeMemory(request) => {
                if request.length > LARGEST_READ {
                    return error("too much memory at once");
                }
                let address = self.address(&request.address)?;
                let (session, program) = self.session()?;
                let data = memory::read(&mut session.core, address, request.length)?;
                let cells = program.cells(address, &data, request.format, &mut session.core);
                reply(&request, &cells)
            }
            Call::WriteMemory(request) => {
                let address = self.address(&request.address)?;
                let (session, _) = self.session()?;
                session.core.probe.write_memory(address, &request.data)?;
                session.changed();
                self.tell_values();
                reply(&request, &())
            }
            Call::ListPeripherals(request) => {
                let project = self.project()?;
                let device = self.peripherals.device(&self.folder, &project)?;
                reply(&request, &peripheral::list(device))
            }
            Call::DescribePeripheral(request) => {
                let project = self.project()?;
                let device = self.peripherals.device(&self.folder, &project)?;
                reply(&request, &peripheral::describe(device, &request.name)?)
            }
            Call::FindRegisters(request) => {
                let project = self.project()?;
                let device = self.peripherals.device(&self.folder, &project)?;
                reply(&request, &peripheral::find(device, &request.text))
            }
            Call::ExplainRegister(request) => {
                let project = self.project()?;
                let device = self.peripherals.local(&self.folder, &project);
                let meaning = device.and_then(|d| peripheral::explain(d, &request.code));
                reply(&request, &meaning)
            }
            Call::ReadPeripheral(request) => {
                let project = self.project()?;
                let device = self.peripherals.device(&self.folder, &project)?;
                let Some(session) = &mut self.session else {
                    return error("no chip is connected");
                };
                let probe = &mut *session.core.probe;
                reply(&request, &peripheral::read(device, probe, &request.path)?)
            }
            Call::WritePeripheral(request) => {
                let project = self.project()?;
                let device = self.peripherals.device(&self.folder, &project)?;
                let Some(session) = &mut self.session else {
                    return error("no chip is connected");
                };
                let probe = &mut *session.core.probe;
                peripheral::write(device, probe, &request.path, &request.value)?;
                session.changed();
                self.tell_values();
                reply(&request, &())
            }
            Call::SetWatch(request) => {
                if request.expressions.is_empty() {
                    self.watches.remove(&client);
                } else {
                    let expressions = request.expressions.clone();
                    let watch = Watch::new(expressions, request.rate, request.format);
                    self.watches.insert(client, watch);
                    self.tell_values();
                }
                reply(&request, &())
            }
            Call::SendLog(request) => {
                self.session()?.0.send_log(&request.text)?;
                reply(&request, &())
            }
        })
    }

    /// Does something that changes whether the core runs.
    fn control(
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

    /// Each profile of Zephyr has a folder of its own, so its program is not
    /// that of another one.
    fn has_own_build(&self) -> bool {
        let is_built = |project: Project| {
            project::program_file(&self.folder, &project).is_some_and(|file| file.is_file())
        };
        project::system(&self.folder) == System::Zephyr && self.project().is_ok_and(is_built)
    }

    fn build(&mut self, client: ClientId, id: u64) -> Result<()> {
        if matches!(&self.building, Some(job) if job.kind == Kind::Build) {
            return error("this project is already being built. Wait for it, or cancel the build");
        }
        if self.building.is_some() || self.writing {
            return error(self.wait_before("building"));
        }
        let project = self.project()?;
        if project::system(&self.folder) == System::Zephyr
            && project.target.board.is_empty()
            && project.build.command.is_empty()
            && !project
                .output_folder(&self.folder)
                .join("CMakeCache.txt")
                .is_file()
            && !(project.profile().is_some() && self.folder.join("build/CMakeCache.txt").is_file())
            && project::zephyr::board::only(&self.folder).is_none()
        {
            return error("Zephyr builds for a board. Choose it in the project settings");
        }
        if let Some(problem) = project.profile_problem(&self.folder) {
            return error(problem);
        }
        let Some(command) = project::build_command(&self.folder, &project) else {
            return error(project::import::advice(&self.folder).unwrap_or_else(|| {
                "it is not clear how to build this project. Set the build command in the project \
                 settings"
                    .into()
            }));
        };
        let mut command = command;
        let mut ignores_overlay = false;
        if project::system(&self.folder) == System::Zephyr {
            devicetree::match_bootloader(&self.folder, &project)?;
            let has_other_overlay = devicetree::has_other_overlay(&self.folder, &project);
            ignores_overlay = has_other_overlay && !command.starts_with("west build");
            if has_other_overlay || project.build.command.is_empty() {
                command = crate::build::for_this_zephyr(&self.folder, command, has_other_overlay);
            }
        }
        self.building = Some(self.job(command, client, id).build(self.sender.clone()));
        self.tell_others(client, &Event::Building);
        if ignores_overlay {
            self.output(
                "An overlay was added or removed. Zephyr looks for overlays only in a new build \
                 folder. Delete the build folder, then build again.\n"
                    .into(),
            );
        }
        Ok(())
    }

    fn tell_other_program(&mut self) {
        let mut text = String::from(
            "The chip has another program than the one in this project. Lines and variables can \
             be wrong. Start debugging to write the new one.\n",
        );
        if let Ok(origin) = self.identify()
            && origin.known
        {
            text.push_str(&format!("{}\n", versions::describe(&origin)));
        }
        self.output(text);
    }

    /// Finds the build that is on the chip, by its bytes.
    fn identify(&mut self) -> Result<api::ProgramOrigin> {
        let folder = self.folder.clone();
        let journal = versions::Journal::load(&folder);
        // A newer program can be there since the session began.
        let file = self.loaded.as_ref().filter(|(path, time)| {
            let now = path.metadata().and_then(|data| data.modified());
            now.is_ok_and(|now| now == *time)
        });
        let file = file.map(|(path, _)| path.clone());
        let (session, program) = self.session()?;
        let core = &mut session.core;
        let is_current = file.is_some()
            && memory::compare_program(core, program)?
                .differences
                .is_empty();
        let current = file.as_deref().and_then(|file| journal.of_program(file));
        if let (true, Some(build)) = (is_current, current) {
            return Ok(versions::origin(&folder, build, true));
        }
        Ok(match identify::find(core, &journal.builds)? {
            Some(build) => versions::origin(&folder, build, is_current),
            None => api::ProgramOrigin {
                is_current,
                is_empty: !is_current && crate::fault::is_empty(core)?,
                ..api::ProgramOrigin::default()
            },
        })
    }

    /// The instructions of a function, or where the program stands.
    fn assembly(&mut self, place: &str) -> Result<api::Assembly> {
        let address = if place.is_empty() {
            let Some(session) = &mut self.session else {
                return error("name a function, because no chip is connected");
            };
            if !session.state.is_halted() {
                return error("the program runs; halt it, or name a function");
            }
            session.core.pc()?
        } else if let Some(address) = self.program.symbol(place) {
            address
        } else if self.session.is_some() {
            self.address(place)?
        } else {
            let number = place.strip_prefix("0x").map(|n| u32::from_str_radix(n, 16));
            let number = number.and_then(std::result::Result::ok);
            number.ok_or_else(|| Error(format!("the program has no function `{place}`")))?
        };
        let address = self.program.architecture().code(address);
        let kind = match &self.session {
            Some(session) => session.core.architecture,
            None => arch::of_program(self.program.architecture()),
        };
        let name = assembly::disassembler(kind, &self.project()?.target.chip);
        let Some(disassembler) = tools::disassembler(&name, compiler().as_deref()) else {
            return error(format!(
                "the disassembler {name} comes with the compiler for this chip, which is missing"
            ));
        };
        let (function, range) = assembly::place(&self.program, address);
        let file = self.loaded.as_ref().map(|(path, _)| path);
        let instructions = match (&function, file) {
            (Some(_), Some(file)) => {
                assembly::read(&disassembler, assembly::Code::Program(file), &range)?
            }
            (Some(_), None) if !self.image.is_empty() => {
                assembly::read(&disassembler, assembly::Code::Image(&self.image), &range)?
            }
            _ => {
                let core = &mut self.session()?.0.core;
                let bytes = memory::read(core, address, assembly::UNKNOWN)?;
                assembly::read(&disassembler, assembly::Code::Bytes(&bytes, kind), &range)?
            }
        };
        let program = &self.program;
        Ok(assembly::add_source(
            program,
            &self.folder,
            function,
            instructions,
        ))
    }

    fn configure(
        &mut self,
        client: ClientId,
        id: u64,
        changes: Vec<api::ConfigChange>,
        search: String,
        saves: bool,
    ) -> Result<Reply> {
        let job = config::Job {
            folder: self.folder.clone(),
            project: self.project()?,
            changes,
            search,
            saves,
        };
        self.ask_framework(client, id, saves, move || job.run())
    }

    fn config_job(&self) -> Result<config::Job> {
        Ok(config::Job {
            folder: self.folder.clone(),
            project: self.project()?,
            changes: Vec::new(),
            search: String::new(),
            saves: false,
        })
    }

    fn devices_job(&self) -> Result<devicetree::Job> {
        Ok(devicetree::Job {
            folder: self.folder.clone(),
            project: self.project()?,
            additions: Vec::new(),
            changes: Vec::new(),
            saves: false,
        })
    }

    fn devices(
        &mut self,
        client: ClientId,
        id: u64,
        additions: Vec<api::NewDevice>,
        changes: Vec<api::DeviceChange>,
        saves: bool,
    ) -> Result<Reply> {
        let job = devicetree::Job {
            folder: self.folder.clone(),
            project: self.project()?,
            additions,
            changes,
            saves,
        };
        self.ask_framework(client, id, saves, move || job.run())
    }

    /// The tools of the framework need a second, so they get a thread.
    fn ask_framework<T: serde::Serialize>(
        &mut self,
        client: ClientId,
        id: u64,
        saves: bool,
        run: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<Reply> {
        if self.configuring >= MOST_CONFIGURING {
            return error("the options are being read. Try again in a moment");
        }
        if saves && self.building.is_some() {
            return error(self.wait_before("changing its options"));
        }
        let sender = self.sender.clone();
        std::thread::Builder::new().spawn(move || {
            let answer = run().map(|value| serde_json::to_value(value).expect("valid JSON"));
            sender.send(Incoming::Configured(client, id, answer)).ok();
        })?;
        self.configuring += 1;
        Ok(None)
    }

    fn open(&mut self, project: &Project, files: &[PathBuf], unlock: bool) -> Result<open::Opened> {
        let folder = self.folder.clone();
        let monitor = !unlock && crate::radio::monitor(project, &self.program)?;
        open::open(&folder, project, files, unlock, monitor, &mut || {
            self.busy("Connecting. SEGGER may be asking something in its own window");
            self.output(
                "The J-Link does not answer yet. If SEGGER asks to accept its terms of use, \
                 answer in its window. It can be behind this one.\n"
                    .into(),
            );
        })
    }

    /// Only a line in the output, because another version mostly works.
    fn tell_untried(&mut self, note: Option<String>) {
        if let Some(note) = note {
            self.output(note);
        }
    }

    /// Leaves out the programs of cores that this connection does not reach,
    /// and says so: the user must not wonder why the radio does not answer.
    fn images_to_write(&mut self, project: &Project, program: &Path) -> Vec<PathBuf> {
        let mut files = project::images(&self.folder, project, program);
        for (file, core) in project::out_of_reach(&self.folder, project) {
            files.retain(|one| *one != file);
            self.output(format!(
                "The program for the core {core} is built, but not written: Blinkwright cannot \
                 write to this core yet. It keeps its old program. Write {} with a tool of the \
                 manufacturer.\n",
                file.strip_prefix(&self.folder).unwrap_or(&file).display()
            ));
        }
        files
    }

    fn connect(&mut self, write: bool, stop: bool) -> Result<()> {
        if self.writing {
            return error("the program is being written");
        }
        // Frees the probe and allows to load a new program.
        self.end_session();
        self.load_program();
        let project = self.project()?;
        if self.loaded.is_none() {
            project::resolve_program(&self.folder, &project).map_err(Error)?;
        }
        let file = self.loaded.as_ref().map(|(path, _)| path.clone());
        if write && file.is_none() {
            return error("there is no compiled program yet. Build the project first");
        }
        let mut other = false;
        self.failures = 0;
        self.debugs = stop;
        self.busy("Connecting");
        let files = match (&file, write) {
            (Some(file), true) => self.images_to_write(&project, file),
            _ => Vec::new(),
        };
        if files.len() > 1 {
            // Before anything is erased. The last one would win where two meet.
            project::export::Image::read(&files).map_err(Error)?;
        }
        let mut opened = match self.open(&project, &files, false) {
            Ok(opened) => opened,
            Err(problem) => {
                self.tell_untried(open::untried_after_failure(&project));
                return Err(problem);
            }
        };
        if let Some(note) = opened.note.take() {
            self.output(note);
        }
        self.tell_untried(open::untried(opened.probe.as_ref()));
        let mut session = Session::new(opened, &project, &self.program)?;
        let program = &self.program;
        let wanted = arch::of_program(program.architecture());
        if self.loaded.is_some() && wanted != session.core.architecture {
            return error("the program was built for another kind of chip. Build it again");
        }
        if write {
            check_chip(
                session.connection.device.as_deref(),
                &project.chip(&self.folder),
            )?;
            self.busy(WRITING);
            let program = &self.program;
            let slots = project::zephyr::slots::slots(&project.output_folder(&self.folder));
            let cancelled = session.program(&files, &slots)?;
            session.catch_faults(program)?;
            session.look(program, Reason::Start)?;
            if cancelled {
                self.output(crate::mcuboot::CANCELLED.into());
            }
        } else {
            session.catch_faults(program)?;
            session.halt_without_program()?;
            session.look(program, Reason::Request)?;
            if self.loaded.is_some() && !session.has_program(program).unwrap_or(true) {
                other = true;
            }
        }
        self.session = Some(session);
        if other {
            self.tell_other_program();
        }
        self.apply_breakpoints()?;
        self.apply_watchpoints()?;
        if project.debug.swo {
            let chip = &project.target.chip;
            let (session, program) = self.session()?;
            let started =
                session.start_timing(program, chip, project.debug.core_clock_hz, Wanted::Timing);
            if let Err(error) = started {
                // Everything else works without it.
                self.output(format!("The SWO pin is not used: {error}\n"));
            }
        }
        let (session, program) = self.session()?;
        if write
            && stop
            && let Some(start) = start_of(program, &project.debug.stop_at)
        {
            let place = match program.function_range(start) {
                Some(range) => program.after_prologue(&range),
                None => start,
            };
            session.run_to_address(program, place, 0, Reason::Start)?;
        }
        Ok(())
    }

    fn end_session(&mut self) {
        let ended = self.session.take();
        if ended.is_some_and(|session| session.connection.saved) {
            // It came with a program of its own.
            (self.program, self.image, self.loaded) = (Program::empty(), Vec::new(), None);
            self.needs = None;
        }
    }

    /// Shows a file in place of the chip.
    fn open_state(&mut self, file: &Path) -> Result<()> {
        let saved = saved::open(file)?;
        let project = self.project()?;
        let chip = &project.target.chip;
        if !saved.chip.eq_ignore_ascii_case(chip) {
            return error(format!(
                "this is the state of the chip {}, but the project is for {chip}",
                saved.chip
            ));
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let opened = open::Opened {
            id: format!("saved:{}", file.display()),
            name: format!("Saved state {name}"),
            probe: saved.probe,
            lease: None,
            saved: Some((saved.core, saved.device)),
            note: None,
        };
        let mut session = Session::new(opened, &project, &saved.program)?;
        session.look(&saved.program, saved.reason)?;
        self.end_session();
        // Without a file, because the one of the project can be another build.
        (self.program, self.image, self.loaded) = (saved.program, saved.image, None);
        self.needs = None;
        for watch in self.watches.values_mut() {
            watch.forget_places();
        }
        self.failures = 0;
        self.moved_by = None;
        self.session = Some(session);
        Ok(())
    }

    /// Brings the chip in line with the wanted breakpoints.
    fn apply_breakpoints(&mut self) -> Result<Vec<api::Breakpoint>> {
        let wanted = self.wanted_plan().addresses;
        if let Some(session) = &mut self.session {
            session.set_breakpoints(wanted)?;
        }
        let plan = self.plan();
        self.tell(&Event::Breakpoints(plan.breakpoints.clone()));
        self.tell(&Event::Slots(self.slots()));
        Ok(plan.breakpoints)
    }

    fn apply_watchpoints(&mut self) -> Result<Vec<api::WatchpointStatus>> {
        let plan = self.plan_data();
        if let Some(session) = &mut self.session {
            session.set_watchpoints(&self.program, plan.watched)?;
        }
        self.tell(&Event::Watchpoints(plan.watchpoints.clone()));
        self.tell(&Event::Slots(self.slots()));
        Ok(plan.watchpoints)
    }

    fn evaluate(
        &mut self,
        expression: &str,
        frame: usize,
        format: api::Format,
    ) -> Result<api::Variable> {
        let (session, program) = self.session()?;
        let frame = session.frame(program, frame)?;
        let core = &mut session.core;
        let place = program.place(expression, frame.as_ref(), core)?;
        Ok(program.value(expression, &place, format, frame.as_ref(), core)?)
    }

    fn assign(&mut self, expression: &str, value: &str, frame: usize) -> Result<()> {
        let (session, program) = self.session()?;
        let frame = session.frame(program, frame)?;
        let core = &mut session.core;
        let place = program.place(expression, frame.as_ref(), core)?;
        match program.assign(&place, value, frame.as_ref(), core)? {
            Write::Memory(address, bytes) => core.probe.write_memory(address, &bytes)?,
            Write::Register(number, value) => {
                let register = from_dwarf(core.architecture, number)
                    .ok_or_else(|| Error("unknown register".into()))?;
                core.write(register, value)?;
            }
        }
        session.changed();
        Ok(())
    }

    /// `0x20000000`, `&motor`, or the name of a variable for its address.
    fn address(&mut self, text: &str) -> Result<u32> {
        let (session, program) = self.session()?;
        let frame = session.frame(program, 0)?;
        let core = &mut session.core;
        let place = program.place(text, frame.as_ref(), core)?;
        if let Some(address) = place.address() {
            return Ok(address);
        }
        let value = program.integer(&place, frame.as_ref(), core)?;
        value
            .and_then(|value| u32::try_from(value).ok())
            .ok_or_else(|| Error(format!("`{text}` is not an address")))
    }
}

/// Where the program of the user starts. ESP-IDF has another name for `main`.
fn start_of(program: &Program, name: &str) -> Option<u32> {
    let own = (name == "main").then(|| program.symbol("app_main"));
    own.flatten().or_else(|| program.symbol(name))
}

/// The compiler that the user chose in the settings.
fn compiler() -> Option<PathBuf> {
    let path = settings::folder()?.join("settings.toml");
    Settings::load(&path).ok()?.tools.compiler
}

/// Erases the flash of a chip, and looks at its start afterwards.
fn erase(probe: &mut dyn probe::Probe, chip: &str) -> Result<()> {
    let flash = if project::erases_settings(chip) {
        0
    } else {
        0x0800_0000
    };
    if project::is_esp32(chip) {
        // Its flash has no fixed address, so the driver looks whether it is empty.
        return Ok(probe.erase()?);
    }
    options::check_protection(probe, None)?;
    probe.erase()?;
    let mut start = [0; 1024];
    probe.read_memory(flash, &mut start)?;
    // Some families have zeros in an empty flash.
    if !start.iter().all(|byte| *byte == 0xFF) && !start.iter().all(|byte| *byte == 0) {
        return error(
            "the flash is not empty after erasing it. Parts of it can be write-protected, see \
             the option bytes",
        );
    }
    if probe::nordic::supports(chip) {
        probe::nordic::leave_open(probe)?;
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outbox;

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
