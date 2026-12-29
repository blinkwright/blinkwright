//! Talks to the engine of a project, and starts it when there is none.

pub mod analysis;
pub mod board;
pub mod build_plan;
pub mod cubemx;
mod cubemx2;
pub mod drivers;
pub mod engines;
pub mod events;
mod follow;
pub mod lately;
pub mod lock;
pub mod needs;
pub mod packages;
pub mod samples;
pub mod sdk;
pub mod setup;

pub use engine::{FoundTarget, find_targets, has_probe};
pub use follow::{Follower, Part};

use std::{
    collections::HashMap,
    io::{self, BufRead as _, BufReader, Write as _},
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc::{RecvTimeoutError, SyncSender, TrySendError, channel, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use api::{Event, Failure, Message, Request};
use interprocess::local_socket::Stream;

/// The hidden argument that makes a program run as the engine.
pub const ENGINE_ARGUMENT: &str = "engine";
const REQUEST_QUEUE: usize = 64;
const MAX_PENDING: usize = 256;
const START_TIME: Duration = Duration::from_secs(5);
/// How long a new client waits for an engine that works for another one.
const BUSY_TIME: Duration = Duration::from_secs(60);
const TIMED_OUT: &str = "Timed out";

type Answer = Result<serde_json::Value, Failure>;
type OnAnswer = Box<dyn FnOnce(Answer) + Send>;
type Waiting = Arc<Mutex<Option<HashMap<u64, OnAnswer>>>>;

/// A connection to the engine. Copies share it.
#[derive(Clone)]
pub struct Client {
    writer: SyncSender<String>,
    waiting: Waiting,
    next: Arc<AtomicU64>,
}

fn closed() -> Failure {
    Failure::new("the connection to the engine is closed")
}

impl Client {
    /// Connects to the engine of a project folder. `on_event` is called from
    /// another thread, at the end with [`Event::Closed`].
    ///
    /// The calling program must call [`engine::serve`] when it is started with
    /// [`ENGINE_ARGUMENT`], see [`run_engine`].
    pub fn connect(folder: &Path, on_event: impl Fn(Event) + Send + 'static) -> io::Result<Self> {
        Self::connect_sized(folder, move |event, _| on_event(event))
    }

    /// Keep a bounded event queue, using the size already known to the socket reader.
    pub fn connect_buffered(
        folder: &Path,
        send: impl Fn(events::Pending) + Send + 'static,
    ) -> io::Result<Self> {
        Self::connect_sized(folder, events::buffered_with_size(send))
    }

    fn connect_sized(
        folder: &Path,
        on_event: impl Fn(Event, usize) + Send + 'static,
    ) -> io::Result<Self> {
        let folder = dunce::canonicalize(folder)?;
        let stream = match engine::connect_socket(&folder) {
            Ok(stream) => stream,
            Err(_) => start(&folder)?,
        };
        let client = Self::new(stream, on_event);
        match client.wait(&api::GetProtocol {}, BUSY_TIME, || false) {
            Ok(version) if version == api::VERSION => Ok(client),
            Err(failure) if failure.message.starts_with(TIMED_OUT) => Err(io::Error::other(
                "the engine of this project is busy, for example with reading much memory. Wait until it has finished, then try again",
            )),
            Err(failure) if failure.code != Failure::UNKNOWN_METHOD => {
                Err(io::Error::other(failure.message))
            }
            _ => Err(io::Error::other(
                "another Blinkwright version owns this project. If Blinkwright was just updated, start this program again, for example your AI assistant. Otherwise finish the other session and close its clients",
            )),
        }
    }

    /// Connects only if the project has an engine already.
    pub fn connect_existing(
        folder: &Path,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> io::Result<Self> {
        Ok(Self::new(
            engine::connect_socket(&dunce::canonicalize(folder)?)?,
            move |event, _| on_event(event),
        ))
    }

    /// Tests and callers with an existing server must never start another one.
    pub fn connect_existing_buffered(
        folder: &Path,
        send: impl Fn(events::Pending) + Send + 'static,
    ) -> io::Result<Self> {
        Ok(Self::new(
            engine::connect_socket(&dunce::canonicalize(folder)?)?,
            events::buffered_with_size(send),
        ))
    }

    fn new(stream: Stream, on_event: impl Fn(Event, usize) + Send + 'static) -> Self {
        let stream = Arc::new(stream);
        let (lines, queue) = sync_channel::<String>(REQUEST_QUEUE);
        let writer = stream.clone();
        thread::spawn(move || write(&writer, queue));
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let answers = waiting.clone();
        thread::spawn(move || {
            for line in BufReader::new(&*stream).lines() {
                let Ok(line) = line else { break };
                let Ok(message) = serde_json::from_str::<Message>(&line) else {
                    continue;
                };
                receive(message, &answers, &|event| on_event(event, line.len()));
            }
            let left = answers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            for answer in left.into_iter().flat_map(HashMap::into_values) {
                answer(Err(closed()));
            }
            on_event(Event::Closed, 0);
        });
        Self {
            writer: lines,
            waiting,
            next: Arc::new(AtomicU64::new(1)),
        }
    }

    /// Tells the other clients a name for this one, such as `the window`.
    pub fn introduce(&self, name: &str) {
        self.introduce_as(name, false);
    }

    /// The same for an assistant, which cannot be asked to clean up when it
    /// ends: the engine removes the breakpoints that it has set.
    pub fn introduce_assistant(&self, name: &str) {
        self.introduce_as(name, true);
    }

    fn introduce_as(&self, name: &str, takes_breakpoints: bool) {
        let request = api::Introduce {
            name: name.to_owned(),
            takes_breakpoints,
        };
        self.request(&request, |_| {});
    }

    /// Sends a request. `on_answer` is called from another thread.
    pub fn request<R: Request>(
        &self,
        request: &R,
        on_answer: impl FnOnce(Result<R::Reply, Failure>) + Send + 'static,
    ) {
        self.enqueue(request, on_answer);
    }

    fn enqueue<R: Request>(
        &self,
        request: &R,
        on_answer: impl FnOnce(Result<R::Reply, Failure>) + Send + 'static,
    ) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let line = Message::request(id, request).to_line();
        if line.len() > api::MAX_REQUEST_BYTES {
            on_answer(Err(Failure::new("Request too large. Send smaller chunks.")));
            return id;
        }
        let on_answer: OnAnswer = Box::new(move |answer| {
            on_answer(answer.and_then(|value| {
                serde_json::from_value(value)
                    .map_err(|e| Failure::new(format!("unexpected answer: {e}")))
            }));
        });
        {
            let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
            if waiting.as_ref().is_some_and(|map| map.len() >= MAX_PENDING) {
                drop(waiting);
                on_answer(Err(Failure::new(
                    "Too many pending requests. Wait for the engine and retry.",
                )));
                return id;
            }
            let Some(waiting) = waiting.as_mut() else {
                drop(waiting);
                on_answer(Err(closed()));
                return id;
            };
            waiting.insert(id, on_answer);
        }
        if let Err(error) = self.writer.try_send(line)
            && let Some(callback) = self.remove(id)
        {
            callback(Err(match error {
                TrySendError::Full(_) => {
                    Failure::new("Request queue full. Wait for the engine and retry.")
                }
                TrySendError::Disconnected(_) => closed(),
            }));
        }
        id
    }

    fn remove(&self, id: u64) -> Option<OnAnswer> {
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()?
            .remove(&id)
    }

    pub fn call<R: Request>(&self, request: &R) -> Result<R::Reply, Failure>
    where
        R::Reply: Send + 'static,
    {
        self.call_until(request, || false)
    }

    /// Stops waiting locally. A write already in progress must finish on the engine.
    pub fn call_until<R: Request>(
        &self,
        request: &R,
        cancelled: impl Fn() -> bool,
    ) -> Result<R::Reply, Failure>
    where
        R::Reply: Send + 'static,
    {
        self.wait(request, time_limit(R::METHOD), cancelled)
    }

    fn wait<R: Request>(
        &self,
        request: &R,
        limit: Duration,
        cancelled: impl Fn() -> bool,
    ) -> Result<R::Reply, Failure>
    where
        R::Reply: Send + 'static,
    {
        if cancelled() {
            return Err(Failure::new("cancelled"));
        }
        let (sender, receiver) = channel();
        let id = self.enqueue(request, move |answer| {
            sender.send(answer).ok();
        });
        let start = Instant::now();
        loop {
            let left = limit.saturating_sub(start.elapsed());
            match receiver.recv_timeout(left.min(Duration::from_millis(50))) {
                Ok(answer) => return answer,
                Err(RecvTimeoutError::Disconnected) => return Err(closed()),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if cancelled() || start.elapsed() >= limit {
                self.remove(id);
                let why = if start.elapsed() >= limit {
                    TIMED_OUT
                } else {
                    "Cancelled"
                };
                return Err(Failure::new(format!(
                    "{why} waiting for {}. The operation may still be running. Check status before retrying.",
                    R::METHOD
                )));
            }
        }
    }
}

fn time_limit(method: &str) -> Duration {
    Duration::from_secs(match method {
        // 16 MiB of a slow external flash take many minutes.
        api::RunBuild::METHOD
        | api::RunTests::METHOD
        | api::UpdateDevice::METHOD
        | api::SaveMemory::METHOD
        | api::CompareMemory::METHOD
        | api::FindMemory::METHOD
        | api::FillMemory::METHOD => 3600,
        api::WriteProgram::METHOD | api::EraseChip::METHOD | api::Connect::METHOD => 600,
        // macOS may ask the user first, and the device must be found.
        api::ListBluetooth::METHOD | api::ListDeviceImages::METHOD => 150,
        _ => 60,
    })
}

fn write(mut writer: &Stream, queue: std::sync::mpsc::Receiver<String>) {
    for line in queue {
        if writer.write_all(line.as_bytes()).is_err() {
            return;
        }
    }
    // All copies of the client are gone. The reading thread still holds the
    // connection, so the engine has to close it.
    writer
        .write_all(Message::goodbye().to_line().as_bytes())
        .ok();
}

fn receive(message: Message, waiting: &Waiting, on_event: &impl Fn(Event)) {
    let Some(id) = message.id else {
        if let Some(event) = message.into_event() {
            on_event(event);
        }
        return;
    };
    let answer = {
        let mut waiting = waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.as_mut().and_then(|waiting| waiting.remove(&id))
    };
    if let Some(answer) = answer {
        answer(match message.error {
            Some(error) => Err(error),
            None => Ok(message.result.unwrap_or_default()),
        });
    }
}

/// On Windows, a new process gets each handle that allows it, also the output of
/// this one. Who reads that output would then wait until the engine ends.
#[cfg(windows)]
fn keep_own_output() {
    use std::os::windows::io::AsRawHandle as _;
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    let handles = [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ];
    for handle in handles {
        // SAFETY: the handles belong to this process and stay open. A program
        // without a console has none, which the function reports as an error.
        unsafe { SetHandleInformation(handle.cast(), HANDLE_FLAG_INHERIT, 0) };
    }
}

/// Starts this program again as the engine, independent of this process.
fn start(folder: &Path) -> io::Result<Stream> {
    let program = std::env::current_exe()?;
    let mut command = Command::new(&program);
    // Windows removes and renames no folder that a program works in, and the
    // engine stays longer than the one who started it.
    if let Some(own) = program.parent() {
        command.current_dir(own);
    }
    if let Some(settings) = std::env::var_os("BLINKWRIGHT_CONFIG") {
        command.env("BLINKWRIGHT_CONFIG", std::path::absolute(settings)?);
    }
    command
        .arg(ENGINE_ARGUMENT)
        .arg(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        // Ctrl+C in the terminal must not end it.
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
        keep_own_output();
    }
    let mut child = command.spawn()?;
    let begin = Instant::now();
    loop {
        match engine::connect_socket(folder) {
            Ok(stream) => return Ok(stream),
            Err(error) if begin.elapsed() > START_TIME => return Err(error),
            Err(_) => {}
        }
        // Another client can have started one at the same time, so a failure
        // of this one is no error yet.
        child.try_wait().ok();
        thread::sleep(Duration::from_millis(10));
    }
}

/// Runs the engine if this program was started for that. Returns `None` in a
/// normal start.
pub fn run_engine() -> Option<io::Result<()>> {
    if let Some(allowed) = engine::check_bluetooth() {
        return Some(allowed);
    }
    if let Some(written) = engine::write_test() {
        return Some(written.map_err(io::Error::other));
    }
    let mut arguments = std::env::args_os().skip(1);
    let mode = arguments.next()?;
    if mode == engine::JLINK_HELPER {
        return Some(engine::serve_jlink());
    }
    if mode != ENGINE_ARGUMENT {
        return None;
    }
    let folder = arguments.next()?;
    tools::let_signals_through();
    Some(engine::serve(Path::new(&folder)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::GetStatus;

    #[cfg(unix)]
    #[test]
    fn an_engine_leaves_no_address_behind() {
        let folder = std::env::temp_dir().join(format!("blinkwright-left-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let served = folder.clone();
        let engine = thread::spawn(move || engine::serve(&served));
        let begin = Instant::now();
        let client = loop {
            match Client::connect_existing(&folder, |_| {}) {
                Ok(client) => break client,
                Err(error) => assert!(begin.elapsed() < START_TIME, "{error}"),
            }
            thread::sleep(Duration::from_millis(5));
        };
        let address = engine::address(&folder).unwrap();
        assert!(address.exists());
        client.call(&api::Shutdown {}).unwrap();
        engine.join().unwrap().unwrap();
        assert!(!address.exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_stalled_writer_cannot_accumulate_requests_or_callbacks() {
        let (writer, lines) = sync_channel(1);
        let client = Client {
            writer,
            waiting: Arc::new(Mutex::new(Some(HashMap::new()))),
            next: Arc::new(AtomicU64::new(1)),
        };
        client.request(&GetStatus {}, |_| {});
        let full = client.call(&GetStatus {}).unwrap_err();
        assert!(full.message.contains("queue full"));
        assert!(client.remove(2).is_none());
        for _ in 1..MAX_PENDING {
            lines.try_recv().unwrap();
            client.request(&GetStatus {}, |_| {});
        }
        let busy = client.call(&GetStatus {}).unwrap_err();
        assert!(busy.message.contains("pending requests"));
    }

    #[test]
    fn waits_longer_for_work_on_much_memory() {
        let minute = Duration::from_secs(60);
        assert_eq!(time_limit(GetStatus::METHOD), minute);
        for method in [api::SaveMemory::METHOD, api::CompareMemory::METHOD] {
            assert!(time_limit(method) > 10 * minute);
        }
    }

    #[test]
    fn timeout_forgets_callback_and_ignores_late_reply() {
        let (writer, lines) = sync_channel(1);
        let client = Client {
            writer,
            waiting: Arc::new(Mutex::new(Some(HashMap::new()))),
            next: Arc::new(AtomicU64::new(1)),
        };
        let failure = client
            .wait(&GetStatus {}, Duration::ZERO, || false)
            .unwrap_err();
        assert!(failure.message.contains("before retrying"));
        assert!(lines.try_recv().is_ok());
        assert!(client.remove(1).is_none());
        receive(
            Message::response(1, Ok(serde_json::Value::Null)),
            &client.waiting,
            &|_| panic!(),
        );
        assert!(client.call_until(&GetStatus {}, || true).is_err());
        assert!(lines.try_recv().is_err());
    }
}
