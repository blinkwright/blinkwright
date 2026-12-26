//! Sends an update to a running device, without a debug probe.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
    },
    thread,
    time::{Duration, Instant},
};

use api::{BluetoothDevice, DeviceImage, DeviceUpdate, UpdateProgress, UpdateStep};
use mcumgr::{Client, Flow, Line, Options, Radio, Slot, Step, Transport};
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
    /// Its number or its name, if it is reached over Bluetooth.
    fn radio(&self) -> Option<&str> {
        self.port.strip_prefix(bluetooth::PREFIX)
    }

    fn open(&self) -> Result<Client<Box<dyn Transport>>> {
        if let Some(device) = self.radio() {
            let radio = Radio::open(device)
                .map_err(|why| Error(format!("Cannot reach the device over Bluetooth: {why}")))?;
            return Ok(Client::new(Box::new(radio)));
        }
        let line = Line::open(&self.port, self.baud).map_err(|why| {
            let why = match why.kind() {
                io::ErrorKind::NotFound => "It is not connected".into(),
                _ => storage::explain(&why),
            };
            Error(format!("Cannot open the serial port {}. {why}", self.port))
        })?;
        Ok(Client::new(Box::new(line)))
    }

    /// `keep` also confirms the running one, so MCUboot does not go back.
    pub fn images(&self, keep: bool) -> Result<Vec<DeviceImage>> {
        let mut client = self.open()?;
        if keep {
            client.confirm().map_err(|error| self.told(error))?;
        }
        let slots = client.images().map_err(|error| self.told(error))?;
        Ok(slots.into_iter().map(image).collect())
    }

    fn told(&self, error: mcumgr::Error) -> Error {
        use mcumgr::Error::{Connection, NoAnswer};
        Error(match error {
            // The usual advice is about cables and ports.
            Connection(why) if self.radio().is_some() => format!(
                "The connection over Bluetooth failed: {why}. Look whether the device has power, \
                 and bring it nearer."
            ),
            NoAnswer { .. } if self.radio().is_some() => {
                "The device is connected over Bluetooth, but does not answer to MCUmgr. If its \
                 program has CONFIG_BT_SMP=y, it answers only after pairing: pair it in the \
                 settings of the system. Else it needs CONFIG_MCUMGR_GRP_IMG=y and \
                 CONFIG_MCUMGR_GRP_OS=y."
                    .into()
            }
            error => error.to_string(),
        })
    }
}

/// Long enough for devices that call only every second.
const SEARCH: Duration = Duration::from_secs(4);

pub(crate) fn nearby() -> Result<Vec<BluetoothDevice>> {
    let all = bluetooth::devices(mcumgr::SERVICE, SEARCH)
        .map_err(|why| Error(format!("Cannot look for devices over Bluetooth: {why}")))?;
    let entry = |device: bluetooth::Device| BluetoothDevice {
        port: format!("{}{}", bluetooth::PREFIX, device.id),
        name: device.name,
        strength: device.strength,
        takes_updates: device.offers,
    };
    Ok(all.into_iter().map(entry).collect())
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
        let updated = mcumgr::update(&mut client, &self.file, options, &mut progress)
            .map_err(|error| self.device.told(error))?;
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
