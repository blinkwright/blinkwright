//! The engine: one process per project that owns the debug probe. The window,
//! the command line and other tools are its clients, so all of them see the
//! same session.
//!
//! One thread owns the target and does everything in order. Other threads only
//! carry messages to it and from it.

mod accesses;
mod actions;
mod arch;
mod assembly;
mod breakpoints;
mod build;
mod catalog;
mod config;
mod core;
mod detect;
mod device;
mod devicetree;
mod discovery;
mod explain;
mod fault;
mod fresh;
mod heap;
mod identify;
mod images;
mod inlined;
mod loaders;
mod mcuboot;
mod memory;
mod open;
mod option_plan;
mod options;
mod outbox;
mod peripheral;
mod radio;
mod rtt;
mod rules;
mod saved;
mod semihosting;
mod server;
mod session;
mod socket;
mod stack;
#[cfg(test)]
mod stand_in;
mod steps;
mod terminal;
mod test_writer;
mod threads;
mod timeline;
mod timing;
mod twister;
#[cfg(windows)]
mod uf2;
mod vectors;
mod watch;
mod worker;

use std::fmt;

pub use bluetooth::serve_check as check_bluetooth;
pub use catalog::chips;
pub use detect::{FoundTarget, has_probe, targets as find_targets};
pub use probe_jlink::{ARGUMENT as JLINK_HELPER, serve as serve_jlink};
pub use server::serve;
pub use socket::{address, addresses, connect as connect_socket, connect_address, socket_name};
pub use test_writer::write_test;

type Result<T> = std::result::Result<T, Error>;

/// Why something failed, in words for the user.
#[derive(Clone, Debug)]
struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<probe::Error> for Error {
    fn from(error: probe::Error) -> Self {
        Self(error.to_string())
    }
}

impl From<symbols::Error> for Error {
    fn from(error: symbols::Error) -> Self {
        Self(error.to_string())
    }
}

impl Error {
    /// For some reasons, the window or a command does more than showing them.
    fn failure(&self) -> api::Failure {
        let mut failure = api::Failure::new(self.0.clone());
        failure.code = match self.0.as_str() {
            probe::LOCKED => api::Failure::LOCKED,
            core::IN_STOP | core::IN_STANDBY => api::Failure::ASLEEP,
            _ => failure.code,
        };
        failure
    }
}

fn error<T>(text: impl Into<String>) -> Result<T> {
    Err(Error(text.into()))
}
