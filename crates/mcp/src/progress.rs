//! Tells the program of the assistant that a long request still works, so that
//! it neither gives up nor starts the same thing again.

use std::{
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

use api::{UpdateProgress, UpdateStep};
use serde_json::{Value, json};

const EVERY: Duration = Duration::from_secs(2);
const LONGEST: usize = 160;

/// What is going on, as the last line of a build tells it.
#[derive(Clone, Default)]
pub(crate) struct Doing(Arc<Mutex<String>>);

impl Doing {
    pub fn says(&self, text: &str) {
        let mut lines = text.lines().rev().map(plain);
        if let Some(line) = lines.find(|line| !line.is_empty()) {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = line;
        }
    }

    pub fn updates(&self, progress: &UpdateProgress) {
        self.says(&match progress.step {
            UpdateStep::Comparing => "Reading what the device has".into(),
            UpdateStep::Sending => format!("Sending the program, {} %", progress.percent),
            UpdateStep::Preparing => "Telling the bootloader about the new program".into(),
            UpdateStep::Restarting => "The bootloader installs the new program".into(),
            UpdateStep::Keeping => "Keeping the new program".into(),
        });
    }

    pub fn forget(&self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    fn text(&self) -> String {
        let text = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        text.clone()
    }

    /// Goes on until the other end of `ended` is gone.
    pub fn tell(&self, token: &Value, outgoing: &Sender<Value>, ended: &Receiver<()>) {
        self.tell_every(EVERY, token, outgoing, ended);
    }

    fn tell_every(
        &self,
        every: Duration,
        token: &Value,
        outgoing: &Sender<Value>,
        ended: &Receiver<()>,
    ) {
        let start = Instant::now();
        while ended.recv_timeout(every) == Err(RecvTimeoutError::Timeout) {
            // Nobody knows how long a build takes, so there is no total. The
            // seconds only grow, as the protocol asks for.
            let mut params = json!({ "progressToken": token,
                "progress": start.elapsed().as_secs_f64() });
            let text = self.text();
            if !text.is_empty() {
                params["message"] = text.into();
            }
            let message = json!({ "jsonrpc": "2.0", "method": "notifications/progress",
                "params": params });
            if outgoing.send(message).is_err() {
                return;
            }
        }
    }
}

/// Without the colours of a terminal, and not longer than one line.
fn plain(line: &str) -> String {
    let mut text = String::new();
    let mut letters = line.chars();
    while let Some(letter) = letters.next() {
        if letter == '\u{1b}' {
            letters.by_ref().find(char::is_ascii_alphabetic);
        } else if !letter.is_control() {
            text.push(letter);
        }
    }
    text.trim().chars().take(LONGEST).collect()
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc::channel, thread};

    use super::*;

    #[test]
    fn keeps_the_last_line_without_colours() {
        let doing = Doing::default();
        doing.says("[1/9] Building a.c\n\u{1b}[32m[2/9] Building b.c\u{1b}[0m\n\n");
        assert_eq!(doing.text(), "[2/9] Building b.c");
        doing.says("\n");
        assert_eq!(doing.text(), "[2/9] Building b.c");
        doing.says(&"x".repeat(1000));
        assert_eq!(doing.text().len(), LONGEST);
    }

    #[test]
    fn grows_and_ends_with_the_request() {
        let (outgoing, told) = channel();
        let (work, ended) = channel();
        let doing = Doing::default();
        let teller = doing.clone();
        let every = Duration::from_millis(5);
        let thread = thread::spawn(move || {
            teller.tell_every(every, &json!("t"), &outgoing, &ended);
        });
        let first = told.recv().unwrap();
        assert!(first["params"].get("message").is_none(), "{first}");
        doing.says("[3/9] Linking");
        let mut last = first["params"]["progress"].as_f64().unwrap();
        loop {
            let next = told.recv().unwrap();
            let now = next["params"]["progress"].as_f64().unwrap();
            assert!(now > last && next["params"]["progressToken"] == "t");
            last = now;
            if next["params"]["message"] == "[3/9] Linking" {
                break;
            }
        }
        drop(work);
        thread.join().unwrap();
        while told.try_recv().is_ok() {}
        assert!(told.recv().is_err(), "nothing comes after the end");
    }
}
