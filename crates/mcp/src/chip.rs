//! The connection to the engine, and what happened there since the last look.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use api::{BeCareful, Event, Failure, GetStatus, Request, Sample, State};
use client::Client;
use serde_json::Value;

use crate::{
    Cancelled,
    history::{History, Recording},
    progress::Doing,
    question::{Question, User},
};

pub type Result<T> = std::result::Result<T, String>;

/// More text is lost from its beginning.
const MOST_LINES: usize = 5000;
const CHECK: Duration = Duration::from_millis(20);
const ENDED: &str = "the connection to the chip has ended";

#[derive(Default)]
struct Seen {
    closed: bool,
    states: VecDeque<State>,
    /// Why the last connection ended, if nobody asked for it.
    lost: Option<String>,
    recording: Option<Recording>,
    history: History,
}

impl Seen {
    fn receive(&mut self, event: Event) {
        match event {
            Event::State(state) => self.states.push_back(state),
            Event::Lost(why) => {
                self.history.line(&why);
                self.lost = Some(why);
            }
            Event::Samples(samples) => {
                if let Some(recording) = &mut self.recording {
                    recording.extend(samples.points);
                }
            }
            Event::Log(api::Log { text, .. }) | Event::Received(api::Output { text }) => {
                self.history.text(&text);
            }
            Event::Messages(messages) => {
                for message in messages {
                    self.history.line(&message.text);
                }
            }
            Event::Output(output) => self.history.output(&output.text),
            Event::Serial(state) if !state.problem.is_empty() => self.history.line(&state.problem),
            Event::Serial(_)
            | Event::Updating(_)
            | Event::Breakpoints(_)
            | Event::Watchpoints(_)
            | Event::Slots(_)
            | Event::Building
            | Event::Built(_)
            | Event::Action(_) => {}
            Event::Dropped(count) => {
                self.history.gap(count);
                if let Some(recording) = &mut self.recording {
                    recording.incomplete = true;
                }
            }
            Event::Closed => self.closed = true,
        }
        while self.states.len() > MOST_LINES {
            self.states.pop_front();
        }
    }
}

impl Seen {
    fn is_open(&self) -> Result<()> {
        if self.closed {
            return Err("The engine closed. Reconnect and try again.".into());
        }
        Ok(())
    }

    /// Somebody else can end the connection, or make a new one.
    fn has_chip(&self) -> Result<()> {
        self.is_open()?;
        if self.states.iter().all(State::is_connected) {
            return Ok(());
        }
        Err(self.lost.clone().unwrap_or_else(|| ENDED.into()))
    }
}

pub struct Chip {
    /// Where the server was started. It never works outside of it.
    root: PathBuf,
    /// The project: the same folder, or one inside.
    folder: PathBuf,
    client: Option<Client>,
    seen: Arc<Mutex<Seen>>,
    cancelled: Cancelled,
    /// The request that is answered now.
    request: Value,
    /// How the assistant calls itself.
    name: String,
    doing: Doing,
    pub(super) user: User,
}

impl Chip {
    pub(super) fn new(folder: &Path, cancelled: Cancelled, user: User) -> Self {
        Self {
            root: folder.to_owned(),
            folder: folder.to_owned(),
            client: None,
            seen: Arc::default(),
            cancelled,
            request: Value::Null,
            name: "an AI assistant".into(),
            doing: Doing::default(),
            user,
        }
    }

    pub(super) fn doing(&self) -> Doing {
        self.doing.clone()
    }

    /// Only the user can say yes to this.
    pub(super) fn ask_the_user(&mut self, question: &Question) -> Result<()> {
        self.doing.says("Waiting for the answer of the user");
        let is_cancelled = || self.cancelled.contains(&self.request);
        self.user.confirms(question, is_cancelled)
    }

    /// New projects are made here, whichever one is open.
    pub fn root(&self) -> PathBuf {
        dunce::canonicalize(&self.root).unwrap_or_else(|_| self.root.clone())
    }

    /// Works in another project from now on. The one before keeps its session.
    pub fn open_project(&mut self, folder: &str) -> Result<()> {
        let root = self.root();
        let new = dunce::canonicalize(root.join(folder))
            .map_err(|error| format!("{folder} cannot be opened: {error}"))?;
        if !new.starts_with(&root) {
            return Err(format!(
                "Only projects inside of {} can be opened. For another one, the user starts this \
                 server with its folder.",
                root.display()
            ));
        }
        if !new.is_dir() {
            return Err(format!("{folder} is no folder"));
        }
        if new != self.path(".") {
            self.folder = new;
            self.client = None;
        }
        Ok(())
    }

    /// Remembers who asks, from the `clientInfo` of the protocol.
    pub fn is_asked_by(&mut self, info: &Value) {
        let name = ["title", "name"].iter().find_map(|key| info[key].as_str());
        let Some(name) = name.filter(|name| !name.trim().is_empty() && *name != self.name) else {
            return;
        };
        self.name = name.into();
        if let Some(client) = &self.client {
            client.introduce_assistant(name);
        }
    }

    pub fn answers(&mut self, request: Value) {
        self.request = request;
    }

    /// Files of the project can be given without its folder.
    pub fn path(&self, file: &str) -> PathBuf {
        let path = self.folder.join(file);
        dunce::canonicalize(&path).unwrap_or(path)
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
        let doing = self.doing.clone();
        let on_event = move |event| {
            match &event {
                Event::Output(output) => doing.says(&output.text),
                Event::Updating(progress) => doing.updates(progress),
                _ => {}
            }
            let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
            seen.receive(event);
        };
        let client = Client::connect(&self.folder, on_event)
            .map_err(|error| format!("cannot reach the debug engine: {error}"))?;
        client.introduce_assistant(&self.name);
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
        self.try_to(request)?.map_err(|failure| failure.message)
    }

    /// For those who do something else after some failures.
    pub fn try_to<R: Request>(
        &mut self,
        request: R,
    ) -> Result<std::result::Result<R::Reply, Failure>>
    where
        R::Reply: Send + 'static,
    {
        let client = self.client()?;
        let cancelled = || self.cancelled.contains(&self.request);
        let result = client.call_until(&request, cancelled);
        let is_job = [api::RunBuild::METHOD, api::RunTests::METHOD].contains(&R::METHOD);
        if is_job && cancelled() && result.is_err() {
            // The server processes one tools/call at a time. Never cancel a
            // different client's build when this request lost the race.
            client.request(&api::CancelBuild { own_only: true }, |_| {});
        }
        Ok(result)
    }

    pub(super) fn check_cancelled(&self) -> Result<()> {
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
        self.seen(|seen| {
            seen.states.clear();
            seen.lost = None;
        });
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
                    let why = self.seen(|seen| seen.lost.take());
                    return Err(why.unwrap_or_else(|| ENDED.into()));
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

    pub fn listen(&mut self, time: Duration) -> Result<()> {
        self.client()?;
        self.wait_while(time, Seen::is_open)
    }

    /// For measurements, which are worth nothing without their end. They begin
    /// with [`Self::forget_states`].
    pub fn wait_with_chip(&self, time: Duration) -> Result<()> {
        self.wait_while(time, Seen::has_chip)
    }

    fn wait_while(&self, time: Duration, is_well: impl Fn(&Seen) -> Result<()>) -> Result<()> {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.check_cancelled()?;
            self.seen(|seen| is_well(seen))?;
            std::thread::sleep(CHECK.min(end.saturating_duration_since(Instant::now())));
        }
        Ok(())
    }

    pub fn collect_samples(
        &mut self,
        mut watch: api::SetWatch,
        time: Duration,
    ) -> Result<Vec<Sample>> {
        let client = self.client()?;
        self.seen(|seen| seen.recording = Some(Recording::default()));
        let result = client
            .call_until(&watch, || self.cancelled.contains(&self.request))
            .map_err(|failure| failure.message)
            .and_then(|_| self.wait_with_chip(time));
        // Cancellation must still remove the watch on the original connection.
        watch.expressions.clear();
        let stopped = if result.is_err() {
            client.request(&watch, |_| {});
            Ok(())
        } else {
            client.call(&watch).map_err(|failure| failure.message)
        };
        let recording = self.seen(|seen| seen.recording.take());
        result?;
        stopped?;
        recording
            .ok_or("The engine reconnected. Record again.")?
            .finish()
    }

    pub fn take_log(&mut self, most: usize) -> (Vec<String>, usize) {
        self.seen(|seen| seen.history.take_log(most))
    }

    pub fn take_build_output(&mut self) -> String {
        self.seen(|seen| seen.history.take_output())
    }
}

/// Programs of ST tell what they do, and hear that they should stop.
impl client::Follower for &Chip {
    fn is_cancelled(&self) -> bool {
        self.check_cancelled().is_err()
    }

    fn begins(&self, part: client::Part) {
        self.doing.says(match part {
            client::Part::Chip => "The program of ST starts and reads the chip",
            client::Part::Code => "The program of ST generates the code",
            client::Part::Prepare => "Preparing the project",
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_only_projects_inside_of_its_folder() {
        let folder = std::env::temp_dir().join(format!("blinkwright-open-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("work/first")).unwrap();
        std::fs::create_dir_all(folder.join("other")).unwrap();
        let (sender, _) = std::sync::mpsc::channel();
        let user = User::new(sender, crate::question::Answers::default());
        let mut chip = Chip::new(&folder.join("work"), Cancelled::default(), user);
        let root = chip.path(".");
        chip.open_project("first").unwrap();
        assert_eq!(chip.path("."), root.join("first"));
        for outside in [
            "..",
            "../other",
            "nothing",
            folder.join("other").to_str().unwrap(),
        ] {
            assert!(chip.open_project(outside).is_err(), "{outside}");
        }
        assert_eq!(chip.path("."), root.join("first"), "it stays where it was");
        chip.open_project(".").unwrap();
        assert_eq!(chip.path("."), root);
        std::fs::remove_dir_all(&folder).ok();
    }

    #[test]
    fn refuses_statistics_after_an_engine_gap() {
        let mut seen = Seen {
            recording: Some(Recording::default()),
            ..Default::default()
        };
        seen.receive(Event::Dropped(7));
        assert!(seen.recording.take().unwrap().finish().is_err());
        assert!(seen.history.take_log(1).0[0].contains("7"));
    }
}
