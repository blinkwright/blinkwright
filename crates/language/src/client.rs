//! A small Language Server Protocol client over standard input and output.

use std::{
    collections::HashMap,
    fmt,
    io::{self, BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use futures_channel::oneshot;
use lsp_types::{
    Diagnostic, NumberOrString, PublishDiagnosticsParams,
    notification::{Notification, PublishDiagnostics},
    request::Request,
};
use serde_json::{Value, json};

use crate::uri_to_path;

const INITIALIZE_ID: i64 = 0;
/// Protects against a broken length header.
const MAX_MESSAGE: usize = 256 * 1024 * 1024;

#[derive(Debug)]
pub enum Error {
    /// The server has ended.
    Closed,
    /// The server refused the request.
    Server(String),
    /// The reply did not have the expected form.
    Reply(serde_json::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => write!(f, "the language server has ended"),
            Self::Server(message) => write!(f, "{message}"),
            Self::Reply(error) => write!(f, "unexpected reply: {error}"),
        }
    }
}

impl std::error::Error for Error {}

/// Something the server reports on its own.
#[derive(Debug)]
pub enum Event {
    Diagnostics {
        path: PathBuf,
        version: Option<i32>,
        diagnostics: Vec<Diagnostic>,
    },
    /// The server ended without being asked to.
    Closed,
}

type Reply = oneshot::Sender<Result<Value, Error>>;

enum Outgoing {
    Message(Value),
    Stop,
}

pub struct Client {
    outgoing: mpsc::Sender<Outgoing>,
    pending: Arc<Mutex<HashMap<i64, Reply>>>,
    next_id: AtomicI64,
    child: Option<Child>,
}

impl Client {
    /// Starts a server. Messages sent before it is ready wait in a queue.
    pub fn start(
        command: &mut Command,
        initialize: Value,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> io::Result<Self> {
        tools::let_signals_through();
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut input = child.stdin.take().expect("stdin is piped");
        let output = child.stdout.take().expect("stdout is piped");

        let (outgoing, queue) = mpsc::channel();
        let (ready, is_ready) = mpsc::channel();
        let pending = Arc::new(Mutex::new(HashMap::<i64, Reply>::new()));

        // Writing happens on its own thread, so a busy server never blocks
        // the user interface.
        thread::spawn(move || {
            let request = json!({
                "jsonrpc": "2.0",
                "id": INITIALIZE_ID,
                "method": "initialize",
                "params": initialize,
            });
            if write(&mut input, &request).is_err() || is_ready.recv().is_err() {
                return;
            }
            let initialized = json!({"jsonrpc": "2.0", "method": "initialized", "params": {}});
            let mut result = write(&mut input, &initialized);
            while let (Ok(()), Ok(outgoing)) = (&result, queue.recv()) {
                match outgoing {
                    Outgoing::Message(message) => result = write(&mut input, &message),
                    Outgoing::Stop => {
                        let exit = json!({"jsonrpc": "2.0", "method": "exit"});
                        write(&mut input, &exit).ok();
                        return;
                    }
                }
            }
        });

        let replies = outgoing.clone();
        let waiting = pending.clone();
        thread::spawn(move || {
            let mut output = BufReader::new(output);
            while let Ok(message) = read(&mut output) {
                receive(message, &waiting, &ready, &replies, &on_event);
            }
            // Dropping the senders tells every waiting request.
            waiting.lock().unwrap().clear();
            on_event(Event::Closed);
        });

        Ok(Self {
            outgoing,
            pending,
            next_id: AtomicI64::new(INITIALIZE_ID + 1),
            child: Some(child),
        })
    }

    pub fn notify<N: Notification>(&self, params: N::Params) {
        self.send(json!({"jsonrpc": "2.0", "method": N::METHOD, "params": params}));
    }

    /// Dropping the returned future cancels the request.
    pub fn request<R: Request>(
        &self,
        params: R::Params,
    ) -> impl Future<Output = Result<R::Result, Error>> + Send + use<R>
    where
        R::Result: Send + 'static,
    {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, sender);
        self.send(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": R::METHOD,
            "params": params,
        }));
        let cancel = Cancel {
            id,
            pending: self.pending.clone(),
            outgoing: self.outgoing.clone(),
        };
        async move {
            let reply = receiver.await.map_err(|_| Error::Closed)?;
            drop(cancel);
            serde_json::from_value(reply?).map_err(Error::Reply)
        }
    }

    fn send(&self, message: Value) {
        // Fails only after the server ended, which `Event::Closed` reports.
        self.outgoing.send(Outgoing::Message(message)).ok();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.outgoing.send(Outgoing::Stop).ok();
        let Some(mut child) = self.child.take() else {
            return;
        };
        thread::spawn(move || {
            for _ in 0..20 {
                if !matches!(child.try_wait(), Ok(None)) {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
            child.kill().ok();
            child.wait().ok();
        });
    }
}

struct Cancel {
    id: i64,
    pending: Arc<Mutex<HashMap<i64, Reply>>>,
    outgoing: mpsc::Sender<Outgoing>,
}

impl Drop for Cancel {
    fn drop(&mut self) {
        if self.pending.lock().unwrap().remove(&self.id).is_some() {
            let cancel = json!({
                "jsonrpc": "2.0",
                "method": "$/cancelRequest",
                "params": {"id": self.id},
            });
            self.outgoing.send(Outgoing::Message(cancel)).ok();
        }
    }
}

fn receive(
    mut message: Value,
    pending: &Mutex<HashMap<i64, Reply>>,
    ready: &mpsc::Sender<()>,
    outgoing: &mpsc::Sender<Outgoing>,
    on_event: &impl Fn(Event),
) {
    let method = message["method"].as_str().map(str::to_owned);
    match (method, message["id"].as_i64()) {
        (None, Some(INITIALIZE_ID)) => {
            ready.send(()).ok();
        }
        (None, Some(id)) => {
            let Some(reply) = pending.lock().unwrap().remove(&id) else {
                return;
            };
            let result = match message["error"]["message"].as_str() {
                Some(error) => Err(Error::Server(error.into())),
                None => Ok(message["result"].take()),
            };
            reply.send(result).ok();
        }
        (Some(method), None) if method == PublishDiagnostics::METHOD => {
            let Ok(params) =
                serde_json::from_value::<PublishDiagnosticsParams>(message["params"].take())
            else {
                return;
            };
            if let Some(path) = uri_to_path(&params.uri) {
                on_event(Event::Diagnostics {
                    path,
                    version: params.version,
                    diagnostics: of_the_source(params.diagnostics),
                });
            }
        }
        (Some(_), None) => {}
        // The server asks something. We announce no such ability, but an
        // answer is required.
        (Some(_), Some(_)) => {
            let reply = json!({"jsonrpc": "2.0", "id": message["id"], "result": null});
            outgoing.send(Outgoing::Message(reply)).ok();
        }
        (None, None) => {}
    }
}

/// Without what clangd says about options that only GCC has. The program is
/// right, and nobody can change it in the source.
fn of_the_source(mut all: Vec<Diagnostic>) -> Vec<Diagnostic> {
    const OPTIONS: [&str; 2] = ["drv_unknown_argument", "drv_unsupported_opt"];
    all.retain(|one| match &one.code {
        Some(NumberOrString::String(code)) => !OPTIONS.iter().any(|name| code.starts_with(name)),
        _ => true,
    });
    all
}

fn write(output: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    write!(output, "Content-Length: {}\r\n\r\n", body.len())?;
    output.write_all(&body)?;
    output.flush()
}

fn read(input: &mut impl BufRead) -> io::Result<Value> {
    let invalid = |text| io::Error::new(io::ErrorKind::InvalidData, text);
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let length = length
        .filter(|length| *length <= MAX_MESSAGE)
        .ok_or_else(|| invalid("missing or wrong message length"))?;
    let mut body = vec![0; length];
    input.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_of_gcc_are_no_errors() {
        let all = json!([
            {"code": "drv_unknown_argument", "message": "unknown argument: '-fno-malloc-dce'"},
            {"code": "undeclared_var_use", "message": "x"},
            {"message": "without a code"},
        ]);
        let place = json!({"line": 0, "character": 0});
        let all = all.as_array().unwrap().iter().map(|one| {
            let mut one = one.clone();
            one["range"] = json!({"start": place, "end": place});
            serde_json::from_value(one).unwrap()
        });
        let left = of_the_source(all.collect());
        let left: Vec<_> = left.iter().map(|one| one.message.as_str()).collect();
        assert_eq!(left, ["x", "without a code"]);
    }

    #[test]
    fn messages_survive_framing() {
        let message = json!({"method": "x", "params": "più"});
        let mut bytes = Vec::new();
        write(&mut bytes, &message).unwrap();
        write(&mut bytes, &json!(2)).unwrap();
        let mut input = io::Cursor::new(bytes);
        assert_eq!(read(&mut input).unwrap(), message);
        assert_eq!(read(&mut input).unwrap(), json!(2));
        assert!(read(&mut input).is_err());
        assert!(read(&mut io::Cursor::new("Content-Length: 99999999999\r\n\r\n")).is_err());
    }
}
