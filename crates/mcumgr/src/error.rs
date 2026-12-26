use std::{fmt, io, path::PathBuf, time::Duration};

use crate::packet::{IMAGE, OS};

pub type Result<T> = std::result::Result<T, Error>;

/// Each message tells what to do next.
#[derive(Debug)]
pub enum Error {
    /// The port could not be used, or is gone.
    Connection(io::Error),
    /// Nothing answered. `text` tells whether the program printed something
    /// meanwhile, so that the connection itself works.
    NoAnswer {
        text: bool,
    },
    /// It answered at first, but no longer.
    Stopped {
        sent: usize,
        total: usize,
    },
    /// The answer has not the form that it should have.
    Unreadable(String),
    /// The device understood, but does not do it.
    Refused(Refusal),
    File(PathBuf, io::Error),
    /// The file is none that MCUboot starts. The text says what it is.
    NotAnImage(String),
    /// The running program was itself never confirmed. The other slot has the
    /// one to go back to, so nothing can be written there.
    OnTrial {
        version: String,
    },
    /// The device says that what arrived is not what was sent.
    Damaged,
    /// The new image is not in the list of the device after it was sent.
    NotStored,
    /// The device took the command to restart, but goes on.
    NotRestarted,
    /// It did not answer again after the restart.
    NotBack {
        waited: Duration,
    },
    /// It answers again, but the old program runs. `kept` tells whether the new
    /// one is still in the other slot: it was started and given up. If not, the
    /// bootloader did not accept it.
    OldImage {
        version: String,
        kept: bool,
    },
    /// The new program runs, but the device does not say that it is confirmed.
    NotConfirmed,
    /// The caller wanted to stop. After the restart was ordered, the device
    /// goes on with the update.
    Cancelled {
        restarted: bool,
    },
}

/// What a device says if it refuses a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The part of the device that was asked.
    pub(crate) asked: u16,
    /// The part whose code this is, with version 2 of the protocol. Without it,
    /// it is one of the codes that all parts share.
    pub group: Option<u16>,
    pub code: u64,
    /// Its own words, if the program was built with them.
    pub reason: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefusalKind {
    /// The program was built without this command.
    NotSupported,
    /// The image does not fit into the slot.
    TooLarge,
    /// The other slot holds an image that is still needed.
    SlotInUse,
    /// The image was built for the other slot.
    WrongSlot,
    /// The flash could not be read, erased or written.
    Flash,
    NoMemory,
    Busy,
    /// The device allows no commands of this kind.
    Denied,
    Other,
}

impl Refusal {
    pub fn kind(&self) -> RefusalKind {
        match (self.group, self.code) {
            (None, 2) | (Some(IMAGE), 15) => RefusalKind::NoMemory,
            (None, 6) if self.asked == IMAGE => RefusalKind::SlotInUse,
            (None, 8) => RefusalKind::NotSupported,
            (None, 10) => RefusalKind::Busy,
            (None, 11) => RefusalKind::Denied,
            (Some(IMAGE), 9 | 28) => RefusalKind::SlotInUse,
            (Some(IMAGE), 2 | 10..=13 | 18) => RefusalKind::Flash,
            (Some(IMAGE), 25) => RefusalKind::WrongSlot,
            (Some(IMAGE), 30) => RefusalKind::TooLarge,
            _ => RefusalKind::Other,
        }
    }

    fn advice(&self) -> &'static str {
        match self.kind() {
            RefusalKind::NotSupported if self.asked == IMAGE => {
                "Its program was built without this command for images. Set \
                 CONFIG_MCUMGR_GRP_IMG=y, and write it once with a probe"
            }
            RefusalKind::NotSupported if self.asked == OS => {
                "Its program was built without this command. Set CONFIG_MCUMGR_GRP_OS=y, and \
                 write it once with a probe"
            }
            RefusalKind::NotSupported => "Its program was built without this command",
            RefusalKind::TooLarge => {
                "The image is larger than the slot. Make the program smaller, or the slots \
                 larger in the devicetree"
            }
            RefusalKind::SlotInUse => {
                "The other slot has an image that is still needed. Confirm the running program, \
                 or restart the device, then try again"
            }
            RefusalKind::WrongSlot => {
                "The image was built for the other slot. Choose the one of the slot that does \
                 not run"
            }
            RefusalKind::Flash => {
                "Its flash could not be used. Restart the device and try again, then check the \
                 partitions in the devicetree"
            }
            RefusalKind::NoMemory => {
                "It has not enough memory for the command. Raise \
                 CONFIG_MCUMGR_TRANSPORT_NETBUF_COUNT"
            }
            RefusalKind::Busy => "It is busy with another command. Try again",
            RefusalKind::Denied => "Its program does not allow this command",
            RefusalKind::Other => "Restart the device and try again",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "The device refused the command (")?;
        if let Some(group) = self.group {
            write!(f, "group {group}, ")?;
        }
        write!(f, "code {}", self.code)?;
        if let Some(reason) = &self.reason {
            write!(f, ", {reason:?}")?;
        }
        write!(f, "). {}.", self.advice())
    }
}

const OPTIONS: &str = "The running program needs CONFIG_MCUMGR=y, \
    CONFIG_MCUMGR_TRANSPORT_UART=y or CONFIG_MCUMGR_TRANSPORT_SHELL=y, CONFIG_MCUMGR_GRP_IMG=y \
    and CONFIG_MCUMGR_GRP_OS=y. Write it once with a probe.";

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connection(error) => write!(
                f,
                "The connection with the device failed: {error}. Check the cable and the port."
            ),
            Self::NoAnswer { text: true } => write!(
                f,
                "The program prints text, but does not answer to MCUmgr. {OPTIONS}"
            ),
            Self::NoAnswer { text: false } => write!(
                f,
                "The device does not answer. Check the port and its speed. {OPTIONS}"
            ),
            Self::Stopped { sent, total } => write!(
                f,
                "The device stopped answering after {sent} of {total} bytes. Start the update \
                 again: it goes on from there if the device was not restarted."
            ),
            Self::Unreadable(what) => write!(
                f,
                "The device sent an answer that cannot be read: {what}. Check whether another \
                 program uses the port, then try again."
            ),
            Self::Refused(refusal) => refusal.fmt(f),
            Self::File(path, error) => write!(f, "Cannot read {}: {error}.", path.display()),
            Self::NotAnImage(what) => write!(
                f,
                "This file is no image for MCUboot: {what}. Choose zephyr.signed.bin in the \
                 folder zephyr of the build. It is there if the project was built with \
                 SB_CONFIG_BOOTLOADER_MCUBOOT=y."
            ),
            Self::OnTrial { version } => write!(
                f,
                "The running program {version} is only on trial. Confirm it to keep it, or \
                 restart the device to go back to the one before. Then update."
            ),
            Self::Damaged => write!(
                f,
                "The device received something else than was sent. The old program still runs. \
                 Try again, with a lower speed of the port if it happens often."
            ),
            Self::NotStored => write!(
                f,
                "The new image was sent, but the device does not list it. The old program still \
                 runs. Check that slot0_partition and slot1_partition are the same in the \
                 program and in MCUboot."
            ),
            Self::NotRestarted => write!(
                f,
                "The new image is ready, but the device did not restart. Press its reset button: \
                 MCUboot then starts the new program on trial."
            ),
            Self::NotBack { waited } => write!(
                f,
                "The device has not answered for {} s after the restart. The new program may \
                 lack MCUmgr, or crash. Press the reset button: MCUboot goes back to the old \
                 program if the new one was not confirmed.",
                waited.as_secs()
            ),
            Self::OldImage {
                version,
                kept: true,
            } => write!(
                f,
                "The old program {version} runs again. The new one was not confirmed before \
                 another restart, so MCUboot went back. Look at its output for a crash."
            ),
            Self::OldImage {
                version,
                kept: false,
            } => write!(
                f,
                "The old program {version} still runs, and the new image is gone: MCUboot did \
                 not accept it. Check that it was signed with the key of the bootloader."
            ),
            Self::NotConfirmed => write!(
                f,
                "The new program runs, but the device does not report it as confirmed. After \
                 the next restart, the old one may be back. Confirm it again."
            ),
            Self::Cancelled { restarted: false } => write!(
                f,
                "The update was stopped before the device restarted. The old program still runs."
            ),
            Self::Cancelled { restarted: true } => write!(
                f,
                "Nobody waited for the device after its restart. Look at its list of images to \
                 see which program runs."
            ),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Connection(error) | Self::File(_, error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Connection(error)
    }
}

#[cfg(test)]
mod tests {
    use super::{Error, Refusal, RefusalKind};
    use crate::packet::{IMAGE, OS};

    fn refusal(asked: u16, group: Option<u16>, code: u64) -> Refusal {
        Refusal {
            asked,
            group,
            code,
            reason: None,
        }
    }

    /// The same number means something else in each version of the protocol.
    #[test]
    fn tells_codes_of_both_versions_apart() {
        for (group, code, kind) in [
            (None, 8, RefusalKind::NotSupported),
            (Some(IMAGE), 8, RefusalKind::Other),
            (None, 9, RefusalKind::Other),
            (Some(IMAGE), 9, RefusalKind::SlotInUse),
            (None, 6, RefusalKind::SlotInUse),
            (Some(IMAGE), 30, RefusalKind::TooLarge),
            (Some(IMAGE), 25, RefusalKind::WrongSlot),
        ] {
            assert_eq!(refusal(IMAGE, group, code).kind(), kind, "{group:?} {code}");
        }
        assert_eq!(refusal(OS, None, 6).kind(), RefusalKind::Other);
    }

    #[test]
    fn names_the_option_that_is_missing() {
        let text = |asked| Error::Refused(refusal(asked, None, 8)).to_string();
        assert!(text(IMAGE).contains("CONFIG_MCUMGR_GRP_IMG=y"));
        assert!(text(OS).contains("CONFIG_MCUMGR_GRP_OS=y"));
        let silent = Error::NoAnswer { text: true }.to_string();
        for option in ["MCUMGR=y", "TRANSPORT_UART", "TRANSPORT_SHELL", "GRP_IMG"] {
            assert!(silent.contains(option), "{silent}");
        }
    }
}
