//! Accepts clients and carries their messages to the worker.

use std::{
    io::{self, BufRead as _, BufReader, Read as _, Write as _},
    path::Path,
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        mpsc::{SyncSender, sync_channel},
    },
    thread,
    time::Duration,
};

use api::{Call, Failure, Message};
use interprocess::local_socket::{Stream, prelude::*};

use crate::{outbox, socket, worker::Worker};

pub(crate) type ClientId = u64;

/// A client that reads needs far less for its last lines.
const LAST_LINES: Duration = Duration::from_secs(2);

/// Counts the threads that still have lines for a client. The process must not
/// end before them, or the reply to its own end gets lost.
#[derive(Clone, Default)]
struct Writers(Arc<(Mutex<usize>, Condvar)>);

struct Writing(Writers);

impl Writers {
    fn begin(&self) -> Writing {
        *self.0.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Writing(self.clone())
    }

    /// Whether all have finished in this time.
    fn wait(&self, limit: Duration) -> bool {
        let count = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        let waited = self
            .0
            .1
            .wait_timeout_while(count, limit, |count| *count > 0);
        !waited.unwrap_or_else(PoisonError::into_inner).1.timed_out()
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        let Writers(shared) = &self.0;
        *shared.0.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        shared.1.notify_all();
    }
}

/// What reaches the worker.
pub(crate) enum Incoming {
    Joined(ClientId, outbox::Outbox),
    Left(ClientId),
    Call(ClientId, u64, Call),
    /// A line that is not a valid request.
    Wrong(ClientId, u64, Failure),
    Built(ClientId, u64, api::BuildReport),
    Tested(ClientId, u64, crate::Result<api::TestReport>),
    Updating(api::UpdateProgress),
    /// What a device answered over its serial port.
    Asked(ClientId, u64, crate::Result<serde_json::Value>),
    Chips(api::PreparedResult),
    Boards(ClientId, u64, crate::Result<Vec<api::BoardEntry>>),
    Configured(ClientId, u64, crate::Result<serde_json::Value>),
    /// The tools of the framework have written the program, or failed.
    Written(ClientId, u64, bool),
    /// From the serial port with this number, or why it was lost.
    Received(u64, std::result::Result<Vec<u8>, String>),
    Output(String),
}

/// Runs the engine for a project until nobody needs it.
pub fn serve(folder: &Path) -> io::Result<()> {
    let listener = socket::listen(folder)?;
    let (sender, receiver) = sync_channel(128);
    let accept = sender.clone();
    let writers = Writers::default();
    let all = writers.clone();
    thread::spawn(move || {
        for (id, stream) in listener.incoming().enumerate() {
            match stream {
                Ok(stream) => welcome(id as ClientId, stream, &accept, &all),
                Err(error) => eprintln!("a client could not connect: {error}"),
            }
        }
    });
    #[cfg(unix)]
    thread::spawn(socket::sweep);
    // This also closes the queues of all clients.
    Worker::new(folder, sender, receiver).run();
    socket::forget(folder);
    writers.wait(LAST_LINES);
    Ok(())
}

fn welcome(id: ClientId, stream: Stream, worker: &SyncSender<Incoming>, writers: &Writers) {
    let stream = Arc::new(stream);
    let (lines, queue) = outbox::channel();
    let disconnected = lines.disconnected();
    let writing = writers.begin();
    if worker.send(Incoming::Joined(id, lines)).is_err() {
        return;
    }
    let writer = stream.clone();
    let failed = worker.clone();
    thread::spawn(move || {
        let _writing = writing;
        #[cfg(unix)]
        let _ = writer.set_send_timeout(Some(Duration::from_secs(10)));
        if send(&writer, queue).is_err() {
            failed.send(Incoming::Left(id)).ok();
        }
        #[cfg(unix)]
        {
            let Stream::UdSocket(socket) = &*writer;
            let _ = rustix::net::shutdown(socket, rustix::net::Shutdown::Both);
        }
    });
    let worker = worker.clone();
    thread::spawn(move || {
        receive(id, BufReader::new(&*stream), &worker);
        disconnected.store(true, std::sync::atomic::Ordering::Release);
        worker.send(Incoming::Left(id)).ok();
    });
}

fn send(mut writer: &Stream, queue: outbox::Reader) -> io::Result<()> {
    while let Some(line) = queue.next() {
        writer.write_all(line.as_bytes())?;
    }
    Ok(())
}

fn receive(client: ClientId, mut reader: impl io::BufRead, worker: &SyncSender<Incoming>) {
    loop {
        let mut line = String::new();
        let Ok(size) = reader
            .by_ref()
            .take(api::MAX_REQUEST_BYTES as u64 + 1)
            .read_line(&mut line)
        else {
            break;
        };
        if size == 0 || size > api::MAX_REQUEST_BYTES || !line.ends_with('\n') {
            break;
        }
        if line.trim().is_empty() {
            continue;
        }
        let incoming = match serde_json::from_str::<Message>(&line) {
            Ok(message) if message.is_goodbye() => break,
            Ok(message) => {
                let id = message.id.unwrap_or(0);
                match Call::parse(&message.method.unwrap_or_default(), message.params) {
                    Ok(call) => Incoming::Call(client, id, call),
                    Err(failure) => Incoming::Wrong(client, id, failure),
                }
            }
            Err(error) => {
                Incoming::Wrong(client, 0, Failure::new(format!("not a message: {error}")))
            }
        };
        if worker.send(incoming).is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_waits_for_the_last_lines_but_not_forever() {
        let writers = Writers::default();
        assert!(writers.wait(Duration::ZERO));
        let writing = writers.begin();
        assert!(!writers.wait(Duration::from_millis(20)));
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            drop(writing);
        });
        assert!(writers.wait(Duration::from_secs(10)));
    }

    #[test]
    fn refuses_oversized_and_unterminated_requests() {
        let (sender, queue) = sync_channel(2);
        let line = Message::request(7, &api::GetStatus {}).to_line();
        receive(1, line.trim_end().as_bytes(), &sender);
        let huge = format!("{}{line}", " ".repeat(api::MAX_REQUEST_BYTES));
        receive(1, huge.as_bytes(), &sender);
        assert!(queue.try_recv().is_err());
        receive(1, line.as_bytes(), &sender);
        assert!(matches!(queue.try_recv(), Ok(Incoming::Call(1, 7, _))));
    }
}
