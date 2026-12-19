//! The thread that owns the target. It answers the clients in order, and looks
//! at the chip in between.

use std::{
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError},
    },
    time::{Duration, Instant, SystemTime},
};

use api::{Call, Event, Failure, Log, Message, Named, Output, Reason, Request, State, Status};
use probe::Register;
use project::Project;
use serde_json::Value;
use settings::Settings;
use symbols::{Program, Write};

use crate::{
    Error, Result, assembly,
    breakpoints::{Breakpoints, DataPlan, Plan},
    build,
    core::{changes, from_dwarf},
    error, memory, open, peripheral,
    peripheral::Peripherals,
    rules::Hits,
    server::{ClientId, Incoming},
    session::Session,
    watch::Watch,
};

/// How often the engine asks whether the core still runs.
const POLL: Duration = Duration::from_millis(10);
/// How often it looks for text from the program.
const LOG: Duration = Duration::from_millis(25);
/// Time without clients before the engine ends.
const IDLE: Duration = Duration::from_secs(10);
/// The same with breakpoints, which would be lost.
const IDLE_BREAKPOINTS: Duration = Duration::from_secs(10 * 60);
/// The same while a chip is connected, because a user of the command line
/// comes back.
const IDLE_CONNECTED: Duration = Duration::from_secs(60 * 60);
/// Failed requests in a row before the connection counts as lost.
const LOST: u32 = 5;
const LARGEST_READ: u32 = 1 << 20;

pub(crate) struct Worker {
    folder: PathBuf,
    sender: Sender<Incoming>,
    receiver: Receiver<Incoming>,
    clients: HashMap<ClientId, SyncSender<String>>,
    watches: HashMap<ClientId, Watch>,
    /// Clients that must not disturb the program by reading, and the places
    /// where that would happen.
    careful: HashMap<ClientId, Arc<[Range<u32>]>>,
    breakpoints: Breakpoints,
    program: Program,
    /// The file of `program` and when it was made.
    loaded: Option<(PathBuf, SystemTime)>,
    peripherals: Peripherals,
    session: Option<Session>,
    building: bool,
    /// Failed requests in a row.
    failures: u32,
    next_poll: Instant,
    next_log: Instant,
    idle_since: Instant,
    ends: bool,
}

/// `None` means that the reply comes later.
type Reply = Option<Value>;

fn reply<R: Request>(_: &R, value: &R::Reply) -> Reply {
    Some(serde_json::to_value(value).expect("replies are valid JSON"))
}

impl Worker {
    pub fn new(folder: &Path, sender: Sender<Incoming>, receiver: Receiver<Incoming>) -> Self {
        let now = Instant::now();
        Self {
            folder: folder.to_owned(),
            sender,
            receiver,
            clients: HashMap::new(),
            watches: HashMap::new(),
            careful: HashMap::new(),
            breakpoints: Breakpoints::default(),
            program: Program::empty(),
            loaded: None,
            peripherals: Peripherals::default(),
            session: None,
            building: false,
            failures: 0,
            next_poll: now,
            next_log: now,
            idle_since: now,
            ends: false,
        }
    }

    pub fn run(mut self) {
        while !self.ends {
            let wait = self.next_time().saturating_duration_since(Instant::now());
            match self.receiver.recv_timeout(wait) {
                Ok(incoming) => self.receive(incoming),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            self.look_at_chip();
            let limit = if self.session.is_some() {
                IDLE_CONNECTED
            } else if !self.breakpoints.is_empty() {
                IDLE_BREAKPOINTS
            } else {
                IDLE
            };
            if self.clients.is_empty() && !self.building && self.idle_since.elapsed() > limit {
                break;
            }
        }
        // Gives the chip back before the program ends.
        self.session = None;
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
            Incoming::Wrong(client, id, failure) => {
                self.send(client, &Message::response(id, Err(failure)));
            }
            Incoming::Built(client, id, report) => {
                self.building = false;
                if report.success && self.session.is_none() {
                    self.load_program();
                    self.tell_breakpoints();
                }
                let value = serde_json::to_value(report).expect("valid JSON");
                self.send(client, &Message::response(id, Ok(value)));
            }
            Incoming::Call(client, id, call) => {
                self.protect(client);
                let result = self.answer(client, id, call);
                let refused = self.session.as_ref().and_then(|s| s.core.refused());
                let result = result.map_err(|error| match refused {
                    Some(address) => Failure::new(changes(address)),
                    None => Failure::new(error.to_string()),
                });
                if let Some(session) = &mut self.session {
                    session.core.forbid(None);
                }
                if let Some(result) = result.transpose() {
                    self.send(client, &Message::response(id, result));
                }
            }
        }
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
        self.clients.remove(&client);
        self.watches.remove(&client);
        self.careful.remove(&client);
        self.idle_since = Instant::now();
    }

    fn send(&mut self, client: ClientId, message: &Message) {
        let Some(lines) = self.clients.get(&client) else {
            return;
        };
        match lines.try_send(message.to_line()) {
            Ok(()) => {}
            // A client that does not read cannot be helped.
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => self.leave(client),
        }
    }

    fn tell(&mut self, event: &Event) {
        let message = Message::event(event);
        let clients: Vec<_> = self.clients.keys().copied().collect();
        for client in clients {
            self.send(client, &message);
        }
    }

    fn output(&mut self, text: String) {
        self.tell(&Event::Output(Output { text }));
    }

    fn state(&self) -> State {
        let session = self.session.as_ref();
        session.map_or(State::Disconnected, |session| session.state.clone())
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

    fn plan(&self) -> Plan {
        let program = self.loaded.is_some().then_some(&self.program);
        let limit = self.session.as_ref().map(|session| session.limit);
        self.breakpoints.plan(program, limit, &self.hits())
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
    }

    fn project(&self) -> Result<Project> {
        Project::load(&self.folder).map_err(|error| Error(error.to_string()))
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
        (self.program, self.loaded) = match file {
            None => (Program::empty(), None),
            Some((path, time)) => match Program::load(&path) {
                Ok(program) => (program, Some((path, time))),
                Err(error) => {
                    self.output(format!("{error}\n"));
                    (Program::empty(), None)
                }
            },
        };
        for watch in self.watches.values_mut() {
            watch.forget_places();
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
        }
        if self.state() != State::Running {
            return;
        }
        if now >= self.next_log {
            self.next_log = now + LOG;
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
        for (client, message) in all {
            self.send(client, &message);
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
        let action = action.to_owned();
        self.tell(&Event::State(State::Busy { action }));
    }

    fn session(&mut self) -> Result<(&mut Session, &Program)> {
        match &mut self.session {
            Some(session) => Ok((session, &self.program)),
            None => error("no chip is connected"),
        }
    }

    fn answer(&mut self, client: ClientId, id: u64, call: Call) -> Result<Reply> {
        Ok(match call {
            Call::GetStatus(request) => {
                self.load_program();
                reply(&request, &self.status()?)
            }
            Call::Shutdown(request) => {
                self.ends = true;
                reply(&request, &())
            }
            Call::ListProbes(request) => reply(&request, &open::list()?),
            Call::ListChips(request) => reply(&request, &probe_jlink::chips()?),
            Call::RunBuild(_) => {
                self.build(client, id)?;
                None
            }
            Call::Connect(request) => {
                let result = self.connect(request.program);
                if result.is_err() {
                    self.session = None;
                }
                self.tell_breakpoints();
                self.tell_state();
                result?;
                reply(&request, &self.status()?)
            }
            Call::Disconnect(request) => {
                if self.session.take().is_some() {
                    self.load_program();
                    self.tell_breakpoints();
                    self.tell_state();
                }
                reply(&request, &())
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
                self.breakpoints
                    .set_lines(request.file.clone(), request.lines.clone());
                let breakpoints = self.apply_breakpoints()?;
                reply(&request, &breakpoints)
            }
            Call::ListBreakpoints(request) => {
                self.load_program();
                reply(&request, &self.plan().breakpoints)
            }
            Call::SetWatchpoints(request) => {
                self.load_program();
                self.breakpoints.set_data(request.watchpoints.clone());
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
                let found = memory::find(core, address, request.length, &request.data)?;
                reply(&request, &found)
            }
            Call::FillMemory(request) => {
                let address = self.address(&request.address)?;
                let (session, _) = self.session()?;
                memory::fill(&mut session.core, address, request.length, &request.data)?;
                session.changed();
                self.tell_values();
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
            Call::BeCareful(request) => {
                let places = self.effects();
                self.careful.insert(client, places);
                reply(&request, &())
            }
            Call::GetStack(request) => {
                let (session, program) = self.session()?;
                reply(&request, &session.stack(program)?)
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
                let Some(register) = Register::from_name(&request.name) else {
                    return error(format!("there is no register `{}`", request.name));
                };
                let (session, _) = self.session()?;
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
                let mut data = vec![0; request.length as usize];
                let (session, _) = self.session()?;
                session.core.read_memory(address, &mut data)?;
                reply(&request, &api::Memory { address, data })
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
            project: project.display_name(&self.folder),
            folder: self.folder.clone(),
            chip: project.target.chip,
            program: self.loaded.as_ref().map(|(path, _)| path.clone()),
            connection: self.session.as_ref().map(|s| s.connection.clone()),
            state: self.state(),
        })
    }

    fn build(&mut self, client: ClientId, id: u64) -> Result<()> {
        if self.building {
            return error("a build is already running");
        }
        let project = self.project()?;
        let Some(command) = project::build_command(&self.folder, &project) else {
            return error(
                "it is not clear how to build this project. Set the build command in the \
                 project settings",
            );
        };
        let compiler = compiler();
        self.building = true;
        let sender = self.sender.clone();
        build::start(&self.folder, command, compiler, client, id, sender);
        Ok(())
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
        let address = address & !1;
        let Some(disassembler) = tools::disassembler(compiler().as_deref()) else {
            return error("the disassembler comes with the Arm GNU compiler, which is missing");
        };
        let (function, range) = assembly::place(&self.program, address);
        let file = self.loaded.as_ref().map(|(path, _)| path);
        let instructions = match (&function, file) {
            (Some(_), Some(file)) => {
                assembly::read(&disassembler, assembly::Code::Program(file), &range)?
            }
            _ => {
                let core = &mut self.session()?.0.core;
                let bytes = memory::read(core, address, assembly::UNKNOWN)?;
                assembly::read(&disassembler, assembly::Code::Bytes(&bytes), &range)?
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

    fn connect(&mut self, write: bool) -> Result<()> {
        // Frees the probe and allows to load a new program.
        self.session = None;
        self.load_program();
        let project = self.project()?;
        let file = self.loaded.as_ref().map(|(path, _)| path.clone());
        if write && file.is_none() {
            return error("there is no compiled program yet. Build the project first");
        }
        self.failures = 0;
        self.busy("Connecting");
        let opened = open::open(&project)?;
        let mut session = Session::new(opened, &project, &self.program)?;
        let program = &self.program;
        if let (true, Some(file)) = (write, file) {
            let event = Event::State(State::Busy {
                action: "Writing the program".into(),
            });
            let message = Message::event(&event).to_line();
            for lines in self.clients.values() {
                lines.try_send(message.clone()).ok();
            }
            session.program(&file)?;
            session.look(program, Reason::Start)?;
        } else {
            session.look(program, Reason::Request)?;
            if self.loaded.is_some() && !session.has_program(program).unwrap_or(true) {
                self.output(
                    "The chip has another program than the one in this project. Lines and \
                     variables can be wrong. Start debugging to write the new one.\n"
                        .into(),
                );
            }
        }
        self.session = Some(session);
        self.apply_breakpoints()?;
        self.apply_watchpoints()?;
        let (session, program) = self.session()?;
        if write
            && !project.debug.stop_at.is_empty()
            && let Some(start) = program.symbol(&project.debug.stop_at)
        {
            let place = match program.function_range(start) {
                Some(range) => program.after_prologue(&range),
                None => start,
            };
            session.run_to_address(program, place, 0, Reason::Start)?;
        }
        Ok(())
    }

    /// Brings the chip in line with the wanted breakpoints.
    fn apply_breakpoints(&mut self) -> Result<Vec<api::Breakpoint>> {
        let plan = self.plan();
        if let Some(session) = &mut self.session {
            session.set_breakpoints(plan.addresses)?;
        }
        self.tell(&Event::Breakpoints(plan.breakpoints.clone()));
        Ok(plan.breakpoints)
    }

    fn apply_watchpoints(&mut self) -> Result<Vec<api::WatchpointStatus>> {
        let plan = self.plan_data();
        if let Some(session) = &mut self.session {
            session.set_watchpoints(&self.program, plan.watched)?;
        }
        self.tell(&Event::Watchpoints(plan.watchpoints.clone()));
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
                let register =
                    from_dwarf(number).ok_or_else(|| Error("unknown register".into()))?;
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

/// The compiler that the user chose in the settings.
fn compiler() -> Option<PathBuf> {
    let path = settings::folder()?.join("settings.toml");
    Settings::load(&path).ok()?.tools.compiler
}
