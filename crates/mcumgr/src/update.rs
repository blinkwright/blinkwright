use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

use crate::{Client, Error, Flow, Image, Result, Slot, Transport, Version};

/// What [`update`] is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Reads what the device has.
    Comparing,
    Uploading {
        sent: usize,
        total: usize,
    },
    /// Tells the bootloader to start the new image once.
    Marking,
    /// Waits until the device answers again. The bootloader copies both images
    /// meanwhile, which can take a minute.
    Restarting,
    Confirming,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Keep the new program once it runs. Without it, MCUboot goes back to the
    /// old one at the next restart.
    pub confirm: bool,
    /// For the restart, with the copying of the bootloader.
    pub restart: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            confirm: true,
            restart: Duration::from_secs(90),
        }
    }
}

/// How the device was at the end, as it said itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Updated {
    pub version: Version,
    /// The bootloader does not go back from the new program.
    pub confirmed: bool,
    /// This very image ran before, so nothing was sent.
    pub same: bool,
}

/// How often a device that restarts is asked.
const PAUSE: Duration = Duration::from_millis(300);
const ASK: Duration = Duration::from_secs(1);

/// Writes a new program, starts it, and looks whether it really runs.
/// `progress` can stop it with `Flow::Break`.
pub fn update<T: Transport>(
    client: &mut Client<T>,
    file: &Path,
    options: Options,
    progress: &mut dyn FnMut(Step) -> Flow,
) -> Result<Updated> {
    let image = Image::read(file)?;
    go_on(progress, Step::Comparing, false)?;
    let slots = client.images()?;
    let same = runs(&slots, &image);
    if !same {
        prepare(client, &image, &slots, progress)?;
        // The restart may cut the answer off. What runs later counts.
        match client.reset() {
            Ok(()) | Err(Error::NoAnswer { .. } | Error::Connection(_)) => {}
            Err(error) => return Err(error),
        }
        wait_for(client, &image, options.restart, progress)?;
    }
    let confirmed = finish(client, &image, options.confirm, progress)?;
    Ok(Updated {
        version: image.version,
        confirmed,
        same,
    })
}

fn go_on(progress: &mut dyn FnMut(Step) -> Flow, step: Step, restarted: bool) -> Result<()> {
    match progress(step) {
        Flow::Continue(()) => Ok(()),
        Flow::Break(()) => Err(Error::Cancelled { restarted }),
    }
}

fn active(slots: &[Slot]) -> Option<&Slot> {
    slots.iter().find(|slot| slot.active && slot.image == 0)
}

fn runs(slots: &[Slot], image: &Image) -> bool {
    active(slots).is_some_and(|slot| slot.hash.as_ref() == Some(&image.hash))
}

/// The new image, in the slot that does not run.
fn waiting<'a>(slots: &'a [Slot], image: &Image) -> Option<&'a Slot> {
    let mut others = slots.iter().filter(|slot| !slot.active);
    others.find(|slot| slot.hash.as_ref() == Some(&image.hash))
}

fn prepare<T: Transport>(
    client: &mut Client<T>,
    image: &Image,
    slots: &[Slot],
    progress: &mut dyn FnMut(Step) -> Flow,
) -> Result<()> {
    if let Some(old) = active(slots).filter(|old| !old.confirmed) {
        let version = old.version.clone();
        return Err(Error::OnTrial { version });
    }
    if waiting(slots, image).is_none() {
        let total = image.bytes().len();
        client.upload(image, &mut |sent| progress(Step::Uploading { sent, total }))?;
    }
    go_on(progress, Step::Marking, false)?;
    let slots = client.images()?;
    let stored = waiting(&slots, image).ok_or(Error::NotStored)?;
    // Some bootloaders take the newest one by themselves.
    if stored.pending {
        return Ok(());
    }
    client.test(&image.hash)
}

/// Waits until the new image runs, or it is clear that it will not.
fn wait_for<T: Transport>(
    client: &mut Client<T>,
    image: &Image,
    limit: Duration,
    progress: &mut dyn FnMut(Step) -> Flow,
) -> Result<()> {
    let until = Instant::now() + limit;
    let mut still_there = false;
    while Instant::now() < until {
        go_on(progress, Step::Restarting, true)?;
        match client.images_now(ASK) {
            Ok(slots) if runs(&slots, image) => return Ok(()),
            Ok(slots) => {
                still_there = waiting(&slots, image).is_some_and(|slot| slot.pending);
                if !still_there {
                    return Err(old_image(&slots, image));
                }
            }
            Err(Error::Connection(_)) => {
                still_there = false;
                client.reopen().ok();
            }
            Err(_) => still_there = false,
        }
        if client.listen(PAUSE).is_err() {
            thread::sleep(PAUSE);
        }
    }
    Err(if still_there {
        Error::NotRestarted
    } else {
        Error::NotBack { waited: limit }
    })
}

/// Returns whether the device says that the image is confirmed.
fn finish<T: Transport>(
    client: &mut Client<T>,
    image: &Image,
    confirm: bool,
    progress: &mut dyn FnMut(Step) -> Flow,
) -> Result<bool> {
    let confirmed = is_confirmed(client, image)?;
    if confirmed || !confirm {
        return Ok(confirmed);
    }
    go_on(progress, Step::Confirming, true)?;
    client.confirm()?;
    if is_confirmed(client, image)? {
        Ok(true)
    } else {
        Err(Error::NotConfirmed)
    }
}

fn is_confirmed<T: Transport>(client: &mut Client<T>, image: &Image) -> Result<bool> {
    let slots = client.images()?;
    match active(&slots) {
        Some(new) if runs(&slots, image) => Ok(new.confirmed),
        _ => Err(old_image(&slots, image)),
    }
}

fn old_image(slots: &[Slot], image: &Image) -> Error {
    Error::OldImage {
        version: active(slots).map_or("?".into(), |old| old.version.clone()),
        kept: waiting(slots, image).is_some(),
    }
}
