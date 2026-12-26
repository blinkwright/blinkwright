//! Updates a running Zephyr program with MCUmgr, the device management that
//! is part of Zephyr, without any other program. [`update`] does everything,
//! [`Client`] has the single commands.
//!
//! The device needs MCUboot and a program with these options:
//! `CONFIG_MCUMGR`, `CONFIG_MCUMGR_TRANSPORT_UART` or `_SHELL`,
//! `CONFIG_MCUMGR_GRP_IMG` and `CONFIG_MCUMGR_GRP_OS`.

mod cbor;
mod client;
mod error;
mod frame;
mod image;
mod packet;
#[cfg(test)]
mod tests;
mod transport;
mod update;

pub use client::{Client, Flow, Parameters, Slot, Timing};
pub use error::{Error, Refusal, RefusalKind, Result};
pub use frame::Framing;
pub use image::{Hash, Image, Version};
pub use packet::Protocol;
pub use transport::{Line, Radio, SERVICE, Transport};
pub use update::{Options, Step, Updated, update};
