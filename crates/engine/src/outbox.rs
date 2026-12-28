//! One FIFO per client. Keep the order of samples, state changes and replies,
//! but leave room for control traffic even if the client stops reading.
use std::{
    collections::VecDeque,
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use api::{Event, Message};

const STREAM_LINES: usize = 256;
const STREAM_BYTES: usize = 2 * 1024 * 1024;
const MAX_LINES: usize = 4096;
// Allow a hex-encoded 16 MiB memory read alongside pending events.
const MAX_BYTES: usize = 64 * 1024 * 1024;

enum Item {
    Line(Arc<str>),
    Gap(u64),
}

#[derive(Default)]
struct Queue {
    items: VecDeque<Item>,
    bytes: usize,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    ready: Condvar,
    disconnected: Arc<AtomicBool>,
}

pub(crate) struct Outbox(Arc<Shared>);
pub(crate) struct Reader(Arc<Shared>);

pub(crate) fn channel() -> (Outbox, Reader) {
    let shared = Arc::default();
    (Outbox(Arc::clone(&shared)), Reader(shared))
}

impl Outbox {
    /// The socket threads can signal a disconnect while the worker is reading memory.
    pub fn disconnected(&self) -> Arc<AtomicBool> {
        self.0.disconnected.clone()
    }

    /// False retires this client. Never continue a session without its replies.
    pub fn push(&self, line: Arc<str>, streaming: bool) -> bool {
        let mut q = self.0.queue.lock().unwrap_or_else(PoisonError::into_inner);
        if q.closed {
            return false;
        }
        let bytes = q.bytes.saturating_add(line.len());
        if streaming && (bytes > STREAM_BYTES || q.items.len() >= STREAM_LINES) {
            if let Some(Item::Gap(count)) = q.items.back_mut() {
                *count = count.saturating_add(1);
                return true;
            }
            if q.items.len() >= MAX_LINES {
                return false;
            }
            q.items.push_back(Item::Gap(1));
        } else {
            if bytes > MAX_BYTES || q.items.len() >= MAX_LINES {
                return false;
            }
            q.items.push_back(Item::Line(line));
            q.bytes = bytes;
        }
        self.0.ready.notify_one();
        true
    }
}

impl Reader {
    pub fn next(&self) -> Option<Arc<str>> {
        let q = self.0.queue.lock().unwrap_or_else(PoisonError::into_inner);
        let mut q = self
            .0
            .ready
            .wait_while(q, |q| !q.closed && q.items.is_empty())
            .unwrap_or_else(PoisonError::into_inner);
        match q.items.pop_front()? {
            Item::Line(line) => {
                q.bytes -= line.len();
                Some(line)
            }
            Item::Gap(count) => {
                drop(q);
                Some(Message::event(&Event::Dropped(count)).to_line().into())
            }
        }
    }
}

impl Drop for Outbox {
    fn drop(&mut self) {
        self.0.disconnected.store(true, Ordering::Release);
        self.0
            .queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .closed = true;
        self.0.ready.notify_one();
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.0.disconnected.store(true, Ordering::Release);
        self.0
            .queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .closed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_either_side_cancels_only_its_own_queries() {
        let (one, reader) = channel();
        let (two, _other) = channel();
        let first = one.disconnected();
        let second = two.disconnected();
        drop(reader);
        assert!(first.load(Ordering::Acquire));
        assert!(!second.load(Ordering::Acquire));
        drop(two);
        assert!(second.load(Ordering::Acquire));
    }

    #[test]
    fn slow_reader_gets_gap_before_reply_and_recovers() {
        let (sender, reader) = channel();
        let data: Arc<str> = "sample".into();
        for _ in 0..STREAM_LINES + 100_000 {
            assert!(sender.push(data.clone(), true));
        }
        assert!(sender.push("reply".into(), false));
        for _ in 0..STREAM_LINES {
            assert_eq!(reader.next().unwrap(), data);
        }
        let gap: Message = serde_json::from_str(&reader.next().unwrap()).unwrap();
        assert_eq!(gap.into_event(), Some(Event::Dropped(100_000)));
        assert_eq!(&*reader.next().unwrap(), "reply");
        assert!(sender.push(data.clone(), true));
        drop(sender);
        assert_eq!(reader.next().unwrap(), data);
        assert!(reader.next().is_none());
    }

    #[test]
    fn stream_budget_is_in_bytes_too() {
        let (sender, reader) = channel();
        let line: Arc<str> = "a".repeat(STREAM_BYTES).into();
        assert!(sender.push(line.clone(), true));
        assert!(sender.push("extra".into(), true));
        assert_eq!(reader.next().unwrap(), line);
        let gap: Message = serde_json::from_str(&reader.next().unwrap()).unwrap();
        assert_eq!(gap.into_event(), Some(Event::Dropped(1)));
        assert!(sender.push(line, true));
        drop(reader);
        assert!(!sender.push("reply".into(), false));
    }
}
