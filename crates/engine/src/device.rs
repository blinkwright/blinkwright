//! Sends an update to a running device, without a debug probe.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
    },
    thread,
    time::Instant,
};

use api::{DeviceImage, DeviceUpdate, UpdateProgress, UpdateStep};
use mcumgr::{Client, Flow, Line, Options, Slot, Step};
use project::Project;
use serde::Serialize;

use crate::{
    Error, Result,
    build::{Kind, Running},
    error,
    server::{ClientId, Incoming},
};

/// The way to the device.
pub(crate) struct Device {
    pub port: String,
    pub baud: u32,
}

impl Device {
    fn open(&self) -> Result<Client<Line>> {
        let line = Line::open(&self.port, self.baud).map_err(|why| {
            let why = match why.kind() {
                io::ErrorKind::NotFound => "It is not connected".into(),
                _ => storage::explain(&why),
            };
            Error(format!("Cannot open the serial port {}. {why}", self.port))
        })?;
        Ok(Client::new(line))
    }

    /// `keep` also confirms the running one, so MCUboot does not go back.
    pub fn images(&self, keep: bool) -> Result<Vec<DeviceImage>> {
        let mut client = self.open()?;
        if keep {
            client.confirm().map_err(told)?;
        }
        let slots = client.images().map_err(told)?;
        Ok(slots.into_iter().map(image).collect())
    }
}

fn told(error: mcumgr::Error) -> Error {
    Error(error.to_string())
}

fn image(slot: Slot) -> DeviceImage {
    DeviceImage {
        image: slot.image,
        slot: slot.slot,
        version: slot.version,
        runs: slot.active,
        confirmed: slot.confirmed,
        starts_next: slot.pending,
    }
}

/// Asks a device in the background. The worker gets the answer.
pub(crate) fn start<T: Serialize>(
    ask: impl FnOnce(&SyncSender<Incoming>, &AtomicBool) -> Result<T> + Send + 'static,
    client: ClientId,
    id: u64,
    worker: SyncSender<Incoming>,
) -> Running {
    let (running, stop) = Running::new(client, Kind::Device);
    thread::spawn(move || {
        let answer = ask(&worker, &stop);
        let answer = answer.map(|answer| serde_json::to_value(answer).expect("valid JSON"));
        worker.send(Incoming::Asked(client, id, answer)).ok();
    });
    running
}

/// The named file, or the update that the last build made.
pub(crate) fn file(folder: &Path, project: &Project, named: &str) -> Result<PathBuf> {
    if !named.is_empty() {
        return Ok(folder.join(named));
    }
    let images = project::zephyr::images::images(folder, project).into_iter();
    let mut updates = images.filter_map(|image| image.update);
    match updates.next() {
        Some(update) => Ok(update),
        None => error(
            "The last build made no update. Let the project take updates first, with a button of \
             the page Update a Device or with `blinkwright images prepare`, and build it",
        ),
    }
}

pub(crate) struct Update {
    pub device: Device,
    pub file: PathBuf,
    /// Otherwise the old program is back after the next restart.
    pub keep: bool,
}

impl Update {
    pub fn run(&self, worker: &SyncSender<Incoming>, stop: &AtomicBool) -> Result<DeviceUpdate> {
        let begin = Instant::now();
        let mut client = self.device.open()?;
        let options = Options {
            confirm: self.keep,
            ..Options::default()
        };
        let mut last = None;
        let mut progress = |step: Step| {
            let progress = seen(step);
            // The device takes a few hundred parts, and each is told here.
            if last != Some(progress) {
                last = Some(progress);
                worker.send(Incoming::Updating(progress)).ok();
            }
            match stop.load(Ordering::Acquire) {
                true => Flow::Break(()),
                false => Flow::Continue(()),
            }
        };
        let updated =
            mcumgr::update(&mut client, &self.file, options, &mut progress).map_err(told)?;
        Ok(DeviceUpdate {
            version: updated.version.to_string(),
            kept: updated.confirmed,
            was_there: updated.same,
            seconds: begin.elapsed().as_secs_f32(),
        })
    }
}

fn seen(step: Step) -> UpdateProgress {
    let (step, percent) = match step {
        Step::Comparing => (UpdateStep::Comparing, 0),
        Step::Uploading { sent, total } => {
            let percent = sent * 100 / total.max(1);
            (UpdateStep::Sending, u8::try_from(percent).unwrap_or(100))
        }
        Step::Marking => (UpdateStep::Preparing, 100),
        Step::Restarting => (UpdateStep::Restarting, 100),
        Step::Confirming => (UpdateStep::Keeping, 100),
    };
    UpdateProgress { step, percent }
}

/// A line for those who follow the output. Not for each percent.
pub(crate) fn line(progress: UpdateProgress) -> Option<String> {
    let text = match progress.step {
        UpdateStep::Comparing => "Asking the device what it has…".into(),
        UpdateStep::Sending if progress.percent.is_multiple_of(10) => {
            format!("Sent {} %", progress.percent)
        }
        UpdateStep::Sending => return None,
        UpdateStep::Preparing => "Telling the bootloader about the new program…".into(),
        UpdateStep::Restarting => {
            "The device restarts, and its bootloader installs the new program…".into()
        }
        UpdateStep::Keeping => "The new program runs. Telling the bootloader to keep it…".into(),
    };
    Some(format!("{text}\n"))
}
