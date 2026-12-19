//! Talks to the engine of a project, and starts it when there is none.

use std::{
    collections::HashMap,
    io::{self, BufRead as _, BufReader, Write as _},
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc::{Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

use api::{Event, Failure, GetStatus, Message, Request, Shutdown};
use interprocess::local_socket::Stream;

/// The hidden argument that makes a program run as the engine.
pub const ENGINE_ARGUMENT: &str = "engine";
const START_TIME: Duration = Duration::from_secs(5);

type Answer = Result<serde_json::Value, Failure>;
type OnAnswer = Box<dyn FnOnce(Answer) + Send>;
type Waiting = Arc<Mutex<Option<HashMap<u64, OnAnswer>>>>;

/// A connection to the engine. Copies share it.
#[derive(Clone)]
pub struct Client {
    writer: Sender<String>,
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
        let folder = folder.canonicalize()?;
        let stream = match engine::connect_socket(&folder) {
            Ok(stream) if same_version(&folder) => stream,
            Ok(_) => {
                // An engine from before an update.
                shut_down(&folder);
                start(&folder)?
            }
            Err(_) => start(&folder)?,
        };
        Ok(Self::new(stream, on_event))
    }

    /// Connects only if the project has an engine already.
    pub fn connect_existing(
        folder: &Path,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> io::Result<Self> {
        Ok(Self::new(
            engine::connect_socket(&folder.canonicalize()?)?,
            on_event,
        ))
    }

    fn new(stream: Stream, on_event: impl Fn(Event) + Send + 'static) -> Self {
        let stream = Arc::new(stream);
        let (lines, queue) = channel::<String>();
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
                receive(message, &answers, &on_event);
            }
            let left = answers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            for answer in left.into_iter().flat_map(HashMap::into_values) {
                answer(Err(closed()));
            }
            on_event(Event::Closed);
        });
        Self {
            writer: lines,
            waiting,
            next: Arc::new(AtomicU64::new(1)),
        }
    }

    /// Sends a request. `on_answer` is called from another thread.
    pub fn request<R: Request>(
        &self,
        request: &R,
        on_answer: impl FnOnce(Result<R::Reply, Failure>) + Send + 'static,
    ) {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let on_answer: OnAnswer = Box::new(move |answer| {
            on_answer(answer.and_then(|value| {
                serde_json::from_value(value)
                    .map_err(|e| Failure::new(format!("unexpected answer: {e}")))
            }));
        });
        {
            let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(waiting) = waiting.as_mut() else {
                drop(waiting);
                return on_answer(Err(closed()));
            };
            waiting.insert(id, on_answer);
        }
        // If the thread is gone, the reader answers with an error soon.
        self.writer
            .send(Message::request(id, request).to_line())
            .ok();
    }

    /// Sends a request and waits for the answer.
    pub fn call<R: Request>(&self, request: &R) -> Result<R::Reply, Failure>
    where
        R::Reply: Send + 'static,
    {
        let (sender, receiver) = channel();
        self.request(request, move |answer| {
            sender.send(answer).ok();
        });
        receiver.recv().unwrap_or_else(|_| Err(closed()))
    }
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

fn same_version(folder: &Path) -> bool {
    let Ok(client) = Client::connect_existing(folder, |_| {}) else {
        return false;
    };
    match client.call(&GetStatus {}) {
        Ok(status) => status.version == api::VERSION,
        // Any other version may not even understand the question. A wrong
        // project file is an error that the user will see later.
        Err(failure) => failure.code == Failure::FAILED,
    }
}

fn shut_down(folder: &Path) {
    if let Ok(client) = Client::connect_existing(folder, |_| {}) {
        client.call(&Shutdown {}).ok();
    }
    let begin = Instant::now();
    while engine::connect_socket(folder).is_ok() && begin.elapsed() < START_TIME {
        thread::sleep(Duration::from_millis(20));
    }
}

/// Starts this program again as the engine, independent of this process.
fn start(folder: &Path) -> io::Result<Stream> {
    let mut command = Command::new(std::env::current_exe()?);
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
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next()? != ENGINE_ARGUMENT {
        return None;
    }
    let folder = arguments.next()?;
    Some(engine::serve(Path::new(&folder)))
}
