//! Accepts clients and carries their messages to the worker.

use std::{
    io::{self, BufRead as _, BufReader, Read as _, Write as _},
    path::Path,
    sync::{
        Arc,
        mpsc::{SyncSender, sync_channel},
    },
    thread,
};

use api::{Call, Failure, Message};
use interprocess::local_socket::{Stream, prelude::*};

use crate::{outbox, socket, worker::Worker};

pub(crate) type ClientId = u64;

/// What reaches the worker.
pub(crate) enum Incoming {
    Joined(ClientId, outbox::Outbox),
    Left(ClientId),
    Call(ClientId, u64, Call),
    /// A line that is not a valid request.
    Wrong(ClientId, u64, Failure),
    Built(ClientId, u64, api::BuildReport),
    Chips(api::PreparedResult),
    Boards(ClientId, u64, crate::Result<Vec<api::BoardEntry>>),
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
    thread::spawn(move || {
        for (id, stream) in listener.incoming().enumerate() {
            match stream {
                Ok(stream) => welcome(id as ClientId, stream, &accept),
                Err(error) => eprintln!("a client could not connect: {error}"),
            }
        }
    });
    Worker::new(folder, sender, receiver).run();
    Ok(())
}

fn welcome(id: ClientId, stream: Stream, worker: &SyncSender<Incoming>) {
    let stream = Arc::new(stream);
    let (lines, queue) = outbox::channel();
    if worker.send(Incoming::Joined(id, lines)).is_err() {
        return;
    }
    let writer = stream.clone();
    let failed = worker.clone();
    thread::spawn(move || {
        #[cfg(unix)]
        let _ = writer.set_send_timeout(Some(std::time::Duration::from_secs(10)));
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
