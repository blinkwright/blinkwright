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
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ProbeNotFound(m) => write!(f, "probe not found: {m}"),
            Self::VendorLibrary(m) => write!(f, "vendor library: {m}"),
            Self::Unsupported(m) => write!(f, "not supported: {m}"),
            Self::Usb(m) => write!(f, "USB error: {m}"),
            Self::Target(m) => write!(f, "target error: {m}"),
        }
    }
}

impl std::error::Error for Error {}

/// What to do if Linux keeps a probe or its serial port for the administrator.
pub const LINUX_RIGHTS: &str = "Linux lets only the administrator use it. Install the rules for \
    probes, see \"Rights on Linux\" in docs/commands.md. Then connect the board again";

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
