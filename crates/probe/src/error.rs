use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Error {
    /// No connected probe matches the request.
    ProbeNotFound(String),
    /// The vendor software this driver needs is missing or cannot be loaded.
    VendorLibrary(String),
    /// The probe exists but this driver does not support it.
    Unsupported(String),
    /// Communication between the computer and the probe failed.
    Usb(String),
    /// The probe works but the target did not answer.
    Target(String),
    /// The chip lets no debugger in before all of it is erased.
    Locked,
    /// The connection does not reach its core of the chip any more.
    OtherCore,
}

/// What [`Error::Locked`] says. Never erase without a question.
pub const LOCKED: &str = "the chip is locked against debuggers, and nothing was changed. Only \
    erasing all of it opens it again: Debug → Erase the Chip, or `blinkwright erase`";

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ProbeNotFound(m) => write!(f, "probe not found: {m}"),
            Self::VendorLibrary(m) => write!(f, "vendor library: {m}"),
            Self::Unsupported(m) => write!(f, "not supported: {m}"),
            Self::Usb(m) => write!(f, "USB error: {m}"),
            Self::Target(m) => write!(f, "target error: {m}"),
            Self::Locked => f.write_str(LOCKED),
            Self::OtherCore => f.write_str("the program has reset this core. Attach again"),
        }
    }
}

impl std::error::Error for Error {}

/// What to do if Linux keeps a probe or its serial port for the administrator.
pub const LINUX_RIGHTS: &str = "Linux lets only the administrator use it. Install the rules for \
    probes in Settings → Tools, or with `blinkwright install probe-rules`";

impl Error {
    /// The computer does not open a probe.
    pub fn cannot_open(error: &nusb::Error) -> Self {
        let refused = error.kind() == nusb::ErrorKind::PermissionDenied;
        Self::Usb(if cfg!(target_os = "linux") && refused {
            LINUX_RIGHTS.into()
        } else {
            error.to_string()
        })
    }
}
