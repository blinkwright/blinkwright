//! Bound unread notifications without blocking the thread that also reads replies.
//! Both the synchronous CLI and the asynchronous GUI consume one ticket per entry.
use api::Event;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
};

const STREAM_LIMIT: usize = 1024;
const STREAM_BYTES: usize = 4 * 1024 * 1024;
const TOTAL_LIMIT: usize = 2048;
const TOTAL_BYTES: usize = 16 * 1024 * 1024;

#[derive(Default)]
struct Queue {
    entries: VecDeque<(Event, usize)>,
    bytes: usize,
    closed: bool,
}

pub struct Pending(Arc<Mutex<Queue>>);

impl Pending {
    pub fn take(self) -> Event {
        let mut queue = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (event, bytes) = queue.entries.pop_front().expect("one ticket per entry");
        queue.bytes -= bytes;
        event
    }
}

/// Also available for callers that supply their own event source.
pub fn buffered(send: impl Fn(Pending) + Send + 'static) -> impl Fn(Event) + Send {
    let enqueue = buffered_with_size(send);
    move |event| {
        let bytes = match &event {
            Event::Output(_) | Event::Received(_) | Event::Log(_) => 0,
            _ => serde_json::to_vec(&event).map_or(TOTAL_BYTES + 1, |v| v.len()),
        };
        enqueue(event, bytes);
    }
}

pub(crate) fn buffered_with_size(
    send: impl Fn(Pending) + Send + 'static,
) -> impl Fn(Event, usize) + Send {
    let queue = Arc::new(Mutex::new(Queue::default()));
    let sender = Mutex::new(Some(send));
    move |event, wire_bytes| {
        let mut q = queue.lock().unwrap_or_else(PoisonError::into_inner);
        if q.closed {
            return;
        }
        let bytes = match &event {
            Event::Output(o) | Event::Received(o) => o.text.len(),
            Event::Log(log) => log.text.len(),
            _ => wire_bytes,
        };
        let streaming = matches!(
            &event,
            Event::Output(_)
                | Event::Log(_)
                | Event::Received(_)
                | Event::Messages(_)
                | Event::Action(_)
        ) || matches!(&event, Event::Samples(samples) if samples.rate > 0.0);
        let total = q.bytes.saturating_add(bytes);
        let event = if streaming && (q.entries.len() >= STREAM_LIMIT || total > STREAM_BYTES) {
            Event::Dropped(1)
        } else {
            event
        };
        if let Event::Dropped(n) = event
            && let Some((Event::Dropped(count), _)) = q.entries.back_mut()
        {
            *count = count.saturating_add(n);
            return;
        }
        let event = if q.entries.len() >= TOTAL_LIMIT || (total > TOTAL_BYTES && !streaming) {
            // A stale debugger state is unsafe. End this subscription instead.
            Event::Closed
        } else {
            event
        };
        q.closed = matches!(event, Event::Closed);
        let retained = if matches!(event, Event::Closed | Event::Dropped(_)) {
            0
        } else {
            bytes
        };
        q.bytes += retained;
        q.entries.push_back((event, retained));
        let closed = q.closed;
        drop(q);
        let mut sender = sender.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(send) = sender.as_ref() {
            send(Pending(queue.clone()));
        }
        if closed {
            sender.take();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{Output, State};

    #[test]
    fn slow_consumer_sees_gaps_in_order_and_recovers() {
        let (tx, rx) = std::sync::mpsc::channel();
        let push = buffered(move |item| tx.send(item).unwrap());
        let output = || Event::Output(Output { text: "abc".into() });
        for _ in 0..STREAM_LIMIT + 5000 {
            push(output());
        }
        push(Event::Dropped(3));
        push(Event::State(State::Running));
        for _ in 0..STREAM_LIMIT {
            assert_eq!(rx.recv().unwrap().take(), output());
        }
        assert_eq!(rx.recv().unwrap().take(), Event::Dropped(5003));
        assert_eq!(rx.recv().unwrap().take(), Event::State(State::Running));
        push(Event::Output(Output {
            text: "x".repeat(STREAM_BYTES + 1),
        }));
        push(output());
        assert_eq!(rx.recv().unwrap().take(), Event::Dropped(1));
        assert_eq!(rx.recv().unwrap().take(), output());
    }

    #[test]
    fn large_event_budgets_use_the_received_bytes() {
        let (tx, rx) = std::sync::mpsc::channel();
        let send = buffered_with_size(move |item| tx.send(item).unwrap());
        send(Event::Messages(vec![]), STREAM_BYTES + 1);
        assert_eq!(rx.recv().unwrap().take(), Event::Dropped(1));
        send(Event::State(State::Running), TOTAL_BYTES + 1);
        assert_eq!(rx.recv().unwrap().take(), Event::Closed);
    }

    #[test]
    fn overflow_cannot_silently_discard_state_changes() {
        let (tx, rx) = std::sync::mpsc::channel();
        let push = buffered(move |item| tx.send(item).unwrap());
        for _ in 0..TOTAL_LIMIT + 10 {
            push(Event::State(State::Running));
        }
        let events: Vec<_> = rx.try_iter().map(Pending::take).collect();
        assert_eq!(events.len(), TOTAL_LIMIT + 1);
        assert_eq!(events.last(), Some(&Event::Closed));
    }
}
