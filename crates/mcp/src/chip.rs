//! The connection to the engine, and what happened there since the last look.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use api::{BeCareful, Event, GetStatus, Request, Sample, State};
use client::Client;
use serde_json::Value;

use crate::Cancelled;

pub type Result<T> = std::result::Result<T, String>;

/// More text is lost from its beginning.
const MOST_LINES: usize = 5000;
const CHECK: Duration = Duration::from_millis(20);

#[derive(Default)]
struct Seen {
    closed: bool,
    states: VecDeque<State>,
    samples: Vec<Sample>,
    /// Finished lines from the program, and the one that still grows.
    log: VecDeque<String>,
    open: String,
    build: String,
}

impl Seen {
    fn receive(&mut self, event: Event) {
        match event {
            Event::State(state) => self.states.push_back(state),
            Event::Samples(samples) => self.samples.extend(samples.points),
            Event::Log(api::Log { text, .. }) | Event::Received(api::Output { text }) => {
                self.open.push_str(&text);
                while let Some(end) = self.open.find('\n') {
                    let line: String = self.open.drain(..=end).collect();
                    self.log.push_back(line.trim_end().to_owned());
                }
            }
            Event::Messages(messages) => {
                self.log.extend(messages.into_iter().map(|m| m.text));
            }
            Event::Output(output) => self.build.push_str(&output.text),
            Event::Serial(state) => self
                .log
                .extend(Some(state.problem).filter(|p| !p.is_empty())),
            Event::Breakpoints(_) | Event::Watchpoints(_) => {}
            Event::Dropped(count) => {
                let warning = format!("Engine skipped {count} events. Reduce the data rate.");
                self.build.push_str(&format!("{warning}\n"));
                self.log.push_back(warning);
            }
            Event::Closed => self.closed = true,
        }
        while self.log.len() > MOST_LINES {
            self.log.pop_front();
        }
        while self.states.len() > MOST_LINES {
            self.states.pop_front();
        }
    }
}

pub struct Chip {
    folder: PathBuf,
    client: Option<Client>,
    seen: Arc<Mutex<Seen>>,
    cancelled: Cancelled,
    /// The request that is answered now.
    request: Value,
}

impl Chip {
    pub fn new(folder: &Path, cancelled: Cancelled) -> Self {
        Self {
            folder: folder.to_owned(),
            client: None,
            seen: Arc::default(),
            cancelled,
            request: Value::Null,
        }
    }

    pub fn answers(&mut self, request: Value) {
        self.request = request;
    }

    /// Files of the project can be given without its folder.
    pub fn path(&self, file: &str) -> PathBuf {
        let path = self.folder.join(file);
        path.canonicalize().unwrap_or(path)
    }

    fn seen<T>(&self, look: impl FnOnce(&mut Seen) -> T) -> T {
        look(&mut self.seen.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn client(&mut self) -> Result<Client> {
        if let Some(client) = &self.client
            && !self.seen(|seen| seen.closed)
        {
            return Ok(client.clone());
        }
        let seen = Arc::new(Mutex::new(Seen::default()));
        self.seen = seen.clone();
        let on_event = move |event| {
            let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
            seen.receive(event);
        };
        let client = Client::connect(&self.folder, on_event)
            .map_err(|error| format!("the debug engine does not start: {error}"))?;
        client
            .call(&BeCareful {})
            .map_err(|failure| failure.message)?;
        self.client = Some(client.clone());
        Ok(client)
    }

    pub fn ask<R: Request>(&mut self, request: R) -> Result<R::Reply>
    where
        R::Reply: Send + 'static,
    {
        let client = self.client()?;
        let cancelled = || self.cancelled.contains(&self.request);
        let result = client.call_until(&request, cancelled);
        if R::METHOD == api::RunBuild::METHOD && cancelled() && result.is_err() {
            // The server processes one tools/call at a time. Never cancel a
            // different client's build when this request lost the race.
            client.request(&api::CancelBuild { own_only: true }, |_| {});
        }
        result.map_err(|failure| failure.message)
    }

    fn check_cancelled(&self) -> Result<()> {
        if self.cancelled.contains(&self.request) {
            return Err("cancelled".into());
        }
        Ok(())
    }

    /// States from before must not look like the result of the next request.
    pub fn forget_states(&mut self) -> Result<()> {
        // A new connection begins with the present state, which comes before
        // this answer.
        self.ask(GetStatus {})?;
        self.seen(|seen| seen.states.clear());
        Ok(())
    }

    /// Waits until the program stands still. `None` if it still runs after
    /// this time.
    pub fn wait_for_stop(&mut self, time: Duration) -> Result<Option<State>> {
        let end = Instant::now() + time;
        loop {
            let next = self.seen(|seen| seen.states.pop_front());
            match next {
                Some(state @ State::Halted(_)) => return Ok(Some(state)),
                Some(State::Disconnected) => {
                    return Err("the connection to the chip is lost".into());
                }
                Some(_) => continue,
                None => {}
            }
            if self.seen(|seen| seen.closed) {
                return Err("the engine has ended".into());
            }
            self.check_cancelled()?;
            if Instant::now() >= end {
                return Ok(None);
            }
            std::thread::sleep(CHECK);
        }
    }

    pub fn collect_samples(&mut self, time: Duration) -> Result<Vec<Sample>> {
        self.seen(|seen| seen.samples.clear());
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.check_cancelled()?;
            std::thread::sleep(CHECK.min(end.saturating_duration_since(Instant::now())));
        }
        Ok(self.seen(|seen| std::mem::take(&mut seen.samples)))
    }

    /// New lines from the program, and how many older ones are left out.
    pub fn take_log(&mut self, most: usize) -> Result<(Vec<String>, usize)> {
        // Listening starts with the connection.
        self.client()?;
        Ok(self.seen(|seen| {
            let skipped = seen.log.len().saturating_sub(most);
            let lines = seen.log.drain(..).skip(skipped).collect();
            (lines, skipped)
        }))
    }

    pub fn take_build_output(&mut self) -> String {
        self.seen(|seen| std::mem::take(&mut seen.build))
    }
}
