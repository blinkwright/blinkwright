use std::{
    ops::ControlFlow,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use ciborium::Value;
use sha2::{Digest, Sha256};

use crate::{
    Error, Framing, Hash, Image, Protocol, Refusal, RefusalKind, Result, Transport,
    cbor::{self, Map},
    frame::{Unwrapper, wrap},
    packet::{self, Command},
};

/// Whether to go on. `Flow::Break(())` cancels.
pub type Flow = ControlFlow<()>;

/// Length and checksum of a packet lie in the same buffer of the device.
const AROUND: usize = 4;
/// The smallest that carries the header of an image beside its hash. Zephyr
/// demands buffers of 104 bytes for the same reason.
const SMALLEST: usize = 100;
/// Fits into the buffers of all devices that do not tell their size.
const USUAL: usize = 252;
/// One lost byte should not cost more than this.
const LARGEST: usize = 4096;
/// How often an upload connects again without any progress in between.
const CUTS: u32 = 5;
/// "The version of the protocol is too new."
const TOO_NEW: u64 = 13;

/// How long the device may take.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub answer: Duration,
    /// For commands that erase a whole slot first.
    pub erase: Duration,
    /// How often a request is sent before the device counts as silent.
    pub attempts: u32,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            answer: Duration::from_secs(2),
            erase: Duration::from_secs(20),
            attempts: 4,
        }
    }
}

/// The buffers of the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parameters {
    pub buffer_size: usize,
    pub buffer_count: usize,
}

/// An image in the device. Empty slots are not listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    /// Counts the processors or parts that have a program of their own.
    pub image: u64,
    pub slot: u64,
    pub version: String,
    pub hash: Option<Hash>,
    pub bootable: bool,
    /// Starts at the next restart.
    pub pending: bool,
    /// The bootloader does not go back from it, or goes back to it.
    pub confirmed: bool,
    /// Runs now.
    pub active: bool,
    /// Pending, and stays without a confirmation.
    pub permanent: bool,
}

type TakeText = Box<dyn FnMut(&[u8]) + Send>;

/// Sends commands to a device, one at a time.
pub struct Client<T> {
    pub(crate) transport: T,
    unwrapper: Unwrapper,
    protocol: Protocol,
    sequence: u8,
    pub timing: Timing,
    on_text: TakeText,
}

impl<T: Transport> Client<T> {
    pub fn new(transport: T) -> Self {
        Self {
            unwrapper: Unwrapper::new(transport.framing()),
            transport,
            protocol: Protocol::V2,
            // Answers to somebody before us should not look like ours.
            sequence: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.subsec_millis() as u8),
            timing: Timing::default(),
            on_text: Box::new(|_| {}),
        }
    }

    /// Takes what the program prints between the answers.
    pub fn on_text(mut self, take: impl FnMut(&[u8]) + Send + 'static) -> Self {
        self.on_text = Box::new(take);
        self
    }

    /// Begins with version 2, and goes back to 1 if the device wants that.
    pub fn protocol(&self) -> Protocol {
        self.protocol
    }

    pub fn set_protocol(&mut self, protocol: Protocol) {
        self.protocol = protocol;
    }

    pub fn into_transport(self) -> T {
        self.transport
    }

    /// Only takes text for a while.
    pub fn listen(&mut self, time: Duration) -> Result<()> {
        self.receive_until(Instant::now() + time, |_| None::<()>)?;
        Ok(())
    }

    pub fn echo(&mut self, text: &str) -> Result<String> {
        let answer = self.request(packet::ECHO, vec![("d", text.into())])?;
        let echo = answer.text("r").map(str::to_owned);
        echo.ok_or_else(|| missing("the echo"))
    }

    /// Nothing if the program was built without this command.
    pub fn parameters(&mut self) -> Result<Option<Parameters>> {
        let answer = match self.request(packet::PARAMETERS, Vec::new()) {
            Err(Error::Refused(refusal)) if refusal.kind() == RefusalKind::NotSupported => {
                return Ok(None);
            }
            answer => answer?,
        };
        let number = |key| {
            let number = answer.number(key).and_then(|n| n.try_into().ok());
            number.ok_or_else(|| missing("the size of the buffers"))
        };
        Ok(Some(Parameters {
            buffer_size: number("buf_size")?,
            buffer_count: number("buf_count")?,
        }))
    }

    pub fn images(&mut self) -> Result<Vec<Slot>> {
        slots(&self.request(packet::IMAGES, Vec::new())?)
    }

    /// Asks once and does not wait long, for a device that restarts.
    pub(crate) fn images_now(&mut self, wait: Duration) -> Result<Vec<Slot>> {
        let body = cbor::encode(Vec::new());
        slots(&self.exchange(packet::IMAGES, &body, wait, 1)?)
    }

    /// Lets MCUboot start this image once, at the next restart.
    pub fn test(&mut self, hash: &Hash) -> Result<()> {
        let hash = Value::Bytes(hash.0.clone());
        let entries = vec![("hash", hash), ("confirm", false.into())];
        self.request(packet::SET_IMAGE, entries)?;
        Ok(())
    }

    /// Keeps the program that runs.
    pub fn confirm(&mut self) -> Result<()> {
        self.request(packet::SET_IMAGE, vec![("confirm", true.into())])?;
        Ok(())
    }

    /// Erases the slot that does not run.
    pub fn erase(&mut self) -> Result<()> {
        let body = cbor::encode(Vec::new());
        self.exchange(packet::ERASE, &body, self.timing.erase, 2)?;
        Ok(())
    }

    /// The device answers first, and restarts a moment later.
    pub fn reset(&mut self) -> Result<()> {
        self.request(packet::RESET, Vec::new())?;
        Ok(())
    }

    /// Writes an image into the slot that does not run. `progress` gets the
    /// bytes that the device has, before each piece. The device decides where
    /// to go on, also after an upload of the same image that was cut off.
    pub fn upload(&mut self, image: &Image, progress: &mut dyn FnMut(usize) -> Flow) -> Result<()> {
        let data = image.bytes();
        let whole = Sha256::digest(data);
        let mut room = self.room()?;
        let (mut offset, mut lost, mut setbacks, mut cuts) = (0, 0, 0, 0);
        while offset < data.len() {
            if progress(offset).is_break() {
                return Err(Error::Cancelled { restarted: false });
            }
            let next = match self.send_piece(data, &whole, offset, room) {
                // It may have lost a line, which happens less with fewer.
                Err(Error::NoAnswer { .. }) if lost + 1 < self.timing.attempts => {
                    room = (room / 2).max(SMALLEST);
                    lost += 1;
                    continue;
                }
                Err(Error::NoAnswer { .. }) if offset > 0 => return Err(stopped(offset, data)),
                // A radio that is shared with Wi-Fi loses the connection now and then.
                Err(Error::Connection(_)) if cuts < CUTS => {
                    cuts += 1;
                    match self.take_up(image, &whole, room) {
                        Err(Error::Connection(_)) => {}
                        next => offset = next?,
                    }
                    continue;
                }
                next => next?,
            };
            // The device forgets the upload with its last piece. If that
            // answer was lost, it wants to begin again.
            if next == 0 && lost > 0 && self.has(image)? {
                break;
            }
            if next > offset {
                (lost, cuts) = (0, 0);
            } else {
                lost += 1;
            }
            setbacks += u32::from(next < offset);
            if lost >= self.timing.attempts || setbacks >= self.timing.attempts {
                return Err(stopped(offset, data));
            }
            offset = next;
        }
        // Too late to cancel.
        let _ = progress(data.len());
        Ok(())
    }

    /// Connects again, and returns where the device wants to go on.
    fn take_up(&mut self, image: &Image, whole: &[u8], room: usize) -> Result<usize> {
        self.reopen()?;
        // With the last piece it has forgotten the upload, and would begin again.
        match self.has(image)? {
            true => Ok(image.bytes().len()),
            false => self.send_piece(image.bytes(), whole, 0, room),
        }
    }

    fn has(&mut self, image: &Image) -> Result<bool> {
        let slots = self.images()?;
        Ok(slots
            .iter()
            .any(|slot| slot.hash.as_ref() == Some(&image.hash)))
    }

    /// The largest packet that the device takes.
    fn room(&mut self) -> Result<usize> {
        let room = match self.parameters()? {
            Some(found) => found
                .buffer_size
                .saturating_sub(AROUND)
                .clamp(SMALLEST, LARGEST),
            None => USUAL,
        };
        // Few programs put a packet together again that came in parts.
        let largest = self.transport.largest().unwrap_or(room);
        Ok(room.min(largest.max(SMALLEST)))
    }

    /// Returns where the device wants to go on.
    fn send_piece(&mut self, data: &[u8], whole: &[u8], at: usize, room: usize) -> Result<usize> {
        let body = |piece: &[u8]| {
            let mut entries = vec![
                ("off", (at as u64).into()),
                ("data", Value::Bytes(piece.to_vec())),
            ];
            if at == 0 {
                entries.push(("len", (data.len() as u64).into()));
                entries.push(("sha", Value::Bytes(whole.to_vec())));
            }
            cbor::encode(entries)
        };
        // Two more for the length of the piece.
        let around = packet::HEADER + body(&[]).len() + 2;
        let end = data.len().min(at + room.saturating_sub(around).max(1));
        let wait = match at {
            0 => self.timing.erase,
            _ => self.timing.answer,
        };
        let answer = self.exchange(packet::UPLOAD, &body(&data[at..end]), wait, 1)?;
        if answer.bool("match") == Some(false) {
            return Err(Error::Damaged);
        }
        let next = answer.number("off").and_then(|n| usize::try_from(n).ok());
        next.filter(|next| *next <= data.len())
            .ok_or_else(|| missing("where to go on"))
    }

    fn request(&mut self, command: Command, entries: Vec<(&str, Value)>) -> Result<Map> {
        let Timing {
            answer, attempts, ..
        } = self.timing;
        self.exchange(command, &cbor::encode(entries), answer, attempts)
    }

    fn exchange(
        &mut self,
        command: Command,
        body: &[u8],
        wait: Duration,
        attempts: u32,
    ) -> Result<Map> {
        let answer = self.exchange_once(command, body, wait, attempts);
        match answer {
            Err(Error::Refused(Refusal {
                group: None,
                code: TOO_NEW,
                ..
            })) if self.protocol == Protocol::V2 => {
                self.protocol = Protocol::V1;
                self.exchange_once(command, body, wait, attempts)
            }
            answer => answer,
        }
    }

    /// A late answer to the first attempt is as good as one to the last.
    fn exchange_once(
        &mut self,
        command: Command,
        body: &[u8],
        wait: Duration,
        attempts: u32,
    ) -> Result<Map> {
        self.sequence = self.sequence.wrapping_add(1);
        let sequence = self.sequence;
        let framing = self.transport.framing();
        let lines = wrap(framing, &command.request(self.protocol, sequence, body));
        let mut text = false;
        for attempt in 0..attempts.max(1) {
            if attempt > 0 {
                self.unwrapper.forget();
                if framing == Framing::Console {
                    // Ends what is left of a line in the device.
                    self.transport.send(b"\n")?;
                }
            }
            self.transport.send(&lines)?;
            let until = Instant::now() + wait;
            let (answer, printed) = self.receive_until(until, |packet| {
                command.answer(sequence, packet).map(<[u8]>::to_vec)
            })?;
            text |= printed;
            if let Some(answer) = answer {
                return check(command, cbor::decode(&answer)?);
            }
        }
        Err(Error::NoAnswer { text })
    }

    /// Also tells whether text came.
    fn receive_until<R>(
        &mut self,
        until: Instant,
        mut wanted: impl FnMut(&[u8]) -> Option<R>,
    ) -> Result<(Option<R>, bool)> {
        let mut printed = false;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok((None, printed));
            }
            let data = self.transport.receive(left)?;
            let found = self.unwrapper.take(&data);
            if !found.text.is_empty() {
                printed = true;
                (self.on_text)(&found.text);
            }
            if let Some(found) = found.packets.iter().find_map(|packet| wanted(packet)) {
                return Ok((Some(found), printed));
            }
        }
    }

    pub(crate) fn reopen(&mut self) -> Result<()> {
        self.unwrapper.forget();
        Ok(self.transport.reopen()?)
    }
}

fn missing(what: &str) -> Error {
    Error::Unreadable(format!("it does not tell {what}"))
}

fn stopped(sent: usize, data: &[u8]) -> Error {
    Error::Stopped {
        sent,
        total: data.len(),
    }
}

/// Version 1 sends `rc`. Version 2 sends `err` with a group, but also `rc` if
/// the command did not reach a group.
fn check(command: Command, answer: Map) -> Result<Map> {
    let (group, code) = match answer.map("err") {
        Some(error) => {
            let group = error.number("group").and_then(|n| u16::try_from(n).ok());
            (group, error.number("rc"))
        }
        None => (None, answer.number("rc")),
    };
    match code {
        None | Some(0) => Ok(answer),
        Some(code) => Err(Error::Refused(Refusal {
            asked: command.group,
            group,
            code,
            reason: answer.text("rsn").map(str::to_owned),
        })),
    }
}

fn slots(answer: &Map) -> Result<Vec<Slot>> {
    let list = answer.maps("images");
    let list = list.ok_or_else(|| missing("its images"))?;
    list.iter().map(slot).collect()
}

/// Devices may leave out what is not set, and the number of the only image.
fn slot(entry: &Map) -> Result<Slot> {
    let is = |key, usual| entry.bool(key).unwrap_or(usual);
    Ok(Slot {
        image: entry.number("image").unwrap_or(0),
        slot: entry.number("slot").ok_or_else(|| missing("a slot"))?,
        version: entry.text("version").unwrap_or("?").to_owned(),
        hash: entry.bytes("hash").map(|hash| Hash(hash.to_vec())),
        bootable: is("bootable", true),
        pending: is("pending", false),
        confirmed: is("confirmed", false),
        active: is("active", false),
        permanent: is("permanent", false),
    })
}
